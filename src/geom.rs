//! Geometria: booleane, contorni, larghezza variabile, pennelli, effetti, reti topologiche.
use crate::model::*;
use i_overlay::core::fill_rule::FillRule;
use i_overlay::float::{simplify::SimplifyShape, single::SingleFloatOverlay};
use kurbo::{Affine, BezPath, CubicBez, Line, ParamCurve, ParamCurveArclen, ParamCurveArea, ParamCurveDeriv, ParamCurveNearest, PathEl, PathSeg, Point, Rect, Shape, Vec2};
use std::f64::consts::{PI, TAU};

pub type Poly = Vec<Vec<[f64; 2]>>;
pub use i_overlay::core::overlay_rule::OverlayRule as Op;

pub fn flatten(b: &BezPath, tol: f64) -> Vec<(Vec<Point>, bool)> {
    let mut out: Vec<(Vec<Point>, bool)> = vec![];
    kurbo::flatten(b, tol, |e| match e {
        PathEl::MoveTo(p) => out.push((vec![p], false)),
        PathEl::LineTo(p) => {
            if let Some(l) = out.last_mut() {
                l.0.push(p)
            }
        }
        PathEl::ClosePath => {
            if let Some(l) = out.last_mut() {
                l.1 = true;
                if l.0.len() > 1 && (l.0[0] - *l.0.last().unwrap()).hypot() < 1e-9 {
                    l.0.pop();
                }
            }
        }
        _ => {}
    });
    out.retain(|o| o.0.len() > 1);
    out
}
pub fn poly_path(p: &Poly) -> BezPath {
    let mut b = BezPath::new();
    for c in p {
        for (i, v) in c.iter().enumerate() {
            if i == 0 { b.move_to((v[0], v[1])) } else { b.line_to((v[0], v[1])) }
        }
        if !c.is_empty() {
            b.close_path();
        }
    }
    b
}
pub fn lines_path(l: &[(Vec<Point>, bool)]) -> BezPath {
    let mut b = BezPath::new();
    for (c, closed) in l {
        for (i, v) in c.iter().enumerate() {
            if i == 0 { b.move_to(*v) } else { b.line_to(*v) }
        }
        if *closed {
            b.close_path();
        }
    }
    b
}
/// Tolleranza proporzionale alla dimensione, per calcoli indipendenti dallo zoom.
pub fn auto_tol(b: &BezPath) -> f64 {
    let r = path_bbox(b);
    (r.width().max(r.height()) / 8000.).clamp(1e-4, 0.05)
}
pub fn to_poly(b: &BezPath, evenodd: bool) -> Poly {
    let p: Poly = flatten(b, auto_tol(b))
        .into_iter()
        .map(|(c, _)| c.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>())
        .filter(|c: &Vec<_>| c.len() > 2)
        .collect();
    if p.is_empty() {
        return p;
    }
    p.simplify_shape(if evenodd { FillRule::EvenOdd } else { FillRule::NonZero }).into_iter().flatten().collect()
}
pub fn boolean(a: &Poly, b: &Poly, op: Op) -> Poly {
    if a.is_empty() || b.is_empty() {
        return match op {
            Op::Intersect => vec![],
            Op::Difference => a.clone(),
            _ => if a.is_empty() { b.clone() } else { a.clone() },
        };
    }
    a.overlay(b, op, FillRule::NonZero).into_iter().flatten().collect()
}
/// Componenti connesse (contorno esterno + fori).
pub fn components(a: &Poly) -> Vec<Poly> {
    if a.is_empty() { vec![] } else { a.simplify_shape(FillRule::NonZero) }
}
pub fn bool_path(a: &BezPath, b: &BezPath, op: Op) -> BezPath {
    refit(&boolean(&to_poly(a, false), &to_poly(b, false), op))
}
pub fn poly_contains(p: &Poly, q: Point) -> bool {
    let mut w = 0;
    for c in p {
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            if (a[1] > q.y) != (b[1] > q.y) && q.x < (b[0] - a[0]) * (q.y - a[1]) / (b[1] - a[1]) + a[0] {
                w += if b[1] > a[1] { 1 } else { -1 };
            }
        }
    }
    w != 0
}
pub fn poly_area(p: &Poly) -> f64 {
    p.iter().map(|c| (0..c.len()).map(|i| {
        let (a, b) = (c[i], c[(i + 1) % c.len()]);
        a[0] * b[1] - a[1] * b[0]
    }).sum::<f64>()).sum::<f64>() / 2.
}
pub fn centroid(p: &Poly) -> Option<(Point, f64)> {
    let (mut a, mut cx, mut cy) = (0., 0., 0.);
    for c in p {
        for i in 0..c.len() {
            let (u, v) = (c[i], c[(i + 1) % c.len()]);
            let k = u[0] * v[1] - u[1] * v[0];
            a += k;
            cx += (u[0] + v[0]) * k;
            cy += (u[1] + v[1]) * k;
        }
    }
    (a.abs() > 1e-9).then(|| (Point::new(cx / (3. * a), cy / (3. * a)), a.abs() / 2.))
}

// ---------- Adattamento di curve (Schneider) ----------
fn fit_rec(p: &[Point], t0: Vec2, t1: Vec2, err: f64, depth: u32, out: &mut Vec<CubicBez>) {
    let n = p.len();
    if n < 2 {
        return;
    }
    let (a, z) = (p[0], p[n - 1]);
    let d = (z - a).hypot() / 3.;
    if n == 2 {
        out.push(CubicBez::new(a, a + t0 * d, z + t1 * d, z));
        return;
    }
    let mut u = vec![0.; n];
    for i in 1..n {
        u[i] = u[i - 1] + (p[i] - p[i - 1]).hypot();
    }
    let l = u[n - 1].max(1e-12);
    u.iter_mut().for_each(|v| *v /= l);
    let mut split = n / 2;
    for _ in 0..5 {
        let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0., 0., 0., 0., 0.);
        for i in 0..n {
            let (t, s) = (u[i], 1. - u[i]);
            let (b0, b1, b2, b3) = (s * s * s, 3. * s * s * t, 3. * s * t * t, t * t * t);
            let (a0, a1) = (t0 * b1, t1 * b2);
            c00 += a0.dot(a0);
            c01 += a0.dot(a1);
            c11 += a1.dot(a1);
            let q = p[i] - (a.to_vec2() * (b0 + b1) + z.to_vec2() * (b2 + b3)).to_point();
            x0 += a0.dot(q);
            x1 += a1.dot(q);
        }
        let det = c00 * c11 - c01 * c01;
        let (mut al, mut ar) = if det.abs() > 1e-12 {
            ((x0 * c11 - x1 * c01) / det, (c00 * x1 - c01 * x0) / det)
        } else {
            (d, d)
        };
        if al < l * 1e-3 || ar < l * 1e-3 || al > l * 2. || ar > l * 2. {
            (al, ar) = (d, d);
        }
        let c = CubicBez::new(a, a + t0 * al, z + t1 * ar, z);
        let (mut m, mut mi) = (0., n / 2);
        for i in 1..n - 1 {
            let e = (c.eval(u[i]) - p[i]).hypot();
            if e > m {
                (m, mi) = (e, i);
            }
        }
        split = mi;
        if m < err {
            out.push(c);
            return;
        }
        if m > err * 6. {
            break;
        }
        let (d1, d2) = (c.deriv(), c.deriv().deriv());
        for i in 1..n - 1 {
            let (q, q1, q2) = (c.eval(u[i]) - p[i], d1.eval(u[i]).to_vec2(), d2.eval(u[i]).to_vec2());
            let den = q1.dot(q1) + q.dot(q2);
            if den.abs() > 1e-12 {
                u[i] = (u[i] - q.dot(q1) / den).clamp(0., 1.);
            }
        }
    }
    if depth > 24 {
        out.push(CubicBez::new(a, a + t0 * d, z + t1 * d, z));
        return;
    }
    let s = split.clamp(1, n - 2);
    let mut t = p[s - 1] - p[s + 1];
    t = if t.hypot() < 1e-12 { Vec2::new(1., 0.) } else { t.normalize() };
    fit_rec(&p[..=s], t0, t, err, depth + 1, out);
    fit_rec(&p[s..], -t, t1, err, depth + 1, out);
}
fn norm(v: Vec2) -> Vec2 {
    if v.hypot() < 1e-12 { Vec2::new(1., 0.) } else { v.normalize() }
}
pub fn fit_curve(p: &[Point], err: f64, closed: bool) -> BezPath {
    let mut p = p.to_vec();
    p.dedup_by(|a, b| (*a - *b).hypot() < 1e-9);
    let mut b = BezPath::new();
    if p.len() < 2 {
        return b;
    }
    let (t0, t1) = if closed {
        let n = p.len();
        let t = norm(p[1] - p[n - 1]);
        p.push(p[0]);
        (t, -t)
    } else {
        (norm(p[1] - p[0]), norm(p[p.len() - 2] - p[p.len() - 1]))
    };
    let mut o = vec![];
    fit_rec(&p, t0, t1, err, 0, &mut o);
    b.move_to(p[0]);
    o.iter().for_each(|c| b.curve_to(c.p1, c.p2, c.p3));
    if closed {
        b.close_path();
    }
    b
}
/// Riporta un poligono fitto a curve di Bézier, conservando gli spigoli.
pub fn refit(p: &Poly) -> BezPath {
    let mut b = BezPath::new();
    let raw = poly_path(p);
    let err = auto_tol(&raw) * 4.;
    for c in p {
        let pts: Vec<Point> = c.iter().map(|v| Point::new(v[0], v[1])).collect();
        let n = pts.len();
        if n < 3 {
            continue;
        }
        let corner = |i: usize| {
            let (a, z) = (pts[i] - pts[(i + n - 1) % n], pts[(i + 1) % n] - pts[i]);
            let ang = a.cross(z).atan2(a.dot(z)).abs();
            let (lo, hi) = (a.hypot().min(z.hypot()), a.hypot().max(z.hypot()));
            // uno spigolo netto, oppure il passaggio da un segmento lungo a uno corto (retta -> curva)
            ang > 0.35 || (hi > lo * 8. && hi > err * 60.)
        };
        let cs: Vec<usize> = (0..n).filter(|i| corner(*i)).collect();
        if cs.is_empty() {
            b.extend(fit_curve(&pts, err, true).elements().iter().copied());
            continue;
        }
        b.move_to(pts[cs[0]]);
        for (k, &s) in cs.iter().enumerate() {
            let e = cs[(k + 1) % cs.len()];
            let mut run = vec![pts[s]];
            let mut i = s;
            loop {
                i = (i + 1) % n;
                run.push(pts[i]);
                if i == e {
                    break;
                }
            }
            if run.len() == 2 {
                if k + 1 < cs.len() {
                    b.line_to(run[1]);
                }
            } else {
                b.extend(fit_curve(&run, err, false).elements().iter().skip(1).copied());
            }
        }
        b.close_path();
    }
    b
}
pub fn simplify(b: &BezPath, err: f64) -> BezPath {
    let mut out = BezPath::new();
    for (c, closed) in flatten(b, auto_tol(b)) {
        let n = c.len();
        let sharp = |i: usize| {
            if !closed && (i == 0 || i == n - 1) {
                return true;
            }
            let (a, z) = (c[i] - c[(i + n - 1) % n], c[(i + 1) % n] - c[i]);
            a.cross(z).atan2(a.dot(z)).abs() > 0.8
        };
        let cs: Vec<usize> = (0..n).filter(|i| sharp(*i)).collect();
        if cs.is_empty() {
            out.extend(fit_curve(&c, err, true).elements().iter().copied());
            continue;
        }
        out.move_to(c[cs[0]]);
        let m = if closed { cs.len() } else { cs.len() - 1 };
        for k in 0..m {
            let e = cs[(k + 1) % cs.len()];
            let mut run = vec![c[cs[k]]];
            let mut i = cs[k];
            loop {
                i = (i + 1) % n;
                run.push(c[i]);
                if i == e {
                    break;
                }
            }
            out.extend(fit_curve(&run, err, false).elements().iter().skip(1).copied());
        }
        if closed {
            out.close_path();
        }
    }
    out
}

// ---------- Campionamento per lunghezza ----------
pub struct Arc1 {
    pub pts: Vec<Point>,
    acc: Vec<f64>,
}
impl Arc1 {
    pub fn new(pts: &[Point], closed: bool) -> Self {
        let mut p = pts.to_vec();
        if closed {
            p.push(p[0]);
        }
        let mut acc = vec![0.; p.len()];
        for i in 1..p.len() {
            acc[i] = acc[i - 1] + (p[i] - p[i - 1]).hypot();
        }
        Arc1 { pts: p, acc }
    }
    pub fn len(&self) -> f64 {
        *self.acc.last().unwrap()
    }
    pub fn at(&self, d: f64) -> (Point, Vec2) {
        let n = self.pts.len();
        let d = d.clamp(0., self.len());
        let i = self.acc.partition_point(|a| *a < d).clamp(1, n - 1);
        let l = (self.acc[i] - self.acc[i - 1]).max(1e-12);
        let p = self.pts[i - 1].lerp(self.pts[i], ((d - self.acc[i - 1]) / l).clamp(0., 1.));
        (p, norm(self.pts[i] - self.pts[i - 1]))
    }
    /// tangente mediata: evita sfaccettature nei nastri
    pub fn at_smooth(&self, d: f64, w: f64) -> (Point, Vec2) {
        let (a, b) = (self.at(d - w).0, self.at(d + w).0);
        let (p, t) = self.at(d);
        if (b - a).hypot() < w * 0.6 { (p, t) } else { (p, norm(b - a)) }
    }
    /// (distanza lungo il tracciato, distanza dal punto, scarto con segno)
    pub fn nearest(&self, q: Point) -> (f64, f64, f64) {
        let mut best = (0., f64::MAX, 0.);
        for i in 1..self.pts.len() {
            let (a, v) = (self.pts[i - 1], self.pts[i] - self.pts[i - 1]);
            let t = ((q - a).dot(v) / v.hypot2().max(1e-12)).clamp(0., 1.);
            let d = q - (a + v * t);
            if d.hypot() < best.1 {
                best = (self.acc[i - 1] + v.hypot() * t, d.hypot(), v.cross(d).signum() * d.hypot());
            }
        }
        best
    }
}
pub fn profile_at(p: &[(f64, f64, f64)], t: f64) -> (f64, f64) {
    if p.is_empty() {
        return (1., 1.);
    }
    if t <= p[0].0 {
        return (p[0].1, p[0].2);
    }
    for w in p.windows(2) {
        if t <= w[1].0 {
            let k = (t - w[0].0) / (w[1].0 - w[0].0).max(1e-9);
            let k = k * k * (3. - 2. * k);
            return (w[0].1 + (w[1].1 - w[0].1) * k, w[0].2 + (w[1].2 - w[0].2) * k);
        }
    }
    let l = p.last().unwrap();
    (l.1, l.2)
}
/// Direzione e inclinazione della penna a `t`.
pub fn nib_at(n: &[(f64, f64, f64)], t: f64) -> (f64, f64) {
    let i = n.partition_point(|p| p.0 < t);
    if i == 0 { return n.first().map_or((0., 0.), |p| (p.1, p.2)) }
    let (a, Some(b)) = (n[i - 1], n.get(i)) else { return (n[i - 1].1, n[i - 1].2) };
    let k = (t - a.0) / (b.0 - a.0).max(1e-12);
    (a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k)
}
/// Quanto allarga il tratto una penna coricata: di lato di più, nella sua direzione niente.
fn lean(n: &[(f64, f64, f64)], t: f64, d: Vec2) -> f64 {
    if n.is_empty() { return 1. }
    let (a, k) = nib_at(n, t);
    1. + 1.2 * k * d.cross(Vec2::from_angle(a)).abs()
}
pub fn hash01(i: u32, seed: u32) -> f64 {
    let mut x = i.wrapping_mul(0x9E37_79B1) ^ seed.wrapping_mul(0x85EB_CA77).wrapping_add(0x27D4_EB2F);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    x as f64 / u32::MAX as f64
}

/// Contorno di un tracciato. Su curve quasi a cuspide il calcolo può dare numeri non validi: allora si parte dalla spezzata.
pub fn kstroke_of(b: &BezPath, s: &kurbo::Stroke, tol: f64) -> BezPath {
    let o = kurbo::stroke(b.iter(), s, &Default::default(), tol);
    if o.is_finite() { return o }
    let mut f = BezPath::new();
    kurbo::flatten(b, tol, |e| f.push(e));
    let o = kurbo::stroke(f.iter(), s, &Default::default(), tol);
    if o.is_finite() { o } else { BezPath::new() }
}
fn kstroke(s: &Stroke, w: f64) -> kurbo::Stroke {
    let cap = match s.cap { Cap::Butt => kurbo::Cap::Butt, Cap::Round => kurbo::Cap::Round, Cap::Square => kurbo::Cap::Square };
    let join = match s.join { Join::Miter => kurbo::Join::Miter, Join::Round => kurbo::Join::Round, Join::Bevel => kurbo::Join::Bevel };
    let mut k = kurbo::Stroke::new(w).with_caps(cap).with_join(join).with_miter_limit(s.miter);
    if s.dash.iter().sum::<f64>() > 0.01 && s.dash.iter().all(|d| *d >= 0.) {
        // un trattino lungo zero (puntini) manderebbe kurbo in un ciclo infinito; con un numero dispari SVG ripete la serie
        let min = (w * 1e-5).max(1e-6);
        let mut d: Vec<f64> = s.dash.iter().map(|d| d.max(min)).collect();
        if d.len() % 2 == 1 { d.extend(d.clone()) }
        k = k.with_dashes(s.dash_off.rem_euclid(d.iter().sum()), d);
    }
    k
}
/// Contorno pieno (da riempire con regola nonzero).
pub fn stroke_outline(b: &BezPath, s: &Stroke, tol: f64) -> BezPath {
    if s.width <= 0. || b.elements().len() < 2 {
        return BezPath::new();
    }
    if s.start.is_some() || s.end.is_some() {
        return with_tips(b, s, tol);
    }
    if let Some(k) = s.brush {
        return brush_outline(b, s, k);
    }
    if !s.profile.is_empty() || !s.nib.is_empty() {
        return ribbon(b, s, |t, d| { let (p, k) = (profile_at(&s.profile, t), lean(&s.nib, t, d)); (p.0 * k, p.1 * k) });
    }
    let closed = b.elements().iter().any(|e| matches!(e, PathEl::ClosePath));
    if s.align == Align::Center || !closed {
        let mut o = kstroke_of(b, &kstroke(s, s.width), tol);
        // un tracciato di lunghezza zero è un punto: con estremità tonde o quadrate si vede, come nei browser
        if s.cap != Cap::Butt {
            for (l, _) in flatten(b, tol) {
                if l.iter().all(|p| (*p - l[0]).hypot() < 1e-9) {
                    let (h, c) = (s.width / 2., l[0]);
                    o.extend(if s.cap == Cap::Round { kurbo::Circle::new(c, h).to_path(tol) } else { Rect::new(c.x - h, c.y - h, c.x + h, c.y + h).to_path(tol) });
                }
            }
        }
        return o;
    }
    let o = kstroke_of(b, &kstroke(s, s.width * 2.), auto_tol(b));
    let (o, shape) = (to_poly(&o, false), to_poly(b, false));
    poly_path(&boolean(&o, &shape, if s.align == Align::Inside { Op::Intersect } else { Op::Difference }))
}
/// Sagoma della punta con il vertice nell'origine, rivolta verso +x, per uno spessore 1.
/// Il secondo valore è di quanto accorciare la linea.
fn tip_shape(t: Tip) -> (BezPath, f64) {
    let poly = |v: &[(f64, f64)]| {
        let mut b = BezPath::new();
        v.iter().enumerate().for_each(|(i, p)| if i == 0 { b.move_to(*p) } else { b.line_to(*p) });
        b.close_path();
        b
    };
    match t {
        Tip::Triangle => (poly(&[(0., 0.), (-4.5, 2.2), (-4.5, -2.2)]), 4.),
        Tip::Stealth => (poly(&[(0., 0.), (-5.5, 2.4), (-4., 0.), (-5.5, -2.4)]), 3.5),
        Tip::Open => {
            let mut b = BezPath::new();
            b.move_to((-4., 2.8));
            b.line_to((-0.7, 0.));
            b.line_to((-4., -2.8));
            (kstroke_of(&b, &kurbo::Stroke::new(1.).with_join(kurbo::Join::Miter), 0.01), 0.7)
        }
        Tip::Dot => (kurbo::Circle::new((-2., 0.), 2.).to_path(0.01), 2.),
        Tip::Diamond => (poly(&[(0., 0.), (-2.8, 1.9), (-5.6, 0.), (-2.8, -1.9)]), 4.5),
        Tip::Bar => (poly(&[(0., 2.6), (0., -2.6), (-1., -2.6), (-1., 2.6)]), 0.5),
    }
}
fn with_tips(b: &BezPath, s: &Stroke, tol: f64) -> BezPath {
    let plain = Stroke { start: None, end: None, ..s.clone() };
    let mut out: Poly = vec![];
    for sub in bez_to_subs(b) {
        let path = sub.bez();
        let line = flatten(&path, auto_tol(&path)).into_iter().next().filter(|_| !sub.closed);
        let Some((pts, _)) = line else {
            out = boolean(&out, &to_poly(&stroke_outline(&path, &plain, tol), false), Op::Union);
            continue;
        };
        let a = Arc1::new(&pts, false);
        let len = a.len();
        if len < 1e-9 {
            continue;
        }
        let k = s.width * s.tip_size.max(0.05);
        let shape = |t: Option<Tip>| t.map(tip_shape);
        let (t0, t1) = (shape(s.start), shape(s.end));
        // su linee cortissime le punte si dividono lo spazio
        let cut = |t: &Option<(BezPath, f64)>| t.as_ref().map_or(0., |t| (t.1 * k).min(len * 0.49));
        let (c0, c1) = (cut(&t0), cut(&t1));
        let segs: Vec<PathSeg> = path.segments().collect();
        let lens: Vec<f64> = segs.iter().map(|s| kurbo::ParamCurveArclen::arclen(s, 1e-4)).collect();
        let tot: f64 = lens.iter().sum();
        let mut body = BezPath::new();
        let mut at = 0.;
        for (g, l) in segs.iter().zip(&lens) {
            let (lo, hi) = ((c0 - at).max(0.), (tot - c1 - at).min(*l));
            at += l;
            if hi - lo < 1e-9 {
                continue;
            }
            let t = |x: f64| if x <= 0. { 0. } else if x >= *l { 1. } else { kurbo::ParamCurveArclen::inv_arclen(g, x, 1e-4) };
            let g = g.subsegment(t(lo)..t(hi));
            if body.elements().is_empty() {
                body.move_to(g.start());
            }
            body.push(g.as_path_el());
        }
        out = boolean(&out, &to_poly(&stroke_outline(&body, &plain, tol), false), Op::Union);
        for (t, tip, back) in [(t0, a.at(0.).0, a.at((c0 * 1.1).max(len * 1e-3)).0), (t1, a.at(len).0, a.at(len - (c1 * 1.1).max(len * 1e-3)).0)] {
            if let Some((shape, _)) = t {
                let m = Affine::translate(tip.to_vec2()) * Affine::rotate((tip - back).angle()) * Affine::scale(k);
                out = boolean(&out, &to_poly(&(m * shape), false), Op::Union);
            }
        }
    }
    poly_path(&out)
}
fn ribbon(b: &BezPath, s: &Stroke, f: impl Fn(f64, Vec2) -> (f64, f64)) -> BezPath {
    let mut tri: Vec<Vec<Point>> = vec![];
    for (c, closed) in flatten(b, auto_tol(b)) {
        let a = Arc1::new(&c, closed);
        let len = a.len();
        if len < 1e-6 {
            continue;
        }
        let n = ((len / (s.width * 0.25).max(0.4)).ceil() as usize).clamp(24, 1500);
        let (mut l, mut r) = (vec![], vec![]);
        for i in 0..=n {
            let t = i as f64 / n as f64;
            let (p, d) = a.at_smooth(t * len, (len / n as f64).min(s.width * 0.3));
            let (wl, wr) = f(t, d);
            let nn = Vec2::new(d.y, -d.x) * (s.width / 2.);
            l.push(p + nn * wl);
            r.push(p - nn * wr);
        }
        if !closed && s.cap == Cap::Round {
            for (d, p) in [(0., a.at(0.).0), (1., a.at(len).0)] {
                let w = f(d, a.at(d * len).1);
                let rad = s.width / 4. * (w.0 + w.1);
                if rad > 0.05 { tri.extend(to_poly(&kurbo::Circle::new(p, rad).to_path(0.05), false).into_iter().map(|c| c.iter().map(|p| Point::new(p[0], p[1])).collect::<Vec<_>>())) }
            }
        }
        // il nastro come tanti triangoli tutti nello stesso verso: dove una curva stretta lo ripiega su sé stesso
        // o il tratto si incrocia non restano buchi
        for i in 0..n {
            tri.push(vec![l[i], l[i + 1], r[i + 1]]);
            tri.push(vec![l[i], r[i + 1], r[i]]);
        }
    }
    let p: Poly = tri.into_iter().map(|c| c.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>()).map(|mut c| {
        let area: f64 = (0..c.len()).map(|i| { let (a, b) = (c[i], c[(i + 1) % c.len()]); a[0] * b[1] - b[0] * a[1] }).sum();
        if area < 0. { c.reverse() }
        c
    }).collect();
    let p: Poly = p.simplify_shape(FillRule::NonZero).into_iter().flatten().collect();
    // punti troppo vicini per vedersi: senza, venti pennellate peserebbero quanto una foto
    poly_path(&lighter(p, (s.width * 0.002).clamp(0.002, 0.03)))
}
/// Toglie i vertici che distano meno di `tol` dal contorno che resta (Ramer-Douglas-Peucker).
fn lighter(p: Poly, tol: f64) -> Poly {
    fn cut(v: &[[f64; 2]], tol: f64, keep: &mut Vec<[f64; 2]>) {
        let mut st = vec![(0, v.len() - 1)];
        let mut on = vec![false; v.len()];
        (on[0], on[v.len() - 1]) = (true, true);
        while let Some((a, b)) = st.pop() {
            let l = Line::new((v[a][0], v[a][1]), (v[b][0], v[b][1]));
            let far = (a + 1..b).map(|i| (l.nearest(Point::new(v[i][0], v[i][1]), 1e-9).distance_sq, i)).max_by(|x, y| x.0.total_cmp(&y.0));
            if let Some((d, i)) = far { if d > tol * tol { on[i] = true; st.push((a, i)); st.push((i, b)) } }
        }
        keep.extend(v.iter().zip(on).filter(|p| p.1).map(|p| *p.0));
    }
    p.into_iter().map(|c| {
        if c.len() < 12 { return c }
        // un contorno chiuso si divide in due metà, a partire dal vertice più lontano dal primo
        let far = (0..c.len()).max_by(|a, b| { let d = |i: usize| (c[i][0] - c[0][0]).hypot(c[i][1] - c[0][1]); d(*a).total_cmp(&d(*b)) }).unwrap().max(1);
        let mut o = vec![];
        cut(&c[..=far], tol, &mut o);
        o.pop();
        let mut z = c[far..].to_vec();
        z.push(c[0]);
        cut(&z, tol, &mut o);
        o.pop();
        o
    }).collect()
}
fn brush_outline(b: &BezPath, s: &Stroke, k: BrushKind) -> BezPath {
    let pr = |t: f64| profile_at(&s.profile, t);
    let mul = |a: (f64, f64), m: f64| (a.0 * m, a.1 * m);
    match k {
        BrushKind::Calligraphic => ribbon(b, s, |t, d| {
            // il pennino sta di traverso rispetto a come pende la penna; se è dritta, a 45°
            let still = d.cross(Vec2::from_angle(-PI / 4.)).abs();
            let (a, k) = nib_at(&s.nib, t);
            let k = (k * 3.).min(1.);
            mul(pr(t), 0.12 + 0.88 * (still + (d.dot(Vec2::from_angle(a)).abs() - still) * k))
        }),
        BrushKind::Taper => ribbon(b, s, |t, d| mul(pr(t), lean(&s.nib, t, d) * (t * PI).sin().max(0.).powf(0.7))),
        BrushKind::Ink => ribbon(b, s, |t, d| {
            let w = 0.75 + 0.18 * (t * 23.).sin() + 0.12 * (t * 57. + 1.).sin();
            mul(pr(t), lean(&s.nib, t, d) * w * (t * 14.).min(1.) * ((1. - t) * 5.).min(1.))
        }),
        BrushKind::Charcoal => {
            let mut o = BezPath::new();
            for (li, off) in [-0.36, -0.2, -0.05, 0.12, 0.27, 0.4].iter().enumerate() {
                for (c, closed) in flatten(b, auto_tol(b)) {
                    let a = Arc1::new(&c, closed);
                    let n = ((a.len() / (s.width * 0.3).max(0.5)) as usize).clamp(8, 900);
                    let (mut l, mut r) = (vec![], vec![]);
                    for i in 0..=n {
                        let t = i as f64 / n as f64;
                        let (p, d) = a.at_smooth(t * a.len(), s.width * 0.2);
                        let nn = Vec2::new(d.y, -d.x) * s.width;
                        let h = |k| hash01(i as u32, li as u32 * 7 + k);
                        let w = 0.02 + 0.09 * h(1);
                        let m = pr(t).0 * lean(&s.nib, t, d);
                        l.push(p + nn * (off + w) * m);
                        r.push(p + nn * (off - 0.02 - 0.09 * h(2)) * m);
                    }
                    r.reverse();
                    l.extend(r);
                    o.extend(lines_path(&[(l, true)]).elements().iter().copied());
                }
            }
            poly_path(&to_poly(&o, false))
        }
        BrushKind::Dots | BrushKind::Leaves | BrushKind::Chain => {
            let mut o = BezPath::new();
            let step = s.width * match k { BrushKind::Dots => 1.4, BrushKind::Leaves => 0.75, _ => 1.15 };
            for (c, closed) in flatten(b, auto_tol(b)) {
                let a = Arc1::new(&c, closed);
                let n = ((a.len() / step.max(0.2)).floor() as usize).clamp(1, 4000);
                for i in 0..n + !closed as usize {
                    let t = i as f64 / n as f64;
                    let (p, d) = a.at_smooth(t * a.len(), s.width * 0.3);
                    let w = s.width * (pr(t).0 + pr(t).1) / 2. * lean(&s.nib, t, d);
                    if w < 0.01 {
                        continue;
                    }
                    let base = Affine::translate(p.to_vec2()) * Affine::rotate(d.angle()) * Affine::scale(w);
                    let shape = match k {
                        BrushKind::Dots => kurbo::Circle::new((0., 0.), 0.5).to_path(0.01),
                        BrushKind::Leaves => {
                            let mut q = BezPath::new();
                            q.move_to((0., 0.));
                            q.curve_to((0.3, -0.45), (0.8, -0.4), (1.1, 0.));
                            q.curve_to((0.8, 0.12), (0.3, 0.15), (0., 0.));
                            q.close_path();
                            let side = if i % 2 == 0 { 1. } else { -1. };
                            Affine::scale_non_uniform(1., side) * Affine::rotate(-0.7) * q
                        }
                        _ => {
                            let (h, q) = if i % 2 == 0 { (0.35, 0.2) } else { (0.14, 0.02) };
                            let mut b = Rect::new(-0.75, -h, 0.75, h).to_rounded_rect(h).to_path(0.01);
                            if q > 0.1 {
                                b.extend(Rect::new(-0.6, -q, 0.6, q).to_rounded_rect(q).to_path(0.01).reverse_subpaths().elements().iter().copied());
                            }
                            b
                        }
                    };
                    o.extend((base * shape).elements().iter().copied());
                }
            }
            o
        }
    }
}

// ---------- Effetti ----------
fn dense(b: &BezPath, step: f64) -> Vec<(Vec<Point>, bool)> {
    flatten(b, auto_tol(b))
        .into_iter()
        .map(|(c, closed)| {
            let mut o = vec![];
            let n = c.len();
            for i in 0..if closed { n } else { n - 1 } {
                let (p, q) = (c[i], c[(i + 1) % n]);
                let k = (((q - p).hypot() / step).ceil() as usize).clamp(1, 400);
                (0..k).for_each(|j| o.push(p.lerp(q, j as f64 / k as f64)));
            }
            if !closed {
                o.push(c[n - 1]);
            }
            (o, closed)
        })
        .collect()
}
fn warp(b: &BezPath, f: impl Fn(Point) -> Point) -> BezPath {
    let r = path_bbox(b);
    let mut l = dense(b, (r.width().max(r.height()) / 120.).max(0.01));
    l.iter_mut().flat_map(|l| l.0.iter_mut()).for_each(|p| *p = f(*p));
    lines_path(&l)
}
pub fn homography(r: Rect, q: &[Point; 4]) -> impl Fn(Point) -> Point {
    let [a, b, c, d] = *q;
    let s = (a - b) + (c - d);
    let (d1, d2) = (b - c, d - c);
    let den = d1.cross(d2);
    let (g, h) = if den.abs() < 1e-12 { (0., 0.) } else { (s.cross(d2) / den, d1.cross(s) / den) };
    let u = (b - a) + b.to_vec2() * g;
    let v = (d - a) + d.to_vec2() * h;
    let (w, k) = (r.width().max(1e-9), r.height().max(1e-9));
    move |p| {
        let (x, y) = ((p.x - r.x0) / w, (p.y - r.y0) / k);
        let z = (g * x + h * y + 1.).max(1e-3);
        ((a.to_vec2() + u * x + v * y) / z).to_point()
    }
}
/// Tratto fra due spigoli, percorso allontanandosi dallo spigolo di partenza.
pub struct Edge { pub segs: Vec<PathSeg>, pub lens: Vec<f64>, limit: f64 }
impl Edge {
    pub fn new(segs: Vec<PathSeg>, half: bool) -> Edge {
        let lens: Vec<f64> = segs.iter().map(|s| s.arclen(1e-3)).collect();
        // due spigoli vicini si dividono il tratto a metà
        let limit = lens.iter().sum::<f64>() * if half { 0.5 } else { 1. };
        Edge { segs, lens, limit }
    }
    pub fn reversed(&self) -> Edge {
        Edge { segs: self.segs.iter().rev().map(|s| s.reverse()).collect(), lens: self.lens.iter().rev().copied().collect(), limit: self.limit }
    }
    /// Parametro (segmento + frazione) a una certa lunghezza.
    pub fn param(&self, len: f64) -> f64 {
        let mut l = len;
        for (i, k) in self.lens.iter().enumerate() {
            if l < *k { return i as f64 + if let PathSeg::Line(_) = self.segs[i] { l / k } else { self.segs[i].inv_arclen(l, 1e-3) } }
            l -= k;
        }
        self.segs.len() as f64
    }
    fn split(&self, u: f64) -> (usize, f64) {
        let i = (u.max(0.) as usize).min(self.segs.len() - 1);
        (i, (u - i as f64).clamp(0., 1.))
    }
    pub fn at(&self, u: f64) -> (Point, Vec2) {
        let (i, t) = self.split(u);
        (self.segs[i].eval(t), seg_dir(&self.segs[i], t))
    }
    pub fn nearest(&self, p: Point, max: f64) -> (f64, f64) {
        let mut best = (f64::MAX, 0.);
        for (i, s) in self.segs.iter().enumerate().take_while(|(i, _)| (*i as f64) < max) {
            let b = s.bounding_box();
            let d = Vec2::new((b.x0 - p.x).max(p.x - b.x1).max(0.), (b.y0 - p.y).max(p.y - b.y1).max(0.));
            if d.hypot() >= best.0 { continue }
            let n = s.nearest(p, 1e-6);
            let t = n.t.min(max - i as f64);
            let q = (s.eval(t) - p).hypot();
            if q < best.0 { best = (q, i as f64 + t) }
        }
        best
    }
}
fn seg_dir(s: &PathSeg, t: f64) -> Vec2 {
    let h = 1e-3;
    norm(s.eval((t + h).min(1.)) - s.eval((t - h).max(0.)))
}
/// Raccordo di raggio `r` fra due tratti che partono dallo stesso spigolo: (parametro su a, parametro su b, centro).
fn fillet(a: &Edge, b: &Edge, side: f64, r: f64) -> Option<(f64, f64, Point)> {
    let (ma, mb) = (a.param(a.limit), b.param(b.limit));
    // `a` è percorso all'indietro: la sua direzione è opposta a quella del tracciato
    let center = |u: f64| { let (p, d) = a.at(u); p + Vec2::new(d.y, -d.x) * side * r };
    let g = |u: f64| b.nearest(center(u), mb).0 - r;
    let (mut lo, mut hi) = (0., None);
    let mut u = 0.;
    while u < ma {
        u = (u + 1. / 12.).min(ma);
        if g(u) >= 0. { hi = Some(u); break }
        lo = u;
    }
    let mut hi = hi?;
    for _ in 0..34 { let m = (lo + hi) / 2.; if g(m) >= 0. { hi = m } else { lo = m } }
    let c = center(hi);
    let (d, v) = b.nearest(c, mb);
    let (q, t) = b.at(v);
    // il cerchio deve toccare `b` dal lato giusto e in tangenza, non in un suo estremo
    ((d - r).abs() < r * 1e-3 + 1e-6 && norm(q - c).dot(t).abs() < 0.02 && (c - q).dot(Vec2::new(-t.y, t.x)) * side > 0.).then_some((hi, v, c))
}
/// Arrotonda gli spigoli, anche fra tratti curvi, senza spostare il resto del tracciato.
pub fn round_corners(b: &BezPath, r: f64, which: Which) -> BezPath {
    if r <= 0. || !r.is_finite() { return b.clone() }
    let mut subs: Vec<(Vec<PathSeg>, bool)> = vec![];
    let mut start = Point::ZERO;
    let mut last = Point::ZERO;
    for e in b.elements() {
        let l = last;
        let mut put = |s: PathSeg, to: Point| {
            if s.bounding_box().width().max(s.bounding_box().height()) > 1e-6 { if let Some(l) = subs.last_mut() { l.0.push(s) } }
            last = to;
        };
        match *e {
            PathEl::MoveTo(p) => { subs.push((vec![], false)); start = p; last = p; }
            PathEl::LineTo(p) => { put(PathSeg::Line(Line::new(l, p)), p) }
            PathEl::QuadTo(c, p) => { put(PathSeg::Quad(kurbo::QuadBez::new(l, c, p)), p) }
            PathEl::CurveTo(c, d, p) => { put(PathSeg::Cubic(CubicBez::new(l, c, d, p)), p) }
            PathEl::ClosePath => { put(PathSeg::Line(Line::new(l, start)), start); if let Some(l) = subs.last_mut() { l.1 = true } }
        }
    }
    subs.retain(|s| !s.0.is_empty());
    // per distinguere sporgenze e rientranze serve sapere da che parte sta il pieno
    let polys: Vec<Poly> = if which == Which::All { vec![] } else {
        subs.iter().map(|(s, _)| {
            let mut p = BezPath::from_path_segments(s.iter().copied());
            p.close_path();
            flatten(&p, auto_tol(&p)).into_iter().map(|l| l.0.iter().map(|p| [p.x, p.y]).collect()).collect()
        }).collect()
    };
    let mut out = BezPath::new();
    for (si, (segs, closed)) in subs.iter().enumerate() {
        let n = segs.len();
        let solid = if which == Which::All { 0. } else {
            let q = segs[0].start();
            let hole = polys.iter().enumerate().filter(|(i, p)| *i != si && poly_contains(p, q)).count() % 2 == 1;
            poly_area(&polys[si]).signum() * if hole { -1. } else { 1. }
        };
        // spigolo i = inizio del segmento i
        let turn = |i: usize| -> f64 {
            let (a, b) = (seg_dir(&segs[(i + n - 1) % n], 1.), seg_dir(&segs[i], 0.));
            a.cross(b).atan2(a.dot(b))
        };
        let corners: Vec<(usize, f64)> = (0..n).filter(|i| *closed || *i > 0).map(|i| (i, turn(i))).filter(|(_, t)| {
            // le cuspidi a 180° non hanno un cerchio che le raccordi
            t.abs() > 0.07 && t.abs() < PI - 0.01 && match which { Which::All => true, Which::Convex => t * solid > 0., Which::Concave => t * solid < 0. }
        }).collect();
        if corners.is_empty() {
            let mut p = BezPath::from_path_segments(segs.iter().copied());
            if *closed { p.close_path() }
            out.extend(p.elements().iter().copied());
            continue;
        }
        let m = corners.len();
        // tratto dopo lo spigolo k; nei tracciati aperti c'è anche quello prima del primo
        let edges: Vec<Edge> = (0..m).map(|k| {
            let from = corners[k].0;
            if *closed {
                let to = if k + 1 < m { corners[k + 1].0 } else { corners[0].0 + n };
                Edge::new((from..to).map(|i| segs[i % n]).collect(), true)
            } else {
                let to = if k + 1 < m { corners[k + 1].0 } else { n };
                Edge::new(segs[from..to].to_vec(), k + 1 < m)
            }
        }).collect();
        let head = (!closed).then(|| Edge::new(segs[..corners[0].0].to_vec(), false));
        // (taglio prima, taglio dopo, arco)
        let cuts: Vec<Option<(f64, f64, Point, f64)>> = (0..m).map(|k| {
            let before = if k > 0 { edges[k - 1].reversed() } else if let Some(h) = &head { h.reversed() } else { edges[m - 1].reversed() };
            let after = &edges[k];
            let t = corners[k].1;
            if let (PathSeg::Line(x), PathSeg::Line(_)) = (before.segs[0], after.segs[0]) {
                let half = (t.abs() / 2.).tan();
                let want = r * half;
                let max = before.limit.min(after.limit);
                let d = want.min(max);
                if d <= before.lens[0] + 1e-9 && d <= after.lens[0] + 1e-9 {
                    let rr = d / half;
                    let a = x.eval((d / before.lens[0]).min(1.));
                    let v = norm(x.p0 - x.p1);
                    return Some(((d / before.lens[0]).min(1.), (d / after.lens[0]).min(1.), a + Vec2::new(-v.y, v.x) * t.signum() * rr, rr));
                }
            }
            if let Some((u, v, c)) = fillet(&before, after, t.signum(), r) { return Some((u, v, c, r)) }
            // non ci sta: il raggio più grande possibile
            let (mut lo, mut hi, mut best) = (0., r.min(before.limit.max(after.limit) * 50.), None);
            for _ in 0..16 {
                let q = (lo + hi) / 2.;
                match fillet(&before, after, t.signum(), q) { Some((u, v, c)) => { best = Some((u, v, c, q)); lo = q } None => hi = q }
            }
            best
        }).collect();
        let mut first = true;
        let mut add = |s: PathSeg, out: &mut BezPath| {
            if std::mem::take(&mut first) { out.move_to(s.start()) }
            out.push(s.as_path_el());
        };
        let span = |e: &Edge, a: f64, b: f64| -> Vec<PathSeg> {
            (0..e.segs.len()).filter_map(|i| {
                let (x, y) = ((a - i as f64).clamp(0., 1.), (b - i as f64).clamp(0., 1.));
                (y - x > 1e-7).then(|| if x == 0. && y == 1. { e.segs[i] } else { e.segs[i].subsegment(x..y) })
            }).collect()
        };
        if let Some(h) = &head {
            let end = h.segs.len() as f64 - cuts[0].map_or(0., |c| c.0);
            span(h, 0., end).into_iter().for_each(|s| add(s, &mut out));
        }
        for k in 0..m {
            let e = &edges[k];
            if let Some((prev, v, c, rr)) = cuts[k] {
                let to = e.at(v).0;
                // punto di partenza dell'arco: la fine del tratto precedente
                let t = corners[k].1;
                let a1 = (to - c).atan2();
                let p = if k > 0 { arc_from(&edges[k - 1], prev) } else if let Some(h) = &head { arc_from(h, prev) } else { arc_from(&edges[m - 1], prev) };
                let a0 = (p - c).atan2();
                let mut sw = a1 - a0;
                if t > 0. { while sw < 0. { sw += TAU } } else { while sw > 0. { sw -= TAU } }
                let parts = (sw.abs() / (PI / 2.) - 1e-6).ceil().max(1.) as usize;
                let st = sw / parts as f64;
                let h = 4. / 3. * (st / 4.).tan() * rr;
                let mut p0 = p;
                for i in 1..=parts {
                    let (x, y) = (a0 + st * (i - 1) as f64, a0 + st * i as f64);
                    let p3 = if i == parts { to } else { c + Vec2::from_angle(y) * rr };
                    let (u, w) = (Vec2::from_angle(x), Vec2::from_angle(y));
                    add(PathSeg::Cubic(CubicBez::new(p0, p0 + Vec2::new(-u.y, u.x) * h, p3 - Vec2::new(-w.y, w.x) * h, p3)), &mut out);
                    p0 = p3;
                }
            }
            let next = if k + 1 < m { cuts[k + 1] } else if *closed { cuts[0] } else { None };
            let end = e.segs.len() as f64 - next.map_or(0., |c| c.0);
            span(e, cuts[k].map_or(0., |c| c.1), end).into_iter().for_each(|s| add(s, &mut out));
        }
        if *closed { out.close_path() }
    }
    out
}
/// Punto a distanza parametrica `u` dalla fine del tratto.
fn arc_from(e: &Edge, u: f64) -> Point {
    e.at(e.segs.len() as f64 - u).0
}
pub fn offset(b: &BezPath, d: f64) -> BezPath {
    if d == 0. {
        return b.clone();
    }
    let s = kurbo::Stroke::new(d.abs() * 2.).with_join(kurbo::Join::Miter);
    let o = to_poly(&kstroke_of(b, &s, auto_tol(b)), false);
    poly_path(&boolean(&to_poly(b, false), &o, if d > 0. { Op::Union } else { Op::Difference }))
}
pub fn apply_effect(b: &BezPath, e: &Effect) -> BezPath {
    apply_effect_in(b, e, path_bbox(b))
}
/// `r`: ingombro dell'oggetto intero, quando `b` ne è solo una parte.
pub fn apply_effect_in(b: &BezPath, e: &Effect, r: Rect) -> BezPath {
    let c = r.center();
    match e {
        Effect::Offset(d) => offset(b, *d),
        Effect::RoundCorners(d) => round_corners(b, *d, Which::All),
        Effect::Roughen { size, detail, seed } => {
            let mut l = dense(b, detail.max(0.2));
            let mut i = 0;
            for p in l.iter_mut().flat_map(|l| l.0.iter_mut()) {
                i += 1;
                *p += Vec2::new(hash01(i, *seed) - 0.5, hash01(i, seed + 99) - 0.5) * 2. * *size;
            }
            lines_path(&l)
        }
        Effect::ZigZag { size, period, smooth } => {
            let mut o = BezPath::new();
            for (c, closed) in flatten(b, auto_tol(b)) {
                let a = Arc1::new(&c, closed);
                let mut n = ((a.len() / (period.max(0.2) / 2.)).round() as usize).clamp(2, 5000);
                n += n % 2;
                let pts: Vec<Point> = (0..if closed { n } else { n + 1 })
                    .map(|i| {
                        let (p, d) = a.at(i as f64 / n as f64 * a.len());
                        p + Vec2::new(d.y, -d.x) * if i % 2 == 0 { *size } else { -*size }
                    })
                    .collect();
                if *smooth {
                    let m = pts.len();
                    let nodes = (0..m).map(|i| {
                        let (q, w) = (pts[if i == 0 { if closed { m - 1 } else { 0 } } else { i - 1 }], pts[if i + 1 == m { if closed { 0 } else { i } } else { i + 1 }]);
                        let t = (w - q) / 5.;
                        PNode { p: pts[i], hin: pts[i] - t, hout: pts[i] + t, smooth: true }
                    }).collect();
                    SubPath { nodes, closed }.append_to(&mut o);
                } else {
                    o.extend(lines_path(&[(pts, closed)]).elements().iter().copied());
                }
            }
            o
        }
        Effect::Twist(a) => {
            let m = (r.width().hypot(r.height()) / 2.).max(1e-6);
            let a = a.to_radians();
            warp(b, |p| c + kurbo::Affine::rotate(a * (1. - (p - c).hypot() / m)) .then_vec(p - c))
        }
        Effect::Arc(a) => {
            let a = a.to_radians();
            if a.abs() < 1e-3 {
                return b.clone();
            }
            let rad = r.width().max(1e-6) / a;
            warp(b, |p| {
                let t = (p.x - c.x) / r.width().max(1e-6) * a;
                let q = rad - (p.y - c.y);
                Point::new(c.x + q * t.sin(), c.y + rad - q * t.cos())
            })
        }
        Effect::Wave { size, period } => warp(b, |p| Point::new(p.x, p.y + size * ((p.x - r.x0) / period.max(0.1) * TAU).sin())),
        Effect::Mirror { vertical, gap } => {
            let m = if *vertical {
                Affine::new([1., 0., 0., -1., 0., 2. * (r.y1 + gap / 2.)])
            } else {
                Affine::new([-1., 0., 0., 1., 2. * (r.x1 + gap / 2.), 0.])
            };
            let mut o = b.clone();
            o.extend((m * b.clone()).reverse_subpaths().elements().iter().copied());
            o
        }
        Effect::RepeatLinear { n, dx, dy } => {
            let mut o = BezPath::new();
            for i in 0..(*n).min(2000) {
                o.extend((Affine::translate(Vec2::new(*dx, *dy) * i as f64) * b.clone()).elements().iter().copied());
            }
            o
        }
        Effect::RepeatGrid { cols, rows, gx, gy, sx, sy, brick } => {
            let mut o = BezPath::new();
            let (cols, rows) = ((*cols).clamp(1, 200), (*rows).clamp(1, 200));
            let step = Vec2::new(r.width() + gx, r.height() + gy);
            for i in 0..(cols * rows).min(4000) {
                let (c, l) = ((i % cols) as f64, (i / cols) as f64);
                let half = match brick {
                    Brick::No => Vec2::ZERO,
                    Brick::Rows => Vec2::new(l % 2. * step.x / 2., 0.),
                    Brick::Cols => Vec2::new(0., c % 2. * step.y / 2.),
                };
                let v = Vec2::new(c * step.x + l * sx, l * step.y + c * sy) + half;
                o.extend((Affine::translate(v) * b.clone()).elements().iter().copied());
            }
            o
        }
        Effect::RepeatRadial { n, radius } => {
            let mut o = BezPath::new();
            for i in 0..(*n).min(2000) {
                let a = Affine::rotate_about(TAU * i as f64 / *n as f64, c + Vec2::new(0., *radius));
                o.extend((a * b.clone()).elements().iter().copied());
            }
            o
        }
        Effect::Perspective(q) => {
            let f = homography(r, q);
            warp(b, f)
        }
    }
}
trait ThenVec {
    fn then_vec(self, v: Vec2) -> Vec2;
}
impl ThenVec for Affine {
    fn then_vec(self, v: Vec2) -> Vec2 {
        (self * v.to_point()).to_vec2()
    }
}

/// Facce 3D: (contorno, luminosità -1..1, è la faccia frontale), dal fondo alla cima.
pub fn extrude_faces(b: &BezPath, e: &Extrude, c: Point) -> Vec<(BezPath, f32, bool)> {
    let (sx, cx) = e.rx.to_radians().sin_cos();
    let (sy, cy) = e.ry.to_radians().sin_cos();
    let (sz, cz) = e.rz.to_radians().sin_cos();
    let rot = |p: [f64; 3]| {
        let (x, y) = (p[0] * cz - p[1] * sz, p[0] * sz + p[1] * cz);
        let (y, z) = (y * cx - p[2] * sx, y * sx + p[2] * cx);
        [x * cy + z * sy, y, -x * sy + z * cy]
    };
    let proj = |p: [f64; 3]| {
        let k = if e.persp > 1. { e.persp / (e.persp + p[2]).max(e.persp * 0.1) } else { 1. };
        Point::new(c.x + p[0] * k, c.y + p[1] * k)
    };
    let poly = to_poly(b, false);
    let tr = |z: f64| {
        let l: Vec<_> = poly.iter().map(|q| (q.iter().map(|p| proj(rot([p[0] - c.x, p[1] - c.y, z]))).collect(), true)).collect();
        lines_path(&l)
    };
    let shade = |n: [f64; 3]| {
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9);
        ((-0.35 * n[0] - 0.6 * n[1] - 0.72 * n[2]) / l) as f32
    };
    let (z0, z1) = (-e.depth / 2., e.depth / 2.);
    let facing = rot([0., 0., -1.]);
    let front = facing[2] < 0.;
    let mut sides: Vec<(f64, BezPath, f32)> = vec![];
    if e.depth > 0. {
        for q in &poly {
            for i in 0..q.len() {
                let (p, w) = (q[i], q[(i + 1) % q.len()]);
                let quad = [[p[0], p[1], z0], [w[0], w[1], z0], [w[0], w[1], z1], [p[0], p[1], z1]].map(|v| rot([v[0] - c.x, v[1] - c.y, v[2]]));
                let n = rot([w[1] - p[1], p[0] - w[0], 0.]);
                let depth = quad.iter().map(|v| v[2]).sum::<f64>() / 4.;
                let s = quad.map(proj);
                let area = (s[1] - s[0]).cross(s[2] - s[1]);
                if area.abs() < 1e-9 {
                    continue;
                }
                let mut g = BezPath::new();
                g.move_to(s[0]);
                s[1..].iter().for_each(|p| g.line_to(*p));
                g.close_path();
                sides.push((depth, g, shade(n)));
            }
        }
    }
    sides.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = vec![];
    let fs = shade(facing).abs();
    out.push((tr(if front { z1 } else { z0 }), -0.5, false));
    out.extend(sides.into_iter().map(|s| (s.1, s.2, false)));
    out.push((tr(if front { z0 } else { z1 }), fs, true));
    out
}
/// (parte ferma, parte ribaltata, linea di piega)
pub fn fold_path(b: &BezPath, f: &Fold, r: Rect) -> (BezPath, BezPath, (Point, Point)) {
    let d = Vec2::from_angle(f.angle.to_radians());
    let pr: Vec<f64> = [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)].iter().map(|p| Point::from(*p).to_vec2().dot(d)).collect();
    let (lo, hi) = (pr.iter().cloned().fold(f64::MAX, f64::min), pr.iter().cloned().fold(f64::MIN, f64::max));
    let base = (r.center().to_vec2() + d * (lo + (hi - lo) * f.pos - r.center().to_vec2().dot(d))).to_point();
    let n = Vec2::new(-d.y, d.x);
    let big = (hi - lo + r.width() + r.height()) * 2. + 1.;
    let half = vec![[base - n * big, base + n * big, base + n * big + d * big, base - n * big + d * big].map(|p| [p.x, p.y]).to_vec()];
    let p = to_poly(b, false);
    let keep = boolean(&p, &half, Op::Difference);
    let flap = boolean(&p, &half, Op::Intersect);
    // riflessione rispetto alla linea
    let k = 2. * base.to_vec2().dot(d);
    let m = Affine::new([1. - 2. * d.x * d.x, -2. * d.x * d.y, -2. * d.x * d.y, 1. - 2. * d.y * d.y, k * d.x, k * d.y]);
    (poly_path(&keep), m * poly_path(&flap), (base, base - d * (hi - lo) * 0.25))
}

// ---------- Continuità G2 e pettine di curvatura ----------
pub fn curvature(c: &CubicBez, t: f64) -> f64 {
    let (d, e) = (c.deriv().eval(t).to_vec2(), c.deriv().deriv().eval(t).to_vec2());
    let l = d.hypot();
    if l < 1e-6 { 0. } else { d.cross(e) / (l * l * l) }
}
/// Regola le lunghezze delle maniglie dei nodi morbidi per avvicinare la curvatura sui due lati.
pub fn make_g2(s: &mut SubPath) {
    let n = s.nodes.len();
    for _ in 0..60 {
        for i in 0..n {
            if !s.closed && (i == 0 || i == n - 1) {
                continue;
            }
            let (p, c, q) = (s.nodes[(i + n - 1) % n], s.nodes[i], s.nodes[(i + 1) % n]);
            let (li, lo) = ((c.p - c.hin).hypot(), (c.hout - c.p).hypot());
            if li < 1e-6 || lo < 1e-6 {
                continue;
            }
            let dir = norm(norm(c.p - c.hin) + norm(c.hout - c.p));
            // curvatura = 2/3 * distanza della maniglia opposta dalla tangente / lunghezza^2
            let (h0, h1) = (dir.cross(p.hout - c.p).abs(), dir.cross(q.hin - c.p).abs());
            let tot = li + lo;
            let k = if h0 < 1e-6 || h1 < 1e-6 { 0.5 } else { h0.sqrt() / (h0.sqrt() + h1.sqrt()) };
            let nli = li * 0.6 + tot * k * 0.4;
            let nd = &mut s.nodes[i];
            nd.hin = c.p - dir * nli;
            nd.hout = c.p + dir * (tot - nli);
            nd.smooth = true;
        }
    }
}
/// Rende morbidi i nodi con maniglie in stile Catmull-Rom.
pub fn auto_smooth(s: &mut SubPath, only: Option<&[usize]>) {
    let n = s.nodes.len();
    let old = s.nodes.clone();
    for i in 0..n {
        if only.is_some_and(|o| !o.contains(&i)) || (!s.closed && (i == 0 || i == n - 1)) {
            continue;
        }
        let (p, c, q) = (old[(i + n - 1) % n].p, old[i].p, old[(i + 1) % n].p);
        let t = norm(q - p);
        s.nodes[i].hin = c - t * (c - p).hypot() / 3.;
        s.nodes[i].hout = c + t * (q - c).hypot() / 3.;
        s.nodes[i].smooth = true;
    }
}
pub fn split_seg(s: &mut SubPath, i: usize, t: f64) -> usize {
    let n = s.nodes.len();
    let j = (i + 1) % n;
    let (a, b) = (s.nodes[i], s.nodes[j]);
    if a.hout == a.p && b.hin == b.p {
        s.nodes.insert(i + 1, PNode::corner(a.p.lerp(b.p, t)));
    } else {
        let c = CubicBez::new(a.p, a.hout, b.hin, b.p);
        let (l, r) = (c.subsegment(0. ..t), c.subsegment(t..1.));
        s.nodes[i].hout = l.p1;
        s.nodes[j].hin = r.p2;
        s.nodes.insert(i + 1, PNode { p: l.p3, hin: l.p2, hout: r.p1, smooth: true });
    }
    i + 1
}
pub fn seg(s: &SubPath, i: usize) -> CubicBez {
    let (a, b) = (&s.nodes[i], &s.nodes[(i + 1) % s.nodes.len()]);
    CubicBez::new(a.p, a.hout, b.hin, b.p)
}

// ---------- Mappa planare ----------
pub fn cubic(s: PathSeg) -> CubicBez {
    match s {
        PathSeg::Line(l) => CubicBez::new(l.p0, l.p0.lerp(l.p1, 1. / 3.), l.p0.lerp(l.p1, 2. / 3.), l.p1),
        PathSeg::Quad(q) => q.raise(),
        PathSeg::Cubic(c) => c,
    }
}
fn cbox(c: &CubicBez) -> Rect {
    Rect::from_points(c.p0, c.p3).union_pt(c.p1).union_pt(c.p2)
}
fn isect(a: &CubicBez, b: &CubicBez, ta: (f64, f64), tb: (f64, f64), eps: f64, d: u32, out: &mut Vec<(f64, f64)>) {
    let (ra, rb) = (cbox(a), cbox(b));
    if ra.x1 < rb.x0 - eps || rb.x1 < ra.x0 - eps || ra.y1 < rb.y0 - eps || rb.y1 < ra.y0 - eps {
        return;
    }
    let flat = |c: &CubicBez| {
        let v = c.p3 - c.p0;
        let l = v.hypot();
        // una curva che torna dove è partita non è un punto, se le maniglie sono lontane
        if l < eps * 0.2 { return (c.p1 - c.p0).hypot().max((c.p2 - c.p0).hypot()) < eps * 0.2 }
        // piatta e senza ripiegarsi: le maniglie stanno fra i due estremi
        let (h, k) = (v.dot(c.p1 - c.p0) / l, v.dot(c.p2 - c.p0) / l);
        (v.cross(c.p1 - c.p0) / l).abs().max((v.cross(c.p2 - c.p0) / l).abs()) < eps * 0.2 && h > -eps * 0.2 && k < l + eps * 0.2 && h < k + eps * 0.2
    };
    let (fa, fb) = (flat(a), flat(b));
    if (fa && fb) || d > 26 {
        let (u, v, w) = (a.p3 - a.p0, b.p3 - b.p0, b.p0 - a.p0);
        let den = u.cross(v);
        if den.abs() > 1e-9 * u.hypot() * v.hypot() {
            let (s, t) = (w.cross(v) / den, w.cross(u) / den);
            if (-1e-6..=1.000001).contains(&s) && (-1e-6..=1.000001).contains(&t) {
                // lungo la corda il parametro non avanza in modo uniforme: si raffina sulle curve vere
                let (mut s, mut t) = (s.clamp(0., 1.), t.clamp(0., 1.));
                let (da, db) = (a.deriv(), b.deriv());
                for _ in 0..12 {
                    let e = b.eval(t) - a.eval(s);
                    let (x, y) = (da.eval(s).to_vec2(), db.eval(t).to_vec2());
                    let k = x.cross(y);
                    // maniglie corte: vicino agli estremi la velocità è zero, ci si sposta comunque un poco
                    if k.abs() < 1e-12 * (1. + x.hypot() * y.hypot()) { (s, t) = (s * 0.98 + 0.01, t * 0.98 + 0.01); continue }
                    (s, t) = ((s + e.cross(y) / k).clamp(0., 1.), (t + e.cross(x) / k).clamp(0., 1.));
                    if e.hypot() < eps * 1e-6 { break }
                }
                // se non è arrivato, si cerca il punto della seconda curva più vicino alla prima, e viceversa
                let mut far = (a.eval(s) - b.eval(t)).hypot();
                if far > eps * 0.5 {
                    let q = a.p0.lerp(a.p3, w.cross(v) / den);
                    let (x, y) = (nearest_t(a, q).0, nearest_t(b, q).0);
                    let d = (a.eval(x) - b.eval(y)).hypot();
                    if d < far { (s, t, far) = (x, y, d) }
                }
                if far < eps * 4. { out.push((ta.0 + (ta.1 - ta.0) * s, tb.0 + (tb.1 - tb.0) * t)) }
            }
        }
        return;
    }
    let half = |c: &CubicBez, t: (f64, f64), f: bool| {
        let m = (t.0 + t.1) / 2.;
        if f { vec![(*c, t)] } else { vec![(c.subsegment(0. ..0.5), (t.0, m)), (c.subsegment(0.5..1.), (m, t.1))] }
    };
    for (x, tx) in half(a, ta, fa) {
        for (y, ty) in half(b, tb, fb) {
            isect(&x, &y, tx, ty, eps, d + 1, out);
        }
    }
}
fn nearest_t(c: &CubicBez, p: Point) -> (f64, f64) {
    use kurbo::ParamCurveNearest;
    let n = c.nearest(p, 1e-6);
    (n.t, n.distance_sq.sqrt())
}
/// Costruisce una rete in cui le regioni confinanti condividono davvero bordi e nodi.
pub fn build_network(shapes: &[(BezPath, Option<Paint>)]) -> Network {
    let bb = shapes.iter().map(|s| path_bbox(&s.0)).reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO);
    let eps = (bb.width().max(bb.height()) * 1e-4).max(1e-4);
    let curves: Vec<CubicBez> = shapes.iter().flat_map(|s| s.0.segments().map(cubic)).filter(|c| (c.p3 - c.p0).hypot() > eps || cbox(c).area() > eps).collect();
    let mut net = arrange(&curves, eps).0;
    let mut faces = net_faces(&net, eps);
    let shp: Vec<Poly> = shapes.iter().map(|s| to_poly(&s.0, false)).collect();
    for f in &mut faces {
        if let Some(q) = interior(&to_poly(&net.face_path(f), true)) {
            f.paint = shapes.iter().zip(&shp).rev().find(|(_, p)| poly_contains(p, q)).and_then(|(s, _)| s.1.clone());
        }
    }
    net.faces = faces;
    net
}
/// Qui le due curve non si incrociano: corrono una sull'altra, da tutte e due le parti. Dividerle a ogni sfioramento
/// riempirebbe il bordo di nodi; bastano i punti in cui una delle due comincia o finisce.
pub fn along(a: &CubicBez, s: f64, b: &CubicBez, t: f64, eps: f64) -> bool {
    let p = a.eval(s);
    let (u, v) = (a.deriv().eval(s).to_vec2(), b.deriv().eval(t).to_vec2());
    let same = if u.dot(v) < 0. { -1. } else { 1. };
    // il punto di una curva a una certa distanza da qui, o il suo estremo
    let step = |c: &CubicBez, t: f64, up: f64| {
        let end = if up > 0. { 1. } else { 0. };
        if (c.eval(end) - p).hypot() <= eps * 400. && (c.eval((t + end) / 2.) - p).hypot() <= eps * 400. { return c.eval(end) }
        let (mut lo, mut hi) = (t, end);
        for _ in 0..24 { let m = (lo + hi) / 2.; if (c.eval(m) - p).hypot() < eps * 400. { lo = m } else { hi = m } }
        c.eval(lo)
    };
    let mut long = false;
    let over = [-1., 1.].into_iter().all(|k| {
        let (x, y) = (step(a, s, k), step(b, t, k * same));
        let near = nearest_t(b, x).1 < eps * 2. || nearest_t(a, y).1 < eps * 2.;
        long |= near && (x - p).hypot().min((y - p).hypot()) > eps * 8.;
        near
    });
    over && long
}
/// Dove una curva passa due volte per lo stesso punto, facendo un cappio.
pub fn own_cross(c: &CubicBez) -> Option<(f64, f64)> {
    let (p0, p1, p2, p3) = (c.p0.to_vec2(), c.p1.to_vec2(), c.p2.to_vec2(), c.p3.to_vec2());
    let (a, b, c) = (p3 - p0 + (p1 - p2) * 3., (p0 - p1 * 2. + p2) * 3., (p1 - p0) * 3.);
    // B(t) = B(u) si riduce a due equazioni nella somma e nel prodotto dei due parametri
    let k = b.cross(a);
    if k.abs() < 1e-12 * (1. + a.hypot2()) { return None }
    let s = -c.cross(a) / k;
    let p = s * s + (b.dot(a) * s + c.dot(a)) / a.hypot2();
    let d = s * s - 4. * p;
    if d <= 1e-9 { return None }
    let (t, u) = ((s - d.sqrt()) / 2., (s + d.sqrt()) / 2.);
    (t > -1e-9 && u < 1. + 1e-9).then_some((t.clamp(0., 1.), u.clamp(0., 1.)))
}
/// Divide le curve dove si incrociano e fonde i tratti sovrapposti. Di ogni bordo dice da quale curva viene e quale tratto ne è.
pub fn arrange(curves: &[CubicBez], eps: f64) -> (Network, Vec<(usize, f64, f64)>) {
    let mut from = vec![];
    let mut net = Network::default();
    let vert = |p: Point, v: &mut Vec<Point>| match v.iter().position(|q| (*q - p).hypot() < eps * 4.) {
        Some(i) => i,
        None => {
            v.push(p);
            v.len() - 1
        }
    };
    // ogni taglio ha già il suo nodo: chi si incrocia lì riceve proprio lo stesso, anche se i nodi sono fitti
    let ends: Vec<(usize, usize)> = curves.iter().map(|c| (vert(c.p0, &mut net.verts), vert(c.p3, &mut net.verts))).collect();
    let mut cuts: Vec<Vec<(f64, usize)>> = ends.iter().map(|e| vec![(0., e.0), (1., e.1)]).collect();
    for (c, k) in curves.iter().zip(&mut cuts) { if let Some((a, b)) = own_cross(c) { let v = vert(c.eval(a), &mut net.verts); k.push((a, v)); k.push((b, v)) } }
    for i in 0..curves.len() {
        for j in 0..curves.len() {
            if i == j {
                continue;
            }
            if j > i {
                let mut o = vec![];
                isect(&curves[i], &curves[j], (0., 1.), (0., 1.), eps, 0, &mut o);
                for (a, b) in o {
                    if along(&curves[i], a, &curves[j], b, eps) { continue }
                    let v = vert(curves[i].eval(a), &mut net.verts);
                    cuts[i].push((a, v));
                    cuts[j].push((b, v));
                }
            }
            for (p, v) in [(curves[j].p0, ends[j].0), (curves[j].p3, ends[j].1)] {
                if cbox(&curves[i]).inflate(eps * 2., eps * 2.).contains(p) {
                    let (t, d) = nearest_t(&curves[i], p);
                    if d < eps * 2. {
                        cuts[i].push((t, v));
                    }
                }
            }
        }
    }
    let mut mids: Vec<Point> = vec![];
    for (i, (c, mut t)) in curves.iter().zip(cuts).enumerate() {
        t.iter_mut().for_each(|t| t.0 = t.0.clamp(0., 1.));
        t.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut prev, mut a) = (0., ends[i].0);
        for &(x, b) in &t {
            if x <= prev { continue }
            let s = if prev == 0. && x == 1. { *c } else { c.subsegment(prev..x) };
            if a == b && cbox(&s).width().max(cbox(&s).height()) < eps * 8. {
                continue;
            }
            let at = (i, prev, x);
            let m = s.eval(0.5);
            let dup = net.edges.iter().zip(&mids).any(|(e, q)| ((e.a == a && e.b == b) || (e.a == b && e.b == a)) && (*q - m).hypot() < eps * 8.);
            if !dup {
                net.edges.push(NetEdge { a, b, ha: s.p1 + (net.verts[a] - s.p0), hb: s.p2 + (net.verts[b] - s.p3) });
                mids.push(m);
                from.push(at);
            }
            (prev, a) = (x, b);
        }
    }
    // nodi rimasti senza bordi
    let mut map = vec![usize::MAX; net.verts.len()];
    net.edges.iter().for_each(|e| (map[e.a], map[e.b]) = (0, 0));
    let mut v = vec![];
    for (i, m) in map.iter_mut().enumerate().filter(|m| *m.1 == 0) { *m = v.len(); v.push(net.verts[i]) }
    net.edges.iter_mut().for_each(|e| (e.a, e.b) = (map[e.a], map[e.b]));
    net.verts = v;
    (net, from)
}
/// Distanza sotto cui due punti di una rete sono lo stesso.
pub fn net_eps(v: &[Point]) -> f64 {
    let bb = v.iter().map(|p| Rect::from_points(*p, *p)).reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO);
    (bb.width().max(bb.height()) * 1e-4).max(1e-4)
}
/// Incroci fra due curve: parametri sulla prima e sulla seconda.
pub fn cross(a: &CubicBez, b: &CubicBez, eps: f64) -> Vec<(f64, f64)> {
    let mut o = vec![];
    isect(a, b, (0., 1.), (0., 1.), eps, 0, &mut o);
    o
}
/// Zone chiuse dai bordi di una rete, senza colore.
pub fn net_faces(net: &Network, eps: f64) -> Vec<NetFace> {
    // semi-spigoli: 2i = avanti, 2i+1 = indietro
    let cub = |h: usize| {
        let e = &net.edges[h / 2];
        let c = CubicBez::new(net.verts[e.a], e.ha, e.hb, net.verts[e.b]);
        if h % 2 == 0 { c } else { CubicBez::new(c.p3, c.p2, c.p1, c.p0) }
    };
    let org = |h: usize| if h % 2 == 0 { net.edges[h / 2].a } else { net.edges[h / 2].b };
    // `ahead`: due bordi che partono uno sull'altro si ordinano dove si separano, non subito
    let trace = |ahead: bool| -> Vec<Vec<usize>> {
        let mut star: Vec<Vec<(f64, usize)>> = vec![vec![]; net.verts.len()];
        for h in 0..net.edges.len() * 2 { star[org(h)].push((0., h)) }
        for s in &mut star {
            // i bordi si ordinano guardandoli tutti alla stessa distanza dal nodo: due che partono quasi insieme
            // si distinguono solo così, se uno è lungo e l'altro corto
            let c: Vec<CubicBez> = s.iter().map(|x| cub(x.1)).collect();
            let far = |c: &CubicBez, t: f64| (c.eval(t) - c.p0).hypot();
            let r = c.iter().map(|c| far(c, 0.05).max(far(c, 0.02))).fold(f64::MAX, f64::min);
            for (x, c) in s.iter_mut().zip(&c) {
                let (mut lo, mut hi) = (0., 0.05);
                for _ in 0..30 { let m = (lo + hi) / 2.; if far(c, m) < r { lo = m } else { hi = m } }
                x.0 = (c.eval(hi) - c.p0).angle();
            }
            s.sort_by(|a, b| a.0.total_cmp(&b.0));
            // due bordi che partono uno sull'altro si guardano più avanti, dove si separano
            let n = s.len();
            if n < 3 || !ahead { continue }
            for _ in 0..n {
                let mut calm = true;
                for i in 0..n {
                    let (a, b) = (cub(s[i].1), cub(s[(i + 1) % n].1));
                    let at = |c: &CubicBez, r: f64| { let Some(k) = (1..=64).find(|k| far(c, *k as f64 / 64.) >= r) else { return c.p3 - c.p0 }; let (mut lo, mut hi) = ((k - 1) as f64 / 64., k as f64 / 64.); for _ in 0..30 { let m = (lo + hi) / 2.; if far(c, m) < r { lo = m } else { hi = m } } c.eval(hi) - c.p0 };
                    let (mut p, mut q) = (at(&a, r), at(&b, r));
                    if (p - q).hypot() >= eps * 4. { continue }
                    let end = (a.p3 - a.p0).hypot().min((b.p3 - b.p0).hypot());
                    let mut k = r * 1.5;
                    while (p - q).hypot() < eps * 4. && k < end { (p, q) = (at(&a, k), at(&b, k)); k *= 1.5 }
                    if (p - q).hypot() >= eps * 4. && p.cross(q) < 0. { let j = (i + 1) % n; let t = s[i].1; s[i].1 = s[j].1; s[j].1 = t; calm = false }
                }
                if calm { break }
            }
        }
        let next = |h: usize| {
            let tw = h ^ 1;
            let s = &star[org(tw)];
            let i = s.iter().position(|x| x.1 == tw).unwrap();
            s[(i + s.len() - 1) % s.len()].1
        };
        let mut seen = vec![false; net.edges.len() * 2];
        (0..seen.len()).filter_map(|h| {
            if seen[h] { return None }
            let (mut c, mut k) = (vec![], h);
            while !seen[k] { seen[k] = true; c.push(k); k = next(k) }
            Some(c)
        }).collect()
    };
    // in un disegno piano i giri sono bordi - nodi + 2 per ogni pezzo staccato: meno vuol dire un ordine sbagliato a un nodo
    let mut group: Vec<usize> = (0..net.verts.len()).collect();
    fn top(p: &mut [usize], mut i: usize) -> usize { while p[i] != i { p[i] = p[p[i]]; i = p[i] } i }
    for e in &net.edges { let (a, b) = (top(&mut group, e.a), top(&mut group, e.b)); group[a] = b }
    let mut used = vec![false; net.verts.len()];
    net.edges.iter().for_each(|e| (used[e.a], used[e.b]) = (true, true));
    let live: Vec<usize> = (0..used.len()).filter(|i| used[*i]).collect();
    let pieces = live.iter().filter(|i| group[**i] == **i).count();
    let mut cycles = trace(false);
    if cycles.len() + live.len() < net.edges.len() + 2 * pieces { let c = trace(true); if c.len() > cycles.len() { cycles = c } }
    let (mut inner, mut outer) = (vec![], vec![]);
    for c in cycles {
        let area: f64 = c.iter().map(|k| cub(*k).signed_area()).sum();
        let cyc = c.into_iter().map(|k| (k / 2, k % 2 == 1)).collect::<Vec<_>>();
        if area > eps { inner.push((area, cyc)) } else if area < -eps { outer.push(cyc) }
    }
    inner.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut faces: Vec<NetFace> = inner.into_iter().map(|c| NetFace { cycles: vec![c.1], paint: None }).collect();
    let polys: Vec<Poly> = faces.iter().map(|f| to_poly(&net.face_path(f), true)).collect();
    // pezzi staccati della rete: il contorno di uno può fare da buco solo a una regione di un altro,
    // mai a una del suo stesso pezzo che lo tocca in un punto
    let mut piece: Vec<usize> = (0..net.verts.len()).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize { while p[i] != i { p[i] = p[p[i]]; i = p[i] } i }
    for e in &net.edges { let (a, b) = (root(&mut piece, e.a), root(&mut piece, e.b)); piece[a] = b }
    for o in outer {
        let p = org(o[0].0 * 2 + o[0].1 as usize);
        let mine = root(&mut piece, p);
        if let Some(i) = (0..faces.len()).find(|&i| root(&mut piece, net.edges[faces[i].cycles[0][0].0].a) != mine && poly_contains(&polys[i], net.verts[p])) {
            faces[i].cycles.push(o);
        }
    }
    faces
}
pub fn interior(p: &Poly) -> Option<Point> {
    let r = path_bbox(&poly_path(p));
    let mut best: Option<(f64, Point)> = None;
    for k in 1..16 {
        let y = r.y0 + r.height() * (k as f64 + 0.137) / 16.;
        let mut xs: Vec<f64> = vec![];
        for c in p {
            for i in 0..c.len() {
                let (a, b) = (c[i], c[(i + 1) % c.len()]);
                if (a[1] > y) != (b[1] > y) {
                    xs.push((b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0]);
                }
            }
        }
        xs.sort_by(f64::total_cmp);
        for w in xs.chunks_exact(2) {
            if best.is_none_or(|b| w[1] - w[0] > b.0) {
                best = Some((w[1] - w[0], Point::new((w[0] + w[1]) / 2., y)));
            }
        }
    }
    best.map(|b| b.1)
}
/// Interpola due tracciati per lo strumento Fusione.
pub fn morph(a: &BezPath, b: &BezPath, t: f64) -> BezPath {
    let (fa, fb) = (flatten(a, auto_tol(a)), flatten(b, auto_tol(b)));
    if fa.is_empty() || fb.is_empty() {
        return if t < 0.5 { a.clone() } else { b.clone() };
    }
    let mut out = vec![];
    for i in 0..fa.len().max(fb.len()) {
        let (x, y) = (&fa[i.min(fa.len() - 1)], &fb[i.min(fb.len() - 1)]);
        let (sa, sb) = (Arc1::new(&x.0, x.1), Arc1::new(&y.0, y.1));
        let n = 160;
        let smp = |s: &Arc1| (0..n).map(|k| s.at(s.len() * k as f64 / if x.1 { n } else { n - 1 } as f64).0).collect::<Vec<_>>();
        let (pa, mut pb) = (smp(&sa), smp(&sb));
        if x.1 && y.1 {
            let ar = |p: &[Point]| (0..n).map(|i| p[i].to_vec2().cross(p[(i + 1) % n].to_vec2())).sum::<f64>();
            if ar(&pa).signum() != ar(&pb).signum() {
                pb.reverse();
            }
            let (ca, cb) = (mean(&pa), mean(&pb));
            let cost = |s: usize| (0..n).step_by(4).map(|k| ((pa[k] - ca) - (pb[(k + s) % n] - cb)).hypot2()).sum::<f64>();
            let s = (0..n).min_by(|a, b| cost(*a).total_cmp(&cost(*b))).unwrap();
            pb.rotate_left(s);
        }
        out.push((pa.iter().zip(&pb).map(|(p, q)| p.lerp(*q, t)).collect(), x.1));
    }
    lines_path(&out)
}
fn mean(p: &[Point]) -> Point {
    (p.iter().fold(Vec2::ZERO, |s, p| s + p.to_vec2()) / p.len() as f64).to_point()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
        Rect::new(x0, y0, x1, y1).to_path(0.1)
    }
    fn area(b: &BezPath) -> f64 {
        poly_area(&to_poly(b, false)).abs()
    }
    #[test]
    fn morph_keeps_size() {
        // cerchio e rettangolo, in entrambi i versi e con punti di partenza diversi
        let c = kurbo::Circle::new((200., 430.), 100.).to_path(0.1);
        let q = Rect::new(220., 380., 420., 530.).to_path(0.1);
        for (a, b) in [(c.clone(), q.clone()), (q.clone(), c.clone()), (c.reverse_subpaths(), q.clone()), (Affine::rotate_about(2., (200., 430.)) * c.clone(), q.clone()), (ellipse_path(Point::new(200., 430.), 100., 100.), q.clone())] {
            let r = morph(&a, &b, 0.5);
            let (x, k) = (r.bounding_box(), r.area().abs());
            assert!(k > 28000. && k < 32500. && (x.width() - 200.).abs() < 12. && (x.height() - 175.).abs() < 12., "{x:?} {k}");
        }
    }
    #[test]
    fn corner_radius() {
        // una L: cinque angoli sporgenti e uno rientrante
        let l = BezPath::from_svg("M0 0H100V40H40V100H0Z").unwrap();
        let area = |w, r| round_corners(&l, r, w).area().abs();
        let full = 100. * 40. + 40. * 60.;
        let c = 100. * (1. - PI / 4.);
        assert!((area(Which::Convex, 10.) - (full - 5. * c)).abs() < 0.2);
        assert!((area(Which::Concave, 10.) - (full + c)).abs() < 0.2);
        assert!((area(Which::All, 10.) - (full - 4. * c)).abs() < 0.2);
        assert_eq!(round_corners(&l, 0., Which::All), l);
        // il verso di percorrenza non conta, e negli angoli di un foro il pieno sta fuori
        assert!((round_corners(&l.reverse_subpaths(), 10., Which::Concave).area().abs() - (full + c)).abs() < 0.2);
        let mut h = Rect::new(-50., -50., 200., 200.).to_path(0.1);
        h.extend(Rect::new(0., 0., 100., 100.).to_path(0.1).reverse_subpaths());
        let k = |w| round_corners(&h, 10., w).area().abs();
        let base = 250. * 250. - 1e4;
        assert!((k(Which::Convex) - (base - 4. * c)).abs() < 0.3, "{}", k(Which::Convex));
        assert!((k(Which::Concave) - (base + 4. * c)).abs() < 0.3);
        // raggio enorme: il quadrato diventa un cerchio
        let q = Rect::new(0., 0., 100., 100.).to_path(0.1);
        assert!((round_corners(&q, 1e4, Which::All).area().abs() - PI * 2500.).abs() < 5.);
    }
    #[test]
    fn corner_radius_on_curves() {
        // mezzaluna, spicchio e linea aperta: raccordi tangenti e nessun salto
        for (s, r) in [("M0 0C40 -60 120 -60 160 0C120 -20 40 -20 0 0Z", 5.), ("M0 0L80 0C80 44 44 80 0 80Z", 12.), ("M0 0C30 0 60 20 60 60L120 60C120 20 160 0 200 40", 8.), ("M0 0L50 0L50 1L51 50L0 50Z", 30.), ("M0 0C40 -60 120 -60 160 0C120 -20 40 -20 0 0Z", 900.)] {
            let b = BezPath::from_svg(s).unwrap();
            let o = round_corners(&b, r, Which::All);
            assert!(o.elements().len() > b.elements().len(), "{s}");
            let g: Vec<PathSeg> = o.segments().collect();
            for w in g.windows(2) {
                assert!((w[0].end() - w[1].start()).hypot() < 1e-6);
                if r < 20. {
                    let a = seg_dir(&w[0], 1.).cross(seg_dir(&w[1], 0.)).abs();
                    assert!(a < 0.03, "{s}: spigolo residuo {a} in {:?}", w[1].start());
                }
            }
            assert!(b.bounding_box().inflate(0.1, 0.1).union(o.bounding_box()) == b.bounding_box().inflate(0.1, 0.1), "{s}");
        }
    }
    #[test]
    fn booleans() {
        let (a, b) = (rect(0., 0., 10., 10.), rect(5., 0., 15., 10.));
        assert!((area(&bool_path(&a, &b, Op::Union)) - 150.).abs() < 0.1);
        assert!((area(&bool_path(&a, &b, Op::Difference)) - 50.).abs() < 0.1);
        assert!((area(&bool_path(&a, &b, Op::Intersect)) - 50.).abs() < 0.1);
        let c = kurbo::Circle::new((0., 0.), 50.).to_path(0.01);
        let u = bool_path(&c, &rect(0., -10., 100., 10.), Op::Union);
        assert!(u.elements().len() < 30, "troppi nodi: {}", u.elements().len());
    }
    #[test]
    fn stroke_alignment() {
        let mut s = Stroke::new(Color::black(), 2.);
        s.align = Align::Inside;
        assert!((area(&stroke_outline(&rect(0., 0., 20., 20.), &s, 0.01)) - (400. - 256.)).abs() < 0.5);
        s.align = Align::Outside;
        assert!((area(&stroke_outline(&rect(0., 0., 20., 20.), &s, 0.01)) - (576. - 400.)).abs() < 0.5);
    }
    #[test]
    fn arrow_tips() {
        let mut l = BezPath::new();
        l.move_to((0., 0.));
        l.line_to((100., 0.));
        let mut s = Stroke::new(Color::black(), 2.);
        let base = area(&stroke_outline(&l, &s, 0.01));
        for (t, _) in Tip::ALL {
            s.end = Some(t);
            let o = stroke_outline(&l, &s, 0.01);
            let r = path_bbox(&o);
            // la punta arriva esattamente alla fine della linea, senza sporgere
            assert!((r.x1 - 100.).abs() < 0.3 && r.x0.abs() < 0.01, "{t:?} {r:?}");
            assert!(area(&o) > base && r.height() > 4., "{t:?}");
        }
        s.start = Some(Tip::Dot);
        l = BezPath::new();
        l.move_to((0., 0.));
        l.line_to((1., 0.));
        assert!(!stroke_outline(&l, &s, 0.01).elements().is_empty());
    }
    #[test]
    fn network_shares_edges() {
        let red = Some(Paint::Solid(Color::rgb(1., 0., 0.)));
        let blu = Some(Paint::Solid(Color::rgb(0., 0., 1.)));
        let mut n = build_network(&[(rect(0., 0., 10., 10.), red), (rect(10., 0., 20., 10.), blu)]);
        assert_eq!((n.verts.len(), n.edges.len(), n.faces.len()), (6, 7, 2));
        assert!(n.faces.iter().all(|f| f.paint.is_some()));
        let v = n.verts.iter().position(|p| (*p - Point::new(10., 0.)).hypot() < 0.1).unwrap();
        n.move_vert(v, Vec2::new(3., 0.));
        let tot: f64 = n.faces.iter().map(|f| area(&n.face_path(f))).sum();
        assert!((tot - 200.).abs() < 0.5, "fessure: {tot}");
    }
    #[test]
    fn network_overlap() {
        let p = Some(Paint::Solid(Color::black()));
        let n = build_network(&[
            (kurbo::Circle::new((0., 0.), 50.).to_path(0.01), p.clone()),
            (kurbo::Circle::new((50., 0.), 50.).to_path(0.01), p),
        ]);
        assert_eq!(n.faces.len(), 3);
    }
    #[test]
    fn g2() {
        let mut s = SubPath {
            nodes: [(0., 0.), (40., 50.), (120., 20.), (150., 90.)].iter().map(|p| PNode::corner(Point::from(*p))).collect(),
            closed: false,
        };
        auto_smooth(&mut s, None);
        make_g2(&mut s);
        let (a, b) = (curvature(&seg(&s, 0), 1.).abs(), curvature(&seg(&s, 1), 0.).abs());
        assert!((a - b).abs() < 0.05 * a.max(b).max(1e-3), "{a} {b}");
    }
    #[test]
    fn grid_effect() {
        let e = Effect::RepeatGrid { cols: 4, rows: 3, gx: 10., gy: 5., sx: 0., sy: 0., brick: Brick::No };
        let b = apply_effect(&Rect::new(20., 30., 50., 40.).to_path(0.1), &e);
        assert_eq!(bez_to_subs(&b).len(), 12);
        assert_eq!(b.bounding_box(), Rect::new(20., 30., 170., 70.));
        // una colonna sola
        let b = apply_effect(&Rect::new(0., 0., 10., 10.).to_path(0.1), &Effect::RepeatGrid { cols: 1, rows: 5, gx: 99., gy: 0., sx: 0., sy: 0., brick: Brick::No });
        assert_eq!(b.bounding_box(), Rect::new(0., 0., 10., 50.));
        // una riga che sale in diagonale, e una griglia inclinata
        let b = apply_effect(&Rect::new(0., 0., 10., 10.).to_path(0.1), &Effect::RepeatGrid { cols: 5, rows: 1, gx: 0., gy: 0., sx: 7., sy: -10., brick: Brick::No });
        assert_eq!(b.bounding_box(), Rect::new(0., -40., 50., 10.));
        let b = apply_effect(&Rect::new(0., 0., 10., 10.).to_path(0.1), &Effect::RepeatGrid { cols: 2, rows: 3, gx: 0., gy: 0., sx: 5., sy: 4., brick: Brick::No });
        assert_eq!(b.bounding_box(), Rect::new(0., 0., 30., 34.));
        // a mattoni: la terza riga torna sotto la prima
        for (brick, want) in [(Brick::Rows, [(0., 0.), (12., 0.), (6., 12.), (18., 12.), (0., 24.), (12., 24.)]), (Brick::Cols, [(0., 0.), (12., 6.), (0., 12.), (12., 18.), (0., 24.), (12., 30.)])] {
            let b = apply_effect(&Rect::new(0., 0., 10., 10.).to_path(0.1), &Effect::RepeatGrid { cols: 2, rows: 3, gx: 2., gy: 2., sx: 0., sy: 0., brick });
            let at: Vec<(f64, f64)> = bez_to_subs(&b).iter().map(|s| { let r = s.bez().bounding_box(); (r.x0, r.y0) }).collect();
            assert_eq!(at, want);
        }
    }
}
