//! Griglia prospettica: ogni figura messa in prospettiva ricorda la parete e il suo posto lì sopra.
//! La deformazione è l'effetto Prospettiva, ricalcolato a ogni modifica: chi sposta la figura la fa scorrere sul piano,
//! chi sposta la griglia le sposta tutte.
use crate::model::*;
use crate::{ops, scene};
use kurbo::{Affine, Point, Rect, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Side { Left, Right, Floor }
/// Posto su un piano, in unità del disegno misurate allo spigolo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plane {
    pub side: Side,
    /// lungo la parete, dallo spigolo; sul pavimento verso destra
    pub x: f64,
    /// altezza da terra; sul pavimento verso il fondo
    pub y: f64,
    /// quanto sporge dalla parete, o si alza dal pavimento
    pub z: f64,
    /// centro della figura nel disegno all'ultimo calcolo: se poi si trova altrove, qualcuno l'ha spostata
    pub at: Point,
    /// lati della figura da piatta all'ultimo calcolo: se cambiano, è stata ruotata o inclinata. Zero: non si sa
    #[serde(default)]
    pub edge: [Vec2; 2],
}
/// Oltre questa distanza dallo spigolo, in lunghezze della parete, tutto è già un punto.
const FAR: f64 = 30.;
/// Quanto ci si può avvicinare a chi guarda, da fuori e da dentro.
const NEAR: f64 = -0.6;
const NEAR_IN: f64 = -0.8;

impl PerspGrid {
    fn len(&self) -> (f64, f64) { ((self.left.x - self.origin.x).abs().max(1.), (self.right.x - self.origin.x).abs().max(1.)) }
    /// Da distanza verso sinistra, distanza verso destra e altezza al disegno.
    pub fn show(&self, a: f64, b: f64, h: f64) -> Point {
        let (la, lb) = self.len();
        let (mut a, mut b) = (a / la, b / lb);
        // mai alle spalle di chi guarda: lì i punti scapperebbero all'infinito
        if a + b < -0.9 { let k = -0.9 / (a + b); if a <= 0. && b <= 0. { (a, b) = (a * k, b * k) } else if a < b { a = -0.9 - b } else { b = -0.9 - a } }
        let w = 1. + a + b;
        ((self.origin.to_vec2() + self.left.to_vec2() * a + self.right.to_vec2() * b - Vec2::new(0., h)) / w).to_point()
    }
    /// Punto di un piano: `x` lungo la parete, `y` in su, `z` fuori.
    /// Da dentro le pareti si allontanano dal punto di fuga opposto, quindi vengono verso chi guarda.
    pub fn on(&self, s: Side, x: f64, y: f64, z: f64) -> Point {
        let z = z.min(self.reach(s) * 0.6);
        match (s, self.inside) {
            (Side::Left, false) => self.show(x, -z, y),
            (Side::Right, false) => self.show(-z, x, y),
            (Side::Left, true) => self.show(-z, -x, y),
            (Side::Right, true) => self.show(-x, -z, y),
            (Side::Floor, _) => self.show(y, x, z),
        }
    }
    /// Il contrario: dal disegno al piano. `None` se lì il piano non arriva.
    pub fn find(&self, s: Side, p: Point, z: f64) -> Option<(f64, f64)> {
        let z = z.min(self.reach(s) * 0.6);
        let (la, lb) = self.len();
        let (o, l, r) = (self.origin, self.left, self.right);
        let near = if self.inside { NEAR_IN } else { NEAR };
        let ok = |v: f64| v.is_finite() && (near..=FAR).contains(&v);
        if s == Side::Floor {
            // due incognite, due coordinate
            let (m, n) = (p - l, p - r);
            let c = o - Vec2::new(0., z) - p;
            let d = m.cross(n);
            if d.abs() < 1e-9 { return None }
            let (a, b) = (c.cross(n) / d, m.cross(c) / d);
            return (ok(a) && ok(b) && 1. + a + b > 0.1).then_some((b * lb, a * la));
        }
        let (vp, side, long, out) = match (s, self.inside) {
            (Side::Left, false) => (l, r, la, lb),
            (Side::Right, false) => (r, l, lb, la),
            (Side::Left, true) => (r, l, -lb, la),
            _ => (l, r, -la, lb),
        };
        let k = -z / out;
        let d = p.x - vp.x;
        if d.abs() < 1e-9 { return None }
        let a = (o.x + k * side.x - p.x * (1. + k)) / d;
        let w = 1. + a + k;
        (ok(a) && w > 0.1).then_some((a * long, o.y + a * vp.y + k * side.y - p.y * w))
    }
    fn reach(&self, s: Side) -> f64 { let (a, b) = self.len(); match (s, self.inside) { (Side::Left, false) | (Side::Right, true) => b, (Side::Floor, _) => f64::MAX, _ => a } }
    /// Fin dove arriva una parete: da dentro finisce alle spalle di chi guarda.
    pub fn end(&self, s: Side) -> f64 {
        let (a, b) = self.len();
        if !self.inside || s == Side::Floor { return f64::MAX }
        -NEAR_IN * if s == Side::Left { b } else { a }
    }
    /// Dove si vede una figura larga `w`: se la parete non basta si ferma prima, ma il suo posto non si perde.
    fn fit(&self, s: Side, x: f64, w: f64) -> f64 { if x + w > self.end(s) { (self.end(s) - w).clamp(0., x.max(0.)) } else { x } }
    /// Righe da disegnare con quadretti di lato `g`, su pareti alte `h` e lunghe `l`. Vero: è il pavimento.
    pub fn lines(&self, g: f64, h: f64, l: f64) -> Vec<(Point, Point, bool)> {
        let mut o = vec![];
        let n = |v: f64| (v / g + 1e-9).floor().clamp(1., 400.) as usize;
        let h = (h / g).ceil().clamp(1., 400.) * g;
        for s in [Side::Left, Side::Right] {
            let far = l.min(self.end(s));
            let vp = if s == Side::Left { self.left } else { self.right };
            for k in 0..=n(h) { let y = k as f64 * g; o.push((self.on(s, 0., y, 0.), if self.inside { self.on(s, far, y, 0.) } else { vp }, false)) }
            for k in 1..=n(far) { let x = k as f64 * g; o.push((self.on(s, x, 0., 0.), self.on(s, x, h, 0.), false)) }
        }
        // il pavimento è quello che si vede: davanti alle pareti, mai sotto
        let (la, lb) = self.len();
        if self.inside {
            let m = -NEAR_IN;
            for k in 1..=n(m * la) { let a = k as f64 * g; let b = ((m - a / la) * lb).min(l); if b > 0. { o.push((self.show(-a, 0., 0.), self.show(-a, -b, 0.), true)) } }
            for k in 1..=n(m * lb) { let b = k as f64 * g; let a = ((m - b / lb) * la).min(l); if a > 0. { o.push((self.show(0., -b, 0.), self.show(-a, -b, 0.), true)) } }
        } else {
            let front = ((la.min(lb) * 0.3 / g).floor().max(1.) * g).min(la.min(lb) * 0.45);
            for k in 1..=n(front) {
                let c = -(k as f64) * g;
                if -c > front + 1e-9 { break }
                o.push((self.show(c, c, 0.), self.show(l, c, 0.), true));
                o.push((self.show(c, c, 0.), self.show(c, l, 0.), true));
            }
            for k in 0..=n(l) { let u = k as f64 * g; o.push((self.show(u, 0., 0.), self.show(u, -front, 0.), true)); o.push((self.show(0., u, 0.), self.show(-front, u, 0.), true)) }
        }
        o
    }
}
/// Aggancio sulla parete: passo della griglia se si vede, bordi delle altre figure, ingrandimento della vista.
#[derive(Clone, Copy, Default)]
pub struct Pull { pub step: Option<f64>, pub bounds: bool, pub zoom: f64 }
/// Righe a cui ci si è agganciati, nel disegno.
pub type Hits = [Option<(Point, Point)>; 2];
struct Lines { side: Side, z: f64, at: [Vec<f64>; 2], tol: [f64; 2], step: [Option<f64>; 2] }
impl Lines {
    fn new(d: &Doc, ids: &[Id], r: Rect, p: &Plane, k: Pull) -> Lines {
        let (g, c) = (&d.persp, r.center());
        let px = |v: Vec2| ((g.on(p.side, c.x + v.x, c.y + v.y, p.z) - g.on(p.side, c.x - v.x, c.y - v.y, p.z)).hypot() * k.zoom).max(1e-6);
        let px = [px(Vec2::new(0.5, 0.)), px(Vec2::new(0., 0.5))];
        let mut at = [vec![], vec![]];
        if k.bounds {
            for (n, _) in d.walk() {
                if !n.visible || ids.contains(&n.id) || n.plane.as_ref().is_none_or(|q| q.side != p.side) { continue }
                if let Some(r) = span(d, &[n.id]) { at[0].extend([r.x0, r.center().x, r.x1]); at[1].extend([r.y0, r.center().y, r.y1]) }
            }
        }
        // dove le righe sono troppo fitte per distinguerle non attirano
        Lines { side: p.side, z: p.z, at, tol: px.map(|p| 6. / p), step: px.map(|p| k.step.filter(|g| g * p >= 5.)) }
    }
    /// Scarto più piccolo che porta uno dei valori su una riga, e la riga.
    fn near(&self, k: usize, v: &[f64]) -> Option<(f64, f64)> {
        let mut b: Option<(f64, f64)> = None;
        for a in v {
            let g = self.step[k].map(|g| ((a / g).round() * g, self.tol[k].min(g * 0.3)));
            for (t, tol) in self.at[k].iter().map(|t| (*t, self.tol[k])).chain(g) {
                if (t - a).abs() < b.map_or(tol, |b| b.0.abs().min(tol)) { b = Some((t - a, t)) }
            }
        }
        b
    }
    fn hits(&self, g: &PerspGrid, r: Rect, x: Option<f64>, y: Option<f64>) -> Hits {
        let on = |x, y| g.on(self.side, x, y, self.z);
        let (w, h) = (r.width().max(40.), r.height().max(40.));
        let (a, b) = if self.side == Side::Floor { (r.x0 - w, r.y0 - h) } else { ((r.x0 - w).max(0.), (r.y0 - h).min(0.)) };
        [x.map(|x| (on(x, a.min(b).max(b)), on(x, r.y1 + h))), y.map(|y| (on(a, y), on((r.x1 + w).min(g.end(self.side)), y)))]
    }
}
/// Vero se tutto quello che è scelto sta sullo stesso piano: allora ci si muove e ci si aggancia lì sopra.
pub fn together(d: &Doc, sel: &[Id]) -> Option<Vec<Id>> {
    let v = leaves(d, sel);
    let p = d.node(*v.first()?)?.plane.as_ref()?;
    v.iter().all(|i| d.node(*i).is_some_and(|n| n.plane.as_ref().is_some_and(|q| q.side == p.side && q.z == p.z))).then_some(v)
}
fn slide(d: &mut Doc, ids: &[Id], x: f64, y: f64) { if x != 0. || y != 0. { for i in ids { d.edit(*i, |n| if let Some(p) = &mut n.plane { p.x += x; p.y += y }); } } }
/// Trascina sul piano come su un foglio: `lock` tiene una sola direzione, `k` aggancia.
pub fn drag(d: &mut Doc, sel: &[Id], by: Vec2, lock: bool, k: Option<Pull>) -> Hits {
    let Some(ids) = together(d, sel) else { ops::transform(d, sel, kurbo::Affine::translate(by)); return [None; 2] };
    let Some(was) = span(d, &ids) else { return [None; 2] };
    ops::transform(d, sel, kurbo::Affine::translate(by));
    settle(d);
    let Some(mut r) = span(d, &ids) else { return [None; 2] };
    let mut free = [true; 2];
    if lock {
        let m = r.origin() - was.origin();
        free = [m.x.abs() >= m.y.abs(), m.x.abs() < m.y.abs()];
        slide(d, &ids, if free[0] { 0. } else { -m.x }, if free[1] { 0. } else { -m.y });
        r = span(d, &ids).unwrap_or(r);
    }
    let (Some(k), Some(p)) = (k, d.node(ids[0]).and_then(|n| n.plane.clone())) else { settle(d); return [None; 2] };
    let l = Lines::new(d, &ids, r, &p, k);
    let x = l.near(0, &[r.x0, r.center().x, r.x1]).filter(|h| free[0] && (p.side == Side::Floor || r.x0 + h.0 > -1e-9));
    let y = l.near(1, &[r.y0, r.center().y, r.y1]).filter(|_| free[1]);
    let m = Vec2::new(x.map_or(0., |h| h.0), y.map_or(0., |h| h.0));
    slide(d, &ids, m.x, m.y);
    settle(d);
    l.hits(&d.persp, r + m, x.map(|h| h.1), y.map(|h| h.1))
}
fn scale(a: Point, x: f64, y: f64) -> Affine { Affine::translate(a.to_vec2()) * Affine::scale_non_uniform(x, y) * Affine::translate(-a.to_vec2()) }
/// Il piano steso come un foglio: x verso destra e y in giù, come la figura da piatta.
/// Maniglie, rotazione e inclinazione lavorano qui, quindi il riquadro segue la parete e il puntatore resta sulla maniglia.
pub struct Sheet {
    g: PerspGrid,
    plane: Plane,
    ids: Vec<Id>,
    /// riquadro di ciò che è scelto, e come si porta sul foglio
    pub r: Rect,
    m: Affine,
}
impl Sheet {
    pub fn new(d: &Doc, sel: &[Id]) -> Option<Sheet> {
        let ids = together(d, sel)?;
        let plane = d.node(ids[0])?.plane.clone()?;
        let (r, m) = if let [id] = ids[..] { Self::own(d, id)? } else {
            let r = span(d, &ids)?;
            (if plane.side == Side::Left { Rect::new(-r.x1, -r.y1, -r.x0, -r.y0) } else { Rect::new(r.x0, -r.y1, r.x1, -r.y0) }, Affine::IDENTITY)
        };
        (m.determinant().abs() > 1e-12).then(|| Sheet { g: d.persp.clone(), plane, ids, r, m })
    }
    /// Una figura sola ha il suo riquadro, anche ruotato o inclinato.
    fn own(d: &Doc, id: Id) -> Option<(Rect, Affine)> {
        let p = d.node(id)?.plane.as_ref()?;
        let (c, w) = corners(d, id)?;
        let f = bbox(&w);
        let x = d.persp.fit(p.side, p.x, f.width());
        let t = Vec2::new(if p.side == Side::Left { -x - f.x1 } else { x - f.x0 }, -p.y - f.y1);
        Some((bbox(&c), Affine::translate(t) * d.world(id)))
    }
    fn flip(&self) -> f64 { if self.plane.side == Side::Left { -1. } else { 1. } }
    /// Dal disegno al foglio.
    pub fn uv(&self, q: Point) -> Option<Point> { self.g.find(self.plane.side, q, self.plane.z).map(|(x, y)| Point::new(x * self.flip(), -y)) }
    /// Dal foglio al disegno.
    fn out(&self, p: Point) -> Point { self.g.on(self.plane.side, p.x * self.flip(), -p.y, self.plane.z) }
    /// Da un punto del riquadro al disegno.
    pub fn at(&self, p: Point) -> Point { self.out(self.m * p) }
    /// Dal disegno a un punto del riquadro.
    pub fn local(&self, q: Point) -> Option<Point> { Some(self.m.inverse() * self.uv(q)?) }
    pub fn center(&self) -> Point { self.m * self.r.center() }
    /// Trasforma il foglio. `ss`: anche i contorni cambiano spessore.
    pub fn apply(&self, d: &mut Doc, t: Affine, ss: bool) {
        let k = t.as_coeffs();
        for id in &self.ids {
            let (Some((r, m)), Some(at)) = (Self::own(d, *id), d.node(*id).and_then(|n| Some(n.plane.as_ref()?.at))) else { continue };
            let c = t * (m * r.center());
            let k = Affine::translate(at.to_vec2()) * Affine::new([k[0], k[1], k[2], k[3], 0., 0.]) * Affine::translate(-at.to_vec2());
            let w = d.world(*id);
            // lungo i suoi lati la figura cambia misura davvero; altrimenti si gira e il riquadro la segue
            let l = (w.inverse() * k * w).as_coeffs();
            let e = 1e-9 * (l[0].abs() + l[3].abs());
            let mut baked = false;
            if l[1].abs() <= e && l[2].abs() <= e { d.edit(*id, |n| {
                baked = n.bake(Affine::new([l[0], 0., 0., l[3], l[4], l[5]]));
                if baked && ss { let k = (l[0] * l[3]).abs().sqrt(); n.style.iter_mut().for_each(|s| if let Look::Stroke(s) = &mut s.look { s.width *= k; s.dash.iter_mut().for_each(|d| *d *= k) }) }
            }); }
            if !baked { ops::transform(d, &[*id], k) }
            let Some(f) = flat(d, *id) else { continue };
            let flip = self.flip();
            d.edit(*id, |n| if let Some(p) = &mut n.plane { (p.x, p.y, p.edge) = (c.x * flip - f.width() / 2., -c.y - f.height() / 2., [Vec2::ZERO; 2]) });
        }
        // la parete finisce allo spigolo
        if let Some(r) = span(d, &self.ids).filter(|r| self.plane.side != Side::Floor && r.x0 < 0.) { slide(d, &self.ids, -r.x0, 0.) }
        settle(d);
    }
    /// Maniglia `i` portata sotto il puntatore `to`; il lato opposto, o il centro, resta fermo.
    pub fn stretch(&self, d: &mut Doc, i: usize, to: Point, even: bool, center: bool, ss: bool, k: Option<Pull>) -> Hits {
        let Some(mut u) = self.uv(to) else { return [None; 2] };
        if self.plane.side != Side::Floor { u.x = (u.x * self.flip()).max(0.) * self.flip() }
        let c = self.m.as_coeffs();
        let straight = c[1].abs() < 1e-9 && c[2].abs() < 1e-9;
        let (mut hit, mut lines) = ([None; 2], None);
        if let (Some(k), Some(r)) = (k, span(d, &self.ids)) {
            let l = Lines::new(d, &self.ids, r, &self.plane, k);
            // una maniglia laterale dritta si muove in una direzione sola: l'altra non aggancia
            let x = l.near(0, &[u.x * self.flip()]).filter(|h| !(straight && i % 4 == 1) && (self.plane.side == Side::Floor || h.1 > -1e-9));
            let y = l.near(1, &[-u.y]).filter(|_| !(straight && i % 4 == 3));
            if let Some(h) = x { u.x = h.1 * self.flip() }
            if let Some(h) = y { u.y = -h.1 }
            (hit, lines) = ([x.map(|h| h.1), y.map(|h| h.1)], Some(l));
        }
        let (l, r) = (self.m.inverse() * u, self.r);
        let (h, mut a) = (handle(r, i), handle(r, (i + 4) % 8));
        if center { a = r.center() }
        let f = |l: f64, a: f64, h: f64| { if (h - a).abs() < 1e-9 { return 1. } let s = (l - a) / (h - a); if s.abs() < 0.01 { 0.01_f64.copysign(s) } else { s } };
        let (mut sx, mut sy) = (f(l.x, a.x, h.x), f(l.y, a.y, h.y));
        if i % 2 == 1 { if i % 4 == 1 { sx = 1. } else { sy = 1. } }
        if even {
            if i % 2 == 0 {
                hit[if sx.abs() > sy.abs() { 1 } else { 0 }] = None;
                let s = sx.abs().max(sy.abs());
                (sx, sy) = (s.copysign(sx), s.copysign(sy))
            } else { let s = if i % 4 == 1 { sy } else { sx }; (sx, sy) = (s, s) }
        }
        self.apply(d, self.m * scale(a, sx, sy) * self.m.inverse(), ss);
        match (lines, span(d, &self.ids)) { (Some(l), Some(r)) => l.hits(&d.persp, r, hit[0], hit[1]), _ => [None; 2] }
    }
    /// Gira attorno al centro, sul piano.
    pub fn rotate(&self, d: &mut Doc, a: f64) { self.apply(d, Affine::rotate_about(a, self.center()), false) }
    /// Inclina: `lm` è nelle misure del riquadro.
    pub fn skew(&self, d: &mut Doc, lm: Affine) { self.apply(d, self.m * lm * self.m.inverse(), false) }
    /// Dopo una modifica fatta altrove, riporta la maniglia `i` dov'era: il riquadro di un testo si allarga dal lato che si tira.
    pub fn pin(&self, d: &mut Doc, sel: &[Id], i: usize) {
        settle(d);
        let Some(n) = Sheet::new(d, sel) else { return };
        let v = self.m * handle(self.r, i) - n.m * handle(n.r, i);
        slide(d, &self.ids, v.x * self.flip(), -v.y);
        settle(d);
    }
}
/// Punti del riquadro in senso orario, dall'angolo in alto a sinistra.
fn handle(r: Rect, i: usize) -> Point {
    let (x, y) = [(0., 0.), (0.5, 0.), (1., 0.), (1., 0.5), (1., 1.), (0.5, 1.), (0., 1.), (0., 0.5)][i];
    Point::new(r.x0 + r.width() * x, r.y0 + r.height() * y)
}
/// Solo le figure fatte di un tracciato si possono piegare.
fn fits(n: &Node) -> bool { matches!(n.kind, Kind::Path(_) | Kind::Rect { .. } | Kind::Ellipse { .. } | Kind::Star { .. } | Kind::Spiral { .. } | Kind::Text(_)) }
fn leaves(d: &Doc, sel: &[Id]) -> Vec<Id> {
    fn rec(n: &Node, o: &mut Vec<Id>) { match n.children() { Some(c) => c.iter().for_each(|n| rec(n, o)), None => o.push(n.id) } }
    let mut o = vec![];
    for i in ops::tops(d, sel) { if let Some(n) = d.node(i) { rec(n, &mut o) } }
    o
}
/// Figure in prospettiva fra quelle scelte, anche dentro i gruppi.
pub fn placed(d: &Doc, sel: &[Id]) -> Vec<Id> { leaves(d, sel).into_iter().filter(|i| d.node(*i).is_some_and(|n| n.plane.is_some())).collect() }
/// Angoli della figura prima della prospettiva, in coordinate locali e nel disegno.
fn corners(d: &Doc, id: Id) -> Option<([Point; 4], [Point; 4])> {
    let mut n = d.node(id)?.clone();
    if let Some(i) = n.effects.iter().position(|e| matches!(e, Effect::Perspective(_))) { n.effects.truncate(i) }
    let r = scene::node_path(d, &n).map(|b| path_bbox(&b))?;
    let w = d.world(id);
    let c = [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)].map(Point::from);
    let q = c.map(|p| w * p);
    (q.iter().all(|p| p.is_finite()) && w.determinant().abs() > 1e-12).then_some((c, q))
}
fn bbox(q: &[Point]) -> Rect { q.iter().fold(Rect::from_points(q[0], q[0]), |r, p| r.union_pt(*p)) }
fn mean(q: &[Point]) -> Point { (q.iter().fold(Vec2::ZERO, |s, p| s + p.to_vec2()) / q.len() as f64).to_point() }
fn edges(q: &[Point; 4]) -> [Vec2; 2] { [q[1] - q[0], q[3] - q[0]] }
fn size(e: &[Vec2; 2]) -> Vec2 { Vec2::new(e[0].x.abs() + e[1].x.abs(), e[0].y.abs() + e[1].y.abs()) }
/// Ingombro della figura com'è da piatta.
pub fn flat(d: &Doc, id: Id) -> Option<Rect> { corners(d, id).map(|c| bbox(&c.1)) }
fn quad(n: &Node) -> Option<[Point; 4]> { n.effects.iter().find_map(|e| if let Effect::Perspective(q) = e { Some(*q) } else { None }) }

/// Ricalcola le deformazioni. Chi è stato spostato nel disegno scorre sul suo piano, insieme a chi si è spostato con lui.
pub fn settle(d: &mut Doc) {
    let ids: Vec<Id> = d.walk().iter().filter(|(n, _)| n.plane.is_some()).map(|(n, _)| n.id).collect();
    if ids.is_empty() { return }
    let g = d.persp.clone();
    let mut moved: Vec<(Vec2, Side, f64, Vec<Id>, Vec<Point>)> = vec![];
    for id in &ids {
        let n = d.node(*id).unwrap();
        // effetto tolto, o forma espansa: è di nuovo una figura qualunque
        let Some(q) = quad(n) else { d.edit(*id, |n| n.plane = None); continue };
        let p = n.plane.clone().unwrap();
        let v = d.world(*id) * mean(&q) - p.at;
        let still = v.hypot() <= 1e-6 * (1. + p.at.to_vec2().hypot());
        // ruotata o inclinata occupa un altro spazio: resta ferma sul suo centro, non sull'angolo.
        // Un testo che si allunga invece cambia misura senza girarsi e senza spostarsi
        if let Some((_, w)) = corners(d, *id).filter(|_| p.edge[0] != Vec2::ZERO && p.edge[1] != Vec2::ZERO) {
            let e = edges(&w);
            let turned = (0..2).any(|i| e[i].cross(p.edge[i]).abs() > 1e-9 * e[i].hypot() * p.edge[i].hypot() || e[i].dot(p.edge[i]) < 0.);
            let m = (size(&p.edge) - size(&e)) * 0.5;
            if (turned || !still) && m.hypot() > 1e-9 {
                d.edit(*id, |n| if let Some(p) = &mut n.plane {
                    p.x = if p.side == Side::Floor { p.x + m.x } else { (p.x + m.x).max(p.x.min(0.)) };
                    p.y += m.y;
                });
            }
        }
        if v.hypot() <= 1e-6 * (1. + p.at.to_vec2().hypot()) || !v.is_finite() { continue }
        match moved.iter_mut().find(|m| m.1 == p.side && m.2 == p.z && (m.0 - v).hypot() < 1e-3 * (1. + v.hypot())) {
            Some(m) => { m.3.push(*id); m.4.push(p.at) }
            None => moved.push((v, p.side, p.z, vec![*id], vec![p.at])),
        }
    }
    for (v, side, z, who, at) in moved {
        let from = mean(&at);
        let Some((x, y)) = g.find(side, from, z) else { continue };
        // se il puntatore esce dal piano ci si ferma al bordo
        let (mut lo, mut hi) = (0., 1.);
        if g.find(side, from + v, z).is_some() { lo = 1. } else { for _ in 0..24 { let m = (lo + hi) / 2.; if g.find(side, from + v * m, z).is_some() { lo = m } else { hi = m } } }
        let (nx, ny) = g.find(side, from + v * lo, z).unwrap_or((x, y));
        let (mut dx, dy) = (nx - x, ny - y);
        // una parete finisce allo spigolo
        if side != Side::Floor { let first = who.iter().map(|i| d.node(*i).unwrap().plane.as_ref().unwrap().x).fold(f64::MAX, f64::min); dx = dx.max((-first).min(0.)) }
        for id in who {
            // chi era fermato dalla fine della parete riparte da dove si vede
            let w = flat(d, id).map_or(0., |r| r.width());
            d.edit(id, |n| if let Some(p) = &mut n.plane { p.x = g.fit(side, p.x, w) + dx; p.y += dy });
        }
    }
    for id in ids {
        let Some(p) = d.node(id).and_then(|n| n.plane.clone()) else { continue };
        let Some((_, w)) = corners(d, id) else { continue };
        let r = bbox(&w);
        let x = g.fit(p.side, p.x, r.width());
        let q = w.map(|c| g.on(p.side, x + if p.side == Side::Left { r.x1 - c.x } else { c.x - r.x0 }, p.y + r.y1 - c.y, p.z));
        let inv = d.world(id).inverse();
        let edge = edges(&w);
        let (at, q) = (mean(&q), q.map(|p| inv * p));
        let n = d.node(id).unwrap();
        if quad(n) == Some(q) && p.at == at && p.edge == edge { continue }
        d.edit(id, |n| {
            n.effects.iter_mut().for_each(|e| if let Effect::Perspective(o) = e { *o = q });
            if let Some(p) = &mut n.plane { (p.at, p.edge) = (at, edge) }
        });
    }
}
/// Mette le figure sulla parete che hanno sotto, più o meno dove si trovano. Falso: nessuna si può piegare.
pub fn place(d: &mut Doc, sel: &[Id]) -> bool {
    let v: Vec<(Id, Rect)> = leaves(d, sel).into_iter().filter(|i| d.node(*i).is_some_and(fits)).filter_map(|i| Some((i, flat(d, i)?))).collect();
    let Some(all) = v.iter().map(|x| x.1).reduce(|a, b| a.union(b)) else { return false };
    let g = d.persp.clone();
    let side = if all.center().x < g.origin.x { Side::Left } else { Side::Right };
    let (x, y) = g.find(side, all.center(), 0.).map_or((0., 0.), |(x, y)| ((x - all.width() / 2.).max(0.), y - all.height() / 2.));
    for (id, r) in v {
        let off = if side == Side::Left { all.x1 - r.x1 } else { r.x0 - all.x0 };
        d.edit(id, |n| {
            n.effects.retain(|e| !matches!(e, Effect::Perspective(_)));
            n.effects.push(Effect::Perspective([Point::ZERO; 4]));
            n.plane = Some(Plane { side, x: x + off, y: y + all.y1 - r.y1, z: 0., at: Point::ZERO, edge: [Vec2::ZERO; 2] });
        });
        // il posto è già quello giusto: il primo calcolo non deve scambiarlo per uno spostamento
        let o = d.world(id) * Point::ZERO;
        d.edit(id, |n| if let Some(p) = &mut n.plane { p.at = o });
    }
    settle(d);
    true
}
/// Le figure tornano piatte, dove si vedono adesso.
pub fn lift(d: &mut Doc, sel: &[Id]) {
    let v = placed(d, sel);
    let see = |d: &Doc| v.iter().filter_map(|i| flat(d, *i)).reduce(|a, b| a.union(b));
    let seen = v.iter().filter_map(|i| ops::doc_path(d, *i)).map(|b| path_bbox(&b)).reduce(|a, b| a.union(b));
    for id in &v { d.edit(*id, |n| { n.plane = None; n.effects.retain(|e| !matches!(e, Effect::Perspective(_))) }); }
    if let (Some(a), Some(b)) = (seen, see(d)) { ops::transform(d, &v, kurbo::Affine::translate(a.center() - b.center())) }
}
/// Chi è in prospettiva torna piatto; se nessuno lo è, ci va.
pub fn toggle(d: &mut Doc, sel: &[Id]) -> bool { if placed(d, sel).is_empty() { place(d, sel) } else { lift(d, sel); true } }
/// Sposta su un altro piano. Fra le pareti restano distanza dallo spigolo e altezza; verso il pavimento è come ribaltarle a terra, davanti alla loro parete.
pub fn turn(d: &mut Doc, sel: &[Id], to: Side) {
    let all = placed(d, sel);
    let g = d.persp.clone();
    let (la, lb) = g.len();
    for from in [Side::Left, Side::Right, Side::Floor] {
        let ids: Vec<Id> = all.iter().copied().filter(|i| d.node(*i).is_some_and(|n| n.plane.as_ref().is_some_and(|p| p.side == from))).collect();
        let Some(r) = span(d, &ids).filter(|_| from != to) else { continue };
        let (w, h) = (r.width(), r.height());
        let sign = if g.inside { -1. } else { 1. };
        // lungo la parete, e quanto davanti
        let (x, y) = match (from, to) {
            (_, Side::Floor) => {
                let wall = from == Side::Left;
                // da fuori il fianco sinistro corre verso il fondo, da dentro viene avanti dallo stesso lato
                let deep = wall != g.inside;
                let (size, along, out) = if deep { (h, la, lb) } else { (w, lb, la) };
                let front = if deep { w } else { h };
                let a = if sign > 0. { r.x0 } else { -r.x0 - size };
                // non oltre chi guarda
                let room = if g.inside { (-NEAR_IN + a.min(0.) / along).max(0.05) } else { -NEAR };
                let f = (-r.y0.max(0.) - front).max(-room * out);
                if deep { (f, a) } else { (a, f) }
            }
            (Side::Floor, _) => {
                let deep = (to == Side::Left) != g.inside;
                let (a, b) = if deep { ((r.y0, r.y1), r.x1) } else { ((r.x0, r.x1), r.y1) };
                (if sign > 0. { a.0 } else { -a.1 }.max(0.), (-b).max(0.))
            }
            _ => (r.x0, r.y0),
        };
        for id in ids {
            let w = flat(d, id).map_or(0., |r| r.width());
            d.edit(id, |n| if let Some(p) = &mut n.plane {
                // si continua a leggere da sinistra a destra
                let k = if (from == Side::Left) != (to == Side::Left) { r.x1 - p.x - w } else { p.x - r.x0 };
                (p.side, p.x, p.y) = (to, x + k, y + p.y - r.y0);
            });
        }
    }
    settle(d);
}
/// C'è qualcosa in prospettiva che non sta già su questo piano?
pub fn can_turn(d: &Doc, sel: &[Id], to: Side) -> bool { placed(d, sel).iter().any(|i| d.node(*i).is_some_and(|n| n.plane.as_ref().is_some_and(|p| p.side != to))) }
/// Posto e misura di più figure insieme: distanza dallo spigolo, altezza, larghezza e altezza da piatte.
pub fn span(d: &Doc, ids: &[Id]) -> Option<Rect> {
    ids.iter().filter_map(|i| { let (p, r) = (d.node(*i)?.plane.as_ref()?, flat(d, *i)?); Some(Rect::new(p.x, p.y, p.x + r.width(), p.y + r.height())) }).reduce(|a, b| a.union(b))
}
/// Cambia la misura; resta fermo l'angolo in basso vicino allo spigolo.
pub fn resize(d: &mut Doc, ids: &[Id], kx: f64, ky: f64) {
    let Some(o) = span(d, ids) else { return };
    for id in ids {
        let Some(at) = d.node(*id).and_then(|n| Some(n.plane.as_ref()?.at)) else { continue };
        let k = kurbo::Affine::translate(at.to_vec2()) * kurbo::Affine::scale_non_uniform(kx, ky) * kurbo::Affine::translate(-at.to_vec2());
        let w = d.world(*id);
        if !(w.as_coeffs()[1].abs() < 1e-9 && { let mut ok = false; d.edit(*id, |n| ok = n.bake(w.inverse() * k * w)); ok }) { ops::transform(d, &[*id], k) }
        d.edit(*id, |n| if let Some(p) = &mut n.plane { (p.x, p.y, p.edge) = (o.x0 + (p.x - o.x0) * kx, o.y0 + (p.y - o.y0) * ky, [Vec2::ZERO; 2]) });
    }
    settle(d);
}
#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape;
    fn doc(v: &[(f64, f64, f64, f64)]) -> (Doc, Vec<Id>) {
        let mut d = Doc::new(800., 600.);
        d.persp = PerspGrid { on: true, left: Point::new(-300., 200.), right: Point::new(1100., 200.), origin: Point::new(400., 500.), inside: false };
        let l = d.layers[0].id;
        let ids = v.iter().map(|r| ops::add(&mut d, l, Node::new("q", Kind::Rect { x: r.0, y: r.1, w: r.2, h: r.3, r: 0. }, vec![AppItem::fill(Paint::Solid(Color::black()))]))).collect();
        (d, ids)
    }
    fn plane(d: &Doc, i: Id) -> Plane { d.node(i).unwrap().plane.clone().unwrap() }
    fn seen(d: &Doc, i: Id) -> [Point; 4] { let w = d.world(i); quad(d.node(i).unwrap()).unwrap().map(|p| w * p) }
    /// I lati orizzontali vanno al punto di fuga, quelli verticali restano verticali.
    fn true_perspective(d: &Doc, i: Id) {
        let q = seen(d, i);
        let g = &d.persp;
        let line = |a: Point, b: Point, v: Point| ((b - a).cross(v - a) / (b - a).hypot()).abs();
        match plane(d, i).side {
            Side::Floor => { assert!(line(q[0], q[1], g.right) < 1e-6 && line(q[0], q[3], g.left) < 1e-6) }
            s => {
                let vp = if (s == Side::Left) != g.inside { g.left } else { g.right };
                assert!(line(q[0], q[1], vp) < 1e-6 && line(q[3], q[2], vp) < 1e-6, "{q:?}");
                assert!((q[0].x - q[3].x).abs() < 1e-6 && (q[1].x - q[2].x).abs() < 1e-6, "{q:?}");
            }
        }
    }
    #[test]
    fn there_and_back() {
        let (mut d, _) = doc(&[]);
        for inside in [true, false] { d.persp.inside = inside; for s in [Side::Left, Side::Right, Side::Floor] { for (x, y, z) in [(0., 0., 0.), (120., 40., 0.), (540., -60., 0.), (200., 80., 90.), (50., 30., -40.)] {
            let p = d.persp.on(s, x, y, z);
            let (a, b) = d.persp.find(s, p, z).unwrap();
            assert!((a - x).abs() < 1e-6 && (b - y).abs() < 1e-6, "{s:?} {x} {y} {z}: {a} {b}");
        } } }
        // più lontano, più piccolo
        let h = |x: f64| (d.persp.on(Side::Left, x, 0., 0.) - d.persp.on(Side::Left, x, 100., 0.)).hypot();
        assert!((h(0.) - 100.).abs() < 1e-9 && h(200.) < 90. && h(1000.) < h(500.));
    }
    #[test]
    fn placing_dragging_and_lifting() {
        let (mut d, v) = doc(&[(150., 300., 80., 60.), (550., 300., 80., 60.)]);
        for (k, i) in v.iter().enumerate() {
            let c = flat(&d, *i).unwrap().center();
            assert!(toggle(&mut d, &[*i]));
            assert_eq!(plane(&d, *i).side, [Side::Left, Side::Right][k]);
            true_perspective(&d, *i);
            assert!((mean(&seen(&d, *i)) - c).hypot() < 6., "resta dov'era");
            // trascinata segue il puntatore, sempre in prospettiva
            let (was, p) = (mean(&seen(&d, *i)), plane(&d, *i));
            ops::transform(&mut d, &[*i], Affine::translate((-20., 45.)));
            ops::settle(&mut d, &[]);
            true_perspective(&d, *i);
            assert!((mean(&seen(&d, *i)) - was - Vec2::new(-20., 45.)).hypot() < 1.5);
            assert!(plane(&d, *i).y < p.y && plane(&d, *i).z == p.z);
            // ricalcolare non sposta più niente
            let still = d.clone();
            ops::settle(&mut d, &[]);
            assert_eq!(d, still);
            // la parete finisce allo spigolo
            ops::transform(&mut d, &[*i], Affine::translate((if k == 0 { 900. } else { -900. }, 0.)));
            ops::settle(&mut d, &[]);
            assert_eq!(plane(&d, *i).x, 0.);
            let c = path_bbox(&ops::doc_path(&d, *i).unwrap()).center();
            assert!(toggle(&mut d, &[*i]));
            ops::settle(&mut d, &[]);
            let r = ops::world_bounds(&d, *i).unwrap();
            assert!((r.width() - 80.).abs() < 1e-6 && (r.height() - 60.).abs() < 1e-6 && (r.center() - c).hypot() < 1e-6);
            assert!(d.node(*i).unwrap().effects.is_empty());
        }
    }
    #[test]
    fn groups_windows_and_the_grid() {
        // due finestre in un gruppo: stessa distanza sulla parete anche dopo averle trascinate
        let (mut d, v) = doc(&[(100., 300., 40., 60.), (180., 300., 40., 60.)]);
        let g = ops::group(&mut d, &v, false).unwrap();
        assert!(place(&mut d, &[g]));
        let gap = |d: &Doc| plane(d, v[0]).x - plane(d, v[1]).x;
        assert!((gap(&d) - 80.).abs() < 1e-9, "{}", gap(&d));
        ops::transform(&mut d, &[g], Affine::translate((-60., -30.)));
        ops::settle(&mut d, &[]);
        assert!((gap(&d) - 80.).abs() < 1e-6 && (plane(&d, v[0]).y - plane(&d, v[1]).y).abs() < 1e-6);
        // ingrandite insieme restano allineate
        let mut e = d.clone();
        let o = span(&e, &v).unwrap();
        assert!((o.width() - 120.).abs() < 1e-6 && (o.height() - 60.).abs() < 1e-6);
        resize(&mut e, &v, 2., 0.5);
        let n = span(&e, &v).unwrap();
        assert!((n.width() - 240.).abs() < 1e-6 && (n.height() - 30.).abs() < 1e-6 && (n.x0 - o.x0).abs() + (n.y0 - o.y0).abs() < 1e-6 && (gap(&e) - 160.).abs() < 1e-6);
        v.iter().for_each(|i| true_perspective(&e, *i));
        // muovere la griglia le porta con sé, ferme sulla parete
        let p = plane(&d, v[0]);
        d.persp.left = Point::new(-500., 120.);
        d.persp.origin = Point::new(420., 480.);
        ops::settle(&mut d, &[]);
        assert_eq!((plane(&d, v[0]).x, plane(&d, v[0]).y), (p.x, p.y));
        v.iter().for_each(|i| true_perspective(&d, *i));
        // cambiando lato si leggono ancora da sinistra a destra
        turn(&mut d, &[g], Side::Right);
        v.iter().for_each(|i| true_perspective(&d, *i));
        assert!(seen(&d, v[0])[0].x < seen(&d, v[1])[0].x && (gap(&d) + 80.).abs() < 1e-6);
        turn(&mut d, &[g], Side::Floor);
        v.iter().for_each(|i| true_perspective(&d, *i));
        turn(&mut d, &[g], Side::Left);
        assert!((gap(&d) - 80.).abs() < 1e-6);
        // una copia si può spostare per conto suo
        let c = ops::duplicate(&mut d, &[v[0]], Vec2::new(-30., 10.));
        ops::settle(&mut d, &[]);
        assert!(plane(&d, c[0]).x > plane(&d, v[0]).x);
        // salvata e riaperta ricorda la parete, e riaprirla non la sposta
        let mut o = crate::svg_out::restore(&crate::svg_out::export(&d, Some(&Default::default()), None)).unwrap().unwrap().doc;
        assert!(o == d);
        ops::settle(&mut o, &[]);
        assert!((mean(&seen(&o, v[0])) - mean(&seen(&d, v[0]))).hypot() < 1e-6);
        // chi sporge copre: più vicino a chi guarda, quindi più grande
        let h = |d: &Doc| { let q = seen(d, v[0]); (q[1] - q[2]).hypot() };
        let was = h(&d);
        d.edit(v[0], |n| n.plane.as_mut().unwrap().z = 100.);
        ops::settle(&mut d, &[]);
        assert!(h(&d) > was);
        // espansa, resta piegata ma è un tracciato qualunque
        let b = ops::doc_path(&d, v[1]).unwrap().bounding_box();
        ops::to_path(&mut d, &[v[1]]);
        ops::settle(&mut d, &[]);
        let n = d.node(v[1]).unwrap();
        assert!(n.plane.is_none() && n.effects.is_empty() && (ops::doc_path(&d, v[1]).unwrap().bounding_box().area() - b.area()).abs() < 1.);
    }
    /// Da dentro: più lontano dallo spigolo, più grande; e ogni riga disegnata è un numero vero.
    #[test]
    fn a_room_from_inside() {
        let (mut d, v) = doc(&[(150., 300., 80., 60.), (550., 300., 80., 60.)]);
        place(&mut d, &[v[0]]);
        place(&mut d, &[v[1]]);
        let out = d.clone();
        d.persp.inside = true;
        ops::settle(&mut d, &[]);
        for i in &v {
            true_perspective(&d, *i);
            let q = seen(&d, *i);
            let (near, far) = ((q[0] - q[3]).hypot(), (q[1] - q[2]).hypot());
            assert!(if plane(&d, *i).side == Side::Left { near > far } else { far > near }, "chi è più vicino a chi guarda è più alto");
            assert!((q[0].x < 400.) == (plane(&d, *i).side == Side::Left));
        }
        // una figura oltre la fine della parete resta visibile e, tornando fuori, è dov'era
        d.edit(v[0], |n| n.plane.as_mut().unwrap().x = 5000.);
        ops::settle(&mut d, &[]);
        assert!(seen(&d, v[0]).iter().all(|p| p.to_vec2().hypot() < 1e4) && plane(&d, v[0]).x == 5000.);
        d.edit(v[0], |n| n.plane.as_mut().unwrap().x = plane(&out, v[0]).x);
        d.persp.inside = false;
        ops::settle(&mut d, &[]);
        assert!((mean(&seen(&d, v[0])) - mean(&seen(&out, v[0]))).hypot() < 1e-6);
        for inside in [false, true] {
            d.persp.inside = inside;
            let l = d.persp.lines(50., 360., 700.);
            assert!(l.len() > 30 && l.iter().all(|l| l.0.is_finite() && l.1.is_finite() && l.0.to_vec2().hypot() < 2e4 && l.1.to_vec2().hypot() < 2e4));
            // a terra e ritorno: davanti alla sua parete, e poi di nuovo dov'era
            for i in &v {
                let p = plane(&d, *i);
                turn(&mut d, &[*i], Side::Floor);
                true_perspective(&d, *i);
                assert!(mean(&seen(&d, *i)).y > d.persp.origin.y.min(d.persp.on(p.side, p.x, 0., 0.).y), "{inside} {:?}", p.side);
                assert!(!can_turn(&d, &[*i], Side::Floor) && can_turn(&d, &[*i], p.side));
                turn(&mut d, &[*i], p.side);
                assert!((plane(&d, *i).x - p.x).abs() < 1e-6 && (plane(&d, *i).y - p.y.max(0.)).abs() < 1e-6, "{inside} {p:?} {:?}", plane(&d, *i));
            }
        }
    }
    /// La calamita attira sulle righe della parete, entro pochi pixel, e sui bordi delle altre figure.
    #[test]
    fn snapping_on_the_wall() {
        let k = Some(Pull { step: Some(50.), bounds: false, zoom: 1. });
        for inside in [false, true] { for side in [Side::Left, Side::Right] {
            let (mut d, v) = doc(&[(0., 0., 80., 60.), (0., 0., 30., 30.)]);
            d.persp.inside = inside;
            place(&mut d, &v);
            for (i, x, y) in [(v[0], 103., 52.), (v[1], 217., 120.)] { d.edit(i, |n| { let p = n.plane.as_mut().unwrap(); (p.side, p.x, p.y) = (side, x, y) }) ; }
            ops::settle(&mut d, &[]);
            let mut e = d.clone();
            let h = drag(&mut e, &[v[0]], Vec2::new(0.01, 0.), false, k);
            assert!((plane(&e, v[0]).x - 100.).abs() < 1e-6 && (plane(&e, v[0]).y - 50.).abs() < 1e-6 && h.iter().all(|h| h.is_some()), "{inside} {side:?} {:?}", plane(&e, v[0]));
            true_perspective(&e, v[0]);
            // sospesa, non tocca niente
            let mut e = d.clone();
            assert!(drag(&mut e, &[v[0]], Vec2::new(0.01, 0.), false, None).iter().all(|h| h.is_none()) && (plane(&e, v[0]).x - 103.).abs() < 0.1);
            // da lontano la griglia non attira; il bordo di un'altra figura sì
            d.edit(v[0], |n| { let p = n.plane.as_mut().unwrap(); (p.x, p.y) = (134., 122.) });
            ops::settle(&mut d, &[]);
            let mut e = d.clone();
            drag(&mut e, &[v[0]], Vec2::new(0.01, 0.), false, Some(Pull { step: None, bounds: true, zoom: 1. }));
            assert!((plane(&e, v[0]).x - 137.).abs() < 1e-6 && (plane(&e, v[0]).y - 120.).abs() < 1e-6, "{:?}", plane(&e, v[0]));
            // Maiusc: una sola direzione della parete
            let mut e = d.clone();
            drag(&mut e, &[v[0]], Vec2::new(4., -40.), true, None);
            assert!((plane(&e, v[0]).x - 134.).abs() < 1e-6 && plane(&e, v[0]).y > 130.);
            // la maniglia muove il suo bordo e lo aggancia, gli altri restano fermi
            let mut e = d.clone();
            let h = { assert!((Sheet::new(&d, &[v[0]]).unwrap().at(handle(Sheet::new(&d, &[v[0]]).unwrap().r, 1)).y - d.persp.on(side, 174., 182., 0.).y).abs() < 1e-6); Sheet::new(&d, &[v[0]]).unwrap().stretch(&mut e, 1, d.persp.on(side, 150., 197., 0.), false, false, true, k) };
            let r = span(&e, &[v[0]]).unwrap();
            assert!((r.y1 - 200.).abs() < 1e-6 && (r.y0 - 122.).abs() < 1e-6 && (r.x0 - 134.).abs() < 1e-6 && (r.width() - 80.).abs() < 1e-6 && h[1].is_some(), "{r:?}");
            true_perspective(&e, v[0]);
            // verso lo spigolo, dal lato giusto
            let (i, mut e) = (if side == Side::Left { 3 } else { 7 }, d.clone());
            Sheet::new(&d, &[v[0]]).unwrap().stretch(&mut e, i, d.persp.on(side, 98., 150., 0.), false, false, true, k);
            let r = span(&e, &[v[0]]).unwrap();
            assert!((r.x0 - 100.).abs() < 1e-6 && (r.x1 - 214.).abs() < 1e-6 && (r.y0 - 122.).abs() < 1e-6, "{r:?}");
            // oltre il lato opposto si specchia, come da piatta
            let mut e = d.clone();
            Sheet::new(&d, &[v[0]]).unwrap().stretch(&mut e, i, d.persp.on(side, 314., 150., 0.), false, false, true, None);
            let r = span(&e, &[v[0]]).unwrap();
            assert!((r.x0 - 214.).abs() < 1e-6 && (r.x1 - 314.).abs() < 1e-6, "{r:?}");
            // ruotata, il riquadro combacia con i suoi lati e la maniglia resta sotto il puntatore
            let s = Sheet::new(&d, &[v[0]]).unwrap();
            let mut e = d.clone();
            s.rotate(&mut e, 0.5);
            let s = Sheet::new(&e, &[v[0]]).unwrap();
            let q = seen(&e, v[0]);
            assert!((0..4).all(|j| (s.at(handle(s.r, j * 2)) - q[j]).hypot() < 1e-6), "{inside} {side:?}");
            let (fix, to) = (s.at(handle(s.r, 0)), s.at(handle(s.r, 4)) + Vec2::new(12., 9.));
            let mut g = e.clone();
            s.stretch(&mut g, 4, to, false, false, true, None);
            let s = Sheet::new(&g, &[v[0]]).unwrap();
            assert!((s.at(handle(s.r, 4)) - to).hypot() < 1e-4 && (s.at(handle(s.r, 0)) - fix).hypot() < 1e-4, "{inside} {side:?}");
            // e inclinata tiene fermo il lato opposto
            let s = Sheet::new(&d, &[v[0]]).unwrap();
            let (a, b) = (s.at(handle(s.r, 0)), s.at(handle(s.r, 2)));
            let top = handle(s.r, 1).to_vec2();
            let mut g = d.clone();
            s.skew(&mut g, Affine::translate(top) * Affine::new([1., 0., 0.3, 1., 0., 0.]) * Affine::translate(-top));
            let s = Sheet::new(&g, &[v[0]]).unwrap();
            assert!((s.at(handle(s.r, 0)) - a).hypot() < 1e-4 && (s.at(handle(s.r, 2)) - b).hypot() < 1e-4);
            // in due, un riquadro solo
            let s = Sheet::new(&d, &v).unwrap();
            let fix = s.at(handle(s.r, 6));
            let mut g = d.clone();
            s.stretch(&mut g, 2, s.at(handle(s.r, 2)) + Vec2::new(5., -12.), false, false, true, None);
            let s = Sheet::new(&g, &v).unwrap();
            assert!((s.at(handle(s.r, 6)) - fix).hypot() < 1e-4);
        } }
    }
    /// Ruotata e inclinata resta vera sulla parete: stessi lati e stessi angoli, attorno allo stesso centro.
    #[test]
    fn turning_and_skewing_on_the_wall() {
        for inside in [false, true] { for side in [Side::Left, Side::Right, Side::Floor] {
            let (mut d, v) = doc(&[(500., 250., 90., 70.)]);
            d.persp.inside = inside;
            place(&mut d, &v);
            d.edit(v[0], |n| { let p = n.plane.as_mut().unwrap(); (p.side, p.x, p.y) = (side, 120., if side == Side::Floor { -150. } else { 90. }) });
            ops::settle(&mut d, &[]);
            let mid = |d: &Doc| span(d, &v).unwrap().center();
            for (k, a) in [Affine::rotate(0.7), Affine::new([1., 0., 0.5, 1., 0., 0.]), Affine::new([1., -0.4, 0., 1., 0., 0.])].into_iter().enumerate() {
                let mut e = d.clone();
                let c = mean(&seen(&e, v[0])).to_vec2();
                ops::transform(&mut e, &v, Affine::translate(c) * a * Affine::translate(-c));
                ops::settle(&mut e, &[]);
                assert!((mid(&e) - mid(&d)).hypot() < 2., "{inside} {side:?} {k}: {:?} {:?}", mid(&e), mid(&d));
                // letta sulla parete è la figura piatta trasformata
                let flip = if side == Side::Left { -1. } else { 1. };
                let on = seen(&e, v[0]).map(|p| { let (x, y) = e.persp.find(side, p, 0.).unwrap(); Point::new(x * flip, -y) });
                let (got, want) = (edges(&on), [a * Point::new(90., 0.), a * Point::new(0., 70.)].map(|p| p.to_vec2()));
                assert!((0..2).all(|i| (got[i] - want[i]).hypot() < 1e-4), "{inside} {side:?} {k}: {got:?} {want:?}");
                // e poi si trascina ancora senza cambiare forma
                let c = mid(&e);
                ops::transform(&mut e, &v, Affine::translate((9., 7.)));
                ops::settle(&mut e, &[]);
                let r = span(&e, &v).unwrap();
                assert!((mid(&e) - c).hypot() > 3. && (r.width() - (want[0].x.abs() + want[1].x.abs())).abs() < 1e-6);
            }
        } }
    }
    #[test]
    fn rotated_resized_and_odd_grids() {
        let (mut d, v) = doc(&[(500., 250., 90., 70.)]);
        place(&mut d, &v);
        let c = mean(&seen(&d, v[0]));
        ops::transform(&mut d, &v, Affine::rotate_about(0.4, c));
        ops::settle(&mut d, &[]);
        let c = mean(&seen(&d, v[0]));
        ops::transform(&mut d, &v, Affine::scale_about(1.5, c));
        ops::settle(&mut d, &[]);
        assert!(seen(&d, v[0]).iter().all(|p| p.is_finite()));
        // griglie impossibili: niente numeri assurdi
        for inside in [false, true] { for (l, r, o) in [((400., 500.), (400., 500.), (400., 500.)), ((1100., 200.), (-300., 200.), (400., 500.)), ((-300., 500.), (1100., 500.), (400., 500.)), ((399., 0.), (401., 0.), (400., 500.))] {
            d.persp = PerspGrid { on: true, left: l.into(), right: r.into(), origin: o.into(), inside };
            for s in [Side::Left, Side::Right, Side::Floor] {
                turn(&mut d, &v, s);
                ops::transform(&mut d, &v, Affine::translate((37., -21.)));
                ops::settle(&mut d, &[]);
                assert!(seen(&d, v[0]).iter().all(|p| p.is_finite() && p.to_vec2().hypot() < 1e6), "{s:?} {:?}", seen(&d, v[0]));
            }
        } }
    }
}
