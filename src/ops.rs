//! Operazioni sul documento, indipendenti dall'interfaccia.
use crate::netops::{self, Rule};
use crate::i18n::tr;
use crate::constraints;
use crate::geom::{self, Op};
use crate::model::*;
use crate::scene::{self, node_path, Cmd};
use kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};
use std::sync::Arc;

pub fn world_bounds(d: &Doc, id: Id) -> Option<Rect> {
    let (n, p) = d.find(id)?;
    let r = scene::local_bounds(d, n);
    let a = p * n.xf;
    if let Some(b) = node_path(d, n).filter(|b| !b.elements().is_empty() && n.crop.is_none() && !matches!(n.kind, Kind::Text(_))) {
        return Some((a * b).bounding_box());
    }
    Some(a.transform_rect_bbox(r))
}
pub fn sel_bounds(d: &Doc, sel: &[Id]) -> Option<Rect> {
    sel.iter().filter_map(|i| world_bounds(d, *i)).reduce(|a, b| a.union(b))
}
/// Selezione senza discendenti di altri selezionati, in ordine di disegno.
pub fn tops(d: &Doc, sel: &[Id]) -> Vec<Id> {
    d.walk().iter().map(|n| n.0.id).filter(|i| sel.contains(i)).filter(|i| {
        let mut p = d.parent(*i);
        while let Some(q) = p {
            if sel.contains(&q) {
                return false;
            }
            p = d.parent(q);
        }
        true
    }).collect()
}
pub fn transform(d: &mut Doc, sel: &[Id], w: Affine) {
    let ids = tops(d, sel);
    // un clone segue già il suo originale: se si trasformano insieme non deve muoversi due volte
    let mut clones: Vec<(Id, Id, Affine)> = vec![];
    for id in &ids {
        let mut st = d.find(*id).map(|f| vec![f.0.clone()]).unwrap_or_default();
        while let Some(n) = st.pop() {
            if let Kind::Clone(o) = n.kind { if ids.contains(&o) { if let Some(o2) = d.node(o) { clones.push((n.id, o, o2.xf)) } } }
            if let Some(c) = n.children() { st.extend(c.iter().cloned()) }
        }
    }
    for id in ids {
        let p = d.parent_world(id);
        d.edit(id, |n| n.xf = p.inverse() * w * p * n.xf);
    }
    let after: Vec<Option<Affine>> = clones.iter().map(|c| d.node(c.1).map(|o| o.xf)).collect();
    for ((id, _, before), after) in clones.into_iter().zip(after) {
        if let Some(a) = after.filter(|a| a.determinant().abs() > 1e-14) { d.edit(id, |n| n.xf = n.xf * before * a.inverse()); }
    }
}
/// Inserisce sopra il nodo indicato, altrimenti in cima al livello attivo.
pub fn add(d: &mut Doc, layer: Id, n: Node) -> Id {
    let id = n.id;
    let l = d.layers.iter().find(|l| l.id == layer && !l.locked).or(d.layers.iter().rev().find(|l| !l.locked)).map(|l| l.id);
    match l {
        Some(l) => {
            let inv = d.world(l).inverse();
            let mut n = n;
            n.xf = inv * n.xf;
            d.edit(l, |g| {
                if let Some(c) = g.children_mut() {
                    c.push(n.into())
                }
            });
        }
        None => d.layers.push(Arc::new(Node::group(tr("ui.layer"), vec![n.into()], true))),
    }
    id
}
pub fn delete(d: &mut Doc, sel: &[Id]) {
    for id in tops(d, sel) {
        if d.layers.len() == 1 && d.layers[0].id == id {
            continue;
        }
        d.remove(id);
    }
}
pub fn duplicate(d: &mut Doc, sel: &[Id], off: Vec2) -> Vec<Id> {
    tops(d, sel).into_iter().filter_map(|id| {
        let mut n = (**d.find(id)?.0).clone();
        reid(&mut n);
        let p = d.parent_world(id);
        n.xf = p.inverse() * Affine::translate(off) * p * n.xf;
        let k = n.id;
        d.siblings(id, |v, i| v.insert(i + 1, n.into()));
        Some(k)
    }).collect()
}
/// Sostituisce la selezione con un solo nodo al posto del più alto. `f` riceve i nodi in coordinate documento.
fn replace(d: &mut Doc, ids: &[Id], f: impl FnOnce(Vec<Arc<Node>>) -> Option<Node>) -> Option<Id> {
    let last = *ids.last()?;
    let pw = d.parent_world(last);
    let ns: Vec<Arc<Node>> = ids.iter().filter_map(|i| {
        let (n, p) = d.find(*i)?;
        let mut n = (**n).clone();
        n.xf = p * n.xf;
        Some(Arc::new(n))
    }).collect();
    let mut n = f(ns)?;
    n.xf = pw.inverse() * n.xf;
    let id = n.id;
    d.siblings(last, |v, i| v.insert(i + 1, n.into()));
    ids.iter().for_each(|i| drop(d.remove(*i)));
    Some(id)
}
pub fn group(d: &mut Doc, sel: &[Id], clip: bool) -> Option<Id> {
    let ids = tops(d, sel);
    if clip && ids.len() < 2 {
        return None;
    }
    replace(d, &ids, |v| {
        let mut g = Node::group(if clip { tr("ui.clip") } else { tr("ui.object_group") }, v, false);
        if let Kind::Group { clip: c, .. } = &mut g.kind {
            *c = clip;
        }
        Some(g)
    })
}
pub fn ungroup(d: &mut Doc, sel: &[Id]) -> Vec<Id> {
    let mut o = vec![];
    for id in tops(d, sel) {
        let Some(n) = d.find(id).map(|n| n.0.clone()) else { continue };
        let ch: Vec<Arc<Node>> = match &n.kind {
            Kind::Group { children, layer: false, .. } => children.clone(),
            Kind::Blend { a, b, .. } => vec![a.clone(), b.clone()],
            _ => {
                o.push(id);
                continue;
            }
        };
        d.siblings(id, |v, i| {
            v.remove(i);
            for (k, c) in ch.iter().enumerate() {
                let mut c = (**c).clone();
                c.xf = n.xf * c.xf;
                o.push(c.id);
                v.insert(i + k, c.into());
            }
        });
    }
    o
}
/// 0 in fondo, 1 giù, 2 su, 3 in cima
pub fn order(d: &mut Doc, sel: &[Id], how: u8) {
    let mut ids = tops(d, sel);
    if how == 0 || how == 2 {
        ids.reverse();
    }
    for id in ids {
        d.siblings(id, |v, i| {
            // il vicino è scelto anche lui e non si è potuto spostare: scavalcarlo mescolerebbe il blocco
            let next = match how { 1 => i.checked_sub(1), 2 => Some(i + 1), _ => None };
            if next.and_then(|k| v.get(k)).is_some_and(|n| sel.contains(&n.id)) { return }
            let n = v.remove(i);
            let j = match how { 0 => 0, 1 => i.saturating_sub(1), 2 => (i + 1).min(v.len()), _ => v.len() };
            v.insert(j, n);
        });
    }
}
/// Tracciato in coordinate documento.
pub fn doc_path(d: &Doc, id: Id) -> Option<BezPath> {
    let (n, p) = d.find(id)?;
    node_path(d, n).map(|b| p * n.xf * b)
}
pub fn world_style(n: &Node, a: Affine) -> Style {
    moved_style(&n.style, a)
}
pub fn moved_style(s: &Style, a: Affine) -> Style {
    let mut s = s.clone();
    let k = a.determinant().abs().sqrt();
    for i in &mut s {
        i.paint_mut().transform(a);
        if let Look::Stroke(s) = &mut i.look {
            s.width *= k;
            s.dash.iter_mut().for_each(|d| *d *= k);
        }
    }
    s
}
/// Forme scelte, dal fondo alla cima, con la loro area. Di un gruppo semplice contano gli elementi.
pub fn shapes(d: &Doc, sel: &[Id]) -> Vec<Id> {
    let t = tops(d, sel);
    match t.as_slice() {
        [g] => match d.node(*g).map(|n| &n.kind) {
            Some(Kind::Group { children, clip: false, .. }) => children.iter().map(|c| c.id).collect(),
            _ => t,
        },
        _ => t,
    }
}
fn areas(d: &Doc, sel: &[Id]) -> Result<(Vec<Id>, Vec<geom::Poly>), String> {
    let ids: Vec<Id> = shapes(d, sel).into_iter().filter(|i| doc_path(d, *i).is_some()).collect();
    if ids.len() < 2 {
        return Err(tr("ui.select_at_least_two_shapes").into());
    }
    let p = ids.iter().map(|i| area_of(d, *i)).collect();
    Ok((ids, p))
}
/// Superficie di un oggetto, con la sua regola di riempimento. Di una rete, le regioni colorate.
pub fn area_of(d: &Doc, id: Id) -> geom::Poly {
    let eo = d.node(id).is_some_and(|n| n.style.iter().any(|s| matches!(s.look, Look::Fill { evenodd: true, .. })));
    doc_path(d, id).map(|b| geom::to_poly(&b, eo)).unwrap_or_default()
}
/// La prima rete fra questi oggetti.
fn net_of(d: &Doc, ids: &[Id]) -> Option<usize> { ids.iter().position(|i| netops::is_net(d, *i)) }
/// Sostituisce le forme con i pezzi dati, ognuno con lo stile della forma indicata.
fn put_pieces(d: &mut Doc, ids: &[Id], v: Vec<(geom::Poly, usize)>) -> Result<Vec<Id>, String> {
    if v.is_empty() { return Err(tr("ui.the_result_is_empty").into()) }
    if v.len() > 3000 { return Err(tr("ui.too_many_pieces").into()) }
    let src: Vec<(Arc<Node>, Style)> = ids.iter().map(|i| { let (n, p) = d.find(*i).unwrap(); (n.clone(), world_style(n, p * n.xf)) }).collect();
    let ch = v.iter().map(|(p, k)| {
        let (n, st) = &src[*k];
        Arc::new(Node { opacity: n.opacity, mode: n.mode, ..Node::new(&n.name, Kind::Path(bez_to_subs(&geom::refit(p))), st.clone()) })
    }).collect();
    let g = replace(d, ids, |_| Some(Node::group(tr("ui.object_group"), ch, false))).ok_or(tr("ui.the_operation_failed"))?;
    Ok(ungroup(d, &[g]))
}
pub fn solid(p: &geom::Poly) -> bool {
    let b = p.iter().flatten().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]);
    let per = (b[2] - b[0]) + (b[3] - b[1]);
    // le schegge larghe quasi zero nascono dagli arrotondamenti
    !p.is_empty() && geom::poly_area(p).abs() > per * per * 1e-6
}
/// Taglia le forme lungo tutte le sovrapposizioni: ogni zona diventa un pezzo a sé, col colore che si vedeva.
pub fn divide(d: &mut Doc, sel: &[Id]) -> Result<Vec<Id>, String> {
    let (ids, p) = areas(d, sel)?;
    if let Some(k) = net_of(d, &ids) { return netops::combine(d, &ids, k, Rule::Divide).map(|i| vec![i]) }
    let mut out: Vec<(geom::Poly, usize)> = vec![];
    let mut cover: geom::Poly = vec![];
    for (i, s) in p.iter().enumerate() {
        let paints = d.node(ids[i]).is_some_and(|n| n.style.iter().any(|s| s.visible && matches!(s.look, Look::Fill { .. })));
        let mut next = vec![];
        for (q, k) in out {
            next.push((geom::boolean(&q, s, Op::Difference), k));
            next.push((geom::boolean(&q, s, Op::Intersect), if paints { i } else { k }));
        }
        next.push((geom::boolean(s, &cover, Op::Difference), i));
        out = next.into_iter().flat_map(|(q, k)| geom::components(&q).into_iter().map(move |c| (c, k))).filter(|(c, _)| solid(c)).collect();
        if out.len() > 3000 { return Err(tr("ui.too_many_pieces").into()) }
        cover = geom::boolean(&cover, s, Op::Union);
    }
    put_pieces(d, &ids, out)
}
/// Toglie da ogni forma ciò che è coperto da quelle sopra.
pub fn trim(d: &mut Doc, sel: &[Id]) -> Result<Vec<Id>, String> {
    let (ids, p) = areas(d, sel)?;
    if net_of(d, &ids).is_some() { return netops::trim(d, &ids) }
    let mut above: geom::Poly = vec![];
    let mut out = vec![];
    for (i, s) in p.iter().enumerate().rev() {
        let q = geom::boolean(s, &above, Op::Difference);
        if solid(&q) { out.push((q, i)) }
        above = geom::boolean(&above, s, Op::Union);
    }
    out.reverse();
    put_pieces(d, &ids, out)
}
/// Ciò che serve per passare da un oggetto all'altro. Muovendo il cursore gli oggetti non cambiano: il calcolo si fa una volta sola.
fn between(d: &Doc, a: &Node, b: &Node) -> Option<std::rc::Rc<crate::morph::Between>> {
    use std::{cell::RefCell, rc::Rc};
    type Last = (Node, Node, Rc<crate::morph::Between>);
    thread_local!(static LAST: RefCell<Option<Last>> = const { RefCell::new(None) });
    if let Some(m) = LAST.with_borrow(|l| l.as_ref().filter(|l| l.0 == *a && l.1 == *b).map(|l| l.2.clone())) { return Some(m) }
    let m = Rc::new(crate::morph::Between::new(d, a, b)?);
    // un grafo o una copia dipendono anche da altri oggetti
    fn alone(n: &Node) -> bool { !matches!(n.kind, Kind::Graph(_) | Kind::Clone(_) | Kind::Text(_)) && n.children().is_none_or(|c| c.iter().all(|c| alone(c))) }
    if alone(a) && alone(b) { LAST.set(Some((a.clone(), b.clone(), m.clone()))) }
    Some(m)
}
/// Una sola forma fra due: con 0 è quella più a sinistra (o più in alto, se stanno una sopra l'altra), con 1 l'altra.
pub fn halfway(d: &mut Doc, sel: &[Id], t: f64) -> Result<Vec<Id>, String> {
    let ids: Vec<Id> = shapes(d, sel).into_iter().filter(|i| d.node(*i).is_some_and(|n| crate::morph::outline(d, n).is_some())).collect();
    let [a, b] = ids[..] else { return Err(tr("ui.a_blend_needs_two_different_shapes").into()) };
    let world = |i| { let (n, p) = d.find(i).unwrap(); Node { xf: p * n.xf, ..(**n).clone() } };
    let (x, y) = (world(a), world(b));
    let m = between(d, &x, &y).ok_or(tr(if [&x, &y].iter().any(|n| n.children().is_some()) { "ui.morph_group" } else { "ui.the_operation_failed" }))?;
    let c = |i| world_bounds(d, i).map_or(Point::ZERO, |r| r.center());
    let v = c(b) - c(a);
    let back = if v.x.abs() >= v.y.abs() { v.x < 0. } else { v.y < 0. };
    let mut m = m.node(if back { 1. - t } else { t });
    // cambia solo l'aspetto: il posto è sempre quello a metà strada
    if let Some(r) = crate::morph::outline(d, &m).map(|b| path_bbox(&(m.xf * b))) { m.xf = Affine::translate(c(a).midpoint(c(b)) - r.center()) * m.xf }
    replace(d, &ids, |_| Some(m)).map(|i| vec![i]).ok_or(tr("ui.the_operation_failed").into())
}
/// I due oggetti più in alto che si incrociano in quel punto: chi sta sopra e chi sta sotto.
pub fn crossing(d: &Doc, q: Point) -> Option<(Id, Id)> {
    let cache = scene::Cache::default();
    let cx = scene::Ctx::new(d, 1., Default::default(), &cache);
    let shape = |id: Id| Some(cx.silhouette(d.find(id)?.0, d.parent_world(id)));
    // livelli e gruppi bloccati o nascosti non si toccano
    let mut found: Vec<(Id, geom::Poly)> = d.walk_editable().iter().rev().map(|n| &n.0).filter(|n| n.children().is_none() && world_bounds(d, n.id).is_some_and(|r| r.inflate(80., 80.).contains(q)))
        .filter_map(|n| Some((n.id, shape(n.id)?))).filter(|s| geom::poly_contains(&s.1, q)).take(2).collect();
    let (low, up) = (found.pop()?, found.pop()?);
    // un oggetto tutto dentro l'altro (per esempio sopra uno sfondo) non lo incrocia: scambiandoli sparirebbe
    let both = geom::poly_area(&geom::boolean(&up.1, &low.1, geom::Op::Intersect)).abs();
    (both < geom::poly_area(&up.1).abs() * 0.98).then_some((up.0, low.0))
}
/// La linea lungo cui disporre gli altri oggetti: l'unico tracciato aperto, altrimenti l'unica figura chiusa senza riempimento.
pub fn guide_line(d: &Doc, sel: &[Id]) -> Option<Id> {
    let (mut open, mut empty) = (vec![], vec![]);
    let ids = shapes(d, sel);
    if ids.len() < 2 { return None }
    for id in ids {
        let Some((n, _)) = d.find(id) else { continue };
        let Some(b) = n.base_path().filter(|b| b.segments().next().is_some()) else { continue };
        if !closed_path(&b) { open.push(id) }
        let fill = |i: &AppItem| i.visible && i.opacity > 0. && matches!(i.look, Look::Fill { .. }) && !matches!(i.paint(), Paint::Solid(c) if c.a <= 0.);
        if !n.style.iter().any(fill) { empty.push(id) }
    }
    match (&open[..], &empty[..]) { ([a], _) | ([], [a]) => Some(*a), _ => None }
}
fn closed_path(b: &BezPath) -> bool {
    use kurbo::ParamCurve;
    let e = b.elements();
    let ends = b.segments().next().zip(b.segments().last());
    matches!(e.last(), Some(kurbo::PathEl::ClosePath)) || ends.is_some_and(|(a, z)| (a.start() - z.end()).hypot() < 1e-6)
}
/// Mette i centri degli oggetti a distanze uguali lungo la linea selezionata con loro. `turn`: ognuno si inclina come la linea.
pub fn along_line(d: &mut Doc, sel: &[Id], turn: bool) -> Result<Vec<Id>, String> {
    use kurbo::{ParamCurve, ParamCurveArclen};
    let line = guide_line(d, sel).ok_or(tr("ui.along_needs_line"))?;
    // con più tratti staccati vale il più lungo
    let edge = bez_to_subs(&doc_path(d, line).ok_or(tr("ui.the_operation_failed"))?).iter()
        .map(|s| { let b = subs_to_bez(std::slice::from_ref(s)); (crate::geom::Edge::new(b.segments().collect(), false), closed_path(&b), b) })
        .filter(|e| !e.0.segs.is_empty()).max_by(|a, b| a.0.lens.iter().sum::<f64>().total_cmp(&b.0.lens.iter().sum()));
    let (mut e, closed, b) = edge.ok_or(tr("ui.the_operation_failed"))?;
    // da sinistra a destra, o in senso orario: così gli oggetti inclinati non finiscono a testa in giù
    let (a, z) = (e.segs[0].start(), e.segs[e.segs.len() - 1].end());
    if if closed { b.area() < 0. } else { z.x < a.x - 1e-6 } { e = e.reversed() }
    let len: f64 = e.lens.iter().sum();
    if len < 1e-6 { return Err(tr("ui.the_operation_failed").into()) }
    let n_seg = e.segs.len() as f64;
    let place = |u: f64| { let i = (u as usize).min(e.segs.len() - 1); e.lens[..i].iter().sum::<f64>() + e.segs[i].subsegment(0. ..(u - i as f64).clamp(0., 1.)).arclen(1e-3) };
    // una figura chiusa si riempie a partire dal punto più alto
    let start = if closed {
        let top = (0..=400).map(|k| k as f64 / 400. * len).min_by(|x, y| { let h = |l: f64| e.at(e.param(l)).0.y; (h(*x) + 1e-9 * x).total_cmp(&(h(*y) + 1e-9 * y)) });
        top.unwrap_or(0.)
    } else { 0. };
    let ids: Vec<Id> = shapes(d, sel).into_iter().filter(|i| *i != line).collect();
    let mut v: Vec<(f64, Id, Point)> = ids.iter().filter_map(|i| {
        let c = world_bounds(d, *i)?.center();
        let u = e.nearest(c, n_seg).1;
        let mut l = place(u);
        if closed { l = (l - start).rem_euclid(len); if len - l < len * 1e-3 { l = 0. } } else {
            // oltre gli estremi conta quanto si è lontani, altrimenti sarebbero tutti alla pari
            let (q, t) = e.at(u);
            if l < len * 1e-4 { l = (c - q).dot(t).min(0.) } else if l > len * (1. - 1e-4) { l = len + (c - q).dot(t).max(0.) }
        }
        Some((l, *i, c))
    }).collect();
    // l'ordine è quello in cui stanno già lungo la linea; a pari posto vale l'ordine di disegno
    v.sort_by_key(|a| (a.0 / len * 1e6).round() as i64);
    let n = v.len();
    let step = if closed { len / n as f64 } else { len / (n.max(2) - 1) as f64 };
    for (k, (_, id, c)) in v.into_iter().enumerate() {
        let l = if closed { (start + k as f64 * step).rem_euclid(len) } else if n == 1 { len / 2. } else { k as f64 * step };
        let (q, t) = e.at(e.param(l));
        let m = Affine::translate(q.to_vec2()) * Affine::rotate(if turn { t.angle() } else { 0. }) * Affine::translate(-c.to_vec2());
        transform(d, &[id], m);
    }
    Ok(sel.to_vec())
}
/// Sottrae dalla forma in cima tutte quelle sotto.
pub fn subtract_below(d: &mut Doc, sel: &[Id]) -> Result<Vec<Id>, String> {
    let (ids, p) = areas(d, sel)?;
    let n = ids.len() - 1;
    if netops::is_net(d, ids[n]) { return netops::combine(d, &ids, n, Rule::Cut(n)).map(|i| vec![i]) }
    let q = p[..n].iter().fold(p[n].clone(), |a, b| geom::boolean(&a, b, Op::Difference));
    if !solid(&q) { return Err(tr("ui.the_result_is_empty").into()) }
    put_pieces(d, &ids, vec![(q, n)])
}
pub fn boolean(d: &mut Doc, sel: &[Id], op: Op) -> Result<Id, String> {
    let (ids, p) = areas(d, sel)?;
    // con una rete il risultato è una rete. Una rete che ne buca una figura è invece solo uno stampo
    match (op, net_of(d, &ids)) {
        (Op::Difference, Some(0)) => return netops::combine(d, &ids, 0, Rule::Cut(0)),
        (Op::Union, Some(k)) => return netops::combine(d, &ids, k, Rule::Union),
        (Op::Intersect, Some(k)) => return netops::combine(d, &ids, k, Rule::Intersect),
        (Op::Xor, Some(k)) => return netops::combine(d, &ids, k, Rule::Xor),
        _ => {}
    }
    let r = p[1..].iter().fold(p[0].clone(), |a, b| geom::boolean(&a, b, op));
    if r.is_empty() {
        return Err(tr("ui.the_result_is_empty").into());
    }
    let b = geom::refit(&r);
    let (first, w) = d.find(ids[0]).map(|(n, p)| (n.clone(), p * n.xf)).unwrap();
    replace(d, &ids, |_| Some(Node { opacity: first.opacity, mode: first.mode, ..Node::new(tr("ui.path"), Kind::Path(bez_to_subs(&b)), world_style(&first, w)) })).ok_or(tr("ui.the_operation_failed").into())
}
/// Oggetti visibili e non bloccati disegnati sopra `id`, dal più basso. Dentro un gruppo contano solo quelli del gruppo.
fn above(d: &Doc, id: Id) -> Vec<Id> {
    let Some(p) = d.parent(id).and_then(|p| d.node(p)) else { return vec![] };
    let c = p.children().map_or(&[][..], |v| &v[..]);
    // l'ultimo di un ritaglio è la maschera, non un oggetto che si vede
    let c = if matches!(p.kind, Kind::Group { clip: true, .. }) { &c[..c.len().saturating_sub(1)] } else { c };
    let own = c.iter().position(|n| n.id == id).map_or(&[][..], |i| &c[i + 1..]);
    let l = d.layers.iter().position(|l| l.id == p.id);
    let more = l.into_iter().flat_map(|i| &d.layers[i + 1..]).filter(|l| l.visible && !l.locked).flat_map(|l| l.children().map_or(&[][..], |v| &v[..]));
    // una foto non ha una forma da usare come stampo
    fn photo(n: &Node) -> bool { matches!(n.kind, Kind::Image(_)) || n.children().is_some_and(|c| c.iter().any(|c| photo(c))) }
    own.iter().chain(more).filter(|n| n.visible && !n.locked && !photo(n)).map(|n| n.id).collect()
}
/// Spessore medio di una sagoma: per una striscia lunga è la sua larghezza.
fn thickness(p: &geom::Poly) -> f64 {
    let l: f64 = p.iter().map(|c| (0..c.len()).map(|i| { let (a, b) = (c[i], c[(i + 1) % c.len()]); (a[0] - b[0]).hypot(a[1] - b[1]) }).sum::<f64>()).sum();
    if l < 1e-12 { 0. } else { 2. * geom::poly_area(p).abs() / l }
}
/// In un colpo solo: tutto ciò che sta sopra una figura e la tocca diventa una sagoma, che si unisce alla figura (`Union`) o la buca (`Difference`).
/// Chi è solo appoggiato non buca, nemmeno se sconfina di un'inezia: la parte in comune deve essere spessa almeno il 2% delle due figure.
/// È una proporzione, quindi non dipende dalla scala del disegno né dallo zoom.
/// Per l'unione conta anche ciò che la tocca attraverso altri pezzi. Quello che non tocca resta dov'è.
pub fn with_above(d: &mut Doc, id: Id, op: Op) -> Result<Id, String> {
    let n = d.node(id).ok_or_else(|| tr("ui.select_an_object").to_string())?;
    let open = matches!(&n.kind, Kind::Path(s) if s.iter().all(|s| !s.closed)) && !n.style.iter().any(|s| matches!(s.look, Look::Fill { .. }));
    if open || n.children().is_some() || matches!(n.kind, Kind::Image(_)) { return Err(tr("ui.above_needs_shape").into()) }
    let eo = n.style.iter().any(|s| matches!(s.look, Look::Fill { evenodd: true, .. }));
    let base = geom::to_poly(&doc_path(d, id).ok_or_else(|| tr("ui.above_needs_shape").to_string())?, eo);
    if base.is_empty() { return Err(tr("ui.above_needs_shape").into()) }
    let mut wait: Vec<(Id, Rect)> = above(d, id).into_iter().filter_map(|i| {
        // l'ingombro non comprende i contorni: si allarga di quanto basta
        fn wide(n: &Node, k: f64) -> f64 {
            let k = k * n.xf.determinant().abs().sqrt();
            n.style.iter().map(|s| if let Look::Stroke(s) = &s.look { s.width * k * 2. } else { 0. }).chain(n.children().into_iter().flatten().map(|c| wide(c, k))).fold(0., f64::max)
        }
        let m = wide(d.node(i)?, d.parent_world(i).determinant().abs().sqrt()) + 0.01;
        Some((i, world_bounds(d, i)?.inflate(m, m)))
    }).collect();
    let cache = scene::Cache::default();
    let cx = scene::Ctx::new(d, 4., Default::default(), &cache);
    let ink = |i: Id| d.find(i).map(|(n, p)| cx.silhouette(n, p)).unwrap_or_default();
    let bb = |p: &geom::Poly| path_bbox(&geom::poly_path(p));
    let near = |a: Rect, b: Rect| a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1;
    let (mut used, mut stamp): (Vec<Id>, geom::Poly) = (vec![], vec![]);
    // un giro per la foratura; per l'unione si riparte dai pezzi appena presi, finché se ne trovano
    let mut front = vec![base.clone()];
    while let Some(f) = front.pop() {
        let r = bb(&f);
        let (hot, cold): (Vec<_>, Vec<_>) = wait.into_iter().partition(|w| near(w.1, r));
        wait = cold;
        for w in hot {
            let s = ink(w.0);
            let both = if s.is_empty() { vec![] } else { geom::boolean(&f, &s, Op::Intersect) };
            let real = !both.is_empty() && (op == Op::Union || thickness(&both) >= thickness(&f).min(thickness(&s)) * 0.02);
            let hit = !s.is_empty() && (real
                // due pezzi accostati, senza sovrapporsi, fanno comunque una figura sola
                || op == Op::Union && geom::components(&geom::boolean(&f, &s, Op::Union)).len() < geom::components(&f).len() + geom::components(&s).len());
            if !hit { wait.push(w); continue }
            used.push(w.0);
            stamp = geom::boolean(&stamp, &s, Op::Union);
            if op == Op::Union { front.push(s) }
        }
    }
    if used.is_empty() { return Err(tr("ui.above_nothing").into()) }
    if netops::is_net(d, id) { netops::with_above(d, id, &used, &stamp, op)? } else {
        let r = geom::boolean(&base, &stamp, op);
        if r.is_empty() { return Err(tr("ui.the_result_is_empty").into()) }
        set_doc_path(d, id, &geom::refit(&r));
    }
    used.iter().for_each(|i| drop(d.remove(*i)));
    Ok(id)
}
pub fn to_path(d: &mut Doc, sel: &[Id]) {
    for id in tops(d, sel) {
        let Some(b) = d.node(id).and_then(|n| if matches!(n.kind, Kind::Net(_) | Kind::Image(_)) { None } else { node_path(d, n) }) else { continue };
        d.edit(id, |n| {
            let b = if n.effects.is_empty() { b } else { geom::simplify(&b, geom::auto_tol(&b) * 6.) };
            n.kind = match n.kind {
                Kind::Ellipse { cx, cy, rx, ry, arc: None } if n.effects.is_empty() => Kind::Path(vec![four_nodes(cx, cy, rx, ry)]),
                _ => Kind::Path(bez_to_subs(&b)),
            };
            n.effects.clear();
            n.corners = Corners::default();
        });
    }
}
/// Ellisse con i quattro nodi ai lati, come ci si aspetta di trovarli per modificarla.
pub fn four_nodes(cx: f64, cy: f64, rx: f64, ry: f64) -> SubPath {
    const K: f64 = 0.5522847498307936;
    let nodes = [(0., -1.), (1., 0.), (0., 1.), (-1., 0.)].map(|(x, y): (f64, f64)| {
        let at = |x: f64, y: f64| Point::new(cx + x * rx, cy + y * ry);
        let mut n = PNode::corner(at(x, y));
        // si gira in senso orario
        (n.hin, n.hout, n.smooth) = (at(x + y * K, y - x * K), at(x - y * K, y + x * K), true);
        n
    });
    SubPath { nodes: nodes.to_vec(), closed: true }
}
/// Come `to_path`, ma entra nei gruppi e restituisce gli oggetti che ora sono tracciati.
pub fn to_paths(d: &mut Doc, sel: &[Id]) -> Vec<Id> {
    fn leaves(n: &Node, o: &mut Vec<Id>) { match n.children() { Some(c) => c.iter().for_each(|c| leaves(c, o)), None => o.push(n.id) } }
    let mut ids = vec![];
    for id in tops(d, sel) { if let Some(n) = d.node(id) { leaves(n, &mut ids) } }
    to_path(d, &ids);
    ids.retain(|i| d.node(*i).is_some_and(|n| matches!(&n.kind, Kind::Path(s) if s.iter().any(|s| !s.nodes.is_empty()))));
    ids
}
/// Cambia la direzione di un testo lasciando fermo il suo angolo in alto a sinistra.
pub fn set_dir(d: &mut Doc, id: Id, dir: Dir) {
    let at = |d: &Doc| d.node(id).map(|n| scene::local_bounds(d, n));
    let Some(a) = at(d) else { return };
    d.edit(id, |n| if let Kind::Text(t) = &mut n.kind { t.dir = dir });
    let Some(b) = at(d) else { return };
    if a.area() > 0. && b.area() > 0. { d.edit(id, |n| n.xf *= Affine::translate(a.origin() - b.origin())); }
}
/// Da orizzontale a verticale e viceversa.
pub fn flip_text(d: &mut Doc, sel: &[Id]) -> Result<Vec<Id>, String> {
    for id in sel {
        if let Some(Kind::Text(t)) = d.node(*id).map(|n| &n.kind) { if t.on_path.is_none() { let v = t.vertical(); set_dir(d, *id, if v { Dir::Horizontal } else { Dir::Rl }) } }
    }
    Ok(sel.to_vec())
}
/// Scompone aspetto, pennelli, 3D, grafi e fusioni in tracciati semplici.
pub fn expand(d: &mut Doc, sel: &[Id]) -> Vec<Id> {
    tops(d, sel).into_iter().filter_map(|id| {
        let (n, _) = d.find(id)?;
        let n = n.clone();
        let cache = scene::Cache::default();
        let cx = scene::Ctx::new(d, 4., Default::default(), &cache);
        let mut m = (*n).clone();
        (m.opacity, m.mode, m.blur, m.shadow) = (1., BlendMode::Normal, 0., None);
        let mut c = vec![];
        cx.emit(&Arc::new(m), Affine::IDENTITY, &mut c, 0);
        let ch: Vec<Arc<Node>> = c.iter().filter_map(|c| match c {
            Cmd::Draw(k) if k.tex.is_none() || !matches!(k.paint, Paint::Solid(_)) => {
                let mut p = k.paint.clone();
                p.transform(k.xf);
                let mut f = AppItem::fill(p);
                (f.opacity, f.overprint) = (k.alpha, k.overprint);
                if let Look::Fill { evenodd, .. } = &mut f.look {
                    *evenodd = k.evenodd;
                }
                let b = k.xf * (*k.path).clone();
                Some(Arc::new(Node::new(tr("ui.path"), Kind::Path(bez_to_subs(&b)), vec![f])))
            }
            _ => None,
        }).collect();
        if ch.is_empty() {
            return Some(id);
        }
        let mut g = if ch.len() == 1 { (*ch[0]).clone() } else { Node::group(&n.name, ch, false) };
        (g.opacity, g.mode, g.blur, g.shadow) = (n.opacity, n.mode, n.blur, n.shadow.clone());
        let k = g.id;
        d.siblings(id, |v, i| v[i] = g.into());
        Some(k)
    }).collect()
}
pub fn combine(d: &mut Doc, sel: &[Id]) -> Option<Id> {
    let ids: Vec<Id> = tops(d, sel).into_iter().filter(|i| doc_path(d, *i).is_some()).collect();
    if ids.len() < 2 {
        return None;
    }
    let subs: Vec<SubPath> = ids.iter().flat_map(|i| bez_to_subs(&doc_path(d, *i).unwrap())).collect();
    let (f, w) = d.find(ids[0]).map(|(n, p)| (n.clone(), p * n.xf))?;
    let mut st = world_style(&f, w);
    st.iter_mut().for_each(|s| if let Look::Fill { evenodd, .. } = &mut s.look { *evenodd = true });
    replace(d, &ids, |_| Some(Node::new(tr("ui.compound_path"), Kind::Path(subs), st)))
}
/// Oggetti di una fusione, uno per passaggio: il primo, quelli intermedi e l'ultimo, come si vedono.
fn blend_parts(d: &Doc, n: &Node) -> Option<Vec<Node>> {
    let Kind::Blend { a, b, steps, ease } = &n.kind else { return None };
    let m = crate::morph::Between::new(d, a, b);
    let step = |t: f64| m.as_ref().map(|m| m.node(t));
    // con un ritaglio tutti i passaggi devono avere le stesse coordinate; altrimenti i due estremi restano gli originali
    let end = |o: &Arc<Node>, t: f64| if n.crop.is_some() { step(t).unwrap_or_else(|| (**o).clone()) } else { (**o).clone() };
    let mut v = vec![end(a, 0.)];
    if m.is_some() { v.extend((1..=(*steps).min(500)).filter_map(|i| step((i as f64 / (*steps + 1) as f64).powf(ease.max(0.05))))) }
    v.push(end(b, 1.));
    for k in &mut v {
        k.xf = n.xf * k.xf;
        k.opacity *= n.opacity;
        if n.mode != BlendMode::Normal { k.mode = n.mode }
        if n.blur > 0. { k.blur = n.blur }
        if n.shadow.is_some() { k.shadow = n.shadow.clone() }
        if n.crop.is_some() { k.crop = n.crop }
        (k.visible, k.locked) = (n.visible, n.locked);
        reid(k);
    }
    Some(v)
}
/// Riunisce ogni contorno esterno con i suoi fori: una "o" resta una "o".
/// Un contorno pieno che finisce dove comincia è chiuso, anche se nel file manca il comando che lo dice: molte icone sono scritte così.
/// Senza una linea di contorno basta che sia pieno. `exact`: solo dove il disegno resta identico e i due capi coincidono. Vero se ha chiuso qualcosa.
pub fn seal(n: &mut Node, exact: bool) -> bool {
    let fill = n.style.iter().any(|s| s.visible && matches!(s.look, Look::Fill { .. }));
    let line = n.style.iter().any(|s| s.visible && matches!(s.look, Look::Stroke(_)));
    let Kind::Path(v) = &mut n.kind else { return false };
    if !fill || exact && line { return false }
    let mut any = false;
    for s in v.iter_mut().filter(|s| !s.closed && s.nodes.len() > 2) {
        let r = s.nodes.iter().skip(1).fold(Rect::from_points(s.nodes[0].p, s.nodes[0].p), |r, n| r.union_pt(n.p));
        let (a, b) = (s.nodes[0], s.nodes[s.nodes.len() - 1]);
        if (a.p - b.p).hypot() <= 1e-4 * r.width().max(r.height()) {
            // primo e ultimo sono lo stesso nodo
            s.nodes.pop();
            s.nodes[0].hin = b.hin + (a.p - b.p);
        } else if line || exact { continue }
        s.closed = true;
        any = true;
    }
    any
}
pub fn islands(s: Vec<SubPath>) -> Vec<Vec<SubPath>> {
    let b: Vec<BezPath> = s.iter().map(|s| subs_to_bez(std::slice::from_ref(s))).collect();
    let area: Vec<f64> = b.iter().map(|b| b.area().abs()).collect();
    let inside = |i: usize, j: usize| i != j && s[j].closed && area[j] > area[i] && b[i].elements().first().and_then(|e| e.end_point()).is_some_and(|p| b[j].winding(p) != 0);
    let depth: Vec<usize> = (0..s.len()).map(|i| (0..s.len()).filter(|j| inside(i, *j)).count()).collect();
    let mut v: Vec<(usize, Vec<SubPath>)> = (0..s.len()).filter(|i| depth[*i] % 2 == 0).map(|i| (i, vec![s[i].clone()])).collect();
    for i in (0..s.len()).filter(|i| depth[*i] % 2 == 1) {
        let home = v.iter().enumerate().filter(|(_, o)| depth[o.0] + 1 == depth[i] && inside(i, o.0)).min_by(|x, y| area[x.1.0].total_cmp(&area[y.1.0])).map(|o| o.0);
        match home { Some(k) => v[k].1.push(s[i].clone()), None => v.push((i, vec![s[i].clone()])) }
    }
    v.into_iter().map(|v| v.1).collect()
}
/// Una figura ha dei buchi da staccare?
pub fn holed(d: &Doc, sel: &[Id]) -> bool {
    tops(d, sel).iter().filter_map(|i| d.node(*i)).any(|n| {
        if !matches!(&n.kind, Kind::Path(s) if s.len() > 1 && s.len() < 120) { return false }
        let mut n = n.clone();
        seal(&mut n, false);
        matches!(n.kind, Kind::Path(s) if islands(s.clone()).len() < s.len())
    })
}
/// Ogni contorno diventa una forma piena, buchi compresi.
pub fn split_holes(d: &mut Doc, sel: &[Id]) -> Result<Vec<Id>, String> {
    let o: Vec<Id> = tops(d, sel).into_iter().flat_map(|id| {
        let Some(n) = d.node(id).cloned() else { return vec![] };
        let Kind::Path(s) = &n.kind else { return vec![id] };
        let v: Vec<Arc<Node>> = s.iter().map(|s| { let mut m = n.clone(); (m.id, m.kind) = (new_id(), Kind::Path(vec![s.clone()])); Arc::new(m) }).collect();
        let ids = v.iter().map(|n| n.id).collect();
        d.siblings(id, |s, i| drop(s.splice(i..=i, v)));
        ids
    }).collect();
    Ok(o)
}
/// Divide in tracciati separati, ognuno con i suoi buchi: sottotracciati, passaggi di una fusione, lettere, regioni, parti di un grafico.
/// Nei gruppi lavora su ogni oggetto. Errore se non c'è nulla da dividere.
pub fn break_apart(d: &mut Doc, sel: &[Id]) -> Result<Vec<Id>, String> {
    fn one(d: &mut Doc, id: Id) -> Option<Vec<Id>> {
        let n = d.node(id)?.clone();
        let put = |d: &mut Doc, v: Vec<Node>| -> Option<Vec<Id>> {
            if v.len() < 2 { return None }
            let ids = v.iter().map(|n| n.id).collect();
            d.siblings(id, |s, i| drop(s.splice(i..=i, v.into_iter().map(Arc::new))));
            Some(ids)
        };
        match &n.kind {
            Kind::Group { children, .. } => {
                let ids: Vec<Id> = children.iter().map(|c| c.id).collect();
                // i pezzi restano nel loro gruppo, che resta selezionato
                ids.into_iter().fold(false, |any, c| one(d, c).is_some() || any).then(|| vec![id])
            }
            Kind::Blend { .. } => { let v = blend_parts(d, &n)?; put(d, v) }
            Kind::Net(_) | Kind::Clone(_) | Kind::Graph(_) | Kind::Chart(_) => {
                let k = expand(d, &[id]);
                d.node(*k.first()?)?.children()?;
                Some(ungroup(d, &k))
            }
            Kind::Text(t) if t.runs.iter().any(|r| r.f.style.is_some()) => {
                // parole con aspetti diversi: prima si separano quelle, poi le lettere
                let k = expand(d, &[id]);
                let v = if d.node(*k.first()?)?.children().is_some() { ungroup(d, &k) } else { k };
                Some(v.into_iter().flat_map(|i| letters(d, i).unwrap_or(vec![i])).collect())
            }
            Kind::Text(_) => { to_path(d, &[id]); letters(d, id) }
            Kind::Image(_) => None,
            _ => {
                // angoli ed effetti si fissano prima: divisi, ognuno li applicherebbe per conto suo
                if n.corners.r > 0. || !n.effects.is_empty() { to_path(d, &[id]) }
                d.edit(id, |n| drop(seal(n, false)));
                letters(d, id)
            }
        }
    }
    fn letters(d: &mut Doc, id: Id) -> Option<Vec<Id>> {
        let n = d.node(id)?.clone();
        let Kind::Path(s) = &n.kind else { return None };
        let v: Vec<Arc<Node>> = islands(s.clone()).into_iter().map(|s| { let mut m = n.clone(); (m.id, m.kind) = (new_id(), Kind::Path(s)); Arc::new(m) }).collect();
        if v.len() < 2 { return None }
        let ids = v.iter().map(|n| n.id).collect();
        d.siblings(id, |s, i| drop(s.splice(i..=i, v)));
        Some(ids)
    }
    let before = d.clone();
    let mut any = false;
    let o = tops(d, sel).into_iter().flat_map(|id| match one(d, id) { Some(v) => { any = true; v } None => vec![id] }).collect();
    if !any { *d = before; return Err(tr(if holed(d, sel) { "ui.only_holes" } else { "ui.nothing_to_split" }).into()) }
    Ok(o)
}
pub fn network(d: &mut Doc, sel: &[Id]) -> Result<Id, String> {
    let ids: Vec<Id> = tops(d, sel).into_iter().filter(|i| doc_path(d, *i).is_some()).collect();
    if ids.is_empty() {
        return Err(tr("ui.select_one_or_more_shapes").into());
    }
    let sh: Vec<(BezPath, Option<Paint>)> = ids.iter().map(|i| {
        let (n, p) = d.find(*i).unwrap();
        let st = world_style(n, p * n.xf);
        (doc_path(d, *i).unwrap(), st.iter().rev().find(|s| s.visible && matches!(s.look, Look::Fill { .. })).map(|s| s.paint().clone()))
    }).collect();
    let net = geom::build_network(&sh);
    if net.edges.len() > 6000 {
        return Err(tr("ui.drawing_too_complex_for_a_network").into());
    }
    let st: Style = d.find(ids[0]).map(|(n, p)| world_style(n, p * n.xf)).unwrap().into_iter().filter(|s| matches!(&s.look, Look::Stroke(k) if k.plain())).collect();
    replace(d, &ids, |_| Some(Node::new(tr("ui.network"), Kind::Net(net), st))).ok_or(tr("ui.the_operation_failed").into())
}
pub fn blend(d: &mut Doc, a: Id, b: Id, steps: u32) -> Option<Id> {
    let ok = |i| d.node(i).is_some_and(|n| crate::morph::outline(d, n).is_some());
    if a == b || !ok(a) || !ok(b) {
        return None;
    }
    let ids = tops(d, &[a, b]);
    if ids.len() != 2 {
        return None;
    }
    // un gruppo diventa una rete: è quella che si trasforma, e che si ritrova separando la fusione
    for id in &ids {
        let n = d.node(*id)?;
        if n.children().is_some() { let mut w = crate::morph::whole(d, n)?; w.id = *id; d.edit(*id, |n| *n = w); }
    }
    replace(d, &ids, |v| Some(Node::new(tr("ui.blend"), Kind::Blend { a: v[0].clone(), b: v[1].clone(), steps, ease: 1. }, vec![])))
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Al { L, CX, R, T, CY, B }
pub fn align(d: &mut Doc, sel: &[Id], how: Al, to: Option<Rect>, optical: bool) {
    let ids = tops(d, sel);
    let Some(r) = to.or(sel_bounds(d, &ids)) else { return };
    for id in ids {
        let Some(b) = world_bounds(d, id) else { continue };
        let c = if optical { crate::raster::optical_center(d, id).unwrap_or(b.center()) } else { b.center() };
        let v = match how {
            Al::L => Vec2::new(r.x0 - b.x0, 0.),
            Al::R => Vec2::new(r.x1 - b.x1, 0.),
            Al::CX => Vec2::new(r.center().x - c.x, 0.),
            Al::T => Vec2::new(0., r.y0 - b.y0),
            Al::B => Vec2::new(0., r.y1 - b.y1),
            Al::CY => Vec2::new(0., r.center().y - c.y),
        };
        transform(d, &[id], Affine::translate(v));
    }
}
pub fn distribute(d: &mut Doc, sel: &[Id], vertical: bool) {
    let mut v: Vec<(Id, Rect)> = tops(d, sel).into_iter().filter_map(|i| Some((i, world_bounds(d, i)?))).collect();
    if v.len() < 3 {
        return;
    }
    let f = |r: &Rect| if vertical { (r.y0, r.y1) } else { (r.x0, r.x1) };
    v.sort_by(|a, b| f(&a.1).0.total_cmp(&f(&b.1).0));
    let tot: f64 = v.iter().map(|r| f(&r.1).1 - f(&r.1).0).sum();
    let gap = (f(&v.last().unwrap().1).1 - f(&v[0].1).0 - tot) / (v.len() - 1) as f64;
    let mut x = f(&v[0].1).0;
    for (id, r) in v {
        let m = x - f(&r).0;
        transform(d, &[id], Affine::translate(if vertical { (0., m) } else { (m, 0.) }));
        x += f(&r).1 - f(&r).0 + gap;
    }
}
fn relayout(d: &mut Doc) {
    let mut g: Vec<(Id, AutoLayout)> = d.walk().iter().filter_map(|(n, _)| match &n.kind {
        Kind::Group { layout: Some(l), .. } => Some((n.id, l.clone())),
        _ => None,
    }).collect();
    g.reverse(); // prima i gruppi interni
    for (id, l) in g {
        let Some(n) = d.node(id) else { continue };
        let b: Vec<Rect> = n.children().unwrap().iter().map(|c| c.xf.transform_rect_bbox(scene::local_bounds(d, c))).collect();
        if b.is_empty() {
            continue;
        }
        let f = |r: &Rect| if l.vertical { (r.y0, r.y1, r.x0, r.x1) } else { (r.x0, r.x1, r.y0, r.y1) };
        // il primo elemento, se si chiama "Sfondo", si adatta al contenuto
        let bg = crate::i18n::is(&n.children().unwrap()[0].name, "ui.background") && b.len() > 1;
        let it = &b[bg as usize..];
        let cross = it.iter().map(|r| f(r).3 - f(r).2).fold(0., f64::max);
        let (o0, c0) = if bg { (f(&b[0]).0 + l.pad, f(&b[0]).2 + l.pad) } else { (f(&it[0]).0, it.iter().map(|r| f(r).2).fold(f64::MAX, f64::min)) };
        let mut x = o0;
        let mut mv: Vec<Affine> = vec![Affine::IDENTITY; b.len()];
        for (i, r) in it.iter().enumerate() {
            let q = f(r);
            let c = c0 + (cross - (q.3 - q.2)) * l.align as f64 / 2.;
            let v = if l.vertical { Vec2::new(c - q.2, x - q.0) } else { Vec2::new(x - q.0, c - q.2) };
            mv[i + bg as usize] = Affine::translate(v);
            x += q.1 - q.0 + l.gap;
        }
        if bg {
            let main = x - l.gap - o0 + 2. * l.pad;
            let cr = cross + 2. * l.pad;
            let (w, h) = if l.vertical { (cr, main) } else { (main, cr) };
            mv[0] = Affine::translate(b[0].origin().to_vec2()) * Affine::scale_non_uniform(w / b[0].width().max(1e-6), h / b[0].height().max(1e-6)) * Affine::translate(-b[0].origin().to_vec2());
        }
        d.edit(id, |n| {
            for (c, m) in n.children_mut().unwrap().iter_mut().zip(mv) {
                let k = m.as_coeffs();
                if k.iter().zip([1., 0., 0., 1., 0., 0.]).all(|(a, b)| (a - b).abs() < 1e-7) {
                    continue;
                }
                let c = Arc::make_mut(c);
                let loc = c.xf.inverse() * m * c.xf;
                if (k[0] == 1. && k[3] == 1.) || !c.bake(loc) {
                    c.xf = m * c.xf;
                }
            }
        });
    }
}
/// Dopo ogni modifica: formule, vincoli, layout automatico. Restituisce i messaggi.
pub fn settle(d: &mut Doc, drag: &[Id]) -> Vec<String> {
    let mut e = if d.sheet.binds.is_empty() { vec![] } else { crate::sheet::apply(d) };
    e.extend(crate::chart::feed(d));
    if !d.constraints.is_empty() {
        let r = constraints::solve(d, drag);
        if r.is_nan() || r > 0.05 {
            e.push(tr("ui.some_constraints_conflict_with_each").into());
        }
    }
    relayout(d);
    crate::persp::settle(d);
    e
}
/// Costruttore di forme: unisce le zone toccate e le toglie alle altre figure.
pub fn shape_build(d: &mut Doc, sel: &[Id], pts: &[Point], erase: bool) -> Option<Vec<Id>> {
    let p = crate::build::Plan::new(d, (0, 0, sel.to_vec(), true));
    let mut z = vec![];
    for q in pts { if let Some(k) = p.zone_at(*q) { if !z.contains(&k) { z.push(k) } } }
    p.merge(d, &z, erase)
}
/// Lo stesso quando c'è di mezzo una rete: la zona presa diventa una sua regione.
pub fn shape_build_net(d: &mut Doc, sel: &[Id], pts: &[Point], erase: bool) -> Option<Vec<Id>> {
    let ids: Vec<Id> = tops(d, sel).into_iter().filter(|i| doc_path(d, *i).is_some()).collect();
    let ps: Vec<geom::Poly> = ids.iter().map(|i| geom::to_poly(&doc_path(d, *i).unwrap(), false)).collect();
    // di una rete contano le singole regioni
    let regions: Vec<(Id, geom::Poly, Option<Paint>)> = ids.iter().filter(|i| netops::is_net(d, **i)).flat_map(|i| netops::regions(d, *i).into_iter().map(|r| (*i, r.0, r.1))).collect();
    let parts: Vec<&geom::Poly> = ids.iter().zip(&ps).filter(|i| !netops::is_net(d, *i.0)).map(|i| i.1).chain(regions.iter().map(|r| &r.1)).collect();
    let mut acc: geom::Poly = vec![];
    for p in pts {
        if geom::poly_contains(&acc, *p) {
            continue;
        }
        let (i, o): (Vec<_>, Vec<_>) = parts.iter().copied().partition(|q| geom::poly_contains(q, *p));
        let Some(f) = i.first() else { continue };
        let r = i[1..].iter().fold((*f).clone(), |a, b| geom::boolean(&a, b, Op::Intersect));
        let r = o.iter().fold(r, |a, b| geom::boolean(&a, b, Op::Difference));
        if let Some(c) = geom::components(&r).into_iter().find(|c| geom::poly_contains(c, *p)) {
            acc = geom::boolean(&acc, &c, Op::Union);
        }
    }
    if acc.is_empty() {
        return None;
    }
    let touched = |i: Id| regions.iter().any(|r| r.0 == i && solid(&geom::boolean(&r.1, &acc, Op::Intersect)));
    let nets: Vec<Id> = ids.iter().copied().filter(|i| netops::is_net(d, *i) && touched(*i)).collect();
    if let Some(&host) = nets.first() {
        // la zona presa diventa una regione della rete; agli altri oggetti si toglie. Il colore è quello sotto il primo punto
        let paint = ids.iter().rev().find_map(|i| {
            if let Some(r) = regions.iter().find(|r| r.0 == *i && geom::poly_contains(&r.1, pts[0])) { return Some(r.2.clone()) }
            let (n, p) = d.find(*i).filter(|_| !netops::is_net(d, *i) && geom::poly_contains(&area_of(d, *i), pts[0]))?;
            Some(world_style(n, p * n.xf).iter().rev().find(|s| s.visible && matches!(s.look, Look::Fill { .. })).map(|s| s.paint().clone()))
        }).flatten();
        let before = d.clone();
        let mut out = vec![];
        for id in &ids {
            let others: Vec<Id> = ids.iter().copied().filter(|i| i != id).collect();
            // si lavora sugli originali: i bordi di uno servono agli altri
            let mut e = before.clone();
            if nets.contains(id) {
                if netops::build(&mut e, *id, &others, &acc, paint.clone(), erase || *id != host).is_err() { d.remove(*id); continue }
                let k = e.node(*id)?.kind.clone();
                d.edit(*id, |n| n.kind = k);
                d.constraints.retain(|c| !c.kind.refs().iter().any(|r| r.node == *id) || e.constraints.iter().any(|x| x.id == c.id));
                for c in &mut d.constraints { if let Some(x) = e.constraints.iter().find(|x| x.id == c.id && x.kind.refs().iter().any(|r| r.node == *id)) { *c = x.clone() } }
            } else if !netops::is_net(d, *id) {
                let p = area_of(&before, *id);
                if solid(&geom::boolean(&p, &acc, Op::Intersect)) {
                    let r = geom::boolean(&p, &acc, Op::Difference);
                    if !solid(&r) { d.remove(*id); continue }
                    set_doc_path(d, *id, &geom::refit(&r));
                }
            }
            out.push(*id);
        }
        return Some(out);
    }
    None
}
pub fn set_doc_path(d: &mut Doc, id: Id, b: &BezPath) {
    let inv = d.world(id).inverse();
    d.edit(id, |n| {
        n.kind = Kind::Path(bez_to_subs(&(inv * b.clone())));
        n.effects.clear();
        n.corners = Corners::default();
    });
}
/// Gomma vettoriale: sottrae `cut` (coordinate documento).
pub fn cut(d: &mut Doc, sel: &[Id], cut: &BezPath) -> Vec<Id> {
    let c = geom::to_poly(cut, false);
    let cb = path_bbox(cut);
    let mut out = vec![];
    let ids: Vec<Id> = if sel.is_empty() { d.walk_editable().iter().filter(|(n, _)| n.children().is_none()).map(|n| n.0.id).collect() } else { tops(d, sel) };
    for id in ids {
        // di una rete contano anche le linee senza colore ai lati
        let whole = match d.node(id).map(|n| &n.kind) { Some(Kind::Net(n)) => Some(d.world(id) * n.edges_path()), _ => doc_path(d, id) };
        let Some(b) = whole.filter(|b| !b.elements().is_empty() && b.bounding_box().intersect(cb).area() > 0.) else {
            out.push(id);
            continue;
        };
        if d.node(id).is_some_and(|n| n.locked || matches!(n.kind, Kind::Image(_))) || d.parent(id).is_some_and(|p| d.node(p).is_some_and(|n| n.locked)) {
            continue;
        }
        if netops::is_net(d, id) {
            if netops::erase(d, id, cut) { out.push(id) }
            continue;
        }
        let p = geom::to_poly(&b, false);
        if geom::boolean(&p, &c, Op::Intersect).is_empty() {
            out.push(id);
            continue;
        }
        let r = geom::boolean(&p, &c, Op::Difference);
        if r.is_empty() {
            d.remove(id);
            continue;
        }
        set_doc_path(d, id, &geom::refit(&r));
        out.push(id);
    }
    out
}
/// Estremità di un tracciato aperto: indice complessivo del nodo e vero se è l'inizio.
pub fn open_end(s: &[SubPath], flat: usize) -> Option<(usize, bool)> {
    let mut k = 0;
    for (i, p) in s.iter().enumerate() {
        let n = p.nodes.len();
        if flat < k + n {
            return match (p.closed, flat - k) {
                (false, 0) => Some((i, true)),
                (false, j) if j + 1 == n => Some((i, false)),
                _ => None,
            };
        }
        k += n;
    }
    None
}
pub fn reverse_sub(s: &mut SubPath) {
    s.nodes.reverse();
    s.nodes.iter_mut().for_each(|n| std::mem::swap(&mut n.hin, &mut n.hout));
}
/// Accoda `b` ad `a`; i due estremi, se coincidono, diventano un nodo solo.
fn append_sub(a: &mut SubPath, b: SubPath, tol: f64) {
    let mut it = b.nodes.into_iter();
    if let (Some(l), Some(f)) = (a.nodes.last_mut(), it.next()) {
        if (l.p - f.p).hypot() <= tol {
            l.hout = f.hout + (l.p - f.p);
            l.smooth = false;
        } else {
            a.nodes.push(f);
        }
    }
    a.nodes.extend(it);
}
/// Unisce due estremità, dello stesso tracciato (che si chiude) o di tracciati diversi.
pub fn join(d: &mut Doc, a: (Id, usize), b: (Id, usize)) -> Result<Id, &'static str> {
    const E: &str = "ui.join_needs_ends";
    let get = |d: &Doc, id| match d.node(id).map(|n| &n.kind) {
        Some(Kind::Path(s)) => Some(s.clone()),
        _ => None,
    };
    let (mut sa, sb) = (get(d, a.0).ok_or(E)?, get(d, b.0).ok_or(E)?);
    let ((ia, start_a), (ib, start_b)) = (open_end(&sa, a.1).ok_or(E)?, open_end(&sb, b.1).ok_or(E)?);
    if a == b {
        return Err(E);
    }
    let tol = path_bbox(&subs_to_bez(&sa)).size().max_side() * 1e-4 + 1e-3;
    if a.0 == b.0 && ia == ib {
        let s = &mut sa[ia];
        let n = s.nodes.len();
        if n > 2 && (s.nodes[0].p - s.nodes[n - 1].p).hypot() <= tol {
            let l = s.nodes.pop().unwrap();
            s.nodes[0].hin = l.hin;
            s.nodes[0].smooth = false;
        }
        s.closed = true;
    } else {
        // le coordinate del secondo tracciato passano in quelle del primo
        let m = d.world(a.0).inverse() * d.world(b.0);
        let mut q = sb[ib].clone();
        q.transform(m);
        if start_a {
            reverse_sub(&mut sa[ia]);
        }
        if !start_b {
            reverse_sub(&mut q);
        }
        append_sub(&mut sa[ia], q, tol);
        if a.0 == b.0 {
            sa.remove(ib);
        } else if sb.len() == 1 {
            d.remove(b.0);
        } else {
            d.edit(b.0, |n| if let Kind::Path(s) = &mut n.kind { drop(s.remove(ib)) });
        }
    }
    d.edit(a.0, |n| n.kind = Kind::Path(sa));
    Ok(a.0)
}
/// Dove stanno due nodi vicini dello stesso tracciato: sottotracciato e nodo da cui parte il lato che li unisce.
fn side_of(s: &[SubPath], a: usize, b: usize) -> Option<(usize, usize)> {
    let mut k = 0;
    for (i, p) in s.iter().enumerate() {
        let n = p.nodes.len();
        if (k..k + n).contains(&a) {
            if !(k..k + n).contains(&b) || a == b { return None }
            let (x, y) = ((a - k).min(b - k), (a - k).max(b - k));
            // i due estremi di un segmento solo non si scollegano: sparirebbe
            if p.closed && y - x == n - 1 { return Some((i, y)) }
            return (y - x == 1 && (p.closed || n > 2)).then_some((i, x));
        }
        k += n;
    }
    None
}
/// Questi due nodi sono già uniti da un lato?
pub fn linked(d: &Doc, v: &[(Id, usize)]) -> bool {
    let [(i, a), (j, b)] = *v else { return false };
    i == j && match d.node(i).map(|n| &n.kind) { Some(Kind::Net(n)) => n.joined(a, b), Some(Kind::Path(s)) => side_of(s, a, b).is_some(), _ => false }
}
/// Toglie il lato fra due nodi. Un tracciato chiuso si apre lì, uno aperto si divide; un nodo rimasto solo sparisce.
/// Restituisce i due nodi, se ci sono ancora.
pub fn unlink(d: &mut Doc, v: &[(Id, usize)]) -> Option<Vec<(Id, usize)>> {
    if !linked(d, v) { return None }
    let (id, a, b) = (v[0].0, v[0].1, v[1].1);
    let mut o = vec![];
    let mut empty = false;
    d.edit(id, |n| match &mut n.kind {
        Kind::Net(n) => {
            let at = [n.verts[a], n.verts[b]];
            n.disconnect(a, b);
            empty = n.edges.is_empty();
            o = at.iter().filter_map(|p| n.verts.iter().position(|q| q == p)).map(|k| (id, k)).collect();
        }
        Kind::Path(s) => {
            let (i, k) = side_of(s, a, b).unwrap();
            let mut p = s.remove(i);
            let l = p.nodes.len();
            p.nodes[k].hout = p.nodes[k].p;
            p.nodes[(k + 1) % l].hin = p.nodes[(k + 1) % l].p;
            let base: usize = s[..i].iter().map(|s| s.nodes.len()).sum();
            if p.closed {
                p.nodes.rotate_left((k + 1) % l);
                p.closed = false;
                s.insert(i, p);
                o = vec![(id, base), (id, base + l - 1)];
            } else {
                let tail = p.nodes.split_off(k + 1);
                let mut at = base;
                let mut i = i;
                for (first, nodes) in [(true, p.nodes), (false, tail)] {
                    let n = nodes.len();
                    if n < 2 { continue }
                    o.push((id, if first { at + n - 1 } else { at }));
                    s.insert(i, SubPath { nodes, closed: false });
                    (i, at) = (i + 1, at + n);
                }
            }
        }
        _ => {}
    });
    if empty { d.remove(id); }
    Some(o)
}
/// Sostituisce dei nodi con uno solo, nel loro baricentro: due estremità aperte, anche di tracciati diversi, o nodi vicini dello stesso tracciato.
pub fn fuse(d: &mut Doc, v: &[(Id, usize)]) -> Result<(Id, usize), &'static str> {
    const E: &str = "ui.fuse_needs";
    let subs = |d: &Doc, id| match d.node(id).map(|n| &n.kind) { Some(Kind::Path(s)) => Some(s.clone()), _ => None };
    if v.len() < 2 { return Err(E) }
    let mut pts = vec![];
    for (id, k) in v {
        let s = subs(d, *id).ok_or(E)?;
        pts.push(d.world(*id) * s.iter().flat_map(|s| &s.nodes).nth(*k).ok_or(E)?.p);
    }
    let c = (pts.iter().fold(Vec2::ZERO, |s, p| s + p.to_vec2()) / pts.len() as f64).to_point();
    let at = |d: &Doc, id: Id| subs(d, id).and_then(|s| {
        let w = d.world(id);
        s.iter().flat_map(|s| &s.nodes).enumerate().min_by(|a, b| (w * a.1.p - c).hypot().total_cmp(&(w * b.1.p - c).hypot())).map(|x| x.0)
    });
    if let [a, b] = v {
        let (sa, sb) = (subs(d, a.0).ok_or(E)?, subs(d, b.0).ok_or(E)?);
        if let (Some(x), Some(y)) = (open_end(&sa, a.1), open_end(&sb, b.1)) {
            if a.0 == b.0 && x.0 == y.0 && sa[x.0].nodes.len() < 3 { return Err(E) }
            for (id, k) in v {
                let l = d.world(*id).inverse() * c;
                d.edit(*id, |n| if let Kind::Path(s) = &mut n.kind { if let Some(n) = s.iter_mut().flat_map(|s| &mut s.nodes).nth(*k) { let m = l - n.p; n.shift(m) } });
            }
            let id = join(d, *a, *b)?;
            return Ok((id, at(d, id).unwrap_or(0)));
        }
    }
    // nodi in fila sullo stesso tracciato
    let id = v[0].0;
    if v.iter().any(|x| x.0 != id) { return Err(E) }
    let mut s = subs(d, id).ok_or(E)?;
    let mut base = 0;
    let i = s.iter().position(|p| { let hit = (base..base + p.nodes.len()).contains(&v[0].1); if !hit { base += p.nodes.len() } hit }).ok_or(E)?;
    let n = s[i].nodes.len();
    let mut pick = vec![false; n];
    for x in v { *pick.get_mut(x.1.checked_sub(base).ok_or(E)?).ok_or(E)? = true }
    let m = pick.iter().filter(|p| **p).count();
    // il primo della fila è scelto e quello prima no; su un tracciato chiuso la fila può passare per l'inizio
    let first = (0..n).find(|k| pick[*k] && if *k == 0 { !s[i].closed || !pick[n - 1] } else { !pick[*k - 1] }).ok_or(E)?;
    if m < 2 || n - m < 1 || (0..m).any(|k| !pick[(first + k) % n] || (first + k >= n && !s[i].closed)) { return Err(E) }
    let l = d.world(id).inverse() * c;
    let (a, b) = (s[i].nodes[first], s[i].nodes[(first + m - 1) % n]);
    s[i].nodes[first] = PNode { p: l, hin: a.hin + (l - a.p), hout: b.hout + (l - b.p), smooth: false };
    let mut k = 0;
    s[i].nodes.retain(|_| { k += 1; k - 1 == first || !pick[k - 1] });
    d.edit(id, |n| n.kind = Kind::Path(s));
    Ok((id, at(d, id).unwrap_or(0)))
}
/// Le due estremità più vicine fra due tracciati aperti (o quelle di uno solo).
pub fn nearest_ends(d: &Doc, sel: &[Id]) -> Option<((Id, usize), (Id, usize))> {
    let mut e: Vec<(Id, usize, usize, Point)> = vec![];
    for id in tops(d, sel) {
        if let Some(Kind::Path(s)) = d.node(id).map(|n| &n.kind) {
            let (w, mut k) = (d.world(id), 0);
            for (i, p) in s.iter().enumerate() {
                if !p.closed && p.nodes.len() > 1 {
                    e.extend([(id, k, i, w * p.nodes[0].p), (id, k + p.nodes.len() - 1, i, w * p.nodes[p.nodes.len() - 1].p)]);
                }
                k += p.nodes.len();
            }
        }
    }
    let many = e.iter().any(|x| (x.0, x.2) != (e[0].0, e[0].2));
    let mut best: Option<(f64, usize, usize)> = None;
    for i in 0..e.len() {
        for j in i + 1..e.len() {
            // con più tracciati si uniscono fra loro, non si chiudono su sé stessi
            if many && (e[i].0, e[i].2) == (e[j].0, e[j].2) {
                continue;
            }
            let x = (e[i].3 - e[j].3).hypot();
            if best.is_none_or(|b| x < b.0) {
                best = Some((x, i, j));
            }
        }
    }
    best.map(|(_, i, j)| ((e[i].0, e[i].1), (e[j].0, e[j].1)))
}
/// Secchiello: riempie l'area chiusa attorno al punto, delimitata da qualunque forma visibile.
/// `gap`: spazi fino a questa misura si considerano chiusi. Restituisce il nodo creato o ricolorato.
pub fn bucket(d: &mut Doc, p: Point, gap: f64, paint: Paint, layer: Id) -> Result<Id, &'static str> {
    struct Shape1 {
        id: Id,
        top: Id,
        path: BezPath,
        fill: bool,
        eo: bool,
        strokes: Vec<Stroke>,
    }
    fn leaves(d: &Doc, v: &[Arc<Node>], a: Affine, o: &mut Vec<Shape1>, top: Option<Id>) {
        for n in v.iter().filter(|n| n.visible) {
            let w = a * n.xf;
            let t = top.unwrap_or(n.id);
            if let Some(c) = n.children() {
                leaves(d, c, w, o, if n.is_layer() { None } else { Some(t) });
                continue;
            }
            if matches!(n.kind, Kind::Clone(_) | Kind::Graph(_) | Kind::Blend { .. }) {
                continue;
            }
            let b = match &n.kind {
                Kind::Net(net) => Some(net.edges_path()),
                _ => node_path(d, n),
            };
            let Some(b) = b.filter(|b| !b.elements().is_empty()) else { continue };
            let st = world_style(n, w);
            let img = matches!(n.kind, Kind::Image(_) | Kind::Net(_));
            let fill = img || st.iter().any(|s| s.visible && matches!(s.look, Look::Fill { .. }));
            let eo = st.iter().any(|s| matches!(s.look, Look::Fill { evenodd: true, .. }));
            let strokes: Vec<Stroke> = st.into_iter().filter(|s| s.visible).filter_map(|s| if let Look::Stroke(k) = s.look { Some(k) } else { None }).collect();
            if fill || !strokes.is_empty() {
                o.push(Shape1 { id: n.id, top: t, path: w * b, fill, eo, strokes });
            }
        }
    }
    let mut sh = vec![];
    leaves(d, &d.layers, Affine::IDENTITY, &mut sh, None);
    // una rete ha già le sue zone: il colore va lì dentro, senza forme nuove
    for s in sh.iter().rev() {
        let w = d.world(s.id);
        if let Some(Kind::Net(net)) = d.node(s.id).map(|n| &n.kind) {
            if w.determinant().abs() < 1e-12 { continue }
            let Some(k) = net.face_at(w.inverse() * p) else { continue };
            if !d.walk_editable().iter().any(|(n, _)| n.id == s.id) { break }
            let mut q = paint;
            q.transform(w.inverse());
            d.edit(s.id, |n| if let Kind::Net(net) = &mut n.kind { net.faces[k].paint = Some(q) });
            return Ok(s.id);
        }
        if s.fill && geom::poly_contains(&geom::to_poly(&s.path, s.eo), p) { break }
    }
    if sh.is_empty() {
        return Err("ui.bucket_open");
    }
    let count: usize = sh.iter().map(|s| s.path.elements().len()).sum();
    if count > 2500 {
        // disegni pesanti: contano solo le forme vicine al punto
        let reach = d.bounds().size().max_side() * 0.12;
        let near = Rect::from_center_size(p, (reach * 2., reach * 2.));
        sh.retain(|s| { let r = s.path.bounding_box(); r.contains(p) || r.overlaps(near) });
        if sh.iter().map(|s| s.path.elements().len()).sum::<usize>() > 6000 {
            return Err("ui.bucket_heavy");
        }
    }
    let mut lines: Vec<(BezPath, Option<Paint>)> = sh.iter().map(|s| (s.path.clone(), None)).collect();
    if gap > 0. {
        // ponti fra le estremità aperte e ciò che hanno vicino
        use kurbo::{ParamCurve, ParamCurveNearest};
        let mut bridges = vec![];
        for (i, s) in sh.iter().enumerate() {
            for sub in bez_to_subs(&s.path).iter().filter(|s| !s.closed) {
                let l = sub.nodes.len();
                for (e, inner) in [(sub.nodes[0].p, sub.nodes[l - 1].p), (sub.nodes[l - 1].p, sub.nodes[0].p)] {
                    let mut best: Option<(f64, Point)> = None;
                    let mut test = |q: Point| {
                        let x = (q - e).hypot();
                        if x > 1e-6 && x <= gap && best.is_none_or(|b| x < b.0) { best = Some((x, q)) }
                    };
                    test(inner);
                    for (j, o) in sh.iter().enumerate() {
                        for g in o.path.segments() {
                            if i == j && ((g.start() - e).hypot() < 1e-6 || (g.end() - e).hypot() < 1e-6) {
                                continue;
                            }
                            test(g.eval(g.nearest(e, 1e-3).t));
                        }
                    }
                    if let Some((_, q)) = best {
                        let mut b = BezPath::new();
                        // appena oltre il bersaglio, perché l'incrocio esista davvero
                        b.move_to(e);
                        b.line_to(q + (q - e) * 0.02);
                        bridges.push((b, None));
                    }
                }
            }
        }
        lines.extend(bridges);
    }
    let net = geom::build_network(&lines);
    let face = net.faces.iter().map(|f| (net.face_path(f), geom::to_poly(&net.face_path(f), true)))
        .filter(|(_, q)| geom::poly_contains(q, p))
        .min_by(|a, b| geom::poly_area(&a.1).abs().total_cmp(&geom::poly_area(&b.1).abs()));
    let Some((path, poly)) = face else { return Err("ui.bucket_open") };
    let area = geom::poly_area(&poly).abs();
    let under = sh.iter().rposition(|s| s.fill && geom::poly_contains(&geom::to_poly(&s.path, s.eo), p));
    // l'area coincide con una forma esistente: si ricolora quella
    if let Some(s) = under.map(|i| &sh[i]) {
        let own = geom::poly_area(&geom::to_poly(&s.path, s.eo)).abs();
        let editable = d.walk_editable().iter().any(|(n, _)| n.id == s.id && !matches!(n.kind, Kind::Image(_) | Kind::Net(_)));
        if (own - area).abs() < area * 2e-3 && editable {
            let (id, inv) = (s.id, d.world(s.id).inverse());
            let mut q = paint;
            q.transform(inv);
            d.edit(id, |n| if let Some(f) = n.style.iter_mut().rev().find(|s| matches!(s.look, Look::Fill { .. })) { *f.paint_mut() = q });
            return Ok(id);
        }
    }
    // i contorni che resterebbero sotto il nuovo riempimento vanno lasciati scoperti
    let mut poly = poly;
    let mut cut = false;
    if let Some(u) = under {
        for s in &sh[..=u] {
            for k in &s.strokes {
                let o = geom::to_poly(&geom::stroke_outline(&s.path, k, geom::auto_tol(&s.path)), false);
                if !geom::boolean(&poly, &o, Op::Intersect).is_empty() {
                    let left = geom::boolean(&poly, &o, Op::Difference);
                    if geom::poly_contains(&left, p) {
                        poly = left;
                        cut = true;
                    }
                }
            }
        }
    }
    let path = if cut {
        let c = geom::components(&poly).into_iter().find(|c| geom::poly_contains(c, p)).unwrap_or(poly);
        geom::refit(&c)
    } else {
        path
    };
    let mut n = Node::new(crate::i18n::tr("ui.fill"), Kind::Path(bez_to_subs(&path)), vec![AppItem { look: Look::Fill { paint, evenodd: true }, opacity: 1., visible: true, overprint: false }]);
    let id = n.id;
    match under.map(|i| sh[i].top) {
        Some(t) => {
            n.xf = d.parent_world(t).inverse();
            d.siblings(t, |v, i| v.insert(i + 1, n.into()));
        }
        None => {
            // solo linee: il colore va dietro a tutto, così i tratti restano visibili
            let l = d.layers.iter().find(|l| l.id == layer && !l.locked).or(d.layers.iter().find(|l| !l.locked)).map(|l| l.id).ok_or("ui.bucket_open")?;
            n.xf = d.world(l).inverse();
            d.edit(l, |g| if let Some(c) = g.children_mut() { c.insert(0, n.into()) });
        }
    }
    Ok(id)
}
pub fn all_to_cmyk(d: &mut Doc) {
    fn rec(n: &mut Node) {
        if let Some(f) = &mut n.fold { crate::color::make_cmyk(&mut f.back) }
        match &mut n.kind {
            Kind::Blend { a, b, .. } => [a, b].into_iter().for_each(|n| rec(Arc::make_mut(n))),
            Kind::Group { children, .. } => children.iter_mut().for_each(|n| rec(Arc::make_mut(n))),
            _ => {}
        }
    }
    d.paints_mut(&mut |p| p.colors_mut().into_iter().for_each(crate::color::make_cmyk));
    d.layers.iter_mut().for_each(|l| rec(Arc::make_mut(l)));
    d.swatches.iter_mut().for_each(crate::color::make_cmyk);
}
pub fn trace(i: &ImageData, colors: i32, detail: usize) -> Result<Node, String> {
    let mut im = image::load_from_memory(&i.bytes).map_err(|e| e.to_string())?;
    let full = im.width() as f64;
    if im.width().max(im.height()) > 1600 {
        im = im.thumbnail(1600, 1600);
    }
    let im = im.to_rgba8();
    let k = full / im.width() as f64;
    let c = vtracer::ColorImage { width: im.width() as usize, height: im.height() as usize, pixels: im.into_raw() };
    let cfg = vtracer::Config { color_precision: colors, filter_speckle: detail, ..Default::default() };
    let svg = vtracer::convert(c, cfg)?.to_string();
    let (d, _) = crate::svg_in::import(&svg)?;
    let mut n = Node::group(tr("ui.object_tracing"), d.layers[0].children().cloned().unwrap_or_default(), false);
    n.xf = Affine::scale(k);
    Ok(n)
}
/// Oggetti il cui riempimento contiene un colore, con una tolleranza in percento. Nei gradienti basta un colore.
pub fn by_color(d: &Doc, c: &Color, tol: f64, strokes: bool) -> Vec<Id> {
    let w = crate::color::to_rgba(c);
    let near = |k: &Color| k.a > 0.004 && { let r = crate::color::to_rgba(k); (0..3).all(|i| ((r[i] - w[i]).abs() as f64) * 100. <= tol + 0.25) };
    let has = |p: &Paint| p.clone().colors_mut().into_iter().any(|c| near(c));
    d.walk_editable().iter().filter(|(n, _)| match &n.kind {
        Kind::Group { .. } | Kind::Image(_) | Kind::Clone(_) => false,
        Kind::Net(net) => net.faces.iter().any(|f| f.paint.as_ref().is_some_and(has)),
        _ => n.styles().into_iter().flatten().any(|s| s.visible && s.opacity > 0. && match &s.look { Look::Fill { paint, .. } => has(paint), Look::Stroke(k) => strokes && has(&k.paint) }),
    }).map(|n| n.0.id).collect()
}
pub fn hit(d: &Doc, p: Point, tol: f64, deep: bool) -> Option<Id> {
    fn inside(d: &Doc, n: &Arc<Node>, parent: Affine, p: Point, tol: f64) -> Option<Id> {
        if !n.visible || n.locked {
            return None;
        }
        let a = parent * n.xf;
        if a.determinant().abs() < 1e-12 {
            return None;
        }
        let q = a.inverse() * p;
        let k = tol / a.determinant().abs().sqrt();
        if n.crop.is_some_and(|c| !c.contains(q)) {
            return None;
        }
        match &n.kind {
            Kind::Group { children, clip, .. } => {
                if *clip {
                    let m = children.last()?;
                    let b = node_path(d, m)?;
                    if (m.xf * b).winding(q) == 0 {
                        return None;
                    }
                    return children[..children.len() - 1].iter().rev().find_map(|c| inside(d, c, a, p, tol));
                }
                children.iter().rev().find_map(|c| inside(d, c, a, p, tol))
            }
            Kind::Blend { .. } | Kind::Clone(_) | Kind::Graph(_) | Kind::Chart(_) => scene::local_bounds(d, n).inflate(k, k).contains(q).then_some(n.id),
            Kind::Text(t) if t.on_path.is_none() => scene::local_bounds(d, n).inflate(k, k).contains(q).then_some(n.id),
            _ => {
                let b = node_path(d, n)?;
                let w = n.style.iter().filter(|s| s.visible).map(|s| match &s.look { Look::Stroke(s) => s.width, _ => 0. }).fold(0., f64::max);
                if !path_bbox(&b).inflate(w + k, w + k).contains(q) {
                    return None;
                }
                let fill = matches!(n.kind, Kind::Image(_) | Kind::Net(_)) || n.style.iter().any(|s| s.visible && matches!(s.look, Look::Fill { .. }));
                if fill && b.winding(q) != 0 {
                    return Some(n.id);
                }
                use kurbo::ParamCurveNearest;
                let near = b.segments().map(|s| s.nearest(q, 0.01).distance_sq).fold(f64::MAX, f64::min).sqrt();
                (near < w / 2. + k).then_some(n.id)
            }
        }
    }
    let id = d.layers.iter().rev().find_map(|l| inside(d, l, Affine::IDENTITY, p, tol))?;
    if deep {
        return Some(id);
    }
    // sale fino al gruppo più esterno sotto il livello
    let mut cur = id;
    while let Some(q) = d.parent(cur) {
        if d.node(q).is_none_or(|n| n.is_layer()) {
            break;
        }
        cur = q;
    }
    Some(cur)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn two() -> (Doc, Id, Id) {
        let mut d = Doc::new(100., 100.);
        let f = || vec![AppItem::fill(Paint::Solid(Color::black()))];
        let l = d.layers[0].id;
        let a = add(&mut d, l, Node::new("a", Kind::Rect { x: 0., y: 0., w: 20., h: 20., r: 0. }, f()));
        let b = add(&mut d, l, Node::new("b", Kind::Rect { x: 10., y: 10., w: 20., h: 20., r: 0. }, f()));
        (d, a, b)
    }
    #[test]
    fn split_everything() {
        let px = |d: &Doc| crate::raster::render(&scene::build(d, 1., Default::default()).cmds, d.boards[0].rect, 1., Some(Color::white()), &Default::default()).unwrap();
        let same = |a: &Doc, b: &Doc| { let (a, b) = (px(a), px(b)); a.data().iter().zip(b.data()).filter(|p| p.0.abs_diff(*p.1) > 40).count() };
        let f = |r, g, b| AppItem::fill(Paint::Solid(Color::rgb8(r, g, b)));
        for prep in 0..4 {
            let mut d = Doc::new(300., 200.);
            let l = d.layers[0].id;
            let a = add(&mut d, l, Node::new("a", Kind::Rect { x: 10., y: 20., w: 50., h: 60., r: 0. }, vec![f(200, 30, 30)]));
            let b = add(&mut d, l, Node::new("b", Kind::Ellipse { cx: 220., cy: 120., rx: 40., ry: 30., arc: None }, vec![f(30, 30, 200), AppItem::stroke(Stroke::new(Color::black(), 4.))]));
            let m = blend(&mut d, a, b, 5).unwrap();
            // spostato, ruotato e reso trasparente, con ritaglio, dentro un gruppo
            if prep == 1 { transform(&mut d, &[m], Affine::translate((20., -5.)) * Affine::rotate(0.2)); }
            if prep == 2 { d.edit(m, |n| n.crop = Some(Rect::new(30., 30., 240., 130.))); }
            let s = if prep == 3 { group(&mut d, &[m], false).unwrap() } else { m };
            let was = d.clone();
            let v = break_apart(&mut d, &[s]).unwrap();
            let v = if prep == 3 { d.node(v[0]).unwrap().children().unwrap().iter().map(|n| n.id).collect() } else { v };
            assert_eq!(v.len(), 7, "primo, cinque passaggi, ultimo");
            assert!(v.iter().all(|i| !matches!(d.node(*i).unwrap().kind, Kind::Blend { .. })) && same(&was, &d) < 60, "{prep}: {}", same(&was, &d));
            // ognuno si sposta da solo
            let k = world_bounds(&d, v[2]).unwrap();
            transform(&mut d, &[v[3]], Affine::translate((40., 0.)));
            assert_eq!(world_bounds(&d, v[2]).unwrap(), k);
            // un tracciato solo non si divide: lo si dice, e il documento non cambia
            let old = d.clone();
            assert!(break_apart(&mut d, &[v[3]]).is_err() && d == old);
        }
        // lettere: ognuna con il suo foro
        let mut d = Doc::new(300., 100.);
        let l = d.layers[0].id;
        let t = add(&mut d, l, crate::demo::text("BOA", 10., 70., 60., 700, Color::black()));
        let was = d.clone();
        assert_eq!(break_apart(&mut d, &[t]).unwrap().len(), 3);
        assert!(same(&was, &d) < 60);
        // un fiore e un anello in un tracciato solo, scritti senza chiuderli: ognuno tiene i suoi buchi
        let mut d = Doc::new(300., 100.);
        let l = d.layers[0].id;
        let b = BezPath::from_svg("M0 0H40V40H0V0M10 10V30H30V10H10M60 0H90V40H60V0").unwrap();
        let t = add(&mut d, l, Node::new("p", Kind::Path(bez_to_subs(&b)), vec![f(9, 9, 9)]));
        assert!(holed(&d, &[t]));
        let was = d.clone();
        let v = break_apart(&mut d, &[t]).unwrap();
        let subs = |d: &Doc, i: Id| if let Kind::Path(s) = &d.node(i).unwrap().kind { assert!(s.iter().all(|s| s.closed && s.nodes.len() == 4)); s.len() } else { 0 };
        assert_eq!((v.len(), subs(&d, v[0]), subs(&d, v[1]), same(&was, &d) < 60), (2, 2, 1, true));
        // rifarlo non stacca i buchi: c'è una voce apposta
        assert_eq!(break_apart(&mut d, &v[..1]), Err(tr("ui.only_holes").into()));
        assert_eq!(split_holes(&mut d, &v[..1]).unwrap().len(), 2);
        // ripetizione in cerchio: gli effetti non si applicano due volte
        let mut d = Doc::new(300., 300.);
        let l = d.layers[0].id;
        let r = add(&mut d, l, Node { effects: vec![Effect::RepeatRadial { n: 6, radius: 80. }], ..Node::new("r", Kind::Ellipse { cx: 150., cy: 150., rx: 15., ry: 15., arc: None }, vec![f(9, 9, 9)]) });
        let was = d.clone();
        assert_eq!(break_apart(&mut d, &[r]).unwrap().len(), 6);
        assert!(same(&was, &d) < 60);
    }
    #[test]
    fn same_color() {
        let mut d = Doc::new(100., 100.);
        let l = d.layers[0].id;
        let mut r = |st: Style| add(&mut d, l, Node::new("r", Kind::Rect { x: 0., y: 0., w: 9., h: 9., r: 0. }, st));
        let f = |a, b, c| AppItem::fill(Paint::Solid(Color::rgb8(a, b, c)));
        let (a, b, c) = (r(vec![f(200, 40, 40)]), r(vec![f(205, 44, 38)]), r(vec![f(40, 40, 200)]));
        let g = r(vec![AppItem::fill(Paint::Grad { kind: GradKind::Linear, stops: vec![Stop { t: 0., color: Color::white() }, Stop { t: 1., color: Color::rgb8(200, 40, 40) }], p0: Point::ZERO, p1: Point::new(9., 0.), ratio: 1., spread: Spread::Pad, focus: Vec2::ZERO })]);
        let s = r(vec![AppItem::stroke(Stroke::new(Color::rgb8(200, 40, 40), 2.))]);
        let hidden = r(vec![AppItem { visible: false, ..f(200, 40, 40) }]);
        let k = Color::rgb8(200, 40, 40);
        assert_eq!(by_color(&d, &k, 0., false), [a, g]);
        assert_eq!(by_color(&d, &k, 3., false), [a, b, g]);
        assert_eq!(by_color(&d, &k, 0., true), [a, g, s]);
        assert_eq!(by_color(&d, &k, 100., false), [a, b, c, g]);
        // dentro un gruppo sì, bloccato no
        let q = group(&mut d, &[a, b], false).unwrap();
        assert_eq!(by_color(&d, &k, 0., false).len(), 2);
        d.edit(q, |n| n.locked = true);
        assert!(by_color(&d, &k, 0., false) == [g] && !by_color(&d, &k, 100., true).contains(&hidden));
    }
    #[test]
    fn divide_trim_morph() {
        let make = || {
            let mut d = Doc::new(200., 200.);
            let l = d.layers[0].id;
            let r = |x: f64, c| Node::new("r", Kind::Rect { x, y: 0., w: 100., h: 100., r: 0. }, vec![AppItem::fill(Paint::Solid(c))]);
            let a = add(&mut d, l, r(0., Color::black()));
            let b = add(&mut d, l, r(60., Color::white()));
            (d, vec![a, b])
        };
        let area = |d: &Doc, v: &[Id]| v.iter().map(|i| doc_path(d, *i).unwrap().area().abs().round() as i64).collect::<Vec<_>>();
        let (mut d, s) = make();
        let v = divide(&mut d, &s).unwrap();
        let mut a = area(&d, &v); a.sort();
        assert_eq!(a, [4000, 6000, 6000]);
        let (mut d, s) = make();
        let v = trim(&mut d, &s).unwrap();
        assert_eq!(area(&d, &v), [6000, 10000]);
        let (mut d, s) = make();
        let v = subtract_below(&mut d, &s).unwrap();
        assert_eq!((area(&d, &v), doc_path(&d, v[0]).unwrap().bounding_box().x0.round()), (vec![6000], 100.));
        let (mut d, s) = make();
        let v = halfway(&mut d, &s, 0.5).unwrap();
        assert!((doc_path(&d, v[0]).unwrap().bounding_box().x0 - 30.).abs() < 1.);
        // un gruppo vale come i suoi elementi
        let (mut d, s) = make();
        let g = group(&mut d, &s, false).unwrap();
        let u = boolean(&mut d, &[g], Op::Union).unwrap();
        assert_eq!(area(&d, &[u]), [16000]);
    }
    #[test]
    fn group_and_bool() {
        let (mut d, a, b) = two();
        let g = group(&mut d, &[a, b], false).unwrap();
        assert_eq!(world_bounds(&d, g).unwrap(), Rect::new(0., 0., 30., 30.));
        assert_eq!(hit(&d, Point::new(5., 5.), 1., false), Some(g));
        assert_eq!(hit(&d, Point::new(5., 5.), 1., true), Some(a));
        ungroup(&mut d, &[g]);
        let u = boolean(&mut d, &[a, b], Op::Union).unwrap();
        assert_eq!(d.layers[0].children().unwrap().len(), 1);
        assert_eq!(world_bounds(&d, u).unwrap(), Rect::new(0., 0., 30., 30.));
    }
    #[test]
    fn builder_and_knife() {
        let (mut d, a, b) = two();
        let r = shape_build(&mut d, &[a, b], &[Point::new(15., 15.)], false).unwrap();
        assert_eq!(r.len(), 3);
        let (mut d, a, _) = two();
        assert_eq!(crate::knife::slice(&mut d, &[a], Point::new(-5., 9.95), Point::new(40., 9.95)).unwrap().len(), 2);
    }
    fn open_line(d: &mut Doc, p: &[(f64, f64)]) -> Id {
        let l = d.layers[0].id;
        add(d, l, Node::new("l", Kind::Path(vec![SubPath { nodes: p.iter().map(|p| PNode::corner((*p).into())).collect(), closed: false }]), vec![AppItem::stroke(Stroke::new(Color::black(), 1.))]))
    }
    #[test]
    fn everything_above_in_one_go() {
        let sq = |x: f64, y: f64, s: f64| Node::new("q", Kind::Rect { x, y, w: s, h: s, r: 0. }, vec![AppItem::fill(Paint::Solid(Color::rgb(0., 0., 1.)))]);
        let area = |d: &Doc, i| geom::poly_area(&geom::to_poly(&doc_path(d, i).unwrap(), false)).abs();
        let make = || {
            let mut d = Doc::new(200., 200.);
            let l = d.layers[0].id;
            let under = add(&mut d, l, sq(0., 0., 100.));
            let base = add(&mut d, l, Node::new("b", Kind::Rect { x: 0., y: 0., w: 100., h: 100., r: 0. }, vec![AppItem::fill(Paint::Solid(Color::rgb(1., 0., 0.)))]));
            let hole = add(&mut d, l, sq(10., 10., 20.));
            let side = add(&mut d, l, sq(90., 40., 20.));
            // tocca solo `side`, e poi uno lontano da tutto
            let chain = add(&mut d, l, sq(105., 45., 10.));
            let far = add(&mut d, l, sq(150., 150., 10.));
            (d, under, base, hole, side, chain, far)
        };
        let (mut d, under, base, hole, side, chain, far) = make();
        let red = d.node(base).unwrap().style.clone();
        assert_eq!(with_above(&mut d, base, Op::Difference), Ok(base));
        assert!((area(&d, base) - (10000. - 400. - 200.)).abs() < 1.);
        let there = |d: &Doc, i: Id| d.node(i).is_some();
        assert!(!there(&d, hole) && !there(&d, side) && there(&d, chain) && there(&d, far) && there(&d, under));
        assert_eq!(d.node(base).unwrap().style, red);
        let (mut d, under, base, hole, side, chain, far) = make();
        with_above(&mut d, base, Op::Union).unwrap();
        assert!((area(&d, base) - (10000. + 200. + 50.)).abs() < 1., "{}", area(&d, base));
        assert!(!there(&d, hole) && !there(&d, side) && !there(&d, chain) && there(&d, far) && there(&d, under));
        // bloccati e nascosti non si toccano; senza niente sopra lo si dice
        let (mut d, _, base, hole, side, chain, far) = make();
        for i in [hole, side, chain] { d.edit(i, |n| n.locked = true); }
        assert_eq!(with_above(&mut d, base, Op::Difference), Err(tr("ui.above_nothing").into()));
        assert_eq!(with_above(&mut d, far, Op::Union), Err(tr("ui.above_nothing").into()));
        // un tratto fora per quanto è largo, e un gruppo vale intero; un livello più in alto conta
        let mut d = Doc::new(200., 200.);
        let l = d.layers[0].id;
        let base = add(&mut d, l, sq(0., 0., 100.));
        let up = Node::group("su", vec![], true);
        let u = up.id;
        d.layers.push(up.into());
        let mut line = Node::new("l", Kind::Path(vec![SubPath { nodes: vec![PNode::corner(Point::new(-10., 50.)), PNode::corner(Point::new(110., 50.))], closed: false }]), vec![AppItem::stroke(Stroke::new(Color::black(), 10.))]);
        line.name = "tratto".into();
        let g = add(&mut d, u, Node::group("g", vec![line.into(), sq(10., 10., 20.).into()], false));
        with_above(&mut d, base, Op::Difference).unwrap();
        assert!((area(&d, base) - (10000. - 1000. - 400.)).abs() < 1., "{}", area(&d, base));
        assert!(!there(&d, g));
    }
    #[test]
    fn a_roof_that_barely_overlaps_stays() {
        let fill = || vec![AppItem::fill(Paint::Solid(Color::rgb(0., 0., 1.)))];
        // quanto scende il tetto, e la scala di tutto il disegno
        let run = |dy: f64, k: f64, op: Op| {
            let mut d = Doc::new(2000., 2000.);
            let l = d.layers[0].id;
            let r = |x: f64, y: f64, w: f64, h: f64| Node::new("r", Kind::Rect { x: x * k, y: y * k, w: w * k, h: h * k, r: 0. }, vec![AppItem::fill(Paint::Solid(Color::rgb(1., 0., 0.)))]);
            let base = add(&mut d, l, r(520., 300., 490., 700.));
            let win = add(&mut d, l, r(560., 420., 50., 60.));
            let t = SubPath { nodes: [(520., 300. + dy), (765., 130. + dy), (1010., 300. + dy)].iter().map(|p| PNode::corner(Point::new(p.0 * k, p.1 * k))).collect(), closed: true };
            let roof = add(&mut d, l, Node::new("tetto", Kind::Path(vec![t]), fill()));
            with_above(&mut d, base, op).unwrap();
            assert!(d.node(win).is_none());
            (d.node(roof).is_some(), geom::poly_area(&geom::to_poly(&doc_path(&d, base).unwrap(), false)).abs() / (k * k))
        };
        let plain = 490. * 700. - 3000.;
        for k in [0.1, 1., 3.] {
            for dy in [-0.5, 0., 0.01, 0.5, 1.] {
                let (roof, a) = run(dy, k, Op::Difference);
                assert!(roof && (a - plain).abs() < 1., "scala {k}, tetto giù di {dy}: resta {roof}, area {a}");
            }
            // sovrapposto davvero: buca
            for dy in [5., 40.] { assert!(!run(dy, k, Op::Difference).0, "scala {k}, {dy}") }
            for dy in [0., 0.5, 5.] { assert!(!run(dy, k, Op::Union).0, "unione, scala {k}, {dy}") }
        }
    }
    #[test]
    fn thin_cuts_made_on_purpose_do_punch() {
        // base 1000x100; ogni caso: gli oggetti sopra e l'area che deve sparire
        let q = |x: f64, y: f64, w: f64, h: f64| (x, y, w, h);
        let cases: [(&str, Vec<(f64, f64, f64, f64)>, f64); 6] = [
            ("filetto tutto dentro", vec![q(100., 50., 800., 1.)], 800.),
            ("filetto sottilissimo", vec![q(100., 50., 800., 0.1)], 80.),
            ("filetto da parte a parte", vec![q(-20., 50., 1040., 1.)], 1000.),
            ("filetto verticale che sporge", vec![q(500., -50., 1., 200.)], 100.),
            ("quadratino", vec![q(500., 50., 1., 1.)], 1.),
            ("logo a righe", (0..9).map(|i| q(-5., 10. + i as f64 * 10., 1010., 1.)).collect(), 9000.),
        ];
        for k in [0.1, 1., 3.] {
            for (name, top, gone) in &cases {
                let mut d = Doc::new(4000., 1000.);
                let l = d.layers[0].id;
                let r = |c: &(f64, f64, f64, f64)| Node::new("r", Kind::Rect { x: c.0 * k, y: c.1 * k, w: c.2 * k, h: c.3 * k, r: 0. }, vec![AppItem::fill(Paint::Solid(Color::rgb(1., 0., 0.)))]);
                let base = add(&mut d, l, r(&q(0., 0., 1000., 100.)));
                let v: Vec<Id> = top.iter().map(|c| add(&mut d, l, r(c))).collect();
                with_above(&mut d, base, Op::Difference).unwrap();
                let a = geom::poly_area(&geom::to_poly(&doc_path(&d, base).unwrap(), false)).abs() / (k * k);
                assert!(v.iter().all(|i| d.node(*i).is_none()), "{name}, scala {k}: non ha bucato");
                assert!((100000. - a - gone).abs() < gone * 0.02 + 0.05, "{name}, scala {k}: tolti {} invece di {gone}", 100000. - a);
            }
        }
    }
    #[test]
    fn fuses() {
        let mut d = Doc::new(100., 100.);
        let a = open_line(&mut d, &[(0., 0.), (10., 0.), (20., 0.), (30., 0.)]);
        let b = open_line(&mut d, &[(30., 10.), (60., 10.)]);
        // due tracciati: un punto a metà strada
        assert_eq!(fuse(&mut d, &[(a, 3), (b, 0)]), Ok((a, 3)));
        assert!(d.node(b).is_none());
        let p = |d: &Doc, id: Id| constraints::points(d.node(id).unwrap());
        assert_eq!((p(&d, a).len(), p(&d, a)[3]), (5, Point::new(30., 5.)));
        // nodi in fila
        assert_eq!(fuse(&mut d, &[(a, 2), (a, 1)]), Ok((a, 1)));
        assert_eq!((p(&d, a).len(), p(&d, a)[1]), (4, Point::new(15., 0.)));
        // non in fila, o uno solo
        assert!(fuse(&mut d, &[(a, 0), (a, 2)]).is_err() && fuse(&mut d, &[(a, 0)]).is_err());
        // su un tracciato chiuso la fila passa per l'inizio
        d.edit(a, |n| if let Kind::Path(s) = &mut n.kind { s[0].closed = true });
        fuse(&mut d, &[(a, 3), (a, 0)]).unwrap();
        assert_eq!((p(&d, a).len(), p(&d, a).contains(&Point::new(30., 5.))), (3, true));
    }
    #[test]
    fn joins() {
        let mut d = Doc::new(200., 200.);
        let a = open_line(&mut d, &[(0., 0.), (50., 0.)]);
        let b = open_line(&mut d, &[(100., 50.), (50.0, 0.)]);
        d.edit(b, |n| { n.xf = Affine::translate((10., 0.)); if let Kind::Path(s) = &mut n.kind { s[0].transform(Affine::translate((-10., 0.))) } });
        let (x, y) = nearest_ends(&d, &[a, b]).unwrap();
        assert_eq!(join(&mut d, x, y), Ok(a));
        let Kind::Path(s) = d.node(a).unwrap().kind.clone() else { panic!() };
        // estremi coincidenti: un nodo solo, e l'altro oggetto sparisce
        assert_eq!((s.len(), s[0].nodes.len(), d.node(b).is_none()), (1, 3, true));
        assert!((s[0].nodes[2].p - Point::new(100., 50.)).hypot() < 1e-6);
        let (x, y) = nearest_ends(&d, &[a]).unwrap();
        join(&mut d, x, y).unwrap();
        assert!(matches!(&d.node(a).unwrap().kind, Kind::Path(s) if s[0].closed && s[0].nodes.len() == 3));
        assert!(join(&mut d, (a, 0), (a, 1)).is_err(), "un tracciato chiuso non ha estremità");
    }
    #[test]
    fn bucket_fills() {
        let red = || Paint::Solid(Color::rgb(1., 0., 0.));
        let mut d = Doc::new(200., 200.);
        let l = d.layers[0].id;
        // tre linee che si incrociano: un triangolo
        open_line(&mut d, &[(0., 100.), (200., 100.)]);
        open_line(&mut d, &[(20., 120.), (110., 0.)]);
        let c = open_line(&mut d, &[(90., 0.), (180., 120.)]);
        let id = bucket(&mut d, Point::new(100., 60.), 0., red(), l).unwrap();
        let r = world_bounds(&d, id).unwrap();
        assert!((r.y1 - 100.).abs() < 0.1 && r.y0 > 12. && r.y0 < 15., "{r:?}");
        assert_eq!(d.layers[0].children().unwrap()[0].id, id, "deve stare dietro alle linee");
        assert_eq!(bucket(&mut d, Point::new(100., 150.), 0., red(), l), Err("ui.bucket_open"));
        // con un varco serve la tolleranza
        d.remove(id);
        d.edit(c, |n| if let Kind::Path(s) = &mut n.kind { s[0].nodes[1].p = Point::new(160., 93.); s[0].nodes[1].hin = s[0].nodes[1].p; s[0].nodes[1].hout = s[0].nodes[1].p });
        assert!(bucket(&mut d, Point::new(100., 60.), 0., red(), l).is_err());
        assert!(bucket(&mut d, Point::new(100., 60.), 10., red(), l).is_ok());
    }
    #[test]
    fn bucket_colors_one_region_of_a_network() {
        let (mut d, a, b) = two();
        let l = d.layers[0].id;
        let n = network(&mut d, &[a, b]).unwrap();
        let count = d.walk().len();
        let blue = Paint::Solid(Color::rgb(0., 0., 1.));
        assert_eq!(bucket(&mut d, Point::new(15., 15.), 0., blue.clone(), l), Ok(n));
        assert_eq!(d.walk().len(), count);
        let Kind::Net(net) = &d.node(n).unwrap().kind else { panic!() };
        assert_eq!((net.faces.len(), net.faces.iter().filter(|f| f.paint.as_ref() == Some(&blue)).count()), (3, 1));
    }
    #[test]
    fn bucket_recolors_and_keeps_strokes() {
        let (mut d, a, b) = two();
        let l = d.layers[0].id;
        let blue = Paint::Solid(Color::rgb(0., 0., 1.));
        // sovrapposizione: nuova forma di 10x10 sopra a entrambe
        let o = bucket(&mut d, Point::new(15., 15.), 0., blue.clone(), l).unwrap();
        assert!(o != a && o != b && (world_bounds(&d, o).unwrap().area() - 100.).abs() < 0.5);
        let mut e = Doc::new(100., 100.);
        let l = e.layers[0].id;
        let s = add(&mut e, l, Node::new("s", Kind::Rect { x: 10., y: 10., w: 30., h: 30., r: 0. }, vec![AppItem::fill(Paint::Solid(Color::white())), AppItem::stroke(Stroke::new(Color::black(), 4.))]));
        assert_eq!(bucket(&mut e, Point::new(20., 20.), 0., blue.clone(), l), Ok(s));
        assert_eq!(*e.node(s).unwrap().style[0].paint(), blue);
        open_line(&mut e, &[(0., 25.), (60., 25.)]);
        let h = bucket(&mut e, Point::new(20., 18.), 0., blue, l).unwrap();
        let r = world_bounds(&e, h).unwrap();
        assert!((r.x0 - 12.).abs() < 0.1 && (r.y0 - 12.).abs() < 0.1, "non deve coprire il contorno: {r:?}");
    }
    #[test]
    fn arcs() {
        let k = |mode| Node::new("", Kind::Ellipse { cx: 0., cy: 0., rx: 10., ry: 10., arc: Some(EArc { a0: 0., a1: 90., mode }) }, vec![]);
        let ar = |n: &Node| geom::poly_area(&geom::to_poly(&n.base_path().unwrap(), false)).abs();
        assert!((ar(&k(ArcMode::Pie)) - std::f64::consts::PI * 25.).abs() < 0.1);
        assert!((ar(&k(ArcMode::Chord)) - (std::f64::consts::PI * 25. - 50.)).abs() < 0.1);
        let r = path_bbox(&k(ArcMode::Open).base_path().unwrap());
        assert!(r.x0.abs() < 0.01 && (r.y1 - 10.).abs() < 0.01, "in senso orario verso il basso: {r:?}");
        assert!(serde_json::from_str::<Kind>(r#"{"Ellipse":{"cx":0,"cy":0,"rx":1,"ry":1}}"#).is_ok(), "i file vecchi si devono aprire");
    }
    #[test]
    fn autolayout() {
        let (mut d, a, b) = two();
        let g = group(&mut d, &[a, b], false).unwrap();
        d.edit(g, |n| if let Kind::Group { layout, .. } = &mut n.kind { *layout = Some(AutoLayout { vertical: false, gap: 5., pad: 0., align: 0 }) });
        settle(&mut d, &[]);
        assert_eq!(world_bounds(&d, b).unwrap(), Rect::new(25., 0., 45., 20.));
    }
    #[test]
    fn optical() {
        let mut d = Doc::new(100., 100.);
        let l = d.layers[0].id;
        let t = SubPath { nodes: [(0., 0.), (30., 15.), (0., 30.)].iter().map(|p| PNode::corner((*p).into())).collect(), closed: true };
        let a = add(&mut d, l, Node::new("play", Kind::Path(vec![t]), vec![AppItem::fill(Paint::Solid(Color::black()))]));
        let c = crate::raster::optical_center(&d, a).unwrap();
        assert!(c.x > 9. && c.x < 13. && (c.y - 15.).abs() < 0.3, "{c:?}");
    }
    /// Ricalco: due forme piene su fondo bianco devono tornare vettoriali, con colore e posizione giusti.
    #[test]
    fn trace_bitmap() {
        let src = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="120"><rect width="200" height="120" fill="#fff"/><circle cx="50" cy="60" r="35" fill="#d62828"/><rect x="110" y="25" width="70" height="70" fill="#1d3557"/></svg>"##;
        let (d, _) = crate::svg_in::import(src).unwrap();
        let sc = scene::build(&d, 1., Default::default());
        let png = crate::raster::render(&sc.cmds, d.bounds(), 2., None, &sc.proof).unwrap().encode_png().unwrap();
        let n = crate::svg_in::image_node(png).unwrap();
        let Kind::Image(i) = &n.kind else { panic!() };
        let mut o = Doc::new(400., 240.);
        let l = o.layers[0].id;
        add(&mut o, l, trace(i, 6, 4).unwrap());
        assert!(o.walk().iter().filter(|n| matches!(n.0.kind, Kind::Path(_))).count() >= 2);
        let sc = scene::build(&o, 1., Default::default());
        let p = crate::raster::render(&sc.cmds, o.bounds(), 1., Some(Color::white()), &sc.proof).unwrap();
        p.save_png(std::env::temp_dir().join("vezeria_ricalco.png")).unwrap();
        let near = |x, y, c: [u8; 3]| { let q = p.pixel(x, y).unwrap(); [q.red(), q.green(), q.blue()].iter().zip(c).all(|(a, b)| a.abs_diff(b) < 24) };
        assert!(near(100, 120, [0xd6, 0x28, 0x28]) && near(290, 120, [0x1d, 0x35, 0x57]) && near(195, 20, [255, 255, 255]));
    }
    #[test]
    fn sheet_drives_shape() {
        let (mut d, a, _) = two();
        d.sheet.cells.insert("A1".into(), "40".into());
        d.sheet.binds.push(crate::sheet::Bind { node: a, prop: crate::sheet::Prop::W, expr: "A1*2".into() });
        assert!(settle(&mut d, &[]).is_empty());
        assert!((world_bounds(&d, a).unwrap().width() - 80.).abs() < 1e-6);
    }
}
#[cfg(test)]
mod stress {
    use super::*;
    /// Sequenze casuali di operazioni sulla tavola dimostrativa: nessun blocco, id unici, disegno valutabile.
    #[test]
    fn random_operations() {
        for seed in 0..12u32 {
            let mut d = crate::demo::doc();
            let mut k = seed * 1000;
            let mut rnd = |n: usize| { k += 1; (geom::hash01(k, 77) * n as f64) as usize % n.max(1) };
            for _ in 0..25 {
                let all: Vec<Id> = d.walk().iter().filter(|n| !n.0.is_layer() && !n.0.locked).map(|n| n.0.id).collect();
                if all.len() < 4 { break }
                let s: Vec<Id> = (0..1 + rnd(3)).map(|_| all[rnd(all.len())]).collect();
                let p = Point::new(rnd(1200) as f64, rnd(860) as f64);
                match rnd(22) {
                    0 => drop(group(&mut d, &s, false)),
                    1 => drop(group(&mut d, &s, true)),
                    2 => drop(ungroup(&mut d, &s)),
                    3 => order(&mut d, &s, rnd(4) as u8),
                    4 => drop(duplicate(&mut d, &s, Vec2::new(9., 9.))),
                    5 => drop(boolean(&mut d, &s, [Op::Union, Op::Difference, Op::Intersect, Op::Xor][rnd(4)])),
                    6 => to_path(&mut d, &s),
                    7 => drop(expand(&mut d, &s[..1])),
                    8 => drop(combine(&mut d, &s)),
                    9 => drop(break_apart(&mut d, &s)),
                    10 => if s.len() > 1 { drop(blend(&mut d, s[0], s[1], 3)) },
                    11 => align(&mut d, &s, [Al::L, Al::CX, Al::B][rnd(3)], None, true),
                    12 => distribute(&mut d, &s, rnd(2) == 0),
                    13 => drop(shape_build(&mut d, &s, &[p, p + Vec2::new(40., 9.)], rnd(2) == 0)),
                    14 => { cut(&mut d, &s, &kurbo::Circle::new(p, 60.).to_path(0.1)); let s: Vec<Id> = s.iter().copied().filter(|i| d.node(*i).is_some()).collect(); let u = Vec2::new(700., 400.); let _ = crate::knife::slice(&mut d, &s, p - u, p + u); }
                    15 => { crate::persp::toggle(&mut d, &s); if rnd(2) == 0 { crate::persp::turn(&mut d, &s, crate::persp::Side::Floor) } }
                    16 => transform(&mut d, &s, Affine::rotate_about(0.4, p) * Affine::scale_non_uniform(-1., 0.7)),
                    17 => delete(&mut d, &s[..1]),
                    18 => { let e = crate::panels::effects_menu(); let e = e[rnd(e.len())].clone(); d.edit(s[0], |n| n.effects.push(e)); }
                    19 => { d.edit(s[0], |n| { n.extrude = Some(Extrude { depth: 20., rx: 20., ry: 30., rz: 0., persp: 500. }); n.mode = BlendMode::Overlay }); }
                    20 => { d.edit(s[0], |n| { n.crop = Some(Rect::new(0., 0., 300., 300.)); n.blur = 2. }); }
                    _ => if s.len() < 3 { drop(network(&mut d, &s[..1])) },
                }
                settle(&mut d, &s);
                let mut ids: Vec<Id> = d.walk().iter().map(|n| n.0.id).collect();
                let n = ids.len();
                ids.sort();
                ids.dedup();
                assert_eq!(n, ids.len(), "id duplicati, seme {seed}");
                hit(&d, p, 2., false);
            }
            let s = crate::svg_out::export(&d, Some(&Default::default()), None);
            assert!(crate::svg_out::restore(&s).unwrap().unwrap().doc == d);
            crate::svg_in::import(&s).unwrap();
            let sc = scene::build(&d, 1., Default::default());
            crate::pdf::export(&d, &sc, crate::pdf::Opts { cmyk: true, marks: true, bleed: 5. });
            crate::raster::render(&sc.cmds, d.bounds(), 0.3, None, &sc.proof).unwrap();
        }
    }
    #[test]
    fn objects_follow_the_line() {
        let fill = || vec![AppItem::fill(Paint::Solid(Color::black()))];
        let edge = || vec![AppItem::stroke(Stroke::new(Color::black(), 2.))];
        let bx = |x: f64| Node::new("b", Kind::Rect { x, y: 0., w: 20., h: 10., r: 0. }, fill());
        let path = |s: &str, st| Node::new("l", Kind::Path(bez_to_subs(&BezPath::from_svg(s).unwrap())), st);
        let make = |v: Vec<Node>| { let mut d = Doc::new(400., 400.); let l = d.layers[0].id; let ids: Vec<Id> = v.iter().map(|n| n.id).collect(); for n in v { add(&mut d, l, n); } (d, ids) };
        let mid = |d: &Doc, i: Id| world_bounds(d, i).unwrap().center();
        // linea disegnata da destra a sinistra, oggetti in disordine: l'ordine da sinistra resta
        let (mut d, s) = make(vec![bx(200.), bx(0.), bx(90.), path("M300 200L0 200", edge())]);
        assert_eq!(guide_line(&d, &s), Some(s[3]));
        along_line(&mut d, &s, true).unwrap();
        for (i, x) in [(0, 300.), (1, 0.), (2, 150.)] { assert!((mid(&d, s[i]) - Point::new(x, 200.)).hypot() < 0.01, "{i} {:?}", mid(&d, s[i])) }
        let before = d.clone();
        along_line(&mut d, &s, false).unwrap();
        for i in &s { assert!((mid(&d, *i) - mid(&before, *i)).hypot() < 0.01) }
        // tutti oltre l'estremo della linea
        let (mut d, s) = make(vec![bx(500.), bx(400.), path("M0 0L100 0", edge())]);
        along_line(&mut d, &s, false).unwrap();
        assert!(mid(&d, s[1]).x < 1. && mid(&d, s[0]).x > 99.);
        // cerchio senza riempimento: distanze uguali, si parte dall'alto, inclinati come il contorno
        let ring = Node::new("c", Kind::Ellipse { cx: 200., cy: 200., rx: 100., ry: 100., arc: None }, edge());
        let (mut d, s) = make(vec![bx(0.), bx(1.), bx(2.), bx(3.), ring]);
        assert_eq!(guide_line(&d, &s), Some(s[4]));
        along_line(&mut d, &s, true).unwrap();
        let mut at: Vec<(i32, i32)> = s[..4].iter().map(|i| { let c = mid(&d, *i); (c.x.round() as i32, c.y.round() as i32) }).collect();
        at.sort();
        assert_eq!(at, [(100, 200), (200, 100), (200, 300), (300, 200)]);
        let side = s[..4].iter().find(|i| mid(&d, **i).x > 299.).unwrap();
        assert!(world_bounds(&d, *side).unwrap().height() > 19.);
        // due linee, o nessuna: non si può scegliere
        let (d, s) = make(vec![bx(0.), path("M0 0L9 9", edge()), path("M0 9L9 0", edge())]);
        assert!(guide_line(&d, &s).is_none());
        let (mut d, s) = make(vec![bx(0.), bx(50.)]);
        assert!(along_line(&mut d, &s, false).is_err());
    }
    #[test]
    fn convert_enters_groups() {
        let r = |x: f64| Node::new("r", Kind::Rect { x, y: 0., w: 20., h: 10., r: 0. }, vec![AppItem::fill(Paint::Solid(Color::black()))]);
        let mut d = Doc::new(400., 400.);
        let l = d.layers[0].id;
        let (a, b) = (r(0.), r(50.));
        let (ia, ib) = (a.id, b.id);
        add(&mut d, l, a);
        add(&mut d, l, b);
        let g = group(&mut d, &[ia, ib], false).unwrap();
        assert_eq!(to_paths(&mut d, &[g]), [ia, ib]);
        assert!([ia, ib].iter().all(|i| matches!(d.node(*i).unwrap().kind, Kind::Path(_))));
        // rifarlo non cambia nulla
        let again = d.clone();
        assert_eq!(to_paths(&mut d, &[g]), [ia, ib]);
        assert!(d == again);
    }
    #[test]
    fn ellipse_becomes_four_nodes() {
        let mut d = Doc::new(400., 400.);
        let l = d.layers[0].id;
        let e = Node::new("e", Kind::Ellipse { cx: 100., cy: 80., rx: 60., ry: 30., arc: None }, vec![]);
        let id = e.id;
        add(&mut d, l, e);
        to_path(&mut d, &[id]);
        let Kind::Path(s) = &d.node(id).unwrap().kind else { panic!() };
        assert_eq!(s[0].nodes.len(), 4);
        assert_eq!(s[0].nodes[0].p, Point::new(100., 50.));
        // resta la stessa ellisse, entro tre decimillesimi del raggio
        for g in subs_to_bez(s).segments() { for k in 0..=20 {
            let p = kurbo::ParamCurve::eval(&g, k as f64 / 20.);
            assert!((((p.x - 100.) / 60.).hypot((p.y - 80.) / 30.) - 1.).abs() < 3e-4);
        } }
    }
    #[test]
    fn unlinking_opens_and_splits() {
        let make = |p: &[(f64, f64)], closed: bool| { let mut d = Doc::new(100., 100.); let l = d.layers[0].id; let id = add(&mut d, l, Node::new("a", Kind::Path(vec![SubPath { nodes: p.iter().map(|p| PNode::corner((*p).into())).collect(), closed }]), vec![])); (d, id) };
        let subs = |d: &Doc, i| if let Kind::Path(s) = &d.node(i).unwrap().kind { s.iter().map(|s| (s.nodes.len(), s.closed)).collect::<Vec<_>>() } else { panic!() };
        let sq = [(0., 0.), (10., 0.), (10., 10.), (0., 10.)];
        // chiuso: si apre in quel lato, e ricollegando torna com'era
        for (a, b) in [(1, 2), (2, 1), (3, 0), (0, 1)] {
            let (mut d, id) = make(&sq, true);
            assert!(linked(&d, &[(id, a), (id, b)]));
            let v = unlink(&mut d, &[(id, a), (id, b)]).unwrap();
            assert_eq!(subs(&d, id), [(4, false)]);
            assert!(!linked(&d, &v));
            join(&mut d, v[0], v[1]).unwrap();
            assert_eq!(subs(&d, id), [(4, true)]);
            assert!((doc_path(&d, id).unwrap().area().abs() - 100.).abs() < 1e-6);
        }
        let (d, id) = make(&sq, true);
        assert!(!linked(&d, &[(id, 0), (id, 2)]) && !linked(&d, &[(id, 0)]));
        // aperto: si divide, e un nodo rimasto solo sparisce
        let (mut d, id) = make(&sq, false);
        assert!(!linked(&d, &[(id, 0), (id, 3)]));
        let v = unlink(&mut d, &[(id, 1), (id, 2)]).unwrap();
        assert_eq!((subs(&d, id), v.clone()), (vec![(2, false), (2, false)], vec![(id, 1), (id, 2)]));
        join(&mut d, v[0], v[1]).unwrap();
        assert_eq!(subs(&d, id), [(4, false)]);
        unlink(&mut d, &[(id, 0), (id, 1)]).unwrap();
        assert_eq!(subs(&d, id), [(3, false)]);
        // un segmento solo non si scollega: si può ancora chiudere
        let (d, id) = make(&sq[..2], false);
        assert!(!linked(&d, &[(id, 0), (id, 1)]));
    }
    #[test]
    fn between_two_shapes_the_left_one_comes_first() {
        let sq = |x: f64, y: f64, w: f64| Node::new("q", Kind::Rect { x, y, w, h: w, r: 0. }, vec![AppItem::fill(Paint::Solid(Color::black()))]);
        // qualunque sia l'ordine dei livelli
        for (p, q) in [((0., 0.), (100., 5.)), ((100., 5.), (0., 0.)), ((0., 0.), (5., 100.)), ((5., 100.), (0., 0.))] {
            let size = |p: (f64, f64)| if p == (0., 0.) { 10. } else { 30. };
            let at = |t: f64| {
                let mut d = Doc::new(200., 200.);
                let l = d.layers[0].id;
                let s = [add(&mut d, l, sq(p.0, p.1, size(p))), add(&mut d, l, sq(q.0, q.1, size(q)))];
                let v = halfway(&mut d, &s, t).unwrap();
                assert_eq!(d.walk_editable().iter().filter(|n| n.0.children().is_none()).count(), 1);
                let r = world_bounds(&d, v[0]).unwrap();
                // a metà strada, qualunque cosa dica il cursore
                let half = |a: f64, b: f64| (a + size(p) / 2. + b + size(q) / 2.) / 2.;
                assert!((r.center() - Point::new(half(p.0, q.0), half(p.1, q.1))).hypot() < 1e-6);
                r.width()
            };
            for (t, w) in [(0., 10.), (0.25, 15.), (0.5, 20.), (1., 30.)] { assert!((at(t) - w).abs() < 0.01, "{p:?} {q:?} {t}: {}", at(t)) }
        }
    }
    #[test]
    fn only_real_crossings() {
        // gli anelli della demo, con lo sfondo in un livello bloccato
        let mut d = crate::demo::doc();
        let rings: Vec<(Id, Point)> = d.layers[1].children().unwrap().iter().filter(|n| matches!(n.kind, Kind::Ellipse { .. }) && n.style.len() == 2 && n.style.iter().all(|s| matches!(s.look, Look::Stroke(_)))).map(|n| (n.id, world_bounds(&d, n.id).unwrap().center())).collect();
        assert_eq!(rings.len(), 3);
        let low = rings[1].1 + Vec2::new(0., 50.);
        assert!(crossing(&d, low).is_none());
        let w = d.weaves[0].clone();
        let at = d.world(w.upper) * w.at;
        assert_eq!(crossing(&d, at), Some((w.upper, w.lower)));
        // sbloccato, lo sfondo sta sotto l'anello ma non lo incrocia
        let l = d.layers[0].id;
        d.edit(l, |n| n.locked = false);
        assert!(crossing(&d, low).is_none());
        assert_eq!(crossing(&d, at), Some((w.upper, w.lower)));
    }
}
