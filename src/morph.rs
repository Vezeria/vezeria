//! Passaggio graduale fra due oggetti: contorni e riempimenti vengono portati allo stesso numero di nodi,
//! aggiungendo quelli mancanti, poi ogni nodo cambia posizione e colore.
use crate::geom::{self, Edge};
use crate::model::*;
use kurbo::{Affine, BezPath, CubicBez, ParamCurve, PathEl, PathSeg, Point, Rect, Shape, Vec2};

// ---------- Contorni ----------
/// Due tracciati con gli stessi tratti, uno per uno.
enum Part {
    Curves(Vec<(PathSeg, PathSeg)>, bool),
    /// tracciati enormi o di natura diversa: punti a distanza uguale
    Points(BezPath, BezPath),
}
pub struct Morph(Vec<Part>);
fn subs(b: &BezPath) -> Vec<(Vec<PathSeg>, bool)> {
    bez_to_subs(b).iter().filter_map(|s| {
        let v: Vec<PathSeg> = s.bez().segments().filter(|s| { let r = s.bounding_box(); r.width().max(r.height()) > 1e-9 }).collect();
        (!v.is_empty()).then_some((v, s.closed))
    }).collect()
}
fn path(v: &[PathSeg], closed: bool) -> BezPath {
    let mut b = BezPath::from_path_segments(v.iter().copied());
    if closed { b.close_path() }
    b
}
impl Morph {
    pub fn new(a: &BezPath, b: &BezPath) -> Morph {
        let (sa, sb) = (subs(a), subs(b));
        if sa.is_empty() || sb.is_empty() { return Morph(vec![Part::Points(a.clone(), b.clone())]) }
        Morph((0..sa.len().max(sb.len())).map(|i| {
            let (x, y) = (&sa[i.min(sa.len() - 1)], &sb[i.min(sb.len() - 1)]);
            if x.1 != y.1 || x.0.len().max(y.0.len()) > 400 { return Part::Points(path(&x.0, x.1), path(&y.0, y.1)) }
            Part::Curves(pair(&x.0, &y.0, x.1), x.1)
        }).collect())
    }
    pub fn at(&self, t: f64) -> BezPath {
        let mut o = BezPath::new();
        for p in &self.0 {
            match p {
                Part::Points(a, b) => o.extend(geom::morph(a, b, t).elements().iter().copied()),
                Part::Curves(v, closed) => {
                    for (i, (a, b)) in v.iter().enumerate() {
                        if i == 0 { o.move_to(a.start().lerp(b.start(), t)) }
                        if let (PathSeg::Line(a), PathSeg::Line(b)) = (a, b) { o.line_to(a.p1.lerp(b.p1, t)) } else {
                            let (a, b) = (thirds(a), thirds(b));
                            o.push(PathEl::CurveTo(a.p1.lerp(b.p1, t), a.p2.lerp(b.p2, t), a.p3.lerp(b.p3, t)));
                        }
                    }
                    if *closed { o.close_path() }
                }
            }
        }
        o
    }
}
/// Contorno di un nodo prima dell'arrotondamento, e raggio degli angoli: il raggio si interpola a parte.
fn sharp(n: &Node) -> Option<(BezPath, Corners)> {
    if !n.effects.is_empty() { return None }
    let c = n.xf.as_coeffs();
    let k = n.xf.determinant().abs().sqrt();
    if (c[0] * c[2] + c[1] * c[3]).abs() > k * k * 1e-3 || (c[0].hypot(c[1]) - k).abs() > k * 1e-3 { return None }
    let (b, mut r) = match &n.kind {
        Kind::Rect { x, y, w, h, r } if n.corners.r == 0. => (Rect::new(*x, *y, x + w, y + h).to_path(0.1), Corners { r: r.min(w.abs() / 2.).min(h.abs() / 2.), which: Which::All }),
        _ => (n.base_path()?, n.corners),
    };
    r.r *= k;
    Some((n.xf * b, r))
}
/// Tutto ciò che serve per ricavare ogni passaggio fra due oggetti. `xf` di `a` e `b` porta a coordinate comuni.
pub struct Between { m: Morph, round: Option<(f64, f64, Which)>, sa: Style, sb: Style, ra: Rect, rb: Rect }
impl Between {
    pub fn new(doc: &Doc, a: &Node, b: &Node) -> Option<Between> {
        let (pa, pb) = (a.xf * crate::scene::node_path(doc, a)?, b.xf * crate::scene::node_path(doc, b)?);
        let (ra, rb) = (path_bbox(&pa), path_bbox(&pb));
        let (sa, sb) = (crate::ops::world_style(a, a.xf), crate::ops::world_style(b, b.xf));
        let mut round = None;
        let mut m = None;
        if let (Some((x, p)), Some((y, q))) = (sharp(a), sharp(b)) {
            if (p.r > 0. || q.r > 0.) && (p.which == q.which || p.r == 0. || q.r == 0.) {
                round = Some((p.r, q.r, if p.r > 0. { p.which } else { q.which }));
                m = Some(Morph::new(&x, &y));
            }
        }
        Some(Between { m: m.unwrap_or_else(|| Morph::new(&pa, &pb)), round, sa, sb, ra, rb })
    }
    pub fn at(&self, t: f64) -> (BezPath, Style) {
        let b = self.m.at(t);
        let b = match self.round { Some((p, q, w)) => geom::round_corners(&b, p + (q - p) * t, w), None => b };
        (b, style(&self.sa, &self.sb, t, self.ra, self.rb))
    }
}
fn thirds(s: &PathSeg) -> CubicBez {
    match s {
        PathSeg::Line(l) => CubicBez::new(l.p0, l.p0.lerp(l.p1, 1. / 3.), l.p0.lerp(l.p1, 2. / 3.), l.p1),
        s => s.to_cubic(),
    }
}
/// Costo oltre il quale due nodi non si corrispondono: meglio aggiungerne uno dall'altra parte.
const SKIP: f64 = 0.12;
struct Side { e: Edge, total: f64, /** frazione di lunghezza di ogni nodo */ u: Vec<f64>, /** nodi centrati e ridotti a misura comune */ q: Vec<Point> }
impl Side {
    fn new(v: &[PathSeg], closed: bool) -> Side {
        let e = Edge::new(v.to_vec(), false);
        let total = e.lens.iter().sum::<f64>().max(1e-12);
        let (mut u, mut s) = (vec![], 0.);
        for l in &e.lens { u.push(s / total); s += l }
        let mut q: Vec<Point> = v.iter().map(|s| s.start()).collect();
        if !closed { u.push(1.); q.push(v.last().unwrap().end()) }
        let r = path(v, false).bounding_box();
        let k = 2. / (r.width().hypot(r.height())).max(1e-9);
        let q = q.into_iter().map(|p| ((p - r.center()) * k).to_point()).collect();
        Side { e, total, u, q }
    }
    fn unit(&self, u: f64) -> Point { self.e.at(self.e.param(u.rem_euclid(1.) * self.total)).0 }
}
fn turned(a: f64) -> f64 { (a + 0.5).rem_euclid(1.) - 0.5 }
fn pair(a: &[PathSeg], b: &[PathSeg], closed: bool) -> Vec<(PathSeg, PathSeg)> {
    let mut b = b.to_vec();
    if closed {
        let area = |v: &[PathSeg]| path(v, true).area();
        if area(a) * area(&b) < 0. { b = b.iter().rev().map(|s| s.reverse()).collect() }
    }
    let (x, y) = (Side::new(a, closed), Side::new(&b, closed));
    // sfasamento che tiene vicine le due forme sovrapposte, senza farle ruotare
    let shift = if !closed { 0. } else {
        const N: usize = 96;
        let smp = |s: &Side| -> Vec<Vec2> {
            let p: Vec<Point> = (0..N).map(|i| s.unit(i as f64 / N as f64)).collect();
            let r = p.iter().fold(Rect::from_points(p[0], p[0]), |r, p| r.union_pt(*p));
            let k = 2. / r.width().hypot(r.height()).max(1e-9);
            p.iter().map(|p| (*p - r.center()) * k).collect()
        };
        let (p, q) = (smp(&x), smp(&y));
        let cost = |s: usize| (0..N).map(|i| (p[i] - q[(i + s) % N]).hypot2()).sum::<f64>();
        (0..N).min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap() as f64 / N as f64
    };
    let cost = |i: usize, j: usize| {
        let d = if closed { turned(y.u[j] - x.u[i] - shift) } else { y.u[j] - x.u[i] };
        (x.q[i] - y.q[j]).hypot2() + d * d * 6.
    };
    // si parte dalla coppia di nodi più somigliante, o da un punto qualsiasi se nessuna va bene
    let (n, m) = (x.u.len(), y.u.len());
    let (mut ua, mut ub) = (0., if closed { shift } else { 0. });
    if closed {
        let (i, j) = (0..n).flat_map(|i| (0..m).map(move |j| (i, j))).min_by(|p, q| cost(p.0, p.1).total_cmp(&cost(q.0, q.1))).unwrap();
        if cost(i, j) < SKIP * 2. { (ua, ub) = (x.u[i], y.u[j]) }
    }
    // nodi in ordine a partire da lì, senza quello di partenza
    let order = |s: &Side, o: f64| -> Vec<(f64, usize)> {
        let mut v: Vec<(f64, usize)> = s.u.iter().enumerate().map(|(i, u)| (if closed { (u - o).rem_euclid(1.) } else { *u }, i)).filter(|(u, _)| *u > 1e-7 && *u < 1. - 1e-7).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v
    };
    let (oa, ob) = (order(&x, ua), order(&y, ub));
    // corrispondenza migliore fra i nodi restanti, che non si scavalcano mai
    let (n, m) = (oa.len(), ob.len());
    let mut c = vec![0f64; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..=n).rev() {
        for j in (0..=m).rev() {
            if i == n || j == m { c[at(i, j)] = ((n - i) + (m - j)) as f64 * SKIP; continue }
            c[at(i, j)] = (c[at(i + 1, j)] + SKIP).min(c[at(i, j + 1)] + SKIP).min(c[at(i + 1, j + 1)] + cost(oa[i].1, ob[j].1));
        }
    }
    // un taglio cade su un nodo vero (di cui si ricorda il numero) oppure in mezzo a un tratto
    type Cut = (f64, Option<usize>);
    let first = |s: &Side, o: f64| if closed { s.u.iter().position(|u| turned(u - o).abs() <= 1e-7) } else { Some(0) };
    let last = |s: &Side, o: f64| if closed { first(s, o) } else { Some(s.u.len() - 1) };
    let mut knots: Vec<(Cut, Cut)> = vec![((0., first(&x, ua)), (0., first(&y, ub)))];
    let (mut i, mut j) = (0, 0);
    let (mut sa, mut sb): (Vec<Cut>, Vec<Cut>) = (vec![], vec![]);
    let mut close = |sa: &mut Vec<Cut>, sb: &mut Vec<Cut>, to: (Cut, Cut)| {
        // i nodi senza compagno ne ricevono uno alla stessa distanza relativa
        let from = *knots.last().unwrap();
        let (a0, b0) = (from.0.0, from.1.0);
        let (la, lb) = ((to.0.0 - a0).max(1e-12), (to.1.0 - b0).max(1e-12));
        let mut f: Vec<(f64, Cut, Cut)> = sa.drain(..).map(|c| { let f = (c.0 - a0) / la; (f, c, (b0 + lb * f, None)) }).collect();
        f.extend(sb.drain(..).map(|c| { let f = (c.0 - b0) / lb; (f, (a0 + la * f, None), c) }));
        f.sort_by(|x, y| x.0.total_cmp(&y.0));
        knots.extend(f.into_iter().map(|f| (f.1, f.2)));
        knots.push(to);
    };
    while i < n || j < m {
        let now = c[at(i, j)];
        let (ca, cb) = (oa.get(i).map(|o| (o.0, Some(o.1))), ob.get(j).map(|o| (o.0, Some(o.1))));
        match (ca, cb) {
            (Some(p), Some(q)) if now == c[at(i + 1, j + 1)] + cost(oa[i].1, ob[j].1) => { close(&mut sa, &mut sb, (p, q)); i += 1; j += 1 }
            (Some(p), _) if now == c[at(i + 1, j)] + SKIP || j == m => { sa.push(p); i += 1 }
            (_, Some(q)) => { sb.push(q); j += 1 }
            _ => break,
        }
    }
    close(&mut sa, &mut sb, ((1., last(&x, ua)), (1., last(&y, ub))));
    let cut = |s: &Side, o: f64, k: &[Cut]| -> Vec<PathSeg> {
        let l = s.e.segs.len();
        let pos = |c: &Cut| s.e.param(if closed { (c.0 + o).rem_euclid(1.) } else { c.0 } * s.total);
        let (mut seg, mut t0) = match k[0].1 { Some(i) => (i % l, 0.), None => { let p = pos(&k[0]); let i = (p as usize).min(l - 1); (i, (p - i as f64).clamp(0., 1.)) } };
        k.windows(2).map(|w| {
            // fra un taglio e l'altro non ci sono nodi: il pezzo sta in un solo tratto
            let t1 = if w[1].1.is_some() { 1. } else {
                let p = pos(&w[1]);
                (if p < seg as f64 - 0.5 { p + l as f64 } else { p } - seg as f64).clamp(t0, 1.)
            };
            let r = if t0 == 0. && t1 == 1. { s.e.segs[seg] } else { s.e.segs[seg].subsegment(t0..t1) };
            (seg, t0) = match w[1].1 { Some(i) => (i % l, 0.), None => (seg, t1) };
            r
        }).collect()
    };
    let (ka, kb): (Vec<Cut>, Vec<Cut>) = knots.into_iter().unzip();
    let (va, vb) = (cut(&x, ua, &ka), cut(&y, ub, &kb));
    va.into_iter().zip(vb).collect()
}

// ---------- Riempimenti ----------
/// Colore di un riempimento in un punto.
fn sample(p: &Paint, q: Point, size: f64) -> Color {
    let mix = |v: &mut dyn Iterator<Item = (f64, &Color)>| {
        let (mut c, mut s) = (Color::black(), 0.);
        for (w, k) in v { s += w; c = if s == w { k.clone() } else { c.lerp(k, (w / s) as f32) } }
        c
    };
    match p {
        Paint::Pattern { .. } => p.main_color(),
        Paint::Solid(c) => c.clone(),
        Paint::Freeform(v) => mix(&mut v.iter().map(|(p, c)| { let d = (*p - q).hypot2() / (size * size).max(1e-12); (1. / (d * d + 1e-7), c) })),
        Paint::Grad { kind, stops, p0, p1, ratio, spread, focus } => {
            let d = *p1 - *p0;
            let (l, v) = (d.hypot2().max(1e-12), q - *p0);
            let t = match kind {
                GradKind::Linear => v.dot(d) / l,
                GradKind::Radial => radial_at(Vec2::new(v.dot(d) / l, d.cross(v) / l / ratio.max(1e-6)), inside(*focus)),
                GradKind::Conic => (d.cross(v).atan2(d.dot(v)) / std::f64::consts::TAU).rem_euclid(1.),
            };
            let t = match spread { Spread::Pad => t.clamp(0., 1.), Spread::Repeat => t.rem_euclid(1.), Spread::Reflect => 1. - (t.rem_euclid(2.) - 1.).abs() };
            stop_at(stops, t as f32, false)
        }
        // il colore del lato rivolto verso il punto, più forte vicino alla curva
        Paint::Diffusion(v) => {
            let near: Vec<(f64, &Color)> = v.iter().map(|c| {
                let l = geom::flatten(&c.path.bez(), size * 0.002 + 1e-6);
                let (_, d, side) = l.first().map_or((0., size, 0.), |(p, k)| geom::Arc1::new(p, *k).nearest(q));
                (1. / ((d / size.max(1e-9)).powi(2) + 1e-5), if side <= 0. { &c.left } else { &c.right })
            }).collect();
            mix(&mut near.into_iter())
        }
    }
}
/// Colore a `t`; dove due fermate coincidono, prima o dopo lo stacco.
fn stop_at(s: &[Stop], t: f32, after: bool) -> Color {
    let Some(f) = s.first() else { return Color::black() };
    let i = if after { s.partition_point(|s| s.t <= t) } else { s.partition_point(|s| s.t < t) };
    if i == 0 { return f.color.clone() }
    if i == s.len() { return s[i - 1].color.clone() }
    let (a, b) = (&s[i - 1], &s[i]);
    a.color.lerp(&b.color, ((t - a.t) / (b.t - a.t).max(1e-6)).clamp(0., 1.))
}
/// Stesse fermate in entrambi i gradienti, senza cambiarne l'aspetto.
fn same_stops(a: &[Stop], b: &[Stop]) -> Vec<(f32, Color, Color)> {
    let sorted = |s: &[Stop]| { let mut s = s.to_vec(); s.sort_by(|a, b| a.t.total_cmp(&b.t)); s };
    let (a, b) = (sorted(a), sorted(b));
    let mut ts: Vec<f32> = a.iter().chain(&b).map(|s| s.t).collect();
    ts.sort_by(f32::total_cmp);
    ts.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    ts.into_iter().flat_map(|t| {
        let hard = [&a, &b].iter().any(|s| s.iter().filter(|s| (s.t - t).abs() < 1e-4).count() > 1);
        let one = |k| (t, stop_at(&a, t, k), stop_at(&b, t, k));
        if hard { vec![one(false), one(true)] } else { vec![one(false)] }
    }).collect()
}
/// Trasformazione che porta un ingombro sull'altro.
fn fit(from: Rect, to: Rect) -> Affine {
    let k = |a: f64, b: f64| if a > 1e-9 { (b / a).max(1e-6) } else { 1. };
    Affine::translate(to.center().to_vec2()) * Affine::scale_non_uniform(k(from.width(), to.width()), k(from.height(), to.height())) * Affine::translate(-from.center().to_vec2())
}
fn size(r: Rect) -> f64 { r.width().max(r.height()).max(1e-6) }
/// Un gradiente descritto con punti liberi, sparsi lungo le sue fermate.
fn points(p: &Paint, r: Rect) -> Vec<(Point, Color)> {
    match p {
        Paint::Freeform(v) => v.clone(),
        Paint::Grad { .. } => {
            let mut v = vec![];
            const N: usize = 12;
            for y in 0..N { for x in 0..N {
                let q = Point::new(r.x0 + r.width() * (x as f64 + 0.5) / N as f64, r.y0 + r.height() * (y as f64 + 0.5) / N as f64);
                v.push((q, sample(p, q, size(r))));
            } }
            v
        }
        _ => vec![(r.center(), sample(p, r.center(), size(r)))],
    }
}
type Dot = (Point, Color);
/// Accoppia i punti più vicini; a chi ne ha meno si aggiungono i mancanti, col colore che già c'è in quel posto.
fn same_points(a: &[Dot], b: &[Dot], pa: &Paint, pb: &Paint, ra: Rect, rb: Rect) -> Vec<(Dot, Dot)> {
    let (ab, ba) = (fit(ra, rb), fit(rb, ra));
    let d = |x: &Dot, y: &Dot| ((ab * x.0 - y.0).hypot() / size(rb)).powi(2);
    let mut all: Vec<(f64, usize, usize)> = (0..a.len()).flat_map(|i| (0..b.len()).map(move |j| (i, j))).map(|(i, j)| (d(&a[i], &b[j]), i, j)).collect();
    all.sort_by(|x, y| x.0.total_cmp(&y.0));
    let (mut ta, mut tb) = (vec![None; a.len()], vec![false; b.len()]);
    for (_, i, j) in all { if ta[i].is_none() && !tb[j] { ta[i] = Some(j); tb[j] = true } }
    // scambi che accorciano i percorsi: evitano punti che si incrociano
    for _ in 0..4 { for i in 0..a.len() { for k in 0..i {
        if let (Some(p), Some(q)) = (ta[i], ta[k]) {
            if d(&a[i], &b[q]) + d(&a[k], &b[p]) + 1e-12 < d(&a[i], &b[p]) + d(&a[k], &b[q]) { ta.swap(i, k) }
        }
    } } }
    let mut o: Vec<(Dot, Dot)> = a.iter().zip(&ta).map(|(x, j)| (x.clone(), match j {
        Some(j) => b[*j].clone(),
        None => { let q = ab * x.0; (q, sample(pb, q, size(rb))) }
    })).collect();
    o.extend(b.iter().zip(&tb).filter(|(_, u)| !**u).map(|(y, _)| { let q = ba * y.0; ((q, sample(pa, q, size(ra))), y.clone()) }));
    o
}
/// Le stesse curve di diffusione, portate sull'altra forma, con i colori che lì ci sono già.
fn curve_on(c: &DiffCurve, m: Affine, p: &Paint, r: Rect) -> DiffCurve {
    let mut path = c.path.clone();
    path.transform(m);
    let l = geom::flatten(&path.bez(), size(r) * 0.002 + 1e-6);
    let (q, n) = l.first().map_or((r.center(), Vec2::ZERO), |(p, k)| { let a = geom::Arc1::new(p, *k); let (q, d) = a.at(a.len() / 2.); (q, Vec2::new(d.y, -d.x) * size(r) * 0.02) });
    DiffCurve { path, left: sample(p, q + n, size(r)), right: sample(p, q - n, size(r)) }
}
fn lerp_curve(a: &DiffCurve, b: &DiffCurve, t: f64) -> DiffCurve {
    let p = Morph::new(&a.path.bez(), &b.path.bez()).at(t);
    DiffCurve { path: bez_to_subs(&p).into_iter().next().unwrap_or(a.path.clone()), left: a.left.lerp(&b.left, t as f32), right: a.right.lerp(&b.right, t as f32) }
}
/// Un lineare è un radiale di larghezza infinita, col centro spostato fuori dalla forma. Restituisce anche 1/ratio.
fn as_radial(p: &Paint, r: Rect) -> Option<(Vec<Stop>, Point, Point, f64, Spread, Vec2)> {
    let Paint::Grad { kind, stops, p0, p1, ratio, spread, focus } = p else { return None };
    match kind {
        GradKind::Radial => Some((stops.clone(), *p0, *p1, 1. / ratio.max(1e-6), *spread, *focus)),
        GradKind::Linear => {
            let d = *p1 - *p0;
            let l = d.hypot2().max(1e-12);
            let min = [(r.x0, r.y0), (r.x1, r.y0), (r.x0, r.y1), (r.x1, r.y1)].iter().map(|c| (Point::from(*c) - *p0).dot(d) / l).fold(0., f64::min);
            let e = if *spread == Spread::Pad { -min } else { 0. };
            Some((stops.iter().map(|s| Stop { t: ((s.t as f64 + e) / (1. + e)) as f32, color: s.color.clone() }).collect(), *p0 - d * e, *p1, 0., *spread, Vec2::ZERO))
        }
        GradKind::Conic => None,
    }
}
pub fn paint(a: &Paint, b: &Paint, t: f64, ra: Rect, rb: Rect) -> Paint {
    let k = t as f32;
    let num = |a: f64, b: f64| a + (b - a) * t;
    // una tinta unita diventa lo stesso gradiente dell'altra, con tutti i nodi del suo colore
    let filled = |p: &Paint, c: &Color, m: Affine| { let mut p = p.clone(); p.transform(m); p.colors_mut().into_iter().for_each(|k| *k = c.clone()); p };
    match (a, b) {
        // lo stesso motivo si sposta e si scala; due diversi si danno il cambio (la dissolvenza è in `style`)
        (Paint::Pattern { id, xf: x, fixed }, Paint::Pattern { id: j, xf: y, .. }) if id == j => {
            let (x, y) = (x.as_coeffs(), y.as_coeffs());
            Paint::Pattern { id: *id, xf: Affine::new(std::array::from_fn(|i| num(x[i], y[i]))), fixed: *fixed }
        }
        (Paint::Pattern { .. }, _) | (_, Paint::Pattern { .. }) => if t < 0.5 { a.clone() } else { b.clone() },
        (Paint::Solid(x), Paint::Solid(y)) => Paint::Solid(x.lerp(y, k)),
        (Paint::Solid(x), _) => paint(&filled(b, x, fit(rb, ra)), b, t, ra, rb),
        (_, Paint::Solid(y)) => paint(a, &filled(a, y, fit(ra, rb)), t, ra, rb),
        (Paint::Grad { kind: ka, stops: sa, p0: a0, p1: a1, ratio: qa, spread: ea, focus: fa }, Paint::Grad { kind: kb, stops: sb, p0: b0, p1: b1, ratio: qb, spread: eb, focus: fb }) if ka == kb => Paint::Grad {
            kind: *ka, p0: a0.lerp(*b0, t), p1: a1.lerp(*b1, t), ratio: num(*qa, *qb), spread: if t < 0.5 { *ea } else { *eb }, focus: fa.lerp(*fb, t),
            stops: same_stops(sa, sb).into_iter().map(|(u, x, y)| Stop { t: u, color: x.lerp(&y, k) }).collect(),
        },
        (Paint::Grad { kind: ka, .. }, Paint::Grad { kind: kb, .. }) if *ka != GradKind::Conic && *kb != GradKind::Conic => {
            let ((sa, a0, a1, qa, ea, fa), (sb, b0, b1, qb, eb, fb)) = (as_radial(a, ra).unwrap(), as_radial(b, rb).unwrap());
            Paint::Grad {
                kind: GradKind::Radial, p0: a0.lerp(b0, t), p1: a1.lerp(b1, t), ratio: 1. / num(qa, qb).max(1e-4), spread: if t < 0.5 { ea } else { eb }, focus: fa.lerp(fb, t),
                stops: same_stops(&sa, &sb).into_iter().map(|(u, x, y)| Stop { t: u, color: x.lerp(&y, k) }).collect(),
            }
        }
        (Paint::Diffusion(x), _) | (_, Paint::Diffusion(x)) => {
            let mut pairs: Vec<(DiffCurve, DiffCurve)> = vec![];
            if let (Paint::Diffusion(x), Paint::Diffusion(y)) = (a, b) {
                pairs.extend(x.iter().cloned().zip(y.iter().cloned()));
                pairs.extend(x.iter().skip(y.len()).map(|c| (c.clone(), curve_on(c, fit(ra, rb), b, rb))));
                pairs.extend(y.iter().skip(x.len()).map(|c| (curve_on(c, fit(rb, ra), a, ra), c.clone())));
            } else if matches!(a, Paint::Diffusion(_)) {
                pairs.extend(x.iter().map(|c| (c.clone(), curve_on(c, fit(ra, rb), b, rb))));
            } else {
                pairs.extend(x.iter().map(|c| (curve_on(c, fit(rb, ra), a, ra), c.clone())));
            }
            Paint::Diffusion(pairs.iter().map(|(x, y)| lerp_curve(x, y, t)).collect())
        }
        _ => Paint::Freeform(same_points(&points(a, ra), &points(b, rb), a, b, ra, rb).into_iter().map(|(x, y)| (x.0.lerp(y.0, t), x.1.lerp(&y.1, k))).collect()),
    }
}
/// Aspetto intermedio. `ra` e `rb` sono gli ingombri delle due forme, nelle stesse coordinate dei riempimenti.
pub fn style(a: &Style, b: &Style, t: f64, ra: Rect, rb: Rect) -> Style {
    let split = |s: &Style| -> (Vec<AppItem>, Vec<AppItem>) { s.iter().filter(|s| s.visible).cloned().partition(|s| matches!(s.look, Look::Fill { .. })) };
    let ((fa, sa), (fb, sb)) = (split(a), split(b));
    let num = |a: f64, b: f64| a + (b - a) * t;
    let one = |x: Option<&AppItem>, y: Option<&AppItem>| -> AppItem {
        let (Some(p), Some(q)) = (x, y) else {
            // presente da una parte sola: compare o scompare poco a poco, seguendo la forma
            let (it, k, m) = match (x, y) { (Some(x), _) => (x, 1. - t, fit(ra, rb)), (_, y) => (y.unwrap(), t, fit(rb, ra)) };
            let mut o = it.clone();
            let mut there = it.paint().clone();
            there.transform(m);
            *o.paint_mut() = if x.is_some() { paint(it.paint(), &there, t, ra, rb) } else { paint(&there, it.paint(), t, ra, rb) };
            if let Look::Stroke(s) = &mut o.look { s.width *= k } else { o.opacity *= k as f32 }
            return o;
        };
        let mut o = if t < 0.5 { p.clone() } else { q.clone() };
        o.opacity = p.opacity + (q.opacity - p.opacity) * t as f32;
        *o.paint_mut() = paint(p.paint(), q.paint(), t, ra, rb);
        if let (Look::Stroke(p), Look::Stroke(q), Look::Stroke(r)) = (&p.look, &q.look, &mut o.look) { r.width = p.width + (q.width - p.width) * t }
        o
    };
    let zip = |a: &[AppItem], b: &[AppItem]| (0..a.len().max(b.len())).map(|i| one(a.get(i), b.get(i))).collect::<Vec<_>>();
    // da un motivo a qualcos'altro: il secondo compare sopra il primo, poco a poco
    let pat = |s: &[AppItem]| s.iter().find_map(|s| if let Paint::Pattern { id, .. } = s.paint() { Some(*id) } else { None });
    let mut o = if pat(&fa) != pat(&fb) {
        let part = |s: &[AppItem], m: Affine, k: f32| s.iter().cloned().map(move |mut s| { s.paint_mut().transform(m); s.opacity *= k; s }).collect::<Vec<_>>();
        let mid = Rect::new(num(ra.x0, rb.x0), num(ra.y0, rb.y0), num(ra.x1, rb.x1), num(ra.y1, rb.y1));
        let mut o = part(&fa, fit(ra, mid), 1.);
        o.extend(part(&fb, fit(rb, mid), t as f32));
        o
    } else { zip(&fa, &fb) };
    o.extend(zip(&sa, &sb));
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dots(p: &Paint) -> &Vec<(Point, Color)> { if let Paint::Freeform(v) = p { v } else { panic!("{p:?}") } }
    fn red(c: &Color) -> f32 { crate::color::to_rgba(c)[0] }
    #[test]
    fn same_nodes_keep_ends() {
        let star = |n: usize| { let mut b = BezPath::new(); for i in 0..n * 2 { let a = i as f64 / n as f64 * std::f64::consts::PI; let p = Point::new(400., 80.) + Vec2::from_angle(a) * if i % 2 == 0 { 90. } else { 40. }; if i == 0 { b.move_to(p) } else { b.line_to(p) } } b.close_path(); b };
        let r = Rect::new(0., 0., 180., 140.).to_path(0.1);
        let shapes = [r.clone(), star(5), star(7), ellipse_path(Point::new(90., 300.), 60., 40.), r.reverse_subpaths(), BezPath::from_svg("M0 0C40 -60 120 -60 160 0C120 -20 40 -20 0 0Z").unwrap()];
        for a in &shapes { for b in &shapes {
            let m = Morph::new(a, b);
            // agli estremi si ritrovano esattamente le due forme
            for (t, s) in [(0., a), (1., b)] {
                let p = m.at(t);
                assert!((p.area().abs() - s.area().abs()).abs() < 0.5, "{t} {} {}", p.area(), s.area());
                let (x, y) = (p.bounding_box(), s.bounding_box());
                assert!((x.x0 - y.x0).abs() + (x.y1 - y.y1).abs() + (x.x1 - y.x1).abs() < 0.05);
            }
            let h = m.at(0.5);
            assert!(h.segments().count() <= a.segments().count() + b.segments().count() + 2);
            // a metà la forma non collassa
            assert!(h.area().abs() > a.area().abs().min(b.area().abs()) * 0.6, "{} {} {}", a.area(), b.area(), h.area());
        } }
        let l = |s| BezPath::from_svg(s).unwrap();
        let h = Morph::new(&l("M0 0L100 0L100 100"), &l("M0 50C50 0 80 0 100 50")).at(0.5);
        assert_eq!(h.elements()[0], PathEl::MoveTo(Point::new(0., 25.)));
    }
    #[test]
    fn gradients_get_missing_nodes() {
        let (ra, rb) = (Rect::new(0., 0., 100., 100.), Rect::new(200., 0., 400., 100.));
        let c = |r: f32| Color::rgb(r, 0., 0.);
        let f = Paint::Freeform(vec![(Point::new(220., 20.), c(1.)), (Point::new(380., 80.), c(0.)), (Point::new(300., 50.), c(0.5))]);
        // tinta unita: stessi nodi, ognuno parte dal suo colore e dalla posizione corrispondente
        let p = paint(&Paint::Solid(c(0.2)), &f, 0., ra, rb);
        assert!(dots(&p).len() == 3 && dots(&p).iter().all(|d| (red(&d.1) - 0.2).abs() < 1e-5));
        assert!((dots(&p)[0].0 - Point::new(10., 20.)).hypot() < 1e-6);
        let h = paint(&Paint::Solid(c(0.2)), &f, 0.5, ra, rb);
        assert!((red(&dots(&h)[0].1) - 0.6).abs() < 1e-5 && (dots(&h)[0].0 - Point::new(115., 20.)).hypot() < 1e-6);
        // numero diverso di punti: il mancante nasce col colore del posto
        let g = Paint::Freeform(vec![(Point::new(90., 80.), c(0.)), (Point::new(10., 20.), c(1.))]);
        let v = paint(&g, &f, 0., ra, rb);
        assert_eq!(dots(&v).len(), 3);
        assert!(dots(&v).iter().any(|d| (d.0 - Point::new(50., 50.)).hypot() < 1e-6 && (red(&d.1) - 0.5).abs() < 0.05));
        assert!((dots(&paint(&g, &f, 1., ra, rb))[0].0 - Point::new(380., 80.)).hypot() < 1e-6, "vicini con vicini");
        // fermate: unione delle due serie, stacchi netti compresi
        let l = |s: &[(f32, f32)]| Paint::Grad { kind: GradKind::Linear, stops: s.iter().map(|s| Stop { t: s.0, color: c(s.1) }).collect(), p0: Point::ZERO, p1: Point::new(100., 0.), ratio: 1., spread: Spread::Pad, focus: Vec2::ZERO };
        let Paint::Grad { stops, .. } = paint(&l(&[(0., 0.), (1., 1.)]), &l(&[(0., 1.), (0.5, 0.), (0.5, 1.), (1., 0.)]), 0., ra, ra) else { panic!() };
        let s: Vec<(f32, f32)> = stops.iter().map(|s| (s.t, red(&s.color))).collect();
        assert_eq!(s, [(0., 0.), (0.5, 0.5), (0.5, 0.5), (1., 1.)]);
        // lineare e radiale: agli estremi i colori sono quelli di partenza, anche prima dell'inizio del gradiente
        let li = Paint::Grad { kind: GradKind::Linear, stops: vec![Stop { t: 0., color: c(0.) }, Stop { t: 1., color: c(1.) }], p0: Point::new(30., 0.), p1: Point::new(80., 0.), ratio: 1., spread: Spread::Pad, focus: Vec2::ZERO };
        let ra2 = Paint::Grad { kind: GradKind::Radial, stops: vec![Stop { t: 0., color: c(1.) }, Stop { t: 1., color: c(0.) }], p0: Point::new(50., 50.), p1: Point::new(100., 50.), ratio: 1., spread: Spread::Pad, focus: Vec2::ZERO };
        for q in [Point::new(5., 90.), Point::new(45., 10.), Point::new(70., 55.), Point::new(95., 5.)] {
            for (t, e) in [(0., &li), (1., &ra2)] {
                assert!((red(&sample(&paint(&li, &ra2, t, ra, ra), q, 100.)) - red(&sample(e, q, 100.))).abs() < 0.01, "{t} {q:?}");
            }
        }
        // ogni coppia di tipi produce qualcosa di sensato
        let rad = Paint::Grad { kind: GradKind::Radial, stops: vec![Stop { t: 0., color: c(1.) }, Stop { t: 1., color: c(0.) }], p0: Point::new(50., 50.), p1: Point::new(100., 50.), ratio: 1., spread: Spread::Pad, focus: Vec2::ZERO };
        let dif = Paint::Diffusion(vec![DiffCurve { path: SubPath { nodes: vec![PNode::corner(Point::new(50., 0.)), PNode::corner(Point::new(50., 100.))], closed: false }, left: c(1.), right: c(0.) }]);
        for a in [&f, &g, &rad, &dif, &l(&[(0., 0.), (1., 1.)])] { for b in [&f, &rad, &dif, &Paint::Solid(c(1.))] {
            for t in [0., 0.5, 1.] { assert!(!paint(a, b, t, ra, ra).colors_mut().is_empty()) }
        } }
    }
}
