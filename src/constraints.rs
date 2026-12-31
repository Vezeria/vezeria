//! Vincoli geometrici: risolutore Levenberg-Marquardt con jacobiano numerico.
use crate::i18n::tr;
use crate::model::*;
use kurbo::{Affine, Point, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Punto vincolabile di un oggetto (vedi `points`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PRef {
    pub node: Id,
    pub i: usize,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CKind {
    Fixed(PRef, Point),
    Coincident(PRef, PRef),
    Horizontal(PRef, PRef),
    Vertical(PRef, PRef),
    Distance(PRef, PRef, f64),
    Midpoint(PRef, PRef, PRef),
    Parallel(PRef, PRef, PRef, PRef),
    Perpendicular(PRef, PRef, PRef, PRef),
    EqualLen(PRef, PRef, PRef, PRef),
    Angle(PRef, PRef, PRef, PRef, f64),
    /// retta a-b tangente al cerchio
    Tangent(PRef, PRef, Id),
    Radius(Id, f64),
}
impl CKind {
    pub fn name(&self) -> &'static str {
        match self {
            CKind::Fixed(..) => tr("ui.constraint_fixed"),
            CKind::Coincident(..) => tr("ui.coincident"),
            CKind::Horizontal(..) => tr("ui.horizontal"),
            CKind::Vertical(..) => tr("ui.vertical"),
            CKind::Distance(..) => tr("ui.distance"),
            CKind::Midpoint(..) => tr("ui.midpoint"),
            CKind::Parallel(..) => tr("ui.parallel"),
            CKind::Perpendicular(..) => tr("ui.perpendicular"),
            CKind::EqualLen(..) => tr("ui.equal_length"),
            CKind::Angle(..) => tr("ui.angle"),
            CKind::Tangent(..) => tr("ui.tangent"),
            CKind::Radius(..) => tr("ui.radius"),
        }
    }
    /// Passa ogni punto a cui il vincolo si riferisce. Cerchi e oggetti interi non hanno un punto da aggiornare.
    pub fn each_ref(&mut self, f: &mut dyn FnMut(&mut PRef)) {
        use CKind::*;
        let v: Vec<&mut PRef> = match self {
            Fixed(a, _) => vec![a],
            Coincident(a, b) | Horizontal(a, b) | Vertical(a, b) | Distance(a, b, _) | Tangent(a, b, _) => vec![a, b],
            Midpoint(a, b, c) => vec![a, b, c],
            Parallel(a, b, c, d) | Perpendicular(a, b, c, d) | EqualLen(a, b, c, d) | Angle(a, b, c, d, _) => vec![a, b, c, d],
            Radius(..) => vec![],
        };
        v.into_iter().for_each(f);
    }
    pub fn refs(&self) -> Vec<PRef> {
        match *self {
            CKind::Fixed(a, _) => vec![a],
            CKind::Coincident(a, b) | CKind::Horizontal(a, b) | CKind::Vertical(a, b) | CKind::Distance(a, b, _) => vec![a, b],
            CKind::Midpoint(a, b, c) => vec![a, b, c],
            CKind::Parallel(a, b, c, d) | CKind::Perpendicular(a, b, c, d) | CKind::EqualLen(a, b, c, d) | CKind::Angle(a, b, c, d, _) => vec![a, b, c, d],
            CKind::Tangent(a, b, c) => vec![a, b, PRef { node: c, i: 0 }],
            CKind::Radius(c, _) => vec![PRef { node: c, i: 0 }],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Constraint {
    pub id: Id,
    pub kind: CKind,
}

/// Punti in coordinate locali. Tracciato: ancore. Rettangolo: 4 angoli. Ellisse: centro.
pub fn points(n: &Node) -> Vec<Point> {
    match &n.kind {
        Kind::Path(s) => s.iter().flat_map(|s| s.nodes.iter().map(|n| n.p)).collect(),
        Kind::Rect { x, y, w, h, .. } => [(0., 0.), (1., 0.), (1., 1.), (0., 1.)].iter().map(|k| Point::new(x + w * k.0, y + h * k.1)).collect(),
        Kind::Chart(c) => vec![Point::new(c.x, c.y), Point::new(c.x + c.w, c.y), Point::new(c.x + c.w, c.y + c.h), Point::new(c.x, c.y + c.h)],
        Kind::Ellipse { cx, cy, .. } => vec![Point::new(*cx, *cy)],
        Kind::Net(n) => n.verts.clone(),
        _ => vec![],
    }
}
fn set_points(n: &mut Node, p: &[Point]) {
    match &mut n.kind {
        Kind::Path(s) => s.iter_mut().flat_map(|s| s.nodes.iter_mut()).zip(p).for_each(|(n, p)| n.shift(*p - n.p)),
        Kind::Rect { x, y, w, h, .. } => {
            let (x0, x1) = ((p[0].x + p[3].x) / 2., (p[1].x + p[2].x) / 2.);
            let (y0, y1) = ((p[0].y + p[1].y) / 2., (p[2].y + p[3].y) / 2.);
            (*x, *y, *w, *h) = (x0, y0, x1 - x0, y1 - y0);
        }
        Kind::Chart(c) => {
            let (x0, x1) = ((p[0].x + p[3].x) / 2., (p[1].x + p[2].x) / 2.);
            let (y0, y1) = ((p[0].y + p[1].y) / 2., (p[2].y + p[3].y) / 2.);
            (c.x, c.y, c.w, c.h) = (x0, y0, x1 - x0, y1 - y0);
        }
        Kind::Ellipse { cx, cy, .. } => (*cx, *cy) = (p[0].x, p[0].y),
        Kind::Net(n) => {
            for (i, p) in p.iter().enumerate() {
                let d = *p - n.verts[i];
                n.move_vert(i, d);
            }
        }
        _ => {}
    }
}

/// Risolve i vincoli. `drag`: nodi che l'utente sta muovendo (si spostano meno degli altri).
/// Restituisce l'errore residuo massimo (unità documento).
pub fn solve(doc: &mut Doc, drag: &[Id]) -> f64 {
    let live: std::collections::HashSet<Id> = doc.walk().iter().map(|n| n.0.id).collect();
    doc.constraints.retain(|c| c.kind.refs().iter().all(|r| live.contains(&r.node)));
    if doc.constraints.is_empty() {
        return 0.;
    }
    let cs: Vec<CKind> = doc.constraints.iter().map(|c| c.kind.clone()).collect();
    // variabili: coordinate documento dei punti citati + raggi
    let mut nodes: HashMap<Id, (Affine, Vec<Point>, bool)> = HashMap::new();
    let mut var: HashMap<PRef, usize> = HashMap::new();
    let mut rad: HashMap<Id, usize> = HashMap::new();
    let (mut x, mut w): (Vec<f64>, Vec<f64>) = (vec![], vec![]);
    for r in cs.iter().flat_map(|c| c.refs()) {
        nodes.entry(r.node).or_insert_with(|| {
            let (n, a) = doc.find(r.node).unwrap();
            (a * n.xf, points(n), matches!(n.kind, Kind::Rect { .. } | Kind::Chart(_)))
        });
    }
    let ids: Vec<Id> = nodes.keys().copied().collect();
    for id in ids {
        let (a, p, _) = &nodes[&id];
        let used: Vec<usize> = if nodes[&id].2 { (0..4).collect() } else {
            let mut u: Vec<usize> = cs.iter().flat_map(|c| c.refs()).filter(|r| r.node == id).map(|r| r.i).collect();
            u.sort();
            u.dedup();
            u
        };
        for i in used {
            let Some(q) = p.get(i) else { return f64::NAN };
            var.insert(PRef { node: id, i }, x.len());
            let q = *a * *q;
            x.extend([q.x, q.y]);
            let k = if drag.contains(&id) { 1.0 } else { 0.02 };
            w.extend([k, k]);
        }
    }
    for c in &cs {
        if let CKind::Tangent(_, _, id) | CKind::Radius(id, _) = c {
            if let Some(Kind::Ellipse { rx, .. }) = doc.node(*id).map(|n| &n.kind) {
                let s = doc.world(*id).determinant().abs().sqrt();
                rad.entry(*id).or_insert_with(|| {
                    x.push(rx * s);
                    w.push(50.); // meglio spostare che cambiare raggio
                    x.len() - 1
                });
            }
        }
    }
    let rects: Vec<[usize; 4]> = nodes.iter().filter(|n| n.1.2).map(|n| std::array::from_fn(|i| var[&PRef { node: *n.0, i }])).collect();
    let x0 = x.clone();
    let res = |x: &[f64], out: &mut Vec<f64>| {
        out.clear();
        let p = |r: &PRef| {
            let i = var[r];
            Point::new(x[i], x[i + 1])
        };
        let unit = |v: Vec2| v / v.hypot().max(1e-6);
        for c in &cs {
            match c {
                CKind::Fixed(a, q) => out.extend([p(a).x - q.x, p(a).y - q.y]),
                CKind::Coincident(a, b) => out.extend([p(a).x - p(b).x, p(a).y - p(b).y]),
                CKind::Horizontal(a, b) => out.push(p(a).y - p(b).y),
                CKind::Vertical(a, b) => out.push(p(a).x - p(b).x),
                CKind::Distance(a, b, d) => out.push((p(a) - p(b)).hypot() - d),
                CKind::Midpoint(m, a, b) => {
                    let q = p(a).midpoint(p(b));
                    out.extend([p(m).x - q.x, p(m).y - q.y]);
                }
                CKind::Parallel(a, b, c, d) => out.push(unit(p(b) - p(a)).cross(p(d) - p(c))),
                CKind::Perpendicular(a, b, c, d) => out.push(unit(p(b) - p(a)).dot(p(d) - p(c))),
                CKind::EqualLen(a, b, c, d) => out.push((p(b) - p(a)).hypot() - (p(d) - p(c)).hypot()),
                CKind::Angle(a, b, c, d, g) => {
                    let (u, v) = (unit(p(b) - p(a)), p(d) - p(c));
                    out.push((Affine::rotate(g.to_radians()) * u.to_point()).to_vec2().cross(v));
                }
                CKind::Tangent(a, b, c) => {
                    let (Some(r), q) = (rad.get(c), p(&PRef { node: *c, i: 0 })) else { continue };
                    let d = unit(p(b) - p(a)).cross(q - p(a));
                    out.push(d.abs() - x[*r]);
                }
                CKind::Radius(c, v) => {
                    if let Some(r) = rad.get(c) {
                        out.push(x[*r] - v);
                    }
                }
            }
        }
        for r in &rects {
            out.extend([
                x[r[0] + 1] - x[r[1] + 1], x[r[3] + 1] - x[r[2] + 1], x[r[0]] - x[r[3]], x[r[1]] - x[r[2]],
            ]);
        }
    };
    let n = x.len();
    let (mut r, mut r2) = (vec![], vec![]);
    res(&x, &mut r);
    let mut lam = 1e-3;
    let nrm = |r: &[f64]| r.iter().map(|v| v * v).sum::<f64>();
    for _ in 0..80 {
        if nrm(&r) < 1e-14 {
            break;
        }
        let m = r.len();
        let mut j = vec![0.; m * n];
        for k in 0..n {
            let h = 1e-5;
            let o = x[k];
            x[k] = o + h;
            res(&x, &mut r2);
            x[k] = o;
            for i in 0..m {
                j[i * n + k] = (r2[i] - r[i]) / h;
            }
        }
        // forma duale (J W J' + lam) y = r : passo minimo pesato, tollera vincoli ridondanti
        let mut a = vec![0.; m * m];
        for p in 0..m {
            for q in p..m {
                let v: f64 = (0..n).map(|k| j[p * n + k] * j[q * n + k] / w[k]).sum();
                a[p * m + q] = v;
                a[q * m + p] = v;
            }
        }
        for p in 0..m {
            a[p * m + p] += lam * (1. + a[p * m + p]);
        }
        let Some(y) = lin_solve(a, r.clone(), m) else {
            lam *= 10.;
            continue;
        };
        let cand: Vec<f64> = (0..n).map(|k| x[k] - (0..m).map(|p| j[p * n + k] * y[p]).sum::<f64>() / w[k]).collect();
        res(&cand, &mut r2);
        if nrm(&r2) < nrm(&r) {
            x = cand;
            std::mem::swap(&mut r, &mut r2);
            lam = (lam * 0.2).max(1e-12);
        } else {
            lam *= 8.;
            if lam > 1e8 {
                break;
            }
        }
    }
    let err = r.iter().fold(0f64, |a, b| a.max(b.abs()));
    if !err.is_finite() {
        return f64::MAX;
    }
    if x.iter().zip(&x0).any(|(a, b)| (a - b).abs() > 1e-9) {
        for (id, (a, mut p, _)) in nodes {
            let inv = a.inverse();
            for i in 0..p.len() {
                if let Some(v) = var.get(&PRef { node: id, i }) {
                    p[i] = inv * Point::new(x[*v], x[*v + 1]);
                }
            }
            let nr = rad.get(&id).map(|i| x[*i] / a.determinant().abs().sqrt().max(1e-9));
            doc.edit(id, |n| {
                set_points(n, &p);
                if let (Some(r), Kind::Ellipse { rx, ry, .. }) = (nr, &mut n.kind) {
                    (*rx, *ry) = (r, r);
                }
            });
        }
    }
    err
}
fn lin_solve(mut a: Vec<f64>, mut b: Vec<f64>, n: usize) -> Option<Vec<f64>> {
    for c in 0..n {
        let p = (c..n).max_by(|i, j| a[i * n + c].abs().total_cmp(&a[j * n + c].abs()))?;
        if a[p * n + c].abs() < 1e-14 {
            return None;
        }
        if p != c {
            (0..n).for_each(|k| a.swap(p * n + k, c * n + k));
            b.swap(p, c);
        }
        for i in c + 1..n {
            let f = a[i * n + c] / a[c * n + c];
            if f != 0. {
                (c..n).for_each(|k| a[i * n + k] -= f * a[c * n + k]);
                b[i] -= f * b[c];
            }
        }
    }
    for i in (0..n).rev() {
        let s: f64 = (i + 1..n).map(|k| a[i * n + k] * b[k]).sum();
        b[i] = (b[i] - s) / a[i * n + i];
    }
    Some(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tangent_and_distance() {
        let mut d = Doc::new(200., 200.);
        let l = Node::new("l", Kind::Path(vec![SubPath { nodes: vec![PNode::corner((0., 0.).into()), PNode::corner((100., 7.).into())], closed: false }]), vec![]);
        let c = Node::new("c", Kind::Ellipse { cx: 50., cy: 60., rx: 20., ry: 20., arc: None }, vec![]);
        let (li, ci) = (l.id, c.id);
        d.edit(d.layers[0].id, |n| n.children_mut().unwrap().extend([l.into(), c.into()]));
        let p = |i| PRef { node: li, i };
        for k in [CKind::Horizontal(p(0), p(1)), CKind::Distance(p(0), p(1), 80.), CKind::Tangent(p(0), p(1), ci), CKind::Fixed(p(0), Point::new(0., 0.)), CKind::Radius(ci, 20.)] {
            d.constraints.push(Constraint { id: new_id(), kind: k });
        }
        assert!(solve(&mut d, &[]) < 1e-4);
        let q = points(d.node(li).unwrap());
        assert!((q[1].x - 80.).abs() < 1e-3 && q[1].y.abs() < 1e-3);
        let Kind::Ellipse { cy, .. } = d.node(ci).unwrap().kind else { panic!() };
        assert!((cy.abs() - 20.).abs() < 1e-3);
    }
}
