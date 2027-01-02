//! Metamorfosi di sagome con buchi e di reti. La sagoma passa da una forma all'altra, i bordi interni la seguono,
//! ogni zona arriva al colore che trova dall'altra parte. Un buco senza compagno si chiude, due che ne incontrano uno si uniscono.
use crate::blob::Blob;
use crate::geom::{self, Poly};
use crate::model::*;
use crate::morph::{paint, pair};
use crate::netops::{self, Layer, Rule};
use kurbo::{BezPath, CubicBez, ParamCurve, ParamCurveArclen, PathSeg, Point, Rect, Shape, Vec2};

/// Passaggi in cui nessuna tolleranza dà l'area giusta.
#[cfg(test)]
pub static UNSURE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
type Pairs = Vec<(PathSeg, PathSeg)>;
/// A che punto del passaggio un buco senza compagno è già chiuso.
const SHUT: f64 = 4. / 7.;

/// Chi va con chi: a parità di numero uno a uno, altrimenti chi avanza va dal più vicino.
pub fn assign(n: usize, m: usize, cost: impl Fn(usize, usize) -> f64) -> Vec<(usize, usize)> {
    if n == 0 || m == 0 { return vec![] }
    let mut all: Vec<(f64, usize, usize)> = (0..n).flat_map(|i| (0..m).map(move |j| (i, j))).map(|(i, j)| (cost(i, j), i, j)).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut a, mut b) = (vec![None; n], vec![false; m]);
    for (_, i, j) in &all { if a[*i].is_none() && !b[*j] { a[*i] = Some(*j); b[*j] = true } }
    for _ in 0..4 { for i in 0..n { for k in 0..i {
        if let (Some(p), Some(q)) = (a[i], a[k]) { if cost(i, q) + cost(k, p) + 1e-12 < cost(i, p) + cost(k, q) { a.swap(i, k) } }
    } } }
    let mut o: Vec<(usize, usize)> = a.iter().enumerate().filter_map(|(i, j)| Some((i, (*j)?))).collect();
    o.extend(a.iter().enumerate().filter(|x| x.1.is_none()).map(|(i, _)| (i, all.iter().find(|x| x.1 == i).unwrap().2)));
    o.extend(b.iter().enumerate().filter(|x| !*x.1).map(|(j, _)| (all.iter().find(|x| x.2 == j).unwrap().1, j)));
    o
}
/// Porta un punto dentro una sagoma nel posto corrispondente dell'altra (coordinate del valor medio).
/// I punti sul contorno finiscono esattamente sul loro corrispondente.
pub struct Carry { a: Vec<Point>, b: Vec<Point>, near: f64 }
impl Carry {
    pub fn new(p: &[(PathSeg, PathSeg)], back: bool) -> Carry {
        let (mut a, mut b) = (vec![], vec![]);
        for (x, y) in p {
            let (x, y) = if back { (y, x) } else { (x, y) };
            let n = if matches!((x, y), (PathSeg::Line(_), PathSeg::Line(_))) { 1 } else { 10 };
            for k in 0..n { let t = k as f64 / n as f64; a.push(x.eval(t)); b.push(y.eval(t)) }
        }
        let r = a.iter().fold(Rect::from_points(a[0], a[0]), |r, p| r.union_pt(*p));
        Carry { a, b, near: r.width().max(r.height()).max(1e-9) * 1e-5 }
    }
    pub fn go(&self, p: Point) -> Point {
        let n = self.a.len();
        if let Some(i) = self.a.iter().position(|q| (*q - p).hypot() < self.near) { return self.b[i] }
        // tangente di metà dell'angolo sotto cui si vede ogni lato
        let mut half = vec![0.; n];
        for i in 0..n {
            let (u, v) = (self.a[i] - p, self.a[(i + 1) % n] - p);
            let (c, l) = (u.cross(v), (self.a[(i + 1) % n] - self.a[i]).hypot());
            if l < 1e-12 { continue }
            if c.abs() / l < self.near {
                if u.dot(v) < 0. { let k = u.hypot() / (u.hypot() + v.hypot()); return self.b[i].lerp(self.b[(i + 1) % n], k) }
                continue;
            }
            half[i] = (u.hypot() * v.hypot() - u.dot(v)) / c;
        }
        let (mut s, mut o) = (0., Vec2::ZERO);
        for i in 0..n {
            let w = (half[(i + n - 1) % n] + half[i]) / (self.a[i] - p).hypot();
            s += w;
            o += self.b[i].to_vec2() * w;
        }
        if s.abs() < 1e-12 { return p }
        (o / s).to_point()
    }
    fn curve(&self, c: &CubicBez) -> CubicBez {
        let (p, q) = (self.go(c.p0), self.go(c.p3));
        if netops::straight(c) { return CubicBez::new(p, p.lerp(q, 1. / 3.), p.lerp(q, 2. / 3.), q) }
        // la curva che passa per i punti a un terzo e a due terzi
        let (u, v) = (self.go(c.eval(1. / 3.)).to_vec2(), self.go(c.eval(2. / 3.)).to_vec2());
        let (p0, p3) = (p.to_vec2(), q.to_vec2());
        CubicBez::new(p, ((p0 * -5. + u * 18. - v * 9. + p3 * 2.) / 6.).to_point(), ((p0 * 2. - u * 9. + v * 18. - p3 * 5.) / 6.).to_point(), q)
    }
}
pub fn mix(a: &PathSeg, b: &PathSeg, t: f64) -> PathSeg {
    if let (PathSeg::Line(a), PathSeg::Line(b)) = (a, b) { return PathSeg::Line(kurbo::Line::new(a.p0.lerp(b.p0, t), a.p1.lerp(b.p1, t))) }
    let (a, b) = (geom::cubic(*a), geom::cubic(*b));
    PathSeg::Cubic(lerp(&a, &b, t))
}
fn lerp(a: &CubicBez, b: &CubicBez, t: f64) -> CubicBez { CubicBez::new(a.p0.lerp(b.p0, t), a.p1.lerp(b.p1, t), a.p2.lerp(b.p2, t), a.p3.lerp(b.p3, t)) }
pub fn closed(v: impl Iterator<Item = PathSeg>) -> BezPath {
    let mut b = BezPath::from_path_segments(v);
    b.close_path();
    b
}
/// Un buco: contorni accoppiati e tratto del passaggio in cui si muove. Fuori da lì, se `gone`, non c'è.
pub struct Hole { p: Pairs, from: f64, to: f64, alone: bool, /** si apre in fretta e poi rallenta */ soft: bool }
impl Hole {
    pub fn at(&self, t: f64) -> Option<BezPath> {
        if self.soft {
            // il centro si sposta con la massa, la misura ha un passo suo
            let shut = self.p.iter().all(|p| p.1.start() == p.1.end());
            let real = closed(self.p.iter().map(|p| if shut { p.0 } else { p.1 }));
            let (c, o) = (real.bounding_box().center(), if shut { self.p[0].1 } else { self.p[0].0 }.start());
            let (at, k) = if shut { (c.lerp(o, t), 1. - t) } else { (o.lerp(c, t), t) };
            let k = (k * std::f64::consts::FRAC_PI_2).sin();
            return (k > 1e-4).then(|| kurbo::Affine::translate(at.to_vec2()) * kurbo::Affine::scale(k) * kurbo::Affine::translate(-c.to_vec2()) * real);
        }
        let u = (t - self.from) / (self.to - self.from);
        if self.alone && (if self.from == 0. { u >= 1. - 1e-6 } else { u <= 1e-6 }) { return None }
        Some(closed(self.p.iter().map(|(a, b)| mix(a, b, u.clamp(0., 1.)))))
    }
}
/// Un tratto ridotto a un punto.
fn dot(s: &PathSeg, c: Point) -> PathSeg { match s { PathSeg::Line(_) => PathSeg::Line(kurbo::Line::new(c, c)), _ => PathSeg::Cubic(CubicBez::new(c, c, c, c)) } }
/// Accoppia i buchi di due sagome.
pub fn holes(a: &[Vec<PathSeg>], b: &[Vec<PathSeg>], outer: &[(PathSeg, PathSeg)]) -> (Vec<Hole>, bool) {
    let (go, back) = (Carry::new(outer, false), Carry::new(outer, true));
    let mid = |v: &[PathSeg]| closed(v.iter().copied()).bounding_box().center();
    if a.is_empty() || b.is_empty() {
        let mut o: Vec<Hole> = a.iter().map(|h| { let c = go.go(mid(h)); Hole { p: h.iter().map(|s| (*s, dot(s, c))).collect(), from: 0., to: SHUT, alone: true, soft: false } }).collect();
        // il centro d'arrivo è quello che si avrebbe alla fine: a metà strada il buco sta a metà strada
        for (h, s) in o.iter_mut().zip(a) { let (m, c) = (mid(s), go.go(mid(s))); let c = m.lerp(c, SHUT); h.p.iter_mut().for_each(|p| p.1 = dot(&p.0, c)) }
        o.extend(b.iter().map(|h| { let m = mid(h); let c = m.lerp(back.go(m), SHUT); Hole { p: h.iter().map(|s| (dot(s, c), *s)).collect(), from: 1. - SHUT, to: 1., alone: true, soft: false } }));
        return (o, false);
    }
    let (ca, cb): (Vec<Point>, Vec<Point>) = (a.iter().map(|h| go.go(mid(h))).collect(), b.iter().map(|h| mid(h)).collect());
    let v = assign(a.len(), b.len(), |i, j| (ca[i] - cb[j]).hypot2());
    (v.iter().map(|&(i, j)| Hole { p: pair(&a[i], &b[j], true), from: 0., to: 1., alone: false, soft: false }).collect(), v.len() > a.len().min(b.len()))
}

/// Tutto ciò che è pieno: sagome meno i loro buchi.
fn union(s: &[(Poly, Vec<Poly>)]) -> Poly {
    s.iter().map(|(p, h)| h.iter().fold(p.clone(), |p, h| if p.is_empty() { p } else { geom::boolean(&p, h, geom::Op::Difference) })).fold(vec![], |a, p| geom::boolean(&a, &p, geom::Op::Union))
}
/// Fonde sagome che si sovrappongono, ognuna già tolta dei suoi buchi. Le curve restano curve.
pub fn fused(v: &[(BezPath, Vec<BezPath>)]) -> Option<BezPath> {
    let curves = v.iter().flat_map(|(p, h)| p.segments().chain(h.iter().flat_map(|h| h.segments()))).map(geom::cubic).filter(|c| { let r = c.bounding_box(); r.width().max(r.height()) > 1e-9 }).collect();
    let s: Vec<(Poly, Vec<Poly>)> = v.iter().map(|(p, h)| (geom::to_poly(p, false), h.iter().map(|h| geom::to_poly(h, false)).collect())).collect();
    let whole = union(&s);
    let on = move |q: Point| s.iter().any(|s| geom::poly_contains(&s.0, q) && !s.1.iter().any(|h| geom::poly_contains(h, q))).then_some(0);
    let (n, sure) = netops::overlay_sure(&[Layer::curves(curves)], &Rule::Show(Box::new(on), vec![Some(Paint::Solid(Color::black()))]), geom::poly_area(&whole).abs())?;
    if !sure { return Some(geom::refit(&whole)) }
    let mut b = BezPath::new();
    for f in n.faces.iter().filter(|f| f.paint.is_some()) { for c in &f.cycles { b.extend(closed(walk(&n, c).into_iter()).elements().iter().copied()) } }
    Some(b)
}

// ---------- Un numero diverso di pezzi ----------
/// Una massa sola, coi buchi che si aprono e si chiudono per conto loro.
pub struct Split { blob: Blob, holes: Vec<Hole> }
type Shell = (Vec<PathSeg>, Vec<Vec<PathSeg>>);
impl Split {
    pub fn new(a: &[Shell], b: &[Shell]) -> Split {
        let area = |v: &[Shell]| -> (Poly, Vec<Vec<PathSeg>>, Rect) {
            let p: Vec<(Poly, Vec<Poly>)> = v.iter().map(|s| (geom::to_poly(&closed(s.0.iter().copied()), false), s.1.iter().map(|h| geom::to_poly(&closed(h.iter().copied()), false)).collect())).collect();
            let r = v.iter().map(|s| closed(s.0.iter().copied()).bounding_box()).reduce(|a, b| a.union(b)).unwrap_or_default();
            // un pezzo dentro il buco di un altro: buchi e pieni non si possono trattare a parte
            let nested = v.iter().enumerate().any(|(i, s)| p.iter().enumerate().any(|(k, q)| k != i && q.1.iter().any(|h| geom::poly_contains(h, s.0[0].start()))));
            if nested { return (union(&p), vec![], r) }
            (union(&p.into_iter().map(|q| (q.0, vec![])).collect::<Vec<_>>()), v.iter().flat_map(|s| s.1.iter().cloned()).collect(), r)
        };
        let ((pa, ha, ra), (pb, hb, rb)) = (area(a), area(b));
        // i buchi seguono l'ingombro
        let side = |r: Rect| { let c = [Point::new(r.x0, r.y0), Point::new(r.x1, r.y0), Point::new(r.x1, r.y1), Point::new(r.x0, r.y1)]; (0..4).map(|i| PathSeg::Line(kurbo::Line::new(c[i], c[(i + 1) % 4]))).collect::<Vec<_>>() };
        let mut h = holes(&ha, &hb, &side(ra).into_iter().zip(side(rb)).collect::<Vec<_>>()).0;
        for h in h.iter_mut().filter(|h| h.alone) {
            let grow = h.from > 0.;
            let to = crate::morph::fit(if grow { rb } else { ra }, if grow { ra } else { rb });
            let v: Vec<PathSeg> = h.p.iter().map(|p| if grow { p.1 } else { p.0 }).collect();
            let c = to * closed(v.into_iter()).bounding_box().center();
            for p in &mut h.p { if grow { p.0 = dot(&p.1, c) } else { p.1 = dot(&p.0, c) } }
            (h.from, h.to, h.soft) = (0., 1., true);
        }
        Split { blob: Blob::new(&pa, &pb, ra, rb), holes: h }
    }
    pub fn at(&self, t: f64) -> BezPath {
        let b = self.blob.at(t);
        let h: Vec<BezPath> = self.holes.iter().filter_map(|h| h.at(t)).collect();
        if h.is_empty() { return b }
        fused(&[(b.clone(), h)]).unwrap_or_default()
    }
}
/// Colori di una massa: prima le zone di partenza, poi un gradiente libero, infine le zone d'arrivo.
struct Hues { a: Vec<(Poly, f64, Option<Paint>)>, b: Vec<(Poly, f64, Option<Paint>)>, dots: Vec<((Point, Color), (Point, Color))> }
impl Hues {
    fn new(a: &Network, b: &Network, ra: Rect, rb: Rect) -> Hues {
        let list = |n: &Network| {
            let blank = n.faces.iter().all(|f| f.paint.is_none());
            let mut v: Vec<_> = n.faces.iter().filter(|f| blank || f.paint.is_some()).map(|f| { let p = geom::to_poly(&n.face_path(f), true); let a = geom::poly_area(&p).abs(); (p, a, f.paint.clone()) }).collect();
            v.sort_by(|a, b| b.1.total_cmp(&a.1));
            v
        };
        let (a, b) = (list(a), list(b));
        let polys = |v: &[(Poly, f64, Option<Paint>)]| v.iter().map(|x| (x.0.clone(), x.1)).collect::<Vec<_>>();
        let (qa, qb) = (polys(&a), polys(&b));
        let (ab, ba) = (crate::morph::fit(ra, rb), crate::morph::fit(rb, ra));
        let mut used = std::collections::HashSet::new();
        // i punti di una zona: quelli del suo gradiente libero, o uno solo
        let marks = |x: &(Poly, f64, Option<Paint>)| match &x.2 { Some(Paint::Freeform(v)) => v.iter().map(|d| d.0).collect::<Vec<_>>(), _ => geom::centroid(&x.0).map(|c| c.0).filter(|c| geom::poly_contains(&x.0, *c)).or(geom::interior(&x.0)).into_iter().collect() };
        let some = Color::rgb(1., 1., 1.);
        let mut dots = vec![];
        for y in b.iter().take(24) { for q in marks(y) {
            let p = ba * q;
            let k = face_at(&qa, p);
            used.insert(k);
            let end = tint(&y.2, q, rb, &some);
            dots.push(((p, tint(&a[k].2, p, ra, &end)), (q, end)));
        } }
        for (_, x) in a.iter().enumerate().take(24).filter(|x| !used.contains(&x.0)) { for p in marks(x) {
            let q = ab * p;
            let start = tint(&x.2, p, ra, &some);
            dots.push(((p, start.clone()), (q, tint(&b[face_at(&qb, q)].2, q, rb, &start))));
        } }
        Hues { a, b, dots }
    }
}

// ---------- Reti ----------
enum Line { /** tratti del contorno, in ordine */ Rim(Vec<usize>), Free(CubicBez, CubicBez) }
/// Le zone di una delle due reti dentro una sagoma, com'erano prima di bucarla, seguite per tutto il passaggio.
struct Skin { lines: Vec<Line>, faces: Vec<(Vec<Vec<(usize, bool)>>, Option<Paint>)> }
impl Skin {
    fn curves(&self, t: f64) -> impl Iterator<Item = CubicBez> + '_ { self.lines.iter().filter_map(move |l| if let Line::Free(a, b) = l { Some(lerp(a, b, t)) } else { None }) }
    fn polys(&self, rim: &[(PathSeg, PathSeg)], t: f64) -> Vec<(Poly, f64)> {
        if self.faces.len() == 1 { return vec![(vec![], 0.)] }
        self.faces.iter().map(|(cyc, _)| {
            let mut b = BezPath::new();
            for c in cyc {
                b.extend(closed(c.iter().flat_map(|&(e, rev)| {
                    let mut v: Vec<PathSeg> = match &self.lines[e] { Line::Rim(k) => k.iter().map(|i| mix(&rim[*i].0, &rim[*i].1, t)).collect(), Line::Free(a, b) => vec![PathSeg::Cubic(lerp(a, b, t))] };
                    if rev { v.reverse(); v.iter_mut().for_each(|s| *s = s.reverse()) }
                    v
                })).elements().iter().copied());
            }
            let p = geom::to_poly(&b, true);
            let a = geom::poly_area(&p).abs();
            (p, a)
        }).collect()
    }
}
/// La zona di quel punto; appena fuori da tutte, per gli arrotondamenti, la più vicina.
fn face_at(p: &[(Poly, f64)], q: Point) -> usize {
    if p.len() < 2 { return 0 }
    let hit = (0..p.len()).filter(|i| geom::poly_contains(&p[*i].0, q)).min_by(|a, b| p[*a].1.total_cmp(&p[*b].1));
    hit.unwrap_or_else(|| {
        let far = |i: usize| p[i].0.iter().flat_map(|c| (0..c.len()).map(move |k| {
            let (a, b) = (Point::new(c[k][0], c[k][1]), Point::new(c[(k + 1) % c.len()][0], c[(k + 1) % c.len()][1]));
            let l = b - a;
            (a + l * ((q - a).dot(l) / l.hypot2().max(1e-12)).clamp(0., 1.) - q).hypot2()
        })).fold(f64::MAX, f64::min);
        (0..p.len()).min_by(|a, b| far(*a).total_cmp(&far(*b))).unwrap()
    })
}
/// Una parte piena della rete, senza i suoi buchi: `net` ha le zone richiuse dove c'erano.
struct Island { net: Network, rim: Vec<(usize, bool)>, holes: Vec<Vec<PathSeg>> }
fn cub(n: &Network, e: usize) -> CubicBez { let e = &n.edges[e]; CubicBez::new(n.verts[e.a], e.ha, e.hb, n.verts[e.b]) }
fn walk(n: &Network, c: &[(usize, bool)]) -> Vec<PathSeg> {
    c.iter().map(|&(e, r)| {
        let c = cub(n, e);
        let s = if netops::straight(&c) { PathSeg::Line(kurbo::Line::new(c.p0, c.p3)) } else { PathSeg::Cubic(c) };
        if r { s.reverse() } else { s }
    }).collect()
}
/// Come proseguono le linee interrotte da un buco: coppie che non si incrociano e non mescolano zone diverse, le più dritte possibile.
fn through(at: &[(Point, Vec2)], same: &dyn Fn(usize, usize) -> bool) -> Option<Vec<(usize, usize)>> {
    let n = at.len();
    if n % 2 == 1 || n > 12 { return None }
    fn rec(v: &[usize], n: usize, at: &[(Point, Vec2)], same: &dyn Fn(usize, usize) -> bool) -> Option<(f64, Vec<(usize, usize)>)> {
        let Some(&i) = v.first() else { return Some((0., vec![])) };
        (1..v.len()).step_by(2).filter_map(|k| {
            let j = v[k];
            // arco x: da x al successivo
            if !same(i, (j + n - 1) % n) || !same((i + n - 1) % n, j) { return None }
            let d = at[j].0 - at[i].0;
            let bend = |u: Vec2, v: Vec2| 1. - u.dot(v) / (u.hypot() * v.hypot()).max(1e-12);
            let c = bend(at[i].1, d) + bend(at[j].1, -d);
            let (a, b) = (rec(&v[1..k], n, at, same)?, rec(&v[k + 1..], n, at, same)?);
            Some((c + a.0 + b.0, [vec![(i, j)], a.1, b.1].concat()))
        }).min_by(|a, b| a.0.total_cmp(&b.0))
    }
    rec(&(0..n).collect::<Vec<_>>(), n, at, same).map(|r| r.1)
}
/// Bordi che arrivano a un nodo.
fn touching(n: &Network, v: usize) -> impl Iterator<Item = usize> + '_ { (0..n.edges.len()).filter(move |e| n.edges[*e].a == v || n.edges[*e].b == v) }
fn islands(net: &Network) -> Vec<Island> {
    let eps = geom::net_eps(&net.verts);
    let blank = net.faces.iter().all(|f| f.paint.is_none());
    let mut side = vec![[None::<usize>; 2]; net.edges.len()];
    for (i, f) in net.faces.iter().enumerate().filter(|f| blank || f.1.paint.is_some()) {
        for &(e, r) in f.cycles.iter().flatten() { if let Some(s) = side.get_mut(e) { s[r as usize] = Some(i) } }
    }
    let sub = |keep: &[usize]| Network { verts: net.verts.clone(), edges: keep.iter().map(|e| net.edges[*e].clone()).collect(), faces: vec![] };
    let rim: Vec<usize> = (0..side.len()).filter(|i| side[*i][0].is_some() != side[*i][1].is_some()).collect();
    let hull = sub(&rim);
    // piena o vuota lo dice il bordo stesso
    let shells: Vec<NetFace> = geom::net_faces(&hull, eps).into_iter().filter(|f| { let (e, r) = f.cycles[0][0]; side[rim[e]][r as usize].is_some() }).collect();
    let solid: Vec<Poly> = shells.iter().map(|f| geom::to_poly(&hull.face_path(f), true)).collect();
    let home: Vec<Option<usize>> = net.faces.iter().map(|f| { let q = geom::interior(&geom::to_poly(&net.face_path(f), true))?; solid.iter().position(|s| geom::poly_contains(s, q)) }).collect();
    shells.iter().enumerate().map(|(k, sh)| {
        let orig = |c: &[(usize, bool)]| c.iter().map(|&(e, r)| (rim[e], r)).collect::<Vec<_>>();
        let outer = orig(&sh.cycles[0]);
        let mut keep: Vec<usize> = (0..side.len()).filter(|e| side[*e].iter().flatten().any(|f| home[*f] == Some(k)) && (side[*e][0].is_some() == side[*e][1].is_some())).collect();
        let inner = keep.clone();
        keep.extend(outer.iter().map(|e| e.0));
        let mut o = sub(&keep);
        let mut own: Vec<Option<[Option<usize>; 2]>> = keep.iter().map(|e| Some(side[*e])).collect();
        let mut gaps = vec![];
        for h in &sh.cycles[1..] {
            let h = orig(h);
            gaps.push(walk(net, &h));
            // linee interne che finiscono sul buco: dove, con che direzione, e la zona fino alla prossima
            let mut ends: Vec<(usize, Vec2, usize)> = vec![];
            for &(e, r) in &h {
                let v = if r { net.edges[e].b } else { net.edges[e].a };
                let face = side[e][r as usize].unwrap();
                let hit: Vec<Vec2> = inner.iter().filter_map(|i| { let (c, e) = (cub(net, *i), &net.edges[*i]); if e.a == v { Some(c.p0 - c.eval(0.05)) } else if e.b == v { Some(c.p3 - c.eval(0.95)) } else { None } }).collect();
                if !hit.is_empty() { ends.push((v, hit.into_iter().sum::<Vec2>(), face)) }
            }
            if ends.len() < 2 { continue }
            let same = |a: usize, b: usize| ends[a].2 == ends[b].2 || net.faces[ends[a].2].paint == net.faces[ends[b].2].paint && !blank;
            let mut link = |o: &mut Network, a: usize, b: usize| {
                let (p, q) = (o.verts[a], o.verts[b]);
                o.edges.push(NetEdge { a, b, ha: p.lerp(q, 1. / 3.), hb: p.lerp(q, 2. / 3.) });
                own.push(None);
            };
            match through(&ends.iter().map(|e| (net.verts[e.0], e.1)).collect::<Vec<_>>(), &same) {
                Some(v) => for (a, b) in v { link(&mut o, ends[a].0, ends[b].0) },
                None => {
                    o.verts.push(gaps.last().map(|g| closed(g.iter().copied()).bounding_box().center()).unwrap());
                    let c = o.verts.len() - 1;
                    for e in &ends { link(&mut o, e.0, c) }
                }
            }
        }
        // una linea dritta interrotta dal buco torna una linea sola: spezzata, si piegherebbe strada facendo
        let mut v = 0;
        while v < o.verts.len() {
            let at: Vec<usize> = touching(&o, v).collect();
            if let [i, j] = at[..] {
                let far = |e: usize| if o.edges[e].a == v { o.edges[e].b } else { o.edges[e].a };
                let (a, b, c) = (far(i), far(j), o.verts[v]);
                let (p, q) = (c - o.verts[a], o.verts[b] - c);
                let on_rim = [i, j].iter().any(|e| (inner.len()..keep.len()).contains(e));
                if a != b && a != v && b != v && !on_rim && netops::straight(&cub(&o, i)) && netops::straight(&cub(&o, j)) && p.dot(q) > 0. && p.cross(q).abs() < p.hypot() * q.hypot() * 0.01 {
                    // le zone ai lati, viste da `a` verso `b`
                    let turn = |e: usize, ahead: bool| own[e].map(|s| if ahead { s } else { [s[1], s[0]] });
                    let s = turn(i, o.edges[i].b == v).or(turn(j, o.edges[j].a == v));
                    let (x, y) = (o.verts[a], o.verts[b]);
                    let (first, other) = (i.min(j), i.max(j));
                    o.edges[first] = NetEdge { a, b, ha: x.lerp(y, 1. / 3.), hb: x.lerp(y, 2. / 3.) };
                    own[first] = s;
                    // il posto degli altri bordi non cambia: quello tolto diventa un punto
                    o.edges[other] = NetEdge { a: usize::MAX, b: usize::MAX, ha: x, hb: x };
                    continue;
                }
            }
            v += 1;
        }
        let gone: Vec<usize> = (0..o.edges.len()).filter(|e| o.edges[*e].a == usize::MAX).collect();
        let before = |e: usize| gone.iter().filter(|g| **g < e).count();
        let rim_at: Vec<(usize, bool)> = (inner.len()..keep.len()).zip(&outer).map(|(i, e)| (i - before(i), e.1)).collect();
        for g in gone.iter().rev() { o.edges.remove(*g); own.remove(*g); }
        o.faces = geom::net_faces(&o, eps);
        let paints: Vec<Option<Paint>> = o.faces.iter().map(|f| {
            let mut v: Vec<(usize, f64)> = vec![];
            for &(e, r) in f.cycles.iter().flatten() {
                let Some(i) = own[e].and_then(|s| s[r as usize]) else { continue };
                let l = cub(&o, e).arclen(1e-2);
                match v.iter_mut().find(|x| x.0 == i) { Some(x) => x.1 += l, None => v.push((i, l)) }
            }
            v.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).and_then(|x| net.faces[x.0].paint.clone())
        }).collect();
        o.faces.iter_mut().zip(paints).for_each(|(f, p)| f.paint = p);
        Island { rim: rim_at, net: o, holes: gaps }
    }).collect()
}
fn skin(i: &Island, rim: &[(PathSeg, PathSeg)], back: bool) -> Skin {
    let c = Carry::new(rim, back);
    let on = |s: &(PathSeg, PathSeg)| if back { s.1.start() } else { s.0.start() };
    let spot = |v: usize| { let p = i.net.verts[v]; (0..rim.len()).min_by(|a, b| (on(&rim[*a]) - p).hypot2().total_cmp(&(on(&rim[*b]) - p).hypot2())).unwrap() };
    let lines = (0..i.net.edges.len()).map(|e| match i.rim.iter().find(|r| r.0 == e) {
        Some(&(_, rev)) => {
            let (a, b) = (i.net.edges[e].a, i.net.edges[e].b);
            let (from, to) = if rev { (spot(b), spot(a)) } else { (spot(a), spot(b)) };
            let n = (to + rim.len() - from) % rim.len();
            let mut v: Vec<usize> = (0..if n == 0 { rim.len() } else { n }).map(|k| (from + k) % rim.len()).collect();
            // qui il verso è quello del bordo: chi lo percorre al contrario gira i tratti
            if rev { v.reverse() }
            (v, rev)
        }
        None => (vec![], false),
    }).enumerate().map(|(e, (v, _))| if v.is_empty() { let a = cub(&i.net, e); let b = c.curve(&a); if back { Line::Free(b, a) } else { Line::Free(a, b) } } else { Line::Rim(v) }).collect();
    Skin { lines, faces: i.net.faces.iter().map(|f| (f.cycles.clone(), f.paint.clone())).collect() }
}
struct Piece { rim: Pairs, holes: Vec<Hole>, a: Skin, b: Skin }
/// Colore di una zona in un punto; se non ne ha, l'altro del tutto trasparente.
fn tint(p: &Option<Paint>, q: Point, r: Rect, other: &Color) -> Color {
    match p { Some(p) => crate::morph::sample(p, q, crate::morph::size(r)), None => { let mut c = other.clone(); c.a = 0.; c } }
}
fn edge(v: &[Piece], t: f64) -> Option<BezPath> {
    let v: Vec<(BezPath, Vec<BezPath>)> = v.iter().map(|p| (closed(p.rim.iter().map(|(a, b)| mix(a, b, t))), p.holes.iter().filter_map(|h| h.at(t)).collect())).collect();
    fused(&v)
}
pub struct NetMorph(Kinds, Option<Melt>);
/// Dall'altra parte c'è un gradiente libero: i colori delle zone ne diventano i punti e i confini si sciolgono.
struct Melt { dots: Vec<((Point, Color), (Point, Color))>, /** la rete è all'arrivo */ back: bool }
/// Entro che punto del passaggio i confini fra le zone si sono sciolti.
const MELT: f64 = 1. / 7.;
impl Melt {
    /// Quanto manca allo scioglimento: 0 zone nette, 1 gradiente unico.
    fn done(&self, t: f64) -> f64 { ((if self.back { 1. - t } else { t }) / MELT).min(1.) }
    fn at(&self, t: f64) -> Vec<(Point, Color)> { self.dots.iter().map(|(a, b)| (a.0.lerp(b.0, t), a.1.lerp(&b.1, t as f32))).collect() }
}
enum Kinds { /** stessa struttura: si muovono i nodi */ Same(Network, Network), Pieces(Vec<Piece>), /** numero diverso di pezzi */ Split(Split, Hues) }
impl NetMorph {
    pub fn new(a: Network, b: Network, twins: bool) -> Option<NetMorph> {
        let ends = |n: &Network| n.edges.iter().map(|e| (e.a, e.b)).collect::<Vec<_>>();
        if twins && a.verts.len() == b.verts.len() && ends(&a) == ends(&b) && a.faces.len() == b.faces.len() && a.faces.iter().zip(&b.faces).all(|(x, y)| x.cycles == y.cycles && x.paint.is_some() == y.paint.is_some()) {
            return Some(NetMorph(Kinds::Same(a, b), None));
        }
        let (ia, ib) = (islands(&a), islands(&b));
        if ia.is_empty() || ib.is_empty() { return None }
        let (ra, rb) = (path_bbox(&a.edges_path()), path_bbox(&b.edges_path()));
        if ia.len() != ib.len() {
            let shells = |v: &[Island]| v.iter().map(|i| (walk(&i.net, &i.rim), i.holes.clone())).collect::<Vec<Shell>>();
            return Some(NetMorph(Kinds::Split(Split::new(&shells(&ia), &shells(&ib)), Hues::new(&a, &b, ra, rb)), None));
        }
        let place = |v: &[Island], r: Rect| v.iter().map(|i| { let q = closed(walk(&i.net, &i.rim).into_iter()).bounding_box(); (Vec2::new((q.center().x - r.x0) / r.width().max(1e-9), (q.center().y - r.y0) / r.height().max(1e-9)), (q.area() / r.area().max(1e-9)).sqrt()) }).collect::<Vec<_>>();
        let (pa, pb) = (place(&ia, ra), place(&ib, rb));
        Some(NetMorph(Kinds::Pieces(assign(ia.len(), ib.len(), |i, j| (pa[i].0 - pb[j].0).hypot2() + (pa[i].1 - pb[j].1).powi(2) * 0.5).into_iter().map(|(i, j)| {
            let (x, y) = (&ia[i], &ib[j]);
            let rim = pair(&walk(&x.net, &x.rim), &walk(&y.net, &y.rim), true);
            let holes = holes(&x.holes, &y.holes, &rim).0;
            Piece { a: skin(x, &rim, false), b: skin(y, &rim, true), rim, holes }
        }).collect()), None))
    }
    /// Prepara lo scioglimento, se la forma che non è una rete ha un gradiente libero.
    pub fn melt(&mut self, back: bool, ra: Rect, rb: Rect) {
        let Kinds::Pieces(v) = &self.0 else { return };
        let (net, solid) = if back { (rb, ra) } else { (ra, rb) };
        fn both(p: &Piece, back: bool) -> (&Skin, &Skin) { if back { (&p.b, &p.a) } else { (&p.a, &p.b) } }
        let Some(goal) = v.first().and_then(|p| both(p, back).1.faces.first()).and_then(|f| f.1.clone()) else { return };
        let Paint::Freeform(points) = &goal else { return };
        let at_net = if back { 1. } else { 0. };
        let place: Vec<_> = v.iter().map(|p| (geom::to_poly(&closed(p.rim.iter().map(|s| if back { s.0 } else { s.1 })), false), both(p, back).0.polys(&p.rim, at_net), Carry::new(&p.rim, !back), Carry::new(&p.rim, back), both(p, back).0)).collect();
        let to_net = crate::morph::fit(solid, net);
        let mut used = std::collections::HashSet::new();
        let mut dots: Vec<((Point, Color), (Point, Color))> = points.iter().map(|(q, c)| {
            // il colore è quello della zona che sta lì, seguendo la sagoma
            let i = place.iter().position(|p| geom::poly_contains(&p.0, *q)).unwrap_or(0);
            let inside = if geom::poly_contains(&place[i].0, *q) { place[i].2.go(*q) } else { to_net * *q };
            let k = face_at(&place[i].1, inside);
            used.insert((i, k));
            ((to_net * *q, tint(&place[i].4.faces[k].1, inside, net, c)), (*q, c.clone()))
        }).collect();
        // una zona dove non cade nessun punto ne riceve uno suo, altrimenti il suo colore sparirebbe di colpo
        let mut more: Vec<(f64, usize, usize)> = place.iter().enumerate().flat_map(|(i, p)| p.1.iter().enumerate().map(move |(k, f)| (f.1, i, k))).filter(|x| x.0 > net.area() * 0.01 && !used.contains(&(x.1, x.2))).collect();
        more.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, i, k) in more.into_iter().take(24) {
            let Some(q) = geom::interior(&place[i].1[k].0) else { continue };
            let there = place[i].3.go(q);
            let c = crate::morph::sample(&goal, there, crate::morph::size(solid));
            dots.push(((q, tint(&place[i].4.faces[k].1, q, net, &c)), (there, c)));
        }
        if back { dots.iter_mut().for_each(|d| std::mem::swap(&mut d.0, &mut d.1)) }
        self.1 = Some(Melt { dots, back });
    }
    #[cfg(test)]
    pub fn dots(&self, back: bool) -> Paint { Paint::Freeform(self.1.as_ref().unwrap().at(if back { 1. } else { 0. })) }
    /// La forma unica col suo gradiente, quando i confini sono già sciolti.
    pub fn melted(&self, t: f64) -> Option<(BezPath, Paint)> {
        let (Some(m), Kinds::Pieces(v)) = (&self.1, &self.0) else { return None };
        if m.done(t) < 1. - 1e-6 { return None }
        Some((edge(v, t)?, Paint::Freeform(m.at(t))))
    }
    /// Solo il bordo esterno e i buchi, senza i confini fra le zone.
    pub fn rim(&self, t: f64) -> Option<BezPath> { if let Kinds::Pieces(v) = &self.0 { edge(v, t) } else { None } }
    /// Quando i pezzi cambiano numero: strati dal basso in alto, forma e colore.
    pub fn split(&self, t: f64, ra: Rect, rb: Rect) -> Option<Vec<(BezPath, Option<Paint>)>> {
        let Kinds::Split(s, h) = &self.0 else { return None };
        let b = s.at(t);
        if h.a.iter().chain(&h.b).all(|x| x.2.is_none()) { return Some(vec![(b, None)]) }
        if let ([x], [y]) = (&h.a[..], &h.b[..]) {
            if let (Some(x), Some(y)) = (&x.2, &y.2) {
                if !crate::morph::apart(x, y) { return Some(vec![(b, Some(paint(x, y, t, ra, rb)))]) }
                let (p, q) = crate::morph::relay(x, y, t, ra, rb);
                return Some(vec![(b.clone(), Some(p)), (b, Some(q))]);
            }
        }
        let mut o = vec![(b.clone(), Some(Paint::Freeform(h.dots.iter().map(|(x, y)| (x.0.lerp(y.0, t), x.1.lerp(&y.1, (t * std::f64::consts::FRAC_PI_2).sin() as f32))).collect())))];
        // vicino agli estremi le zone hanno ancora, o già, il loro confine netto
        let (v, r, k) = if t < 0.5 { (&h.a, ra, 1. - t / MELT) } else { (&h.b, rb, 1. - (1. - t) / MELT) };
        if k > 1e-6 {
            // i due strati insieme devono coprire quanto uno solo: ciò che è trasparente non si raddoppia
            if let Some(Paint::Freeform(v)) = &mut o[0].1 { for (_, c) in v.iter_mut().filter(|c| c.1.a < 1.) { c.a = c.a * (1. - k as f32) / (1. - c.a * k as f32) } }
            let (whole, to) = (geom::to_poly(&b, false), crate::morph::fit(r, s.blob.frame(t)));
            for (z, _, p) in v {
                let Some(p) = p else { continue };
                let z: Poly = z.iter().map(|c| c.iter().map(|q| { let q = to * Point::new(q[0], q[1]); [q.x, q.y] }).collect()).collect();
                let z = geom::boolean(&z, &whole, geom::Op::Intersect);
                if z.is_empty() { continue }
                let mut p = p.clone();
                p.transform(to);
                p.colors_mut().into_iter().for_each(|c| c.a *= k as f32);
                o.push((geom::refit(&z), Some(p)));
            }
        }
        Some(o)
    }
    /// Il passaggio e, se due gradienti di tipo diverso si danno il cambio, un secondo strato da mettere sopra.
    /// `lines`: i confini si vedono, quindi restano anche fra zone uguali.
    pub fn at(&self, t: f64, ra: Rect, rb: Rect, lines: bool) -> Option<(Network, Option<Network>)> {
        let over = std::cell::RefCell::new(vec![]);
        let mut n = self.under(t, ra, rb, lines, &over)?;
        let over = over.into_inner();
        if over.is_empty() { return Some((n, None)) }
        let mut top = n.clone();
        for (f, g) in n.faces.iter_mut().zip(&mut top.faces) {
            g.paint = None;
            if let Some(Paint::Pattern { id: 0, xf, .. }) = &f.paint {
                let k = xf.as_coeffs()[4] as usize;
                let (a, b): &(Paint, Paint) = &over[k];
                (f.paint, g.paint) = (Some(a.clone()), Some(b.clone()));
            }
        }
        Some((n, Some(top)))
    }
    fn under(&self, t: f64, ra: Rect, rb: Rect, lines: bool, over: &std::cell::RefCell<Vec<(Paint, Paint)>>) -> Option<Network> {
        let blend = |a: &Option<Paint>, b: &Option<Paint>| {
            // il colore che da una parte non c'è compare o scompare
            let fade = |p: &Paint, k: f64, from: Rect, to: Rect| { let mut q = p.clone(); q.transform(crate::morph::fit(from, to)); q.colors_mut().into_iter().for_each(|c| c.a *= k as f32); q };
            if let Some(m) = &self.1 {
                // ogni zona parte dal suo colore e raggiunge il gradiente di tutte
                let (k, (own, r)) = (m.done(t), if m.back { (b, rb) } else { (a, ra) });
                return Some(Paint::Freeform(m.at(t).into_iter().zip(&m.dots).map(|((q, c), d)| { let o = tint(own, if m.back { d.1.0 } else { d.0.0 }, r, &c); (q, o.lerp(&c, k as f32)) }).collect()));
            }
            Some(match (a, b) {
                (Some(a), Some(b)) if crate::morph::apart(a, b) => {
                    // segnaposto: il numero della coppia, ripreso in `at`
                    let mut v = over.borrow_mut();
                    v.push(crate::morph::relay(a, b, t, ra, rb));
                    Paint::Pattern { id: 0, xf: kurbo::Affine::translate(((v.len() - 1) as f64, 0.)), fixed: false }
                }
                (Some(a), Some(b)) => paint(a, b, t, ra, rb),
                (Some(a), None) => { let p = fade(a, 1. - t, ra, ra); paint(&p, &fade(a, 1. - t, ra, rb), t, ra, rb) }
                (None, Some(b)) => { let p = fade(b, t, rb, rb); paint(&fade(b, t, rb, ra), &p, t, ra, rb) }
                _ => return None,
            })
        };
        let v = match &self.0 {
            Kinds::Same(a, b) => return Some(Network {
                verts: a.verts.iter().zip(&b.verts).map(|(p, q)| p.lerp(*q, t)).collect(),
                edges: a.edges.iter().zip(&b.edges).map(|(p, q)| NetEdge { a: p.a, b: p.b, ha: p.ha.lerp(q.ha, t), hb: p.hb.lerp(q.hb, t) }).collect(),
                faces: a.faces.iter().zip(&b.faces).map(|(p, q)| NetFace { cycles: p.cycles.clone(), paint: blend(&p.paint, &q.paint) }).collect(),
            }),
            Kinds::Pieces(v) => v,
            Kinds::Split(..) => return None,
        };
        let mut curves: Vec<CubicBez> = vec![];
        let mut paints = vec![];
        let mut pairs: Vec<(&Option<Paint>, &Option<Paint>)> = vec![];
        let solid: Vec<_> = v.iter().map(|p| {
            let rim = closed(p.rim.iter().map(|(a, b)| mix(a, b, t)));
            curves.extend(rim.segments().map(geom::cubic));
            let gaps: Vec<Poly> = p.holes.iter().filter_map(|h| h.at(t)).map(|h| { curves.extend(h.segments().map(geom::cubic)); geom::to_poly(&h, false) }).collect();
            curves.extend(p.a.curves(t).chain(p.b.curves(t)));
            let base = paints.len();
            for a in &p.a.faces { for b in &p.b.faces { pairs.push((&a.1, &b.1)); paints.push(blend(&a.1, &b.1)) } }
            (geom::to_poly(&rim, false), gaps, p.a.polys(&p.rim, t), p.b.polys(&p.rim, t), base)
        }).collect();
        curves.retain(|c| { let r = c.bounding_box(); r.width().max(r.height()) > 1e-9 });
        let area = geom::poly_area(&union(&solid.iter().map(|s| (s.0.clone(), s.1.clone())).collect::<Vec<_>>())).abs();
        // zone vicine con lo stesso gradiente o la stessa trasparenza diventano una: fra le due si vedrebbe un filo
        let same: Vec<usize> = (0..paints.len()).map(|i| {
            if lines || self.1.is_some() || matches!(&paints[i], None | Some(Paint::Solid(Color { a: 1., .. }))) { return i }
            (0..i).find(|k| pairs[*k] == pairs[i]).unwrap_or(i)
        }).collect();
        let who = move |q: Point| solid.iter().find(|s| geom::poly_contains(&s.0, q) && !s.1.iter().any(|h| geom::poly_contains(h, q))).map(|s| same[s.4 + face_at(&s.2, q) * s.3.len() + face_at(&s.3, q)]);
        let (n, sure) = netops::overlay_sure(&[Layer::curves(curves)], &Rule::Show(Box::new(who), paints), area)?;
        #[cfg(test)]
        if !sure { UNSURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
        let _ = sure;
        Some(n)
    }
}
pub fn layer(b: &BezPath, evenodd: bool, p: Option<Paint>) -> Layer { Layer::shape(b, evenodd, p) }
/// Più forme, dal basso in alto, in una rete sola.
pub fn joined(mut l: Vec<Layer>) -> Option<Network> {
    // l'unione tiene il colore del primo strato: qui si vede quello che sta sopra
    l.reverse();
    netops::overlay(&l, &Rule::Union)
}
/// Una forma qualsiasi come rete di una o più zone, nelle coordinate della metamorfosi.
pub fn as_net(doc: &Doc, n: &Node, path: &BezPath, style: &Style) -> Option<Network> {
    if let Kind::Net(net) = &n.kind { return (!net.edges.is_empty()).then(|| netops::moved(net, n.xf)) }
    let top = style.iter().rev().find(|s| s.visible && matches!(s.look, Look::Fill { .. }));
    let p = top.map(|s| { let mut p = s.paint().clone(); if s.opacity < 1. { p.colors_mut().into_iter().for_each(|c| c.a *= s.opacity) } p });
    // di un grafo ogni pezzo è una zona del suo colore
    if let Kind::Graph(g) = &n.kind {
        let v: Vec<(BezPath, Option<Paint>)> = g.eval(&|id| crate::scene::obj_items(doc, id)).into_iter().map(|i| {
            let fill = i.look(&n.style).into_iter().rev().find(|s| s.visible && matches!(s.look, Look::Fill { .. })).map(|s| { let mut p = s.paint().clone(); if i.style.is_some() { p.transform(n.xf) } p });
            (n.xf * i.path, fill)
        }).collect();
        if v.len() > 1 && v.len() <= 200 { let net = geom::build_network(&v); if net.edges.len() <= 3000 { return (!net.edges.is_empty()).then_some(net) } }
    }
    netops::overlay(&[Layer::shape(path, matches!(top.map(|s| &s.look), Some(Look::Fill { evenodd: true, .. })), p)], &Rule::Union)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops;
    fn col(r: f32, g: f32, b: f32) -> Paint { Paint::Solid(Color::rgb(r, g, b)) }
    fn area(p: &BezPath) -> f64 { geom::poly_area(&geom::to_poly(p, true)).abs() }
    const STAR: [(f64, f64); 10] = [(123., 27.), (147., 86.), (208., 93.), (167., 132.), (178., 195.), (123., 162.), (68., 195.), (83., 132.), (34., 92.), (98., 86.)];
    fn poly(v: &[(f64, f64)]) -> BezPath { let mut b = BezPath::new(); for (i, p) in v.iter().enumerate() { if i == 0 { b.move_to(*p) } else { b.line_to(*p) } } b.close_path(); b }
    fn round(x: f64, y: f64, r: f64) -> BezPath { ellipse_path(Point::new(x, y), r, r) }
    fn square(k: f64) -> BezPath { Rect::new(1312. - k, 117. - k, 1312. + k, 117. + k).to_path(0.1) }
    /// Le nove prove disegnate a mano: stella piena, divisa in due, divisa in tre; senza buchi, con uno, con due.
    fn case(row: usize, col_: usize) -> (Node, Node) {
        let (green, pink, blue) = (col(0., 1., 0.33), col(1., 0., 0.9), col(0.35, 0., 1.));
        let gaps = [vec![], vec![round(123., 122., 34.)], vec![round(109., 115., 15.), round(139., 138., 15.)]][col_].clone();
        let whole = |b: BezPath, h: &[BezPath], p: Paint| { let mut b = b; h.iter().for_each(|h| b.extend(h.reverse_subpaths().elements().iter().copied())); Node::new("a", Kind::Path(bez_to_subs(&b)), vec![AppItem::fill(p)]) };
        let end = whole(square(78.), &if col_ == 2 { vec![square(26.)] } else { vec![] }, blue);
        let pick = |v: &[usize]| poly(&v.iter().map(|i| STAR[*i]).collect::<Vec<_>>());
        let start = if row == 0 { whole(poly(&STAR), &gaps, green) } else {
            let mut v = vec![(poly(&STAR), Some(green)), (if row == 1 { pick(&[0, 1, 7, 8, 9]) } else { pick(&[1, 5, 6, 7]) }, Some(pink))];
            v.extend(gaps.into_iter().map(|g| (g, None)));
            Node::new("a", Kind::Net(geom::build_network(&v)), vec![])
        };
        (start, end)
    }
    fn between(a: &Node, b: &Node) -> crate::morph::Between { crate::morph::Between::new(&Doc::new(10., 10.), a, b).unwrap() }
    #[test]
    fn drawn_by_hand() {
        let mut d = Doc::new(1440., 2040.);
        for c in 0..3 { for r in 0..3 {
            let (a, b) = case(r, c);
            let m = between(&a, &b);
            let holes = |t: f64| {
                let n = m.node(t);
                let p = crate::scene::node_path(&d, &n).unwrap();
                // buchi veri: contorni vuoti dentro la sagoma
                let hull = match &n.kind { Kind::Net(n) => fused(&[(p.clone(), vec![])]).unwrap_or(n.edges_path()), _ => p.clone() };
                solids_holes(&hull)
            };
            if r == 0 {
                assert_eq!(holes(0.05), [0, 1, 2][c], "{r} {c}");
                assert_eq!(holes(0.45), [0, 1, 1][c], "due buchi che si toccano sono uno: {r} {c}");
                assert_eq!(holes(0.7), [0, 0, 1][c], "senza compagno si chiude: {r} {c}");
            } else {
                for t in [0.15, 0.45, 0.7, 0.95] {
                    let Kind::Net(n) = &m.node(t).kind else { panic!("{r} {c}: una rete deve restare una rete") };
                    let mut paints: Vec<&Paint> = vec![];
                    n.faces.iter().filter_map(|f| f.paint.as_ref()).for_each(|p| if !paints.contains(&p) { paints.push(p) });
                    assert_eq!(paints.len(), 2, "{r} {c} {t}: i due colori");
                    // tutti i colori vanno verso quello d'arrivo
                    let want = [col(1., 0., 0.9), col(0., 1., 0.33)].map(|p| p.main_color().lerp(&col(0.35, 0., 1.).main_color(), t as f32));
                    assert!(paints.iter().all(|p| want.iter().any(|w| crate::color::to_rgba(w).iter().zip(crate::color::to_rgba(&p.main_color())).all(|(a, b)| (a - b).abs() < 0.01))));
                }
                // stessa sagoma della forma non divisa, a parte i nodi in più
                let (x, y) = case(0, c);
                let plain = between(&x, &y);
                for t in [0.01, 0.3, 0.6, 0.99] {
                    let (p, q) = (crate::scene::node_path(&d, &m.node(t)).unwrap(), crate::scene::node_path(&d, &plain.node(t)).unwrap());
                    assert!((area(&p) / area(&q) - 1.).abs() < 0.03, "{r} {c} {t}: {} {}", area(&p), area(&q));
                }
            }
            if (r, c) == (1, 1) {
                // chiuso il buco, fra le due zone c'è una sola linea dritta
                let Kind::Net(n) = &m.node(0.8).kind.clone() else { panic!() };
                let shared: Vec<usize> = (0..n.edges.len()).filter(|e| n.faces.iter().all(|f| f.cycles.iter().flatten().any(|x| x.0 == *e))).collect();
                assert!(n.faces.len() == 2 && shared.len() == 1 && netops::straight(&cub(n, shared[0])));
            }
            let mut n = Node::new("m", Kind::Blend { a: a.into(), b: b.into(), steps: 6, ease: 1. }, vec![]);
            n.xf = kurbo::Affine::translate((0., 680. * c as f64 + 220. * r as f64));
            d.layers[0] = { let mut l = (*d.layers[0]).clone(); if let Kind::Group { children, .. } = &mut l.kind { children.push(n.into()) } l.into() };
        } }
        if let Ok(f) = std::env::var("VEZERIA_META") { std::fs::write(f, crate::svg_out::export(&d, None, None)).unwrap() }
    }
    fn solids_holes(b: &BezPath) -> usize {
        let p = geom::to_poly(b, false);
        p.iter().filter(|c| geom::poly_area(&vec![(*c).clone()]) * geom::poly_area(&p) < 0. && geom::poly_area(&vec![(*c).clone()]).abs() > 5.).count()
    }
    #[test]
    fn ends_look_like_the_originals() {
        let d = Doc::new(10., 10.);
        for c in 0..3 { for r in 0..3 { for back in [false, true] {
            let (mut a, mut b) = case(r, c);
            if back { std::mem::swap(&mut a, &mut b) }
            let m = between(&a, &b);
            for (t, o) in [(0., &a), (1., &b)] {
                let (p, q) = (crate::scene::node_path(&d, &m.node(t)).unwrap(), crate::scene::node_path(&d, o).unwrap());
                assert!((area(&p) - area(&q)).abs() < area(&q) * 0.002, "{r} {c} {back} {t}: {} {}", area(&p), area(&q));
            }
        } } }
    }
    #[test]
    fn nets_of_the_same_make_and_of_different_make() {
        let d = Doc::new(10., 10.);
        let sq = |x: f64, y: f64, w: f64, h: f64| Rect::new(x, y, x + w, y + h).to_path(0.1);
        let red = || Some(col(1., 0., 0.));
        let net = |v: &[(BezPath, Option<Paint>)]| Node::new("n", Kind::Net(geom::build_network(v)), vec![]);
        let a = net(&[(sq(0., 0., 50., 100.), red()), (sq(50., 0., 50., 100.), Some(col(0., 0., 1.)))]);
        // la stessa rete coi nodi spostati: si muovono i nodi e basta
        let mut b = a.clone();
        if let Kind::Net(n) = &mut b.kind { for i in 0..n.verts.len() { let v = Vec2::new(200. + n.verts[i].y * 0.3, 0.); n.move_vert(i, v) } }
        let Kind::Net(h) = &between(&a, &b).node(0.5).kind.clone() else { panic!() };
        let Kind::Net(n) = &a.kind else { panic!() };
        assert_eq!((h.edges.len(), h.faces.len()), (n.edges.len(), 2));
        // divise in modo diverso: a metà ci sono i confini di tutte e due
        let c = net(&[(sq(300., 0., 100., 50.), red()), (sq(300., 50., 100., 50.), Some(col(0., 1., 0.)))]);
        let Kind::Net(h) = &between(&a, &c).node(0.5).kind.clone() else { panic!() };
        assert_eq!(h.faces.iter().filter(|f| f.paint.is_some()).count(), 4);
        // due pezzi che diventano uno, uno che diventa due
        let two = net(&[(sq(0., 0., 40., 40.), red()), (sq(100., 0., 40., 40.), red())]);
        for (x, y) in [(&two, &c), (&c, &two)] { for t in [0.1, 0.5, 0.9] { assert!(area(&crate::scene::node_path(&d, &between(x, y).nodes(t)[0]).unwrap()) > 2500.) } }
        // senza colori resta una rete di linee
        let mut bare = net(&[(sq(0., 0., 50., 100.), None), (sq(50., 0., 50., 100.), None)]);
        bare.style = vec![AppItem::stroke(Stroke::new(Color::black(), 2.))];
        let Kind::Net(h) = &between(&bare, &c).node(0.5).kind.clone() else { panic!() };
        assert!(h.faces.len() == 4);
    }
    #[test]
    fn odd_nets_do_no_harm() {
        // reti a caso, anche con buchi che si toccano, linee sciolte e zone vuote
        let mut s = 7u64;
        let mut r = move || { s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (s >> 33) as f64 / (1u64 << 31) as f64 };
        for _ in 0..60 {
            let mut make = |x: f64| {
                let n = 1 + (r() * 6.) as usize;
                let v: Vec<(BezPath, Option<Paint>)> = (0..n).map(|_| {
                    let (cx, cy, w) = (x + r() * 100., r() * 100., 10. + r() * 50.);
                    let b = match (r() * 4.) as u32 { 0 => round(cx, cy, w), 1 => poly(&STAR.map(|p| (p.0 * w / 100. + cx, p.1 * w / 100. + cy))), 2 => { let mut b = BezPath::new(); b.move_to((cx, cy)); b.line_to((cx + w, cy + w * r())); b } _ => Rect::new(cx, cy, cx + w, cy + w).to_path(0.1) };
                    (b, (r() < 0.7).then(|| col(r() as f32, r() as f32, r() as f32)))
                }).collect();
                Node::new("n", Kind::Net(geom::build_network(&v)), vec![AppItem::stroke(Stroke::new(Color::black(), 1.))])
            };
            let (a, b) = (make(0.), make(300.));
            let Some(m) = crate::morph::Between::new(&Doc::new(10., 10.), &a, &b) else { continue };
            for t in [0., 0.2, 0.5, 0.8, 1.] {
                let n = m.node(t);
                let bb = crate::scene::local_bounds(&Doc::new(10., 10.), &n);
                assert!(bb.is_finite() && bb.width() < 2000. && bb.height() < 2000., "{bb:?}");
            }
        }
    }
    #[test]
    fn regions_melt_into_a_free_gradient() {
        let mut d = Doc::new(1440., 1360.);
        let dot = |x: f64, y: f64, r: f32, g: f32| (Point::new(1312. + x, 117. + y), Color::rgb(r, g, 0.));
        let goal = Paint::Freeform(vec![dot(-40., -40., 0.4, 1.), dot(40., -40., 1., 0.), dot(-40., 40., 1., 1.), dot(40., 40., 1., 0.5)]);
        let pink = |c: &Color| { let c = crate::color::to_rgba(c); c[0] > 0.8 && c[1] < 0.2 && c[2] > 0.7 };
        let mut put = |a: &Node, b: &Node, y: f64| {
            let mut n = Node::new("m", Kind::Blend { a: a.clone().into(), b: b.clone().into(), steps: 6, ease: 1. }, vec![]);
            n.xf = kurbo::Affine::translate((0., y));
            d.layers[0] = { let mut l = (*d.layers[0]).clone(); if let Kind::Group { children, .. } = &mut l.kind { children.push(n.into()) } l.into() };
        };
        for r in 0..3 {
            for (k, c) in [0, 1].into_iter().enumerate() {
                let (a, mut b) = case(r, c);
                *b.style[0].paint_mut() = goal.clone();
                put(&a, &b, 220. * r as f64 + 680. * k as f64);
                if r == 0 { continue }
                for back in [false, true] {
                    let m = if back { between(&b, &a) } else { between(&a, &b) };
                    let at = |t: f64| m.node(if back { 1. - t } else { t });
                    // appena partita è ancora una rete coi colori netti
                    let Kind::Net(n) = &at(0.001).kind.clone() else { panic!() };
                    for f in &n.faces { if let Some(Paint::Freeform(v)) = &f.paint { let p = pink(&v[0].1); assert!(v.iter().all(|x| pink(&x.1) == p)) } }
                    // sciolta: una forma sola, col rosa soltanto dove stava la zona rosa
                    let n = at(1. / 7.);
                    assert!(matches!(n.kind, Kind::Path(_)) && n.style.len() == 1);
                    let Paint::Freeform(v) = &m.net_dots(back) else { panic!() };
                    let want = if r == 1 { [true, false, false, false] } else { [false, false, true, false] };
                    assert_eq!(v[..4].iter().map(|x| pink(&x.1)).collect::<Vec<_>>(), want, "{r} {c} {back}");
                    // il salto fra prima e dopo lo scioglimento non si vede
                    let (x, y) = (at(1. / 7. - 1e-5), at(1. / 7. + 1e-5));
                    let Kind::Net(x) = &x.kind else { panic!() };
                    for f in &x.faces { if let (Some(Paint::Freeform(p)), Paint::Freeform(q)) = (&f.paint, y.style[0].paint()) { for (p, q) in p.iter().zip(q) { assert!(crate::color::to_rgba(&p.1).iter().zip(crate::color::to_rgba(&q.1)).all(|(a, b)| (a - b).abs() < 0.01)) } } }
                }
            }
        }
        if let Ok(f) = std::env::var("VEZERIA_META") { std::fs::write(f.replace(".svg", "-gradient.svg"), crate::svg_out::export(&d, None, None)).unwrap() }
    }
    #[test]
    fn one_mass_splits_like_a_drop() {
        let mut d = Doc::new(1300., 480.);
        let rings = |x: f64, y: f64, r: f64, q: f64| { let mut b = BezPath::new(); for (u, v) in [(-32., -28.), (32., -28.), (0., 28.)] { b.extend(round(x + u, y + v, r).elements().iter().copied()); if q > 0. { b.extend(round(x + u, y + v, q).reverse_subpaths().elements().iter().copied()) } } b };
        let sq = |x: f64, y: f64, w: f64, h: f64| Rect::new(x, y, x + w, y + h).to_path(0.1);
        let one = |b: BezPath, p: Paint| Node::new("a", Kind::Path(bez_to_subs(&b)), vec![AppItem::fill(p)]);
        let net = |v: &[(BezPath, Option<Paint>)]| Node::new("n", Kind::Net(geom::build_network(v)), vec![]);
        let blue = || col(0., 0.2, 1.);
        let disk = |u: f64, v: f64, p: Paint| (round(1150. + u, 340. + v, 20.), Some(p));
        let star = { let v: Vec<(f64, f64)> = STAR.iter().map(|p| ((p.0 - 123.) * 0.75 + 100., (p.1 - 111.) * 0.75 + 340.)).collect(); poly(&v) };
        let pairs = [
            (one(sq(35., 35., 130., 130.), blue()), one(rings(1150., 100., 26., 19.), blue())),
            (net(&[(star, Some(col(1., 0.2, 1.))), (sq(30., 275., 70., 130.), Some(blue()))]), net(&[disk(-38., -28., col(1., 0.65, 0.)), disk(38., -28., col(0.3, 1., 0.)), disk(0., 36., col(0.75, 1., 0.))])),
        ];
        for (a, b) in &pairs {
            let n = Node::new("m", Kind::Blend { a: a.clone().into(), b: b.clone().into(), steps: 6, ease: 1. }, vec![]);
            if let Kind::Group { children, .. } = &mut std::sync::Arc::make_mut(&mut d.layers[0]).kind { children.push(n.into()) }
        }
        if let Ok(f) = std::env::var("VEZERIA_META") { std::fs::write(f.replace(".svg", "-split.svg"), crate::svg_out::export(&d, None, None)).unwrap() }
        for (k, (a, b)) in pairs.into_iter().enumerate() {
            for back in [false, true] {
                let m = if back { between(&b, &a) } else { between(&a, &b) };
                let count = |t: f64| { let v = m.nodes(if back { 1. - t } else { t }); let p = crate::scene::node_path(&d, &v[0]).unwrap(); (geom::components(&geom::to_poly(&p, false)).len(), solids_holes(&p)) };
                assert_eq!(count(0.3).0, 1, "a lungo resta una massa sola");
                assert_eq!(count(0.95), (3, if k == 0 { 3 } else { 0 }), "poi si stacca");
                if k == 0 { assert_eq!(count(0.15).1, 3, "i buchi si aprono subito") }
            }
        }
    }
    #[test]
    fn blends_of_nets_can_be_taken_apart() {
        let mut d = Doc::new(1500., 300.);
        let (a, b) = case(2, 1);
        let ids = [a.id, b.id];
        if let Kind::Group { children, .. } = &mut std::sync::Arc::make_mut(&mut d.layers[0]).kind { children.extend([a.into(), b.into()]) }
        let k = ops::blend(&mut d, ids[0], ids[1], 4).unwrap();
        assert!(d.node(k).is_some());
        let v = ops::break_apart(&mut d, &[k]).unwrap();
        assert_eq!(v.len(), 6);
        assert_eq!(v.iter().filter(|i| matches!(d.node(**i).unwrap().kind, Kind::Net(_))).count(), 5);
    }
}
