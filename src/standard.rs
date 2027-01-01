//! Standardizza: ricostruisce la geometria che c'è sotto un disegno fatto a mano. Il contorno diventa una catena di
//! linee e archi di cerchio, poi si cercano le regole che un progetto pulito rispetterebbe (simmetrie, tangenze, lati
//! dritti, raggi uguali, centri comuni) e si tengono solo quelle che il disegno sopporta senza spostarsi troppo.
//! Conta anche come è stata usata la penna: dove c'è uno spigolo, dove una curva. I valori vengono da 20 marchi inventati,
//! 10 lettere e 10 icone, ricalcati a mano e confrontati con l'originale.
use crate::geom;
use crate::model::*;
use crate::ops;
use kurbo::{ParamCurve, Point, Shape, Vec2};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Lunghezza su cui un errore della mano resta lo stesso, in parti della grandezza del disegno.
const DRIFT: f64 = 0.03;
/// Quanto sbaglia la mano: in posizione (parti della grandezza) e in direzione (radianti).
const SLIP: (f64, f64) = (0.011, 0.2);
/// Costo di una linea o di un arco in più: sotto, conviene descrivere il disegno con meno pezzi.
const COST: (f64, f64) = (7., 9.);
/// Quanto un pezzo può scostarsi dal disegno per rispettare una regola.
const GIVE: f64 = 0.009;
/// Costo di uno spigolo netto saltato.
const TIP: f64 = 8.;
/// Un lato è orizzontale o verticale se raddrizzarlo sposta un suo estremo di meno: i lati corti si disegnano più storti.
const AXIS: f64 = 0.012;
/// Freccia minima di un arco poco curvo, in parti della grandezza.
const FLAT: f64 = 0.016;
/// Due spessori che differiscono di meno sono lo stesso.
const EVEN: f64 = 0.1;
/// Due spessori misurati nel disegno che differiscono di meno dovevano essere uguali. Di più no: nelle lettere le aste
/// hanno spessori un poco diversi apposta.
const ALIKE: f64 = 0.08;
/// Quanto si può forzare `GIVE` per uno spessore costante, e di quanto (radianti) si possono girare due lati.
const LOOSE: f64 = 1.3;
const TILT: f64 = 0.12;
/// Freccia minima di un arco poco curvo, quando la penna ha tracciato proprio una curva.
const BENT: f64 = 0.007;
/// Costo di uno spigolo fra due lati tracciati dritti.
const HARD: f64 = 20.;
/// Un lato tracciato dritto sta dentro un arco solo se l'arco se ne scosta di meno.
const SIDE: f64 = 0.015;
/// Un dettaglio piccolo ha tolleranze più piccole: quanto pesa la sua grandezza, e sotto quale parte non si scende.
const SMALL: (f64, f64) = (2.5, 0.5);
/// Deviazione media (radianti) oltre la quale un tratto breve non si confonde con i vicini: in una linea, in un arco.
const SWERVE: (f64, f64) = (0.45, 0.7);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sort { Line, Arc, Ring }
/// Pezzo del contorno: da un campione, per un certo numero di passi.
type Piece = (Sort, usize, usize);
/// Simmetria del disegno intero: rotazione di un angolo o specchio rispetto a un asse inclinato di un angolo.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sym { Turn(f64), Flip(f64) }
#[derive(Debug)]
struct Group { c: Point, all: Vec<Sym>, turns: usize, axis: Option<f64> }
pub struct Done { pub subs: Vec<Option<SubPath>>, pub axes: usize, pub turns: usize, #[allow(dead_code)] /// linee e archi in tutto
    pub parts: usize }

fn act(g: Sym, c: Point, p: Point) -> Point {
    let d = p - c;
    match g {
        Sym::Turn(a) => { let (s, k) = a.sin_cos(); c + Vec2::new(d.x * k - d.y * s, d.x * s + d.y * k) }
        Sym::Flip(a) => { let u = Vec2::from_angle(a); c + u * (2. * d.dot(u)) - d }
    }
}
fn back(g: Sym) -> Sym { if let Sym::Turn(a) = g { Sym::Turn(-a) } else { g } }
fn dist2(p: Point, a: Point, b: Point) -> (f64, Point) {
    let u = b - a;
    let t = if u.hypot2() > 0. { ((p - a).dot(u) / u.hypot2()).clamp(0., 1.) } else { 0. };
    let q = a + u * t;
    ((p - q).hypot2(), q)
}
/// Punto più vicino su più spezzate chiuse.
fn nearest<'a>(p: Point, v: impl Iterator<Item = &'a Vec<Point>>) -> (f64, Point) {
    let mut best = (f64::MAX, p);
    for x in v { for i in 0..x.len() { let d = dist2(p, x[i], x[(i + 1) % x.len()]); if d.0 < best.0 { best = d } } }
    best
}
/// `n` campioni a passo costante lungo una spezzata chiusa, cominciando da `p0`.
fn walk(x: &[Point], p0: Point, n: usize) -> (Vec<Point>, f64) {
    let m = x.len();
    let k = (0..m).min_by(|a, b| dist2(p0, x[*a], x[(a + 1) % m]).0.total_cmp(&dist2(p0, x[*b], x[(b + 1) % m]).0)).unwrap_or(0);
    let start = dist2(p0, x[k], x[(k + 1) % m]).1;
    let v: Vec<Point> = std::iter::once(start).chain((1..=m).map(|i| x[(k + i) % m])).chain([start]).collect();
    let mut l = vec![0.; v.len()];
    for i in 1..v.len() { l[i] = l[i - 1] + (v[i] - v[i - 1]).hypot() }
    let h = l[v.len() - 1] / n as f64;
    let (mut j, mut out) = (0, Vec::with_capacity(n));
    for i in 0..n {
        let s = i as f64 * h;
        while j + 2 < v.len() && l[j + 1] < s { j += 1 }
        let d = l[j + 1] - l[j];
        out.push(v[j].lerp(v[j + 1], if d > 0. { ((s - l[j]) / d).clamp(0., 1.) } else { 0. }));
    }
    (out, h)
}

/// Toglie i piccoli cappi: dove la penna è andata oltre ed è tornata indietro incrociando la propria linea.
fn untie(mut x: Vec<Point>) -> Vec<Point> {
    let mut i = 0;
    while i < x.len() && x.len() > 12 {
        let n = x.len();
        let (a, b) = (x[i], x[(i + 1) % n]);
        let hit = (2..=n / 12).rev().find_map(|k| {
            let (c, d) = (x[(i + k) % n], x[(i + k + 1) % n]);
            let (u, v) = (b - a, d - c);
            let det = u.cross(v);
            if det.abs() < 1e-12 * (u.hypot2() + v.hypot2()) { return None }
            let (t, s) = ((c - a).cross(v) / det, (c - a).cross(u) / det);
            ((0. ..1.).contains(&t) && (0. ..1.).contains(&s)).then(|| (k, a + u * t))
        });
        if let Some((k, q)) = hit {
            let start = i + 1;
            let mut y: Vec<Point> = (0..n - k).map(|j| x[(start + k + j) % n]).collect();
            y.push(q);
            x = y;
            i = 0;
        } else { i += 1 }
    }
    x
}

// ---------- Linee e cerchi che passano meglio per dei punti ----------
fn mean(p: &[Point]) -> Point { (p.iter().fold(Vec2::ZERO, |a, p| a + p.to_vec2()) / p.len() as f64).to_point() }
/// Punto medio e direzione.
fn fit_line(p: &[Point]) -> (Point, Vec2) {
    let m = mean(p);
    let (mut a, mut b, mut c) = (0., 0., 0.);
    for q in p { let d = *q - m; a += d.x * d.x; b += d.y * d.y; c += d.x * d.y }
    let u = Vec2::from_angle(0.5 * (2. * c).atan2(a - b));
    (m, if u.dot(p[p.len() - 1] - p[0]) < 0. { -u } else { u })
}
fn fit_ring(p: &[Point]) -> Option<(Point, f64)> {
    let m = mean(p);
    let (mut a, mut b, mut c, mut s, mut t, mut z) = (0., 0., 0., 0., 0., 0.);
    for q in p { let d = *q - m; let k = d.hypot2(); a += d.x * d.x; b += d.y * d.y; c += d.x * d.y; s += d.x * k; t += d.y * k; z += k }
    let det = a * b - c * c;
    if !(det > 1e-12 * (a + b).powi(2)) { return None }
    let o = Vec2::new(s * b - t * c, t * a - s * c) / det / 2.;
    Some((m + o, (z / p.len() as f64 + o.hypot2()).sqrt()))
}
/// Un arco che si scosta così poco dalla sua corda è un lato dritto disegnato a mano.
fn flat_arc(len: f64, r: f64, size: f64, bow: bool) -> bool { len / r < if bow { 0.4 } else { 0.7 } && len * len / r / 8. < size * if bow { BENT } else { FLAT } }
/// Cosa ha fatto la mano con la penna vicino a un campione: uno spigolo fra due lati dritti, o una curva voluta.
#[derive(Clone, Copy, Default)]
struct Hint { hard: bool, bow: bool, /** lunghezza del lato dritto che ha qui la sua metà */ side: f64 }
fn hints(x: &[Point], s: &SubPath, size: f64) -> Vec<Hint> {
    let (n, m) = (x.len(), s.nodes.len());
    let mut out = vec![Hint::default(); n];
    let segs: Vec<(Vec<Point>, f64, f64)> = (0..m).map(|k| {
        let c = geom::seg(s, k);
        let p: Vec<Point> = (0..=24).map(|t| c.eval(t as f64 / 24.)).collect();
        let (d, l) = (p[24] - p[0], (p[24] - p[0]).hypot());
        let e = p.iter().map(|q| (*q - p[0]).cross(d).abs()).fold(0., f64::max) / l.max(1e-12);
        (p, l, e)
    }).collect();
    // una maniglia da una parte sola è comunque una curva
    let flat = |k: usize| {
        let (a, b) = (&s.nodes[k], &s.nodes[(k + 1) % m]);
        let e = 1e-3 * segs[k].1;
        segs[k].1 > 1e-9 && segs[k].2 < 0.02 * segs[k].1 && ((a.hout - a.p).hypot() > e) == ((b.hin - b.p).hypot() > e)
    };
    for k in 0..m {
        let j = (k + m - 1) % m;
        let (a, b) = (&segs[j], &segs[k]);
        if !flat(j) || !flat(k) || a.1.min(b.1) < 0.035 * size { continue }
        let (u, v) = (a.0[24] - a.0[0], b.0[24] - b.0[0]);
        if u.cross(v).atan2(u.dot(v)).abs() < 0.5 { continue }
        let i = (0..n).min_by(|a, b| (x[*a] - s.nodes[k].p).hypot2().total_cmp(&(x[*b] - s.nodes[k].p).hypot2())).unwrap();
        out[i].hard = true;
    }
    for k in 0..m { if flat(k) && segs[k].1 > 0.05 * size {
        let c = segs[k].0[12];
        let i = (0..n).min_by(|a, b| (x[*a] - c).hypot2().total_cmp(&(x[*b] - c).hypot2())).unwrap();
        out[i].side = out[i].side.max(segs[k].1);
    } }
    for (i, h) in out.iter_mut().enumerate() {
        let k = (0..m).map(|k| (nearest(x[i], std::iter::once(&segs[k].0)).0, k)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1;
        h.bow = !flat(k);
    }
    out
}
/// Il contorno intero è un cerchio fatto a mano?
fn round(x: &[Point], size: f64) -> bool {
    let Some((c, r)) = fit_ring(x) else { return false };
    let n = x.len();
    let (mut e, mut g) = (0., 0.);
    for i in 0..n {
        let (a, b) = (x[i], x[(i + 1) % n]);
        let (d, m) = (b - a, a.midpoint(b) - c);
        e += ((a - c).hypot() - r).powi(2);
        g += (d.dot(m) / (d.hypot() * m.hypot()).max(1e-12)).powi(2);
    }
    (e / n as f64).sqrt() < (0.1 * r).min(0.02 * size) && (g / n as f64).sqrt() < 0.25
}

/// Quanto è netto lo spigolo disegnato intorno a ogni campione, da 0 a 1.
fn tips(x: &[Point]) -> Vec<f64> {
    let n = x.len();
    let bend: Vec<f64> = (0..n).map(|i| { let (a, b, c) = (x[(i + n - 1) % n], x[i], x[(i + 1) % n]); (b - a).cross(c - b).atan2((b - a).dot(c - b)) }).collect();
    // lo spigolo cade quasi sempre fra due campioni: conta la svolta di entrambi
    let two = |i: usize| (bend[i % n] + bend[(i + 1) % n]).abs();
    (0..n).map(|i| { let b = two(i); if b > 0.6 && b >= two(i + 1) && b > two(i + n - 1) { ((b - 0.6) / 0.6).min(1.) } else { 0. } }).collect()
}
// ---------- Divisione in linee e archi ----------
/// Somme progressive: il costo di un pezzo qualsiasi si calcola senza ripassare i suoi punti.
struct Costs { n: usize, h: f64, size: f64, slip: (f64, f64), at: Vec<[f64; 10]>, to: Vec<[f64; 6]>, tip: Vec<f64>, bow: Vec<f64>, hard: Vec<f64>, side: Vec<f64> }
impl Costs {
    fn new(x: &[Point], h: f64, size: f64, slip: (f64, f64), hint: &[Hint]) -> Costs {
        let (n, m) = (x.len(), mean(x));
        let y: Vec<Vec2> = x.iter().map(|p| *p - m).collect();
        let d: Vec<Vec2> = (0..n).map(|i| { let d = y[(i + 1) % n] - y[i]; d / d.hypot().max(1e-12) }).collect();
        let bend: Vec<f64> = (0..n).map(|i| d[i].cross(d[(i + 1) % n]).atan2(d[i].dot(d[(i + 1) % n])).abs()).collect();
        // spigoli netti: chi ha disegnato li voleva, e un pezzo che li scavalca li paga
        let edge = tips(x);
        let mut tip = vec![0.];
        for k in 0..=2 * n { tip.push(tip[k] + TIP * edge[k % n]) }
        let mut bow = vec![0.];
        for k in 0..=2 * n { bow.push(bow[k] + hint[k % n].bow as u8 as f64) }
        let (mut at, mut to) = (vec![[0.; 10]], vec![[0.; 6]]);
        for k in 0..=2 * n {
            let i = k % n;
            let (p, z) = (y[i], y[i].hypot2());
            let mut s = at[k];
            for (s, v) in s.iter_mut().zip([1., p.x, p.y, p.x * p.x, p.y * p.y, p.x * p.y, p.x * z, p.y * z, z, z * z]) { *s += v }
            at.push(s);
            // accanto a uno spigolo la direzione non vuol dire niente
            let w = if bend[i].max(bend[(i + n - 1) % n]) > 0.5 { 0. } else { 1. };
            let (t, q) = (d[i], (y[i] + y[(i + 1) % n]) / 2.);
            let k2 = t.dot(q);
            let mut s = to[k];
            for (s, v) in s.iter_mut().zip([t.x * t.x, t.y * t.y, t.x * t.y, k2 * k2, k2 * t.x, k2 * t.y]) { *s += v * w }
            to.push(s);
        }
        let (mut hard, mut side) = (vec![0.], vec![0.]);
        for k in 0..=2 * n { hard.push(hard[k] + if hint[k % n].hard { HARD } else { 0. }); side.push(side[k] + (hint[k % n].side / size).powi(6)) }
        Costs { n, h, size, slip, at, to, tip, bow, hard, side }
    }
    fn cost(&self, i: usize, l: usize) -> (f64, Sort) {
        let (i, len) = (i % self.n, l as f64 * self.h);
        if l == 0 || len < 0.03 * self.size { return (1e9, Sort::Line) }
        let e = (i + l + 1).min(2 * self.n + 1);
        let s: [f64; 10] = std::array::from_fn(|k| self.at[e][k] - self.at[i][k]);
        let e = (i + l).min(2 * self.n + 1);
        let t: [f64; 6] = std::array::from_fn(|k| self.to[e][k] - self.to[i][k]);
        let [m, sx, sy, sxx, syy, sxy, sxz, syz, sz, szz] = s;
        let (mx, my) = (sx / m, sy / m);
        let (a, b, c) = (sxx - m * mx * mx, syy - m * my * my, sxy - m * mx * my);
        let w = self.h / (DRIFT * self.size);
        let (p2, d2) = (self.slip.0.powi(2), self.slip.1.powi(2));
        let off = ((a + b) / 2. - (((a - b) / 2.).powi(2) + c * c).sqrt()).max(0.);
        let ph = 0.5 * (2. * c).atan2(a - b);
        let (nx, ny) = (-ph.sin(), ph.cos());
        let tips = if l > 4 { self.tip[i + l - 1] - self.tip[i + 1] } else { 0. } + self.hard[i + l] - self.hard[i + 1];
        let line = tips + (off / p2 + (nx * nx * t[0] + ny * ny * t[1] + 2. * nx * ny * t[2]) / d2) * w + COST.0;
        let (p, q, det) = (sxz - mx * sz, syz - my * sz, a * b - c * c);
        if !(det > 1e-9) { return (line, Sort::Line) }
        let (cx, cy) = ((p * b - q * c) / det / 2., (q * a - p * c) / det / 2.);
        let k = sz / m - 2. * cx * mx - 2. * cy * my;
        let r2 = k + cx * cx + cy * cy;
        let r = r2.max(1e-12).sqrt();
        let sweep = len / r;
        if !(r < 2.5 * self.size && r > 0.012 * self.size && sweep < 6.6 && sweep > 0.3 && !flat_arc(len, r, self.size, self.bow[i + l] - self.bow[i] > 0.7 * l as f64)) { return (line, Sort::Line) }
        let e = szz + 4. * cx * cx * sxx + 4. * cy * cy * syy + m * k * k + 8. * cx * cy * sxy - 4. * cx * sxz - 4. * cy * syz - 2. * k * sz + 4. * cx * k * sx + 4. * cy * k * sy;
        let g = t[3] - 2. * cx * t[4] - 2. * cy * t[5] + cx * cx * t[0] + cy * cy * t[1] + 2. * cx * cy * t[2];
        // un lato tracciato dritto dentro una curva stretta
        let side = (self.side[i + l + 1] - self.side[i]).max(0.).cbrt() * self.size.powi(2);
        if side > (0.75 * len).powi(2) { return (line, Sort::Line) }
        let sag = side / 8. / r / self.size / SIDE;
        let tips = tips + if sag > 1. { 6. * sag * sag } else { 0. };
        let arc = tips + (e.max(0.) / (4. * r2) / p2 + g.max(0.) / r2 / d2) * w + COST.1;
        if arc < line { (arc, Sort::Arc) } else { (line, Sort::Line) }
    }
    /// L'ultimo pezzo che conviene per arrivare a `j`. Un inizio che ha già perso non può più vincere: si toglie da `open`.
    fn step(&self, open: &mut Vec<usize>, j: usize, before: impl Fn(usize) -> f64, s: usize) -> (f64, usize) {
        let mut best = (f64::MAX, 0);
        let v: Vec<f64> = open.iter().map(|i| { let c = before(*i) + self.cost(s + i, j - i).0; if c < best.0 { best = (c, *i) } c }).collect();
        let (mut k, far) = (0, (0.06 * self.size / self.h) as usize);
        open.retain(|i| { k += 1; j - i <= far || v[k - 1] < best.0 + 2. * COST.1 });
        best
    }
    /// Divisione migliore di `n` passi a partire da `s`.
    fn best(&self, s: usize, n: usize) -> (f64, Vec<(usize, usize)>) {
        let mut d = vec![(0., 0); n + 1];
        let mut open = vec![0];
        for j in 1..=n { d[j] = self.step(&mut open, j, |i| d[i].0, s); open.push(j) }
        let (mut v, mut j) = (vec![], n);
        while j > 0 { let i = d[j].1; v.push(((s + i) % self.n, j - i)); j = i }
        v.reverse();
        (d[n].0, v)
    }
}
/// `turns`: di quante rotazioni il contorno è simmetrico; `flip`: il campione 0 sta su un asse di simmetria.
fn pieces(x: &[Point], c: &Costs, turns: usize, flip: bool) -> Vec<Piece> {
    let n = x.len();
    let v: Vec<(usize, usize)> = if flip {
        // basta il tratto fra due assi vicini; un pezzo può stare a cavallo di un asse
        let m = n / (2 * turns);
        let mut d: Vec<(f64, bool, usize)> = vec![(0., false, 0)];
        let mut open = vec![0];
        for j in 1..=m {
            let mut b = if 2 * j < n { (c.cost(n - j, 2 * j).0 / 2., true, j) } else { (1e18, true, j) };
            let w = c.step(&mut open, j, |i| d[i].0, 0);
            if w.0 < b.0 { b = (w.0, false, w.1) }
            d.push(b);
            open.push(j);
        }
        let mut end = (d[m].0, 0);
        for k in 1..=m { if 2 * k < n { let w = d[m - k].0 + c.cost(m - k, 2 * k).0 / 2.; if w < end.0 { end = (w, k) } } }
        let (mut inside, mut across) = (vec![], vec![]);
        if end.1 > 0 { across.push((m - end.1, 2 * end.1)) }
        let mut j = m - end.1;
        while j > 0 {
            if d[j].1 { across.push((n - j, 2 * j)); break }
            let i = d[j].2;
            inside.push((i, j - i));
            j = i;
        }
        let mut v = vec![];
        for q in 0..turns {
            for (i, l) in &inside { v.push(((i + 2 * m * q) % n, *l)); v.push(((2 * m * q + 2 * n - i - l) % n, *l)) }
            for (i, l) in &across { v.push(((i + 2 * m * q) % n, *l)) }
        }
        v.sort();
        v.dedup();
        v
    } else if turns > 1 {
        let p = n / turns;
        let b = (0..p).map(|s| c.best(s, p)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1;
        (0..turns).flat_map(|k| b.iter().map(move |(i, l)| ((i + k * p) % n, *l)).collect::<Vec<_>>()).collect()
    } else {
        // si parte dallo spigolo più netto, poi da una giunzione trovata: così nessun pezzo resta tagliato in due
        let at = |i: usize| { let (a, b, d) = (x[(i + n - 3) % n], x[i], x[(i + 3) % n]); (b - a).cross(d - b).atan2((b - a).dot(d - b)).abs() };
        let mut s = (0..n).max_by(|a, b| at(*a).total_cmp(&at(*b))).unwrap_or(0);
        let mut best = (f64::MAX, vec![]);
        for _ in 0..4 {
            let b = c.best(s, n);
            if b.0 > best.0 - 1e-9 { break }
            let k = (0..b.1.len()).max_by_key(|i| b.1[*i].1).unwrap_or(0);
            s = b.1[(k + 1) % b.1.len()].0;
            best = b;
        }
        best.1
    };
    v.into_iter().map(|(i, l)| (c.cost(i, l).1, i, l)).collect()
}
/// Unisce i pezzi vicini che insieme sono un solo arco o una sola linea; quelli simmetrici tutti insieme.
fn merge(x: &[Point], h: f64, mut v: Vec<Piece>, size: f64, hint: &[Hint]) -> Vec<Piece> {
    let n = x.len();
    let fit = |i: usize, parts: &[Piece]| -> (f64, Sort) {
        let l: usize = parts.iter().map(|p| p.2).sum();
        let p: Vec<Point> = (0..=l).map(|k| x[(i + k) % n]).collect();
        if (1..l).any(|k| hint[(i + k) % n].hard) { return (f64::MAX, Sort::Line) }
        let bow = (0..l).filter(|k| hint[(i + k) % n].bow).count() as f64 > 0.7 * l as f64;
        let len = l as f64 * h;
        let lim = (0.004 * size + 0.025 * len).min(0.014 * size);
        let score = |off: &dyn Fn(Point) -> f64, dir: &dyn Fn(Point) -> Vec2, swerve: f64| {
            let e: Vec<f64> = p.iter().map(|q| off(*q).abs()).collect();
            // un tratto breve ma deciso in un'altra direzione è un dettaglio voluto: uno smusso, un gradino
            let t: Vec<f64> = p.windows(2).map(|w| { let (d, u) = (w[1] - w[0], dir(w[0].midpoint(w[1]))); d.cross(u).atan2(d.dot(u)) }).collect();
            let k = ((0.035 * size / h).round() as usize).clamp(2, t.len());
            if t.windows(k).any(|w| w.iter().sum::<f64>().abs() / k as f64 > swerve) { return f64::MAX }
            let g: f64 = t.iter().map(|t| t.sin().powi(2)).sum();
            ((e.iter().map(|e| e * e).sum::<f64>() / e.len() as f64).sqrt() / lim).max(e.iter().fold(0f64, |a, b| a.max(*b)) / 2.6 / lim).max((g / l as f64).sqrt() / 0.27)
        };
        let (m, u) = fit_line(&p);
        let mut r = (score(&|q| u.cross(q - m), &|_| u, SWERVE.0), Sort::Line);
        let flat: usize = parts.iter().filter(|p| p.0 == Sort::Line).map(|p| p.2).sum();
        // un lato lungo è voluto: non fa parte di una curva
        if parts.iter().any(|p| p.0 == Sort::Arc) && l > 4 && flat as f64 <= (0.5 * l as f64).min(0.28 * size / h) {
            if let Some((c, k)) = fit_ring(&p).filter(|(_, k)| (0.3..6.2).contains(&(len / k)) && *k < 2.5 * size && !flat_arc(len, *k, size, bow) && (0..=l).all(|j| { let s = hint[(i + j) % n].side; s < 0.75 * len && s * s / 8. / k < SIDE * size })) {
                let way = (p[0] - c).cross(p[p.len() / 2] - c).signum();
                let s = score(&|q| (q - c).hypot() - k, &|q| { let d = q - c; Vec2::new(-d.y, d.x) * way / d.hypot().max(1e-12) }, SWERVE.1);
                if s < r.0 { r = (s, Sort::Arc) }
            }
        }
        r
    };
    let mut no: Vec<(usize, usize)> = vec![];
    while v.len() > 2 {
        let m = v.len();
        let mut found: Vec<(f64, usize, usize, (usize, usize))> = vec![];
        for k in 2..=3 { if m > k { for a in 0..m {
            let q: Vec<Piece> = (0..k).map(|j| v[(a + j) % m]).collect();
            let key = (q[0].1, q.iter().map(|p| p.2).sum());
            let r = fit(q[0].1, &q);
            if r.0 < 1. && !no.contains(&key) { found.push((r.0, k, a, key)) }
        } } }
        let Some(b) = found.iter().copied().min_by(|a, b| a.0.total_cmp(&b.0)) else { break };
        let same: Vec<_> = found.into_iter().filter(|f| (f.0 - b.0).abs() < 1e-6 && f.1 == b.1).collect();
        let mut gone = vec![false; m];
        for f in &same { for j in 0..b.1 - 1 { gone[(f.2 + j) % m] = true } }
        let mut new: Option<Vec<Piece>> = if gone.iter().all(|g| *g) { None } else { Some(vec![]) };
        for a in 0..m {
            let Some(w) = &mut new else { break };
            if gone[(a + m - 1) % m] { continue }
            let mut q = vec![v[a]];
            while gone[(a + q.len() - 1) % m] { q.push(v[(a + q.len()) % m]) }
            if q.len() == 1 { w.push(v[a]); continue }
            let r = fit(v[a].1, &q);
            if r.0 < 1. { w.push((r.1, v[a].1, q.iter().map(|p| p.2).sum())) } else { new = None }
        }
        match new { Some(w) => v = w, None => no.extend(same.iter().map(|f| f.3)) }
    }
    v
}

// ---------- Simmetrie ----------
fn symmetry(xs: &[Vec<Point>], size: f64) -> Option<Group> {
    let all: Vec<Point> = xs.iter().flatten().copied().collect();
    let step = all.len() as f64 / 150.;
    let probe: Vec<Point> = if step <= 1. { all.clone() } else { (0..150).map(|i| all[(i as f64 * step) as usize]).collect() };
    let b = all.iter().fold(kurbo::Rect::from_points(all[0], all[0]), |b, p| b.union_pt(*p));
    // con un limite: se una prova è già peggiore della migliore non serve finirla
    let score = |g: Sym, c: Point, stop: f64| -> f64 {
        let (mut s, lim) = (0., stop * stop * probe.len() as f64);
        for p in &probe { s += nearest(act(g, c, *p), xs.iter()).0; if s > lim { return f64::MAX } }
        (s / probe.len() as f64).sqrt()
    };
    let far = 0.12 * size;
    let search = |g: Sym, tilt: bool| -> (f64, Sym, Point) {
        let (mut c, mut g) = (b.center(), g);
        let mut v = score(g, c, far);
        if v > far { return (v, g, c) }
        let (mut s, mut a) = (0.02 * size, 4f64.to_radians());
        while s > 0.0008 * size {
            let mut m = (v, g, c);
            for d in [Vec2::new(1., 0.), Vec2::new(-1., 0.), Vec2::new(0., 1.), Vec2::new(0., -1.)] {
                let q = c + d * s;
                let w = score(g, q, m.0);
                if w < m.0 { m = (w, g, q) }
            }
            if let (Sym::Flip(t), true) = (g, tilt) { for k in [-a, a] { let q = Sym::Flip(t + k); let w = score(q, c, m.0); if w < m.0 { m = (w, q, c) } } }
            if m.0 < v { (v, g, c) = m } else { s /= 2.; a /= 2. }
            // ormai non può più diventare una simmetria
            if v > if s < 0.006 * size { 0.027 } else if s < 0.011 * size { 0.045 } else { 1. } * size { return (f64::MAX, g, c) }
        }
        (v, g, c)
    };
    let lim = 0.0135 * size;
    let mut found: Vec<_> = (0..12).map(|k| search(Sym::Flip(k as f64 * PI / 12.), false)).collect();
    // un marchio ruotato: l'asse non è per forza a un angolo tondo
    if !found.iter().any(|f| f.0 < lim) { if let Some(f) = found.iter().copied().min_by(|a, b| a.0.total_cmp(&b.0)).filter(|f| f.0 < far) { found.push(search(f.1, true)) } }
    let mut turns: Vec<_> = (2..=12).map(|n| (n, search(Sym::Turn(TAU / n as f64), false))).filter(|f| f.1.0 < lim).collect();
    found.retain(|f| f.0 < lim);
    let least = found.iter().map(|f| f.0).chain(turns.iter().map(|f| f.1.0)).fold(f64::MAX, f64::min);
    let lim = (1.8 * least).max(0.006 * size);
    found.retain(|f| f.0 < lim);
    turns.retain(|f| f.1.0 < lim);
    let n = turns.iter().map(|t| t.0).max().unwrap_or(1);
    let first = found.iter().copied().min_by(|a, b| a.0.total_cmp(&b.0));
    let axis = first.and_then(|f| if let Sym::Flip(a) = f.1 { Some(a) } else { None });
    if n == 1 { found = first.into_iter().collect() }
    if n == 1 && axis.is_none() { return None }
    // centro comune: su tutti gli assi trovati
    let (mut a, mut b2, mut c2, mut q) = (0., 0., 0., Vec2::ZERO);
    let mut add = |u: Vec2, p: Point| { a += u.x * u.x; b2 += u.y * u.y; c2 += u.x * u.y; q += u * u.dot(p.to_vec2()) };
    for f in &found { if let Sym::Flip(t) = f.1 { let u = Vec2::from_angle(t); add(Vec2::new(-u.y, u.x), f.2); if n == 1 { add(u, f.2) } } }
    for t in turns.iter().filter(|t| t.0 == n) { add(Vec2::new(1., 0.), t.1.2); add(Vec2::new(0., 1.), t.1.2) }
    let det = a * b2 - c2 * c2;
    let c = Point::new((q.x * b2 - q.y * c2) / det, (q.y * a - q.x * c2) / det);
    let mut all: Vec<Sym> = (1..n).map(|k| Sym::Turn(TAU * k as f64 / n as f64)).collect();
    if let Some(t) = axis { all.extend((0..n).map(|k| Sym::Flip(t + PI * k as f64 / n as f64))) }
    Some(Group { c, all, turns: n, axis })
}
/// Scarto medio fra due spezzate.
fn apart(a: &[Point], b: &Vec<Point>) -> f64 { (a.iter().map(|p| nearest(*p, std::iter::once(b)).0).sum::<f64>() / a.len() as f64).sqrt() }

// ---------- Regole ----------
/// Una linea ha direzione e distanza dall'origine; un arco ha centro e raggio.
struct Part { sort: Sort, at: usize, p: Vec<Point>, q: Vec<Point>, len: f64, w: f64, way: f64 }
impl Part { fn width(&self) -> usize { if self.sort == Sort::Line { 2 } else { 3 } } }
#[derive(Clone, Copy, Debug)]
enum Rule {
    Same(usize, usize, Sym),
    Angle(usize, f64),
    Parallel(usize, usize, f64),
    /// linea, arco, da che parte sta il centro
    Touch(usize, usize, f64),
    /// due archi, uno fuori dall'altro o uno dentro l'altro
    Outside(usize, usize),
    Within(usize, usize),
    Center(usize, usize),
    Radius(usize, usize),
    Level(usize, usize, usize),
    /// due lati paralleli sulla stessa retta
    Flush(usize, usize),
    /// due tratti dello stesso spessore
    Width(Band, Band),
}
/// Spessore del tratto fra due lati paralleli o fra due archi con lo stesso centro.
#[derive(Clone, Copy, Debug)]
struct Band { i: usize, j: usize, side: f64, line: bool }
struct Sketch { parts: Vec<Part>, v: Vec<f64>, rules: Vec<Rule>, base: Vec<f64>, size: f64, c: Point }
fn normal(a: f64) -> Vec2 { let (s, c) = a.sin_cos(); Vec2::new(-s, c) }
impl Sketch {
    fn refs(&self, r: &Rule) -> (usize, Option<usize>) {
        match *r { Rule::Angle(a, _) => (a, None), Rule::Width(a, _) => (a.i, None), Rule::Same(a, b, _) | Rule::Parallel(a, b, _) | Rule::Touch(a, b, _) | Rule::Outside(a, b) | Rule::Within(a, b) | Rule::Center(a, b) | Rule::Radius(a, b) | Rule::Flush(a, b) | Rule::Level(a, b, _) => (a, Some(b)) }
    }
    /// Tutti i pezzi di cui parla una regola.
    fn who(&self, r: &Rule) -> Vec<usize> { if let Rule::Width(a, b) = r { return vec![a.i, a.j, b.i, b.j] } let (a, b) = self.refs(r); std::iter::once(a).chain(b).collect() }
    fn band(b: &Band, x: &[f64], y: &[f64]) -> f64 { b.side * if b.line { (normal(y[0]) * y[1]).dot(normal(x[0])) - x[1] } else { x[2] - y[2] } }
    fn vars(&self, i: usize) -> std::ops::Range<usize> { let p = &self.parts[i]; p.at..p.at + p.width() }
    /// Di quanto una regola non è rispettata. `v`: i valori dei suoi pezzi, uno dopo l'altro.
    fn error(&self, r: &Rule, v: &[f64]) -> ([f64; 3], usize) {
        let k = self.parts[self.refs(r).0].width();
        let (x, y) = v.split_at(k);
        let gap = |x: &[f64], y: &[f64]| (x[0] - y[0]).hypot(x[1] - y[1]);
        match *r {
            Rule::Same(a, _, g) => {
                let p = &self.parts[a];
                if p.sort == Sort::Line {
                    let (n, m) = (normal(x[0]), normal(y[0]));
                    let f = |q: Point| { let q = q - n * (q.to_vec2().dot(n) - x[1]); act(g, self.c, q).to_vec2().dot(m) - y[1] };
                    ([f(p.p[0]), f(p.p[p.p.len() - 1]), 0.], 2)
                } else { let q = act(g, self.c, Point::new(x[0], x[1])); ([q.x - y[0], q.y - y[1], x[2] - y[2]], 3) }
            }
            Rule::Angle(_, t) => ([(x[0] - t) * self.size, 0., 0.], 1),
            Rule::Parallel(_, _, k) => ([(x[0] - y[0] - k) * self.size, 0., 0.], 1),
            Rule::Touch(_, _, s) => ([normal(x[0]).dot(Vec2::new(y[0], y[1])) - x[1] - s * y[2], 0., 0.], 1),
            Rule::Outside(..) => ([gap(x, y) - x[2] - y[2], 0., 0.], 1),
            Rule::Within(..) => ([gap(x, y) - (x[2] - y[2]).abs(), 0., 0.], 1),
            Rule::Center(..) => ([x[0] - y[0], x[1] - y[1], 0.], 2),
            Rule::Radius(..) => ([x[2] - y[2], 0., 0.], 1),
            Rule::Width(a, b) => { let (n, m) = (if a.line { 4 } else { 6 }, if b.line { 2 } else { 3 }); ([Self::band(&a, x, &v[k..n]) - Self::band(&b, &v[n..n + m], &v[n + m..]), 0., 0.], 1) }
            Rule::Flush(..) => ([(normal(y[0]) * y[1]).dot(normal(x[0])) - x[1], 0., 0.], 1),
            Rule::Level(_, _, k) => ([x[k] - y[k], 0., 0.], 1),
        }
    }
    /// Il disegno più vicino a quello di partenza che rispetta le regole (minimi quadrati, con le regole sempre più rigide).
    fn solve(&self, rules: &[Rule], exact: bool) -> Option<Vec<f64>> {
        let n = self.v.len();
        let mut v = self.v.clone();
        for step in 0..if exact { 34 } else { 25 } {
            let hard = if exact { 10. * 4f64.powi(step).min(1e4) } else { 10. * 4f64.powi(step).min(1e2) };
            let (mut a, mut b) = (vec![0.; n * n], vec![0.; n]);
            let mut add = |ix: &[usize], j: &[f64], e: f64| for (i, x) in ix.iter().zip(j) {
                b[*i] -= x * e;
                for (k, y) in ix.iter().zip(j) { a[i * n + k] += x * y }
            };
            for p in &self.parts {
                let o = p.at;
                for q in &p.q {
                    if p.sort == Sort::Line {
                        let (s, c) = v[o].sin_cos();
                        add(&[o, o + 1], &[(-c * q.x - s * q.y) * p.w, -p.w], (-s * q.x + c * q.y - v[o + 1]) * p.w);
                    } else {
                        let d = *q - Point::new(v[o], v[o + 1]);
                        let l = d.hypot().max(1e-12);
                        add(&[o, o + 1, o + 2], &[-d.x / l * p.w, -d.y / l * p.w, -p.w], (l - v[o + 2]) * p.w);
                    }
                }
            }
            for r in rules {
                let ix: Vec<usize> = self.who(r).into_iter().flat_map(|i| self.vars(i)).collect();
                let mut x: Vec<f64> = ix.iter().map(|i| v[*i]).collect();
                let (e, m) = self.error(r, &x);
                let mut jac = vec![[0.; 3]; ix.len()];
                for t in 0..ix.len() {
                    let (o, h) = (x[t], 1e-5 * (1. + x[t].abs()));
                    x[t] = o + h;
                    let p = self.error(r, &x).0;
                    x[t] = o - h;
                    let q = self.error(r, &x).0;
                    x[t] = o;
                    for s in 0..m { jac[t][s] = (p[s] - q[s]) / (2. * h) * hard }
                }
                for s in 0..m { add(&ix, &jac.iter().map(|j| j[s]).collect::<Vec<_>>(), e[s] * hard) }
            }
            let d = cholesky(&mut a, &b, n)?;
            v.iter_mut().zip(&d).for_each(|(v, d)| *v += d);
            if v.iter().any(|v| !v.is_finite()) { return None }
            if step > if exact { 12 } else { 9 } && d.iter().all(|d| d.abs() < 1e-10 * self.size) { break }
        }
        Some(v)
    }
    fn worst(&self, rules: &[Rule], v: &[f64]) -> f64 {
        rules.iter().map(|r| { let x: Vec<f64> = self.who(r).into_iter().flat_map(|i| v[self.vars(i)].to_vec()).collect(); let (e, m) = self.error(r, &x); e[..m].iter().fold(0f64, |a, e| a.max(e.abs())) }).fold(0., f64::max)
    }
    /// Quanto un pezzo si scosta dal disegno.
    fn off(&self, i: usize, v: &[f64]) -> f64 {
        let (p, x) = (&self.parts[i], &v[self.vars(i)]);
        let e: Vec<f64> = p.q.iter().map(|q| if p.sort == Sort::Line { normal(x[0]).dot(q.to_vec2()) - x[1] } else { (*q - Point::new(x[0], x[1])).hypot() - x[2] }).collect();
        (e.iter().map(|e| e * e).sum::<f64>() / e.len() as f64).sqrt().max(0.6 * e.iter().fold(0f64, |a, e| a.max(e.abs())))
    }
    /// Aggiunge delle regole se il disegno le sopporta.
    fn accept(&mut self, new: &[Rule], loose: f64) -> bool {
        let mut rules = self.rules.clone();
        rules.extend_from_slice(new);
        let Some(v) = self.solve(&rules, false) else { return false };
        let ok = self.worst(&rules, &v) < 1e-3 * self.size
            && (0..self.parts.len()).all(|i| self.off(i, &v) < (GIVE * self.size * loose).max(self.base[i] * 1.5 + 0.002 * self.size) && (self.parts[i].sort == Sort::Line || v[self.parts[i].at + 2] > 0.004 * self.size));
        if ok { (self.v, self.rules) = (v, rules) }
        ok
    }
    fn each(&mut self, mut new: Vec<(f64, Rule)>, loose: f64) -> Vec<Rule> {
        if new.is_empty() { return vec![] }
        let all: Vec<Rule> = new.iter().map(|n| n.1).collect();
        if self.accept(&all, loose) { return all }
        new.sort_by(|a, b| a.0.total_cmp(&b.0));
        new.into_iter().map(|n| n.1).filter(|r| self.accept(&[*r], loose)).collect()
    }
    fn angle(&self, i: usize) -> f64 { self.v[self.parts[i].at] }
    fn ring(&self, i: usize) -> (Point, f64) { let a = self.parts[i].at; (Point::new(self.v[a], self.v[a + 1]), self.v[a + 2]) }
    /// Direzione di marcia di un pezzo vicino a un punto.
    fn heading(&self, i: usize, q: Point) -> Vec2 {
        if self.parts[i].sort == Sort::Line { return Vec2::from_angle(self.angle(i)) }
        let d = q - self.ring(i).0;
        Vec2::new(-d.y, d.x) * self.parts[i].way / d.hypot().max(1e-12)
    }
    /// Dove si incontrano due pezzi vicini.
    fn joint(&self, i: usize, j: usize, touch: bool) -> Point {
        let m = self.parts[i].p[self.parts[i].p.len() - 1].midpoint(self.parts[j].p[0]);
        let near = |a: Point, b: Point| if (a - m).hypot2() < (b - m).hypot2() { a } else { b };
        let q = match (self.parts[i].sort, self.parts[j].sort) {
            (Sort::Line, Sort::Line) => {
                let (a, b) = (normal(self.angle(i)), normal(self.angle(j)));
                let (d, e, det) = (self.v[self.parts[i].at + 1], self.v[self.parts[j].at + 1], a.cross(b));
                if det.abs() < 0.02 { m } else { Point::new((d * b.y - e * a.y) / det, (a.x * e - b.x * d) / det) }
            }
            (Sort::Line, _) | (_, Sort::Line) => {
                let (l, k) = if self.parts[i].sort == Sort::Line { (i, j) } else { (j, i) };
                let (n, d, (c, r)) = (normal(self.angle(l)), self.v[self.parts[l].at + 1], self.ring(k));
                let e = c.to_vec2().dot(n) - d;
                let (f, h) = (c - n * e, r * r - e * e);
                if touch || h <= 0. { f } else { let u = Vec2::new(n.y, -n.x) * h.sqrt(); near(f + u, f - u) }
            }
            _ => {
                let ((a, r), (b, s)) = (self.ring(i), self.ring(j));
                let d = (b - a).hypot();
                if d < 1e-9 * self.size { return m }
                let (u, k) = ((b - a) / d, (d * d + r * r - s * s) / 2. / d);
                let h = r * r - k * k;
                if touch || h <= 0. { a + u * r.copysign(k) } else { let n = Vec2::new(-u.y, u.x) * h.sqrt(); near(a + u * k + n, a + u * k - n) }
            }
        };
        if (q - m).hypot() < if touch { 0.25 } else { 0.1 } * self.size { q } else { m }
    }
}
fn cholesky(a: &mut [f64], b: &[f64], n: usize) -> Option<Vec<f64>> {
    for i in 0..n { a[i * n + i] += 1e-9 }
    for j in 0..n {
        for i in j..n {
            let mut s = a[i * n + j];
            for k in 0..j { s -= a[i * n + k] * a[j * n + k] }
            if i == j { if !(s > 0.) { return None } a[j * n + j] = s.sqrt() } else { a[i * n + j] = s / a[j * n + j] }
        }
    }
    let mut x = b.to_vec();
    for i in 0..n { for k in 0..i { x[i] -= a[i * n + k] * x[k] } x[i] /= a[i * n + i] }
    for i in (0..n).rev() { for k in i + 1..n { x[i] -= a[k * n + i] * x[k] } x[i] /= a[i * n + i] }
    Some(x)
}
/// Nodi di un arco da `a` a `b`: il primo e l'ultimo hanno una maniglia sola.
fn arc(c: Point, r: f64, a: Point, sweep: f64) -> Vec<PNode> {
    let n = ((sweep.abs() / FRAC_PI_2 - 1e-6).ceil() as usize).max(1);
    let (t, s) = (sweep / n as f64, (a - c).angle());
    let k = 4. / 3. * (t / 4.).tan() * r;
    (0..=n).map(|i| {
        let u = Vec2::from_angle(s + t * i as f64);
        let (p, d) = (c + u * r, Vec2::new(-u.y, u.x) * k);
        PNode { p, hin: if i > 0 { p - d } else { p }, hout: if i < n { p + d } else { p }, smooth: i > 0 && i < n }
    }).collect()
}

/// Già fatto di lati dritti e di archi di cerchio esatti: qualcuno l'ha costruito, o è già passato di qui.
fn built(s: &SubPath, size: f64) -> bool {
    let mut arcs = 0;
    let all = (0..s.nodes.len()).all(|i| {
        let c = geom::seg(s, i);
        if (c.p1 - c.p0).hypot() < 1e-9 * size && (c.p3 - c.p2).hypot() < 1e-9 * size { return true }
        let p: Vec<Point> = (0..=16).map(|t| c.eval(t as f64 / 16.)).collect();
        // un arco disegnato bene con una curva sola sbaglia di tre decimillesimi del raggio
        let ok = fit_ring(&p).is_some_and(|(o, r)| p.iter().all(|q| ((*q - o).hypot() - r).abs() < 4e-4 * r));
        arcs += ok as usize;
        ok
    });
    all && arcs > 0
}
// ---------- Spessori ----------
/// Cosa c'è di fronte a un punto del bordo, attraversando il colore.
#[derive(Clone, Copy)]
struct Face { t: f64, part: usize, inward: Vec2 }
fn faces(parts: &[Vec<Point>], size: f64) -> Vec<Vec<Option<Face>>> {
    let segs: Vec<(Point, Point, usize)> = parts.iter().enumerate().flat_map(|(k, p)| p.windows(2).map(move |w| (w[0], w[1], k))).collect();
    parts.iter().map(|p| (0..p.len()).map(|i| {
        let u = p[(i + 2).min(p.len() - 1)] - p[i.saturating_sub(2)];
        let l = u.hypot();
        if l < 1e-9 * size { return None }
        let n = Vec2::new(-u.y, u.x) / l;
        // da che parte è il colore: il raggio esce un numero dispari di volte
        for n in [n, -n] {
            let o = p[i] + n * 1e-4 * size;
            let (mut count, mut best) = (0, None::<(f64, usize, f64)>);
            for (a, b, k) in &segs {
                let (x, y) = (n.cross(*a - o), n.cross(*b - o));
                if (x > 0.) == (y > 0.) { continue }
                let t = (a.lerp(*b, x / (x - y)) - o).dot(n);
                if t <= 0. { continue }
                count += 1;
                if best.is_none_or(|b| t < b.0) { let d = *b - *a; best = Some((t, *k, d.cross(n).abs() / d.hypot().max(1e-12))) }
            }
            if count % 2 == 1 { return best.filter(|b| b.2 > 0.9 && b.0 < 0.3 * size && b.0 > 0.01 * size).map(|b| Face { t: b.0, part: b.1, inward: n }) }
        }
        None
    }).collect()).collect()
}
/// Gli spessori che tornano più spesso nel disegno.
fn heights(f: &[Vec<Option<Face>>]) -> Vec<f64> {
    let mut v: Vec<f64> = f.iter().flatten().flatten().map(|f| f.t).collect();
    v.sort_by(f64::total_cmp);
    let (least, mut out) = ((v.len() / 25).max(8), vec![]);
    while v.len() >= least {
        let (mut best, mut j) = ((0, 0), 0);
        for i in 0..v.len() { while j < v.len() && v[j] < v[i] * 1.25 { j += 1 } if j - i > best.1 - best.0 { best = (i, j) } }
        if best.1 - best.0 < least { break }
        let w = v[(best.0 + best.1) / 2];
        out.push(w);
        v.retain(|t| !(w / 1.3..w * 1.3).contains(t));
    }
    out
}
fn near(t: f64, w: f64) -> bool { (w / 1.2..w * 1.2).contains(&t) }
/// Un arco che alla fine corre accanto a un lato dritto, sempre alla stessa distanza, lì è dritto anche lui.
fn straighten(x: &[Point], h: f64, v: &mut Vec<Piece>, f: &[Vec<Option<Face>>], first: usize, all: &[(Sort, Vec<Point>)], ws: &[f64], size: f64) {
    let mut out = vec![];
    for (n, (sort, i, l)) in v.iter().copied().enumerate() {
        if sort != Sort::Arc { out.push((sort, i, l)); continue }
        let f = &f[first + n];
        let at = |back: bool, k: usize| f[if back { l - k } else { k }];
        let run = |back: bool| -> usize {
            let mut best = 0;
            // se il tratto accanto è già dritto, e nella stessa direzione, basta quello
            let m = v.len();
            let (s, j, z) = v[if back { n + 1 } else { n + m - 1 } % m];
            let e = if back { (i + l - (l / 8).max(2), i + l) } else { (i, i + (l / 8).max(2)) };
            let side = |a: usize, b: usize| x[b % x.len()] - x[a % x.len()];
            let (p, q) = (side(j, j + z), side(e.0, e.1));
            if s == Sort::Line && p.cross(q).atan2(p.dot(q)).abs() < 0.35 { return 0 }
            for w in ws {
                let Some(line) = (0..=l / 3).find_map(|k| at(back, k).filter(|f| near(f.t, *w) && all[f.part].0 == Sort::Line)).map(|f| f.part) else { continue };
                let (mut good, mut top) = (0usize, 0);
                for k in 0..=l * 3 / 5 { if at(back, k).is_some_and(|f| f.part == line && near(f.t, *w)) { good += 1; if good * 4 >= (k + 1) * 3 { top = k } } }
                if (top as f64 * h) < 0.035 * size || top <= best { continue }
                let p: Vec<Point> = (0..=top).map(|k| x[(i + if back { l - k } else { k }) % x.len()]).collect();
                let ((m, u), (_, d)) = (fit_line(&p), fit_line(&all[line].1));
                if u.cross(d).abs() < 0.26 && p.iter().all(|q| (*q - m).cross(u).abs() < 1.3 * GIVE * size) { best = top }
            }
            best
        };
        let (a, mut b) = (run(false), run(true));
        // deve restare un arco vero
        if a + b + 6 > l { b = 0 }
        if a > 0 { out.push((Sort::Line, i, a)) }
        out.push((Sort::Arc, (i + a) % x.len(), l - a - b));
        if b > 0 { out.push((Sort::Line, (i + l - b) % x.len(), b)) }
    }
    *v = out;
}
impl Sketch {
    /// Le coppie di bordi che in teoria hanno la stessa distanza la ottengono davvero.
    fn even(&mut self) {
        let f = faces(&self.parts.iter().map(|p| p.p.clone()).collect::<Vec<_>>(), self.size);
        for w in heights(&f) {
            let mut found: Vec<(f64, usize, usize, f64)> = vec![];
            for (i, v) in f.iter().enumerate() {
                let step = self.parts[i].len / v.len().max(1) as f64;
                let mut seen: Vec<usize> = v.iter().flatten().map(|f| f.part).collect();
                seen.sort(); seen.dedup();
                for j in seen {
                    if i == j || (self.parts[i].sort == Sort::Line) != (self.parts[j].sort == Sort::Line) { continue }
                    let all: Vec<Face> = v.iter().flatten().filter(|f| f.part == j).copied().collect();
                    let good = all.iter().filter(|f| near(f.t, w)).count();
                    let mut ts: Vec<f64> = all.iter().map(|f| f.t).collect();
                    ts.sort_by(f64::total_cmp);
                    let mid = ts[ts.len() / 2];
                    let len = good as f64 * step;
                    if good * 10 < all.len() * 7 || len < 0.4 * w || len < 0.03 * self.size { continue }
                    // fra due archi: quello fuori ha il colore verso il centro
                    let mut key = (i, j);
                    if self.parts[i].sort != Sort::Line {
                        let k = v.iter().position(|f| f.is_some_and(|f| f.part == j)).unwrap();
                        let out = (self.ring(i).0 - self.parts[i].p[k]).dot(all[0].inward) > 0.;
                        if !out { key = (j, i) }
                        let (o, n) = (self.ring(key.0), self.ring(key.1));
                        if o.1 < n.1 * 0.9 || (o.0 - n.0).hypot() > 1.2 * w { continue }
                    } else if i < j { key = (j, i) }
                    if let Some(b) = found.iter_mut().find(|b| (b.1, b.2) == key) { if len > b.0 { (b.0, b.3) = (len, mid) } } else { found.push((len, key.0, key.1, mid)) }
                }
            }
            found.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut first: Option<(Band, f64)> = None;
            for (_, i, j, mid) in found {
                let line = self.parts[i].sort == Sort::Line;
                let mut b = Band { i, j, side: 1., line };
                let mut r = vec![];
                if line {
                    let d = self.angle(i) - self.angle(j);
                    let k = (d / PI).round() * PI;
                    if (d - k).abs() > if self.parts[i].len.min(self.parts[j].len) < 0.1 * self.size { 0.2 } else { TILT } { continue }
                    r.push(Rule::Parallel(i, j, k));
                    let v = |k: usize| self.v[self.vars(k)].to_vec();
                    b.side = Self::band(&b, &v(i), &v(j)).signum();
                } else { r.push(Rule::Center(i, j)) }
                // prima in ordine, poi dello stesso spessore
                let ok = self.accept(&r, LOOSE);
                if let Some((a, m)) = first { if (m - mid).abs() < ALIKE * m.max(mid) { self.accept(&[Rule::Width(a, b)], LOOSE); } }
                if ok && first.is_none() { first = Some((b, mid)) }
            }
        }
        // archi interrotti da un'altra parte del disegno: se stanno sullo stesso cerchio, è uno solo
        let arcs: Vec<usize> = (0..self.parts.len()).filter(|i| self.parts[*i].sort == Sort::Arc).collect();
        for (n, i) in arcs.iter().enumerate() { for j in &arcs[..n] {
            let (a, b) = (&self.parts[*i], &self.parts[*j]);
            let (p, q) = (a.p[0], b.p[b.p.len() - 1]);
            let (r, s) = (b.p[0], a.p[a.p.len() - 1]);
            if (p - q).hypot().min((r - s).hypot()) > 0.12 * self.size || a.way != b.way { continue }
            let Some((c, r)) = fit_ring(&a.p.iter().chain(&b.p).copied().collect::<Vec<_>>()) else { continue };
            if a.p.iter().chain(&b.p).any(|p| ((*p - c).hypot() - r).abs() > 1.6 * GIVE * self.size) { continue }
            self.accept(&[Rule::Center(*i, *j), Rule::Radius(*i, *j)], LOOSE);
        } }
        // lati interrotti da un'altra parte del disegno: uno continua l'altro
        let lines: Vec<usize> = (0..self.parts.len()).filter(|i| self.parts[*i].sort == Sort::Line).collect();
        for (n, i) in lines.iter().enumerate() { for j in &lines[..n] {
            let (a, b) = (fit_line(&self.parts[*i].p), fit_line(&self.parts[*j].p));
            let u = b.0 - a.0;
            let l = u.hypot();
            if l > 0.35 * self.size || l < 1e-9 || a.1.cross(b.1).abs() > TILT || a.1.cross(u / l).abs() > 0.12 || b.1.cross(u / l).abs() > 0.12 { continue }
            let k = ((self.angle(*i) - self.angle(*j)) / PI).round() * PI;
            self.accept(&[Rule::Parallel(*i, *j, k), Rule::Flush(*i, *j)], LOOSE);
        } }
    }
}
/// Ricostruisce i contorni chiusi, tutti insieme: le simmetrie e i centri comuni valgono per il disegno intero.
/// `None` per quelli che restano come sono.
pub fn standard(subs: &[SubPath]) -> Option<Done> {
    if clean(subs) { return None }
    let wrong = std::cell::Cell::new(false);
    let r = build(subs, true, &wrong);
    if wrong.get() { build(subs, false, &wrong) } else { r }
}
/// Già standardizzato: quasi tutte le curve sono archi esatti e quasi tutti i lati hanno una direzione esatta, o un parallelo.
/// A mano non succede, nemmeno per caso.
fn clean(subs: &[SubPath]) -> bool {
    let (mut sides, mut arcs, mut curves) = (vec![], 0, 0);
    for s in subs.iter().filter(|s| s.closed && s.nodes.len() > 1) {
        for k in 0..s.nodes.len() {
            let c = geom::seg(s, k);
            let (d, l) = (c.p3 - c.p0, (c.p3 - c.p0).hypot());
            if l < 1e-9 { continue }
            if (c.p1 - c.p0).hypot() < 1e-6 * l && (c.p3 - c.p2).hypot() < 1e-6 * l { sides.push(d.angle().rem_euclid(PI)); continue }
            let p: Vec<Point> = (0..=16).map(|t| c.eval(t as f64 / 16.)).collect();
            curves += 1;
            arcs += fit_ring(&p).is_some_and(|(o, r)| p.iter().all(|q| ((*q - o).hypot() - r).abs() < 4e-4 * r)) as usize;
        }
    }
    let same = |a: f64, b: f64, step: f64| { let d = (a - b).rem_euclid(step); d.min(step - d) < 1e-5 };
    let exact = (0..sides.len()).filter(|i| same(sides[*i], 0., PI / 12.) || (0..sides.len()).any(|j| j != *i && same(sides[*i], sides[j], PI))).count();
    arcs > 0 && arcs * 4 >= curves * 3 && exact * 2 >= sides.len()
}
/// `split`: gli archi possono diventare dritti alla fine. `wrong`: uno di quei tratti è venuto al contrario.
fn build(subs: &[SubPath], split: bool, wrong: &std::cell::Cell<bool>) -> Option<Done> {
    let used: Vec<usize> = (0..subs.len()).filter(|i| subs[*i].closed && subs[*i].nodes.len() > 1 && subs[*i].nodes.len() < 400).collect();
    if used.is_empty() || used.len() > 60 { return None }
    let b = used.iter().map(|i| subs[*i].bez().bounding_box()).reduce(|a, b| a.union(b))?;
    let size = b.width().max(b.height());
    if !(size > 1e-6 && size.is_finite()) { return None }
    let mut xs: Vec<(Vec<Point>, f64)> = vec![];
    let (mut keep, mut dense, mut scale) = (vec![], vec![], vec![]);
    for i in used {
        let s = &subs[i];
        let mut p: Vec<Point> = (0..s.nodes.len()).flat_map(|k| { let c = geom::seg(s, k); (0..60).map(move |t| c.eval(t as f64 / 60.)) }).collect();
        p.dedup_by(|a, b| (*a - *b).hypot() < size * 1e-7);
        let len: f64 = (0..p.len()).map(|k| (p[(k + 1) % p.len()] - p[k]).hypot()).sum();
        // un segno più piccolo di così non ha una costruzione da ritrovare
        if p.len() < 3 || len < 0.05 * size { continue }
        // in un dettaglio piccolo anche la mano sbaglia di meno
        let z = size * (p.iter().map(|q| (*q - mean(&p)).hypot()).fold(0., f64::max) * 2. / size * SMALL.0).clamp(SMALL.1, 1.);
        scale.push(z);
        let n = ((len / (0.01 * z)) as usize).clamp(36, 420);
        let (x, h) = walk(&p, p[0], n);
        let m = x.len();
        let y = untie(x);
        xs.push(if y.len() < m { walk(&y, y[0], n) } else { (y, h) });
        dense.push(p);
        keep.push(i);
    }
    if xs.is_empty() || xs.iter().map(|x| x.0.len()).sum::<usize>() > 6000 { return None }
    let drawn: Vec<Vec<Point>> = xs.iter().map(|x| x.0.clone()).collect();
    let group = symmetry(&drawn, size);
    // per ogni contorno: da quale nasce e con quale simmetria
    let mut from: Vec<(usize, Option<Sym>)> = (0..xs.len()).map(|i| (i, None)).collect();
    let mut own: Vec<(usize, Option<f64>)> = vec![(1, None); xs.len()];
    if let Some(g) = &group {
        for (x, _) in &mut xs {
            for p in x.iter_mut() {
                let s = g.all.iter().fold(p.to_vec2(), |s, g2| s + act(*g2, g.c, nearest(act(back(*g2), g.c, *p), drawn.iter()).1).to_vec2());
                *p = (s / (g.all.len() + 1) as f64).to_point();
            }
        }
        let mut seen = vec![false; xs.len()];
        for i in 0..xs.len() {
            if seen[i] { continue }
            seen[i] = true;
            let image = |g2: Sym| xs[i].0.iter().map(|p| act(g2, g.c, *p)).collect::<Vec<_>>();
            for g2 in &g.all { if apart(&image(*g2), &xs[i].0) < 0.012 * size { match g2 { Sym::Turn(_) => own[i].0 += 1, Sym::Flip(a) => own[i].1 = own[i].1.or(Some(*a)) } } }
            for g2 in &g.all { for j in 0..xs.len() { if !seen[j] && apart(&image(*g2), &xs[j].0) < 0.02 * size { seen[j] = true; from[j] = (i, Some(*g2)) } } }
        }
    }
    let k = if group.is_some() { 0.7 } else { 1. };
    let mut cut: Vec<Option<(Vec<Point>, f64, Vec<Piece>)>> = vec![None; xs.len()];
    for i in 0..xs.len() {
        if from[i].1.is_some() { continue }
        let (mut x, mut h) = xs[i].clone();
        let (turns, mut axis) = own[i];
        if let Some(g) = group.as_ref().filter(|_| turns > 1 || axis.is_some()) {
            let q = if axis.is_some() { 2 * turns } else { turns };
            let n = (((x.len() as f64 / q as f64).round() as usize) * q).max(q * 6);
            let mut p0 = x[0];
            if let Some(a) = axis {
                let e: Vec<f64> = x.iter().map(|p| normal(a).dot(*p - g.c)).collect();
                match (0..x.len()).find(|i| { let j = (i + x.len() - 1) % x.len(); e[*i] * e[j] <= 0. && e[*i] != e[j] }) {
                    Some(i) => { let j = (i + x.len() - 1) % x.len(); p0 = x[j].lerp(x[i], e[j] / (e[j] - e[i])) }
                    None => axis = None,
                }
            }
            (x, h) = walk(&x, p0, n);
            // corrispondenze esatte fra i campioni: la divisione in pezzi sarà simmetrica
            let turned = |k: usize, way: bool| -> Vec<Point> { (0..n).map(|i| act(Sym::Turn(-TAU * k as f64 / turns as f64), g.c, x[(i + if way { k * (n / turns) } else { n - k * (n / turns) }) % n])).collect() };
            let gap = |v: &[Point]| v.iter().zip(&x).map(|(a, b)| (*a - *b).hypot()).sum::<f64>();
            let mut s: Vec<Vec2> = x.iter().map(|p| p.to_vec2()).collect();
            for k in 1..turns { let (a, b) = (turned(k, true), turned(k, false)); for (s, p) in s.iter_mut().zip(if gap(&a) < gap(&b) { a } else { b }) { *s += p.to_vec2() } }
            let mut y: Vec<Point> = s.into_iter().map(|s| (s / turns as f64).to_point()).collect();
            if let Some(a) = axis { let z = y.clone(); for i in 0..n { y[i] = z[i].midpoint(act(Sym::Flip(a), g.c, z[(n - i) % n])) } }
            x = y;
        }
        let v = if round(&x, size) { vec![(Sort::Ring, 0, x.len())] } else {
            let hint = hints(&x, &subs[keep[i]], size);
            // anche gli indizi sono simmetrici: vale il primo spicchio
            let hint: Vec<Hint> = if turns > 1 || axis.is_some() { let p = x.len() / turns; (0..x.len()).map(|k| { let k = k % p; hint[if axis.is_some() && 2 * k > p { p - k } else { k }] }).collect() } else { hint };
            let size = scale[i];
            let c = Costs::new(&x, h, size, (SLIP.0 * size * k, SLIP.1 * k), &hint);
            let mut v = merge(&x, h, pieces(&x, &c, turns, axis.is_some()), size, &hint);
            for (sort, i, l) in &mut v {
                let p: Vec<Point> = (0..=*l).map(|k| x[(*i + k) % x.len()]).collect();
                if *sort == Sort::Arc && ((0..=*l).any(|k| hint[(*i + k) % x.len()].side > 0.75 * *l as f64 * h) || fit_ring(&p).is_none_or(|(_, r)| flat_arc(*l as f64 * h, r, size, (0..*l).filter(|k| hint[(*i + k) % x.len()].bow).count() as f64 > 0.7 * *l as f64))) { *sort = Sort::Line }
            }
            v
        };
        cut[i] = Some((x, h, v));
    }
    if split && group.is_none() {
        let all: Vec<(Sort, Vec<Point>)> = cut.iter().flatten().flat_map(|(x, _, v)| v.iter().map(|(s, i, l)| (*s, (0..=*l).map(|k| x[(i + k) % x.len()]).collect::<Vec<_>>())).collect::<Vec<_>>()).collect();
        let f = faces(&all.iter().map(|a| a.1.clone()).collect::<Vec<_>>(), size);
        let ws = heights(&f);
        let mut first = 0;
        for (x, h, v) in cut.iter_mut().flatten() { let n = v.len(); straighten(x, *h, v, &f, first, &all, &ws, size); first += n }
    }
    let c = group.as_ref().map_or(Point::ZERO, |g| g.c);
    let mut s = Sketch { parts: vec![], v: vec![], rules: vec![], base: vec![], size, c };
    let mut lists: Vec<Vec<usize>> = vec![];
    for (src, g) in &from {
        let (x, h, v) = cut[*src].as_ref()?;
        let x: Vec<Point> = x.iter().map(|p| g.map_or(*p, |g| act(g, c, *p))).collect();
        let start = s.parts.len();
        for (sort, i, l) in v {
            let p: Vec<Point> = (0..=*l).map(|k| x[(i + k) % x.len()]).collect();
            let q = if *l < 5 { &p[..] } else { &p[1..p.len() - 1] };
            let at = s.v.len();
            let mut way = 1.;
            if *sort == Sort::Line { let (m, u) = fit_line(q); s.v.extend([u.angle(), normal(u.angle()).dot(m.to_vec2())]) } else {
                let (m, r) = fit_ring(q)?;
                s.v.extend([m.x, m.y, r]);
                if *sort == Sort::Arc && (p[0] - m).cross(p[p.len() / 2] - m) < 0. { way = -1. }
            }
            let n = q.len().min(14);
            let q: Vec<Point> = (0..n).map(|k| q[if n > 1 { (k as f64 * (q.len() - 1) as f64 / (n - 1) as f64).round() as usize } else { 0 }]).collect();
            let len = *l as f64 * h;
            s.parts.push(Part { sort: *sort, at, w: (len / (q.len() as f64 * DRIFT * size)).sqrt() / (SLIP.0 * size), p, q, len, way });
        }
        lists.push((start..s.parts.len()).collect());
    }
    if s.parts.len() > 160 { return None }
    s.base = (0..s.parts.len()).map(|i| s.off(i, &s.v)).collect();
    let joints: Vec<(usize, usize)> = lists.iter().filter(|l| l.len() > 1).flat_map(|l| (0..l.len()).map(|k| (l[k], l[(k + 1) % l.len()])).collect::<Vec<_>>()).collect();
    // 1. la simmetria vale sempre
    if let Some(g) = &group {
        let mut v = vec![];
        for g2 in (g.turns > 1).then(|| Sym::Turn(TAU / g.turns as f64)).into_iter().chain(g.axis.map(Sym::Flip)) {
            for (i, p) in s.parts.iter().enumerate() {
                let m: Vec<Point> = p.p.iter().map(|q| act(g2, c, *q)).collect();
                let far = |j: usize| {
                    let q = &s.parts[j];
                    if p.sort == Sort::Ring { let ((a, r), (b, t)) = (s.ring(i), s.ring(j)); return (act(g2, c, a) - b).hypot() + (r - t).abs() }
                    let (a, b, e, f) = (m[0], m[m.len() - 1], q.p[0], q.p[q.p.len() - 1]);
                    (m[m.len() / 2] - q.p[q.p.len() / 2]).hypot() + ((a - e).hypot() + (b - f).hypot()).min((a - f).hypot() + (b - e).hypot())
                };
                let j = (0..s.parts.len()).filter(|j| s.parts[*j].sort == p.sort).min_by(|a, b| far(*a).total_cmp(&far(*b)));
                if let Some(j) = j.filter(|j| far(*j) < 0.03 * size) { v.push(Rule::Same(i, j, g2)) }
            }
        }
        if !v.is_empty() { s.accept(&v, 9.); }
    }
    // 2. orizzontali e verticali
    let lines: Vec<usize> = (0..s.parts.len()).filter(|i| s.parts[*i].sort == Sort::Line).collect();
    let snap = |a: f64, step: f64| { let k = (a.to_degrees() / step).round() * step; ((a.to_degrees() - k).abs(), k.to_radians()) };
    let v = lines.iter().map(|i| { let (e, k) = snap(s.angle(*i), 90.); (e, Rule::Angle(*i, k), s.parts[*i].len) }).filter(|r| r.0 < (AXIS * size / r.2).to_degrees().clamp(4., 16.)).map(|r| (r.0, r.1)).collect();
    let mut fixed: Vec<usize> = s.each(v, 1.).iter().map(|r| s.refs(r).0).collect();
    // 3. curve e lati che si toccano senza spigolo
    let mut v = vec![];
    for (i, j) in &joints {
        let (a, b) = (&s.parts[*i], &s.parts[*j]);
        let q = a.p[a.p.len() - 1];
        let (x, y) = (s.heading(*i, q), s.heading(*j, q));
        let bend = x.cross(y).atan2(x.dot(y)).abs().to_degrees();
        let r = match (a.sort, b.sort) {
            (Sort::Line, Sort::Line) => continue,
            (Sort::Line, _) => Rule::Touch(*i, *j, b.way),
            (_, Sort::Line) => Rule::Touch(*j, *i, a.way),
            _ if a.way == b.way => Rule::Within(*i, *j),
            _ => Rule::Outside(*i, *j),
        };
        if bend < 38. { v.push((bend, r)) }
    }
    let mut smooth: Vec<(usize, usize)> = s.each(v, 1.).iter().filter_map(|r| { let (a, b) = s.refs(r); b.map(|b| (a, b)) }).collect();
    s.even();
    // 4. angoli noti e lati paralleli
    for i in &lines {
        if fixed.contains(i) { continue }
        for (step, lim) in [(45., 3.), (30., 3.), (15., 1.5)] {
            let (e, k) = snap(s.angle(*i), step);
            if e < lim && s.accept(&[Rule::Angle(*i, k)], 1.) { fixed.push(*i); break }
        }
    }
    for (n, i) in lines.iter().enumerate() { for j in &lines[..n] {
        if fixed.contains(i) && fixed.contains(j) { continue }
        let d = s.angle(*i) - s.angle(*j);
        let (e, k) = snap(d, 180.);
        if e < 3. && e > 1e-6 { s.accept(&[Rule::Parallel(*i, *j, k)], 1.); }
    } }
    // lati allineati fra loro, come le basi delle gambe di una lettera
    for (n, i) in lines.iter().enumerate() { for j in &lines[..n] {
        if snap(s.angle(*i) - s.angle(*j), 180.).0 > 1e-3 { continue }
        let (a, b) = (s.v[s.parts[*i].at + 1], (normal(s.angle(*j)) * s.v[s.parts[*j].at + 1]).dot(normal(s.angle(*i))));
        if (a - b).abs() > 1e-6 * size && (a - b).abs() < 0.015 * size { s.accept(&[Rule::Flush(*i, *j)], 1.); }
    } }
    // 5. centri, raggi e altezze in comune
    let arcs: Vec<usize> = (0..s.parts.len()).filter(|i| s.parts[*i].sort != Sort::Line).collect();
    let pairs: Vec<(usize, usize)> = arcs.iter().enumerate().flat_map(|(n, i)| arcs[..n].iter().map(|j| (*i, *j)).collect::<Vec<_>>()).collect();
    let sweep = |s: &Sketch, i: usize, j: usize| (s.parts[i].len / s.ring(i).1).min(s.parts[j].len / s.ring(j).1);
    for (i, j) in &pairs {
        let d = (s.ring(*i).0 - s.ring(*j).0).hypot();
        if d > 1e-6 * size && d < 0.02 * size * if sweep(&s, *i, *j) > 2. { 1. } else { 0.5 } { s.accept(&[Rule::Center(*i, *j)], 1.); }
    }
    for (i, j) in &pairs {
        let (a, b) = (s.ring(*i).1, s.ring(*j).1);
        let k = (a - b).abs() / a.max(b);
        if k > 1e-7 && k < if a.max(b) < 0.12 * size { 0.4 } else { 0.18 } { s.accept(&[Rule::Radius(*i, *j)], 1.); }
    }
    // spessore del tratto: le coppie di lati e di archi con dentro il colore
    let ink = |p: Point| drawn.iter().flat_map(|x| (0..x.len()).map(move |i| (x[i], x[(i + 1) % x.len()]))).filter(|(a, b)| (a.y > p.y) != (b.y > p.y) && p.x < a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y)).count() % 2 == 1;
    let mut bands: Vec<(f64, Band)> = vec![];
    for (n, i) in lines.iter().enumerate() { for j in &lines[..n] {
        if snap(s.angle(*i) - s.angle(*j), 180.).0 > 1e-3 { continue }
        let (u, m) = (Vec2::from_angle(s.angle(*i)), normal(s.angle(*i)));
        let (a, b) = (s.v[s.parts[*i].at + 1], (normal(s.angle(*j)) * s.v[s.parts[*j].at + 1]).dot(m));
        let run = |k: usize| { let p = &s.parts[k].p; let (a, b) = (p[0].to_vec2().dot(u), p[p.len() - 1].to_vec2().dot(u)); (a.min(b), a.max(b)) };
        let ((c, d), (e, f)) = (run(*i), run(*j));
        let (lo, hi) = (c.max(e), d.min(f));
        if hi - lo < 0.4 * (d - c).min(f - e) || !(0.02 * size..0.3 * size).contains(&(a - b).abs()) { continue }
        if [0.2, 0.5, 0.8].iter().all(|t| [0.2, 0.5, 0.8].iter().all(|w| ink((u * (lo + (hi - lo) * t) + m * (a + (b - a) * w)).to_point()))) { bands.push(((a - b).abs(), Band { i: *i, j: *j, side: (b - a).signum(), line: true })) }
    } }
    for (i, j) in &pairs {
        let ((a, r), (b, t)) = (s.ring(*i), s.ring(*j));
        if (a - b).hypot() > 1e-6 * size || !(0.02 * size..0.3 * size).contains(&(r - t).abs()) { continue }
        let k = if s.parts[*i].len / r < s.parts[*j].len / t { *i } else { *j };
        let p = &s.parts[k].p;
        if [0.2, 0.5, 0.8].iter().all(|f| { let d = p[((p.len() - 1) as f64 * f) as usize] - a; ink(a + d / d.hypot() * (r + t) / 2.) }) { bands.push(((r - t).abs(), Band { i: *i, j: *j, side: (r - t).signum(), line: false })) }
    }
    bands.sort_by(|a, b| a.0.total_cmp(&b.0));
    for w in bands.windows(2) {
        let d = (w[1].0 - w[0].0) / w[1].0;
        if d > 1e-7 && d < EVEN { s.accept(&[Rule::Width(w[0].1, w[1].1)], 1.); }
    }
    for k in 0..2 { for (i, j) in &pairs {
        let d = (s.v[s.parts[*i].at + k] - s.v[s.parts[*j].at + k]).abs();
        if d > 1e-6 * size && d < 0.015 * size && sweep(&s, *i, *j) > 1.4 { s.accept(&[Rule::Level(*i, *j, k)], 1.); }
    } }
    // 6. curve vicine che non arrivano a incrociarsi: si toccano
    let touching = |smooth: &Vec<(usize, usize)>, i: usize, j: usize| smooth.contains(&(i, j)) || smooth.contains(&(j, i));
    let mut v = vec![];
    for (i, j) in &joints {
        let (i, j) = (*i, *j);
        if touching(&smooth, i, j) { continue }
        match (s.parts[i].sort, s.parts[j].sort) {
            (Sort::Line, Sort::Line) => {}
            (Sort::Line, _) | (_, Sort::Line) => {
                let (l, k) = if s.parts[i].sort == Sort::Line { (i, j) } else { (j, i) };
                let (c, r) = s.ring(k);
                let e = normal(s.angle(l)).dot(c.to_vec2()) - s.v[s.parts[l].at + 1];
                if e.abs() > r * (1. - 1e-9) { v.push((e.abs() - r, Rule::Touch(l, k, e.signum()))) }
            }
            _ => {
                let ((a, r), (b, t)) = (s.ring(i), s.ring(j));
                let d = (a - b).hypot();
                if d > (r + t) * (1. - 1e-9) { v.push((d - r - t, Rule::Outside(i, j))) } else if d < (r - t).abs() * (1. + 1e-9) { v.push(((r - t).abs() - d, Rule::Within(i, j))) }
            }
        }
    }
    smooth.extend(s.each(v, 2.).iter().filter_map(|r| { let (a, b) = s.refs(r); b.map(|b| (a, b)) }));
    if let Some(v) = s.solve(&s.rules, true).filter(|v| s.worst(&s.rules, v) < 1e-6 * size) { s.v = v }

    let mut out: Vec<Option<SubPath>> = vec![None; subs.len()];
    let mut moved = false;
    for (k, l) in lists.iter().enumerate() {
        let old = &subs[keep[k]];
        let mut nodes: Vec<PNode> = vec![];
        if s.parts[l[0]].sort == Sort::Ring {
            let (c, r) = s.ring(l[0]);
            let mut v = arc(c, r, c + Vec2::new(r, 0.), TAU);
            let last = v.pop()?;
            v[0] = PNode { hin: last.hin, smooth: true, ..v[0] };
            nodes = v;
        } else {
            let m = l.len();
            let at: Vec<Point> = (0..m).map(|i| { let (a, b) = (l[(i + m - 1) % m], l[i]); s.joint(a, b, touching(&smooth, a, b)) }).collect();
            for i in 0..m {
                let (p, a, b) = (&s.parts[l[i]], at[i], at[(i + 1) % m]);
                if p.sort == Sort::Line && (b - a).dot(p.p[p.p.len() - 1] - p.p[0]) < 0. { wrong.set(true) }
                let mut v = if p.sort == Sort::Line { vec![PNode::corner(a), PNode::corner(b)] } else {
                    let (c, r) = s.ring(l[i]);
                    let mut g = (((b - c).angle() - (a - c).angle()) * p.way).rem_euclid(TAU);
                    // un arco cortissimo non diventa un giro intero
                    if g > 6.2 && p.len / r < 3. { g -= TAU }
                    if g.abs() < 1e-9 { vec![PNode::corner(a), PNode::corner(b)] } else { arc(c, r, a, g * p.way) }
                };
                // gli estremi coincidono con quelli dei vicini
                let e = v.len() - 1;
                let (d, f) = (a - v[0].p, b - v[e].p);
                (v[0].p, v[0].hin, v[0].hout) = (a, a, v[0].hout + d);
                (v[e].p, v[e].hin, v[e].hout) = (b, v[e].hin + f, b);
                if let Some(z) = nodes.last_mut() { z.hout = v[0].hout; nodes.extend_from_slice(&v[1..]) } else { nodes = v }
            }
            let z = nodes.pop()?;
            nodes[0].hin = z.hin;
            // liscio dove le due direzioni coincidono
            let n = nodes.len();
            for i in 0..n {
                let (a, b, c) = (nodes[(i + n - 1) % n], nodes[i], nodes[(i + 1) % n]);
                let pick = |v: [Vec2; 2]| v.into_iter().find(|v| v.hypot() > 1e-9 * size);
                if let (Some(x), Some(y)) = (pick([b.p - b.hin, b.p - a.p]), pick([b.hout - b.p, c.p - b.p])) {
                    let curved = b.hin != b.p || b.hout != b.p;
                    nodes[i].smooth = curved && x.cross(y).atan2(x.dot(y)).abs() < 0.01;
                }
            }
        }
        let mut new = SubPath { nodes, closed: true };
        // stesso verso di prima, se no un buco potrebbe riempirsi
        if new.bez().area() * old.bez().area() < 0. { ops::reverse_sub(&mut new) }
        // controllo finale: il risultato deve ancora essere quel disegno
        let mut p: Vec<Point> = (0..new.nodes.len()).flat_map(|k| { let c = geom::seg(&new, k); (0..24).map(move |t| c.eval(t as f64 / 24.)) }).collect();
        p.dedup();
        if p.len() < 3 || p.iter().any(|p| !p.is_finite()) { continue }
        let far = |a: &[Point], b: &Vec<Point>, part: usize| { let mut v: Vec<f64> = a.iter().map(|q| nearest(*q, std::iter::once(b)).0).collect(); v.sort_by(f64::total_cmp); v[v.len() - 1 - v.len() / part].sqrt() };
        // una sbavatura del disegno può sparire: conta il resto
        let e = far(&p, &dense[k], usize::MAX).max(far(&dense[k], &p, 20));
        if e > 0.06 * size { continue }
        // già a posto: rifarlo non deve cambiare niente
        moved |= !(built(old, size) || e < 0.002 * size && new.nodes.len() >= old.nodes.len());
        out[keep[k]] = Some(new);
    }
    if !moved || out.iter().all(Option::is_none) { return None }
    let (axes, turns) = group.map_or((0, 1), |g| (if g.axis.is_some() { g.turns } else { 0 }, g.turns));
    Some(Done { subs: out, axes, turns, parts: s.parts.len() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::{Affine, BezPath};
    fn spread(b: &[SubPath]) -> Vec<Vec<Point>> { b.iter().map(|s| (0..s.nodes.len()).flat_map(|k| { let c = geom::seg(s, k); (0..40).map(move |t| c.eval(t as f64 / 40.)) }).collect()).collect() }
    /// Scarto medio fra due disegni, nei due versi.
    fn gap(a: &[SubPath], b: &[SubPath]) -> f64 {
        let (a, b) = (spread(a), spread(b));
        let one = |a: &[Vec<Point>], b: &[Vec<Point>]| { let v: Vec<f64> = a.iter().flatten().map(|p| nearest(*p, b.iter()).0.sqrt()).collect(); v.iter().sum::<f64>() / v.len() as f64 };
        (one(&a, &b) + one(&b, &a)) / 2.
    }
    fn subs(d: &str) -> Vec<SubPath> { bez_to_subs(&BezPath::from_svg(d).unwrap()) }
    fn apply(s: &[SubPath], d: Done) -> Vec<SubPath> { d.subs.into_iter().zip(s).map(|(a, b)| a.unwrap_or(b.clone())).collect() }
    /// Quaranta figure ricalcate a mano con la penna, ognuna con l'originale: servono a riprovare lo strumento senza ridisegnarle.
    struct Traced { id: String, name: String, color: String, pieces: usize, symmetry: (usize, usize), limit: f64, d: String, real: Vec<SubPath>, hand: Vec<SubPath> }
    fn traced() -> Vec<Traced> {
        let v: serde_json::Value = serde_json::from_str(include_str!("../prove/tracce.json")).unwrap();
        v.as_array().unwrap().iter().map(|c| {
            let t = |k: &str| c[k].as_str().unwrap().to_string();
            let n = |v: &serde_json::Value| v.as_u64().unwrap() as usize;
            let hand = c["traced"].as_array().unwrap().iter().map(|t| SubPath { closed: true, nodes: t.as_array().unwrap().iter().map(|n| { let g = |k: usize| n[k].as_f64().unwrap(); PNode { hin: Point::new(g(0), g(1)), p: Point::new(g(2), g(3)), hout: Point::new(g(4), g(5)), smooth: false } }).collect() }).collect();
            Traced { id: t("id"), name: t("name"), color: t("color"), pieces: n(&c["pieces"]), symmetry: (n(&c["symmetry"][0]), n(&c["symmetry"][1])), limit: c["limit"].as_f64().unwrap(), real: subs(&t("original")), d: t("original"), hand }
        }).collect()
    }
    /// `pieces` 0: non si conta. Le icone sono di Material Design Icons (Pictogrammers), Apache 2.0.
    #[test]
    fn traced_by_hand() {
        let all = traced();
        assert_eq!(all.len(), 40);
        let (mut sum, mut wrong, mut bad, mut sheet) = ((0., 0.), 0, vec![], String::new());
        for (k, c) in all.iter().enumerate() {
            let r = standard(&c.hand).expect(&c.name);
            let (found, parts) = ((r.axes, r.turns), r.parts);
            let clean = apply(&c.hand, r);
            let (a, b) = (gap(&c.hand, &c.real), gap(&clean, &c.real));
            sum = (sum.0 + a, sum.1 + b);
            if c.pieces > 0 { wrong += parts.abs_diff(c.pieces) }
            eprintln!("{} {:18} scarto {a:.2} -> {b:.2} (limite {:.2})  pezzi {parts} su {}", c.id, c.name, c.limit, c.pieces);
            // un poco di gioco: altri processori arrotondano in modo diverso
            if b > c.limit * 1.03 + 0.03 { bad.push(format!("{}: scarto {b:.2}, era {:.2}", c.name, c.limit)) }
            if found != c.symmetry { bad.push(format!("{}: simmetrie {found:?}, erano {:?}", c.name, c.symmetry)) }
            if !clean.iter().all(|s| s.nodes.iter().all(|n| n.p.is_finite())) { bad.push(format!("{}: numeri non validi", c.name)) }
            if standard(&clean).is_some() { bad.push(format!("{}: rifarlo cambia ancora il disegno", c.name)) }
            for (j, d) in [subs_to_bez(&c.hand).to_svg(), subs_to_bez(&clean).to_svg(), c.d.clone()].iter().enumerate() { sheet += &format!("<path transform=\"translate({} {})\" fill=\"{}\" fill-rule=\"evenodd\" d=\"{d}\"/>", (k % 2 * 3 + j) * 400, k / 2 * 400, c.color) }
        }
        let n = all.len() as f64;
        eprintln!("in media {:.3} -> {:.3}, pezzi sbagliati {wrong}", sum.0 / n, sum.1 / n);
        // ricalco, risultato e originale uno accanto all'altro, da guardare
        if let Ok(p) = std::env::var("VEZERIA_TRACCE") { std::fs::write(p, format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 2400 8000\"><rect width=\"2400\" height=\"8000\" fill=\"#fff\"/>{sheet}</svg>")).unwrap() }
        assert!(bad.is_empty(), "peggiorate:\n{}", bad.join("\n"));
        assert!(sum.1 / n < 1.28 && wrong <= 27, "{:.3} {wrong}", sum.1 / n);
    }
    #[test]
    fn letters_keep_their_details() {
        // una R storta: la gamba parte dopo un gradino, le due basi sono alla stessa altezza, i tratti larghi uguali
        let hand = traced().into_iter().find(|c| c.id == "m01").unwrap().hand;
        let r = standard(&hand).unwrap();
        assert_eq!(r.parts, 13);
        let clean = apply(&hand, r);
        let p: Vec<Point> = clean[0].nodes.iter().map(|n| n.p).collect();
        let low = p.iter().map(|p| p.y).fold(0., f64::max);
        assert_eq!(p.iter().filter(|p| (p.y - low).abs() < 1e-6).count(), 4);
        let stem: Vec<f64> = p.iter().filter(|p| (p.y - low).abs() < 1e-6).map(|p| p.x).collect::<Vec<_>>();
        let mut stem = stem; stem.sort_by(f64::total_cmp);
        let top = p.iter().map(|p| p.y).fold(f64::MAX, f64::min);
        let hole = clean[1].nodes.iter().map(|n| n.p.y).fold(f64::MAX, f64::min);
        assert!(((stem[1] - stem[0]) - (hole - top)).abs() < 1e-6, "{stem:?} {top} {hole}");
        // la penna andata oltre e tornata indietro
        let loose: Vec<Point> = (0..60).map(|i| Point::new(100., 100.) + Vec2::from_angle(i as f64 * TAU / 60.) * 80.).chain([Point::new(190., 97.), Point::new(188., 108.), Point::new(176., 96.)]).collect();
        let n = loose.len();
        assert!(untie(loose).len() < n);
    }
    /// Una mano che trema piano: lo spostamento cambia poco da un punto a quello vicino.
    fn shaky(s: &[SubPath], amount: f64, seed: f64) -> Vec<SubPath> {
        s.iter().enumerate().map(|(k, s)| {
            let len = s.nodes.len() as f64;
            let mut s = s.clone();
            for (i, n) in s.nodes.iter_mut().enumerate() {
                let t = TAU * i as f64 / len;
                let w = |a: f64| (t * 2. + a + seed * 1.7 + k as f64).sin() * 0.6 + (t * 5. + a * 2.3 + seed * 3.1).sin() * 0.6;
                let d = Vec2::new(w(0.4), w(2.9)) * amount;
                n.transform(Affine::translate(d));
                // anche le maniglie sbagliano
                let (l, r) = (0.12 * (seed * 5. + i as f64).sin(), 0.12 * (seed * 2. + 1.3 * i as f64).cos());
                (n.hin, n.hout) = (n.p + (n.hin - n.p) * (1. + l), n.p + (n.hout - n.p) * (1. + r));
            }
            s
        }).collect()
    }
    #[test]
    fn never_seen_before() {
        let new = [
            ("croce", "M140 60H260V140H340V260H260V340H140V260H60V140H140Z"),
            ("cuore", "M200 340L72 212A84 84 0 0 1 200 104A84 84 0 0 1 328 212Z"),
            ("scudo", "M70 60H330V200A190 190 0 0 1 200 350A190 190 0 0 1 70 200Z"),
            ("pillola", "M130 130H270A70 70 0 0 1 270 270H130A70 70 0 0 1 130 130Z"),
            ("bersaglio", "M50 200A150 150 0 1 1 350 200A150 150 0 1 1 50 200ZM120 200A80 80 0 1 1 280 200A80 80 0 1 1 120 200Z"),
            ("finestra", "M100 60H300A40 40 0 0 1 340 100V300A40 40 0 0 1 300 340H100A40 40 0 0 1 60 300V100A40 40 0 0 1 100 60ZM110 110V180H180V110ZM220 110V180H290V110ZM110 220V290H180V220ZM220 220V290H290V220Z"),
            ("freccia", "M60 160H220V90L350 200L220 310V240H60Z"),
            ("boccale", "M90 80H250V320H90ZM250 130H270A70 70 0 0 1 270 270H250Z"),
        ];
        let (mut better, mut all, mut sum) = (0, 0, (0., 0.));
        for (name, d) in new { for seed in 0..5 { for (turn, scale) in [(0., 1.), (20f64, 1.), (0., 0.05), (90., 30.)] {
            let a = Affine::rotate(turn.to_radians()) * Affine::scale(scale);
            let mut real = subs(d);
            real.iter_mut().for_each(|s| s.transform(a));
            let hand = shaky(&real, 3. * scale, seed as f64);
            let Some(r) = standard(&hand) else { continue };
            let (x, y) = (gap(&hand, &real) / scale, gap(&apply(&hand, r), &real) / scale);
            assert!(y < 6., "{name} {seed} {turn} {scale}: {x:.2} {y:.2}");
            all += 1;
            better += (y < x) as usize;
            sum = (sum.0 + x, sum.1 + y);
        } } }
        eprintln!("migliorate {better} su {all}, scarto medio {:.2} -> {:.2}", sum.0 / all as f64, sum.1 / all as f64);
        assert!(all > 150 && better * 10 > all * 8 && sum.1 < sum.0 * 0.85, "{better} su {all} {sum:?}");
    }
    #[test]
    fn odd_input_is_harmless() {
        // aperti, minuscoli, degeneri, già esatti, forme libere: mai un errore
        assert!(standard(&[]).is_none());
        assert!(standard(&subs("M0 0L10 0L20 5")).is_none());
        assert!(standard(&subs("M0 0L0 0Z")).is_none());
        assert!(standard(&subs("M0 0L100 0L0 0Z")).is_none_or(|d| d.subs.iter().flatten().all(|s| s.nodes.iter().all(|n| n.p.is_finite()))));
        for d in ["M130 130H270A70 70 0 0 1 270 270H130A70 70 0 0 1 130 130Z", "M50 200A150 150 0 1 1 350 200A150 150 0 1 1 50 200Z", "M0 0H100V60H0Z"] { assert!(standard(&subs(d)).is_none(), "{d}") }
        let blob = subs("M20 60C40 0 90 30 130 20C190 0 260 60 230 120C210 170 250 200 200 240C140 280 120 210 70 220C10 230 0 120 20 60Z");
        if let Some(d) = standard(&blob) { assert!(gap(&apply(&blob, d), &blob) < 6.) }
    }
    #[test]
    fn strokes_keep_one_width() {
        // un'ape con i contorni semplificati male: anello della testa, ali e antenne tornano di spessore costante
        let d = "M11.6 13V12.9L11.3 12.6H11.2L9.6 12C10 11.7 10.4 11.5 10.9 11.5C11.4 11.5 11.9 11.7 12.3 12.1C12.7 12.5 12.9 12.9 12.9 13.4C12.9 13.9 12.8 14.3 12.4 14.7L11.6 13M9.7 19.3C9.4 18.3 9.6 17.1 10.4 15.5L11.6 18.6C11.8 19.2 11.6 19.6 11 19.9C10.4 20.2 10 20 9.7 19.3M4.1 13.1C4.3 12.5 4.7 12.3 5.3 12.5L8.5 13.7C6.9 14.5 5.7 14.7 4.7 14.4C4.1 14.1 3.9 13.7 4.1 13.1M12 8.1H11V9.5H10.6C9.5 9.5 8.6 9.9 7.8 10.7L7.4 11.3L6 10.5C5.7 10.4 5.4 10.4 5 10.4C4.4 10.4 3.8 10.6 3.3 11S2.4 11.8 2.2 12.4C2 13.1 2 13.7 2.2 14.4C2.5 15.1 2.8 15.6 3.3 15.9C2.9 17.4 3.2 18.7 4.3 19.8C5.1 20.6 6 21 7.1 21C7.6 21 7.9 21 8.2 20.9C8.8 21.7 9.6 22.2 10.6 22.2C10.9 22.2 11.3 22.2 11.6 22.1C12.2 21.9 12.6 21.5 13 21C13.4 20.4 13.6 19.9 13.6 19.3C13.6 18.9 13.6 18.6 13.5 18.3L12.9 16.9L13.5 16.5C14.3 15.7 14.7 14.6 14.6 13.4H16V12.4H14.4C14 11.2 13.2 10.4 12 10V8.1M17.3 6.8C17.1 6.6 17 6.3 17 6.1C17 5.8 17.1 5.6 17.3 5.4C17.5 5.2 17.7 5.1 18 5.1S18.5 5.2 18.7 5.4C18.9 5.5 19 5.8 19 6.1C19 6.4 18.9 6.6 18.7 6.8C18.5 7 18.3 7 18 7S17.5 7 17.3 6.8M20.7 4.1H19.6L19.3 3.2C19.1 2.5 18.7 2.2 18 2.2C17.3 2.2 16.8 2.5 16.7 3.2L16.4 4.1H15.3C14.7 4.1 14.3 4.4 14 5C13.8 5.6 14 6.1 14.6 6.5L15.5 7L15.1 8.2C14.9 8.6 15 9 15.2 9.4C15.5 9.8 15.8 10 16.3 10C16.7 10 17 9.9 17.2 9.7L18 9.1L18.8 9.8C19 9.9 19.3 10 19.7 10C20.2 10 20.5 9.8 20.8 9.4C21 9 21.1 8.6 20.9 8.2L20.5 7L21.3 6.5C21.9 6.1 22.1 5.6 21.9 5C21.7 4.3 21.3 4.1 20.7 4.1Z";
        let mut s = subs(d);
        s.iter_mut().for_each(|s| s.closed = true);
        let clean = apply(&s, standard(&s).unwrap());
        let widths = |s: &[SubPath]| {
            let p: Vec<Vec<Point>> = spread(s).into_iter().map(|mut p| { p.push(p[0]); p }).collect();
            let mut v: Vec<f64> = faces(&p, 20.).iter().flatten().flatten().map(|f| f.t).filter(|t| (1.6..2.4).contains(t)).collect();
            v.sort_by(f64::total_cmp);
            (v[v.len() / 2], v[v.len() * 9 / 10] - v[v.len() / 10])
        };
        let (a, b) = (widths(&s), widths(&clean));
        // antenne e collo delle due ali: otto lati dritti nel bordo esterno
        let outer = clean.iter().max_by(|a, b| a.bez().area().abs().total_cmp(&b.bez().area().abs())).unwrap();
        assert_eq!((0..outer.nodes.len()).filter(|k| { let c = geom::seg(outer, *k); (c.p1 - c.p0).hypot() < 1e-9 }).count(), 8);
        assert!((b.0 - 2.).abs() < 0.08 && b.1 < a.1 / 3., "{a:?} {b:?}");
    }
}
