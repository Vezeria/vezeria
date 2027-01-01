//! Aggiusta forme: un clic toglie a una figura le piccole imprecisioni. Ogni correzione si accende o si spegne da sola.
//! Si lavora nelle coordinate del documento, così conta ciò che si vede anche se la figura è ruotata o dentro un gruppo.
use crate::app::*;
use crate::flush::{self, Move};
use crate::i18n::{set_setting, setting, tr, trf};
use crate::model::*;
use crate::ops;
use kurbo::{Affine, BezPath, CubicBez, ParamCurve, ParamCurveArclen, ParamCurveDeriv, Point, Rect, Shape, Vec2};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Cosa correggere, e fino a che punto una cosa è "quasi" giusta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opts {
    pub nodes: bool,
    pub shapes: bool,
    pub axes: bool,
    pub parallel: bool,
    pub context: bool,
    /// ricostruisce il disegno con linee, archi e simmetrie
    pub standard: bool,
    /// scarto dalla figura regolare, in percentuale del raggio
    pub off: f64,
    /// gradi
    pub angle: f64,
    /// distanza dai bordi delle altre figure, in unità del documento
    pub dist: f64,
}
impl Default for Opts { fn default() -> Self { Opts { nodes: true, shapes: true, axes: true, parallel: true, context: true, standard: false, off: 6., angle: 3., dist: 2. } } }
impl Opts {
    fn write(&self) -> String { format!("{} {} {} {} {} {} {} {} {}", self.nodes as u8, self.shapes as u8, self.axes as u8, self.parallel as u8, self.context as u8, self.off, self.angle, self.dist, self.standard as u8) }
    fn read(s: &str) -> Option<Opts> {
        let v: Vec<f64> = s.split(' ').filter_map(|v| v.parse().ok()).filter(|v: &f64| v.is_finite()).collect();
        let on = |i: usize| v[i] != 0.;
        (v.len() == 8 || v.len() == 9).then(|| Opts { nodes: on(0), shapes: on(1), axes: on(2), parallel: on(3), context: on(4), standard: v.len() > 8 && on(8), off: v[5].clamp(0.5, 20.), angle: v[6].clamp(0.1, 15.), dist: v[7].clamp(0.01, 100.) })
    }
}
/// Cosa è cambiato.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// nodi tolti, dov'erano
    pub nodes: Vec<Point>,
    /// nome della figura regolare in cui si è trasformata
    pub shapes: Vec<&'static str>,
    pub axes: usize,
    pub parallel: usize,
    pub points: Vec<Move>,
    /// contorni ricostruiti, assi di simmetria e rotazioni trovate
    pub standard: (usize, usize, usize),
}
impl Report {
    pub fn is_empty(&self) -> bool { self.nodes.is_empty() && self.shapes.is_empty() && self.axes + self.parallel + self.standard.0 == 0 && self.points.is_empty() }
    pub fn text(&self) -> String {
        let n = |k: &str, n: usize| (n > 0).then(|| trf(k, &[n.to_string()]));
        // «esagono regolare, cerchio × 5»
        let mut k: Vec<(&str, usize)> = vec![];
        for s in &self.shapes { match k.iter_mut().find(|k| k.0 == *s) { Some(k) => k.1 += 1, None => k.push((s, 1)) } }
        let shapes = k.iter().map(|(s, n)| if *n > 1 { format!("{} × {n}", tr(s)) } else { tr(s).to_string() }).collect::<Vec<_>>().join(", ");
        let std = (self.standard.0 > 0).then(|| tr("ui.tidy_standard_done").to_string());
        [std, n("ui.tidy_mirror_n", self.standard.1), n("ui.tidy_turns_n", if self.standard.2 > 1 { self.standard.2 } else { 0 }), (!shapes.is_empty()).then_some(shapes), n("ui.tidy_nodes_n", self.nodes.len()), n("ui.tidy_axes_n", self.axes), n("ui.tidy_parallel_n", self.parallel), n("ui.tidy_context_n", self.points.len())]
            .into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
    }
}
const SAME: f64 = 1e-9;

// ---------- Nodi superflui ----------
/// Quanto può cambiare il disegno togliendo un nodo, in parti della grandezza della figura: meno di quanto si veda.
const UNSEEN: f64 = 3e-4;
fn dir(v: Vec2) -> Option<Vec2> { (v.hypot() > SAME).then(|| v.normalize()) }
fn is_line(c: &CubicBez) -> bool { flush::straight(&kurbo::PathSeg::Cubic(*c)).is_some() }
/// Massima distanza dei punti dalla curva.
fn away(c: &CubicBez, p: &[Point]) -> f64 {
    const N: usize = 48;
    let q: Vec<Point> = (0..=N).map(|i| c.eval(i as f64 / N as f64)).collect();
    p.iter().map(|p| q.windows(2).map(|w| to_segment(*p, w[0], w[1])).fold(f64::MAX, f64::min)).fold(0., f64::max)
}
fn to_segment(p: Point, a: Point, b: Point) -> f64 {
    let u = b - a;
    let t = if u.hypot2() > 0. { (u.dot(p - a) / u.hypot2()).clamp(0., 1.) } else { 0. };
    (p - (a + u * t)).hypot()
}
/// Un solo arco al posto di due, con le stesse direzioni agli estremi. `p`: i punti del disegno di partenza da rispettare.
fn one_arc(a: &CubicBez, b: &CubicBez, p: &[Point]) -> Option<(f64, CubicBez)> {
    let (s, e) = (a.p0, b.p3);
    if (e - s).hypot() < SAME && is_line(a) && is_line(b) { return None }
    let mut best: Option<(f64, CubicBez)> = None;
    let mut offer = |c: CubicBez| { let d = away(&c, p); if d.is_finite() && best.is_none_or(|b| d < b.0) { best = Some((d, c)) } };
    if is_line(a) && is_line(b) {
        // due lati: uno solo, se il nodo ci sta sopra e non è una punta che torna indietro
        if (a.p3 - s).dot(e - s) > 0. && (e - a.p3).dot(e - s) > 0. { offer(CubicBez::new(s, s, e, e)) }
        return best;
    }
    // se il nodo era stato aggiunto a una curva intera, la si ritrova esatta
    let (l, r) = ((a.p3 - a.p2).hypot(), (b.p1 - b.p0).hypot());
    if l > SAME && r > SAME { let k = l / (l + r); offer(CubicBez::new(s, s + (a.p1 - s) / k, e + (b.p2 - e) / (1. - k), e)) }
    // altrimenti si cercano le due maniglie migliori
    let first = |v: [Vec2; 3]| v.into_iter().find_map(dir);
    let (t0, t1) = (first([a.p1 - s, a.p2 - s, a.p3 - s])?, first([b.p2 - e, b.p1 - e, b.p0 - e])?);
    let mut u = vec![0.; p.len()];
    for i in 1..p.len() { u[i] = u[i - 1] + (p[i] - p[i - 1]).hypot() }
    let len = u[p.len() - 1];
    if len < SAME { return best }
    u.iter_mut().for_each(|v| *v /= len);
    for _ in 0..12 {
        let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0., 0., 0., 0., 0.);
        for (q, t) in p.iter().zip(&u) {
            let k = 1. - t;
            let (a0, a1) = (t0 * (3. * k * k * t), t1 * (3. * k * t * t));
            let r = *q - s.lerp(e, t * t * (3. - 2. * t));
            c00 += a0.dot(a0); c01 += a0.dot(a1); c11 += a1.dot(a1); x0 += a0.dot(r); x1 += a1.dot(r);
        }
        let det = c00 * c11 - c01 * c01;
        if det.abs() < 1e-14 * c00 * c11 { break }
        let (h, k) = ((x0 * c11 - x1 * c01) / det, (c00 * x1 - c01 * x0) / det);
        if !(h > len * 1e-4 && k > len * 1e-4 && h < len * 2. && k < len * 2.) { break }
        let c = CubicBez::new(s, s + t0 * h, e + t1 * k, e);
        offer(c);
        let (d1, d2) = (c.deriv(), c.deriv().deriv());
        for (q, t) in p.iter().zip(u.iter_mut()) {
            let (g, g1, g2) = (c.eval(*t) - *q, d1.eval(*t).to_vec2(), d2.eval(*t).to_vec2());
            let den = g1.dot(g1) + g.dot(g2);
            if den.abs() > 1e-12 { *t = (*t - g.dot(g1) / den).clamp(0., 1.) }
        }
    }
    best
}
/// Toglie un nodo alla volta, sempre quello che si nota meno, finché il disegno resta quello di partenza.
fn prune(s: &mut SubPath, size: f64) -> Vec<Point> {
    let mut gone = vec![];
    let err = size * UNSEEN;
    let segs = |s: &SubPath| if s.closed { s.nodes.len() } else { s.nodes.len().saturating_sub(1) };
    if s.nodes.len() < 3 || s.nodes.len() > 6000 { return gone }
    // nodi uno sopra l'altro
    let mut i = 0;
    while i < segs(s) && s.nodes.len() > 2 {
        let j = (i + 1) % s.nodes.len();
        let (a, b) = (s.nodes[i], s.nodes[j]);
        let near = |p: Point| (p - a.p).hypot() < size * 1e-7;
        if near(b.p) && near(a.hout) && near(b.hin) {
            s.nodes[i] = PNode { hout: b.hout, smooth: false, ..a };
            s.nodes.remove(j);
            gone.push(b.p);
        } else { i += 1 }
    }
    let mut arcs: Vec<CubicBez> = (0..segs(s)).map(|i| crate::geom::seg(s, i)).collect();
    // il confronto è sempre con il disegno di partenza: gli errori non si sommano
    let mut seen: Vec<Vec<Point>> = arcs.iter().map(|c| if is_line(c) { vec![c.p0, c.p3] } else { (0..=12).map(|i| c.eval(i as f64 / 12.)).collect() }).collect();
    let closed = s.closed;
    // costo di togliere il nodo fra l'arco i-1 e l'arco i
    let cost = |arcs: &[CubicBez], seen: &[Vec<Point>], i: usize| -> Option<(f64, CubicBez, Vec<Point>)> {
        let h = if i == 0 { if !closed { return None } arcs.len() - 1 } else { i - 1 };
        let p: Vec<Point> = seen[h].iter().chain(&seen[i][1..]).copied().collect();
        let (d, c) = one_arc(&arcs[h], &arcs[i], &p)?;
        let l: f64 = p.windows(2).map(|w| (w[1] - w[0]).hypot()).sum();
        (d <= err && (c.arclen(l * 1e-3 + SAME) - l).abs() < l * 0.03 + err).then_some((d, c, p))
    };
    let mut c: Vec<_> = (0..arcs.len()).map(|i| cost(&arcs, &seen, i)).collect();
    loop {
        let all_lines = arcs.iter().all(is_line);
        if closed && arcs.len() <= if all_lines { 3 } else { 2 } || arcs.len() < 2 { break }
        let mut k: Option<usize> = None;
        for i in 0..c.len() { if let Some(v) = &c[i] { if k.is_none_or(|k| v.0 < c[k].as_ref().unwrap().0 - err * 0.02) { k = Some(i) } } }
        let Some(k) = k else { break };
        let (_, arc, p) = c[k].take().unwrap();
        let h = if k == 0 { arcs.len() - 1 } else { k - 1 };
        gone.push(s.nodes[k].p);
        (arcs[h], seen[h]) = (arc, p);
        for n in [k] { arcs.remove(n); seen.remove(n); s.nodes.remove(n); c.remove(n); }
        let h = if h > k { h - 1 } else { h };
        let n = s.nodes.len();
        let e = (h + 1) % n;
        s.nodes[h].hout = arc.p1;
        s.nodes[e].hin = arc.p2;
        c[h] = cost(&arcs, &seen, h);
        if e < c.len() { c[e] = cost(&arcs, &seen, e) }
    }
    gone
}

// ---------- Figure regolari ----------
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ideal {
    /// centro, semiassi, inclinazione
    Ellipse(Point, f64, f64, f64),
    /// centro, lati, inclinazione, raggio degli angoli
    Rect(Point, f64, f64, f64, f64),
    /// centro, raggio, lati, direzione di un vertice
    Poly(Point, f64, u32, f64),
    Line(Point, Point),
}
impl Ideal {
    fn name(&self) -> &'static str {
        match self {
            Ideal::Ellipse(_, a, b, _) => if a == b { "ui.tidy_circle" } else { "ui.tidy_ellipse" },
            Ideal::Rect(_, _, _, _, r) if *r > 0. => "ui.tidy_round",
            Ideal::Rect(_, w, h, ..) => if w == h { "ui.tidy_square" } else { "ui.tidy_rect" },
            Ideal::Poly(_, _, n, _) => match n { 3 => "ui.tidy_poly3", 5 => "ui.tidy_poly5", 6 => "ui.tidy_poly6", 8 => "ui.tidy_poly8", _ => "ui.tidy_poly" },
            Ideal::Line(..) => "ui.tidy_line",
        }
    }
    fn path(&self) -> SubPath {
        let poly = |p: Vec<Point>| SubPath { nodes: p.into_iter().map(PNode::corner).collect(), closed: true };
        match *self {
            Ideal::Ellipse(c, a, b, r) => { let mut s = ops::four_nodes(0., 0., a, b); s.transform(Affine::translate(c.to_vec2()) * Affine::rotate(r)); s }
            Ideal::Rect(c, w, h, a, r) if r > 0. => {
                let mut s = bez_to_subs(&round_rect(Rect::from_center_size(Point::ZERO, (w, h)), r, r * 1e-3)).remove(0);
                s.transform(Affine::translate(c.to_vec2()) * Affine::rotate(a));
                s
            }
            Ideal::Rect(c, w, h, r, _) => poly([(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].map(|(x, y)| c + turn(Vec2::new(x * w, y * h) / 2., r)).to_vec()),
            Ideal::Poly(c, l, n, r) => poly((0..n).map(|i| c + turn(Vec2::new(l, 0.), r + TAU * i as f64 / n as f64)).collect()),
            Ideal::Line(a, b) => SubPath { nodes: vec![PNode::corner(a), PNode::corner(b)], closed: false },
        }
    }
    /// La minima rotazione che mette un lato, o un asse, in orizzontale o in verticale.
    fn tilt(&self) -> f64 {
        match *self {
            Ideal::Ellipse(_, a, b, r) => if a == b { 0. } else { off_axis(r) },
            Ideal::Rect(_, _, _, r, _) => off_axis(r),
            Ideal::Poly(_, _, n, r) => (0..n).map(|i| off_axis(r + FRAC_PI_2 + TAU * (i as f64 + 0.5) / n as f64)).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(0.),
            Ideal::Line(a, b) => off_axis((b - a).atan2()),
        }
    }
    fn turned(self, k: f64) -> Ideal {
        match self {
            Ideal::Ellipse(c, a, b, r) => Ideal::Ellipse(c, a, b, tame(r + k)),
            Ideal::Rect(c, w, h, r, q) => Ideal::Rect(c, w, h, tame(r + k), q),
            Ideal::Poly(c, l, n, r) => Ideal::Poly(c, l, n, r + k),
            Ideal::Line(a, b) => { let c = a.midpoint(b); Ideal::Line(c + turn(a - c, k), c + turn(b - c, k)) }
        }
    }
}
fn turn(v: Vec2, a: f64) -> Vec2 { let (s, c) = a.sin_cos(); Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c) }
/// Quanto manca, con segno, al più vicino multiplo di 90°.
fn off_axis(a: f64) -> f64 { let k = a.rem_euclid(FRAC_PI_2); if k > FRAC_PI_2 / 2. { k - FRAC_PI_2 } else { k } }
/// Un angolo che differisce da un asse solo per gli arrotondamenti diventa quell'asse.
fn tame(a: f64) -> f64 { let k = off_axis(a); if k.abs() < 1e-9 { ((a - k) / FRAC_PI_2).round() * FRAC_PI_2 } else { a } }
/// Punti a distanza costante lungo una spezzata.
fn even(p: &[Point], closed: bool, n: usize) -> Vec<Point> {
    let a = crate::geom::Arc1::new(p, closed);
    (0..n).map(|i| a.at(a.len() * i as f64 / if closed { n } else { n - 1 } as f64).0).collect()
}
/// Bordo a zigzag: punte che piegano una volta di qua e una di là. È voluto, non è un tremolio.
fn zigzag(s: &SubPath, size: f64) -> bool {
    let n = s.nodes.len();
    let m = if s.closed { n } else { n.saturating_sub(1) };
    let arcs: Vec<CubicBez> = (0..m).map(|i| crate::geom::seg(s, i)).filter(|c| (c.p3 - c.p0).hypot() > size * 1e-4).collect();
    let k = arcs.len();
    // (verso della punta, lunghezza del lato più corto)
    let tips: Vec<(f64, f64)> = (if s.closed { 0 } else { 1 }..k).filter_map(|i| {
        let (a, b) = (&arcs[(i + k - 1) % k], &arcs[i]);
        let (u, v) = (dir(a.p3 - a.p2).or(dir(a.p3 - a.p1)).or(dir(a.p3 - a.p0))?, dir(b.p1 - b.p0).or(dir(b.p2 - b.p0)).or(dir(b.p3 - b.p0))?);
        Some((u.cross(v).atan2(u.dot(v)), (a.p3 - a.p0).hypot().min((b.p3 - b.p0).hypot())))
    }).filter(|t| t.0.abs() > 0.3).collect();
    let both = |v: &[&(f64, f64)]| v.iter().filter(|t| t.0 > 0.).count().min(v.iter().filter(|t| t.0 < 0.).count());
    // i ganci minuscoli della mano non contano, i dentini fitti sì, purché siano tutti uguali
    if both(&tips.iter().filter(|t| t.1 > size * 0.015).collect::<Vec<_>>()) >= 3 { return true }
    let mean = tips.iter().map(|t| t.1).sum::<f64>() / tips.len().max(1) as f64;
    both(&tips.iter().collect::<Vec<_>>()) >= 12 && tips.iter().filter(|t| (t.1 - mean).abs() < mean * 0.25).count() * 10 > tips.len() * 8
}
/// Scarti che vanno su e giù a passo regolare: un bordo ondulato, non una mano che trema.
fn waves(v: &[f64], size: f64) -> bool {
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let all = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n;
    if all.sqrt() < size * 0.006 { return false }
    let e: Vec<f64> = (6..=v.len() / 2).map(|k| 2. * v.iter().enumerate().fold(Vec2::ZERO, |o, (i, x)| o + Vec2::from_angle(TAU * (k * i) as f64 / n) * (x - mean)).hypot2() / n / n).collect();
    e.windows(3).any(|w| w.iter().sum::<f64>() > all * 0.6)
}
/// La figura regolare che somiglia di più a questa, se somiglia abbastanza. `off`: scarto ammesso, in parti del raggio.
fn regular(s: &SubPath, off: f64) -> Option<Ideal> {
    let b = s.bez();
    let r = b.bounding_box();
    let size = r.width().max(r.height());
    if size < 1e-6 { return None }
    let flat = crate::geom::flatten(&b, size * 1e-3);
    let (p, _) = flat.first()?;
    if p.len() < 2 { return None }
    let len: f64 = p.windows(2).map(|w| (w[1] - w[0]).hypot()).sum();
    let (from, to) = (p[0], p[p.len() - 1]);
    let gap = (to - from).hypot();
    if zigzag(s, size) { return None }
    if !s.closed && gap > len * 0.1 {
        // aperta: può solo essere una linea dritta fatta a mano
        let d = p.iter().map(|q| to_segment(*q, from, to)).fold(0., f64::max);
        let u = (to - from) / gap;
        if waves(&even(p, false, 240).iter().map(|q| u.cross(*q - from)).collect::<Vec<_>>(), gap / 2.) { return None }
        return (gap > len * 0.97 && d < gap * off * 0.4 && d > gap * 1e-6).then_some(Ideal::Line(from, to));
    }
    // da qui in poi è un contorno chiuso, anche se il disegno si ferma poco prima
    let len = len + gap;
    if s.nodes.len() < 3 && s.closed && (0..2).all(|i| is_line(&crate::geom::seg(s, i))) { return None }
    let n = s.nodes.len();
    let arcs: Vec<CubicBez> = (0..if s.closed { n } else { n - 1 }).map(|i| crate::geom::seg(s, i)).collect();
    let lines: Vec<bool> = arcs.iter().map(is_line).collect();
    let straight = lines.iter().all(|l| *l);
    let share = arcs.iter().zip(&lines).filter(|a| *a.1).map(|a| (a.0.p3 - a.0.p0).hypot()).sum::<f64>() / len.max(SAME);
    // svolta di ogni nodo: serve a contare gli spigoli e a riconoscere gli angoli arrotondati di proposito
    let bend: Vec<f64> = (0..arcs.len()).map(|i| {
        let (a, b) = (&arcs[(i + arcs.len() - 1) % arcs.len()], &arcs[i]);
        let (u, v) = (dir(a.p3 - a.p2).or(dir(a.p3 - a.p1)).or(dir(a.p3 - a.p0)), dir(b.p1 - b.p0).or(dir(b.p2 - b.p0)).or(dir(b.p3 - b.p0)));
        match (u, v) { (Some(u), Some(v)) => u.cross(v).atan2(u.dot(v)).abs(), _ => 0. }
    }).collect();
    // lati dritti e curve insieme: è una figura costruita, non un tratto a mano. Se si scosta, di solito è voluto
    let drawn = !straight && share > 0.3;
    // se poi non ha spigoli, può solo essere un rettangolo arrotondato di proposito
    let soft = drawn && bend.iter().all(|b| *b < 0.1);
    let q = even(p, true, 240);
    // di un poligono si conoscono gli spigoli: i conti vengono esatti
    let ring: Vec<Point> = if straight { s.nodes.iter().map(|n| n.p).collect() } else { q.clone() };
    let (c, area) = crate::geom::centroid(&vec![ring.iter().map(|p| [p.x, p.y]).collect()])?;
    let big = (area / PI).sqrt();
    if big < size * 0.05 { return None }
    // momenti dell'area: dicono semiassi e inclinazione senza andare a tentativi
    let (mut a2, mut xx, mut yy, mut xy) = (0., 0., 0., 0.);
    for i in 0..ring.len() {
        let (u, v) = (ring[i] - c, ring[(i + 1) % ring.len()] - c);
        let k = u.cross(v);
        a2 += k;
        xx += k * (u.x * u.x + u.x * v.x + v.x * v.x) / 12.;
        yy += k * (u.y * u.y + u.y * v.y + v.y * v.y) / 12.;
        xy += k * (u.x * v.y + 2. * u.x * u.y + 2. * v.x * v.y + v.x * u.y) / 24.;
    }
    let (xx, yy, xy) = (2. * xx / a2, 2. * yy / a2, 2. * xy / a2);
    let (mid, dif) = ((xx + yy) / 2., ((xx - yy) / 2.).hypot(xy));
    let tilt = xy.atan2((xx - yy) / 2.) / 2.;
    let corners: Vec<Point> = if straight { (0..arcs.len()).filter(|i| bend[*i] > 0.14).map(|i| arcs[i].p0).collect() } else { vec![] };
    let mut tries: Vec<(Ideal, f64)> = vec![];
    if !straight || corners.len() > 12 {
        let (l, m) = (2. * (mid + dif).max(0.).sqrt(), 2. * (mid - dif).max(0.).sqrt());
        tries.push((if m > 0. && l / m < 1. + off * 2. { let r = (l * m).sqrt(); Ideal::Ellipse(c, r, r, 0.) } else { Ideal::Ellipse(c, l, m, tilt) }, 1.));
    }
    if !straight || corners.len() == 4 {
        // direzione dei lati: la media di tutti, contando insieme quelli perpendicolari
        let v = (0..ring.len()).map(|i| ring[(i + 1) % ring.len()] - ring[i]).fold(Vec2::ZERO, |o, d| o + Vec2::from_angle(d.atan2() * 4.) * d.hypot());
        let a = v.atan2() / 4.;
        let ax = turn(Vec2::new(1., 0.), a);
        let (sx, sy) = (xx * ax.x * ax.x + yy * ax.y * ax.y + 2. * xy * ax.x * ax.y, xx * ax.y * ax.y + yy * ax.x * ax.x - 2. * xy * ax.x * ax.y);
        let (w, h) = ((12. * sx.max(0.)).sqrt(), (12. * sy.max(0.)).sqrt());
        let even = w.max(h) / w.min(h).max(SAME) - 1.;
        tries.push((if even < off * if straight { 0.5 } else { 1.5 } { let m = (w * h).sqrt(); Ideal::Rect(c, m, m, a, 0.) } else { Ideal::Rect(c, w, h, a, 0.) }, 1.2));
        if !straight {
            // ad angoli arrotondati: i lati stanno dove passa la loro parte centrale, il raggio lo dice quanto manca agli spigoli
            let v: Vec<Vec2> = q.iter().map(|p| turn(*p - c, -a)).collect();
            let side = |get: fn(&Vec2) -> (f64, f64), half: f64, sign: f64| {
                let mut k: Vec<f64> = v.iter().map(get).filter(|p| p.0 * sign > 0. && p.1.abs() < half * 0.5).map(|p| p.0).collect();
                k.sort_by(f64::total_cmp);
                k.get(k.len() / 2).copied()
            };
            if let (Some(x0), Some(x1), Some(y0), Some(y1)) = (side(|p| (p.x, p.y), h / 2., -1.), side(|p| (p.x, p.y), h / 2., 1.), side(|p| (p.y, p.x), w / 2., -1.), side(|p| (p.y, p.x), w / 2., 1.)) {
                let (w, h) = (x1 - x0, y1 - y0);
                let gap = |x, y| (0..v.len()).map(|k| to_segment(Point::new(x, y), v[k].to_point(), v[(k + 1) % v.len()].to_point())).fold(f64::MAX, f64::min);
                let r = ((gap(x0, y0) + gap(x1, y0) + gap(x1, y1) + gap(x0, y1)) / 4. / (2f64.sqrt() - 1.)).min(w.min(h) / 2.);
                // chi disegna a mano arrotonda sempre un po' gli spigoli: conta solo un raggio che si vede
                if r > w.min(h) * if drawn { 0.02 } else { 0.12 } {
                    let c = c + turn(Vec2::new(x0 + x1, y0 + y1) / 2., a);
                    tries.push((if (w.max(h) / w.min(h) - 1.) < off { let m = (w + h) / 2.; Ideal::Rect(c, m, m, a, r) } else { Ideal::Rect(c, w, h, a, r) }, 1.3));
                }
            }
        }
    }
    for n in 3..=12u32 {
        if n == 4 || if straight { corners.len() != n as usize } else { n > 10 } { continue }
        // l'armonica n del contorno indica verso dove puntano i vertici
        let from = if straight { &corners } else { &q };
        let c = if straight { (corners.iter().fold(Vec2::ZERO, |o, p| o + p.to_vec2()) / corners.len() as f64).to_point() } else { c };
        let h = from.iter().fold(Vec2::ZERO, |o, p| { let v = *p - c; o + Vec2::from_angle(v.atan2() * n as f64) * v.hypot() });
        let l = if straight { corners.iter().map(|p| (*p - c).hypot()).sum::<f64>() / n as f64 } else { (2. * area / (n as f64 * (TAU / n as f64).sin())).sqrt() };
        tries.push((Ideal::Poly(c, l, n, h.atan2() / n as f64), if n < 7 { 1.2 } else { 1.7 }));
    }
    let measure = |i: &Ideal| {
        let g = crate::geom::flatten(&i.path().bez(), big * 1e-3);
        let g = &g[0].0;
        let d = |p: Point| (0..g.len()).map(|k| to_segment(p, g[k], g[(k + 1) % g.len()])).fold(f64::MAX, f64::min);
        let v: Vec<f64> = q.iter().chain(&corners).map(|p| d(*p)).collect();
        let long: f64 = (0..g.len()).map(|k| (g[(k + 1) % g.len()] - g[k]).hypot()).sum();
        // anche i vertici devono avere il disegno vicino
        let tips = if matches!(i, Ideal::Ellipse(..)) { 0. } else { i.path().nodes.iter().map(|n| (0..p.len()).map(|k| to_segment(n.p, p[k], p[(k + 1) % p.len()])).fold(f64::MAX, f64::min)).fold(0., f64::max) };
        ((v.iter().map(|d| d * d).sum::<f64>() / v.len() as f64).sqrt() / big, v.iter().copied().fold(0., f64::max) / big, tips / big, len / long)
    };
    let (best, (rms, max, tips, long), _) = tries.into_iter().filter(|t| !soft || matches!(t.0, Ideal::Rect(.., r) if r > 0.)).map(|(i, k)| { let m = measure(&i); (i, m, m.0 * k) }).min_by(|a, b| a.2.total_cmp(&b.2))?;
    // uno scarto grande in un punto solo non è un tremolio: è una parte della figura (la punta di un limone)
    let good = if straight { max < off && tips < off } else { let k = if drawn { 0.4 } else { 1. }; rms < off * 0.5 * k && max < off * 1.4 * k && (max < off * 0.5 || max < rms * 3.2) && tips < off * 1.5 * k };
    let ideal = best.path().bez();
    let g = crate::geom::flatten(&ideal, big * 1e-3);
    let g = &g[0].0;
    if waves(&q.iter().map(|p| { (0..g.len()).map(|k| to_segment(*p, g[k], g[(k + 1) % g.len()])).fold(f64::MAX, f64::min) * if ideal.contains(*p) { -1. } else { 1. } }).collect::<Vec<_>>(), big) { return None }
    // già perfetta, e chiusa: non c'è niente da fare
    let tiny = if matches!(best, Ideal::Rect(.., r) if r > 0.) { 6e-3 } else { 2e-3 };
    let done = s.closed && max < tiny && tips < tiny && match best { Ideal::Ellipse(..) => n <= 4, Ideal::Rect(.., r) if r > 0. => n <= 9, _ => straight };
    (good && !done && (0.85..1.25).contains(&long)).then_some(best)
}

// ---------- Linee ----------
/// Raddrizza i lati quasi orizzontali o verticali e pareggia quelli quasi paralleli, spostando i nodi il meno possibile.
/// Restituisce le posizioni nuove e quanti lati sono stati raddrizzati e pareggiati.
fn straighten(p: &[Point], sides: &[(usize, usize)], size: f64, o: &Opts) -> Option<(Vec<Point>, usize, usize)> {
    struct Side { a: usize, b: usize, len: f64, at: f64, to: Option<f64> }
    let lim = o.angle.to_radians();
    // i lati corti non contano: in un arco fatto di tanti trattini sarebbero tutti quasi paralleli al vicino
    let mut v: Vec<Side> = sides.iter().filter(|s| s.0 != s.1).map(|(a, b)| { let u = p[*b] - p[*a]; Side { a: *a, b: *b, len: u.hypot(), at: u.atan2().rem_euclid(PI), to: None } }).filter(|s| s.len > size * 0.08).collect();
    let apart = |a: f64, b: f64| { let k = (a - b).rem_euclid(PI); k.min(PI - k) };
    let exact = |s: &Side| off_axis(s.at).abs() < 1e-9;
    for s in &mut v { if exact(s) || o.axes && off_axis(s.at).abs() <= lim { s.to = Some((((s.at - off_axis(s.at)) / FRAC_PI_2).round() * FRAC_PI_2).rem_euclid(PI)) } }
    // un ventaglio di direzioni che cambiano a poco a poco (una stella con tante punte) è voluto: nessuna è lo sbaglio di un'altra
    let ways: Vec<f64> = v.iter().map(|s| s.at).collect();
    let fan = |t: f64| {
        let mut k: Vec<f64> = ways.iter().map(|a| { let d = (a - t).rem_euclid(PI); if d > FRAC_PI_2 { d - PI } else { d } }).filter(|d| d.abs() <= lim * 4.).collect();
        k.sort_by(f64::total_cmp);
        k.windows(2).filter(|w| w[1] - w[0] > lim * 0.1).count() >= 5
    };
    v.iter_mut().filter(|s| !exact(s) && s.to.is_some_and(fan)).for_each(|s| s.to = None);
    if o.parallel {
        v.sort_by(|a, b| b.len.total_cmp(&a.len));
        // gruppi di direzioni vicine: comanda un asse, se c'è, altrimenti la media pesata
        let mut g: Vec<(f64, bool, Vec<usize>)> = vec![];
        for (i, s) in v.iter().enumerate() { if let Some(t) = s.to { match g.iter_mut().find(|g| g.0 == t) { Some(g) => g.2.push(i), None => g.push((t, true, vec![i])) } } }
        for (i, s) in v.iter().enumerate().filter(|s| s.1.to.is_none()) {
            match g.iter_mut().filter(|g| apart(g.0, s.at) <= lim).min_by(|a, b| apart(a.0, s.at).total_cmp(&apart(b.0, s.at))) { Some(g) => g.2.push(i), None => g.push((s.at, false, vec![i])) }
        }
        for (t, fixed, k) in g.into_iter().filter(|g| g.2.len() > 1 && !fan(g.0)) {
            let near = |a: f64| { let d = (a - t).rem_euclid(PI); if d > FRAC_PI_2 { d - PI } else { d } };
            let to = if fixed { t } else { t + k.iter().map(|i| near(v[*i].at) * v[*i].len).sum::<f64>() / k.iter().map(|i| v[*i].len).sum::<f64>() };
            k.into_iter().for_each(|i| v[i].to = Some(to));
        }
    }
    let solve = |v: &[Side]| -> Option<Vec<Point>> {
        // proiezioni ripetute: partendo dal disegno si arriva alla soluzione che sposta meno i nodi
        let mut q = p.to_vec();
        for _ in 0..4000 {
            let mut worst = 0f64;
            for s in v { if let Some(t) = s.to {
                let n = Vec2::new(-t.sin(), t.cos());
                let r = n.dot(q[s.b] - q[s.a]);
                q[s.a] += n * (r / 2.);
                q[s.b] -= n * (r / 2.);
                worst = worst.max(r.abs());
            } }
            if worst < size * 1e-13 { break }
        }
        // orizzontale vuol dire proprio la stessa coordinata
        for (axis, get) in [(0., 1), (FRAC_PI_2, 0)] {
            let mut own: Vec<usize> = (0..q.len()).collect();
            fn root(o: &[usize], mut i: usize) -> usize { while o[i] != i { i = o[i] } i }
            for s in v.iter().filter(|s| s.to.is_some_and(|t| apart(t, axis) < 1e-12)) { let (a, b) = (root(&own, s.a), root(&own, s.b)); own[a.max(b)] = a.min(b) }
            for i in 0..q.len() { let r = root(&own, i); if r != i { let k = q[r]; if get == 1 { q[i].y = k.y } else { q[i].x = k.x } } }
        }
        // nessun nodo deve fare più strada di quanta ne chieda raddrizzare i suoi lati, e nessun lato deve sparire
        let fine = v.iter().all(|s| (q[s.b] - q[s.a]).hypot() > s.len * 0.7)
            && (0..q.len()).all(|i| { let l = v.iter().filter(|s| s.a == i || s.b == i).map(|s| s.len).fold(0., f64::max); (q[i] - p[i]).hypot() <= l * lim.sin() * 1.5 + SAME });
        fine.then_some(q)
    };
    let tally = |v: &[Side]| {
        let moved = |s: &&Side| s.to.is_some_and(|t| apart(t, s.at) > 1e-7);
        let axis = |s: &&Side| s.to.is_some_and(|t| off_axis(t).abs() < 1e-12);
        (v.iter().filter(moved).filter(axis).count(), v.iter().filter(moved).filter(|s| !axis(s)).count())
    };
    let (a, b) = tally(&v);
    if a + b == 0 { return None }
    if let Some(q) = solve(&v) { return Some((q, a, b)) }
    // le due richieste insieme deformerebbero la figura: ci si accontenta degli assi
    v.iter_mut().filter(|s| s.to.is_some_and(|t| off_axis(t).abs() > 1e-12)).for_each(|s| s.to = None);
    let (a, _) = tally(&v);
    (a > 0).then(|| solve(&v).map(|q| (q, a, 0))).flatten()
}
/// Porta i nodi dove devono stare. I lati dritti restano dritti anche se avevano maniglie.
fn place(n: &mut Node, w: Affine, q: &[Point]) {
    let inv = w.inverse();
    let sides = flush::sides(n);
    match &mut n.kind {
        Kind::Path(s) => {
            let mut all: Vec<&mut PNode> = s.iter_mut().flat_map(|s| &mut s.nodes).collect();
            let along = |v: &[&mut PNode], a: usize, b: usize, h: Point| { let u = v[b].p - v[a].p; u.dot(h - v[a].p) / u.hypot2() };
            let keep: Vec<(f64, f64)> = sides.iter().map(|(a, b)| (along(&all, *a, *b, all[*a].hout), along(&all, *a, *b, all[*b].hin))).collect();
            for (n, q) in all.iter_mut().zip(q) { if (w * n.p - *q).hypot() > 0. { let q = inv * *q; let g = q - n.p; n.shift(g); n.p = q } }
            for ((a, b), (s, t)) in sides.iter().zip(keep) { let (p, r) = (all[*a].p, all[*b].p); all[*a].hout = if s == 0. { p } else { p.lerp(r, s) }; all[*b].hin = if t == 1. { r } else { p.lerp(r, t) } }
        }
        Kind::Net(net) => for (k, q) in q.iter().enumerate() { if (w * net.verts[k] - *q).hypot() > 0. { let g = inv * *q - net.verts[k]; net.move_vert(k, g) } },
        _ => {}
    }
}

// ---------- Tutto insieme ----------
/// Sposta la figura intera, senza deformarla, finché tocca le vicine.
fn slide(d: &mut Doc, id: Id, dist: f64) -> Vec<Move> {
    let mut o: Vec<Move> = vec![];
    for _ in 0..2 {
        let Ok((_, v)) = flush::plan(d, id, dist) else { break };
        let square = |m: &&Move| o.first().is_none_or(|f| { let (a, b) = (f.to - f.from, m.to - m.from); a.dot(b).abs() < 1e-6 * a.hypot() * b.hypot() });
        let Some(m) = v.iter().filter(square).min_by(|a, b| (a.to - a.from).hypot().total_cmp(&(b.to - b.from).hypot())).copied() else { break };
        ops::transform(d, &[id], Affine::translate(m.to - m.from));
        o.push(m);
    }
    o
}
/// Aggiusta la figura in `d` e dice cosa è cambiato.
pub fn tidy(d: &mut Doc, id: Id, o: &Opts) -> Result<Report, &'static str> {
    flush::fit_for(d, id)?;
    let mut r = Report::default();
    let bound = d.constraints.iter().any(|c| c.kind.refs().iter().any(|p| p.node == id));
    let w = d.world(id);
    let k = w.as_coeffs();
    let scale = (k[0].hypot(k[1]), k[2].hypot(k[3]));
    // né inclinata né schiacciata: i raggi e gli angoli locali sono quelli che si vedono
    let same = (scale.0 - scale.1).abs() < 1e-9 * scale.0 && (k[0] * k[2] + k[1] * k[3]).abs() < 1e-9 * scale.0 * scale.0;
    let (off, lim) = (o.off / 100., o.angle.to_radians());
    let mut whole = false;
    // contorni diventati figure regolari: i loro lati sono già a posto
    let mut done: Vec<bool> = vec![];
    let mut kind = d.node(id).map(|n| n.kind.clone()).ok_or(flush::SHAPE)?;
    match &mut kind {
        Kind::Rect { .. } | Kind::Ellipse { arc: None, .. } | Kind::Star { .. } => {
            whole = !matches!(kind, Kind::Rect { .. });
            if same {
                let turned = k[1].atan2(k[0]);
                let ideal = match kind {
                    Kind::Rect { w, h, .. } => Ideal::Rect(Point::ZERO, w, h, turned, 0.),
                    Kind::Ellipse { rx, ry, .. } => Ideal::Ellipse(Point::ZERO, rx, ry, turned),
                    Kind::Star { n, poly: true, rot, .. } => Ideal::Poly(Point::ZERO, 1., n.max(3), if w.determinant() > 0. { rot - FRAC_PI_2 + turned } else { turned - rot + FRAC_PI_2 }),
                    _ => Ideal::Line(Point::ZERO, Point::new(1., 0.)),
                };
                if o.shapes && !bound {
                    match &mut kind {
                        Kind::Rect { x, y, w, h, .. } if *w > 0. && *h > 0. && (*w - *h).abs() > 1e-9 * w.max(*h) && w.max(*h) / w.min(*h) < 1. + off * 0.5 => {
                            let m = (*w + *h) / 2.;
                            (*x, *y, *w, *h) = (*x + (*w - m) / 2., *y + (*h - m) / 2., m, m);
                            r.shapes.push("ui.tidy_square");
                        }
                        Kind::Ellipse { rx, ry, .. } if *rx > 0. && *ry > 0. && (*rx - *ry).abs() > 1e-9 * rx.max(*ry) && rx.max(*ry) / rx.min(*ry) < 1. + off => {
                            let m = (*rx + *ry) / 2.;
                            (*rx, *ry) = (m, m);
                            r.shapes.push("ui.tidy_circle");
                        }
                        _ => {}
                    }
                }
                if !r.shapes.is_empty() { d.edit(id, |n| n.kind = kind.clone()); }
                let t = ideal.tilt();
                if o.axes && !bound && t.abs() > 1e-7 && t.abs() <= lim {
                    let c = ops::world_bounds(d, id).map_or(Point::ZERO, |b| b.center());
                    ops::transform(d, &[id], Affine::rotate_about(-t, c));
                    // resti di arrotondamento: gli zeri della matrice tornano zeri
                    d.edit(id, |n| { let mut c = n.xf.as_coeffs(); let m = c[..4].iter().fold(0f64, |a, b| a.max(b.abs())); c[..4].iter_mut().filter(|v| v.abs() < m * 1e-12).for_each(|v| *v = 0.); n.xf = Affine::new(c) });
                    r.axes = 1;
                }
            }
        }
        Kind::Path(s) => {
            let mut s: Vec<SubPath> = std::mem::take(s);
            s.iter_mut().for_each(|s| s.transform(w));
            let bb = subs_to_bez(&s).bounding_box();
            let least = bb.width().max(bb.height()) * 0.01;
            // ogni contorno per conto suo: in un formaggio esagonale coi buchi, l'esagono e ciascun buco
            let mut found: Vec<Option<Ideal>> = vec![];
            for s in &mut s {
                let bb = s.bez().bounding_box();
                let gone = if o.nodes && !bound { prune(s, bb.width().max(bb.height()).max(least)) } else { vec![] };
                let mut f = if o.shapes && !bound { regular(s, off) } else { None };
                if let Some(g) = f {
                    let t = g.tilt();
                    if o.axes && t != 0. && t.abs() <= lim { if t.abs() > 1e-7 { r.axes += 1 } f = Some(g.turned(-t)) }
                    r.shapes.push(g.name());
                } else { r.nodes.extend(gone) }
                found.push(f);
            }
            // un cerchio o un poligono regolare si sposterà intero
            whole = found.iter().flatten().any(|f| !matches!(f, Ideal::Rect(_, _, _, a, _) if off_axis(*a) == 0.) && !matches!(f, Ideal::Line(..)));
            done = found.iter().map(Option::is_some).collect();
            if let [Some(f)] = found[..] {
                let plain = same && k[1] == 0. && k[2] == 0. && k[0] > 0. && k[3] > 0.;
                let inv = w.inverse();
                let kind = match f {
                    // dove si può, l'oggetto torna a essere una figura con i suoi parametri
                    Ideal::Ellipse(c, a, b, t) if plain && (a == b || off_axis(t) == 0.) => {
                        let (c, up) = (inv * c, a != b && (t / FRAC_PI_2).round() as i64 % 2 != 0);
                        let (rx, ry) = if up { (b, a) } else { (a, b) };
                        Kind::Ellipse { cx: c.x, cy: c.y, rx: rx / k[0], ry: ry / k[0], arc: None }
                    }
                    Ideal::Rect(c, a, b, t, r) if plain && off_axis(t) == 0. => {
                        let c = inv * c;
                        let (w, h) = if (t / FRAC_PI_2).round() as i64 % 2 != 0 { (b / k[0], a / k[0]) } else { (a / k[0], b / k[0]) };
                        Kind::Rect { x: c.x - w / 2., y: c.y - h / 2., w, h, r: r / k[0] }
                    }
                    Ideal::Poly(c, l, n, t) if plain => { let c = inv * c; Kind::Star { cx: c.x, cy: c.y, n, r1: l / k[0], r2: l / k[0] * 0.5, rot: (t + FRAC_PI_2).rem_euclid(TAU / n as f64), poly: true } }
                    _ => { let mut s = f.path(); s.transform(inv); Kind::Path(vec![s]) }
                };
                d.edit(id, |n| n.kind = kind);
            } else if !r.nodes.is_empty() || !r.shapes.is_empty() {
                let inv = w.inverse();
                for (s, f) in s.iter_mut().zip(&found) { if let Some(f) = f {
                    // stesso verso di prima, se no un buco potrebbe riempirsi
                    let mut p = f.path();
                    if p.bez().area() * s.bez().area() < 0. { ops::reverse_sub(&mut p) }
                    *s = p;
                } }
                s.iter_mut().for_each(|s| s.transform(inv));
                d.edit(id, |n| n.kind = Kind::Path(s));
            }
        }
        _ => {}
    }
    if (o.axes || o.parallel) && matches!(kind, Kind::Path(_) | Kind::Net(_)) {
        let n = d.node(id).ok_or(flush::SHAPE)?;
        let p: Vec<Point> = crate::constraints::points(n).into_iter().map(|p| w * p).collect();
        let sides = flush::sides(n);
        // anche i lati si confrontano contorno per contorno
        let parts: Vec<std::ops::Range<usize>> = match &n.kind {
            Kind::Path(s) => { let mut k = 0; s.iter().map(|s| { k += s.nodes.len(); k - s.nodes.len()..k }).collect() }
            _ => vec![0..p.len()],
        };
        let mut all = p.clone();
        for (_, k) in parts.into_iter().enumerate().filter(|(i, k)| !k.is_empty() && !done.get(*i).copied().unwrap_or(false)) {
            let mine: Vec<(usize, usize)> = sides.iter().filter(|s| k.contains(&s.0)).map(|s| (s.0 - k.start, s.1 - k.start)).collect();
            let Some(bb) = p[k.clone()].iter().map(|p| Rect::from_points(*p, *p)).reduce(|a, b| a.union(b)) else { continue };
            if let Some((q, a, b)) = straighten(&p[k.clone()], &mine, bb.width().max(bb.height()), o) {
                all[k].copy_from_slice(&q);
                (r.axes, r.parallel) = (r.axes + a, r.parallel + b);
            }
        }
        if all != p { d.edit(id, |n| place(n, w, &all)); }
    }
    if o.context {
        // un cerchio o un poligono regolare si sposta intero: muovere un nodo solo lo rovinerebbe
        r.points = if whole && o.shapes { slide(d, id, o.dist) } else {
            let v = flush::plan(d, id, o.dist)?.1;
            flush::snap(d, id, o.dist)?;
            v
        };
    }
    Ok(r)
}

/// Figure che formano un disegno solo con `id`: quelle selezionate insieme, o il gruppo in cui si trova.
fn team(d: &Doc, id: Id, sel: &[Id]) -> Vec<Id> {
    fn leaves(d: &Doc, n: &Node, o: &mut Vec<Id>) {
        if !n.visible || n.locked { return }
        match n.children() { Some(c) => c.iter().for_each(|c| leaves(d, c, o)), None => o.push(n.id) }
    }
    let all = |i: Id| { let mut o = vec![]; if let Some(n) = d.node(i) { leaves(d, n, &mut o) } o };
    let picked: Vec<Id> = sel.iter().flat_map(|i| all(*i)).collect();
    if picked.len() > 1 && picked.contains(&id) { return picked }
    // il gruppo più esterno, senza arrivare al livello
    let (mut top, mut at) = (id, id);
    while let Some(p) = d.parent(at) { if d.layers.iter().any(|l| l.id == p) { break } at = p; if d.node(p).is_some_and(|n| n.children().is_some()) { top = p } }
    let v = all(top);
    if v.contains(&id) { v } else { vec![id] }
}
/// Ricostruisce insieme i tracciati di un disegno. `None` se non c'è niente da cambiare.
fn standardize(d: &mut Doc, ids: &[Id]) -> Option<Report> {
    let bound = |i: Id| d.constraints.iter().any(|c| c.kind.refs().iter().any(|p| p.node == i));
    let (mut subs, mut who) = (vec![], vec![]);
    for i in ids {
        let Ok(n) = flush::fit_for(d, *i) else { continue };
        let (Kind::Path(s), false) = (&n.kind, bound(*i)) else { continue };
        let w = d.world(*i);
        for (k, s) in s.iter().enumerate() { let mut s = s.clone(); s.transform(w); subs.push(s); who.push((*i, k)) }
    }
    let done = crate::standard::standard(&subs)?;
    let mut r = Report { standard: (0, done.axes, done.turns), ..Default::default() };
    for ((i, k), s) in who.into_iter().zip(done.subs) { if let Some(mut s) = s {
        s.transform(d.world(i).inverse());
        d.edit(i, |n| if let Kind::Path(v) = &mut n.kind { v[k] = s });
        r.standard.0 += 1;
    } }
    Some(r)
}
/// Quello che fa un clic: il disegno intero se si chiede di standardizzare, altrimenti la sola figura. Dice anche quali figure ha cambiato.
pub fn tidy_at(d: &mut Doc, id: Id, sel: &[Id], o: &Opts) -> Result<(Report, Vec<Id>), &'static str> {
    let ids = team(d, id, sel);
    for i in &ids { if d.node(*i).is_some_and(|n| ops::seal(&mut n.clone(), false)) { d.edit(*i, |n| drop(ops::seal(n, false))); } }
    if o.standard {
        flush::fit_for(d, id)?;
        if let Some(r) = standardize(d, &ids) { return Ok((r, ids)) }
        // un tracciato già ricostruito non va toccato dalle altre correzioni, che ne sposterebbero i nodi
        if matches!(d.node(id).map(|n| &n.kind), Some(Kind::Path(s)) if s.iter().any(|s| s.closed)) { return Ok((Report::default(), vec![id])) }
    }
    Ok((tidy(d, id, o)?, vec![id]))
}

/// Ultima figura esaminata con il puntatore sopra.
#[derive(Default)]
pub struct TidyState {
    pub opts: Opts,
    key: Option<(Id, Id, u64, Opts, Vec<Id>)>,
    found: Option<Result<(Report, BezPath), &'static str>>,
}
impl TidyState { pub fn new() -> Self { TidyState { opts: setting("tidy").and_then(|s| Opts::read(&s)).unwrap_or_default(), ..Default::default() } } }
impl App {
    pub fn tidy_options(&mut self, ui: &mut egui::Ui) {
        let was = self.cv.tidy.opts;
        let o = &mut self.cv.tidy.opts;
        let num = |ui: &mut egui::Ui, v: &mut f64, r: std::ops::RangeInclusive<f64>, step: f64, unit: &str, on: bool, hint: &str| { ui.add_enabled(on, egui::DragValue::new(v).range(r).speed(step).suffix(unit).max_decimals(2)).on_hover_text(tr(hint)); };
        ui.checkbox(&mut o.standard, tr("ui.tidy_standard")).on_hover_text(tr("ui.tidy_standard_hint"));
        ui.separator();
        ui.checkbox(&mut o.nodes, tr("ui.tidy_nodes")).on_hover_text(tr("ui.tidy_nodes_hint"));
        ui.separator();
        ui.checkbox(&mut o.shapes, tr("ui.tidy_shapes")).on_hover_text(tr("ui.tidy_shapes_hint"));
        num(ui, &mut o.off, 0.5..=20., 0.05, "%", o.shapes, "ui.tidy_off_hint");
        ui.separator();
        ui.checkbox(&mut o.axes, tr("ui.tidy_axes")).on_hover_text(tr("ui.tidy_axes_hint"));
        ui.checkbox(&mut o.parallel, tr("ui.tidy_parallel")).on_hover_text(tr("ui.tidy_parallel_hint"));
        num(ui, &mut o.angle, 0.1..=15., 0.05, "°", o.axes || o.parallel, "ui.tidy_angle_hint");
        ui.separator();
        ui.checkbox(&mut o.context, tr("ui.tidy_context")).on_hover_text(tr("ui.tidy_context_hint"));
        num(ui, &mut o.dist, 0.01..=100., 0.05, " px", o.context, "ui.flush_distance_hint");
        if *o != was { set_setting("tidy", &o.write()) }
    }
    pub fn tidy_over(&mut self, id: Option<Id>) {
        let key = id.map(|i| (self.t().uid, i, self.t().rev, self.cv.tidy.opts, self.t().sel.clone()));
        if self.cv.tidy.key == key { return }
        let found = id.map(|i| {
            let mut d = self.t().doc.clone();
            tidy_at(&mut d, i, &self.t().sel, &self.cv.tidy.opts).map(|(r, v)| (r, v.iter().filter_map(|i| ops::doc_path(&d, *i)).flat_map(|b| b.elements().to_vec()).collect()))
        });
        (self.cv.tidy.key, self.cv.tidy.found) = (key, found);
    }
    /// Figura sotto il puntatore, con cosa farebbe un clic e come diventerebbe.
    pub fn tidy_info(&self) -> Option<(Id, String, Option<(&Report, &BezPath)>)> {
        let id = self.cv.tidy.key.as_ref()?.1;
        Some(match self.cv.tidy.found.as_ref()? {
            Err(e) => (id, tr(e).into(), None),
            Ok((r, _)) if r.is_empty() => (id, tr("ui.tidy_nothing").into(), None),
            Ok((r, b)) => (id, trf("ui.tidy_will", &[r.text()]), Some((r, b))),
        })
    }
    pub fn tidy_click(&mut self, id: Id) {
        let mut d = self.t().doc.clone();
        let mut all = vec![id];
        match tidy_at(&mut d, id, &self.t().sel, &self.cv.tidy.opts) {
            Ok((r, _)) if r.is_empty() => self.say(tr("ui.tidy_nothing")),
            Ok((r, v)) => {
                all = v;
                self.change(tr("tool.tidy"), |x| *x = d);
                self.say(trf("ui.tidy_done", &[r.text()]));
            }
            Err(e) => self.say(tr(e)),
        }
        // chi ha scelto più figure per trattarle insieme le ritrova scelte
        if all.len() > 1 || !self.t().sel.contains(&id) || !self.cv.tidy.opts.standard { if all.len() == 1 || !self.t().sel.iter().any(|i| all.contains(i)) { self.tab().sel = all } }
        self.tab().nsel.clear();
        self.pn.item = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom;
    /// Icone scritte senza chiudere i contorni: pieni, ma per il file sono linee aperte.
    #[test]
    fn outlines_left_open_in_the_file() {
        let b = BezPath::from_svg("M100 50C100 78 77 99 50 100C22 100 1 78 0 50C0 22 23 0 50 1C78 0 99 22 100 50M70 50C70 38 62 31 50 30C39 30 30 39 31 50C30 61 38 70 50 70C61 69 70 62 70 50").unwrap();
        let mut d = Doc::new(200., 200.);
        let l = d.layers[0].id;
        let id = ops::add(&mut d, l, node(Kind::Path(bez_to_subs(&b))));
        let (r, _) = tidy_at(&mut d, id, &[], &Opts { standard: true, ..Default::default() }).unwrap();
        assert_eq!(r.standard.0, 2);
        let Kind::Path(s) = &d.node(id).unwrap().kind else { panic!() };
        assert!(s.iter().all(|s| s.closed && s.nodes.len() == 4));
        // con un contorno disegnato, due capi lontani restano due capi
        let mut n = node(Kind::Path(bez_to_subs(&BezPath::from_svg("M0 0H50V50").unwrap())));
        n.style.push(AppItem::stroke(Stroke::new(Color::black(), 2.)));
        assert!(!ops::seal(&mut n, false));
        n.style.pop();
        assert!(!ops::seal(&mut n.clone(), true) && ops::seal(&mut n, false));
    }
    fn st() -> Style { vec![AppItem::fill(Paint::Solid(Color::black()))] }
    fn node(k: Kind) -> Node { Node::new("n", k, st()) }
    fn poly(p: &[(f64, f64)]) -> Node { node(Kind::Path(vec![SubPath { nodes: p.iter().map(|p| PNode::corner((*p).into())).collect(), closed: true }])) }
    fn doc(v: Vec<Node>) -> (Doc, Vec<Id>) {
        let mut d = Doc::new(2000., 2000.);
        let l = d.layers[0].id;
        let ids = v.into_iter().map(|n| ops::add(&mut d, l, n)).collect();
        (d, ids)
    }
    const NONE: Opts = Opts { nodes: false, shapes: false, axes: false, parallel: false, context: false, standard: false, off: 6., angle: 3., dist: 2. };
    fn run(n: Node, o: Opts) -> (Report, Node) {
        let (mut d, v) = doc(vec![n]);
        let r = tidy(&mut d, v[0], &o).unwrap();
        // rifarlo non trova altro
        let again = tidy(&mut d, v[0], &o).unwrap();
        assert!(again.is_empty(), "{r:?}\npoi {again:?}");
        (r, d.node(v[0]).unwrap().clone())
    }
    fn count(n: &Node) -> usize { match &n.kind { Kind::Path(s) => s.iter().map(|s| s.nodes.len()).sum(), _ => 0 } }
    fn far(a: &BezPath, b: &BezPath) -> f64 {
        let p = |b: &BezPath| geom::flatten(b, 0.01).into_iter().flat_map(|(p, c)| even(&p, c, 400)).collect::<Vec<_>>();
        let (p, q) = (p(a), p(b));
        let one = |p: &[Point], q: &[Point]| p.iter().map(|a| q.iter().map(|b| (*a - *b).hypot()).fold(f64::MAX, f64::min)).fold(0., f64::max);
        one(&p, &q).max(one(&q, &p))
    }
    /// Contorno a mano: raggio in funzione dell'angolo, con un tremolio lento, disegnato come fa la matita.
    fn hand(f: impl Fn(f64) -> Point, wobble: f64, over: f64) -> Node {
        let p: Vec<Point> = (0..=160).map(|i| { let a = i as f64 / 160. * over; let q = f(a); q + Vec2::new((a * 14.).sin() + (a * 31. + 1.).cos(), (a * 17. + 2.).cos() + (a * 26.).sin()) * wobble * 0.5 }).collect();
        let mut n = node(Kind::Path(bez_to_subs(&geom::fit_curve(&p, 2.5, false))));
        n.style = vec![AppItem::stroke(Stroke::new(Color::black(), 2.))];
        n
    }
    /// Percorre il perimetro di un poligono: `a` da 0 a 1.
    fn around(v: Vec<Point>) -> impl Fn(f64) -> Point { let a = geom::Arc1::new(&v, true); move |t| a.at((t * a.len()).min(a.len())).0 }
    fn ngon(n: u32, r: f64, rot: f64) -> Vec<Point> { (0..n).map(|i| Point::new(500., 500.) + Vec2::from_angle(rot + TAU * i as f64 / n as f64) * r).collect() }
    #[test]
    fn extra_nodes_go_and_the_drawing_stays() {
        let o = Opts { nodes: true, ..NONE };
        // nodi aggiunti su lati e curve in punti qualsiasi: si ritrova la figura di partenza
        let c = ops::four_nodes(300., 300., 200., 120.);
        let mut s = c.clone();
        for (i, t) in [(0, 0.3), (2, 0.5), (3, 0.8), (5, 0.2), (1, 0.6), (7, 0.5)] { geom::split_seg(&mut s, i, t); }
        let was = s.bez();
        let (r, n) = run(node(Kind::Path(vec![s])), o);
        assert_eq!((count(&n), r.nodes.len()), (4, 6));
        assert!(far(&was, &n.base_path().unwrap()) < 0.05);
        let Kind::Path(k) = &n.kind else { panic!() };
        for (a, b) in k[0].nodes.iter().zip(&c.nodes) { assert!((a.p - b.p).hypot() + (a.hin - b.hin).hypot() + (a.hout - b.hout).hypot() < 1e-6, "{a:?} {b:?}") }
        let (r, n) = run(poly(&[(0., 0.), (50., 0.), (51., 0.), (100., 0.), (100., 100.), (40., 100.), (0., 100.), (0., 100.), (0., 30.)]), o);
        assert_eq!((count(&n), r.nodes.len()), (4, 5));
        // ciò che serve resta: punte, cerchi già essenziali, una piega leggera ma visibile, i capi di una linea
        for n in [poly(&[(0., 0.), (50., 0.5), (100., 0.), (100., 100.)]), node(Kind::Path(vec![c])), node(Kind::Path(vec![SubPath { nodes: [(0., 0.), (90., 0.), (40., 0.)].map(|p| PNode::corner(p.into())).to_vec(), closed: false }]))] {
            let k = count(&n);
            let (r, n) = run(n, o);
            assert!(r.is_empty() && count(&n) == k);
        }
        // tanti nodi fitti lungo una curva a mano: molti meno, e l'errore non si accumula
        let mut s = bez_to_subs(&geom::fit_curve(&(0..200).map(|i| { let t = i as f64 / 20.; Point::new(t * 100., 200. + (t * 1.3).sin() * 80.) }).collect::<Vec<_>>(), 0.3, false)).remove(0);
        for _ in 0..3 { for i in (0..s.nodes.len() - 1).rev() { geom::split_seg(&mut s, i, 0.4); } }
        let (was, k) = (s.bez(), s.nodes.len());
        let (r, n) = run(node(Kind::Path(vec![s])), o);
        assert!(count(&n) * 7 < k && r.nodes.len() == k - count(&n), "{k} -> {}", count(&n));
        assert!(far(&was, &n.base_path().unwrap()) < 1.5, "{}", far(&was, &n.base_path().unwrap()));
    }
    #[test]
    fn hand_drawn_shapes_become_regular() {
        let o = Opts { shapes: true, ..NONE };
        let name = |n: Node, o: Opts| { let (r, n) = run(n, o); (r.shapes.first().copied(), n) };
        // cerchio tremolante, un po' schiacciato, che non si chiude o che passa oltre l'inizio
        for (over, sq) in [(TAU * 0.97, 1.), (TAU * 1.03, 1.04), (TAU, 0.95)] {
            let (r, n) = name(hand(|a| Point::new(500. + 150. * a.cos(), 500. + 150. * sq * a.sin()), 3., over), o);
            assert_eq!(r, Some("ui.tidy_circle"), "{over} {sq}");
            assert!(matches!(n.kind, Kind::Ellipse { cx, cy, rx, ry, .. } if rx == ry && (rx - 150.).abs() < 7. && (cx - 500.).abs() < 6. && (cy - 500.).abs() < 6.), "{:?}", n.kind);
        }
        let e = |a: f64| Point::new(500., 500.) + turn(Vec2::new(200. * a.cos(), 90. * a.sin()), 0.6);
        let (r, n) = name(hand(e, 3., TAU), o);
        assert_eq!(r, Some("ui.tidy_ellipse"));
        assert!(far(&n.base_path().unwrap(), &Ideal::Ellipse(Point::new(500., 500.), 200., 90., 0.6).path().bez()) < 7.);
        // poligoni a mano libera: si riconosce il numero di lati
        for (n, k) in [(3, "ui.tidy_poly3"), (5, "ui.tidy_poly5"), (6, "ui.tidy_poly6"), (8, "ui.tidy_poly8"), (4, "ui.tidy_square")] {
            let v = ngon(n, 160., 0.3);
            let f = around(v.clone());
            let (r, m) = name(hand(|a| f(a / TAU), 2.5, TAU), o);
            assert_eq!(r, Some(k), "{n} lati");
            let mut b = BezPath::new();
            b.move_to(v[0]); v[1..].iter().for_each(|p| b.line_to(*p)); b.close_path();
            assert!(far(&m.base_path().unwrap(), &b) < 10., "{n}: {}", far(&m.base_path().unwrap(), &b));
        }
        let f = around([(300., 300.), (700., 300.), (700., 480.), (300., 480.)].map(Point::from).to_vec());
        assert!(matches!(name(hand(|a| f(a / TAU), 2.5, TAU), o), (Some("ui.tidy_rect"), _)));
        // con la penna: esagono quasi regolare, quadrilatero quasi rettangolo
        let six: Vec<(f64, f64)> = ngon(6, 100., 0.).iter().enumerate().map(|(i, p)| (p.x + [2., -3., 1., 3., -2., 0.][i], p.y + [-2., 1., 3., -1., 2., -3.][i])).collect();
        let (r, n) = name(poly(&six), o);
        assert!(r == Some("ui.tidy_poly6") && matches!(n.kind, Kind::Star { n: 6, poly: true, .. }), "{:?}", n.kind);
        assert_eq!(name(poly(&[(0., 0.), (202., 3.), (200., 100.), (-1., 98.)]), o).0, Some("ui.tidy_rect"));
        // gli angoli arrotondati restano arrotondati, che il lato sia tracciato o fatto a mano
        let Kind::Path(mut k) = node(Kind::Path(bez_to_subs(&round_rect(Rect::new(0., 0., 300., 200.), 30., 0.01)))).kind else { panic!() };
        k[0].nodes[0].shift(Vec2::new(0., 2.)); k[0].nodes[3].shift(Vec2::new(-1.5, 0.));
        assert!(matches!(run(node(Kind::Path(k)), Opts { axes: true, ..o }).1.kind, Kind::Rect { w, h, r, .. } if (w - 300.).abs() < 3. && (h - 200.).abs() < 3. && (r - 30.).abs() < 4.));
        let v = geom::flatten(&round_rect(Rect::new(300., 300., 700., 560.), 70., 0.01), 0.1)[0].0.clone();
        let f = around(v);
        assert!(matches!(run(hand(|a| f(a / TAU), 2.5, TAU), Opts { axes: true, ..o }).1.kind, Kind::Rect { w, h, r, .. } if (w - 400.).abs() < 9. && (h - 260.).abs() < 9. && (r - 70.).abs() < 14.));
        // linea a mano
        let (r, n) = name(hand(|a| Point::new(100. + a * 100., 300. + a * 40.), 1.5, TAU), o);
        assert!(r == Some("ui.tidy_line") && count(&n) == 2);
        // con le figure degli strumenti: quasi quadrato, quasi cerchio
        assert!(matches!(run(node(Kind::Rect { x: 10., y: 20., w: 100., h: 102., r: 5. }), o).1.kind, Kind::Rect { x, y, w, h, r } if w == h && w == 101. && x == 9.5 && y == 20.5 && r == 5.));
        assert!(matches!(run(node(Kind::Ellipse { cx: 10., cy: 20., rx: 100., ry: 97., arc: None }), o).1.kind, Kind::Ellipse { rx, ry, .. } if rx == ry));
    }
    #[test]
    fn deliberate_shapes_are_left_alone() {
        let o = Opts { nodes: false, context: false, ..Default::default() };
        let round = |r: f64| node(Kind::Path(bez_to_subs(&round_rect(Rect::new(0., 0., 300., 200.), r, 0.01))));
        let mut heart = BezPath::new();
        heart.move_to((100., 180.)); heart.curve_to((0., 100.), (20., 20.), (100., 60.)); heart.curve_to((180., 20.), (200., 100.), (100., 180.)); heart.close_path();
        let e = |a: f64| 1. + 0.09 * (-((a - PI) / 0.12).powi(2)).exp() + 0.09 * (-((a - 0.5) / 0.12).powi(2)).exp();
        let lemon = hand(|a| Point::new(500. + 180. * e(a) * a.cos(), 500. + 130. * e(a) * a.sin()), 0., TAU);
        let star: Vec<(f64, f64)> = (0..10).map(|i| { let a = TAU * i as f64 / 10. - FRAC_PI_2; let r = if i % 2 == 0 { 100. } else { 45. }; (r * a.cos(), r * a.sin()) }).collect();
        for (k, n) in [round(20.), round(6.), node(Kind::Path(bez_to_subs(&heart))), poly(&star), poly(&[(0., 0.), (200., 0.), (150., 100.), (50., 100.)]), poly(&[(0., 0.), (100., 0.), (100., 100.), (50., 100.), (50., 50.), (0., 50.)]),
            node(Kind::Rect { x: 0., y: 0., w: 100., h: 80., r: 0. }), node(Kind::Ellipse { cx: 0., cy: 0., rx: 100., ry: 70., arc: None }), node(Kind::Path(vec![ops::four_nodes(0., 0., 80., 80.)])),
            hand(|a| Point::new(100. + a * 100., 300. + (a / 2.).sin() * 90.), 0., TAU),
            // una stella con tante punte: le direzioni cambiano poco a poco
            poly(&(0..61).map(|i| { let a = TAU * (i * 24) as f64 / 61.; (200. * a.cos(), 200. * a.sin()) }).collect::<Vec<_>>()), lemon].into_iter().enumerate() {
            let was = n.kind.clone();
            let (r, n) = run(n, o);
            assert!(r.is_empty() && n.kind == was, "{k}: {r:?}");
        }
    }
    /// Più contorni in un solo oggetto.
    fn join(v: Vec<Node>) -> Node { node(Kind::Path(v.into_iter().flat_map(|n| match n.kind { Kind::Path(s) => s, _ => vec![] }).collect())) }
    #[test]
    fn every_outline_on_its_own() {
        // formaggio esagonale coi buchi, tutto a mano; un buco è a goccia e resta com'è
        let six = around(ngon(6, 300., 0.02));
        let mut drop = BezPath::new();
        drop.move_to((500., 640.)); drop.curve_to((560., 700.), (550., 740.), (500., 740.)); drop.curve_to((450., 740.), (440., 700.), (500., 640.)); drop.close_path();
        let holes = [(400., 420., 40.), (590., 400., 62.), (480., 560., 34.), (640., 560., 45.)];
        let mut v = vec![hand(|a| six(a / TAU), 4., TAU)];
        for (x, y, r) in holes { v.push(hand(|a| Point::new(x + r * (-a).cos(), y + r * 0.97 * (-a).sin()), 1., TAU * 0.99)) }
        v.push(node(Kind::Path(bez_to_subs(&drop))));
        let n = join(v);
        let Kind::Path(was) = n.kind.clone() else { panic!() };
        let (r, n) = run(n, Opts { context: false, ..Default::default() });
        assert_eq!(r.shapes, ["ui.tidy_poly6", "ui.tidy_circle", "ui.tidy_circle", "ui.tidy_circle", "ui.tidy_circle"]);
        let Kind::Path(now) = &n.kind else { panic!() };
        assert_eq!(now.iter().map(|s| s.nodes.len()).collect::<Vec<_>>(), [6, 4, 4, 4, 4, 2]);
        for (i, (x, y, r)) in holes.into_iter().enumerate() {
            let b = now[i + 1].bez();
            assert!((b.bounding_box().center() - Point::new(x, y)).hypot() < r * 0.06 && (b.area().abs() - PI * r * r).abs() < PI * r * r * 0.1);
        }
        // nessun buco si riempie: i versi restano quelli
        for (a, b) in was.iter().zip(now) { assert!(a.bez().area() * b.bez().area() > 0.) }
        // un contorno storto non blocca gli altri: fuori un trapezio con la base storta, dentro un quasi quadrato
        let (r, n) = run(join(vec![poly(&[(0., 0.), (400., 4.), (300., 200.), (100., 200.)]), poly(&[(180., 80.), (180., 121.), (220., 120.), (221., 80.)])]), Opts { context: false, ..Default::default() });
        let p = crate::constraints::points(&n);
        assert!(r.shapes == ["ui.tidy_square"] && r.axes >= 1 && p[0].y == p[1].y, "{r:?} {p:?}");
    }
    #[test]
    fn zigzag_edges_survive() {
        let o = Opts { nodes: true, shapes: true, ..NONE };
        let ring = |n: usize, deep: f64| (0..2 * n).map(|i| { let a = PI * i as f64 / n as f64; let r = if i % 2 == 0 { 200. } else { 200. * (1. - deep) }; (r * a.cos(), r * a.sin()) }).collect::<Vec<_>>();
        // sotto una certa profondità le punte interne sono in linea con le altre, e la figura è davvero un poligono regolare
        // denti da una spezzata, sul perimetro di un poligono qualsiasi
        let saw = |v: &[Point], step: f64, deep: f64| { let a = geom::Arc1::new(v, true); let n = (a.len() / step) as usize; (0..n * 2).map(|i| { let (p, t) = a.at(a.len() * i as f64 / (n * 2) as f64); let q = if i % 2 == 0 { p } else { let u = t; p + Vec2::new(-u.y, u.x) * deep }; (q.x, q.y) }).collect::<Vec<_>>() };
        let rect = [(0., 0.), (400., 0.), (400., 250.), (0., 250.)].map(Point::from);
        let open = |v: Vec<(f64, f64)>| node(Kind::Path(vec![SubPath { nodes: v.into_iter().map(|p| PNode::corner(p.into())).collect(), closed: false }]));
        let wave = |n: f64, deep: f64| hand(|a| { let r = 200. * (1. + deep * (n * a).sin()); Point::new(500. + r * a.cos(), 500. + r * a.sin()) }, 0., TAU);
        let mut v = vec![];
        for n in [8, 12, 24, 60, 120] { for d in [0.02, 0.04, 0.08, 0.2] { if d > 1.5 * (1. - (PI / n as f64).cos()) { v.push((format!("tondo {n} {d}"), poly(&ring(n, d)))) } } }
        for (s, d) in [(10., 3.), (20., 6.), (40., 10.)] { v.push((format!("rettangolo {s}"), poly(&saw(&rect, s, d)))); v.push((format!("esagono {s}"), poly(&saw(&ngon(6, 200., 0.), s, d)))); }
        v.push(("linea a sega".into(), open((0..40).map(|i| (i as f64 * 10., if i % 2 == 0 { 0. } else { 2. })).collect())));
        for (n, d) in [(12., 0.03), (24., 0.03), (30., 0.05)] { v.push((format!("onda {n}"), wave(n, d))) }
        let mut bad = vec![];
        for (name, n) in v {
            let (was, k) = (n.base_path().unwrap(), count(&n));
            let (r, n) = run(n, o);
            if !r.shapes.is_empty() { bad.push(format!("{name}: {:?}", r.shapes)); continue }
            assert!(far(&was, &n.base_path().unwrap()) < 0.6, "{name}");
            if !name.starts_with("onda") { assert_eq!(count(&n), k, "{name}") }
        }
        assert!(bad.is_empty(), "{bad:?}");
        // zigzag fuori, buchi tondi dentro: ognuno per sé
        let hole = |x: f64, y: f64| hand(|a| Point::new(x + 40. * a.cos(), y + 40. * a.sin()), 1., TAU * 0.98);
        let (r, n) = run(join(vec![poly(&ring(40, 0.05)), hole(-60., 0.), hole(70., 20.)]), Opts { context: false, ..Default::default() });
        assert_eq!(r.shapes, ["ui.tidy_circle"; 2]);
        let Kind::Path(k) = &n.kind else { panic!() };
        assert_eq!(k.iter().map(|s| s.nodes.len()).collect::<Vec<_>>(), [80, 4, 4]);
        // nodi in più sui denti: se ne vanno solo quelli
        let v = ring(16, 0.12);
        let more: Vec<(f64, f64)> = v.iter().enumerate().flat_map(|(i, a)| { let b = v[(i + 1) % v.len()]; [*a, (a.0 * 0.6 + b.0 * 0.4, a.1 * 0.6 + b.1 * 0.4)] }).collect();
        assert_eq!(count(&run(poly(&more), o).1), 32);
    }
    #[test]
    fn sides_straighten() {
        let o = Opts { axes: true, ..NONE };
        let pts = |n: &Node| crate::constraints::points(n);
        let (r, n) = run(poly(&[(0., 0.), (300., 5.), (298., 200.), (150., 260.), (3., 203.)]), o);
        let p = pts(&n);
        assert_eq!(r.axes, 3);
        assert!(p[0].y == p[1].y && p[1].x == p[2].x && p[4].x == p[0].x && (p[3] - Point::new(150., 260.)).hypot() < 1e-9, "{p:?}");
        // troppo storto per la soglia, poi no
        let q = poly(&[(0., 0.), (300., 26.), (100., 200.)]);
        assert!(run(q.clone(), o).0.is_empty());
        assert_eq!(run(q, Opts { angle: 6., ..o }).0.axes, 1);
        // linea singola, e con le maniglie sulla retta
        let mut s = SubPath { nodes: vec![PNode::corner(Point::new(10., 10.)), PNode::corner(Point::new(12., 400.))], closed: false };
        s.nodes[0].hout = s.nodes[0].p.lerp(s.nodes[1].p, 0.3);
        s.nodes[1].hin = s.nodes[0].p.lerp(s.nodes[1].p, 0.6);
        let (_, n) = run(node(Kind::Path(vec![s])), o);
        let Kind::Path(s) = &n.kind else { panic!() };
        assert!([s[0].nodes[0].p, s[0].nodes[0].hout, s[0].nodes[1].hin, s[0].nodes[1].p].iter().all(|p| (p.x - 11.).abs() < 1e-9), "{s:?}");
        // figure ruotate di poco: si gira l'oggetto, senza toccarne la forma
        for k in [Kind::Rect { x: 0., y: 0., w: 200., h: 90., r: 8. }, Kind::Star { cx: 0., cy: 0., n: 6, r1: 80., r2: 40., rot: 0.03, poly: true }] {
            let mut n = node(k.clone());
            n.xf = Affine::translate((400., 300.)) * Affine::rotate(-0.01 - FRAC_PI_2 * 2.);
            let (r, n) = run(n, o);
            assert!(r.axes == 1 && n.kind == k);
            let w = n.xf * n.base_path().unwrap();
            assert!(w.segments().any(|s| off_axis((s.end() - s.start()).atan2()).abs() < 1e-9 && (s.end() - s.start()).hypot() > 50.));
        }
        // un cerchio fatto di tanti trattini resta tondo
        let c: Vec<(f64, f64)> = (0..90).map(|i| { let a = TAU * i as f64 / 90.; (100. * a.cos(), 100. * a.sin()) }).collect();
        assert!(run(poly(&c), Opts { axes: true, parallel: true, ..NONE }).0.is_empty());
    }
    #[test]
    fn almost_parallel_sides() {
        let o = Opts { parallel: true, ..NONE };
        let way = |p: &[Point], a: usize, b: usize| (p[b] - p[a]).atan2().rem_euclid(PI);
        let (r, n) = run(poly(&[(0., 0.), (300., 60.), (320., 200.), (22., 146.)]), o);
        let p = crate::constraints::points(&n);
        assert_eq!(r.parallel, 4);
        assert!((way(&p, 0, 1) - way(&p, 2, 3)).abs() < 1e-9 && (way(&p, 1, 2) - way(&p, 3, 0)).abs() < 1e-9, "{p:?}");
        // un trapezio voluto non cambia
        assert!(run(poly(&[(0., 0.), (300., 60.), (320., 260.), (22., 146.)]), Opts { angle: 2., ..o }).0.is_empty());
        // con gli assi accesi comanda l'asse
        let (r, n) = run(poly(&[(0., 0.), (300., 8.), (320., 200.), (22., 184.)]), Opts { axes: true, parallel: true, ..NONE });
        let p = crate::constraints::points(&n);
        assert!(r.axes >= 1 && p[0].y == p[1].y, "{r:?} {p:?}");
        // rete: i lati in comune restano in comune
        let (mut d, v) = doc(vec![poly(&[(0., 0.), (100., 1.), (101., 100.), (0., 99.)]), poly(&[(100., 1.), (200., 0.), (200., 100.), (101., 100.)])]);
        let id = ops::network(&mut d, &v).unwrap();
        let k = |d: &Doc| match &d.node(id).unwrap().kind { Kind::Net(n) => (n.verts.len(), n.faces.len()), _ => panic!() };
        let was = k(&d);
        assert!(tidy(&mut d, id, &Opts { axes: true, parallel: true, ..NONE }).unwrap().axes > 3);
        assert_eq!(k(&d), was);
    }
    #[test]
    fn everything_at_once_and_in_context() {
        let all = Opts::default();
        // un cerchio quasi appoggiato al muro ci arriva intero, e resta un cerchio
        let wall = node(Kind::Rect { x: 0., y: 0., w: 100., h: 600., r: 0. });
        let (mut d, v) = doc(vec![wall, node(Kind::Ellipse { cx: 151.2, cy: 300., rx: 50., ry: 50.5, arc: None })]);
        let r = tidy(&mut d, v[1], &all).unwrap();
        assert!(r.shapes == ["ui.tidy_circle"] && r.points.len() == 1);
        assert!(matches!(d.node(v[1]).unwrap().kind, Kind::Ellipse { rx, ry, .. } if rx == ry));
        assert!((ops::world_bounds(&d, v[1]).unwrap().x0 - 100.).abs() < 1e-6);
        // tetto storto, con un nodo di troppo, staccato di poco dalla casa: in un gruppo ruotato
        let mut roof = poly(&[(520.3, 299.5), (650., 209.), (765., 130.), (1009.6, 300.6)]);
        let Kind::Path(s) = &mut roof.kind else { panic!() };
        s[0].nodes[1].p = s[0].nodes[0].p.lerp(s[0].nodes[2].p, 0.5);
        s[0].nodes[1] = PNode::corner(s[0].nodes[1].p);
        let id = roof.id;
        let turned = Affine::rotate(0.4);
        roof.xf = turned.inverse();
        let mut g = Node::group("g", vec![roof.into()], false);
        g.xf = turned;
        let (mut d, _) = doc(vec![node(Kind::Rect { x: 520., y: 300., w: 490., h: 700., r: 0. }), g]);
        let r = tidy(&mut d, id, &all).unwrap();
        let w = d.world(id);
        let p: Vec<Point> = crate::constraints::points(d.node(id).unwrap()).into_iter().map(|p| w * p).collect();
        assert!(r.nodes.len() == 1 && p.len() == 3 && (p[0] - Point::new(520., 300.)).hypot() < 1e-6 && (p[2] - Point::new(1010., 300.)).hypot() < 1e-6, "{r:?} {p:?}");
        // un vincolo lega i nodi: non si tolgono
        let (mut d, v) = doc(vec![poly(&[(0., 0.), (50., 0.), (100., 0.), (100., 90.)])]);
        d.constraints.push(crate::constraints::Constraint { id: new_id(), kind: crate::constraints::CKind::Fixed(crate::constraints::PRef { node: v[0], i: 2 }, Point::new(100., 0.)) });
        assert!(tidy(&mut d, v[0], &all).unwrap().nodes.is_empty());
        // figure degeneri e oggetti senza nodi
        for n in [poly(&[(0., 0.), (0., 0.), (0., 0.)]), poly(&[(5., 5.), (5., 5.)]), poly(&[(0., 0.), (10., 0.)]), node(Kind::Path(vec![])), node(Kind::Rect { x: 0., y: 0., w: 0., h: 0., r: 0. })] {
            let (mut d, v) = doc(vec![n]);
            let _ = tidy(&mut d, v[0], &all);
        }
        let (mut d, v) = doc(vec![crate::demo::text("ciao", 0., 0., 20., 400, Color::black())]);
        assert_eq!(tidy(&mut d, v[0], &all), Err(flush::SHAPE));
        assert_eq!(Opts::read(&Opts { off: 7.5, axes: false, ..all }.write()), Some(Opts { off: 7.5, axes: false, ..all }));
    }
    #[test]
    fn standard_takes_the_whole_drawing() {
        // un occhio in tre tracciati separati, disegnati un po' storti
        let eye = || ["M30 203C110 90 285 95 370 199C290 310 105 305 30 203Z", "M122 198C126 148 160 124 201 123C250 126 274 155 277 203C272 245 243 276 199 274C152 276 126 248 122 198Z", "M166 199C168 180 183 167 199 165C220 167 233 182 235 202C231 221 217 233 198 234C180 233 168 219 166 199Z"].map(|d| node(Kind::Path(bez_to_subs(&BezPath::from_svg(d).unwrap()))));
        let o = Opts { standard: true, ..Default::default() };
        let line = node(Kind::Path(bez_to_subs(&BezPath::from_svg("M900 900L950 910").unwrap())));
        let (mut d, v) = doc(eye().into_iter().chain([line]).collect());
        let was = d.node(v[3]).unwrap().clone();
        // senza sceglierli insieme cambia solo quello cliccato
        let (r, ids) = tidy_at(&mut d.clone(), v[1], &[], &o).unwrap();
        assert!(ids == [v[1]] && r.standard.0 == 1);
        let mut a = d.clone();
        let (r, ids) = tidy_at(&mut a, v[1], &v, &o).unwrap();
        assert_eq!((r.standard, ids.len()), ((3, 2, 2), 4), "{}", r.text());
        let mid = |d: &Doc, i: usize| ops::world_bounds(d, v[i]).unwrap().center();
        assert!((mid(&a, 0) - mid(&a, 1)).hypot() < 1e-6 && (mid(&a, 1) - mid(&a, 2)).hypot() < 1e-6);
        assert_eq!(a.node(v[3]).unwrap().kind, was.kind);
        // in un gruppo, anche spostato e ingrandito, basta cliccarne uno
        let g = ops::group(&mut d, &v[..3], false).unwrap();
        ops::transform(&mut d, &[g], Affine::translate((50., 20.)) * Affine::scale(2.));
        let (r, ids) = tidy_at(&mut d, v[2], &[], &o).unwrap();
        assert_eq!((r.standard, ids.len()), ((3, 2, 2), 3));
        assert!((mid(&d, 0) - mid(&d, 2)).hypot() < 1e-6 && (mid(&d, 0) - Point::new(450., 420.)).hypot() < 8.);
        assert!(tidy_at(&mut d, v[2], &[], &o).unwrap().0.is_empty());
        // le impostazioni salvate prima di questa casella si leggono ancora
        assert_eq!(Opts::read("1 1 1 1 1 6 3 2"), Some(Opts::default()));
        assert_eq!(Opts::read(&o.write()), Some(o));
    }
}
