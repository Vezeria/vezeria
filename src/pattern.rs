//! Motivi: mattonelle vettoriali che si ripetono. Si disegnano con gli stessi strumenti del resto.
use crate::app::*;
use crate::i18n::{tr, trf};
use crate::icons;
use crate::model::*;
use crate::ops;
use egui::{vec2, Color32, Sense, Stroke as Line, StrokeKind, Ui};
use kurbo::{Affine, BezPath, Point, Rect, Vec2};
use std::collections::HashMap;
use std::sync::Arc;

pub const PRESETS: [&str; 6] = ["ui.pattern_dots", "ui.pattern_stripes", "ui.pattern_checks", "ui.pattern_hatch", "ui.pattern_waves", "ui.pattern_scales"];
/// Motivo pronto, del colore dato.
pub fn preset(i: usize, c: &Color) -> Pattern {
    let fill = |k: Kind| Arc::new(Node::new(tr("ui.path"), k, vec![AppItem::fill(Paint::Solid(c.clone()))]));
    let line = |b: BezPath, w: f64| Arc::new(Node::new(tr("ui.path"), Kind::Path(bez_to_subs(&b)), vec![AppItem::stroke(Stroke::new(c.clone(), w))]));
    let rect = |x, y, w, h| fill(Kind::Rect { x, y, w, h, r: 0. });
    let dot = |x, y, r| fill(Kind::Ellipse { cx: x, cy: y, rx: r, ry: r, arc: None });
    let (w, h, nodes) = match i {
        0 => (20., 20., vec![dot(5., 5., 3.), dot(15., 15., 3.)]),
        1 => (16., 16., vec![rect(0., 0., 16., 8.)]),
        2 => (20., 20., vec![rect(0., 0., 10., 10.), rect(10., 10., 10., 10.)]),
        // la linea esce dagli angoli: nella mattonella accanto prosegue senza interruzioni
        3 => (10., 10., vec![{ let mut b = BezPath::new(); b.move_to((-10., 20.)); b.line_to((20., -10.)); line(b, 1.4) }]),
        4 => (24., 12., vec![{ let mut b = BezPath::new(); b.move_to((-12., 6.)); for k in 0..4 { let x = -12. + 12. * k as f64; let d = if k % 2 == 0 { -5. } else { 5. }; b.curve_to((x + 4., 6. + d), (x + 8., 6. + d), (x + 12., 6.)) } line(b, 2.) }]),
        _ => (24., 12., [(0., 12.), (24., 12.), (12., 6.), (12., 18.)].iter().map(|(x, y)| Arc::new(Node::new(tr("ui.path"), Kind::Ellipse { cx: *x, cy: *y, rx: 11., ry: 11., arc: Some(EArc { a0: 180., a1: 360., mode: ArcMode::Open }) }, vec![AppItem::stroke(Stroke::new(c.clone(), 1.5))]))).collect()),
    };
    Pattern { id: new_id(), name: tr(PRESETS[i.min(5)]).into(), w, h, nodes }
}
/// Mattonella fatta con gli oggetti scelti, larga quanto il loro ingombro.
pub fn from_objects(d: &Doc, sel: &[Id], name: &str) -> Option<Pattern> {
    let ids = ops::tops(d, sel);
    let r = ids.iter().filter_map(|i| ops::world_bounds(d, *i)).reduce(|a, b| a.union(b))?;
    if r.width() < 1e-3 || r.height() < 1e-3 { return None }
    let nodes = ids.iter().filter_map(|i| {
        let (n, a) = d.find(*i)?;
        let mut n = (**n).clone();
        n.xf = Affine::translate(-r.origin().to_vec2()) * a * n.xf;
        reid(&mut n);
        Some(Arc::new(n))
    }).collect();
    Some(Pattern { id: new_id(), name: name.into(), w: r.width(), h: r.height(), nodes })
}
/// Un motivo che non c'è più lascia il suo colore medio. Restituisce quanti riempimenti ha cambiato.
pub fn remove(d: &mut Doc, id: Id) -> usize {
    let c = crate::color::native(crate::scene::mean_color(d, id, &Default::default(), &[]));
    let mut n = 0;
    d.paints_mut(&mut |p| if matches!(p, Paint::Pattern { id: i, .. } if *i == id) { *p = Paint::Solid(c.clone()); n += 1 });
    d.patterns.retain(|p| p.id != id);
    n
}
/// Documento in cui si modifica una mattonella: attorno si vedono le ripetizioni.
pub fn tile_doc(d: &Doc, id: Id) -> Option<Doc> {
    let p = d.pattern(id)?;
    let mut t = Doc::new(p.w, p.h);
    t.boards[0].name = p.name.clone();
    (t.cmyk, t.swatches, t.patterns) = (d.cmyk, d.swatches.clone(), d.patterns.clone());
    t.grid = (p.w.min(p.h) / 10.).max(0.1);
    let mut back = Node::group(tr("ui.pattern_repeats"), vec![], true);
    let r = Rect::new(-2. * p.w, -2. * p.h, 3. * p.w, 3. * p.h);
    back.children_mut()?.push(Arc::new(Node::new(tr("ui.pattern_repeats"), Kind::Rect { x: r.x0, y: r.y0, w: r.width(), h: r.height(), r: 0. }, vec![AppItem::fill(Paint::Pattern { id, xf: Affine::IDENTITY, fixed: false })])));
    (back.locked, back.opacity) = (true, 0.35);
    let mut l = Node::group(&p.name, p.nodes.clone(), true);
    l.id = new_id();
    t.layers = vec![Arc::new(back), Arc::new(l)];
    Some(t)
}
/// La mattonella com'è adesso nel suo documento di modifica.
pub fn tile_from(t: &Doc, id: Id) -> Option<Pattern> {
    let p = t.pattern(id)?;
    let b = t.boards.first()?.rect;
    let nodes = t.layers[1..].iter().filter(|l| l.visible).flat_map(|l| l.children().cloned().unwrap_or_default().into_iter().map(|c| {
        let xf = Affine::translate(-b.origin().to_vec2()) * l.xf * c.xf;
        if xf == c.xf { c } else { let mut c = (*c).clone(); c.xf = xf; Arc::new(c) }
    })).collect();
    Some(Pattern { id, name: p.name.clone(), w: b.width().max(0.01), h: b.height().max(0.01), nodes })
}
fn split(a: Affine) -> (f64, f64, Vec2) {
    let c = a.as_coeffs();
    (c[0].hypot(c[1]), c[1].atan2(c[0]).to_degrees(), a.translation())
}
#[derive(Default)]
pub struct Thumbs(HashMap<Id, (Pattern, egui::TextureHandle)>);
impl Thumbs {
    fn get(&mut self, ctx: &egui::Context, d: &Doc, p: &Pattern) -> egui::TextureId {
        if let Some((q, t)) = self.0.get(&p.id) { if q == p { return t.id() } }
        const N: usize = 44;
        // un paio di ripetizioni, così si riconosce il disegno
        let s = p.w.max(p.h) * 2.;
        let mut t = Doc::new(s, s);
        t.patterns = d.patterns.clone();
        let l = t.layers[0].id;
        ops::add(&mut t, l, Node::new("", Kind::Rect { x: 0., y: 0., w: s, h: s, r: 0. }, vec![AppItem::fill(Paint::Pattern { id: p.id, xf: Affine::IDENTITY, fixed: false })]));
        let k = N as f64 / s;
        let pm = crate::raster::render(&crate::scene::build(&t, k, Default::default()).cmds, Rect::new(0., 0., s, s), k, Some(Color::white()), &Default::default());
        let im = pm.map(|m| egui::ColorImage::from_rgba_premultiplied([m.width() as usize, m.height() as usize], m.data())).unwrap_or(egui::ColorImage::new([1, 1], Color32::GRAY));
        let h = ctx.load_texture("motivo", im, Default::default());
        let id = h.id();
        self.0.insert(p.id, (p.clone(), h));
        id
    }
}
impl App {
    pub fn pattern_from_selection(&mut self) {
        let s = self.t().sel.clone();
        let name = trf("ui.pattern_n", &[(self.t().doc.patterns.len() + 1).to_string()]);
        let Some(p) = from_objects(&self.t().doc, &s, &name) else { return self.say(tr("ui.pattern_select_first")) };
        self.raw_change(tr("ui.pattern_new"), |d| d.patterns.push(p));
        self.pn.tab1 = 1;
        self.say(tr("ui.pattern_created"));
    }
    /// Applica un motivo alla voce attiva (riempimento o contorno) degli oggetti scelti, o a ciò che si disegnerà.
    pub fn use_pattern(&mut self, id: Id) {
        let p = Paint::Pattern { id, xf: Affine::IDENTITY, fixed: false };
        self.set_paint(tr("ui.pattern"), p);
    }
    pub fn edit_pattern(&mut self, id: Id) {
        let uid = self.t().uid;
        if let Some(i) = self.tabs.iter().position(|t| t.pat == Some((uid, id))) { self.deco_finish(); self.cur = i; return self.cv.reset() }
        if let Some(d) = tile_doc(&self.t().doc, id) { self.open_pattern_tab(d, (uid, id)) }
    }
    /// Porta nel documento le modifiche fatte alla mattonella, mentre si lavora.
    pub fn sync_pattern(&mut self) {
        let t = self.t();
        let Some((uid, id)) = t.pat else { return };
        if t.pat_rev == t.rev { return }
        let Some(p) = tile_from(&t.doc, id) else { return };
        let same = t.doc.pattern(id) == Some(&p);
        let put = |d: &mut Doc| if let Some(q) = d.patterns.iter_mut().find(|q| q.id == id) { *q = p.clone() };
        let first = t.pat_rev == 0;
        let t = self.tab();
        if !same { put(&mut t.doc); t.rev += 1 }
        (t.pat_rev, t.dirty) = (t.rev, false);
        if same { return }
        let Some(o) = self.tabs.iter_mut().find(|t| t.uid == uid) else { return };
        if o.doc.pattern(id).is_none() { return }
        let before = o.doc.clone();
        put(&mut o.doc);
        // una sola voce di Annulla per tutta la sessione di modifica
        if first || o.undo.last().is_none_or(|u| u.0 != tr("ui.pattern_edit")) { o.push_undo(tr("ui.pattern_edit"), before) }
        o.rev += 1;
        o.dirty = true;
    }
    pub fn pattern_swatches(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.strong(tr("ui.patterns"));
        let v = self.t().doc.patterns.clone();
        let cur = self.active_paint().and_then(|p| if let Paint::Pattern { id, .. } = p { Some(id) } else { None });
        let (mut set, mut del, mut edit, mut name) = (None, None, None, None);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5., 5.);
            for p in &v {
                let tex = { let t = &self.tabs[self.cur]; self.thumbs.get(ui.ctx(), &t.doc, p) };
                let (r, resp) = ui.allocate_exact_size(vec2(40., 40.), Sense::click());
                ui.painter().image(tex, r, egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.)), Color32::WHITE);
                if cur == Some(p.id) || resp.hovered() { ui.painter().rect_stroke(r, 2., Line::new(2_f32, if cur == Some(p.id) { crate::dialogs::ACCENT } else { Color32::WHITE }), StrokeKind::Outside); }
                if resp.clicked() { set = Some(p.id) }
                if resp.double_clicked() { edit = Some(p.id) }
                resp.context_menu(|ui| {
                    let mut n = p.name.clone();
                    if ui.text_edit_singleline(&mut n).changed() { name = Some((p.id, n)) }
                    if ui.button(tr("ui.pattern_edit")).clicked() { edit = Some(p.id); ui.close_menu() }
                    if ui.button(tr("ui.delete")).clicked() { del = Some(p.id); ui.close_menu() }
                });
                resp.on_hover_text(trf("ui.pattern_tip", &[p.name.clone(), format!("{:.1}", p.w), format!("{:.1}", p.h)]));
            }
            ui.menu_button(tr("ui.pattern_add"), |ui| {
                for (i, n) in PRESETS.iter().enumerate() {
                    if ui.button(tr(n)).clicked() {
                        let p = preset(i, &self.cur_color_plain());
                        set = Some(p.id);
                        self.raw_change(tr("ui.pattern_new"), |d| d.patterns.push(p));
                        ui.close_menu();
                    }
                }
                ui.separator();
                if ui.add_enabled(!self.t().sel.is_empty(), egui::Button::new(tr("ui.pattern_from_selection"))).clicked() { self.pattern_from_selection(); ui.close_menu() }
            });
        });
        if v.is_empty() { ui.weak(tr("ui.pattern_help")); }
        if let Some(i) = set { self.use_pattern(i) }
        if let Some((i, n)) = name { self.raw_change(tr("ui.rename"), |d| if let Some(p) = d.patterns.iter_mut().find(|p| p.id == i) { p.name = n }) }
        if let Some(i) = edit { self.edit_pattern(i) }
        if let Some(i) = del {
            let n = self.raw_change(tr("ui.pattern_delete"), |d| remove(d, i));
            self.say(if n > 0 { trf("ui.pattern_deleted_used", &[n.to_string()]) } else { tr("ui.pattern_deleted").into() });
        }
    }
    /// Comandi del motivo nel pannello Gradiente.
    pub fn pattern_controls(&mut self, ui: &mut Ui, p: &mut Paint, bb: Rect, world: Affine) {
        let Paint::Pattern { id, xf, fixed } = p else { return };
        let (id, name) = (*id, self.t().doc.pattern(*id).map(|p| p.name.clone()).unwrap_or_default());
        ui.strong(name);
        let (s, a, o) = split(*xf);
        let (mut k, mut g, mut x, mut y) = (s * 100., (a * 1e4).round() / 1e4 + 0., o.x, o.y);
        let mut ch = false;
        ui.horizontal(|ui| {
            ui.label(tr("ui.scale"));
            ch |= ui.add(egui::DragValue::new(&mut k).range(0.1..=100_000.).suffix("%").speed(0.5).max_decimals(1)).changed();
            ui.label("°");
            ch |= ui.add(egui::DragValue::new(&mut g).speed(0.5).max_decimals(1)).changed();
        });
        ui.horizontal(|ui| {
            ui.label("X"); ch |= ui.add(egui::DragValue::new(&mut x).speed(0.2).max_decimals(2)).changed();
            ui.label("Y"); ch |= ui.add(egui::DragValue::new(&mut y).speed(0.2).max_decimals(2)).changed();
            if icons::button(ui, icons::RIGHT, 20., false, tr("ui.pattern_to_corner")).clicked() { let c: Point = if *fixed { world * bb.origin() } else { bb.origin() }; (x, y, ch) = (c.x, c.y, true) }
        });
        if ch && s > 1e-12 {
            // si conservano inclinazione e riflessione che il motivo ha già
            let rest = Affine::translate(-o) * *xf;
            *xf = Affine::translate((x, y)) * Affine::rotate((g - a).to_radians()) * Affine::scale(k / 100. / s) * rest;
        }
        let mut follow = !*fixed;
        if ui.checkbox(&mut follow, tr("ui.pattern_follow")).on_hover_text(tr("ui.pattern_follow_hint")).changed() {
            *xf = if follow { world.inverse() * *xf } else { world * *xf };
            *fixed = !follow;
        }
        if ui.button(tr("ui.pattern_edit")).clicked() { self.edit_pattern(id) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Proof;
    use crate::scene;
    fn doc(p: Pattern, xf: Affine, f: impl Fn(&mut Node)) -> (Doc, Id) {
        let mut d = Doc::new(200., 200.);
        let l = d.layers[0].id;
        let mut n = Node::new("r", Kind::Rect { x: 20., y: 20., w: 160., h: 160., r: 0. }, vec![AppItem::fill(Paint::Pattern { id: p.id, xf, fixed: false })]);
        f(&mut n);
        d.patterns.push(p);
        let id = ops::add(&mut d, l, n);
        (d, id)
    }
    fn px(d: &Doc, k: f64) -> tiny_skia::Pixmap { crate::raster::render(&scene::build(d, k, Proof::Off).cmds, d.boards[0].rect, k, Some(Color::white()), &Proof::Off).unwrap() }
    fn solid_tile(c: Color) -> Pattern { Pattern { id: 7, name: "t".into(), w: 13.37, h: 9.1, nodes: vec![Arc::new(Node::new("", Kind::Rect { x: 0., y: 0., w: 13.37, h: 9.1, r: 0. }, vec![AppItem::fill(Paint::Solid(c))]))] } }
    #[test]
    fn no_seams_at_any_zoom() {
        for k in [0.75, 1., 1.25, 1.5, 4.] { for a in [0f64, 37.] {
            let (d, _) = doc(solid_tile(Color::black()), Affine::translate((-31.3, -7.7)) * Affine::rotate(a.to_radians()), |_| ());
            let p = px(&d, k);
            for y in (25. * k) as u32..(175. * k) as u32 { for x in (25. * k) as u32..(175. * k) as u32 { assert_eq!(p.pixel(x, y).unwrap().red(), 0, "fessura a {k} in {x},{y}") } }
        } }
    }
    #[test]
    fn guards() {
        for (w, h, s) in [(0., 0., 1.), (10., 10., 1e-9), (10., 10., 0.001), (f64::NAN, 5., 1.), (1e-5, 1e-5, 1.), (10., 10., 1e9)] {
            let mut p = preset(0, &Color::black());
            (p.w, p.h) = (w, h);
            let t = std::time::Instant::now();
            let (d, _) = doc(p, Affine::scale(s), |_| ());
            px(&d, 1.);
            crate::svg_out::export(&d, None, None);
            assert!(t.elapsed().as_secs() < 5, "{w} {h} {s}");
        }
        // un motivo minuscolo lascia il suo tono medio, non il vuoto
        let (d, _) = doc(preset(2, &Color::black()), Affine::scale(0.0005), |_| ());
        let v = px(&d, 1.).pixel(100, 100).unwrap().red();
        assert!((100..160).contains(&v), "{v}");
    }
    #[test]
    fn cycles_stop() {
        let (mut a, mut b) = (preset(0, &Color::black()), preset(1, &Color::black()));
        let sq = |id| Arc::new(Node::new("", Kind::Rect { x: 0., y: 0., w: 8., h: 8., r: 0. }, vec![AppItem::fill(Paint::Pattern { id, xf: Affine::scale(0.2), fixed: false })]));
        a.nodes.push(sq(a.id));
        a.nodes.push(sq(b.id));
        b.nodes.push(sq(a.id));
        let (mut d, _) = doc(a, Affine::IDENTITY, |_| ());
        d.patterns.push(b);
        px(&d, 1.);
        crate::svg_out::export(&d, None, None);
        assert_eq!(d.used_patterns(&d.layers).len(), 2);
    }
    #[test]
    fn edit_delete_and_follow() {
        let (mut d, id) = doc(solid_tile(Color::rgb(1., 0., 0.)), Affine::IDENTITY, |_| ());
        let red = |d: &Doc| { let p = px(d, 1.).pixel(100, 100).unwrap(); (p.red(), p.green()) };
        assert_eq!(red(&d), (255, 0));
        // cambiare la mattonella cambia chi la usa, anche con la memoria dei disegni già fatti
        let cache = scene::Cache::default();
        let build = |d: &Doc| scene::Ctx::new(d, 1., Proof::Off, &cache).build().cmds;
        build(&d);
        let mut t = tile_doc(&d, 7).unwrap();
        let k = t.layers[1].children().unwrap()[0].id;
        t.edit(k, |n| *n.style[0].paint_mut() = Paint::Solid(Color::rgb(0., 1., 0.)));
        d.patterns[0] = tile_from(&t, 7).unwrap();
        let p = crate::raster::render(&build(&d), d.boards[0].rect, 1., None, &Proof::Off).unwrap().pixel(100, 100).unwrap();
        assert_eq!((p.red(), p.green()), (0, 255));
        // eliminarla lascia il colore, e nessun riferimento vuoto
        assert_eq!(remove(&mut d, 7), 1);
        assert!(d.patterns.is_empty() && matches!(d.node(id).unwrap().style[0].paint(), Paint::Solid(_)));
        assert!(red(&d).0 < 4 && red(&d).1 > 250);
        // fermo sulla pagina: spostando l'oggetto il disegno non si muove
        let (mut d, id) = doc(preset(1, &Color::black()), Affine::IDENTITY, |n| if let Paint::Pattern { fixed, .. } = n.style[0].paint_mut() { *fixed = true });
        let a = px(&d, 1.);
        ops::transform(&mut d, &[id], Affine::translate((0., 5.)));
        let b = px(&d, 1.);
        assert!((60..140).all(|y| a.pixel(100, y) == b.pixel(100, y)));
    }
    #[test]
    fn plates_and_svg() {
        let spot = Color { space: Space::Spot("Tinta & <Oro>".into(), [0., 0.2, 1., 0.], 1.), a: 1. };
        let mut p = preset(1, &spot);
        p.name = "righe \"è\" & <b>".into();
        let id = p.id;
        let (mut d, _) = doc(p, Affine::rotate(0.6), |_| ());
        let plate = |d: &Doc, p: Proof| { let m = crate::raster::render(&scene::build(d, 1., p.clone()).cmds, d.boards[0].rect, 1., Some(Color::white()), &p).unwrap(); m.data().chunks_exact(4).filter(|c| c[0] < 40).count() };
        assert!(plate(&d, Proof::SpotPlate("Tinta & <Oro>".into())) > 5000);
        assert_eq!(plate(&d, Proof::Plate(3)), 0);
        assert_eq!(crate::app::spots(&d).len(), 1);
        let pdf = crate::pdf::export(&d, &scene::build(&d, 4., Proof::Off), crate::pdf::Opts { cmyk: true, marks: false, bleed: 0. });
        assert!(pdf.windows(10).any(|w| w == b"Separation"));
        // fittissimo: nell'SVG diventa un vero <pattern>, con ID propri per ogni file
        if let Paint::Pattern { xf, .. } = Arc::make_mut(&mut d.layers[0]).children_mut().map(|c| Arc::make_mut(&mut c[0]).style[0].paint_mut()).unwrap() { *xf = Affine::scale(0.02) }
        let mut e = d.clone();
        e.boards[0].name = "altro".into();
        let q = preset(0, &Color::black());
        if let Paint::Pattern { id, .. } = Arc::make_mut(&mut e.layers[0]).children_mut().map(|c| Arc::make_mut(&mut c[0]).style[0].paint_mut()).unwrap() { *id = q.id }
        e.patterns.push(q);
        let ids = |s: &str| roxmltree::Document::parse(s).unwrap().descendants().filter(|n| n.tag_name().name() == "pattern").map(|n| n.attribute("id").unwrap().to_string()).collect::<Vec<_>>();
        let (a, b) = (ids(&crate::svg_out::export(&d, None, None)), ids(&crate::svg_out::export(&e, None, None)));
        assert!(!a.is_empty() && !b.is_empty() && a != b);
        // salvato e riaperto resta un motivo
        let s = crate::svg_out::export(&d, Some(&Default::default()), None);
        let r = crate::svg_out::restore(&s).unwrap().unwrap().doc;
        assert_eq!(r.pattern(id), d.pattern(id));
        assert_eq!(r, d);
    }
}
