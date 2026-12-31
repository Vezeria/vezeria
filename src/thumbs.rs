//! Pannello Livelli: miniatura di ogni riga e oggetto che si accende sulla tela quando il mouse passa sulla sua riga.
use crate::app::*;
use crate::color::Proof;
use crate::model::*;
use crate::{ops, raster, scene};
use egui::Color32;
use kurbo::{Affine, BezPath, Point, Rect, Shape};
use std::collections::HashMap;
use std::sync::{mpsc, Arc};

pub const W: f32 = 36.;
pub const H: f32 = 26.;

/// Da cosa dipende una miniatura: l'oggetto, come è girato, e la revisione del documento se guarda anche altro.
#[derive(Clone)]
struct Key { node: Arc<Node>, turn: [f64; 4], page: Option<Rect>, rev: Option<u64>, px: u32 }
impl PartialEq for Key { fn eq(&self, o: &Key) -> bool { Arc::ptr_eq(&self.node, &o.node) && self.turn == o.turn && self.page == o.page && self.rev == o.rev && self.px == o.px } }
struct Thumb { key: Key, tex: Option<(egui::TextureHandle, bool)> }
#[derive(Default)]
pub struct Thumbs {
    map: HashMap<Id, Thumb>,
    /// miniature in arrivo: le disegna un altro processore, il pannello non aspetta
    rx: Option<mpsc::Receiver<(Id, egui::ColorImage, bool)>>,
    want: Vec<(Id, Key, Affine)>,
}
/// Il disegno dipende anche da altri oggetti o dai motivi del documento?
fn loose(n: &Node) -> bool {
    n.styles().into_iter().flatten().any(|s| matches!(s.paint(), Paint::Pattern { .. })) || match &n.kind {
        Kind::Clone(_) => true,
        Kind::Text(t) => t.on_path.is_some(),
        Kind::Graph(g) => g.nodes.iter().any(|n| n.object.is_some()),
        Kind::Net(n) => n.faces.iter().any(|f| matches!(f.paint, Some(Paint::Pattern { .. }))),
        Kind::Blend { a, b, .. } => loose(a) || loose(b),
        _ => n.children().is_some_and(|c| c.iter().any(|c| loose(c))),
    }
}
fn leaves(n: &Node) -> usize { n.children().map_or(1, |c| c.iter().map(|c| leaves(c)).sum()) }
/// Una linea sottile in un disegno grande sparirebbe: nella miniatura è larga almeno `min`.
fn thicken(n: &mut Arc<Node>, w: Affine, min: f64) {
    let n = Arc::make_mut(n);
    let w = w * n.xf;
    let k = w.determinant().abs().sqrt().max(1e-9);
    for s in &mut n.style { if let Look::Stroke(s) = &mut s.look { if s.width > 0. && s.width * k < min { s.width = min / k; s.dash.clear() } } }
    if let Some(c) = n.children_mut() { c.iter_mut().for_each(|c| thicken(c, w, min)) }
}
/// Disegna da solo un oggetto, ingrandito quanto basta a riempire la miniatura, oppure un livello al suo posto nella pagina.
/// Il secondo valore dice se serve un fondo scuro, perché l'oggetto è chiaro.
fn draw(d: &Doc, n: &Arc<Node>, parent: Affine, page: Option<Rect>, size: (u32, u32)) -> Option<(egui::ColorImage, bool)> {
    let mut n = n.clone();
    // anche ciò che è nascosto si deve poter riconoscere
    if !n.visible { Arc::make_mut(&mut n).visible = true }
    let (w, h) = (size.0 as f64, size.1 as f64);
    let fit = |r: Rect| (w / r.width().max(1e-6)).min(h / r.height().max(1e-6)).min(1e6);
    let cache = scene::Cache::default();
    let emit = |n: &Arc<Node>, k: f64| { let mut c = vec![]; scene::Ctx::new(d, k, Proof::Off, &cache).emit(n, parent, &mut c, 0); c };
    let rough = page.unwrap_or_else(|| (parent * n.xf).transform_rect_bbox(scene::local_bounds(d, &n)));
    if page.is_none() && leaves(&n) <= 60 { thicken(&mut n, parent, 1.2 / fit(rough)) }
    let c = emit(&n, fit(rough));
    if !c.iter().any(|c| matches!(c, scene::Cmd::Draw(_))) { return None }
    let own = scene::cmds_bounds(&c);
    // un livello con tutto fuori dalla pagina si vedrebbe vuoto
    let r = page.filter(|p| p.intersect(own).area() > 0.).unwrap_or(own);
    if !r.is_finite() { return None }
    let k = fit(r) * if page.is_some() { 1. } else { 0.92 };
    let r = Rect::from_center_size(r.center(), (w / k, h / k));
    let pm = raster::render(&c, r, k, None, &Proof::Off)?;
    // luminosità media di ciò che è disegnato
    // l'ombra e le sfumature dei bordi non contano: un testo bianco con l'ombra resta un testo bianco
    let top = pm.data().chunks_exact(4).map(|p| p[3]).max().unwrap_or(0);
    let (l, a) = pm.data().chunks_exact(4).filter(|p| p[3] as u32 * 10 >= top as u32 * 9).fold((0u64, 0u64), |s, p| (s.0 + (p[0] as u64 * 3 + p[1] as u64 * 6 + p[2] as u64) / 10, s.1 + p[3] as u64));
    Some((egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data()), a > 0 && l * 100 > a * 86))
}
impl Thumbs {
    /// Miniatura pronta, se c'è, e se va su fondo scuro. Se manca o è vecchia la mette in coda.
    pub fn get(&mut self, t: &Tab, n: &Arc<Node>, ppp: f32) -> Option<(egui::TextureId, bool)> {
        let layer = n.is_layer();
        let parent = t.doc.parent_world(n.id);
        let c = parent.as_coeffs();
        let old = self.map.get(&n.id);
        let same = old.is_some_and(|o| Arc::ptr_eq(&o.key.node, n));
        // l'oggetto è quello di prima: se guardava altro lo dice già la chiave vecchia
        let far = if same { old.is_some_and(|o| o.key.rev.is_some()) } else { loose(n) };
        let key = Key { node: n.clone(), turn: [c[0], c[1], c[2], c[3]], page: layer.then(|| t.doc.bounds()), rev: far.then_some(t.rev), px: (ppp * 100.) as u32 };
        if old.is_none_or(|o| o.key != key) { self.want.push((n.id, key, parent)) }
        old.and_then(|o| o.tex.as_ref()).map(|t| (t.0.id(), t.1))
    }
    /// Raccoglie le miniature finite e fa partire quelle chieste in questo fotogramma.
    pub fn work(&mut self, ctx: &egui::Context, d: &Doc) {
        if let Some(rx) = &self.rx {
            loop {
                match rx.try_recv() {
                    Ok((id, im, dark)) => if let Some(t) = self.map.get_mut(&id) { t.tex = Some((ctx.load_texture("miniatura", im, Default::default()), dark)) },
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => { self.rx = None; break }
                }
            }
        }
        let mut want = std::mem::take(&mut self.want);
        // mentre si trascina il disegno cambia di continuo: si rifà alla fine
        if ctx.input(|i| i.pointer.any_down()) { want.retain(|w| !self.map.contains_key(&w.0)) }
        if want.is_empty() || self.rx.is_some() { return }
        if self.map.len() > 5000 { self.map.clear() }
        for (id, k, _) in &want {
            let tex = self.map.remove(id).and_then(|t| t.tex);
            self.map.insert(*id, Thumb { key: k.clone(), tex });
        }
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let (d, ctx) = (d.clone(), ctx.clone());
        std::thread::spawn(move || {
            for (id, k, parent) in want {
                let ppp = k.px as f32 / 100.;
                let size = ((W * ppp).round().max(1.) as u32, (H * ppp).round().max(1.) as u32);
                let (im, dark) = draw(&d, &k.node, parent, k.page, size).unwrap_or((egui::ColorImage::new([1, 1], Color32::TRANSPARENT), false));
                if tx.send((id, im, dark)).is_err() { return }
                ctx.request_repaint();
            }
            drop(tx);
            ctx.request_repaint();
        });
    }
}

/// Oggetto acceso sulla tela: bordi e, se è pieno, superficie, in coordinate del documento.
#[derive(Default)]
pub struct Glow { of: (Id, u64), pub shapes: Vec<(BezPath, Option<scene::Mesh>)> }
/// Contorno di ciò che sta dentro `id`: di un gruppo o di un livello la sagoma complessiva, non ogni pezzo. Con troppi oggetti basta il riquadro.
fn outlines(d: &Doc, id: Id) -> Vec<(BezPath, Option<scene::Mesh>)> {
    fn rec(d: &Doc, n: &Node, w: Affine, o: &mut Vec<(BezPath, Option<scene::Mesh>)>, left: &mut usize) -> bool {
        let w = w * n.xf;
        if let Some(c) = n.children() { return c.iter().filter(|c| c.visible).all(|c| rec(d, c, w, o, left)) }
        let b = scene::node_path(d, n).filter(|b| !b.elements().is_empty()).unwrap_or_else(|| scene::local_bounds(d, n).to_path(0.1));
        if b.elements().len() > *left || o.len() > 400 { return false }
        *left -= b.elements().len();
        let b = w * b;
        let full = n.style.iter().any(|s| s.visible && !matches!(s.look, Look::Stroke(_))) || matches!(n.kind, Kind::Image(_) | Kind::Net(_));
        let r = b.bounding_box();
        let m = full.then(|| scene::tessellate(&b, false, r.width().max(r.height()) * 1e-3));
        o.push((b, m));
        true
    }
    let Some((n, p)) = d.find(id) else { return vec![] };
    let mut o = vec![];
    if rec(d, n, p, &mut o, &mut 6000) {
        if o.len() < 2 { return o }
        let (full, thin): (Vec<_>, Vec<_>) = o.into_iter().partition(|s| s.1.is_some());
        let all: crate::geom::Poly = full.iter().flat_map(|s| crate::geom::to_poly(&s.0, false)).collect();
        let all = crate::geom::components(&all).into_iter().flatten().collect();
        let b = crate::geom::poly_path(&all);
        let size = b.bounding_box();
        let one = (!b.elements().is_empty()).then(|| { let m = scene::tessellate(&b, false, size.width().max(size.height()) * 1e-3); (b, Some(m)) });
        return one.into_iter().chain(thin).collect();
    }
    ops::world_bounds(d, id).map(|r| vec![(r.to_path(0.1), None)]).unwrap_or_default()
}
impl App {
    /// Tiene pronto ciò che si accende per la riga sotto il mouse.
    pub fn glow_update(&mut self) {
        let Some(id) = self.pn.over else { return };
        let k = (id, self.t().rev);
        if self.pn.glow.of != k || self.pn.glow.shapes.is_empty() { self.pn.glow = Glow { of: k, shapes: outlines(&self.t().doc, id) } }
    }
    pub fn glow_mesh(m: &scene::Mesh, c: Color32, at: impl Fn(Point) -> egui::Pos2) -> egui::Shape {
        let mut o = egui::Mesh::default();
        for v in &m.v { o.colored_vertex(at(Point::new(v[0] as f64, v[1] as f64)), c) }
        o.indices = m.i.clone();
        egui::Shape::mesh(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x: f64, y: f64, w: f64, h: f64, c: Color) -> Node { Node::new("r", Kind::Rect { x, y, w, h, r: 0. }, vec![AppItem::fill(Paint::Solid(c))]) }
    fn covered(im: &egui::ColorImage) -> usize { im.pixels.iter().filter(|p| p.a() > 128).count() }
    #[test]
    fn a_thumbnail_shows_only_its_row() {
        let mut d = Doc::new(1000., 600.);
        let l = d.layers[0].id;
        let red = ops::add(&mut d, l, rect(900., 500., 36., 26., Color::rgb8(255, 0, 0)));
        ops::add(&mut d, l, rect(0., 0., 1000., 600., Color::rgb8(0, 0, 255)));
        let see = |d: &Doc, id: Id, page: Option<Rect>| { let (n, p) = d.find(id).unwrap(); draw(d, n, p, page, (72, 52)) };
        // piccolo e coperto da un altro: nella miniatura si vede grande e da solo
        let (im, dark) = see(&d, red, None).unwrap();
        assert!(!dark && im.size == [72, 52] && covered(&im) > 72 * 52 * 7 / 10);
        assert!(im.pixels.iter().all(|p| p.b() == 0));
        // il livello sta al suo posto nella pagina
        let page = Some(d.bounds());
        assert!(covered(&see(&d, l, page).unwrap().0) > 72 * 40);
        let l2 = Node::group("due", vec![Arc::new(rect(500., 0., 500., 600., Color::rgb8(255, 255, 255)))], true);
        let i2 = l2.id;
        d.layers.push(l2.into());
        let (im, dark) = see(&d, i2, page).unwrap();
        // bianco su fondo scuro, solo nella metà destra
        assert!(dark && im[(10, 26)].a() == 0 && im[(60, 26)].a() == 255);
        // bianco con un'ombra nera: il fondo resta scuro
        let mut n = rect(100., 100., 200., 12., Color::white());
        n.shadow = Some(Shadow { dx: 1., dy: 1., blur: 6., color: Color::black(), spread: 0., soft: false });
        let t = ops::add(&mut d, l, n);
        assert!(see(&d, t, None).unwrap().1);
        ops::delete(&mut d, &[t]);
        // nascosto si vede lo stesso; un livello vuoto non dà niente
        d.edit(red, |n| n.visible = false);
        assert!(covered(&see(&d, red, None).unwrap().0) > 2000);
        let e = Node::group("vuoto", vec![], true);
        let ie = e.id;
        d.layers.push(e.into());
        assert!(see(&d, ie, page).is_none());
        // una linea sottilissima in un disegno enorme si vede ancora
        let mut n = Node::new("l", Kind::Path(vec![SubPath { nodes: [(0., 0.), (9000., 6000.)].map(|p| PNode::corner(p.into())).to_vec(), closed: false }]), vec![AppItem::stroke(Stroke::new(Color::black(), 0.5))]);
        n.xf = Affine::scale(2.);
        let i = ops::add(&mut d, l, n);
        assert!(covered(&see(&d, i, None).unwrap().0) > 40);
    }
    #[test]
    fn what_lights_up() {
        let mut d = Doc::new(1000., 600.);
        let l = d.layers[0].id;
        let a = ops::add(&mut d, l, rect(10., 10., 50., 50., Color::black()));
        let b = ops::add(&mut d, l, rect(100., 10., 50., 50., Color::black()));
        ops::transform(&mut d, &[b], Affine::translate((0., 100.)));
        assert_eq!((outlines(&d, a).len(), outlines(&d, l).len(), outlines(&d, 0).len()), (1, 1, 0));
        // il livello: una sagoma sola che copre i due quadrati staccati
        assert_eq!(outlines(&d, l)[0].0.area().abs().round(), 5000.);
        assert_eq!(outlines(&d, b)[0].0.bounding_box(), Rect::new(100., 110., 150., 160.));
        assert!(outlines(&d, b)[0].1.is_some());
        // tantissimi oggetti: il riquadro basta
        for i in 0..900 { ops::add(&mut d, l, rect(i as f64, 0., 5., 5., Color::black())); }
        assert_eq!(outlines(&d, l).len(), 1);
    }
}
