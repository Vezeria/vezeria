//! Coltello: il taglio va da un bordo a un altro. Un taglio che comincia o finisce nel vuoto non divide niente, quindi non si può fare.
use crate::geom::{self, Poly};
use crate::model::*;
use crate::netops::{self, Layer, Rule};
use crate::ops;
use kurbo::{BezPath, Line, ParamCurve, ParamCurveNearest, PathEl, Point, Rect, Shape};

/// Bordo di una figura che si può tagliare, nel disegno.
struct Edge { id: Id, bb: Rect, path: BezPath, area: Poly, fill: bool }
/// Bordi di tutto il disegno, dal basso verso l'alto.
pub struct Edges { pub key: (usize, u64), v: Vec<Edge> }
impl Edges {
    pub fn new(d: &Doc, key: (usize, u64)) -> Edges {
        let v = d.walk_editable().into_iter().filter_map(|(n, w)| {
            if matches!(n.kind, Kind::Image(_) | Kind::Graph(_) | Kind::Chart(_) | Kind::Blend { .. }) || n.children().is_some() { return None }
            let net = matches!(n.kind, Kind::Net(_));
            let fill = net || n.style.iter().any(|s| s.visible && matches!(s.look, Look::Fill { .. }));
            let mut path = match &n.kind { Kind::Net(n) => w * n.edges_path(), _ => ops::doc_path(d, n.id)? };
            if !net {
                // una linea aperta non ha un dentro da dividere; se è riempita, si chiude con un lato dritto
                let c = closed(&path);
                if !fill && c.elements().len() != path.elements().len() { return None }
                path = c;
            }
            if path.elements().is_empty() || path.elements().len() > 20_000 { return None }
            let area = if net { netops::regions(d, n.id).into_iter().filter(|r| r.1.is_some()).flat_map(|r| r.0).collect() } else { geom::to_poly(&path, evenodd(&n)) };
            Some(Edge { id: n.id, bb: path.bounding_box(), path, area, fill })
        }).collect();
        Edges { key, v }
    }
    /// Il punto del bordo più vicino, entro `tol`. Non si aggancia a un bordo nascosto sotto un'altra figura; `nodes`: preferisce gli angoli.
    pub fn near(&self, q: Point, tol: f64, nodes: bool) -> Option<(Id, Point)> {
        let mut o: Vec<(f64, usize, Point)> = self.v.iter().enumerate().rev().filter(|(_, e)| e.bb.inflate(tol, tol).contains(q)).filter_map(|(i, e)| e.near(q, tol, nodes).map(|(d, p)| (d, i, p))).collect();
        o.sort_by(|a, b| a.0.total_cmp(&b.0));
        o.into_iter().find(|(_, i, p)| !self.hidden(*i, *p, tol)).map(|(_, i, p)| (self.v[i].id, p))
    }
    /// Come `near`, ma solo dove la semiretta da `a` verso `to` incontra un bordo.
    pub fn along(&self, a: Point, to: Point, q: Point, tol: f64) -> Option<(Id, Point)> {
        let u = to - a;
        if u.hypot() < 1e-9 { return None }
        let l = Line::new(a, a + u.normalize() * (u.hypot() + 4. * tol));
        let mut o = vec![];
        for (i, e) in self.v.iter().enumerate().rev() {
            for s in e.path.segments() { for h in s.intersect_line(l) { let p = l.eval(h.line_t); if (p - q).hypot() < tol * 1.5 { o.push(((p - q).hypot(), i, p)) } } }
        }
        o.sort_by(|a, b| a.0.total_cmp(&b.0));
        o.into_iter().find(|(_, i, p)| !self.hidden(*i, *p, tol)).map(|(_, i, p)| (self.v[i].id, p))
    }
    fn hidden(&self, i: usize, p: Point, tol: f64) -> bool {
        self.v[i + 1..].iter().any(|e| e.fill && e.bb.contains(p) && geom::poly_contains(&e.area, p) && e.near(p, tol * 0.05, false).is_none())
    }
    /// Chi viene tagliato: una figura sola se il taglio comincia e finisce lì, altrimenti tutte quelle attraversate.
    pub fn hit(&self, from: (Id, Point), to: (Id, Point)) -> Vec<Id> {
        if from.0 == to.0 { return vec![from.0] }
        let r = Rect::from_points(from.1, to.1).inflate(1e-3, 1e-3);
        self.v.iter().filter(|e| e.bb.x0 <= r.x1 && e.bb.x1 >= r.x0 && e.bb.y0 <= r.y1 && e.bb.y1 >= r.y0).map(|e| e.id).collect()
    }
}
impl Edge {
    fn near(&self, q: Point, tol: f64, nodes: bool) -> Option<(f64, Point)> {
        let mut b: Option<(f64, Point)> = None;
        let mut k: Option<(f64, Point)> = None;
        for s in self.path.segments() {
            if !s.bounding_box().inflate(tol, tol).contains(q) { continue }
            let n = s.nearest(q, 1e-6);
            let d = n.distance_sq.sqrt();
            if d <= b.map_or(tol, |b| b.0) { b = Some((d, s.eval(n.t))) }
            for p in [s.start(), s.end()] { let d = (p - q).hypot(); if d <= k.map_or(tol * 0.6, |k| k.0) { k = Some((d, p)) } }
        }
        // la distanza resta quella dal bordo: un angolo non deve vincere su una figura più vicina
        match (b, k) { (Some(b), Some(k)) if nodes => Some((b.0, k.1)), _ => b }
    }
}
fn evenodd(n: &Node) -> bool { n.style.iter().any(|s| matches!(s.look, Look::Fill { evenodd: true, .. })) }
fn closed(b: &BezPath) -> BezPath {
    let (mut c, mut open) = (BezPath::new(), false);
    for e in b.elements() {
        if open && matches!(e, PathEl::MoveTo(_)) { c.close_path() }
        open = !matches!(e, PathEl::ClosePath);
        c.push(*e);
    }
    if open { c.close_path() }
    c
}
/// I pezzi in cui la linea divide la figura: curve e lati restano quelli, e i pezzi combaciano.
/// Ciò che la linea non tocca (le altre lettere di una scritta) resta insieme, in testa.
fn pieces(d: &Doc, id: Id, a: Point, b: Point) -> Option<Vec<BezPath>> {
    let n = d.node(id)?;
    let path = closed(&ops::doc_path(d, id)?);
    let area = geom::to_poly(&path, evenodd(n));
    let bb = path.bounding_box();
    let size = bb.width().max(bb.height()).max((b - a).hypot());
    // un estremo dentro la figura lascerebbe un taglietto a metà
    let stuck = |p: Point| geom::poly_contains(&area, p) && path.segments().all(|s| s.nearest(p, 1e-6).distance_sq.sqrt() > size * 5e-5);
    if (b - a).hypot() < size * 1e-4 || stuck(a) || stuck(b) { return None }
    let l = [Layer::shape(&path, evenodd(n), None), Layer::line(a, b)];
    let (net, sure) = netops::overlay_sure(&l, &Rule::Knife(true), geom::poly_area(&area).abs())?;
    if !sure { return None }
    let face: Vec<BezPath> = net.faces.iter().map(|f| outline(&net, f)).collect();
    let own: Vec<bool> = face.iter().map(|p| geom::interior(&geom::to_poly(p, true)).is_some_and(|q| geom::poly_contains(&area, q))).collect();
    let (line, near) = (Line::new(a, b), size * 2e-5);
    let mut side = vec![vec![]; net.edges.len()];
    for (i, f) in net.faces.iter().enumerate().filter(|f| own[f.0]) { for c in f.cycles.iter().flatten() { side[c.0].push(i) } }
    // bordo nuovo: sta sulla linea e ha la figura da tutte e due le parti
    let fresh = |i: usize| { let e = &net.edges[i]; side[i].len() == 2 && [net.verts[e.a], e.ha, e.hb, net.verts[e.b]].iter().all(|p| line.nearest(*p, 1e-9).distance_sq.sqrt() < near) };
    let mut cut: Vec<usize> = (0..net.edges.len()).filter(|i| fresh(*i)).flat_map(|i| side[i].clone()).collect();
    cut.sort();
    cut.dedup();
    if cut.is_empty() { return None }
    let mut rest = BezPath::new();
    (0..face.len()).filter(|i| own[*i] && !cut.contains(i)).for_each(|i| rest.extend(face[i].iter()));
    Some((!rest.elements().is_empty()).then_some(rest).into_iter().chain(cut.into_iter().map(|i| face[i].clone())).collect())
}
fn outline(n: &Network, f: &NetFace) -> BezPath {
    let mut b = BezPath::new();
    for c in &f.cycles {
        for (i, &(e, rev)) in c.iter().enumerate() {
            let e = &n.edges[e];
            let c = kurbo::CubicBez::new(n.verts[e.a], e.ha, e.hb, n.verts[e.b]);
            let c = if rev { kurbo::CubicBez::new(c.p3, c.p2, c.p1, c.p0) } else { c };
            if i == 0 { b.move_to(c.p0) }
            if netops::straight(&c) { b.line_to(c.p3) } else { b.curve_to(c.p1, c.p2, c.p3) }
        }
        b.close_path();
    }
    b
}
/// Taglia lungo la linea, in coordinate del documento. `None`: non divide niente, e il disegno non cambia.
pub fn slice(d: &mut Doc, ids: &[Id], a: Point, b: Point) -> Option<Vec<Id>> {
    let mut out = vec![];
    for id in ids {
        if let Some(Kind::Net(n)) = d.node(*id).map(|n| &n.kind) {
            // una rete resta intera: si dividono le regioni, che continuano a condividere il bordo
            let was = n.faces.len();
            let mut e = d.clone();
            netops::knife(&mut e, *id, a, b);
            if matches!(e.node(*id).map(|n| &n.kind), Some(Kind::Net(n)) if n.faces.len() > was) { *d = e; out.push(*id) }
            continue;
        }
        let Some(v) = pieces(d, *id, a, b) else { continue };
        for (i, p) in v.iter().enumerate() {
            let k = if i == 0 { *id } else { let Some(k) = ops::duplicate(d, &[*id], kurbo::Vec2::ZERO).first().copied() else { continue }; k };
            ops::set_doc_path(d, k, p);
            out.push(k);
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene;
    use kurbo::{Affine, Circle};
    fn col(k: u8) -> Paint { Paint::Solid(Color::rgb8(k * 20 + 10, 100, 30)) }
    fn node(b: &BezPath, k: u8) -> Node { Node::new("f", Kind::Path(bez_to_subs(b)), vec![AppItem::fill(col(k))]) }
    fn doc(v: Vec<Node>) -> (Doc, Vec<Id>) { let mut d = Doc::new(400., 400.); let l = d.layers[0].id; let v = v.into_iter().map(|n| ops::add(&mut d, l, n)).collect(); (d, v) }
    fn area(d: &Doc, i: Id) -> f64 { geom::poly_area(&geom::to_poly(&ops::doc_path(d, i).unwrap(), false)).abs() }
    fn square(x: f64, y: f64, s: f64) -> BezPath { Rect::new(x, y, x + s, y + s).to_path(0.1) }
    fn nodes(d: &Doc, i: Id) -> usize { scene::node_path(d, d.node(i).unwrap()).unwrap().segments().count() }
    #[test]
    fn from_edge_to_edge() {
        let (mut d, v) = doc(vec![node(&square(0., 0., 100.), 1)]);
        let base = d.clone();
        // nel vuoto, a metà, lungo lo stesso lato: niente
        for (a, b) in [((20., 20.), (60., 60.)), ((0., 50.), (60., 50.)), ((0., 10.), (0., 90.)), ((50., 50.), (50., 50.))] { assert!(slice(&mut d, &v, a.into(), b.into()).is_none() && d == base, "{a:?}") }
        let p = slice(&mut d, &v, (0., 30.).into(), (100., 30.).into()).unwrap();
        assert_eq!((p.len(), p.iter().map(|i| area(&d, *i).round() as i64).sum::<i64>(), nodes(&d, p[0]), nodes(&d, p[1])), (2, 10000, 4, 4));
        // da angolo ad angolo
        let mut d = base.clone();
        let p = slice(&mut d, &v, (0., 0.).into(), (100., 100.).into()).unwrap();
        assert_eq!((p.len(), nodes(&d, p[0]), nodes(&d, p[1])), (2, 3, 3));
        // un cerchio, ruotato: le curve restano curve e l'area non cambia
        let mut n = node(&Circle::new((0., 0.), 50.).to_path(1e-3), 1);
        n.xf = Affine::translate((200., 200.)) * Affine::rotate(0.4);
        let (mut d, v) = doc(vec![n]);
        let (was, count) = (area(&d, v[0]), nodes(&d, v[0]));
        let e = Edges::new(&d, (0, 0));
        let (a, b) = (e.near(Point::new(148., 190.), 5., false).unwrap(), e.near(Point::new(247., 221.), 5., false).unwrap());
        assert!(((a.1 - Point::new(200., 200.)).hypot() - 50.).abs() < 0.05 && e.near(Point::new(200., 200.), 5., false).is_none());
        let p = slice(&mut d, &e.hit(a, b), a.1, b.1).unwrap();
        // due tratti divisi in due, e la linea da una parte e dall'altra: nient'altro
        assert_eq!((p.len(), nodes(&d, p[0]) + nodes(&d, p[1])), (2, count + 4));
        assert!((area(&d, p[0]) + area(&d, p[1]) - was).abs() < 0.5);
    }
    #[test]
    fn holes_letters_and_hollows() {
        // ciambella: da fuori a fuori, passando sul buco, due metà; da fuori al buco si apre, tutta intera
        let mut r = Circle::new((100., 100.), 80.).to_path(1e-3);
        r.extend(Circle::new((100., 100.), 30.).to_path(1e-3).reverse_subpaths().iter());
        let (d, v) = doc(vec![node(&r, 1)]);
        let was = area(&d, v[0]);
        let mut e = d.clone();
        let p = slice(&mut e, &v, (20., 100.).into(), (180., 100.).into()).unwrap();
        assert!(p.len() == 2 && (area(&e, p[0]) - was / 2.).abs() < 1. && (area(&e, p[1]) - was / 2.).abs() < 1.);
        let mut e = d.clone();
        let p = slice(&mut e, &v, (20., 100.).into(), (70., 100.).into()).unwrap();
        let Kind::Path(s) = &e.node(p[0]).unwrap().kind else { panic!() };
        assert!(p.len() == 1 && s.len() == 1 && (area(&e, p[0]) - was).abs() < 1.);
        // una U: il vuoto in mezzo non conta
        let u = BezPath::from_svg("M0 0H30V70H70V0H100V100H0Z").unwrap();
        let (mut d, v) = doc(vec![node(&u, 1)]);
        let p = slice(&mut d, &v, (0., 20.).into(), (100., 20.).into()).unwrap();
        assert_eq!(p.iter().map(|i| area(&d, *i).round() as i64).collect::<Vec<_>>().iter().sum::<i64>(), 7200);
        assert_eq!(p.len(), 3);
        // due quadrati in un tracciato solo: quello che non si tocca resta com'è
        let mut b = square(0., 0., 50.);
        b.extend(square(100., 0., 50.).iter());
        let (mut d, v) = doc(vec![node(&b, 1)]);
        let p = slice(&mut d, &v, (0., 25.).into(), (50., 25.).into()).unwrap();
        assert_eq!(p.iter().map(|i| area(&d, *i).round() as i64).collect::<Vec<_>>(), [2500, 1250, 1250]);
    }
    #[test]
    fn many_shapes_and_networks() {
        // sotto c'è uno sfondo: tagliando la figura sopra non si tocca, e il suo bordo coperto non attira
        let (d, v) = doc(vec![node(&square(0., 0., 300.), 1), node(&square(50., 50., 60.), 2), node(&square(150., 50., 60.), 3)]);
        let e = Edges::new(&d, (0, 0));
        let at = |x: f64, y: f64| e.near(Point::new(x, y), 6., true).unwrap();
        assert_eq!((at(52., 80.), at(52., 52.), at(3., 150.).0), ((v[1], Point::new(50., 80.)), (v[1], Point::new(50., 50.)), v[0]));
        let mut f = d.clone();
        assert_eq!(slice(&mut f, &e.hit(at(50., 80.), at(110., 80.)), (50., 80.).into(), (110., 80.).into()).unwrap().len(), 2);
        assert_eq!(f.node(v[0]), d.node(v[0]));
        // da una figura all'altra: tutte e due, sfondo escluso
        let (a, b) = (at(50., 80.), at(210., 80.));
        let mut f = d.clone();
        assert_eq!(slice(&mut f, &e.hit(a, b), a.1, b.1).unwrap().len(), 4);
        assert_eq!(f.node(v[0]), d.node(v[0]));
        // fra i due lati che si guardano non c'è niente da tagliare
        assert!(slice(&mut d.clone(), &e.hit(at(110., 80.), at(150., 80.)), (110., 80.).into(), (150., 80.).into()).is_none());
        // ad angolo fisso ci si ferma dove la linea incontra il bordo
        assert_eq!(e.along((50., 80.).into(), (107., 80.).into(), (107., 83.).into(), 8.).unwrap().1, Point::new(110., 80.));
        // nascosto sotto
        let (d, v) = doc(vec![node(&square(50., 50., 60.), 2), node(&square(0., 0., 300.), 1)]);
        assert!(Edges::new(&d, (0, 0)).near(Point::new(50., 80.), 6., true).is_none() && v.len() == 2);
        // una rete resta una rete, con una regione in più
        let (mut d, v) = doc(vec![node(&square(0., 0., 100.), 1), node(&square(100., 0., 100.), 2)]);
        let n = ops::network(&mut d, &v).unwrap();
        let e = Edges::new(&d, (0, 0));
        let (a, b) = (e.near(Point::new(1., 50.), 5., true).unwrap(), e.near(Point::new(99., 50.), 5., true).unwrap());
        assert_eq!(slice(&mut d, &e.hit(a, b), a.1, b.1), Some(vec![n]));
        assert!(matches!(&d.node(n).unwrap().kind, Kind::Net(n) if n.faces.len() == 3));
        // linee aperte e immagini no; un contorno chiuso senza colore sì
        let mut open = node(&BezPath::from_svg("M0 0L50 50").unwrap(), 1);
        open.style = vec![AppItem::stroke(Stroke::new(Color::black(), 2.))];
        let mut ring = node(&square(100., 0., 50.), 1);
        ring.style = open.style.clone();
        let (d, v) = doc(vec![open, ring]);
        let e = Edges::new(&d, (0, 0));
        assert!(e.near(Point::new(25., 25.), 5., true).is_none() && e.near(Point::new(100., 25.), 5., true).unwrap().0 == v[1]);
    }
}
