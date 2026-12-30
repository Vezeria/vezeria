//! Strumento Decora: distribuisce copie di alcuni oggetti a distanza regolare dentro altri.
use crate::app::*;
use crate::color;
use crate::i18n::{tr, trf};
use crate::icons::{self, Tool};
use crate::model::*;
use crate::ops;
use crate::scene::node_path;
use kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};
use std::sync::Arc;

/// Oltre questo numero le copie si diradano: un disegno resta maneggevole.
const MAX: usize = 1500;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opts {
    /// 0..100: da rade a quasi a contatto
    pub density: f64,
    /// 0..100: quanto variano i colori
    pub color: f64,
    /// 0..100: quanto ruotano (100 = qualsiasi angolo)
    pub turn: f64,
    pub seed: u32,
}
impl Default for Opts {
    fn default() -> Self { Opts { density: 65., color: 0., turn: 0., seed: 1 } }
}
type Picks = (Vec<Id>, Vec<Id>);
#[derive(Default)]
pub struct Deco {
    pub o: Opts,
    /// false: si scelgono gli oggetti da decorare; true: i decori
    pub second: bool,
    /// oggetti da decorare e decori
    pub picks: Picks,
    past: Vec<Picks>,
    /// scheda e revisione per cui l'anteprima è valida
    tab: u64,
    made: Option<(u64, Opts, Picks)>,
    pub count: usize,
}

impl Deco {
    pub fn busy(&self) -> bool { !self.picks.0.is_empty() || !self.picks.1.is_empty() }
}
/// Numero fra 0 e 1 che dipende solo dal posto: spostando un cursore gli altri valori non cambiano.
fn chance(seed: u32, at: [i64; 3], what: u64) -> f64 {
    let mut h = seed as u64 ^ 0x9e37_79b9_7f4a_7c15;
    for v in [at[0] as u64, at[1] as u64, at[2] as u64, what] {
        h = (h ^ v).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        h ^= h >> 29;
        h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
        h ^= h >> 32;
    }
    (h >> 11) as f64 / (1u64 << 53) as f64
}
/// Aree dell'oggetto in coordinate del documento.
fn areas(d: &Doc, n: &Arc<Node>, a: Affine, out: &mut Vec<BezPath>) {
    if !n.visible { return }
    let a = a * n.xf;
    match &n.kind {
        // in una maschera conta la sagoma che ritaglia
        Kind::Group { children, clip: true, .. } => if let Some(m) = children.last() { areas(d, m, a, out) },
        Kind::Group { children, .. } => children.iter().for_each(|c| areas(d, c, a, out)),
        _ => if let Some(b) = node_path(d, n).filter(|b| b.area().abs() > 1e-9) { out.push(a * b) },
    }
}
fn shift(c: &Color, k: f64, r: [f64; 3]) -> Color {
    // una tinta piatta è un inchiostro preciso: non si inventa
    if matches!(c.space, Space::Spot(..)) { return c.clone() }
    let v = color::to_rgba(c);
    let (h, s, l) = egui::ecolor::hsv_from_rgb([v[0], v[1], v[2]]);
    let (k, r) = (k as f32, r.map(|r| r as f32 * 2. - 1.));
    // bianchi e grigi non hanno una tinta da girare: ne ricevono una
    let s = if s < 0.05 && l > 0.15 { k * 0.75 } else { (s + r[1] * 0.2 * k).clamp(0., 1.) };
    let g = egui::ecolor::rgb_from_hsv(((h + r[0] * 0.5 * k).rem_euclid(1.), s, (l + r[2] * 0.15 * k).clamp(0., 1.)));
    let mut o = Color::rgb(g[0], g[1], g[2]);
    if matches!(c.space, Space::Cmyk(_)) { color::make_cmyk(&mut o) }
    o.a = c.a;
    o
}
fn recolor(n: &mut Node, k: f64, r: [f64; 3]) {
    n.paints_mut(&mut |p| match p {
        Paint::Solid(c) => *c = shift(c, k, r),
        Paint::Grad { stops, .. } => stops.iter_mut().for_each(|s| s.color = shift(&s.color, k, r)),
        Paint::Freeform(v) => v.iter_mut().for_each(|v| v.1 = shift(&v.1, k, r)),
        Paint::Diffusion(v) => v.iter_mut().for_each(|c| (c.left, c.right) = (shift(&c.left, k, r), shift(&c.right, k, r))),
        Paint::Pattern { .. } => {}
    });
}
/// Posti di una griglia a nido d'ape, centrata sull'oggetto, in cui il decoro sta dentro la sagoma.
fn places(area: &[BezPath], size: f64, step: f64) -> Vec<(i64, i64, Point)> {
    let Some(b) = area.iter().map(|a| a.bounding_box()).reduce(|a, b| a.union(b)) else { return vec![] };
    let boxes: Vec<Rect> = area.iter().map(|a| a.bounding_box()).collect();
    let inside = |p: Point| area.iter().zip(&boxes).any(|(a, b)| b.contains(p) && a.winding(p) != 0);
    let (c, h) = (b.center(), step * 3f64.sqrt() / 2.);
    let (ny, nx) = ((b.height() / 2. / h).ceil() as i64, (b.width() / 2. / step).ceil() as i64 + 1);
    let mut all = vec![];
    for j in -ny..=ny { for i in -nx..=nx {
        let p = c + Vec2::new((i as f64 + if j.rem_euclid(2) == 1 { 0.5 } else { 0. }) * step, j as f64 * h);
        if inside(p) { all.push((i, j, p)) }
    } }
    let fits = |p: Point| (0..12).all(|k| inside(p + Vec2::from_angle(k as f64 * std::f64::consts::TAU / 12.) * size * 0.45));
    let whole: Vec<_> = all.iter().copied().filter(|p| fits(p.2)).collect();
    // sagome più strette del decoro: meglio sporgere un po' che restare vuote
    if whole.is_empty() { all } else { whole }
}
/// Crea sopra ogni oggetto un gruppo con le sue decorazioni. Restituisce i gruppi e quante copie contengono.
pub fn decorate(d: &mut Doc, targets: &[Id], decos: &[Id], o: &Opts) -> (Vec<Id>, usize) {
    // ogni decoro attorno al proprio centro, con le dimensioni che ha nel documento
    let kit: Vec<(Node, f64)> = decos.iter().filter_map(|i| {
        let b = ops::world_bounds(d, *i)?;
        let mut n = (**d.find(*i)?.0).clone();
        n.xf = Affine::translate(-b.center().to_vec2()) * d.world(*i);
        Some((n, b.width().max(b.height())))
    }).collect();
    let size = kit.iter().map(|k| k.1).fold(0., f64::max);
    if size < 1e-9 || !size.is_finite() { return (vec![], 0) }
    let area: Vec<(Id, Vec<BezPath>)> = targets.iter().filter(|t| !decos.contains(t)).filter_map(|t| {
        let mut v = vec![];
        areas(d, d.find(*t)?.0, d.parent_world(*t), &mut v);
        Some((*t, v))
    }).collect();
    let mut step = size * 1.08 * 5f64.powf(1. - o.density.clamp(0., 100.) / 100.);
    // prima una stima, così un decoro minuscolo su una pagina intera non crea milioni di posti
    let ground: f64 = area.iter().flat_map(|a| &a.1).map(|a| a.bounding_box().area()).sum();
    step = step.max((ground / (MAX as f64 * 8.)).sqrt());
    let mut spots: Vec<_> = area.iter().map(|a| places(&a.1, size, step)).collect();
    for _ in 0..8 {
        let n: usize = spots.iter().map(|s| s.len()).sum();
        if n <= MAX { break }
        step *= (n as f64 / MAX as f64).sqrt().max(1.02);
        spots = area.iter().map(|a| places(&a.1, size, step)).collect();
    }
    let (mut out, mut count) = (vec![], 0);
    for (t, ((id, _), v)) in area.iter().zip(&spots).enumerate() {
        if v.is_empty() { continue }
        let kids: Vec<Arc<Node>> = v.iter().map(|(i, j, p)| {
            let at = [t as i64, *i, *j];
            let mut n = kit[(i + j).rem_euclid(kit.len() as i64) as usize].0.clone();
            reid(&mut n);
            (n.locked, n.visible) = (false, true);
            if o.color > 0. { recolor(&mut n, o.color / 100., [1, 2, 3].map(|k| chance(o.seed, at, k))) }
            let a = (chance(o.seed, at, 4) * 2. - 1.) * std::f64::consts::PI * o.turn / 100.;
            n.xf = Affine::translate(p.to_vec2()) * Affine::rotate(a) * n.xf;
            n.into()
        }).collect();
        count += kids.len();
        let mut g = Node::group(tr("ui.decoration"), kids, false);
        g.xf = d.parent_world(*id).inverse();
        let k = g.id;
        if d.siblings(*id, |v, i| v.insert(i + 1, g.into())).is_some() { out.push(k) }
    }
    (out, count)
}

impl App {
    /// Entrando nello strumento, ciò che è già selezionato è da decorare.
    pub fn deco_start(&mut self) {
        let v = ops::tops(&self.t().doc, &self.t().sel);
        let c = &mut self.cv.deco;
        c.second = !v.is_empty();
        c.picks = (v, vec![]);
        c.past.clear();
        c.made = None;
        c.tab = self.tabs[self.cur].uid;
        self.tab().sel.clear();
        self.tab().nsel.clear();
    }
    pub fn deco_click(&mut self, q: Point, tol: f64, deep: bool, add: bool) {
        let Some(id) = ops::hit(&self.t().doc, q, tol, deep) else { return };
        self.tab().sel.clear();
        let c = &mut self.cv.deco;
        let before = c.picks.clone();
        if add {
            let (mine, other) = if c.second { (&mut c.picks.1, &c.picks.0) } else { (&mut c.picks.0, &c.picks.1) };
            if other.contains(&id) { let k = if c.second { "ui.deco_is_target" } else { "ui.deco_is_deco" }; return self.say(tr(k)) }
            // un clic su un oggetto già scelto lo toglie
            if mine.contains(&id) { mine.retain(|i| *i != id) } else { mine.push(id) }
        } else {
            // il tasto destro toglie dall'elenco in cui l'oggetto si trova, qualunque sia il passo
            c.picks.0.retain(|i| *i != id);
            c.picks.1.retain(|i| *i != id);
        }
        if c.picks != before { c.past.push(before) }
    }
    /// Annulla l'ultima scelta; dice se c'era qualcosa da annullare.
    pub fn deco_undo(&mut self) -> bool {
        if self.tool != Tool::Decorate { return false }
        let c = &mut self.cv.deco;
        let Some(p) = c.past.pop() else { return false };
        c.picks = p;
        true
    }
    pub fn deco_cancel(&mut self) {
        let c = &mut self.cv.deco;
        c.picks = Default::default();
        c.past.clear();
        c.second = false;
    }
    /// Invio: dal primo passo si va al secondo, dal secondo si applica.
    pub fn deco_enter(&mut self) {
        let c = &mut self.cv.deco;
        if !c.second && !c.picks.0.is_empty() && c.picks.1.is_empty() { c.second = true } else { self.deco_finish() }
    }
    /// Rende definitive le decorazioni in anteprima. Succede anche cambiando strumento o scheda, come per la Penna.
    pub fn deco_finish(&mut self) {
        let uid = self.cv.deco.tab;
        let (a, b) = std::mem::take(&mut self.cv.deco.picks);
        self.cv.deco.past.clear();
        self.cv.deco.second = false;
        self.cv.deco.made = None;
        if a.is_empty() && b.is_empty() { return }
        let Some(k) = self.tabs.iter().position(|t| t.uid == uid) else { return };
        if self.cv.preview.take().is_some() { self.tabs[k].rev += 1 }
        let mut d = self.tabs[k].doc.clone();
        let (v, n) = decorate(&mut d, &a, &b, &self.cv.deco.o);
        if v.is_empty() { return }
        let cur = std::mem::replace(&mut self.cur, k);
        self.raw_change(tr("tool.decorate"), |o| *o = d);
        // con gli oggetti decorati: trascinando si sposta tutto, e Ctrl+G li unisce
        self.tab().sel = a.into_iter().chain(v).collect();
        self.cur = cur;
        self.say(trf("ui.deco_done", &[n.to_string()]));
    }
    /// Tiene l'anteprima al passo con scelte, cursori e documento.
    pub fn deco_refresh(&mut self) {
        if self.tool != Tool::Decorate { return }
        let doc = self.t().doc.clone();
        let c = &mut self.cv.deco;
        c.picks.0.retain(|i| doc.node(*i).is_some());
        c.picks.1.retain(|i| doc.node(*i).is_some());
        let rev = self.tabs[self.cur].rev;
        if c.made.as_ref().is_some_and(|m| m.0 == rev && m.1 == c.o && m.2 == c.picks) { return }
        let mut d = doc;
        let (v, n) = if c.picks.0.is_empty() || c.picks.1.is_empty() { (vec![], 0) } else { decorate(&mut d, &c.picks.0, &c.picks.1, &c.o) };
        c.count = n;
        let was = self.cv.preview.is_some();
        self.cv.preview = if v.is_empty() { None } else { ops::settle(&mut d, &v); Some(d) };
        if was || self.cv.preview.is_some() { self.tab().rev += 1 }
        let rev = self.t().rev;
        let c = &mut self.cv.deco;
        c.made = Some((rev, c.o, c.picks.clone()));
    }
    pub fn deco_options(&mut self, ui: &mut egui::Ui) {
        let (a, b) = (self.cv.deco.picks.0.len(), self.cv.deco.picks.1.len());
        ui.selectable_value(&mut self.cv.deco.second, false, format!("1. {} ({a})", tr("ui.deco_targets"))).on_hover_text(tr("ui.deco_targets_tip"));
        ui.selectable_value(&mut self.cv.deco.second, true, format!("2. {} ({b})", tr("ui.deco_items"))).on_hover_text(tr("ui.deco_items_tip"));
        ui.separator();
        ui.spacing_mut().slider_width = 74.;
        let o = &mut self.cv.deco.o;
        for (n, tip, v) in [("ui.deco_density", "ui.deco_density_tip", &mut o.density), ("ui.deco_color", "ui.deco_color_tip", &mut o.color), ("ui.deco_turn", "ui.deco_turn_tip", &mut o.turn)] {
            ui.label(tr(n)).on_hover_text(tr(tip));
            ui.add(egui::Slider::new(v, 0. ..=100.).suffix("%").max_decimals(0)).on_hover_text(tr(tip));
        }
        let random = o.color > 0. || o.turn > 0.;
        if ui.add_enabled_ui(random, |ui| icons::button(ui, icons::DICE, 26., false, tr("ui.deco_shuffle"))).inner.clicked() { self.cv.deco.o.seed = self.cv.deco.o.seed.wrapping_add(1) }
        ui.separator();
        if ui.add_enabled(self.cv.preview.is_some(), egui::Button::new(tr("ui.apply"))).on_hover_text(tr("ui.deco_enter")).clicked() { self.deco_finish() }
        if ui.add_enabled(self.cv.deco.busy(), egui::Button::new(tr("ui.cancel"))).on_hover_text(tr("ui.deco_esc")).clicked() { self.deco_cancel() }
    }
    /// Che cosa fare adesso, scritto sulla tela.
    pub fn deco_message(&self) -> String {
        let c = &self.cv.deco;
        match (c.picks.0.is_empty(), c.picks.1.is_empty(), c.second) {
            (_, _, false) if c.picks.1.is_empty() => tr("ui.deco_step1").into(),
            (true, _, _) => tr("ui.deco_need_target").into(),
            (_, true, _) => tr("ui.deco_step2").into(),
            _ if c.count == 0 => tr("ui.deco_no_room").into(),
            _ => trf("ui.deco_ready", &[c.count.to_string()]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn doc() -> (Doc, Id, Id, Id) {
        let mut d = Doc::new(600., 600.);
        let l = d.layers[0].id;
        let fill = |r, g, b| vec![AppItem::fill(Paint::Solid(Color::rgb8(r, g, b)))];
        let tree = Node::new("t", Kind::Path(bez_to_subs(&BezPath::from_svg("M200 0L400 400L0 400Z").unwrap())), fill(0, 120, 40));
        let ball = Node::new("b", Kind::Ellipse { cx: 500., cy: 50., rx: 10., ry: 10., arc: None }, fill(220, 30, 30));
        let star = Node::new("s", Kind::Star { cx: 500., cy: 100., n: 5, r1: 12., r2: 5., rot: 0., poly: false }, fill(255, 200, 40));
        let ids = (tree.id, ball.id, star.id);
        for n in [tree, ball, star] { ops::add(&mut d, l, n); }
        (d, ids.0, ids.1, ids.2)
    }
    fn mids(d: &Doc, g: Id) -> Vec<Point> { d.node(g).unwrap().children().unwrap().iter().map(|n| { let b = ops::world_bounds(d, n.id).unwrap(); b.center() }).collect() }
    #[test]
    fn regular_and_inside() {
        let (d, t, b, s) = doc();
        let mut last = 0;
        for density in [0., 30., 60., 100.] {
            let mut e = d.clone();
            let o = Opts { density, ..Default::default() };
            let (g, n) = decorate(&mut e, &[t], &[b], &o);
            assert_eq!(g.len(), 1);
            assert!(n > last, "{density}: {n}");
            last = n;
            let p = mids(&e, g[0]);
            // ognuno sta dentro il triangolo con tutto il suo ingombro
            for q in &p { assert!(q.y + 9. < 400.1 && (q.x - 200.).abs() < q.y / 2. - 9.) }
            // e il più vicino è sempre alla stessa distanza
            let near: Vec<f64> = p.iter().map(|a| p.iter().filter(|b| *b != a).map(|b| (*a - *b).hypot()).fold(f64::MAX, f64::min)).filter(|v| *v < 1e9).collect();
            if n > 6 { assert!(near.iter().all(|v| (v - near[0]).abs() < 0.05), "{near:?}") }
        }
        // due decori alternati, sopra l'albero e sotto ciò che lo copre; gli originali restano
        let mut e = d.clone();
        let (g, n) = decorate(&mut e, &[t], &[b, s], &Opts::default());
        let k = e.node(g[0]).unwrap().children().unwrap().iter().filter(|n| matches!(n.kind, Kind::Star { .. })).count();
        assert!(k > 0 && k < n && (2 * k).abs_diff(n) <= n / 3, "{k} di {n}");
        let order: Vec<Id> = e.layers[0].children().unwrap().iter().map(|n| n.id).collect();
        assert_eq!(order, [t, g[0], b, s]);
    }
    #[test]
    fn random_is_repeatable() {
        let (d, t, b, s) = doc();
        let run = |o: Opts| { let mut e = d.clone(); let (g, _) = decorate(&mut e, &[t], &[b, s], &o); e.node(g[0]).unwrap().children().unwrap().iter().map(|n| (n.style.clone(), n.xf)).collect::<Vec<_>>() };
        let o = Opts { color: 80., turn: 100., ..Default::default() };
        assert_eq!(run(o), run(o));
        assert_ne!(run(o), run(Opts { seed: 2, ..o }));
        // cambiare la rotazione non tocca i colori
        assert!(run(o).iter().zip(run(Opts { turn: 20., ..o })).all(|(a, b)| a.0 == b.0));
        let plain = run(Opts { color: 0., turn: 0., ..o });
        assert!(plain.iter().all(|a| plain[..2].iter().any(|b| a.0 == b.0) || plain.iter().any(|b| a.0 == b.0)));
        assert!(plain.iter().all(|a| { let c = a.1.as_coeffs(); c[1] == 0. && c[0] == 1. }));
    }
    #[test]
    fn many_tiny_ones_stay_bounded() {
        let (mut d, t, b, _) = doc();
        ops::transform(&mut d, &[b], Affine::translate((500., 50.)) * Affine::scale(0.02) * Affine::translate((-500., -50.)));
        let (_, n) = decorate(&mut d, &[t], &[b], &Opts { density: 100., ..Default::default() });
        assert!(n > 300 && n <= MAX, "{n}");
        // un gruppo spostato si decora dove si trova; niente area, niente decorazioni
        let g = ops::group(&mut d, &[t], false).unwrap();
        ops::transform(&mut d, &[g], Affine::translate((1000., 0.)));
        let (v, _) = decorate(&mut d, &[g], &[b], &Opts { density: 10., ..Default::default() });
        assert!(mids(&d, v[0]).iter().all(|p| p.x > 1000.));
        assert_eq!(decorate(&mut d, &[], &[b], &Opts::default()).1, 0);
    }
}
