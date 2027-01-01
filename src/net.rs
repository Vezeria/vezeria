//! Modifiche alla rete a bordi condivisi. Dopo ognuna le zone si ricalcolano dai bordi e ritrovano il loro colore.
use crate::geom::{self, Poly};
use crate::model::{NetEdge, NetFace, Network, Paint};
use kurbo::{CubicBez, ParamCurve, ParamCurveArclen, ParamCurveNearest, Point, Shape};
use std::collections::HashMap;

/// A quale zona appartiene un lato di un bordo: ancora da stabilire, fuori da tutte, o una precisa.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Own {
    Unknown,
    Outside,
    Face(usize),
}
/// Rete in modifica: per ogni bordo ricorda le zone che aveva sui due lati (avanti, indietro).
struct Edit {
    old: Vec<(Poly, f64)>,
    paints: Vec<Option<Paint>>,
    own: Vec<[Own; 2]>,
    eps: f64,
}
fn cub(n: &Network, e: &NetEdge) -> CubicBez {
    CubicBez::new(n.verts[e.a], e.ha, e.hb, n.verts[e.b])
}
pub fn straight(c: &CubicBez) -> bool {
    let l = c.p3 - c.p0;
    let k = l.hypot();
    k > 1e-9 && [c.p1, c.p2].iter().all(|p| { let d = *p - c.p0; l.cross(d).abs() / k < k * 1e-3 && (-1e-6..=1. + 1e-6).contains(&(l.dot(d) / (k * k))) })
}
pub fn is_straight(n: &Network, i: usize) -> bool {
    straight(&cub(n, &n.edges[i]))
}
fn edge(a: usize, b: usize, v: &[Point]) -> NetEdge {
    NetEdge { a, b, ha: v[a].lerp(v[b], 1. / 3.), hb: v[a].lerp(v[b], 2. / 3.) }
}
impl Edit {
    fn new(n: &Network) -> Edit {
        let old = n.faces.iter().map(|f| { let p = geom::to_poly(&n.face_path(f), true); let a = geom::poly_area(&p).abs(); (p, a) }).collect();
        let mut own = vec![[Own::Unknown; 2]; n.edges.len()];
        for (i, f) in n.faces.iter().enumerate() {
            for &(e, r) in f.cycles.iter().flatten() {
                if let Some(o) = own.get_mut(e) { o[r as usize] = Own::Face(i) }
            }
        }
        // un lato in una zona e l'altro in nessuna: è il bordo esterno
        for o in own.iter_mut().filter(|o| o[0] != o[1]) {
            o.iter_mut().filter(|x| **x == Own::Unknown).for_each(|x| *x = Own::Outside);
        }
        Edit { old, paints: n.faces.iter().map(|f| f.paint.clone()).collect(), own, eps: geom::net_eps(&n.verts) }
    }
    fn at(&self, p: Point) -> Own {
        let mut best: Option<(f64, usize)> = None;
        for (i, (q, a)) in self.old.iter().enumerate() {
            if best.is_none_or(|b| *a < b.0) && geom::poly_contains(q, p) { best = Some((*a, i)) }
        }
        best.map_or(Own::Outside, |b| Own::Face(b.1))
    }
    /// Divide un bordo nel punto `t` e restituisce il nodo nato lì.
    fn split(&mut self, n: &mut Network, e: usize, t: f64) -> usize {
        let c = cub(n, &n.edges[e]);
        let (x, y) = (c.subsegment(0.0..t), c.subsegment(t..1.0));
        n.verts.push(x.p3);
        let (v, b) = (n.verts.len() - 1, n.edges[e].b);
        n.edges[e] = NetEdge { a: n.edges[e].a, b: v, ha: x.p1, hb: x.p2 };
        n.edges.push(NetEdge { a: v, b, ha: y.p1, hb: y.p2 });
        self.own.push(self.own[e]);
        v
    }
    /// Collega due nodi con un bordo dritto. Dove ne attraversa altri nasce un nodo, così le zone restano separate bene.
    fn link(&mut self, n: &mut Network, a: usize, b: usize) {
        let l = cub(n, &edge(a, b, &n.verts));
        let near = self.eps * 4.;
        // nodi già presenti lungo il percorso
        let mut stops: Vec<(f64, usize)> = (0..n.verts.len()).filter(|i| *i != a && *i != b).filter_map(|i| {
            let k = l.nearest(n.verts[i], 1e-6);
            (k.distance_sq.sqrt() < near).then_some((k.t, i))
        }).collect();
        for e in 0..n.edges.len() {
            let mut hits = geom::cross(&cub(n, &n.edges[e]), &l, self.eps);
            hits.retain(|(_, t)| { let p = l.eval(*t); (p - l.p0).hypot() > near && (p - l.p3).hypot() > near && stops.iter().all(|s| (n.verts[s.1] - p).hypot() > near) });
            // dal fondo: i parametri dei tagli precedenti restano validi una volta riscalati
            hits.sort_by(|x, y| y.0.total_cmp(&x.0));
            let mut top = 1.;
            for (t, s) in hits {
                if (cub(n, &n.edges[e]).p0 - l.eval(s)).hypot() < near || t / top > 1. - 1e-6 || t < 1e-6 { continue }
                stops.push((s, self.split(n, e, t / top)));
                top = t;
            }
        }
        stops.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut from = a;
        for to in stops.into_iter().map(|s| s.1).chain([b]) {
            if from != to && !joined(n, from, to) {
                n.edges.push(edge(from, to, &n.verts));
                self.own.push([Own::Unknown; 2]);
            }
            from = to;
        }
    }
    /// Toglie un nodo. Con due bordi restano fusi in uno; con più di due i vicini si collegano tra loro, in giro.
    fn remove(&mut self, n: &mut Network, v: usize) {
        let mut star: Vec<(f64, usize, bool)> = vec![];
        for (i, e) in n.edges.iter().enumerate().filter(|(_, e)| e.a != e.b) {
            let c = cub(n, e);
            if e.a == v { star.push(((c.eval(0.03) - c.p0).angle(), i, true)) }
            if e.b == v { star.push(((c.eval(0.97) - c.p3).angle(), i, false)) }
        }
        star.sort_by(|a, b| a.0.total_cmp(&b.0));
        let far = |s: &(f64, usize, bool)| { let e = &n.edges[s.1]; if s.2 { e.b } else { e.a } };
        let ends: Vec<usize> = star.iter().map(far).collect();
        let mut fused = None;
        if let ([x, y], [a, b]) = (&star[..], &ends[..]) {
            if a != b {
                // da `a` verso il nodo, poi dal nodo verso `b`
                let side = |s: &(f64, usize, bool)| { let c = cub(n, &n.edges[s.1]); if s.2 { CubicBez::new(c.p3, c.p2, c.p1, c.p0) } else { c } };
                let (c, d) = (side(x), side(y));
                let (l, m) = (c.arclen(1e-3).max(1e-9), d.arclen(1e-3).max(1e-9));
                let mut e = edge(*a, *b, &n.verts);
                if !straight(&c) { e.ha = c.p0 + (c.p1 - c.p0) * ((l + m) / l) }
                // la maniglia del secondo tratto vista dal suo arrivo
                if !straight(&d) { let d = CubicBez::new(d.p3, d.p2, d.p1, d.p0); e.hb = d.p3 + (d.p2 - d.p3) * ((l + m) / m) }
                let o = self.own[x.1];
                fused = Some((e, if x.2 { [o[1], o[0]] } else { o }));
            }
        }
        let gone: Vec<usize> = (0..n.edges.len()).filter(|i| n.edges[*i].a == v || n.edges[*i].b == v).collect();
        for i in gone.into_iter().rev() {
            n.edges.remove(i);
            self.own.remove(i);
        }
        // il nodo tolto resta come punto isolato finché non si puliscono gli indici, ma non deve attirare i bordi nuovi
        n.verts[v] = Point::new(f64::MAX.sqrt(), f64::MAX.sqrt());
        if let Some((e, o)) = fused {
            let c = cub(n, &e);
            let twin = n.edges.iter().any(|x| (x.a == e.a && x.b == e.b || x.a == e.b && x.b == e.a) && (cub(n, x).eval(0.5) - c.eval(0.5)).hypot() < self.eps * 8.);
            if !twin {
                n.edges.push(e);
                self.own.push(o);
            }
        } else if ends.len() > 2 {
            for i in 0..ends.len() {
                let (a, b) = (ends[i], ends[(i + 1) % ends.len()]);
                if a != b && !joined(n, a, b) { self.link(n, a, b) }
            }
        }
    }
    /// Bordi finiti uno sull'altro: ne resta uno, con le zone che stavano all'esterno dei due.
    fn overlap(&mut self, n: &mut Network, v: usize) {
        let mut i = 0;
        while i < n.edges.len() {
            let mut j = i + 1;
            while j < n.edges.len() {
                let (x, y) = (&n.edges[i], &n.edges[j]);
                let (same, back) = (x.a == y.a && x.b == y.b, x.a == y.b && x.b == y.a);
                if (x.a != v && x.b != v) || !(same || back) || (cub(n, x).eval(0.5) - cub(n, y).eval(0.5)).hypot() > self.eps * 8. { j += 1; continue }
                let p = self.own[i];
                let q = if same { self.own[j] } else { [self.own[j][1], self.own[j][0]] };
                self.own[i] = if p[1] == q[0] { [p[0], q[1]] } else if p[0] == q[1] { [q[0], p[1]] } else { p };
                n.edges.remove(j);
                self.own.remove(j);
            }
            i += 1;
        }
    }
    fn finish(self, n: &mut Network) {
        // via i nodi rimasti senza bordi
        let mut used = vec![false; n.verts.len()];
        n.edges.iter().for_each(|e| (used[e.a], used[e.b]) = (true, true));
        let mut map = vec![0; n.verts.len()];
        let mut k = 0;
        for i in 0..used.len() { map[i] = k; k += used[i] as usize }
        let mut i = 0;
        n.verts.retain(|_| { i += 1; used[i - 1] });
        n.edges.iter_mut().for_each(|e| (e.a, e.b) = (map[e.a], map[e.b]));
        n.faces = geom::net_faces(n, self.eps);
        let paints: Vec<Option<Paint>> = n.faces.iter().map(|f| self.paint(n, f)).collect();
        n.faces.iter_mut().zip(paints).for_each(|(f, p)| f.paint = p);
    }
    /// Il colore della zona che confinava con la maggior parte di questi bordi.
    fn paint(&self, n: &Network, f: &NetFace) -> Option<Paint> {
        let mut votes: HashMap<Own, f64> = HashMap::new();
        for &(e, r) in f.cycles.iter().flatten() {
            let c = cub(n, &n.edges[e]);
            let l = c.arclen(1e-2);
            let o = self.own[e][r as usize];
            if o != Own::Unknown { *votes.entry(o).or_default() += l; continue }
            // appena dentro la zona, in tre punti: uno solo può cadere proprio su un vecchio confine
            for t in [0.23, 0.46, 0.79] {
                let d = (c.eval(t + 0.01) - c.eval(t - 0.01)) * if r { -1. } else { 1. };
                let d = d / d.hypot().max(1e-12);
                *votes.entry(self.at(c.eval(t) + kurbo::Vec2::new(-d.y, d.x) * (l * 0.01).max(self.eps * 2.))).or_default() += l / 3.;
            }
        }
        match votes.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then((a.0 != Own::Outside).cmp(&(b.0 != Own::Outside))).then(b.0.cmp(&a.0))) {
            Some((Own::Face(i), _)) => self.paints[i].clone(),
            _ => None,
        }
    }
}
fn joined(n: &Network, a: usize, b: usize) -> bool {
    n.edges.iter().any(|e| e.a == a && e.b == b || e.a == b && e.b == a)
}
impl Network {
    /// Unisce due nodi con un bordo nuovo. false: sono già collegati.
    pub fn connect(&mut self, a: usize, b: usize) -> bool {
        if a == b || a.max(b) >= self.verts.len() || joined(self, a, b) { return false }
        let mut e = Edit::new(self);
        e.link(self, a, b);
        e.finish(self);
        true
    }
    pub fn joined(&self, a: usize, b: usize) -> bool { a != b && joined(self, a, b) }
    /// Toglie il bordo fra due nodi; se sono più d'uno, il più corto: la linea che divide un cerchio, non il cerchio.
    pub fn disconnect(&mut self, a: usize, b: usize) -> bool {
        let len = |e: &NetEdge| cub(self, e).arclen(1e-3);
        let Some(i) = (0..self.edges.len()).filter(|i| { let e = &self.edges[*i]; a != b && (e.a == a && e.b == b || e.a == b && e.b == a) }).min_by(|x, y| len(&self.edges[*x]).total_cmp(&len(&self.edges[*y]))) else { return false };
        let mut e = Edit::new(self);
        self.edges.remove(i);
        e.own.remove(i);
        e.finish(self);
        true
    }
    /// Toglie dei bordi: le regioni ai due lati diventano una.
    pub fn drop_edges(&mut self, v: &[usize]) {
        let mut v: Vec<usize> = v.iter().copied().filter(|i| *i < self.edges.len()).collect();
        v.sort();
        v.dedup();
        let mut e = Edit::new(self);
        for i in v.into_iter().rev() { self.edges.remove(i); e.own.remove(i); }
        e.finish(self);
    }
    /// Toglie dei nodi ricollegando i loro vicini.
    pub fn drop_verts(&mut self, v: &[usize]) {
        let mut e = Edit::new(self);
        for i in v.iter().filter(|i| **i < self.verts.len()).copied().collect::<Vec<_>>() { e.remove(self, i) }
        e.finish(self);
    }
    /// Toglie una zona e i bordi che non servono più a nessuno; con `bare` anche gli altri fra due zone vuote.
    pub fn drop_face(&mut self, k: usize, bare: bool) {
        if k >= self.faces.len() { return }
        // in una rete tutta senza colore le zone vicine non sono vuote: sono fatte così
        let lines = self.faces.iter().all(|f| f.paint.is_none());
        self.faces[k].paint = None;
        let mut e = Edit::new(self);
        let empty = |o: &Own| match o { Own::Face(i) => *i == k || !lines && e.paints[*i].is_none(), _ => true };
        let gone: Vec<usize> = (0..self.edges.len()).filter(|i| e.own[*i].iter().all(empty) && (bare && !lines || e.own[*i].contains(&Own::Face(k)))).collect();
        for i in gone.into_iter().rev() { self.edges.remove(i); e.own.remove(i); }
        e.finish(self);
    }
    /// Sostituisce dei nodi con uno solo, nel loro baricentro. None: sono meno di due o non resterebbe nessun bordo.
    pub fn fuse(&mut self, v: &[usize]) -> Option<usize> {
        let mut v: Vec<usize> = v.iter().copied().filter(|i| *i < self.verts.len()).collect();
        v.sort();
        v.dedup();
        if v.len() < 2 { return None }
        let mut n = self.clone();
        let mut e = Edit::new(&n);
        let c = (v.iter().fold(kurbo::Vec2::ZERO, |s, i| s + n.verts[*i].to_vec2()) / v.len() as f64).to_point();
        for i in &v { let d = c - n.verts[*i]; n.move_vert(*i, d) }
        // i bordi fra i nodi fusi spariscono, gli altri arrivano tutti al primo
        for i in (0..n.edges.len()).rev() {
            let (a, b) = (n.edges[i].a, n.edges[i].b);
            if a != b && v.contains(&a) && v.contains(&b) { n.edges.remove(i); e.own.remove(i); }
        }
        for x in &mut n.edges {
            if v.contains(&x.a) { x.a = v[0] }
            if v.contains(&x.b) { x.b = v[0] }
        }
        e.overlap(&mut n, v[0]);
        if n.edges.is_empty() { return None }
        e.finish(&mut n);
        let k = n.verts.iter().position(|p| *p == c);
        *self = n;
        k.or(Some(0))
    }
    /// Aggiunge un nodo su un bordo, senza cambiarne la forma.
    pub fn add_vert(&mut self, i: usize, t: f64) -> usize {
        let mut e = Edit::new(self);
        let v = e.split(self, i, t);
        e.finish(self);
        v
    }
    pub fn nearest_edge(&self, p: Point) -> Option<(usize, f64, f64)> {
        self.edges.iter().enumerate().map(|(i, e)| { let k = cub(self, e).nearest(p, 1e-3); (i, k.t, k.distance_sq.sqrt()) }).min_by(|a, b| a.2.total_cmp(&b.2))
    }
    /// Zona sotto un punto: la più piccola, se una sta dentro l'altra.
    pub fn face_at(&self, p: Point) -> Option<usize> {
        self.faces.iter().enumerate().filter_map(|(i, f)| {
            let b = self.face_path(f);
            if !b.bounding_box().contains(p) { return None }
            let q = geom::to_poly(&b, true);
            geom::poly_contains(&q, p).then(|| (geom::poly_area(&q).abs(), i))
        }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Color;
    use kurbo::Rect;
    fn col(r: f32) -> Option<Paint> { Some(Paint::Solid(Color::rgb(r, 0., 0.))) }
    fn quad(x0: f64, x1: f64, p: Option<Paint>) -> (kurbo::BezPath, Option<Paint>) { (Rect::new(x0, 0., x1, 10.).to_path(0.1), p) }
    fn v(n: &Network, x: f64, y: f64) -> usize { n.verts.iter().position(|p| (*p - Point::new(x, y)).hypot() < 0.05).unwrap_or_else(|| panic!("{x} {y} {:?}", n.verts)) }
    fn area(n: &Network, i: usize) -> f64 { geom::poly_area(&geom::to_poly(&n.face_path(&n.faces[i]), true)).abs() }
    #[test]
    fn joining_two_nodes_divides_the_region() {
        let mut n = geom::build_network(&[quad(0., 10., col(1.))]);
        let (a, b) = (v(&n, 0., 0.), v(&n, 10., 10.));
        assert!(n.connect(a, b) && !n.connect(a, b));
        assert_eq!((n.faces.len(), n.edges.len()), (2, 5));
        assert!(n.faces.iter().all(|f| f.paint == col(1.)));
        assert!((area(&n, 0) - 50.).abs() < 0.1 && (area(&n, 1) - 50.).abs() < 0.1);
        // la seconda diagonale incrocia la prima: quattro zone e un nodo al centro
        let (a, b) = (v(&n, 10., 0.), v(&n, 0., 10.));
        assert!(n.connect(a, b));
        assert_eq!((n.faces.len(), n.edges.len(), n.verts.len()), (4, 8, 5));
        // ogni zona ha un colore suo
        let i = n.face_at(Point::new(5., 1.)).unwrap();
        n.faces[i].paint = col(0.5);
        assert_eq!(n.faces.iter().filter(|f| f.paint == col(0.5)).count(), 1);
        // e lo conserva quando si taglia altrove
        let (e, t, _) = n.nearest_edge(Point::new(5., 10.)).unwrap();
        n.add_vert(e, t);
        let i = n.face_at(Point::new(5., 1.)).unwrap();
        assert!(n.faces[i].paint == col(0.5) && n.faces.len() == 4);
    }
    #[test]
    fn disconnecting_undoes_connecting() {
        // un cerchio diviso da un diametro: fra i due nodi ci sono tre bordi
        let mut n = geom::build_network(&[(crate::model::ellipse_path(Point::new(5., 5.), 5., 5.), col(1.))]);
        let (a, b) = (v(&n, 0., 5.), v(&n, 10., 5.));
        let was = n.clone();
        assert!(!n.joined(a, b) && !n.disconnect(a, b));
        assert!(n.connect(a, b) && n.joined(a, b));
        assert!(n.disconnect(a, b));
        assert_eq!((n.faces.len(), n.edges.len(), n.verts.len()), (was.faces.len(), was.edges.len(), was.verts.len()));
        assert!(n.faces[0].paint == col(1.) && (area(&n, 0) - area(&was, 0)).abs() < 1e-6);
        // due zone diventano una, col colore di quella che ha più bordo
        let mut n = geom::build_network(&[quad(0., 10., col(1.)), quad(10., 14., col(0.5))]);
        let (a, b) = (v(&n, 10., 0.), v(&n, 10., 10.));
        assert!(n.disconnect(a, b));
        assert!(n.faces.len() == 1 && n.faces[0].paint == col(1.) && (area(&n, 0) - 140.).abs() < 0.1);
    }
    #[test]
    fn deleting_regions_leaves_nothing_behind() {
        let start = || geom::build_network(&[quad(0., 10., col(1.)), quad(10., 20., col(0.5)), quad(20., 30., col(0.2))]);
        let mut n = start();
        let k = n.face_at(Point::new(5., 5.)).unwrap();
        n.drop_face(k, true);
        assert_eq!((n.faces.len(), n.edges.len(), n.verts.len()), (2, 7, 6));
        assert!(n.face_at(Point::new(15., 5.)).is_some_and(|k| n.faces[k].paint == col(0.5)));
        while !n.faces.is_empty() { n.drop_face(0, true) }
        assert!(n.edges.is_empty() && n.verts.is_empty());
        // in mezzo: resta il vuoto, coi vicini intatti
        let mut n = start();
        n.drop_face(n.face_at(Point::new(15., 5.)).unwrap(), true);
        assert_eq!(n.faces.iter().filter(|f| f.paint.is_some()).count(), 2);
        assert_eq!(n.faces.len(), 2);
        // zone già scolorite prima: spariscono insieme all'ultima
        let mut n = start();
        n.faces[0].paint = None;
        n.faces[1].paint = None;
        n.drop_face(2, true);
        assert!(n.edges.is_empty());
        // una rete di sole linee perde solo la zona scelta
        let mut n = geom::build_network(&[quad(0., 10., None), quad(10., 20., None)]);
        n.drop_face(n.face_at(Point::new(5., 5.)).unwrap(), true);
        assert_eq!((n.faces.len(), n.edges.len()), (1, 4));
    }
    #[test]
    fn a_loose_end_joined_closes_its_side() {
        // come nella figura: una linea finisce nel vuoto dentro la zona
        let mut l = kurbo::BezPath::new();
        l.move_to((10., 5.));
        l.line_to((4., 5.));
        let mut n = geom::build_network(&[quad(0., 10., col(1.)), (l, None)]);
        assert_eq!(n.faces.len(), 1);
        let (a, b) = (v(&n, 4., 5.), v(&n, 0., 0.));
        assert!(n.connect(a, b));
        assert_eq!(n.faces.len(), 2);
        assert!(n.faces.iter().all(|f| f.paint == col(1.)));
    }
    #[test]
    fn removing_a_node_joins_its_neighbours() {
        let three = |p: &Network| p.faces.iter().map(|f| f.paint.clone()).collect::<Vec<_>>();
        let mut n = geom::build_network(&[quad(0., 10., col(1.)), quad(10., 20., col(0.5))]);
        // due bordi: diventano uno solo
        let k = v(&n, 0., 0.);
        n.drop_verts(&[k]);
        assert_eq!((n.verts.len(), n.edges.len(), n.faces.len()), (5, 6, 2), "{:?}", n.edges);
        assert!((area(&n, n.face_at(Point::new(8., 8.)).unwrap()) - 50.).abs() < 0.1);
        assert!(three(&n).contains(&col(1.)) && three(&n).contains(&col(0.5)));
        // a metà del lato in comune: il triangolo nuovo prende il colore di una delle due zone
        let mut n = geom::build_network(&[quad(0., 10., col(1.)), quad(10., 20., col(0.5))]);
        let k = v(&n, 10., 10.);
        n.drop_verts(&[k]);
        assert_eq!((n.verts.len(), n.edges.len(), n.faces.len()), (5, 7, 3));
        assert!(n.faces.iter().all(|f| f.paint.is_some()));
        // un nodo isolato in mezzo a quattro: i vicini si collegano in giro
        let mut n = geom::build_network(&[quad(0., 10., col(1.))]);
        for (a, b) in [((0., 0.), (10., 10.)), ((10., 0.), (0., 10.))] { let (a, b) = (v(&n, a.0, a.1), v(&n, b.0, b.1)); n.connect(a, b); }
        let k = v(&n, 5., 5.);
        n.drop_verts(&[k]);
        assert_eq!((n.verts.len(), n.edges.len(), n.faces.len()), (4, 4, 1));
        assert_eq!(n.faces[0].paint, col(1.));
        // tre bordi: al loro posto un triangolo
        let mut n = Network { verts: [(0., 0.), (10., 0.), (5., 10.), (5., 4.)].iter().map(|p| Point::from(*p)).collect(), ..Default::default() };
        for i in 0..3 { let e = edge(i, 3, &n.verts); n.edges.push(e) }
        n.drop_verts(&[3]);
        assert_eq!((n.verts.len(), n.edges.len(), n.faces.len()), (3, 3, 1));
        // tutti: non resta niente
        n.drop_verts(&[0, 1, 2]);
        assert!(n.edges.is_empty() && n.verts.is_empty());
    }
    #[test]
    fn fusing_nodes_leaves_one_in_the_middle() {
        // il lato in comune si riduce a un punto: due triangoli, ognuno con il suo colore
        let two = || geom::build_network(&[quad(0., 10., col(1.)), quad(10., 20., col(0.5))]);
        let mut n = two();
        let (a, b) = (v(&n, 10., 0.), v(&n, 10., 10.));
        let k = n.fuse(&[a, b]).unwrap();
        assert!((n.verts[k] - Point::new(10., 5.)).hypot() < 1e-9);
        assert_eq!((n.verts.len(), n.edges.len(), n.faces.len()), (5, 6, 2));
        assert!(n.faces.iter().any(|f| f.paint == col(1.)) && n.faces.iter().any(|f| f.paint == col(0.5)));
        // un triangolo schiacciato sparisce e non cede il suo colore ai vicini
        let mut n = two();
        let (a, b) = (v(&n, 0., 0.), v(&n, 10., 10.));
        n.connect(a, b);
        let i = n.face_at(Point::new(2., 8.)).unwrap();
        n.faces[i].paint = col(0.2);
        let (a, b) = (v(&n, 0., 0.), v(&n, 0., 10.));
        n.fuse(&[a, b]).unwrap();
        assert_eq!((n.verts.len(), n.edges.len(), n.faces.len()), (5, 6, 2));
        assert!(n.faces.iter().all(|f| f.paint != col(0.2)));
        // la linea che finisce nel vuoto si attacca al nodo
        let mut l = kurbo::BezPath::new();
        l.move_to((10., 5.));
        l.line_to((4., 5.));
        let mut n = geom::build_network(&[quad(0., 10., col(1.)), (l, None)]);
        let (a, b) = (v(&n, 4., 5.), v(&n, 0., 0.));
        n.fuse(&[a, b]).unwrap();
        assert_eq!((n.faces.len(), n.faces.iter().filter(|f| f.paint == col(1.)).count()), (2, 2));
        assert!(n.fuse(&[0]).is_none());
        let all: Vec<usize> = (0..n.verts.len()).collect();
        let was = n.clone();
        assert!(n.fuse(&all).is_none() && n == was);
    }
    #[test]
    fn straight_edges_stay_straight() {
        let mut n = geom::build_network(&[quad(0., 10., col(1.)), quad(10., 20., None)]);
        let k = v(&n, 10., 10.);
        n.move_vert(k, kurbo::Vec2::new(3., 7.));
        assert!((0..n.edges.len()).all(|i| is_straight(&n, i)));
        n.edges[0].ha += kurbo::Vec2::new(4., 4.);
        let (a, h) = (n.edges[0].a, n.edges[0].ha);
        n.move_vert(a, kurbo::Vec2::new(1., 0.));
        assert_eq!(n.edges[0].ha, h + kurbo::Vec2::new(1., 0.));
    }
    #[test]
    fn a_curve_keeps_its_shape_without_the_middle_node() {
        let c = kurbo::Circle::new((0., 0.), 50.).to_path(0.01);
        let mut n = geom::build_network(&[(c, col(1.))]);
        let (e, t, _) = n.nearest_edge(Point::new(40., 30.)).unwrap();
        let k = n.add_vert(e, t);
        let before = area(&n, 0);
        n.drop_verts(&[k]);
        assert!((area(&n, 0) - before).abs() < before * 0.01, "{} {before}", area(&n, 0));
    }
    #[test]
    fn edges_that_almost_match_stay_simple() {
        // due regioni disegnate a parte, col bordo in comune uguale o diverso di un centesimo: un bordo solo, nessun nodo in più
        let p = |s: &str| (kurbo::BezPath::from_svg(s).unwrap(), col(1.));
        for low in ["M400 280C480 250 560 310 640 280V480H400Z", "M400 280C480.01 250.02 559.98 310.01 640 280V480H400Z", "M640 280C559.98 310.01 480.01 250.02 400 280V480H640Z"] {
            let n = geom::build_network(&[p("M400 100C480 70 560 130 640 100V280C560 310 480 250 400 280Z"), p(low)]);
            assert_eq!((n.verts.len(), n.edges.len(), n.faces.len()), (6, 7, 2), "{low}");
        }
        // il bordo di uno è più lungo: si divide solo dove finisce l'altro
        let n = geom::build_network(&[p("M0 0H100V50H0Z"), p("M30 50H70V90H30Z")]);
        assert_eq!((n.verts.len(), n.edges.len(), n.faces.len()), (8, 9, 2));
        // un incrocio molto obliquo resta un incrocio
        let n = geom::build_network(&[p("M0 0H100V50H0Z"), p("M-10 24.5L110 25.5V80H-10Z")]);
        assert_eq!((n.verts.len(), n.faces.len()), (10, 3));
    }
}
