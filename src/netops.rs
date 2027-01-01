//! Operazioni insiemistiche sulle reti: si sovrappongono reti e forme, si decide zona per zona cosa resta e di che colore,
//! e il risultato è ancora una rete con i bordi in comune.
use crate::geom::{self, Op, Poly};
use crate::i18n::tr;
use crate::model::*;
use crate::ops;
use kurbo::{Affine, BezPath, CubicBez, ParamCurve, PathEl, Point, Shape};

/// Zona di partenza: strato e regione. `MASK` è la sagoma del costruttore di forme.
type Label = (usize, usize);
const MASK: usize = usize::MAX;

/// Una rete, una forma o una linea di taglio che entra nell'operazione.
pub struct Layer {
    net: bool,
    curves: Vec<CubicBez>,
    /// superficie, area, colore; le zone vuote di una rete non fanno parte della sua sagoma
    zones: Vec<(Poly, f64, Option<Paint>, bool)>,
}
pub enum Rule {
    Union,
    /// ciò che resta di uno strato tolti tutti gli altri
    Cut(usize),
    Intersect,
    Xor,
    /// ogni sovrapposizione diventa una regione
    Divide,
    /// il secondo strato è una linea: divide le regioni che attraversa da parte a parte
    /// Vero: resta anche se unisce un bordo a un buco, senza dividere
    Knife(bool),
    /// le zone nella sagoma diventano una regione sola, o spariscono; il primo strato è la rete
    Build(Poly, Option<Paint>, bool),
    /// chi c'è in quel punto e di che colore, detti da fuori
    Show(Box<dyn Fn(Point) -> Option<usize>>, Vec<Option<Paint>>),
}
impl Layer {
    pub fn net(n: &Network) -> Layer {
        let mut zones: Vec<_> = n.faces.iter().map(|f| { let p = geom::to_poly(&n.face_path(f), true); let a = geom::poly_area(&p).abs(); (p, a, f.paint.clone(), f.paint.is_some()) }).collect();
        // una rete tutta senza colore conta per intero
        if zones.iter().all(|z| !z.3) { zones.iter_mut().for_each(|z| z.3 = true) }
        Layer { net: true, curves: n.edges.iter().map(|e| CubicBez::new(n.verts[e.a], e.ha, e.hb, n.verts[e.b])).collect(), zones }
    }
    pub fn shape(b: &BezPath, evenodd: bool, paint: Option<Paint>) -> Layer {
        // un tracciato aperto riempito si chiude con un lato dritto
        let mut c = BezPath::new();
        let mut open = false;
        for e in b.elements() {
            if open && matches!(e, PathEl::MoveTo(_)) { c.close_path() }
            open = !matches!(e, PathEl::ClosePath);
            c.push(*e);
        }
        if open { c.close_path() }
        let p = geom::to_poly(&c, evenodd);
        let a = geom::poly_area(&p).abs();
        Layer { net: false, curves: c.segments().map(geom::cubic).collect(), zones: if p.is_empty() { vec![] } else { vec![(p, a, paint, true)] } }
    }
    pub fn curves(curves: Vec<CubicBez>) -> Layer { Layer { net: false, curves, zones: vec![] } }
    pub fn line(a: Point, b: Point) -> Layer {
        Layer { net: false, curves: vec![CubicBez::new(a, a.lerp(b, 1. / 3.), a.lerp(b, 2. / 3.), b)], zones: vec![] }
    }
    /// Oggetto del documento, visto dopo `to`.
    fn of(d: &Doc, id: Id, to: Affine) -> Option<Layer> {
        let (n, p) = d.find(id)?;
        let w = to * p * n.xf;
        if let Kind::Net(net) = &n.kind { return Some(Layer::net(&moved(net, w))) }
        let eo = n.style.iter().any(|s| matches!(s.look, Look::Fill { evenodd: true, .. }));
        Some(Layer::shape(&(to * ops::doc_path(d, id)?), eo, fill(&ops::world_style(n, w))))
    }
    /// La zona più piccola che contiene il punto. `all`: anche quelle vuote di una rete.
    fn zone(&self, q: Point, all: bool) -> Option<usize> {
        self.zones.iter().enumerate().filter(|(_, z)| (all || z.3) && geom::poly_contains(&z.0, q)).min_by(|a, b| a.1.1.total_cmp(&b.1.1)).map(|z| z.0)
    }
}
fn fill(s: &Style) -> Option<Paint> { s.iter().rev().find(|s| s.visible && matches!(s.look, Look::Fill { .. })).map(|s| s.paint().clone()) }
pub fn moved(n: &Network, w: Affine) -> Network {
    let mut n = n.clone();
    n.verts.iter_mut().for_each(|p| *p = w * *p);
    n.edges.iter_mut().for_each(|e| (e.ha, e.hb) = (w * e.ha, w * e.hb));
    n.faces.iter_mut().filter_map(|f| f.paint.as_mut()).for_each(|p| p.transform(w));
    // allo specchio il giro di ogni zona va percorso al contrario, o destra e sinistra dei bordi si scambiano
    if w.determinant() < 0. { n.faces.iter_mut().flat_map(|f| &mut f.cycles).for_each(|c| { c.reverse(); c.iter_mut().for_each(|e| e.1 = !e.1) }) }
    n
}
impl Rule {
    /// Chi dà il colore a questo punto; `None` se resta fuori.
    fn label(&self, l: &[Layer], q: Point) -> Option<Label> {
        if let Rule::Show(f, _) = self { return f(q).map(|i| (0, i)) }
        let hit: Vec<Label> = l.iter().enumerate().filter_map(|(i, l)| Some((i, l.zone(q, false)?))).collect();
        // le regioni delle reti restano quelle che erano, poi vale chi sta più in basso; una zona vuota cede a una colorata
        let first = || hit.iter().copied().min_by_key(|h| (l[h.0].zones[h.1].2.is_none(), !l[h.0].net, h.0));
        match self {
            Rule::Union => first(),
            Rule::Cut(k) => hit.first().copied().filter(|h| hit.len() == 1 && h.0 == *k),
            Rule::Intersect => (hit.len() == l.len()).then(first).flatten(),
            Rule::Xor => (hit.len() % 2 == 1).then(first).flatten(),
            Rule::Divide => hit.iter().rev().copied().min_by_key(|h| l[h.0].zones[h.1].2.is_none()),
            Rule::Knife(_) => hit.first().copied().filter(|h| h.0 == 0),
            Rule::Build(m, _, erase) => if geom::poly_contains(m, q) { (!erase).then_some((MASK, 0)) } else { hit.first().copied().filter(|h| h.0 == 0) },
            Rule::Show(..) => None,
        }
    }
    /// Qui le linee di una rete senza colore ai lati vanno tolte?
    fn erased(&self, l: &[Layer], own: usize, q: Point) -> bool {
        let others = || l.iter().enumerate().filter(|(i, _)| *i != own).map(|(_, l)| l.zone(q, false).is_some());
        match self {
            Rule::Union | Rule::Divide | Rule::Knife(_) | Rule::Show(..) => false,
            Rule::Cut(k) => *k != own || others().any(|x| x),
            Rule::Intersect => !others().all(|x| x),
            Rule::Xor => others().any(|x| x),
            Rule::Build(m, ..) => own != 0 || geom::poly_contains(m, q),
        }
    }
}
/// Esegue l'operazione. `None`: non resta niente.
pub fn overlay(l: &[Layer], rule: &Rule) -> Option<Network> { overlay_at(l, rule, 1.) }
/// Come `overlay`, controllando che l'area sia quella attesa: con linee quasi una sull'altra la distanza sotto cui
/// due punti sono lo stesso può creare o perdere una zona, e allora si riprova con una diversa. Falso: nessuna va bene.
pub fn overlay_sure(l: &[Layer], rule: &Rule, area: f64) -> Option<(Network, bool)> {
    let mut best: Option<(f64, Network)> = None;
    for k in [1., 0.1, 6., 0.01, 30.] {
        let Some(n) = overlay_at(l, rule, k) else { continue };
        let got: f64 = n.faces.iter().filter_map(|f| { let p = geom::to_poly(&n.face_path(f), true); rule.label(l, geom::interior(&p)?)?; Some(geom::poly_area(&p).abs()) }).sum();
        let off = (got - area).abs();
        if off <= area * 0.004 + 0.5 { return Some((n, true)) }
        if best.as_ref().is_none_or(|b| off < b.0) { best = Some((off, n)) }
    }
    best.map(|b| (b.1, false))
}
fn overlay_at(l: &[Layer], rule: &Rule, k: f64) -> Option<Network> {
    let owner: Vec<usize> = l.iter().enumerate().flat_map(|(i, l)| l.curves.iter().map(move |_| i)).collect();
    let curves: Vec<CubicBez> = l.iter().flat_map(|l| l.curves.iter().copied()).collect();
    let eps = geom::net_eps(&curves.iter().flat_map(|c| { let b = c.bounding_box(); [b.origin(), Point::new(b.x1, b.y1)] }).collect::<Vec<_>>()) * k;
    let (mut net, from) = geom::arrange(&curves, eps);
    // per ogni zona dell'intreccio: un punto dentro e chi le dà il colore
    let zones: Vec<Option<(Point, Option<Label>)>> = geom::net_faces(&net, eps).iter().map(|f| { let q = geom::interior(&geom::to_poly(&net.face_path(f), true))?; Some((q, rule.label(l, q))) }).collect();
    let mut side = vec![[None::<usize>; 2]; net.edges.len()];
    for (i, f) in geom::net_faces(&net, eps).iter().enumerate() { for &(e, r) in f.cycles.iter().flatten() { side[e][r as usize] = Some(i) } }
    let paint = |x: Label| match rule { Rule::Build(_, p, _) if x.0 == MASK => p.clone(), Rule::Show(_, p) => p[x.1].clone(), _ => l[x.0].zones[x.1].2.clone() };
    let keep: Vec<bool> = side.iter().zip(&from).map(|(s, f)| {
        let own = owner[f.0];
        let z = s.map(|s| s.and_then(|s| zones[s].as_ref()));
        match z.map(|z| z.and_then(|z| z.1)) {
            [None, None] => l[own].net && {
                let there = z.map(|z| z.is_some_and(|z| l[own].zone(z.0, true).is_some()));
                let gone = z.map(|z| z.is_some_and(|z| rule.erased(l, own, z.0)));
                // il bordo di una zona vuota che resta, oppure una linea sciolta
                (0..2).any(|k| !gone[k] && (there[k] || there == [false; 2]))
            },
            [Some(a), Some(b)] => match rule {
                Rule::Knife(open) if own == 1 => *open || s[0] != s[1],
                Rule::Divide if s[0] != s[1] => {
                    // le sovrapposizioni restano divise anche se il colore che si vede è lo stesso
                    let who = |z: Option<&(Point, Option<Label>)>| z.map(|z| l.iter().map(|l| l.zone(z.0, true)).collect::<Vec<_>>());
                    who(z[0]) != who(z[1])
                }
                _ if a == b => l[own].net && a.0 == own,
                // una forma dello stesso colore della regione accanto si fonde con lei
                Rule::Union | Rule::Xor => a.0 == b.0 || paint(a).is_none() || paint(a) != paint(b),
                _ => true,
            },
            _ => true,
        }
    }).collect();
    // via i bordi sciolti; dove non serve più, sparisce anche il nodo che l'incrocio aveva creato
    let mut deg = vec![0; net.verts.len()];
    for (e, _) in net.edges.iter().zip(&keep).filter(|k| *k.1) { deg[e.a] += 1; deg[e.b] += 1 }
    let mut runs: Vec<(usize, f64, f64, usize, usize)> = net.edges.iter().zip(&from).zip(&keep).filter(|k| *k.1).map(|((e, f), _)| (f.0, f.1, f.2, e.a, e.b)).collect();
    runs.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut out: Vec<(usize, f64, f64, usize, usize)> = vec![];
    for r in runs {
        match out.last_mut() {
            Some(o) if o.0 == r.0 && o.2 == r.1 && o.4 == r.3 && deg[r.3] == 2 => (o.2, o.4) = (r.2, r.4),
            _ => out.push(r),
        }
    }
    net.edges = out.into_iter().map(|(c, x, y, a, b)| {
        let s = if x == 0. && y == 1. { curves[c] } else { curves[c].subsegment(x..y) };
        NetEdge { a, b, ha: s.p1 + (net.verts[a] - s.p0), hb: s.p2 + (net.verts[b] - s.p3) }
    }).collect();
    if net.edges.is_empty() { return None }
    let mut map = vec![usize::MAX; net.verts.len()];
    let mut v = vec![];
    for e in &mut net.edges { for i in [&mut e.a, &mut e.b] { if map[*i] == usize::MAX { map[*i] = v.len(); v.push(net.verts[*i]) } *i = map[*i] } }
    net.verts = v;
    net.faces = geom::net_faces(&net, eps);
    for f in &mut net.faces { f.paint = geom::interior(&geom::to_poly(&geom_path(&net.verts, &net.edges, f), true)).and_then(|q| rule.label(l, q)).and_then(paint) }
    Some(net)
}
pub fn straight(c: &CubicBez) -> bool { crate::net::straight(c) }
fn geom_path(v: &[Point], e: &[NetEdge], f: &NetFace) -> BezPath { Network { verts: v.to_vec(), edges: e.to_vec(), faces: vec![] }.face_path(f) }

pub fn is_net(d: &Doc, id: Id) -> bool { d.node(id).is_some_and(|n| matches!(n.kind, Kind::Net(_))) }
/// Mette la rete nuova al posto della vecchia: stesso oggetto, stesso stile. I vincoli seguono i nodi rimasti.
fn put(d: &mut Doc, id: Id, net: Option<Network>) -> Result<(), String> {
    let net = net.ok_or(tr("ui.the_result_is_empty"))?;
    if net.edges.len() > 6000 { return Err(tr("ui.drawing_too_complex_for_a_network").into()) }
    let Some(Kind::Net(old)) = d.node(id).map(|n| &n.kind) else { return Err(tr("ui.the_operation_failed").into()) };
    let map: Vec<Option<usize>> = old.verts.iter().map(|p| net.verts.iter().position(|q| (*q - *p).hypot() < 1e-9)).collect();
    d.constraints.retain_mut(|c| {
        let mut ok = true;
        c.kind.each_ref(&mut |r| if r.node == id { match map.get(r.i).copied().flatten() { Some(i) => r.i = i, None => ok = false } });
        ok
    });
    d.edit(id, |n| n.kind = Kind::Net(net));
    Ok(())
}
/// Operazione fra oggetti con almeno una rete: il risultato prende il posto della rete `k`, gli altri spariscono.
pub fn combine(d: &mut Doc, ids: &[Id], k: usize, rule: Rule) -> Result<Id, String> {
    let to = d.world(ids[k]).inverse();
    let l: Vec<Layer> = ids.iter().filter_map(|i| Layer::of(d, *i, to)).collect();
    if l.len() != ids.len() { return Err(tr("ui.the_operation_failed").into()) }
    put(d, ids[k], overlay(&l, &rule))?;
    // come per le forme: il risultato sta all'altezza dell'oggetto più in alto
    if let Some(top) = ids.last().filter(|t| **t != ids[k]) { crate::rows::relocate(d, &[ids[k]], *top, 0) }
    ids.iter().filter(|i| **i != ids[k]).for_each(|i| drop(d.remove(*i)));
    Ok(ids[k])
}
/// Toglie dalla rete una sagoma in coordinate del documento. `false`: non è rimasto niente e la rete è stata eliminata.
pub fn erase(d: &mut Doc, id: Id, cut: &BezPath) -> bool {
    let to = d.world(id).inverse();
    let Some(n) = Layer::of(d, id, to) else { return true };
    if put(d, id, overlay(&[n, Layer::shape(&(to * cut.clone()), false, None)], &Rule::Cut(0))).is_err() { d.remove(id); return false }
    true
}
/// Divide le regioni lungo una linea. I due pezzi condividono il bordo nuovo.
pub fn knife(d: &mut Doc, id: Id, a: Point, b: Point) {
    let to = d.world(id).inverse();
    if let Some(n) = Layer::of(d, id, to) { let _ = put(d, id, overlay(&[n, Layer::line(to * a, to * b)], &Rule::Knife(false))); }
}
/// Toglie da ogni oggetto ciò che è coperto da quelli sopra; le reti restano reti.
pub fn trim(d: &mut Doc, ids: &[Id]) -> Result<Vec<Id>, String> {
    let mut left = vec![];
    for (i, id) in ids.iter().enumerate() {
        let up = &ids[i + 1..];
        let ok = up.is_empty() || if is_net(d, *id) {
            let to = d.world(*id).inverse();
            let l: Vec<Layer> = ids[i..].iter().filter_map(|i| Layer::of(d, *i, to)).collect();
            put(d, *id, overlay(&l, &Rule::Cut(0))).is_ok()
        } else {
            let p = ops::area_of(d, *id);
            let r = up.iter().fold(p.clone(), |a, b| geom::boolean(&a, &ops::area_of(d, *b), Op::Difference));
            if ops::solid(&r) && r != p { ops::set_doc_path(d, *id, &geom::refit(&r)) }
            ops::solid(&r)
        };
        if ok { left.push(*id) } else { d.remove(*id); }
    }
    if left.is_empty() { Err(tr("ui.the_result_is_empty").into()) } else { Ok(left) }
}
/// Unisce alla rete, o le toglie, gli oggetti `used` che le stanno sopra.
pub fn with_above(d: &mut Doc, id: Id, used: &[Id], stamp: &Poly, op: Op) -> Result<(), String> {
    let to = d.world(id).inverse();
    let base = Layer::of(d, id, to).ok_or(tr("ui.the_operation_failed"))?;
    if op == Op::Difference { return put(d, id, overlay(&[base, Layer::shape(&(to * geom::refit(stamp)), false, None)], &Rule::Cut(0))) }
    let cache = crate::scene::Cache::default();
    let cx = crate::scene::Ctx::new(d, 4., Default::default(), &cache);
    fn leaves(n: &Node, o: &mut Vec<Id>) { match &n.kind { Kind::Group { children, clip: false, .. } => children.iter().filter(|c| c.visible).for_each(|c| leaves(c, o)), _ => o.push(n.id) } }
    let mut v = vec![];
    for i in used { if let Some(n) = d.node(*i) { leaves(n, &mut v) } }
    let mut l = vec![base];
    for i in v {
        let Some((n, p)) = d.find(i) else { continue };
        let st = ops::world_style(n, to * p * n.xf);
        if is_net(d, i) || fill(&st).is_some() && n.children().is_none() { l.extend(Layer::of(d, i, to)); continue }
        // di una linea conta l'inchiostro, col suo colore
        let ink = st.iter().rev().find(|s| s.visible).map(|s| s.paint().clone());
        l.push(Layer::shape(&(to * geom::refit(&cx.silhouette(n, p))), false, ink));
    }
    put(d, id, overlay(&l, &Rule::Union))
}
/// Costruttore di forme su una rete: le zone in `mask` diventano una regione sola di colore `paint`, o si tolgono.
pub fn build(d: &mut Doc, id: Id, others: &[Id], mask: &Poly, paint: Option<Paint>, erase: bool) -> Result<(), String> {
    let to = d.world(id).inverse();
    // i bordi veri degli altri oggetti, non quelli approssimati della sagoma
    let l: Vec<Layer> = std::iter::once(&id).chain(others).filter_map(|i| Layer::of(d, *i, to)).collect();
    let m = geom::to_poly(&(to * geom::poly_path(mask)), false);
    let paint = paint.map(|mut p| { p.transform(to); p });
    put(d, id, overlay(&l, &Rule::Build(m, paint, erase)))
}
/// Le regioni di una rete, in coordinate del documento, col loro colore.
pub fn regions(d: &Doc, id: Id) -> Vec<(Poly, Option<Paint>)> {
    let Some((n, p)) = d.find(id) else { return vec![] };
    let Kind::Net(net) = &n.kind else { return vec![] };
    let net = moved(net, p * n.xf);
    net.faces.iter().map(|f| (geom::to_poly(&net.face_path(f), true), f.paint.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constraints::{CKind, Constraint, PRef};
    use kurbo::{Circle, Rect};
    fn col(k: u8) -> Paint { Paint::Solid(Color::rgb8(k * 20 + 10, 100, 30)) }
    fn node(b: BezPath, k: u8) -> Node { Node::new("f", Kind::Path(bez_to_subs(&b)), vec![AppItem::fill(col(k))]) }
    fn quad(x: f64, y: f64, w: f64, h: f64, k: u8) -> Node { node(Rect::new(x, y, x + w, y + h).to_path(0.1), k) }
    fn disc(x: f64, y: f64, r: f64, k: u8) -> Node { node(Circle::new((x, y), r).to_path(1e-3), k) }
    /// Una rete fatta con le prime forme, poi le altre, una sopra l'altra.
    fn doc(net: Vec<Node>, more: Vec<Node>) -> (Doc, Id, Vec<Id>) {
        let mut d = Doc::new(1000., 1000.);
        let l = d.layers[0].id;
        let v: Vec<Id> = net.into_iter().map(|n| ops::add(&mut d, l, n)).collect();
        let n = ops::network(&mut d, &v).unwrap();
        let v = more.into_iter().map(|n| ops::add(&mut d, l, n)).collect();
        (d, n, v)
    }
    /// Due quadrati affiancati, 100 × 100: colore 1 e colore 2.
    fn pair() -> Vec<Node> { vec![quad(0., 0., 100., 100., 1), quad(100., 0., 100., 100., 2)] }
    fn net(d: &Doc, i: Id) -> &Network { match &d.node(i).unwrap().kind { Kind::Net(n) => n, k => panic!("{k:?}") } }
    fn area(p: &Poly) -> f64 { geom::poly_area(p).abs() }
    /// Superficie di ogni colore, arrotondata.
    fn by(d: &Doc, i: Id, k: u8) -> i64 { regions(d, i).iter().filter(|r| r.1 == Some(col(k))).map(|r| area(&r.0)).sum::<f64>().round() as i64 }
    /// Una rete è sana se ogni bordo divide due cose diverse o è una linea voluta, e se le regioni non si sovrappongono.
    fn sound(d: &Doc, i: Id) {
        let n = net(d, i);
        assert!(n.edges.iter().all(|e| e.a < n.verts.len() && e.b < n.verts.len()));
        for v in 0..n.verts.len() { assert!(n.edges.iter().any(|e| e.a == v || e.b == v), "nodo sciolto") }
        let r = regions(d, i);
        for a in 0..r.len() { for b in 0..a { assert!(area(&geom::boolean(&r[a].0, &r[b].0, Op::Intersect)) < 1., "regioni sovrapposte {:?} {:?}\n{n:?}", r[a], r[b]) } }
    }
    fn shared(n: &Network) -> usize { (0..n.edges.len()).filter(|e| n.faces.iter().filter(|f| f.paint.is_some() && f.cycles.iter().flatten().any(|c| c.0 == *e)).count() == 2).count() }

    #[test]
    fn subtracting_keeps_regions_colours_and_shared_edges() {
        let (mut d, n, v) = doc(pair(), vec![disc(100., 50., 30., 5)]);
        let was = d.node(n).unwrap().clone();
        assert_eq!(ops::boolean(&mut d, &[n, v[0]], Op::Difference), Ok(n));
        sound(&d, n);
        let half = 10000. - std::f64::consts::PI * 900. / 2.;
        assert!((by(&d, n, 1) - half as i64).abs() < 3 && (by(&d, n, 2) - half as i64).abs() < 3 && by(&d, n, 5) == 0);
        // il bordo in comune resta, spezzato in due; il disco è sparito; nodi e stile di prima
        assert_eq!((shared(net(&d, n)), d.layers[0].children().unwrap().len()), (2, 1), "{:?}", net(&d, n));
        assert_eq!((&was.style, was.xf), (&d.node(n).unwrap().style, d.node(n).unwrap().xf));
        for p in [(0., 0.), (100., 0.), (200., 100.)] { assert!(net(&d, n).verts.contains(&p.into())) }
        // spostando il bordo in comune si muovono tutte e due le regioni
        let k = net(&d, n).verts.iter().position(|p| *p == Point::new(100., 0.)).unwrap();
        let (a, b) = (by(&d, n, 1), by(&d, n, 2));
        d.edit(n, |n| if let Kind::Net(n) = &mut n.kind { n.move_vert(k, kurbo::Vec2::new(10., 0.)) });
        assert!(by(&d, n, 1) > a && by(&d, n, 2) < b && by(&d, n, 1) + by(&d, n, 2) == a + b);
        // tutto coperto: lo si dice, e il disegno non cambia
        let (mut d, n, v) = doc(pair(), vec![quad(-5., -5., 300., 300., 5)]);
        let was = d.clone();
        assert!(ops::boolean(&mut d, &[n, v[0]], Op::Difference).is_err() && d == was);
        // una regione tolta con esattezza non lascia linee; l'altra resta identica
        let (mut d, n, v) = doc(pair(), vec![quad(100., 0., 100., 100., 5)]);
        ops::boolean(&mut d, &[n, v[0]], Op::Difference).unwrap();
        assert_eq!((net(&d, n).verts.len(), net(&d, n).edges.len(), net(&d, n).faces.len(), by(&d, n, 1)), (4, 4, 1, 10000));
    }
    #[test]
    fn union_adds_a_region_that_shares_the_border() {
        // sporge a destra di 50: la parte coperta resta com'era, quella nuova prende il suo colore
        let (mut d, n, v) = doc(pair(), vec![quad(150., 20., 100., 40., 5)]);
        ops::boolean(&mut d, &[n, v[0]], Op::Union).unwrap();
        sound(&d, n);
        assert_eq!((by(&d, n, 1), by(&d, n, 2), by(&d, n, 5)), (10000, 10000, 2000));
        assert_eq!((net(&d, n).faces.len(), shared(net(&d, n))), (3, 2));
        // dello stesso colore: si fonde con la regione accanto, senza lasciare nodi in più
        let (mut d, n, v) = doc(pair(), vec![quad(150., 20., 100., 40., 2)]);
        ops::boolean(&mut d, &[n, v[0]], Op::Union).unwrap();
        assert_eq!((by(&d, n, 1), by(&d, n, 2), net(&d, n).faces.len(), net(&d, n).verts.len()), (10000, 12000, 2, 10));
        // tutta dentro: non cambia niente
        let (mut d, n, v) = doc(pair(), vec![disc(100., 50., 20., 5)]);
        let was = net(&d, n).clone();
        ops::boolean(&mut d, &[n, v[0]], Op::Union).unwrap();
        assert_eq!((net(&d, n).verts.len(), net(&d, n).edges.len(), net(&d, n).faces.len()), (was.verts.len(), was.edges.len(), 2));
        // la rete sta sopra: il risultato resta una rete, all'altezza più alta
        let mut d = Doc::new(1000., 1000.);
        let l = d.layers[0].id;
        let under = ops::add(&mut d, l, quad(150., 20., 100., 40., 5));
        let p: Vec<Id> = pair().into_iter().map(|n| ops::add(&mut d, l, n)).collect();
        let n = ops::network(&mut d, &p).unwrap();
        assert_eq!(ops::boolean(&mut d, &[under, n], Op::Union), Ok(n));
        assert_eq!((by(&d, n, 1), by(&d, n, 2), by(&d, n, 5)), (10000, 10000, 2000));
    }
    #[test]
    fn intersection_exclusion_division() {
        let make = || doc(pair(), vec![quad(50., 50., 100., 100., 5)]);
        let (mut d, n, v) = make();
        ops::boolean(&mut d, &[n, v[0]], Op::Intersect).unwrap();
        sound(&d, n);
        assert_eq!((by(&d, n, 1), by(&d, n, 2), by(&d, n, 5), shared(net(&d, n))), (2500, 2500, 0, 1));
        let (mut d, n, v) = make();
        ops::boolean(&mut d, &[n, v[0]], Op::Xor).unwrap();
        sound(&d, n);
        assert_eq!((by(&d, n, 1), by(&d, n, 2), by(&d, n, 5)), (7500, 7500, 5000));
        let (mut d, n, v) = make();
        assert_eq!(ops::divide(&mut d, &[n, v[0]]), Ok(vec![n]));
        sound(&d, n);
        // ogni zona a sé, col colore che si vedeva
        assert_eq!((by(&d, n, 1), by(&d, n, 2), by(&d, n, 5), net(&d, n).faces.len()), (7500, 7500, 10000, 5));
        // lontani: l'intersezione è vuota
        let (mut d, n, v) = doc(pair(), vec![quad(500., 0., 10., 10., 5)]);
        assert!(ops::boolean(&mut d, &[n, v[0]], Op::Intersect).is_err());
    }
    #[test]
    fn two_networks_and_trimming() {
        let mut d = Doc::new(1000., 1000.);
        let l = d.layers[0].id;
        let add = |d: &mut Doc, v: Vec<Node>| { let v: Vec<Id> = v.into_iter().map(|n| ops::add(d, l, n)).collect(); ops::network(d, &v).unwrap() };
        let a = add(&mut d, pair());
        let b = add(&mut d, vec![quad(50., 50., 50., 100., 3), quad(100., 50., 50., 100., 4)]);
        let base = d.clone();
        let c = |d: &Doc, i| [1, 2, 3, 4].map(|k| by(d, i, k));
        for (op, want) in [(Op::Union, [10000, 10000, 2500, 2500]), (Op::Difference, [7500, 7500, 0, 0]), (Op::Intersect, [2500, 2500, 0, 0]), (Op::Xor, [7500, 7500, 2500, 2500])] {
            let mut d = base.clone();
            assert_eq!(ops::boolean(&mut d, &[a, b], op), Ok(a));
            sound(&d, a);
            assert_eq!(c(&d, a), want, "{op:?}");
        }
        // sottrai ciò che sta sotto: resta quella in cima
        let mut d = base.clone();
        assert_eq!(ops::subtract_below(&mut d, &[a, b]), Ok(vec![b]));
        assert_eq!(c(&d, b), [0, 0, 2500, 2500]);
        // rifila: ognuna resta una rete a sé
        let mut d = base.clone();
        assert_eq!(ops::trim(&mut d, &[a, b]), Ok(vec![a, b]));
        assert_eq!((c(&d, a), c(&d, b)), ([7500, 7500, 0, 0], [0, 0, 5000, 5000]));
        // sopra una figura semplice la rete fa da stampo, e la figura resta un tracciato
        let q = ops::add(&mut d, l, quad(0., 0., 200., 200., 6));
        crate::rows::relocate(&mut d, &[q], a, 2);
        let r = ops::boolean(&mut d, &[q, a], Op::Difference).unwrap();
        assert!(matches!(d.node(r).unwrap().kind, Kind::Path(_)) && (area(&ops::area_of(&d, r)) - 25000.).abs() < 1.);
    }
    #[test]
    fn eraser_knife_and_everything_above() {
        // coltello: tre regioni attraversate diventano di più e restano attaccate; un taglio a metà non conta
        let (mut d, n, _) = doc(pair(), vec![]);
        let (a, b) = (Point::new(-10., 50.), Point::new(150., 50.));
        assert_eq!(crate::knife::slice(&mut d, &[n], a, b), Some(vec![n]));
        sound(&d, n);
        assert_eq!((net(&d, n).faces.len(), by(&d, n, 1), by(&d, n, 2)), (3, 10000, 10000));
        assert_eq!(net(&d, n).verts.len(), 8);
        // gomma: come una sottrazione; se non resta niente l'oggetto sparisce
        let (mut d, n, _) = doc(pair(), vec![]);
        let b = Rect::new(90., -10., 110., 50.).to_path(0.1);
        assert_eq!(ops::cut(&mut d, &[], &b), vec![n]);
        sound(&d, n);
        assert_eq!((by(&d, n, 1), by(&d, n, 2), shared(net(&d, n))), (9500, 9500, 1));
        assert!(ops::cut(&mut d, &[n], &Rect::new(-10., -10., 900., 900.).to_path(0.1)).is_empty() && d.node(n).is_none());
        // ciò che sta sopra
        let up = || vec![quad(-20., 40., 40., 20., 5), quad(190., 40., 40., 20., 6), quad(600., 0., 10., 10., 7)];
        let (mut d, n, v) = doc(pair(), up());
        ops::with_above(&mut d, n, Op::Union).unwrap();
        assert_eq!((by(&d, n, 1), by(&d, n, 2), by(&d, n, 5), by(&d, n, 6), by(&d, n, 7)), (10000, 10000, 400, 600, 0));
        assert!(d.node(v[0]).is_none() && d.node(v[2]).is_some());
        let (mut d, n, _) = doc(pair(), up());
        ops::with_above(&mut d, n, Op::Difference).unwrap();
        sound(&d, n);
        assert_eq!((by(&d, n, 1), by(&d, n, 2)), (9600, 9800));
    }
    #[test]
    fn shape_builder_merges_regions() {
        // tre regioni in fila, due dello stesso colore; si passa sulle prime due
        let three = || vec![quad(0., 0., 100., 100., 1), quad(100., 0., 100., 100., 2), quad(200., 0., 100., 100., 1)];
        let (mut d, n, _) = doc(three(), vec![]);
        let p = [Point::new(50., 50.), Point::new(150., 50.)];
        assert_eq!(ops::shape_build(&mut d, &[n], &p, false), Some(vec![n]));
        sound(&d, n);
        assert_eq!((by(&d, n, 1), by(&d, n, 2), net(&d, n).faces.len(), shared(net(&d, n))), (30000, 0, 2, 1));
        let (mut d, n, _) = doc(three(), vec![]);
        assert_eq!(ops::shape_build(&mut d, &[n], &p[1..], true), Some(vec![n]));
        assert_eq!((by(&d, n, 1), by(&d, n, 2)), (20000, 0));
        // con una figura sopra: la parte in comune passa alla rete
        let (mut d, n, v) = doc(three(), vec![quad(50., 50., 100., 100., 5)]);
        let r = ops::shape_build(&mut d, &[n, v[0]], &[Point::new(75., 75.)], false).unwrap();
        sound(&d, n);
        assert_eq!((r.len(), by(&d, n, 1), by(&d, n, 2), by(&d, n, 5)), (2, 17500, 10000, 2500));
        assert!((area(&ops::area_of(&d, v[0])) - 7500.).abs() < 1.);
    }
    #[test]
    fn lines_holes_gradients_and_constraints() {
        // una regione senza colore e una linea sciolta restano; dentro lo stampo no
        let mut l = BezPath::new();
        l.move_to((10., 50.)); l.line_to((60., 50.));
        let mut line = node(l, 9);
        line.style = vec![AppItem::stroke(Stroke::new(Color::black(), 2.))];
        let mut empty = quad(100., 0., 100., 100., 2);
        empty.style = line.style.clone();
        let (mut d, n, v) = doc(vec![quad(0., 0., 100., 100., 1), empty, line], vec![quad(40., -10., 20., 200., 5)]);
        assert_eq!(net(&d, n).faces.len(), 2);
        ops::boolean(&mut d, &[n, v[0]], Op::Difference).unwrap();
        assert_eq!((by(&d, n, 1), net(&d, n).faces.len()), (8000, 3), "{:?}", net(&d, n));
        assert!(net(&d, n).nearest_edge(Point::new(25., 50.)).unwrap().2 < 0.01, "la linea fuori dallo stampo resta");
        assert!(net(&d, n).nearest_edge(Point::new(50., 50.)).unwrap().2 > 9.);
        assert!(net(&d, n).nearest_edge(Point::new(200., 50.)).unwrap().2 < 0.01, "la regione vuota resta");
        // buco: togliere un disco in mezzo a una regione
        let (mut d, n, v) = doc(pair(), vec![disc(50., 50., 20., 5)]);
        ops::boolean(&mut d, &[n, v[0]], Op::Difference).unwrap();
        assert!(ops::hit(&d, Point::new(50., 50.), 0.1, true) != Some(n) && (by(&d, n, 1) - 8743).abs() < 3);
        // rete ruotata e ingrandita, vincolo su un nodo che cambia numero e gradiente che non si sposta
        let (mut d, n, _) = doc(pair(), vec![]);
        ops::transform(&mut d, &[n], Affine::translate((300., 200.)) * Affine::rotate(0.4) * Affine::scale(1.5));
        let g = Paint::Grad { stops: vec![], kind: GradKind::Linear, p0: Point::ZERO, p1: Point::new(100., 0.), ratio: 1., focus: kurbo::Vec2::ZERO, spread: Default::default() };
        d.edit(n, |n| if let Kind::Net(n) = &mut n.kind { n.faces[0].paint = Some(g.clone()) });
        let i = net(&d, n).verts.iter().position(|p| *p == Point::new(200., 100.)).unwrap();
        let at = d.world(n) * Point::new(200., 100.);
        for k in 0..net(&d, n).verts.len() { d.constraints.push(Constraint { id: new_id(), kind: CKind::Fixed(PRef { node: n, i: k }, d.world(n) * net(&d, n).verts[k]) }) }
        let l = d.layers[0].id;
        let s = node(d.world(n) * Rect::new(-10., -10., 50., 50.).to_path(0.1), 5);
        let s = ops::add(&mut d, l, s);
        let was = d.constraints.len();
        ops::boolean(&mut d, &[n, s], Op::Difference).unwrap();
        sound(&d, n);
        assert_eq!(net(&d, n).faces.iter().filter(|f| f.paint == Some(g.clone())).count(), 1);
        assert_eq!(d.constraints.len(), was - 1, "il nodo tolto porta via il suo vincolo");
        for c in &d.constraints { let CKind::Fixed(r, p) = &c.kind else { panic!() }; assert!((d.world(n) * net(&d, n).verts[r.i] - *p).hypot() < 1e-6) }
        assert!(i < 6 && d.constraints.iter().any(|c| matches!(&c.kind, CKind::Fixed(_, p) if (*p - at).hypot() < 1e-9)));
    }
    #[test]
    fn random_networks_agree_with_plain_shapes() {
        // superfici confrontate con le stesse operazioni fatte sui poligoni, per tante reti curve
        let mut s = 7u64;
        let mut rnd = |m: f64| { s ^= s << 13; s ^= s >> 7; s ^= s << 17; (s % 100000) as f64 / 100000. * m };
        for t in 0..300 {
            let mut shape = |k: u8| match rnd(3.) as u8 {
                0 => disc(rnd(300.), rnd(300.), 30. + rnd(90.), k),
                1 => quad(rnd(300.), rnd(300.), 40. + rnd(150.), 40. + rnd(150.), k),
                _ => { let mut b = BezPath::new(); b.move_to((rnd(400.), rnd(400.))); for _ in 0..3 { b.curve_to((rnd(400.), rnd(400.)), (rnd(400.), rnd(400.)), (rnd(400.), rnd(400.))) } b.close_path(); node(b, k) }
            };
            let v = vec![shape(1), shape(2), shape(3)];
            let more = vec![shape(5)];
            let (d0, n, v) = doc(v, more);
            let (a, b) = (ops::area_of(&d0, n), ops::area_of(&d0, v[0]));
            for op in [Op::Union, Op::Difference, Op::Intersect, Op::Xor] {
                let want = area(&geom::boolean(&a, &b, op));
                let mut d = d0.clone();
                match ops::boolean(&mut d, &[n, v[0]], op) {
                    Err(_) => assert!(want < 5., "{t} {op:?}: {want}"),
                    Ok(_) => {
                        let got = area(&ops::area_of(&d, n));
                        assert!((got - want).abs() < 25. + want * 1e-3, "{t} {op:?}: {got} invece di {want}; a {} b {} prima {:?} dopo {:?}", area(&a), area(&b), regions(&d0, n).iter().map(|r| area(&r.0)).collect::<Vec<_>>(), regions(&d, n).iter().map(|r| (area(&r.0), r.1.is_some())).collect::<Vec<_>>());
                        let net = net(&d, n);
                        assert!(net.edges.iter().all(|e| e.a < net.verts.len() && e.b < net.verts.len()));
                    }
                }
            }
        }
    }
    #[test]
    fn drops_loops_and_odd_handles_are_cut_exactly() {
        // una goccia con un nodo solo, una curva che si annoda, una linea dritta con le maniglie disuguali
        let path = |m: (f64, f64), c: &[[(f64, f64); 3]]| { let mut b = BezPath::new(); b.move_to(m); for k in c { b.curve_to(k[0], k[1], k[2]) } b.close_path(); node(b, 3) };
        let bar = || quad(0., 90., 400., 20., 5);
        for (what, n) in [("goccia", path((200., 40.), &[[(330., 200.), (70., 200.), (200., 40.)]])),
            ("nodo", path((60., 60.), &[[(420., 220.), (-20., 220.), (340., 60.)], [(260., 20.), (140., 20.), (60., 60.)]])),
            ("maniglie", path((50., 40.), &[[(50., 41.), (50., 60.), (50., 180.)], [(300., 180.), (301., 180.), (320., 180.)], [(320., 60.), (320., 50.), (320., 40.)], [(60., 40.), (55., 40.), (50., 40.)]]))] {
            let (d0, n, v) = doc(vec![n], vec![bar()]);
            let (a, b) = (ops::area_of(&d0, n), ops::area_of(&d0, v[0]));
            for op in [Op::Union, Op::Difference, Op::Intersect, Op::Xor] {
                let mut d = d0.clone();
                ops::boolean(&mut d, &[n, v[0]], op).unwrap();
                sound(&d, n);
                let (got, want) = (area(&ops::area_of(&d, n)), area(&geom::boolean(&a, &b, op)));
                assert!((got - want).abs() < 8., "{what} {op:?}: {got} invece di {want}");
            }
        }
    }
}
