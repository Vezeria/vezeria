//! Passaggio graduale fra due oggetti: contorni e riempimenti vengono portati allo stesso numero di nodi,
//! aggiungendo quelli mancanti, poi ogni nodo cambia posizione e colore.
use crate::geom::{self, Edge};
use crate::model::*;
use crate::netmorph::{self, Hole, NetMorph};
use kurbo::{Affine, BezPath, CubicBez, Line, ParamCurve, ParamCurveArclen, PathEl, PathSeg, Point, Rect, Shape, Vec2};

// ---------- Contorni ----------
/// Due tracciati con gli stessi tratti, uno per uno.
enum Part {
    Curves(Vec<(PathSeg, PathSeg)>, bool),
    /// tracciati enormi o di natura diversa: punti a distanza uguale
    Points(BezPath, BezPath),
}
pub struct Morph(Way);
enum Way {
    Flat(Vec<Part>),
    /// sagome piene, ognuna coi suoi buchi; vero se alcune finiscono una sull'altra e vanno fuse
    Solid(Vec<(Part, Vec<Hole>)>, bool),
    /// un numero diverso di pezzi: una massa che si divide o si riunisce
    Split(Box<netmorph::Split>),
}
/// Sagome di un tracciato chiuso: contorno e buchi, tutti nello stesso verso. `None`: ci sono parti aperte.
fn solids(b: &BezPath, evenodd: bool) -> Option<Vec<(Vec<PathSeg>, Vec<Vec<PathSeg>>)>> {
    let s = subs(b);
    if s.iter().any(|s| !s.1) || s.is_empty() || s.len() > 200 { return None }
    let s: Vec<Vec<PathSeg>> = s.into_iter().map(|(v, _)| if path(&v, true).area() < 0. { v.iter().rev().map(|s| s.reverse()).collect() } else { v }).collect();
    let all: BezPath = b.clone();
    let p: Vec<BezPath> = s.iter().map(|v| path(v, true)).collect();
    let r: Vec<Rect> = p.iter().map(|p| p.bounding_box()).collect();
    let area: Vec<f64> = p.iter().map(|p| p.area()).collect();
    // un buco è vuoto appena dentro il suo contorno
    let hole: Vec<bool> = s.iter().enumerate().map(|(i, v)| {
        if s.len() == 1 { return false }
        let l = v.iter().max_by(|a, b| a.arclen(1e-2).total_cmp(&b.arclen(1e-2))).unwrap();
        let d = l.eval(0.51) - l.eval(0.49);
        let q = l.eval(0.5) + Vec2::new(-d.y, d.x) / d.hypot().max(1e-12) * (r[i].width().max(r[i].height()) * 1e-4);
        let w = all.winding(q);
        if evenodd { w % 2 == 0 } else { w == 0 }
    }).collect();
    let mut o: Vec<(usize, Vec<PathSeg>, Vec<Vec<PathSeg>>)> = (0..s.len()).filter(|i| !hole[*i]).map(|i| (i, s[i].clone(), vec![])).collect();
    for i in (0..s.len()).filter(|i| hole[*i]) {
        let q = s[i][0].eval(0.5);
        let Some(k) = (0..o.len()).filter(|k| area[o[*k].0] > area[i] && p[o[*k].0].winding(q) != 0).min_by(|x, y| area[o[*x].0].total_cmp(&area[o[*y].0])) else { return None };
        o[k].2.push(s[i].clone());
    }
    Some(o.into_iter().map(|o| (o.1, o.2)).collect())
}
/// Apre un contorno chiuso in un suo nodo, col verso che lo avvicina di più a `to`.
fn cut_like(v: &[PathSeg], to: &[PathSeg]) -> Vec<PathSeg> {
    let mut v = v.to_vec();
    let gap = Line::new(v.last().unwrap().end(), v[0].start());
    if (gap.p0 - gap.p1).hypot() > 1e-9 { v.push(PathSeg::Line(gap)) }
    let line = |v: &[PathSeg]| -> Vec<Vec2> {
        let s = Side::new(v, false);
        let r = path(v, false).bounding_box();
        let k = 2. / r.width().hypot(r.height()).max(1e-9);
        (0..=32).map(|i| (s.e.at(s.e.param(i as f64 / 32. * s.total)).0 - r.center()) * k).collect()
    };
    let goal = line(to);
    let back: Vec<PathSeg> = v.iter().rev().map(|s| s.reverse()).collect();
    let step = (v.len() / 100).max(1);
    [v, back].iter().flat_map(|w| (0..w.len()).step_by(step).map(|i| [&w[i..], &w[..i]].concat()))
        .map(|w| (line(&w).iter().zip(&goal).map(|(a, b)| (*a - *b).hypot2()).sum::<f64>(), w)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1
}
fn part(x: &[PathSeg], y: &[PathSeg], closed: bool) -> Part {
    if x.len().max(y.len()) > 400 { return Part::Points(path(x, closed), path(y, closed)) }
    Part::Curves(pair(x, y, closed), closed)
}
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
    pub fn new(a: &BezPath, b: &BezPath) -> Morph { Morph::filled(a, b, false, false) }
    /// Senza contorno da disegnare un tracciato aperto è uguale a uno chiuso, e si trasforma molto meglio.
    fn shut(b: &BezPath) -> BezPath { subs(b).iter().flat_map(|(v, _)| path(v, true).elements().to_vec()).collect() }
    /// Come `new`, sapendo quale regola riempie i due tracciati: da lì dipende cosa è un buco.
    pub fn filled(a: &BezPath, b: &BezPath, ea: bool, eb: bool) -> Morph {
        let (sa, sb) = (subs(a), subs(b));
        if sa.is_empty() || sb.is_empty() { return Morph(Way::Flat(vec![Part::Points(a.clone(), b.clone())])) }
        if let (Some(x), Some(y)) = (solids(a, ea), solids(b, eb)) {
            if x.len() != y.len() { return Morph(Way::Split(Box::new(netmorph::Split::new(&x, &y)))) }
            let place = |v: &[(Vec<PathSeg>, Vec<Vec<PathSeg>>)], r: Rect| v.iter().map(|i| { let q = path(&i.0, true).bounding_box(); (Vec2::new((q.center().x - r.x0) / r.width().max(1e-9), (q.center().y - r.y0) / r.height().max(1e-9)), (q.area() / r.area().max(1e-9)).sqrt()) }).collect::<Vec<_>>();
            let (pa, pb) = (place(&x, a.bounding_box()), place(&y, b.bounding_box()));
            let v = netmorph::assign(x.len(), y.len(), |i, j| (pa[i].0 - pb[j].0).hypot2() + (pa[i].1 - pb[j].1).powi(2) * 0.5);
            let mut many = v.len() > x.len().min(y.len());
            return Morph(Way::Solid(v.into_iter().map(|(i, j)| {
                let p = part(&x[i].0, &y[j].0, true);
                if x[i].1.is_empty() && y[j].1.is_empty() { return (p, vec![]) }
                let rim = if let Part::Curves(v, _) = &p { v.clone() } else { vec![(PathSeg::Line(Line::new(x[i].0[0].start(), x[i].0[0].end())), PathSeg::Line(Line::new(y[j].0[0].start(), y[j].0[0].end())))] };
                let (h, m) = netmorph::holes(&x[i].1, &y[j].1, &rim);
                many |= m;
                (p, h)
            }).collect(), many));
        }
        Morph(Way::Flat((0..sa.len().max(sb.len())).map(|i| {
            let (x, y) = (&sa[i.min(sa.len() - 1)], &sb[i.min(sb.len() - 1)]);
            // uno aperto e uno chiuso: quello chiuso si taglia nel nodo che lo fa somigliare di più all'altro
            if x.1 != y.1 {
                let (p, q) = if x.1 { (cut_like(&x.0, &y.0), y.0.clone()) } else { (x.0.clone(), cut_like(&y.0, &x.0)) };
                return part(&p, &q, false);
            }
            part(&x.0, &y.0, x.1)
        }).collect()))
    }
    pub fn at(&self, t: f64) -> BezPath {
        let mut o = BezPath::new();
        match &self.0 {
            Way::Split(s) => return s.at(t),
            Way::Flat(v) => for p in v { o.extend(p.at(t).elements().iter().copied()) },
            Way::Solid(v, many) => {
                let v: Vec<(BezPath, Vec<BezPath>)> = v.iter().map(|(p, h)| (p.at(t), h.iter().filter_map(|h| h.at(t)).collect())).collect();
                if *many {
                    if let Some(b) = netmorph::fused(&v) { return b }
                }
                for (p, h) in v {
                    let up = p.area() >= 0.;
                    o.extend(p.elements().iter().copied());
                    // i buchi girano al contrario: restano vuoti con tutte e due le regole di riempimento
                    for h in h { o.extend((if (h.area() >= 0.) == up { h.reverse_subpaths() } else { h }).elements().iter().copied()) }
                }
            }
        }
        o
    }
}
impl Part {
    fn at(&self, t: f64) -> BezPath {
        let mut o = BezPath::new();
        match self {
            Part::Points(a, b) => return geom::morph(a, b, t),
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
/// Sagoma di un oggetto che può fare da estremo; di un grafo, tutto quello che produce.
pub fn outline(doc: &Doc, n: &Node) -> Option<BezPath> {
    let g = match &n.kind {
        Kind::Graph(g) => g,
        // una rete di sole linee non ha zone colorate: la sua sagoma sono i bordi
        Kind::Net(net) if net.faces.iter().all(|f| f.paint.is_none()) => return Some(net.edges_path()),
        Kind::Group { children, .. } => {
            let b: BezPath = children.iter().filter(|c| c.visible).filter_map(|c| Some(c.xf * outline(doc, c)?)).flat_map(|b| b.elements().to_vec()).collect();
            return (!b.elements().is_empty()).then_some(b);
        }
        _ => return crate::scene::node_path(doc, n),
    };
    let b: BezPath = g.eval(&|id| crate::scene::obj_items(doc, id)).iter().flat_map(|i| i.path.elements().iter().copied()).collect();
    (!b.elements().is_empty()).then_some(b)
}
/// Un gruppo non ha una sagoma sola: per la metamorfosi diventa una rete a bordi condivisi, con una zona per colore.
/// Gli altri oggetti restano come sono. `None`: dentro c'è qualcosa che non ha un contorno, come un'immagine, o troppe forme.
pub fn whole(doc: &Doc, n: &Node) -> Option<Node> {
    let Kind::Group { children, clip, .. } = &n.kind else { return Some(n.clone()) };
    fn fine(v: &[std::sync::Arc<Node>]) -> bool { v.iter().filter(|c| c.visible).all(|c| match &c.kind { Kind::Group { children, clip, .. } => !clip && fine(children), _ => crate::scene::repeatable(c) }) }
    if *clip || !fine(children) { return None }
    let mut shown = children.iter().filter(|c| c.visible);
    // un gruppo con un oggetto solo è quell'oggetto
    if let (Some(c), None) = (shown.next(), shown.next()) {
        let mut c = whole(doc, c)?;
        (c.xf, c.opacity) = (n.xf * c.xf, c.opacity * n.opacity);
        return Some(c);
    }
    let v = crate::scene::looks(doc, &Node { xf: Affine::IDENTITY, ..n.clone() }, Affine::IDENTITY);
    if v.is_empty() || v.iter().map(|i| i.path.elements().len()).sum::<usize>() > 12_000 { return None }
    let empty = vec![];
    let seen = |i: &crate::nodes::Item| i.style.as_ref().unwrap_or(&empty).iter().filter(|s| s.visible && s.opacity > 0.).cloned().collect::<Style>();
    let look: Vec<Style> = v.iter().map(seen).collect();
    let fills = |s: &Style| s.iter().filter(|s| matches!(s.look, Look::Fill { .. })).cloned().collect::<Style>();
    let lines = |s: &Style| s.iter().filter(|s| matches!(s.look, Look::Stroke(_))).cloned().collect::<Style>();
    let solid = |s: &AppItem| { let mut p = s.paint().clone(); if s.opacity < 1. { p.colors_mut().into_iter().for_each(|c| c.a *= s.opacity) } p };
    // con lo stesso contorno dappertutto le linee restano linee; altrimenti ognuna diventa una zona del suo colore
    let same = look.iter().all(|s| lines(s) == lines(&look[0])) && lines(&look[0]).iter().all(|s| matches!(&s.look, Look::Stroke(k) if k.plain()));
    let bare = lines(&look[0]).is_empty();
    let open = v.iter().any(|i| bez_to_subs(&i.path).iter().any(|s| !s.closed));
    let boxes: Vec<Rect> = v.iter().map(|i| path_bbox(&i.path)).collect();
    // due forme dello stesso colore una sull'altra: in una rete la linea che le separa sparirebbe
    let hides = || (0..v.len()).any(|i| (0..i).any(|j| fills(&look[i]).last().map(solid) == fills(&look[j]).last().map(solid) && boxes[i].intersect(boxes[j]).area() > 0.));
    let keep = same && (bare || !open && !hides());
    let mut l = vec![];
    for (i, s) in v.iter().zip(&look) {
        let f = fills(s);
        for a in &f { l.push(netmorph::layer(&i.path, matches!(a.look, Look::Fill { evenodd: true, .. }), Some(solid(a)))) }
        if keep { if f.is_empty() { l.push(netmorph::layer(&i.path, true, None)) } continue }
        for a in lines(s) { if let Look::Stroke(k) = &a.look { l.push(netmorph::layer(&geom::stroke_outline(&i.path, k, 0.05), false, Some(solid(&a)))) } }
    }
    let net = netmorph::joined(l)?;
    if net.edges.is_empty() || net.edges.len() > 3000 { return None }
    let mut o = Node::new(&n.name, Kind::Net(net), if keep { lines(&look[0]) } else { vec![] });
    o.xf = n.xf;
    Some(o)
}
/// Tutto ciò che serve per ricavare ogni passaggio fra due oggetti. `xf` di `a` e `b` porta a coordinate comuni.
pub struct Between { m: Morph, /** se uno dei due è una rete, anche i passaggi lo sono */ net: Option<NetMorph>, /** il contorno è di una forma sola: non passa fra le zone dell'altra */ rim: bool, round: Option<(f64, f64, Which)>, sa: Style, sb: Style, ra: Rect, rb: Rect }
impl Between {
    pub fn new(doc: &Doc, a: &Node, b: &Node) -> Option<Between> {
        let group = |n: &Node| matches!(n.kind, Kind::Group { .. });
        if group(a) || group(b) { return Between::new(doc, &whole(doc, a)?, &whole(doc, b)?) }
        let (pa, pb) = (a.xf * outline(doc, a)?, b.xf * outline(doc, b)?);
        let (ra, rb) = (path_bbox(&pa), path_bbox(&pb));
        let (sa, sb) = (crate::ops::world_style(a, a.xf), crate::ops::world_style(b, b.xf));
        let mut round = None;
        let bare = [&sa, &sb].iter().all(|s| !s.iter().any(|s| s.visible && matches!(s.look, Look::Stroke(_))));
        let (pa, pb) = if bare { (Morph::shut(&pa), Morph::shut(&pb)) } else { (pa, pb) };
        let mut m = None;
        let net = [a, b].iter().any(|n| matches!(n.kind, Kind::Net(_) | Kind::Graph(_))).then(|| {
            let twins = [a, b].iter().all(|n| matches!(n.kind, Kind::Net(_)));
            let mut m = NetMorph::new(netmorph::as_net(doc, a, &pa, &sa)?, netmorph::as_net(doc, b, &pb, &sb)?, twins)?;
            if !twins { m.melt(matches!(b.kind, Kind::Net(_) | Kind::Graph(_)), ra, rb) }
            Some(m)
        }).flatten();
        let lined = |s: &Style| s.iter().any(|s| s.visible && matches!(s.look, Look::Stroke(_)));
        let parted = |n: &Node, s: &Style| !lined(s) && matches!(&n.kind, Kind::Net(n) if n.faces.len() > 1);
        let single = |n: &Node, s: &Style| lined(s) && !matches!(n.kind, Kind::Net(_) | Kind::Graph(_));
        let rim = single(a, &sa) && parted(b, &sb) || single(b, &sb) && parted(a, &sa);
        // senza riempimento un anello è comunque un anello
        let eo = |s: &Style| s.iter().rev().find_map(|s| if let (true, Look::Fill { evenodd, .. }) = (s.visible, &s.look) { Some(*evenodd) } else { None }).unwrap_or(true);
        let (ea, eb) = (eo(&sa), eo(&sb));
        if let (Some((x, p)), Some((y, q))) = (sharp(a), sharp(b)) {
            if (p.r > 0. || q.r > 0.) && (p.which == q.which || p.r == 0. || q.r == 0.) {
                let k = Morph::filled(&x, &y, ea, eb);
                // una massa che si divide non ha più quegli spigoli da arrotondare: si parte dalle forme già arrotondate
                if !matches!(k.0, Way::Split(_)) {
                    round = Some((p.r, q.r, if p.r > 0. { p.which } else { q.which }));
                    m = Some(k);
                }
            }
        }
        Some(Between { m: m.unwrap_or_else(|| Morph::filled(&pa, &pb, ea, eb)), net, rim, round, sa, sb, ra, rb })
    }
    /// L'oggetto a metà strada: un tracciato, o una rete se si parte da una rete o ci si arriva.
    pub fn node(&self, t: f64) -> Node {
        let mut v = self.nodes(t);
        if v.len() == 1 { v.pop().unwrap() } else { Node::group(crate::i18n::tr("ui.network"), v.into_iter().map(Into::into).collect(), false) }
    }
    /// Come `node`, con gli strati separati quando ce ne sono due.
    pub fn nodes(&self, t: f64) -> Vec<Node> {
        let shape = |b: &BezPath, s: Style| vec![Node::new(crate::i18n::tr("ui.path"), Kind::Path(bez_to_subs(b)), s)];
        if let Some(net) = &self.net {
            let mut s = style(&self.sa, &self.sb, t, self.ra, self.rb);
            s.retain(|s| matches!(s.look, Look::Stroke(_)));
            // confini sciolti: resta una forma sola, a meno che non ci siano linee da disegnarci sopra
            if let (true, Some((b, p))) = (s.is_empty(), net.melted(t)) { return shape(&b, vec![AppItem::fill(p)]) }
            if let Some(v) = net.split(t, self.ra, self.rb) {
                let edge = (!s.is_empty()).then(|| (v[0].0.clone(), s));
                return v.into_iter().map(|(b, p)| (b, p.map(AppItem::fill).into_iter().collect())).chain(edge).filter(|x| !x.1.is_empty()).flat_map(|(b, s)| shape(&b, s)).collect();
            }
            let rim = if self.rim && !s.is_empty() { net.rim(t) } else { None };
            if let (Some(r), Some((n, top))) = (&rim, rim.as_ref().and_then(|_| net.at(t, self.ra, self.rb, false))) {
                let one = |n: Network| Node::new(crate::i18n::tr("ui.network"), Kind::Net(n), vec![]);
                return [Some(one(n)), top.map(one)].into_iter().flatten().chain(shape(r, s)).collect();
            }
            if let Some((n, top)) = net.at(t, self.ra, self.rb, !s.is_empty()) {
                let one = |n: Network, s: Style| Node::new(crate::i18n::tr("ui.network"), Kind::Net(n), s);
                return match top { None => vec![one(n, s)], Some(o) => vec![one(n, vec![]), one(o, s)] };
            }
        }
        let (b, s) = self.at(t);
        shape(&b, s)
    }
    #[cfg(test)]
    pub fn net_dots(&self, back: bool) -> Paint { self.net.as_ref().unwrap().dots(back) }
    fn at(&self, t: f64) -> (BezPath, Style) {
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
const SKIP: f64 = 0.2;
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
pub fn pair(a: &[PathSeg], b: &[PathSeg], closed: bool) -> Vec<(PathSeg, PathSeg)> {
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
pub fn sample(p: &Paint, q: Point, size: f64) -> Color {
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
pub fn fit(from: Rect, to: Rect) -> Affine {
    let k = |a: f64, b: f64| if a > 1e-9 { (b / a).max(1e-6) } else { 1. };
    Affine::translate(to.center().to_vec2()) * Affine::scale_non_uniform(k(from.width(), to.width()), k(from.height(), to.height())) * Affine::translate(-from.center().to_vec2())
}
pub fn size(r: Rect) -> f64 { r.width().max(r.height()).max(1e-6) }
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
/// Gradienti di natura diversa, che non hanno un gradiente a metà strada.
pub fn apart(a: &Paint, b: &Paint) -> bool {
    use std::mem::discriminant as d;
    match (a, b) {
        (Paint::Solid(_) | Paint::Pattern { .. }, _) | (_, Paint::Solid(_) | Paint::Pattern { .. }) => false,
        (Paint::Grad { kind: x, .. }, Paint::Grad { kind: y, .. }) => x != y && (*x == GradKind::Conic || *y == GradKind::Conic),
        _ => d(a) != d(b),
    }
}
/// Si danno il cambio: il secondo compare sopra il primo. Trasparenti, il primo intanto se ne va.
pub fn relay(a: &Paint, b: &Paint, t: f64, ra: Rect, rb: Rect) -> (Paint, Paint) {
    let num = |a: f64, b: f64| a + (b - a) * t;
    let mid = Rect::new(num(ra.x0, rb.x0), num(ra.y0, rb.y0), num(ra.x1, rb.x1), num(ra.y1, rb.y1));
    let full = |p: &Paint| { let mut p = p.clone(); p.colors_mut().iter().all(|c| c.a > 0.999) };
    let put = |p: &Paint, r: Rect, k: f64| { let mut p = p.clone(); p.transform(fit(r, mid)); p.colors_mut().into_iter().for_each(|c| c.a *= k as f32); p };
    (put(a, ra, if full(b) && full(a) { 1. } else { 1. - t }), put(b, rb, t))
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
    let zip = |a: &[AppItem], b: &[AppItem]| (0..a.len().max(b.len())).flat_map(|i| {
        let o = one(a.get(i), b.get(i));
        let (Some(p), Some(q)) = (a.get(i), b.get(i)) else { return vec![o] };
        if !apart(p.paint(), q.paint()) { return vec![o] }
        let v = relay(p.paint(), q.paint(), t, ra, rb);
        [v.0, v.1].into_iter().map(|p| { let mut o = o.clone(); *o.paint_mut() = p; o }).collect()
    }).collect::<Vec<_>>();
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
