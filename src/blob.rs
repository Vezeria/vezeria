//! Metamorfosi fra sagome con un numero diverso di pezzi: una massa sola che si ammorbidisce, si stacca o si riunisce.
//! Ogni sagoma è descritta dalla distanza dal suo bordo; a metà strada si mescolano le distanze, non i nodi.
use crate::geom::{self, Poly};
use kurbo::{Affine, BezPath, Rect};
use rayon::prelude::*;

/// Punti della griglia sul lato lungo.
const N: usize = 128;
/// Spazio vuoto intorno, rispetto al lato lungo.
const RIM: f64 = 0.12;
/// Oltre questa distanza dal bordo tutti i punti contano uguale: così i pezzi si staccano a metà strada e non all'ultimo.
const DEEP: f64 = 0.18;
/// Quanto si ammorbidisce la massa a metà strada.
const SOFT: f64 = 0.055;

pub struct Blob { nx: usize, ny: usize, cell: f64, a: Vec<f64>, b: Vec<f64>, size: (f64, f64), ra: Rect, rb: Rect }
/// Distanza con segno dal bordo, negativa dentro.
fn field(p: &Poly, nx: usize, ny: usize, cell: f64) -> Vec<f64> {
    let s: Vec<([f64; 2], [f64; 2])> = p.iter().flat_map(|c| (0..c.len()).map(|i| (c[i], c[(i + 1) % c.len()]))).collect();
    (0..ny).into_par_iter().flat_map_iter(|j| {
        let y = j as f64 * cell - RIM;
        let mut cuts: Vec<(f64, i32)> = s.iter().filter(|(a, b)| (a[1] > y) != (b[1] > y)).map(|(a, b)| ((b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0], if b[1] > a[1] { 1 } else { -1 })).collect();
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let s = &s;
        (0..nx).map(move |i| {
            let x = i as f64 * cell - RIM;
            let w: i32 = cuts.iter().take_while(|c| c.0 < x).map(|c| c.1).sum();
            let d = s.iter().map(|(a, b)| {
                let (ux, uy, px, py) = (b[0] - a[0], b[1] - a[1], x - a[0], y - a[1]);
                let k = ((px * ux + py * uy) / (ux * ux + uy * uy).max(1e-18)).clamp(0., 1.);
                (px - ux * k).powi(2) + (py - uy * k).powi(2)
            }).fold(f64::MAX, f64::min).sqrt().min(DEEP);
            if w != 0 { -d } else { d }
        }).collect::<Vec<_>>()
    }).collect()
}
/// Sfocatura: tre medie mobili per direzione.
fn soften(v: &mut [f64], nx: usize, ny: usize, r: f64) {
    if r < 0.05 { return }
    // raggio non intero: gli ultimi due campioni pesano in parte
    let (n, f) = (r.floor() as isize, r.fract());
    let run = |l: &[f64]| -> Vec<f64> {
        let at = |i: isize| l[i.clamp(0, l.len() as isize - 1) as usize];
        (0..l.len() as isize).map(|i| ((-n..=n).map(|k| at(i + k)).sum::<f64>() + f * (at(i - n - 1) + at(i + n + 1))) / ((2 * n + 1) as f64 + 2. * f)).collect()
    };
    for _ in 0..3 { for j in 0..ny { let l = run(&v[j * nx..(j + 1) * nx]); v[j * nx..(j + 1) * nx].copy_from_slice(&l) } }
    for i in 0..nx {
        let mut l: Vec<f64> = (0..ny).map(|j| v[j * nx + i]).collect();
        for _ in 0..3 { l = run(&l) }
        for j in 0..ny { v[j * nx + i] = l[j] }
    }
}
/// Contorni dove il campo passa per zero, con l'interno sempre dalla stessa parte.
fn contours(v: &[f64], nx: usize, ny: usize) -> Poly {
    // lato orizzontale (i,j)-(i+1,j): 2k; verticale (i,j)-(i,j+1): 2k+1
    let (h, w) = (|i: usize, j: usize| 2 * (j * nx + i), |i: usize, j: usize| 2 * (j * nx + i) + 1);
    let point = |e: usize| {
        let (k, up) = (e / 2, e % 2);
        let (p, q) = (v[k], v[if up == 1 { k + nx } else { k + 1 }]);
        let t = (p / (p - q)).clamp(0.001, 0.999);
        let (x, y) = ((k % nx) as f64, (k / nx) as f64);
        if up == 1 { [x, y + t] } else { [x + t, y] }
    };
    let mut next = std::collections::BTreeMap::new();
    for j in 0..ny - 1 { for i in 0..nx - 1 {
        let c = [v[j * nx + i] < 0., v[j * nx + i + 1] < 0., v[(j + 1) * nx + i + 1] < 0., v[(j + 1) * nx + i] < 0.];
        let side = [h(i, j), w(i + 1, j), h(i, j + 1), w(i, j)];
        let (ins, outs): (Vec<usize>, Vec<usize>) = ((0..4).filter(|k| !c[*k] && c[(k + 1) % 4]).collect(), (0..4).filter(|k| c[*k] && !c[(k + 1) % 4]).collect());
        // sella: decide il valore al centro
        let mid = [0, 1, nx + 1, nx].iter().map(|k| v[j * nx + i + k]).sum::<f64>() < 0.;
        for a in &ins {
            let b = if outs.len() == 1 { outs[0] } else if mid { (a + 3) % 4 } else { (a + 1) % 4 };
            next.insert(side[b], side[*a]);
        }
    } }
    let mut o = vec![];
    while let Some((&s, _)) = next.iter().next() {
        let (mut l, mut e) = (vec![], s);
        while let Some(n) = next.remove(&e) { l.push(point(e)); e = n }
        if l.len() > 3 { o.push(l) }
    }
    o
}
impl Blob {
    pub fn new(a: &Poly, b: &Poly, ra: Rect, rb: Rect) -> Blob {
        let (w, h) = ((ra.width() + rb.width()) / 2., (ra.height() + rb.height()) / 2.);
        let k = 1. / w.max(h).max(1e-9);
        let (w, h) = ((w * k).max(0.02), (h * k).max(0.02));
        let cell = (1. + 2. * RIM) / (N - 1) as f64;
        let n = |v: f64| ((v + 2. * RIM) / cell).ceil() as usize + 1;
        let (nx, ny) = (n(w), n(h));
        let to = |p: &Poly, r: Rect| -> Poly { p.iter().map(|c| c.iter().map(|q| [(q[0] - r.x0) / r.width().max(1e-9) * w, (q[1] - r.y0) / r.height().max(1e-9) * h]).collect()).collect() };
        Blob { nx, ny, cell, a: field(&to(a, ra), nx, ny, cell), b: field(&to(b, rb), nx, ny, cell), size: (w, h), ra, rb }
    }
    /// Ingombro a questo punto del passaggio.
    pub fn frame(&self, t: f64) -> Rect { let n = |a: f64, b: f64| a + (b - a) * t; let (a, b) = (self.ra, self.rb); Rect::new(n(a.x0, b.x0), n(a.y0, b.y0), n(a.x1, b.x1), n(a.y1, b.y1)) }
    pub fn at(&self, t: f64) -> BezPath {
        let mut f: Vec<f64> = self.a.iter().zip(&self.b).map(|(a, b)| a + (b - a) * t).collect();
        let bell = 4. * t * (1. - t);
        soften(&mut f, self.nx, self.ny, SOFT * bell / self.cell);
        // l'area passa in modo regolare da una all'altra: si sposta la soglia, sfumando la correzione agli estremi
        let full = |v: &[f64]| v.iter().map(|d| (0.5 - d / self.cell).clamp(0., 1.)).sum::<f64>();
        let goal = full(&self.a) * (1. - t) + full(&self.b) * t;
        let (mut lo, mut hi) = (-2. * DEEP, 2. * DEEP);
        for _ in 0..24 {
            let m = (lo + hi) / 2.;
            if f.iter().map(|d| (0.5 - (d - m) / self.cell).clamp(0., 1.)).sum::<f64>() < goal { lo = m } else { hi = m }
        }
        let m = (lo + hi) / 2. * (bell * 4.).min(1.);
        f.iter_mut().for_each(|d| { *d -= m; if *d == 0. { *d = 1e-12 } });
        let r = self.frame(t);
        let to = Affine::new([r.width().max(1e-9) / self.size.0, 0., 0., r.height().max(1e-9) / self.size.1, r.x0, r.y0]);
        let p: Poly = contours(&f, self.nx, self.ny).into_iter().map(|c| c.into_iter().map(|q| { let q = to * kurbo::Point::new(q[0] * self.cell - RIM, q[1] * self.cell - RIM); [q.x, q.y] }).collect()).collect();
        geom::refit(&p)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape;
    #[test]
    fn a_square_becomes_three_disks() {
        let poly = |b: BezPath| geom::to_poly(&b, false);
        let disk = |x: f64, y: f64| crate::model::ellipse_path((x, y).into(), 25., 25.);
        let mut three = disk(425., 25.);
        for (x, y) in [(488., 25.), (456., 80.)] { three.extend(disk(x, y).elements().iter().copied()) }
        let (a, b) = (poly(Rect::new(0., 0., 130., 130.).to_path(0.1)), poly(three.clone()));
        let m = Blob::new(&a, &b, Rect::new(0., 0., 130., 130.), three.bounding_box());
        let parts = |t: f64| geom::components(&poly(m.at(t))).len();
        assert_eq!((parts(0.02), parts(0.3), parts(0.95)), (1, 1, 3));
        for i in 1..20 {
            let t = i as f64 / 20.;
            let want = { let r = m.frame(t); let f = |p: &Poly, q: Rect| geom::poly_area(p).abs() / q.area(); (f(&a, m.ra) * (1. - t) + f(&b, m.rb) * t) * r.area() };
            let got = geom::poly_area(&poly(m.at(t))).abs();
            assert!((got / want - 1.).abs() < 0.04, "{t}: {got} {want}");
            assert!(m.at(t).elements().len() < 90, "{t}: {} nodi", m.at(t).elements().len());
        }
    }
}
