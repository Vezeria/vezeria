//! Costruttore di forme. Le figure si dividono agli incroci senza ricalcolarne le curve: da lì si possono togliere i pezzi
//! di linea fra un incrocio e l'altro, oppure unire le zone chiuse.
use crate::geom::{self, Poly};
use crate::i18n::tr;
use crate::model::*;
use crate::{netops, ops};
use kurbo::{BezPath, CubicBez, Line, ParamCurve, ParamCurveNearest, PathSeg, Point, Rect, Shape};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Oltre questo numero di curve si chiede di selezionare meno figure.
const MANY: usize = 2500;

/// Un pezzo di linea fra due incroci.
pub struct Piece {
    pub id: Id,
    /// tracciato dell'oggetto e posizione lungo di esso; in una rete, il numero del bordo
    sub: usize,
    at: usize,
    pub path: BezPath,
    bb: Rect,
}
struct Zone { bb: Rect, poly: Poly, pub path: BezPath, owners: Vec<Id> }
/// Le figure su cui si lavora, già divise. Si rifà solo quando il disegno o la selezione cambiano.
pub struct Plan {
    pub key: (usize, u64, Vec<Id>, bool),
    ids: Vec<Id>,
    pub pieces: Vec<Piece>,
    zones: Vec<Zone>,
    net: Network,
    /// da quale curva viene ogni bordo, e quale tratto ne è
    from: Vec<(usize, f64, f64)>,
    curves: Vec<CubicBez>,
    of: Vec<Id>,
    pub too_many: bool,
}
fn cubics(b: &BezPath) -> Vec<Vec<CubicBez>> {
    let mut v: Vec<Vec<CubicBez>> = vec![];
    for e in crate::model::bez_to_subs(b) {
        let n = e.nodes.len();
        let c: Vec<CubicBez> = (0..if e.closed { n } else { n.saturating_sub(1) }).map(|i| geom::seg(&e, i)).filter(|c| PathSeg::Cubic(*c).bounding_box().width().max(PathSeg::Cubic(*c).bounding_box().height()) > 1e-7).collect();
        v.push(c);
    }
    v
}
fn is_closed(c: &[CubicBez], eps: f64) -> bool { matches!((c.first(), c.last()), (Some(a), Some(z)) if (a.p0 - z.p3).hypot() < eps) }
fn filled(n: &Node) -> bool { n.style.iter().any(|s| s.visible && matches!(s.look, Look::Fill { .. })) }
fn evenodd(n: &Node) -> bool { n.style.iter().any(|s| matches!(s.look, Look::Fill { evenodd: true, .. })) }
fn join(v: &[CubicBez], close: bool) -> BezPath {
    let mut b = BezPath::new();
    for (i, c) in v.iter().enumerate() {
        if i == 0 { b.move_to(c.p0) }
        b.curve_to(c.p1, c.p2, c.p3);
    }
    if close { b.close_path() }
    b
}

impl Plan {
    /// Con almeno due figure scelte si lavora su quelle, altrimenti su tutto ciò che si vede e non è bloccato.
    pub fn new(d: &Doc, key: (usize, u64, Vec<Id>, bool)) -> Plan {
        let (sel, zones) = (&key.2, key.3);
        let ok = |n: &Node| !matches!(n.kind, Kind::Image(_) | Kind::Graph(_) | Kind::Chart(_) | Kind::Blend { .. } | Kind::Text(_) | Kind::Clone(_)) && n.children().is_none();
        let all: Vec<Id> = d.walk_editable().iter().filter(|n| ok(&n.0)).map(|n| n.0.id).collect();
        let inside = |i: &Id| { let mut k = Some(*i); while let Some(j) = k { if sel.contains(&j) { return true } k = d.parent(j) } false };
        let mut ids: Vec<Id> = if sel.is_empty() { all.clone() } else { all.iter().copied().filter(|i| inside(i)).collect() };
        if ids.len() < 2 && !ids.first().is_some_and(|i| netops::is_net(d, *i)) { ids = all }
        let mut p = Plan { key, ids: vec![], pieces: vec![], zones: vec![], net: Network::default(), from: vec![], curves: vec![], of: vec![], too_many: false };
        let shapes: Vec<(Id, BezPath)> = ids.iter().filter_map(|i| {
            let (n, w) = d.find(*i)?;
            Some((*i, match &n.kind { Kind::Net(net) => w * n.xf * net.edges_path(), _ => ops::doc_path(d, *i)? }))
        }).filter(|s| !s.1.elements().is_empty()).collect();
        p.ids = shapes.iter().map(|s| s.0).collect();
        if shapes.iter().map(|s| s.1.elements().len()).sum::<usize>() > MANY { p.too_many = true; return p }
        let Some(bb) = shapes.iter().map(|s| s.1.bounding_box()).reduce(|a, b| a.union(b)) else { return p };
        let eps = (bb.width().max(bb.height()) * 1e-5).max(1e-5);
        if zones { p.find_zones(d, &shapes, eps * 10.) } else { p.find_pieces(d, &shapes, eps) }
        p
    }

    // ---------- Linee ----------
    fn find_pieces(&mut self, d: &Doc, shapes: &[(Id, BezPath)], eps: f64) {
        struct Run { id: Id, sub: usize, net: bool, c: Vec<CubicBez>, bb: Vec<Rect> }
        let runs: Vec<Run> = shapes.iter().flat_map(|(id, b)| {
            let net = netops::is_net(d, *id);
            cubics(b).into_iter().enumerate().filter(|r| !r.1.is_empty()).map(move |(sub, c)| Run { id: *id, sub, net, bb: c.iter().map(|c| c.bounding_box()).collect(), c }).collect::<Vec<_>>()
        }).collect();
        for (i, r) in runs.iter().enumerate() {
            // i bordi di una rete sono già divisi
            if r.net { self.pieces.push(Piece { id: r.id, sub: r.sub, at: 0, path: join(&r.c, false), bb: r.bb[0] }); continue }
            let n = r.c.len();
            let mut cuts: Vec<f64> = vec![];
            for (k, c) in r.c.iter().enumerate() {
                if let Some((a, b)) = geom::own_cross(c) { cuts.extend([k as f64 + a, k as f64 + b]) }
                for (j, o) in runs.iter().enumerate() {
                    for (m, e) in o.c.iter().enumerate() {
                        let near = r.bb[k].inflate(eps * 4., eps * 4.);
                        let bb = o.bb[m];
                        if i == j && m == k || near.x1 < bb.x0 || near.x0 > bb.x1 || near.y1 < bb.y0 || near.y0 > bb.y1 { continue }
                        // due curve vicine dello stesso tracciato si toccano per forza
                        let next = i == j && ((m + 1) % n == k || (k + 1) % n == m);
                        for (a, b) in geom::cross(c, e, eps) {
                            if next && (a < 1e-3 || a > 1. - 1e-3) && (b < 1e-3 || b > 1. - 1e-3) { continue }
                            if i != j && geom::along(c, a, e, b, eps) { continue }
                            cuts.push(k as f64 + a);
                        }
                        if i == j { continue }
                        // una linea che finisce proprio qui
                        for q in [e.p0, e.p3] { if near.contains(q) { let h = PathSeg::Cubic(*c).nearest(q, 1e-9); if h.distance_sq.sqrt() < eps * 4. { cuts.push(k as f64 + h.t) } } }
                    }
                }
            }
            let point = |t: f64| { let k = (t as usize).min(n - 1); r.c[k].eval(t - k as f64) };
            let close = is_closed(&r.c, eps * 4.);
            cuts.sort_by(f64::total_cmp);
            cuts.dedup_by(|a, b| (point(*a) - point(*b)).hypot() < eps * 40. && *a - *b < 0.2);
            if close && cuts.len() > 1 && (point(cuts[0]) - point(*cuts.last().unwrap())).hypot() < eps * 40. && cuts[0] + n as f64 - cuts.last().unwrap() < 0.2 { cuts.pop(); }
            if !close { cuts.retain(|t| (point(*t) - point(0.)).hypot() > eps * 40. && (point(*t) - point(n as f64)).hypot() > eps * 40. || (*t > 0.2 && *t < n as f64 - 0.2)) }
            let ends: Vec<(f64, f64)> = if cuts.is_empty() { vec![(0., n as f64)] }
                else if close { (0..cuts.len()).map(|i| (cuts[i], if i + 1 < cuts.len() { cuts[i + 1] } else { cuts[0] + n as f64 })).collect() }
                else { let mut v = vec![0.]; v.extend(&cuts); v.push(n as f64); v.windows(2).map(|w| (w[0], w[1])).collect() };
            for (at, (a, b)) in ends.into_iter().enumerate() {
                let c = span(&r.c, a, b);
                if c.is_empty() { continue }
                let path = join(&c, false);
                self.pieces.push(Piece { id: r.id, sub: r.sub, at, bb: path.bounding_box(), path });
            }
        }
    }
    /// Il pezzo di linea sotto il puntatore.
    pub fn piece_at(&self, q: Point, tol: f64) -> Option<usize> {
        let mut best: Option<(f64, usize)> = None;
        for (i, p) in self.pieces.iter().enumerate().filter(|p| p.1.bb.inflate(tol, tol).contains(q)) {
            for s in p.path.segments() {
                let d = s.nearest(q, 1e-4).distance_sq.sqrt();
                // a pari distanza vince quello che sta sopra
                if d <= best.map_or(tol, |b| b.0) { best = Some((d, i)) }
            }
        }
        best.map(|b| b.1)
    }
    /// I pezzi attraversati muovendosi da `a` a `b`.
    pub fn crossed(&self, a: Point, b: Point) -> Vec<usize> {
        let l = Line::new(a, b);
        let r = Rect::from_points(a, b);
        if (b - a).hypot() < 1e-9 { return vec![] }
        self.pieces.iter().enumerate().filter(|(_, p)| p.bb.x0 <= r.x1 && p.bb.x1 >= r.x0 && p.bb.y0 <= r.y1 && p.bb.y1 >= r.y0)
            .filter(|(_, p)| p.path.segments().any(|s| s.intersect_line(l).iter().any(|h| (0. ..=1.).contains(&h.line_t)))).map(|p| p.0).collect()
    }
    /// Toglie i pezzi scelti. Le curve che restano non cambiano forma. Restituisce gli oggetti rimasti.
    pub fn drop_pieces(&self, d: &mut Doc, gone: &BTreeSet<usize>) -> Vec<Id> {
        let hit: BTreeSet<Id> = gone.iter().map(|i| self.pieces[*i].id).collect();
        let mut left = vec![];
        for id in &self.ids {
            if !hit.contains(id) { left.push(*id); continue }
            let mine: Vec<(usize, &Piece)> = self.pieces.iter().enumerate().filter(|p| p.1.id == *id).collect();
            if netops::is_net(d, *id) {
                let cut: Vec<usize> = mine.iter().filter(|p| gone.contains(&p.0)).map(|p| p.1.sub).collect();
                let mut empty = false;
                d.edit(*id, |n| if let Kind::Net(n) = &mut n.kind { n.drop_edges(&cut); empty = n.edges.is_empty() });
                if empty { d.remove(*id); } else { left.push(*id) }
                continue;
            }
            let mut subs: BTreeMap<usize, Vec<(usize, &Piece)>> = BTreeMap::new();
            for p in mine { subs.entry(p.1.sub).or_default().push(p) }
            let (mut out, mut opened) = (BezPath::new(), false);
            for v in subs.into_values() {
                let c: Vec<Vec<CubicBez>> = v.iter().map(|p| p.1.path.segments().map(geom::cubic).collect()).collect();
                let tip = c.last().unwrap().last().unwrap().p3;
                let close = (c[0][0].p0 - tip).hypot() < 1e-3 * (1. + v[0].1.bb.width().max(v[0].1.bb.height()));
                let keep: Vec<bool> = v.iter().map(|p| !gone.contains(&p.0)).collect();
                if keep.iter().all(|k| *k) { out.extend(join(&c.concat(), close)); continue }
                opened |= close;
                let n = keep.len();
                // in un tracciato chiuso si comincia subito dopo un pezzo tolto
                let st = if close { keep.iter().position(|k| !*k).unwrap() } else { 0 };
                let mut run: Vec<CubicBez> = vec![];
                for k in (0..n).map(|i| (st + i) % n) {
                    if keep[k] { run.extend(&c[k]) } else if !run.is_empty() { out.extend(join(&std::mem::take(&mut run), false)) }
                }
                if !run.is_empty() { out.extend(join(&run, false)) }
            }
            if out.elements().is_empty() { d.remove(*id); continue }
            ops::set_doc_path(d, *id, &tidy(&out));
            // una figura aperta non si riempie: il colore passerebbe dritto da un capo all'altro
            if opened { d.edit(*id, |n| {
                let line = n.style.iter().any(|s| s.visible && matches!(s.look, Look::Stroke(_)));
                if line { n.style.retain(|s| !matches!(s.look, Look::Fill { .. })) } else if let Some(p) = n.style.iter().rev().find(|s| s.visible).map(|s| s.paint().clone()) {
                    let mut s = Stroke::new(Color::black(), 1.);
                    s.paint = p;
                    n.style = vec![AppItem::stroke(s)];
                }
            }); }
            left.push(*id);
        }
        left
    }

    // ---------- Zone ----------
    fn find_zones(&mut self, d: &Doc, shapes: &[(Id, BezPath)], eps: f64) {
        let mut area: Vec<(Id, Option<Poly>, Rect)> = vec![];
        for (id, b) in shapes {
            let Some(n) = d.node(*id) else { continue };
            let net = netops::is_net(d, *id);
            let mut all = !net;
            for mut c in cubics(b) {
                if c.is_empty() { continue }
                if !net && !is_closed(&c, eps) {
                    // un riempimento aperto si chiude con un lato dritto; una linea aperta divide soltanto
                    if filled(n) { let (a, z) = (c.last().unwrap().p3, c[0].p0); c.push(CubicBez::new(a, a.lerp(z, 1. / 3.), a.lerp(z, 2. / 3.), z)) } else { all = false }
                }
                self.of.extend(vec![*id; c.len()]);
                self.curves.extend(c);
            }
            let poly = if net { Some(netops::regions(d, *id).into_iter().flat_map(|r| r.0).collect()) } else { all.then(|| geom::to_poly(b, evenodd(n))) };
            area.push((*id, poly, b.bounding_box()));
        }
        let (net, from) = geom::arrange(&self.curves, eps);
        let faces = geom::net_faces(&net, eps);
        self.zones = faces.iter().map(|f| {
            let path = net.face_path(f);
            let poly = geom::to_poly(&path, true);
            let q = geom::interior(&poly);
            let owners = area.iter().filter(|a| q.is_some_and(|q| a.2.contains(q) && a.1.as_ref().is_some_and(|p| geom::poly_contains(p, q)))).map(|a| a.0).collect();
            Zone { bb: path.bounding_box(), poly, path, owners }
        }).collect();
        (self.net, self.from) = (net, from);
        self.net.faces = faces;
    }
    pub fn zone_at(&self, q: Point) -> Option<usize> { self.zones.iter().position(|z| z.bb.contains(q) && geom::poly_contains(&z.poly, q)) }
    pub fn zone_path(&self, i: usize) -> &BezPath { &self.zones[i].path }
    /// Contorno di un insieme di zone, con le curve di partenza riunite dove non serve più dividerle.
    fn outline(&self, v: &[usize]) -> BezPath {
        let mut half: BTreeSet<(usize, bool)> = BTreeSet::new();
        for (e, r) in v.iter().flat_map(|i| self.net.faces[*i].cycles.iter().flatten()) { if !half.remove(&(*e, !*r)) { half.insert((*e, *r)); } }
        let ends = |h: (usize, bool)| { let e = &self.net.edges[h.0]; if h.1 { (e.b, e.a) } else { (e.a, e.b) } };
        let mut out: HashMap<usize, Vec<(usize, bool)>> = HashMap::new();
        for h in &half { out.entry(ends(*h).0).or_default().push(*h) }
        let mut path = BezPath::new();
        while let Some(st) = half.iter().next().copied() {
            let (mut ring, mut h) = (vec![], st);
            loop {
                half.remove(&h);
                ring.push(h);
                let Some(v) = out.get(&ends(h).1) else { break };
                let Some(n) = v.iter().copied().find(|n| half.contains(n)) else { break };
                h = n;
            }
            path.extend(self.ring(&ring));
        }
        path
    }
    fn ring(&self, ring: &[(usize, bool)]) -> BezPath {
        // tratti consecutivi della stessa curva
        let follows = |a: (usize, bool), b: (usize, bool)| {
            let (x, y) = (self.from[a.0], self.from[b.0]);
            x.0 == y.0 && a.1 == b.1 && (if a.1 { x.1 - y.2 } else { y.1 - x.2 }).abs() < 1e-9
        };
        let n = ring.len();
        let st = (0..n).find(|i| !follows(ring[(i + n - 1) % n], ring[*i])).unwrap_or(0);
        let mut v: Vec<CubicBez> = vec![];
        let mut i = 0;
        while i < n {
            let a = ring[(st + i) % n];
            let mut z = a;
            while i + 1 < n && follows(z, ring[(st + i + 1) % n]) { i += 1; z = ring[(st + i) % n] }
            i += 1;
            let (ea, ez) = (&self.net.edges[a.0], &self.net.edges[z.0]);
            let (p, q) = if a.1 { (self.net.verts[ea.b], self.net.verts[ez.a]) } else { (self.net.verts[ea.a], self.net.verts[ez.b]) };
            let (k, t0, t1) = if a.1 { (self.from[a.0].0, self.from[z.0].1, self.from[a.0].2) } else { (self.from[a.0].0, self.from[a.0].1, self.from[z.0].2) };
            let mut c = if t0 == 0. && t1 == 1. { self.curves[k] } else { self.curves[k].subsegment(t0..t1) };
            if a.1 { c = CubicBez::new(c.p3, c.p2, c.p1, c.p0) }
            // gli incroci sono punti in comune: le curve vicine arrivano proprio lì
            v.push(CubicBez::new(p, c.p1 + (p - c.p0), c.p2 + (q - c.p3), q));
        }
        join(&v, true)
    }
    /// Unisce le zone scelte in una figura nuova e le toglie alle altre; con `erase` le toglie e basta.
    pub fn merge(&self, d: &mut Doc, picked: &[usize], erase: bool) -> Option<Vec<Id>> {
        let first = *picked.first()?;
        // una rete ha le sue regole: lì la zona presa diventa una sua regione
        if picked.iter().any(|z| self.zones[*z].owners.iter().any(|i| netops::is_net(d, *i))) {
            let p: Vec<Point> = picked.iter().filter_map(|z| geom::interior(&self.zones[*z].poly)).collect();
            return ops::shape_build_net(d, &self.ids, &p, erase);
        }
        let touched: BTreeSet<Id> = picked.iter().flat_map(|z| self.zones[*z].owners.iter().copied()).collect();
        if erase && touched.is_empty() { return None }
        // lo stile è quello della figura più in alto sotto il primo punto; fra linee aperte, di una di quelle che la chiudono
        let near = || self.net.faces[first].cycles.iter().flatten().map(|e| self.of[self.from[e.0].0]).max_by_key(|i| self.ids.iter().position(|x| x == i));
        let model = self.zones[first].owners.last().copied().or_else(near)?;
        let style = d.find(model).map(|(n, p)| ops::world_style(n, p * n.xf))?;
        let last = *self.ids.last()?;
        let shape = self.outline(picked);
        let new = Node { xf: d.parent_world(last).inverse(), ..Node::new(tr("ui.shape"), Kind::Path(bez_to_subs(&shape)), style) };
        let mut out = vec![];
        let fresh = new.id;
        if !erase { d.siblings(last, |v, i| v.insert(i + 1, new.into())); }
        for id in &self.ids {
            if !touched.contains(id) { out.push(*id); continue }
            let rest: Vec<usize> = (0..self.zones.len()).filter(|z| !picked.contains(z) && self.zones[*z].owners.contains(id)).collect();
            if rest.is_empty() { d.remove(*id); continue }
            ops::set_doc_path(d, *id, &self.outline(&rest));
            out.push(*id);
        }
        if !erase { out.push(fresh) }
        Some(out)
    }
}
/// Le curve fra due posizioni lungo un tracciato (`b` può superare la fine: si ricomincia da capo).
fn span(c: &[CubicBez], a: f64, b: f64) -> Vec<CubicBez> {
    let n = c.len();
    let (mut v, mut t) = (vec![], a);
    while t < b - 1e-9 {
        let k = (t + 1e-9) as usize;
        let e = ((k + 1) as f64).min(b);
        let (x, y) = ((t - k as f64).max(0.), (e - k as f64).min(1.));
        let s = c[k % n];
        if y - x > 1e-7 { v.push(if x == 0. && y == 1. { s } else { s.subsegment(x..y) }) }
        t = e;
    }
    v
}
/// Due pezzi dello stesso arco rimasti uno dopo l'altro tornano una curva sola.
fn tidy(b: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    for s in bez_to_subs(b) {
        let n = s.nodes.len();
        let c: Vec<CubicBez> = (0..if s.closed { n } else { n - 1 }).map(|i| geom::seg(&s, i)).collect();
        let mut v: Vec<CubicBez> = vec![];
        for c in c { match v.last_mut().and_then(|l| one(l, &c)) { Some(m) => *v.last_mut().unwrap() = m, None => v.push(c) } }
        if s.closed && v.len() > 2 { if let Some(m) = one(v.last().unwrap(), &v[0]) { v[0] = m; v.pop(); } }
        out.extend(join(&v, s.closed));
    }
    out
}
/// La curva che si otterrebbe senza la divisione, se le due sono davvero pezzi della stessa.
fn one(a: &CubicBez, b: &CubicBez) -> Option<CubicBez> {
    let (u, w) = (a.p3 - a.p2, b.p1 - b.p0);
    let (x, y) = (u.hypot(), w.hypot());
    if (a.p3 - b.p0).hypot() > 1e-6 || x < 1e-9 || y < 1e-9 || u.cross(w).abs() > x * y * 1e-4 || u.dot(w) <= 0. { return None }
    // dividendo una curva in t, le maniglie ai due lati del taglio stanno fra loro come t e 1 - t
    let t = x / (x + y);
    let m = CubicBez::new(a.p0, a.p0 + (a.p1 - a.p0) / t, b.p3 + (b.p2 - b.p3) / (1. - t), b.p3);
    let (p, q) = (m.subsegment(0. ..t), m.subsegment(t..1.));
    let size = (a.p3 - a.p0).hypot() + (b.p3 - b.p0).hypot();
    let off = [(p.p1, a.p1), (p.p2, a.p2), (p.p3, a.p3), (q.p1, b.p1), (q.p2, b.p2)].iter().map(|(a, b)| (*a - *b).hypot()).fold(0., f64::max);
    (off < size * 1e-5).then_some(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::ParamCurveArclen;
    fn ring(d: &mut Doc, x: f64, y: f64, r: f64) -> Id {
        let l = d.layers[0].id;
        ops::add(d, l, Node::new("c", Kind::Ellipse { cx: x, cy: y, rx: r, ry: r, arc: None }, vec![AppItem::stroke(Stroke::new(Color::black(), 2.))]))
    }
    fn plan(d: &Doc, sel: &[Id], zones: bool) -> Plan { Plan::new(d, (0, 0, sel.to_vec(), zones)) }
    fn nodes(d: &Doc, i: Id) -> usize { match &d.node(i).unwrap().kind { Kind::Path(p) => p.iter().map(|s| s.nodes.len()).sum(), _ => 0 } }
    fn long(d: &Doc, i: Id) -> f64 { ops::doc_path(d, i).unwrap().segments().map(|s| s.arclen(1e-4)).sum() }
    /// Cerchi che si incrociano in tanti modi, come nella costruzione di un marchio.
    fn many() -> (Doc, Vec<Id>) {
        let mut d = Doc::new(600., 600.);
        let v = (0..14).map(|i| { let a = i as f64 * 2.4; let r = 40. + (i * 37 % 110) as f64; ring(&mut d, 300. + a.cos() * i as f64 * 11., 300. + a.sin() * i as f64 * 9., r) }).collect();
        (d, v)
    }
    #[test]
    fn a_piece_goes_from_crossing_to_crossing() {
        let mut d = Doc::new(300., 300.);
        let (a, b) = (ring(&mut d, 100., 100., 50.), ring(&mut d, 160., 100., 50.));
        let p = plan(&d, &[a, b], false);
        assert_eq!(p.pieces.len(), 4);
        // il pezzo di `a` dentro `b`: si tocca in un punto qualunque
        let i = p.piece_at(Point::new(149., 104.), 3.).unwrap();
        assert!(p.pieces[i].id == a && p.piece_at(Point::new(100., 100.), 3.).is_none());
        assert_eq!(p.crossed(Point::new(145., 98.), Point::new(155., 99.)), vec![i]);
        let whole = long(&d, a);
        let left = p.drop_pieces(&mut d, &[i].into());
        assert_eq!(left, vec![a, b]);
        let Kind::Path(s) = &d.node(a).unwrap().kind else { panic!() };
        assert!(s.len() == 1 && !s[0].closed);
        // ciò che resta sta ancora esattamente sul cerchio, e finisce sugli incroci
        let half = (30f64 / 50.).acos();
        assert!((long(&d, a) - whole * (1. - half / std::f64::consts::PI)).abs() < 0.05, "{}", long(&d, a));
        for s in ops::doc_path(&d, a).unwrap().segments() { for k in 0..9 { assert!(((s.eval(k as f64 / 8.) - Point::new(100., 100.)).hypot() - 50.).abs() < 0.03) } }
        assert!(nodes(&d, a) <= 6 && (long(&d, b) - whole).abs() < 1e-3, "{} {}", nodes(&d, a), long(&d, b) - whole);
        // tolto quel pezzo, `b` non è più divisa lì dentro: i suoi due archi toccano ancora i capi di `a`
        let p = plan(&d, &[a, b], false);
        assert_eq!(p.pieces.iter().filter(|p| p.id == a).count(), 1);
        assert_eq!(p.pieces.iter().filter(|p| p.id == b).count(), 2);
        // togliendo tutto l'oggetto sparisce
        let all: BTreeSet<usize> = (0..p.pieces.len()).filter(|i| p.pieces[*i].id == a).collect();
        assert_eq!(p.drop_pieces(&mut d, &all), vec![b]);
        assert!(d.node(a).is_none());
        assert_eq!(plan(&d, &[], false).pieces.len(), 1);
    }
    #[test]
    fn every_line_but_the_outline() {
        // da quattordici cerchi si tolgono tutte le linee interne: resta il contorno esterno, da riempire col secchiello
        let (mut d, v) = many();
        let p = plan(&d, &v, false);
        let t = std::time::Instant::now();
        let gone: BTreeSet<usize> = (0..p.pieces.len()).filter(|i| {
            let s: Vec<PathSeg> = p.pieces[*i].path.segments().collect();
            let q = s[s.len() / 2].eval(0.5);
            v.iter().any(|k| { let Kind::Ellipse { cx, cy, rx, .. } = d.node(*k).unwrap().kind else { return false }; (q - Point::new(cx, cy)).hypot() < rx - 1e-3 })
        }).collect();
        assert!(gone.len() > 60);
        let left = p.drop_pieces(&mut d, &gone);
        assert!(!left.is_empty() && t.elapsed().as_secs() < 5);
        let z = plan(&d, &left, true);
        assert_eq!(z.zones.len(), 1, "{:?}", left.len());
        let l = d.layers[0].id;
        assert!(ops::bucket(&mut d, Point::new(300., 300.), 0., Paint::Solid(Color::rgb(0., 0.5, 1.)), l).is_ok());
    }
    #[test]
    fn zones_keep_exact_curves() {
        let (mut d, v) = many();
        let was: f64 = { let p: Vec<Poly> = v.iter().map(|i| geom::to_poly(&ops::doc_path(&d, *i).unwrap(), false)).collect(); geom::poly_area(&p.iter().fold(vec![], |a, b| geom::boolean(&a, b, geom::Op::Union))).abs() };
        let p = plan(&d, &v, true);
        let sum: f64 = p.zones.iter().map(|z| geom::poly_area(&z.poly).abs()).sum();
        assert!((sum - was).abs() < was * 2e-3, "{sum} {was}");
        let all: Vec<usize> = (0..p.zones.len()).filter(|z| !p.zones[*z].owners.is_empty()).collect();
        let r = p.merge(&mut d, &all, false).unwrap();
        // tutto unito: una figura sola, fatta degli archi di partenza
        assert_eq!(r.len(), 1);
        assert!(nodes(&d, r[0]) < 60, "{}", nodes(&d, r[0]));
        // zona dopo zona, tante volte: nessun pezzo si riempie di nodi
        let (mut d, mut v) = many();
        for k in 0..12 {
            let p = plan(&d, &v, true);
            let a = k as f64 * 0.7;
            let z: BTreeSet<usize> = (0..40).filter_map(|i| p.zone_at(Point::new(300. + a.cos() * i as f64 * 3., 300. + a.sin() * i as f64 * 3.))).collect();
            if let Some(r) = p.merge(&mut d, &z.into_iter().collect::<Vec<_>>(), k % 5 == 4) { v = r }
        }
        for i in v { assert!(nodes(&d, i) < 260, "{}", nodes(&d, i)) }
    }
    #[test]
    fn fills_and_networks() {
        let mut d = Doc::new(300., 300.);
        let l = d.layers[0].id;
        let sq = |x: f64| Node::new("q", Kind::Rect { x, y: 0., w: 100., h: 100., r: 0. }, vec![AppItem::fill(Paint::Solid(Color::rgb(1., 0., 0.)))]);
        let (a, b) = (ops::add(&mut d, l, sq(0.)), ops::add(&mut d, l, sq(50.)));
        let p = plan(&d, &[a, b], false);
        let i = p.piece_at(Point::new(100., 50.), 2.).unwrap();
        p.drop_pieces(&mut d, &[i].into());
        // un quadrato rosso aperto diventa una linea rossa
        assert!(matches!(&d.node(a).unwrap().style[..], [AppItem { look: Look::Stroke(s), .. }] if s.paint == Paint::Solid(Color::rgb(1., 0., 0.))));
        // in una rete togliere un bordo unisce le due regioni
        let mut d = Doc::new(300., 300.);
        let l = d.layers[0].id;
        let (a, b) = (ops::add(&mut d, l, sq(0.)), ops::add(&mut d, l, sq(100.)));
        let n = ops::network(&mut d, &[a, b]).unwrap();
        let p = plan(&d, &[n], false);
        let i = p.piece_at(Point::new(100., 50.), 2.).unwrap();
        assert_eq!(p.drop_pieces(&mut d, &[i].into()), vec![n]);
        let Kind::Net(n) = &d.node(n).unwrap().kind else { panic!() };
        assert_eq!(n.faces.len(), 1);
    }
}
