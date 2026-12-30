//! Accosta: i punti di una figura quasi appoggiati ai bordi di un'altra ci finiscono sopra con esattezza.
use crate::app::*;
use crate::constraints;
use crate::i18n::{tr, trf};
use crate::model::*;
use crate::ops;
use crate::scene;
use kurbo::{Affine, Line, ParamCurve, ParamCurveNearest, PathSeg, Point, Rect, Shape};
use std::sync::Arc;

/// Punto da spostare: posizione fra i punti della figura, da dove e dove, nel documento.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub k: usize,
    pub from: Point,
    pub to: Point,
}
const SAME: f64 = 1e-9;
const SHAPE: &str = "ui.flush_needs_shape";

/// Bordi e spigoli delle altre figure visibili vicine a `near`.
fn edges(d: &Doc, id: Id, near: Rect) -> (Vec<PathSeg>, Vec<Point>) {
    fn rec(d: &Doc, v: &[Arc<Node>], a: Affine, id: Id, near: Rect, s: &mut Vec<PathSeg>, p: &mut Vec<Point>) {
        for n in v.iter().filter(|n| n.visible && n.id != id) {
            let w = a * n.xf;
            if let Some(c) = n.children() { rec(d, c, w, id, near, s, p); continue }
            let b = match &n.kind { Kind::Net(net) => Some(net.edges_path()), _ => scene::node_path(d, n) };
            let Some(b) = b.filter(|b| !b.elements().is_empty()).map(|b| w * b) else { continue };
            for g in b.segments() {
                let r = g.bounding_box();
                if r.x0 > near.x1 || near.x0 > r.x1 || r.y0 > near.y1 || near.y0 > r.y1 { continue }
                p.extend([g.start(), g.end()]);
                s.push(g);
            }
        }
    }
    let (mut s, mut p) = (vec![], vec![]);
    rec(d, &d.layers, Affine::IDENTITY, id, near, &mut s, &mut p);
    (s, p)
}
/// Lato dritto, qualunque sia il modo in cui è scritto.
fn straight(s: &PathSeg) -> Option<Line> {
    let l = Line::new(s.start(), s.end());
    let u = l.p1 - l.p0;
    if u.hypot() < SAME { return None }
    let flat = |p: Point| u.cross(p - l.p0).abs() / u.hypot() < 1e-7 * u.hypot().max(1.);
    match s { PathSeg::Line(_) => true, PathSeg::Quad(q) => flat(q.p1), PathSeg::Cubic(c) => flat(c.p1) && flat(c.p2) }.then_some(l)
}
fn on(l: &Line, p: Point) -> Point {
    let u = l.p1 - l.p0;
    l.p0 + u * (u.dot(p - l.p0) / u.hypot2())
}
/// Cosa si sposterebbe con una distanza `tol`. Il documento restituito ha già la figura in forma di nodi.
pub fn plan(d: &Doc, id: Id, tol: f64) -> Result<(Doc, Vec<Move>), &'static str> {
    let n = d.node(id).ok_or(SHAPE)?;
    if n.children().is_some() || !n.effects.is_empty() || n.extrude.is_some() || n.fold.is_some()
        || matches!(n.kind, Kind::Image(_) | Kind::Text(_) | Kind::Clone(_) | Kind::Graph(_) | Kind::Chart(_) | Kind::Blend { .. }) { return Err(SHAPE) }
    let mut e = d.clone();
    if !matches!(n.kind, Kind::Path(_) | Kind::Net(_)) { ops::to_path(&mut e, &[id]) }
    let (n, w) = (e.node(id).ok_or(SHAPE)?, e.world(id));
    if w.determinant().abs() < 1e-12 { return Err(SHAPE) }
    let pts: Vec<Point> = constraints::points(n).into_iter().map(|p| w * p).collect();
    let bb = pts.iter().map(|p| Rect::from_points(*p, *p)).reduce(|a, b| a.union(b)).ok_or(SHAPE)?;
    // su una figura minuscola la stessa distanza non è più un'inezia
    let tol = tol.min(bb.width().max(bb.height()) * 0.05);
    if tol <= SAME { return Ok((e, vec![])) }
    let (segs, corners) = edges(d, id, bb.inflate(tol, tol));
    // None: libero; Some: già al suo posto, o dove deve andare
    let mut to: Vec<Option<Point>> = vec![None; pts.len()];
    for (k, p) in pts.iter().enumerate() {
        // due nodi diversi della figura non devono finire nello stesso punto
        let free = |q: Point, to: &[Option<Point>]| (0..pts.len()).all(|j| j == k || (pts[j] - *p).hypot() < SAME || (to[j].unwrap_or(pts[j]) - q).hypot() > SAME);
        let corner = corners.iter().map(|c| ((*c - *p).hypot(), *c)).filter(|c| c.0 <= tol).min_by(|a, b| a.0.total_cmp(&b.0)).map(|c| c.1);
        let edge = || segs.iter().map(|s| { let r = s.nearest(*p, 1e-10); (r.distance_sq.sqrt(), match s { PathSeg::Line(l) => on(l, *p), _ => s.eval(r.t) }, r.t) }).filter(|c| c.0 <= tol)
            .min_by(|a, b| a.0.total_cmp(&b.0)).map(|c| c.1);
        // uno spigolo vicino vince sul bordo: così gli angoli combaciano
        to[k] = corner.filter(|q| free(*q, &to)).or_else(|| edge().filter(|q| free(*q, &to)));
    }
    // un lato che sporge oltre quello vicino: gli estremi sono lontani, ma il lato gli corre accanto
    let sides: Vec<(usize, usize)> = match &n.kind {
        Kind::Net(net) => (0..net.edges.len()).filter(|i| crate::net::is_straight(net, *i)).map(|i| (net.edges[i].a, net.edges[i].b)).collect(),
        Kind::Path(s) => {
            let (mut o, mut k) = (vec![], 0);
            for s in s {
                let l = s.nodes.len();
                o.extend((0..if s.closed { l } else { l.saturating_sub(1) }).filter(|i| straight(&PathSeg::Cubic(kurbo::CubicBez::new(s.nodes[*i].p, s.nodes[*i].hout, s.nodes[(i + 1) % l].hin, s.nodes[(i + 1) % l].p))).is_some()).map(|i| (k + i, k + (i + 1) % l)));
                k += l;
            }
            o
        }
        _ => vec![],
    };
    for (a, b) in sides {
        if to[a].is_some() || to[b].is_some() { continue }
        let (p, q) = (pts[a], pts[b]);
        let best = segs.iter().filter_map(straight).filter_map(|l| {
            let (x, y) = (on(&l, p), on(&l, q));
            let u = l.p1 - l.p0;
            let at = |p: Point| u.dot(p - l.p0) / u.hypot2();
            let (s, t) = (at(p), at(q));
            let (lo, hi) = (s.min(t).max(0.), s.max(t).min(1.));
            // devono correre fianco a fianco per un tratto, non solo sfiorarsi
            if (hi - lo) * u.hypot() < tol * 2. { return None }
            let side = |p: Point| u.cross(p - l.p0) / u.hypot();
            let mid = |v: f64| side(p) + (side(q) - side(p)) * (v - s) / (t - s);
            let near = mid(lo).abs().max(mid(hi).abs());
            let far = side(p).abs().max(side(q).abs());
            (near <= tol && far <= tol * 2.).then_some((far, x, y))
        }).min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, x, y)) = best { (to[a], to[b]) = (Some(x), Some(y)) }
    }
    let v = to.iter().enumerate().filter_map(|(k, t)| t.filter(|t| (*t - pts[k]).hypot() > SAME).map(|t| Move { k, from: pts[k], to: t })).collect();
    Ok((e, v))
}
/// Accosta la figura. Restituisce quanti punti si sono spostati.
pub fn snap(d: &mut Doc, id: Id, tol: f64) -> Result<usize, &'static str> {
    let (mut e, v) = plan(d, id, tol)?;
    if v.is_empty() { return Ok(0) }
    let inv = e.world(id).inverse();
    let sharp = d.node(id).is_some_and(|n| matches!(n.kind, Kind::Rect { r, .. } if r == 0.) && n.corners.r == 0.);
    e.edit(id, |n| {
        match &mut n.kind {
            Kind::Path(s) => {
                let mut all: Vec<&mut PNode> = s.iter_mut().flat_map(|s| &mut s.nodes).collect();
                for m in &v {
                    let q = inv * m.to;
                    let g = q - all[m.k].p;
                    all[m.k].shift(g);
                    all[m.k].p = q;
                }
            }
            Kind::Net(net) => for m in &v { let g = inv * m.to - net.verts[m.k]; net.move_vert(m.k, g) },
            _ => {}
        }
        // un rettangolo rimasto tale resta un rettangolo
        if let (true, Kind::Path(s)) = (sharp, &n.kind) {
            let p: Vec<Point> = s.iter().flat_map(|s| &s.nodes).map(|n| n.p).collect();
            if let Some(r) = p.iter().map(|p| Rect::from_points(*p, *p)).reduce(|a, b| a.union(b)) {
                let side = |p: &Point| ((p.x - r.x0).abs() < SAME || (p.x - r.x1).abs() < SAME) && ((p.y - r.y0).abs() < SAME || (p.y - r.y1).abs() < SAME);
                if p.len() == 4 && r.area() > 0. && p.iter().all(side) { n.kind = Kind::Rect { x: r.x0, y: r.y0, w: r.width(), h: r.height(), r: 0. } }
            }
        }
    });
    *d = e;
    Ok(v.len())
}

/// Ultima figura esaminata con il puntatore sopra.
pub struct Hover {
    key: Option<(Id, Id, u64, u64)>,
    pub moves: Result<Vec<Move>, &'static str>,
}
impl Default for FlushState { fn default() -> Self { FlushState { tol: 2., hover: Hover { key: None, moves: Ok(vec![]) } } } }
pub struct FlushState {
    /// distanza, in unità del documento, sotto cui un punto è "quasi" sul bordo
    pub tol: f64,
    pub hover: Hover,
}
impl App {
    pub fn flush_over(&mut self, id: Option<Id>) {
        let (uid, rev, tol) = (self.t().uid, self.t().rev, self.cv.flush.tol);
        let key = id.map(|i| (uid, i, rev, tol.to_bits()));
        if self.cv.flush.hover.key == key { return }
        let moves = match id { Some(i) => plan(&self.t().doc, i, tol).map(|p| p.1), None => Ok(vec![]) };
        self.cv.flush.hover = Hover { key, moves };
    }
    /// Figura sotto il puntatore, con cosa farebbe un clic.
    pub fn flush_info(&self) -> Option<(Id, String, &[Move])> {
        let h = &self.cv.flush.hover;
        let id = h.key?.1;
        Some(match &h.moves {
            Err(e) => (id, tr(e).into(), &[]),
            Ok(v) if v.is_empty() => (id, tr("ui.flush_nothing").into(), &[]),
            Ok(v) => (id, trf("ui.flush_will", &[v.len().to_string()]), v),
        })
    }
    pub fn flush_click(&mut self, id: Id) {
        let mut d = self.t().doc.clone();
        match snap(&mut d, id, self.cv.flush.tol) {
            Ok(0) => self.say(tr("ui.flush_nothing")),
            Ok(n) => {
                self.change(tr("tool.flush"), |x| *x = d);
                self.say(trf("ui.flush_done", &[n.to_string()]));
            }
            Err(e) => self.say(tr(e)),
        }
        self.tab().sel = vec![id];
        self.tab().nsel.clear();
        self.pn.item = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn st() -> Style { vec![AppItem::fill(Paint::Solid(Color::black()))] }
    fn rect(x: f64, y: f64, w: f64, h: f64) -> Node { Node::new("r", Kind::Rect { x, y, w, h, r: 0. }, st()) }
    fn poly(p: &[(f64, f64)]) -> Node { Node::new("p", Kind::Path(vec![SubPath { nodes: p.iter().map(|p| PNode::corner((*p).into())).collect(), closed: true }]), st()) }
    fn doc(v: Vec<Node>) -> (Doc, Vec<Id>) {
        let mut d = Doc::new(2000., 2000.);
        let l = d.layers[0].id;
        let ids = v.into_iter().map(|n| ops::add(&mut d, l, n)).collect();
        (d, ids)
    }
    fn at(d: &Doc, id: Id) -> Vec<Point> { let w = d.world(id); constraints::points(d.node(id).unwrap()).into_iter().map(|p| w * p).collect() }
    fn close(a: Point, b: (f64, f64)) -> bool { (a - Point::from(b)).hypot() < 1e-9 }
    #[test]
    fn a_roof_lands_on_the_walls() {
        // staccato, sovrapposto, storto
        for (l, r) in [(-0.5, -0.5), (0.5, 0.5), (1.2, -0.7)] {
            let (mut d, v) = doc(vec![rect(520., 300., 490., 700.), poly(&[(520.3, 300. + l), (765., 130.), (1009.6, 300. + r)])]);
            assert_eq!(snap(&mut d, v[1], 2.), Ok(2));
            let p = at(&d, v[1]);
            assert!(close(p[0], (520., 300.)) && close(p[1], (765., 130.)) && close(p[2], (1010., 300.)), "{p:?}");
            // rifarlo non cambia niente, e il palazzo non si è mosso
            assert_eq!(snap(&mut d, v[1], 2.), Ok(0));
            assert!(matches!(d.node(v[0]).unwrap().kind, Kind::Rect { x, w, .. } if x == 520. && w == 490.));
            // ora Buca non lo tocca e Unisci lo prende
            assert!(ops::with_above(&mut d.clone(), v[0], crate::geom::Op::Difference).is_err());
            assert!(ops::with_above(&mut d, v[0], crate::geom::Op::Union).is_ok());
        }
    }
    #[test]
    fn eaves_wider_than_the_wall() {
        let (mut d, v) = doc(vec![rect(520., 300., 490., 700.), poly(&[(480., 299.4), (765., 130.), (1050., 299.4)])]);
        assert_eq!(snap(&mut d, v[1], 2.), Ok(2));
        let p = at(&d, v[1]);
        assert!(close(p[0], (480., 300.)) && close(p[2], (1050., 300.)), "{p:?}");
    }
    #[test]
    fn edges_curves_and_things_left_alone() {
        // un rettangolo resta un rettangolo, e ciò che è lontano non si muove
        let (mut d, v) = doc(vec![rect(0., 0., 300., 300.), rect(300.8, 50., 100., 100.), rect(500., 500., 50., 50.)]);
        assert_eq!(snap(&mut d, v[1], 2.), Ok(2));
        assert!(matches!(d.node(v[1]).unwrap().kind, Kind::Rect { x, y, w, h, .. } if (x - 300.).abs() < 1e-9 && y == 50. && (w - 100.8).abs() < 1e-9 && h == 100.), "{:?}", d.node(v[1]).unwrap().kind);
        assert_eq!(snap(&mut d, v[2], 2.), Ok(0));
        // la distanza conta
        let (d, v) = doc(vec![rect(0., 0., 300., 300.), rect(303., 50., 100., 100.)]);
        assert!(plan(&d, v[1], 2.).unwrap().1.is_empty() && plan(&d, v[1], 4.).unwrap().1.len() == 2);
        // sul bordo di un cerchio, con la figura ruotata e in un gruppo
        let c = Node::new("c", Kind::Ellipse { cx: 0., cy: 0., rx: 100., ry: 100., arc: None }, st());
        let mut t = poly(&[(101., 0.), (200., -40.), (200., 40.)]);
        t.xf = Affine::rotate(0.7);
        let id = t.id;
        let (mut d, _) = doc(vec![c, Node::group("g", vec![t.into()], false)]);
        assert_eq!(snap(&mut d, id, 2.), Ok(1));
        assert!((at(&d, id)[0].to_vec2().hypot() - 100.).abs() < 0.03, "{:?}", at(&d, id)[0]);
        // invisibili e oggetti senza nodi propri
        let (mut d, v) = doc(vec![rect(0., 0., 300., 300.), rect(301., 50., 100., 100.)]);
        d.edit(v[0], |n| n.visible = false);
        assert_eq!(snap(&mut d, v[1], 2.), Ok(0));
        let (mut d, v) = doc(vec![crate::demo::text("ciao", 0., 0., 20., 400, Color::black())]);
        assert_eq!(snap(&mut d, v[0], 2.), Err(SHAPE));
    }
    #[test]
    fn small_things_do_not_collapse() {
        // un quadratino di 3 unità accanto a un bordo, con una distanza enorme: non si schiaccia
        let (mut d, v) = doc(vec![rect(0., 0., 300., 300.), rect(300.1, 100., 3., 3.)]);
        snap(&mut d, v[1], 50.).unwrap();
        let b = ops::world_bounds(&d, v[1]).unwrap();
        assert!((b.x0 - 300.).abs() < 1e-9 && (b.width() - 3.1).abs() < 1e-9 && (b.height() - 3.).abs() < 1e-9, "{b:?}");
        // due nodi vicini allo stesso spigolo non diventano uno
        let (mut d, v) = doc(vec![rect(0., 0., 300., 300.), poly(&[(300.5, 300.5), (301., 299.), (400., 299.), (400., 400.)])]);
        snap(&mut d, v[1], 2.).unwrap();
        let p = at(&d, v[1]);
        assert!((p[0] - p[1]).hypot() > 0.1, "{p:?}");
    }
}
