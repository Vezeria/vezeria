//! Valuta il documento in una lista di comandi di disegno comune a schermo, PNG, PDF e SVG.
//! Gira in un thread separato e in parallelo: l'interfaccia non si blocca.
use crate::color::{b8, proofed, Proof};
use crate::geom::{self, Op};
use crate::model::*;
use crate::nodes::Item;
use kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};
use lyon_tessellation as lyon;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Mesh {
    pub v: Vec<[f32; 2]>,
    pub i: Vec<u32>,
}
pub struct Tex {
    pub w: u32,
    pub h: u32,
    /// RGBA non premoltiplicato
    pub px: Vec<u8>,
}
#[derive(Clone)]
pub struct Draw {
    pub path: Arc<BezPath>,
    pub mesh: Arc<Mesh>,
    pub bb: Rect,
    pub xf: Affine,
    pub paint: Paint,
    /// immagine e rettangolo locale che copre
    pub tex: Option<(Arc<Tex>, Rect)>,
    pub alpha: f32,
    pub overprint: bool,
    pub evenodd: bool,
    /// tracciato e contorno d'origine, quando esprimibili nei formati di uscita
    pub src: Option<(Arc<BezPath>, Stroke)>,
}
#[derive(Clone, Default)]
pub struct Layer {
    pub opacity: f32,
    pub mode: BlendMode,
    pub blur: f64,
    pub shadow: Option<Shadow>,
    pub clip: Option<(Arc<BezPath>, Arc<Mesh>, Affine)>,
}
#[derive(Clone)]
pub enum Cmd {
    Draw(Draw),
    Push(Layer),
    Pop,
}
#[derive(Default)]
pub struct Scene {
    pub cmds: Vec<Cmd>,
    pub proof: Proof,
    /// intervallo di comandi di ogni livello principale
    pub layers: Vec<(String, std::ops::Range<usize>)>,
}
type CacheMap = HashMap<(usize, i32), (Arc<Node>, Arc<Vec<Cmd>>, u32)>;
#[derive(Default)]
pub struct Cache {
    map: Mutex<CacheMap>,
    /// motivi con cui è stata riempita: se cambiano, va svuotata
    pats: Mutex<Vec<Pattern>>,
    gen: std::sync::atomic::AtomicU32,
}
impl Cache {
    pub fn clear(&self) {
        self.map.lock().unwrap().clear();
    }
}
pub struct Ctx<'a> {
    pub doc: &'a Doc,
    pub zoom: f64,
    /// sullo schermo, mentre si lavora: la rapidità conta più della finezza dei campi di colore
    pub live: bool,
    pub proof: Proof,
    pub cache: &'a Cache,
    /// motivi in corso di disegno: uno che contiene sé stesso si ferma qui
    pub busy: Vec<Id>,
    /// il formato di uscita sa ripetere i motivi da solo: quelli fittissimi restano tali
    pub native: bool,
}
impl<'a> Ctx<'a> {
    pub fn new(doc: &'a Doc, zoom: f64, proof: Proof, cache: &'a Cache) -> Ctx<'a> {
        Ctx { doc, zoom, proof, cache, busy: vec![], native: false, live: false }
    }
}

pub fn tessellate(b: &BezPath, evenodd: bool, tol: f64) -> Mesh {
    if b.elements().len() < 3 {
        return Mesh::default();
    }
    let mut pb = lyon::path::Path::builder();
    let p = |p: Point| lyon::math::point(p.x as f32, p.y as f32);
    let mut open = false;
    for e in b.elements() {
        use kurbo::PathEl::*;
        match *e {
            MoveTo(a) => {
                if open {
                    pb.end(true);
                }
                pb.begin(p(a));
                open = true;
            }
            LineTo(a) if open => drop(pb.line_to(p(a))),
            QuadTo(a, c) if open => drop(pb.quadratic_bezier_to(p(a), p(c))),
            CurveTo(a, c, d) if open => drop(pb.cubic_bezier_to(p(a), p(c), p(d))),
            ClosePath if open => {
                pb.end(true);
                open = false;
            }
            _ => {}
        }
    }
    if open {
        pb.end(true);
    }
    let mut geo: lyon::VertexBuffers<[f32; 2], u32> = lyon::VertexBuffers::new();
    let o = lyon::FillOptions::tolerance(tol as f32)
        .with_fill_rule(if evenodd { lyon::FillRule::EvenOdd } else { lyon::FillRule::NonZero });
    let _ = lyon::FillTessellator::new().tessellate_path(
        &pb.build(), &o,
        &mut lyon::BuffersBuilder::new(&mut geo, |v: lyon::FillVertex| v.position().to_array()),
    );
    Mesh { v: geo.vertices, i: geo.indices }
}

/// Contorno del nodo in coordinate locali, effetti compresi.
pub fn node_path(doc: &Doc, n: &Node) -> Option<BezPath> {
    let b = match &n.kind {
        Kind::Text(t) => {
            crate::text::outline(t, text_guide(doc, n, t).as_ref())
        }
        Kind::Net(net) => {
            let mut b = BezPath::new();
            net.faces.iter().filter(|f| f.paint.is_some()).for_each(|f| b.extend(net.face_path(f).elements().iter().copied()));
            return Some(b);
        }
        Kind::Image(i) => Rect::new(0., 0., i.w as f64, i.h as f64).to_path(0.1),
        _ => n.base_path()?,
    };
    let b = if n.corners.r > 0. { geom::round_corners(&b, n.corners.r, n.corners.which) } else { b };
    Some(n.effects.iter().fold(b, |b, e| geom::apply_effect(&b, e)))
}
/// Un testo con aspetti diversi, diviso in parti: tracciato e aspetto proprio, se ce l'ha.
fn text_pieces(doc: &Doc, n: &Node) -> Option<Vec<(BezPath, Option<Style>)>> {
    let Kind::Text(t) = &n.kind else { return None };
    if t.runs.iter().all(|r| r.f.style.is_none()) { return None }
    let l = crate::text::layout(t, text_guide(doc, n, t).as_ref());
    let mut v: Vec<(BezPath, Option<Style>)> = vec![];
    for (r, b) in &l.pieces {
        let st = t.runs.get(*r).and_then(|r| r.f.style.clone());
        // tratti con lo stesso aspetto restano un tracciato solo
        match v.iter_mut().find(|p| p.1 == st) { Some(p) => p.0.extend(b.elements().iter().copied()), None => v.push((b.clone(), st)) }
    }
    if n.corners.r > 0. { v.iter_mut().for_each(|p| p.0 = geom::round_corners(&p.0, n.corners.r, n.corners.which)) }
    for e in &n.effects {
        // gli effetti si misurano sul testo intero, non parola per parola
        let r = v.iter().filter(|p| !p.0.elements().is_empty()).map(|p| p.0.bounding_box()).reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO);
        v.iter_mut().for_each(|p| p.0 = geom::apply_effect_in(&p.0, e, r));
    }
    Some(v)
}
fn text_guide(doc: &Doc, n: &Node, t: &Text) -> Option<BezPath> {
    let (m, a) = doc.find(t.on_path?)?;
    Some((doc.world(n.id).inverse() * a * m.xf) * m.base_path()?)
}
/// Composizione di un testo o del titolo di un grafico, con la trasformazione verso le coordinate dell'oggetto.
pub fn text_layout(doc: &Doc, n: &Node) -> Option<(Arc<crate::text::Layout>, Affine)> {
    match &n.kind {
        Kind::Text(t) => Some((crate::text::layout(t, text_guide(doc, n, t).as_ref()), Affine::IDENTITY)),
        Kind::Chart(c) => Some((crate::text::layout(&c.title, None), Affine::translate(c.title_at().to_vec2()))),
        _ => None,
    }
}
/// Ingombro geometrico locale (senza contorni).
pub fn local_bounds(doc: &Doc, n: &Node) -> Rect {
    fn rec(doc: &Doc, n: &Node, d: u32) -> Option<Rect> {
        if d > 30 {
            return None;
        }
        if let Some(c) = n.crop {
            return Some(c);
        }
        let u = |a: Option<Rect>, b: Option<Rect>| match (a, b) {
            (Some(a), Some(b)) => Some(a.union(b)),
            (a, b) => a.or(b),
        };
        let ch = |c: &Node| rec(doc, c, d + 1).map(|r| c.xf.transform_rect_bbox(r));
        match &n.kind {
            Kind::Group { children, clip: true, .. } if !children.is_empty() => ch(children.last().unwrap()),
            Kind::Group { children, .. } => children.iter().map(|c| ch(c)).fold(None, u),
            Kind::Blend { a, b, .. } => u(ch(a), ch(b)),
            Kind::Clone(id) => doc.node(*id).and_then(ch),
            Kind::Graph(g) => g.eval(&|id| obj_items(doc, id)).iter().map(|i| Some(path_bbox(&i.path))).fold(None, u),
            Kind::Text(t) if t.box_w.is_some() && t.on_path.is_none() && n.effects.is_empty() => {
                let r = path_bbox(&node_path(doc, n)?);
                let w = t.box_w.unwrap();
                Some(match t.dir {
                    Dir::Horizontal => Rect::new(0., 0., w, r.y1.max(t.size)),
                    Dir::Rl => Rect::new(r.x0.min(-t.size), 0., 0., w),
                    Dir::Lr => Rect::new(0., 0., r.x1.max(t.size), w),
                })
            }
            Kind::Net(net) => Some(path_bbox(&net.edges_path())),
            Kind::Chart(c) => Some(c.frame()),
            _ => {
                let b = node_path(doc, n)?;
                (!b.elements().is_empty()).then(|| b.bounding_box())
            }
        }
    }
    rec(doc, n, 0).unwrap_or(Rect::ZERO)
}
/// Un grafo può ripetere questo oggetto? Immagini, grafici e ritagli no.
pub fn repeatable(n: &Node) -> bool {
    match &n.kind {
        Kind::Group { children, clip, layer, .. } => !clip && !layer && children.iter().any(|c| repeatable(c)),
        Kind::Net(_) | Kind::Text(_) => true,
        _ => n.base_path().is_some(),
    }
}
/// Tracciati e aspetto di tutto ciò che c'è in un oggetto, dal basso in alto; `w` porta alle coordinate volute.
pub fn looks(doc: &Doc, n: &Node, w: Affine) -> Vec<Item> {
    fn rec(doc: &Doc, n: &Node, w: Affine, alpha: f32, out: &mut Vec<Item>) {
        if !repeatable(n) { return }
        let a = alpha * n.opacity;
        let mut put = |b: BezPath, s: &Style| {
            let mut s = crate::ops::moved_style(s, w);
            s.iter_mut().for_each(|s| s.opacity *= a);
            if !b.elements().is_empty() { out.push(Item { path: w * b, color: None, style: Some(s) }) }
        };
        match &n.kind {
            Kind::Group { children, .. } => for c in children.iter().filter(|c| c.visible) { rec(doc, c, w * c.xf, a, out) },
            Kind::Net(net) => {
                for f in &net.faces { if let Some(p) = &f.paint { put(net.face_path(f), &vec![AppItem::fill(p.clone())]) } }
                let lines: Style = n.style.iter().filter(|s| matches!(s.look, Look::Stroke(_))).cloned().collect();
                if !lines.is_empty() { put(net.edges_path(), &lines) }
            }
            _ => match text_pieces(doc, n) {
                Some(v) => for (b, s) in v { put(b, s.as_ref().unwrap_or(&n.style)) },
                None => if let Some(b) = node_path(doc, n) { put(b, &n.style) },
            },
        }
    }
    let mut v = vec![];
    rec(doc, n, w, 1., &mut v);
    v
}
/// Pezzi di un oggetto del documento, come si vede, centrati sull'origine: li usano i grafi procedurali.
pub fn obj_items(doc: &Doc, id: Id) -> Option<Vec<Item>> {
    let n = doc.node(id)?;
    let mut v = looks(doc, n, doc.world(id));
    let c = v.iter().map(|i| path_bbox(&i.path)).reduce(|a, b| a.union(b))?.center().to_vec2();
    let a = Affine::translate(-c);
    for i in &mut v {
        i.path = a * std::mem::take(&mut i.path);
        i.style = i.style.take().map(|s| crate::ops::moved_style(&s, a));
    }
    Some(v)
}

/// Texture di un riempimento non esprimibile come semplice gradiente. `res`: pixel per unità richiesti da schermo, immagine o stampa.
pub fn paint_tex(p: &Paint, r: Rect, proof: &Proof, res: f64) -> Option<(Arc<Tex>, Rect)> {
    let r = r.inflate(r.width() * 0.01 + 0.01, r.height() * 0.01 + 0.01);
    let m = r.width().max(r.height()).max(1e-6);
    let size = |max: f64| (((r.width() / m * max).ceil() as usize).max(4), ((r.height() / m * max).ceil() as usize).max(4));
    let (w, h, px) = match p {
        Paint::Solid(_) | Paint::Pattern { .. } => return None,
        Paint::Grad { stops, .. } => {
            let (w, h) = size((m * res).clamp(512., 2048.));
            let st: Vec<(f32, [f32; 4])> = stops.iter().map(|s| (s.t, proofed(&s.color, proof))).collect();
            let px = (0..h).into_par_iter().flat_map_iter(|y| {
                let st = &st;
                (0..w).flat_map(move |x| {
                    let q = Point::new(r.x0 + (x as f64 + 0.5) / w as f64 * r.width(), r.y0 + (y as f64 + 0.5) / h as f64 * r.height());
                    grad_at(p, st, q).map(b8)
                })
            }).collect();
            (w, h, px)
        }
        Paint::Freeform(pts) => {
            let (w, h) = size((m * res / 2.).clamp(160., 640.));
            let c: Vec<(Point, [f32; 4])> = pts.iter().map(|p| (p.0, proofed(&p.1, proof))).collect();
            let px = (0..h).into_par_iter().flat_map_iter(|y| {
                let c = &c;
                (0..w).flat_map(move |x| {
                    let q = Point::new(r.x0 + (x as f64 + 0.5) / w as f64 * r.width(), r.y0 + (y as f64 + 0.5) / h as f64 * r.height());
                    let (mut s, mut a) = (0f64, [0f64; 4]);
                    for (p, c) in c {
                        let d = (*p - q).hypot2() / (m * m);
                        let k = 1. / (d * d + 1e-7);
                        s += k;
                        (0..4).for_each(|i| a[i] += c[i] as f64 * k);
                    }
                    a.map(|v| b8((v / s) as f32))
                })
            }).collect();
            (w, h, px)
        }
        Paint::Diffusion(cs) => {
            let (w, h) = size((m * res).clamp(360., 1600.));
            (w, h, diffuse(cs, r, w, h, proof))
        }
    };
    Some((Arc::new(Tex { w: w as u32, h: h as u32, px }), r))
}
fn grad_at(p: &Paint, st: &[(f32, [f32; 4])], q: Point) -> [f32; 4] {
    let Paint::Grad { kind, p0, p1, ratio, spread, focus, .. } = p else { return [0.; 4] };
    let d = *p1 - *p0;
    let l2 = d.hypot2().max(1e-12);
    let v = q - *p0;
    let mut t = match kind {
        GradKind::Linear => v.dot(d) / l2,
        GradKind::Radial => radial_at(Vec2::new(v.dot(d) / l2, d.cross(v) / l2 / ratio.max(1e-6)), inside(*focus)),
        GradKind::Conic => (d.cross(v).atan2(d.dot(v)) / std::f64::consts::TAU).rem_euclid(1.),
    } as f32;
    t = match spread {
        Spread::Pad => t.clamp(0., 1.),
        Spread::Repeat => t.rem_euclid(1.),
        Spread::Reflect => 1. - (t.rem_euclid(2.) - 1.).abs(),
    };
    let Some(f) = st.first() else { return [0.; 4] };
    if t <= f.0 {
        return f.1;
    }
    for w in st.windows(2) {
        if t <= w[1].0 {
            let k = (t - w[0].0) / (w[1].0 - w[0].0).max(1e-6);
            return std::array::from_fn(|i| w[0].1[i] + (w[1].1[i] - w[0].1[i]) * k);
        }
    }
    st.last().unwrap().1
}
/// Colori imposti ai due lati delle curve: rgba per il peso, e il peso.
fn diff_seeds(cs: &[DiffCurve], r: Rect, w: usize, h: usize, proof: &Proof) -> Vec<[f32; 5]> {
    let (sx, sy) = (w as f64 / r.width(), h as f64 / r.height());
    let mut fix = vec![[0f32; 5]; w * h]; // rgba*peso, peso
    for c in cs {
        let (cl, cr) = (proofed(&c.left, proof), proofed(&c.right, proof));
        let b = Affine::scale_non_uniform(sx, sy) * Affine::translate(-r.origin().to_vec2()) * c.path.bez();
        for (p, closed) in geom::flatten(&b, 0.1) {
            let a = geom::Arc1::new(&p, closed);
            let n = (a.len() * 2.).ceil() as usize;
            for i in 0..=n {
                let (q, d) = a.at(i as f64 * 0.5);
                let nn = Vec2::new(d.y, -d.x);
                for (s, col) in [(1., cl), (-1., cr)] {
                    for k in [0.8, 1.5] {
                        let z = q + nn * s * k;
                        if z.x >= 0. && z.y >= 0. && z.x < w as f64 && z.y < h as f64 {
                            let f = &mut fix[z.y as usize * w + z.x as usize];
                            (0..4).for_each(|i| f[i] += col[i]);
                            f[4] += 1.;
                        }
                    }
                }
            }
        }
    }
    fix
}
/// Dimensione a cui si risolvono le curve di diffusione: ogni uscita parte da qui, così schermo e stampa hanno le stesse sfumature.
const DIFF: usize = 360;
fn diffuse(cs: &[DiffCurve], r: Rect, w: usize, h: usize, proof: &Proof) -> Vec<u8> {
    let m = w.max(h);
    if m <= DIFF { return diff_solve(cs, r, w, h, proof).iter().flat_map(|c| c.map(b8)).collect() }
    let (lw, lh) = ((w * DIFF).div_ceil(m).max(4), (h * DIFF).div_ceil(m).max(4));
    let low = diff_solve(cs, r, lw, lh, proof);
    // più grande: si ingrandisce la soluzione e si ridisegna solo il bordo netto delle curve
    let fix = diff_seeds(cs, r, w, h, proof);
    let (kx, ky) = (lw as f32 / w as f32, lh as f32 / h as f32);
    let mut u: Vec<[f32; 4]> = (0..w * h).into_par_iter().map(|k| {
        if fix[k][4] > 0. { return std::array::from_fn(|i| fix[k][i] / fix[k][4]) }
        let (x, y) = ((((k % w) as f32 + 0.5) * kx - 0.5).max(0.), (((k / w) as f32 + 0.5) * ky - 0.5).max(0.));
        let (x0, y0) = ((x as usize).min(lw - 1), (y as usize).min(lh - 1));
        let (x1, y1, fx, fy) = ((x0 + 1).min(lw - 1), (y0 + 1).min(lh - 1), x - x0 as f32, y - y0 as f32);
        std::array::from_fn(|i| {
            let row = |y: usize| low[y * lw + x0][i] * (1. - fx) + low[y * lw + x1][i] * fx;
            row(y0) * (1. - fy) + row(y1) * fy
        })
    }).collect();
    // vicino alle curve l'ingrandimento mescola i due lati: lì, e solo lì, si rifà la diffusione
    let near = (m as f64 / DIFF as f64 * 2.5).ceil() as usize;
    let mut band = vec![false; w * h];
    for k in (0..w * h).filter(|k| fix[*k][4] > 0.) {
        let (x, y) = (k % w, k / w);
        for b in y.saturating_sub(near)..(y + near + 1).min(h) { band[b * w + x.saturating_sub(near)..b * w + (x + near + 1).min(w)].fill(true) }
    }
    let todo: Vec<usize> = (0..w * h).filter(|k| band[*k] && fix[*k][4] <= 0.).collect();
    for _ in 0..near * 6 {
        let new: Vec<[f32; 4]> = todo.par_iter().map(|k| {
            let (x, y) = (k % w, k / w);
            let n = [u[y * w + x.saturating_sub(1)], u[y * w + (x + 1).min(w - 1)], u[y.saturating_sub(1) * w + x], u[(y + 1).min(h - 1) * w + x]];
            std::array::from_fn(|i| (n[0][i] + n[1][i] + n[2][i] + n[3][i]) * 0.25)
        }).collect();
        todo.iter().zip(new).for_each(|(k, v)| u[*k] = v);
    }
    u.iter().flat_map(|c| c.map(b8)).collect()
}
/// Diffusion curves: equazione di Laplace risolta su una piramide di risoluzioni.
fn diff_solve(cs: &[DiffCurve], r: Rect, w: usize, h: usize, proof: &Proof) -> Vec<[f32; 4]> {
    let fix = diff_seeds(cs, r, w, h, proof);
    let mut lv = vec![(w, h, fix)];
    while lv.last().unwrap().0.max(lv.last().unwrap().1) > 4 {
        let (w, h, f) = lv.last().unwrap();
        let (nw, nh) = (w.div_ceil(2), h.div_ceil(2));
        let mut g = vec![[0f32; 5]; nw * nh];
        for y in 0..*h {
            for x in 0..*w {
                (0..5).for_each(|i| g[y / 2 * nw + x / 2][i] += f[y * w + x][i]);
            }
        }
        lv.push((nw, nh, g));
    }
    let mut cur: Vec<[f32; 4]> = vec![];
    let mut pw = 0;
    let mut ph = 0;
    for (li, (w, h, f)) in lv.iter().enumerate().rev() {
        let (w, h) = (*w, *h);
        let mut u: Vec<[f32; 4]> = if cur.is_empty() {
            let t = f.iter().fold([0f32; 5], |a, b| std::array::from_fn(|i| a[i] + b[i]));
            vec![std::array::from_fn(|i| t[i] / t[4].max(1e-6)); w * h]
        } else {
            (0..w * h).map(|k| cur[(k / w / 2).min(ph - 1) * pw + (k % w / 2).min(pw - 1)]).collect()
        };
        let fixed = |k: usize| f[k][4] > 0.;
        for k in 0..w * h {
            if fixed(k) {
                u[k] = std::array::from_fn(|i| f[k][i] / f[k][4]);
            }
        }
        for _ in 0..if li == 0 { 24 } else { 60 } {
            let src = &u;
            u = (0..h).into_par_iter().flat_map_iter(|y| (0..w).map(move |x| {
                let k = y * w + x;
                if fixed(k) {
                    return src[k];
                }
                let n = [src[y * w + x.saturating_sub(1)], src[y * w + (x + 1).min(w - 1)], src[y.saturating_sub(1) * w + x], src[(y + 1).min(h - 1) * w + x]];
                std::array::from_fn(|i| (n[0][i] + n[1][i] + n[2][i] + n[3][i]) * 0.25)
            })).collect();
        }
        (cur, pw, ph) = (u, w, h);
    }
    cur
}

fn img_tex(i: &ImageData, proof: &Proof) -> Option<Arc<Tex>> {
    let im = image::load_from_memory(&i.bytes).ok()?.to_rgba8();
    let (w, h) = im.dimensions();
    let mut px = im.into_raw();
    if *proof != Proof::Off {
        px.par_chunks_exact_mut(4).for_each(|p| {
            let mut c = Color::rgb8(p[0], p[1], p[2]);
            c.a = p[3] as f32 / 255.;
            let o = proofed(&c, proof);
            (0..3).for_each(|k| p[k] = b8(o[k]));
        });
    }
    Some(Arc::new(Tex { w, h, px }))
}

struct Em<'a> {
    out: Vec<Cmd>,
    tol: f64,
    proof: &'a Proof,
    cx: &'a Ctx<'a>,
    /// dalle coordinate dell'oggetto alla pagina: serve ai motivi fermi sulla pagina
    world: Affine,
}
/// Oltre questo numero di elementi un motivo ripetuto non si disegna più pezzo per pezzo.
const MANY: usize = 700_000;
/// Nell'SVG, oltre questo si usa <pattern>: sotto, i tracciati ripetuti sono uguali ovunque e senza fessure.
const MANY_SVG: usize = 12_000;
/// Comandi di una mattonella, nelle sue coordinate.
pub fn tile_cmds(cx: &Ctx, p: &Pattern, tol: f64) -> Vec<Cmd> {
    if cx.busy.contains(&p.id) || cx.busy.len() > 2 { return vec![] }
    let mut busy = cx.busy.clone();
    busy.push(p.id);
    let sub = Ctx { doc: cx.doc, zoom: 0.18 / tol.max(1e-9), proof: cx.proof.clone(), cache: &Cache::default(), busy, native: false, live: cx.live };
    let mut c = vec![];
    p.nodes.iter().for_each(|n| sub.emit(n, Affine::IDENTITY, &mut c, 1));
    c
}
/// Gruppi indivisibili di comandi: un disegno solo, o un livello intero.
fn units(c: &[Cmd]) -> Vec<&[Cmd]> {
    let (mut v, mut i) = (vec![], 0);
    while i < c.len() {
        let e = if matches!(c[i], Cmd::Push(_)) { (matching(c, i) + 1).min(c.len()) } else { i + 1 };
        v.push(&c[i..e]);
        i = e;
    }
    v
}
/// Colore medio di una mattonella: quello che si vede da lontano.
pub fn mean_color(doc: &Doc, id: Id, proof: &Proof, busy: &[Id]) -> Color {
    let grey = Color::rgb(0.5, 0.5, 0.5);
    let Some(p) = doc.pattern(id) else { return grey };
    let c = tile_cmds(&Ctx { busy: busy.to_vec(), ..Ctx::new(doc, 1., proof.clone(), &Cache::default()) }, p, p.w.max(p.h) / 400.);
    let r = Rect::new(0., 0., p.w, p.h);
    let Some(m) = crate::raster::render(&c, r, 48. / p.w.max(p.h).max(1e-9), None, proof) else { return grey };
    let t = m.data().chunks_exact(4).fold([0f64; 4], |a, p| std::array::from_fn(|i| a[i] + p[i] as f64));
    if t[3] < 1. { return Color { a: 0., ..grey } }
    let n = m.data().len() as f64 / 4.;
    Color { a: (t[3] / n / 255.) as f32, ..Color::rgb((t[0] / t[3]) as f32, (t[1] / t[3]) as f32, (t[2] / t[3]) as f32) }
}
impl Em<'_> {
    fn fill(&mut self, b: BezPath, paint: Paint, evenodd: bool, alpha: f32, over: bool, src: Option<(Arc<BezPath>, Stroke)>) {
        // una curva sola racchiude già un'area; una linea dritta no
        if b.elements().len() < 3 && !b.elements().iter().any(|e| matches!(e, kurbo::PathEl::CurveTo(..) | kurbo::PathEl::QuadTo(..))) {
            return;
        }
        if let Paint::Pattern { id, xf, fixed } = &paint {
            let m = if *fixed { self.world.inverse() * *xf } else { *xf };
            return self.pattern(b, *id, m, evenodd, alpha, over);
        }
        let bb = b.bounding_box();
        // `tol` segue l'ingrandimento; in un SVG il disegno resta leggero, altrove è nitido quanto serve
        let z = 0.18 / self.tol.max(1e-9);
        let res = if self.cx.native || self.cx.live { z.min(720. / bb.width().max(bb.height()).max(1e-6)) } else { z };
        let tex = match &paint {
            Paint::Freeform(p) if !p.is_empty() => paint_tex(&paint, bb, self.proof, res),
            Paint::Diffusion(p) if !p.is_empty() => paint_tex(&paint, bb, self.proof, res),
            _ => None,
        };
        let mesh = Arc::new(tessellate(&b, evenodd, self.tol));
        let over_view = over && *self.proof != Proof::Off;
        if over_view {
            self.out.push(Cmd::Push(Layer { opacity: 1., mode: BlendMode::Multiply, ..Default::default() }));
        }
        self.out.push(Cmd::Draw(Draw { path: Arc::new(b), mesh, bb, xf: Affine::IDENTITY, paint, tex, alpha, overprint: over, evenodd, src }));
        if over_view {
            self.out.push(Cmd::Pop);
        }
    }
    /// Riempie con un motivo. Le copie di ogni forma piena diventano un tracciato solo: niente fessure
    /// fra una mattonella e l'altra, a nessun ingrandimento e in nessun programma.
    fn pattern(&mut self, b: BezPath, id: Id, m: Affine, evenodd: bool, alpha: f32, over: bool) {
        let Some(p) = self.cx.doc.pattern(id) else {
            return self.fill(b, Paint::Solid(Color::rgb(0.5, 0.5, 0.5)), evenodd, alpha, over, None);
        };
        let k = scale_of(m);
        let ok = |v: f64| v.is_finite() && v > 1e-6;
        if self.cx.busy.contains(&id) || !m.is_finite() || !ok(p.w) || !ok(p.h) || m.determinant().abs() < 1e-14 { return }
        let c = tile_cmds(self.cx, p, self.tol / k);
        if c.is_empty() { return }
        let bb = b.bounding_box();
        let r = m.inverse().transform_rect_bbox(bb);
        let us: Vec<(&[Cmd], Rect, usize)> = units(&c).into_iter().map(|u| {
            let n = u.iter().map(|c| match c { Cmd::Draw(d) => d.path.elements().len().max(d.mesh.v.len()), _ => 4 }).sum();
            (u, cmds_bounds(u), n)
        }).collect();
        let range = |u: &Rect| {
            let f = |a: f64, b: f64, lo: f64, hi: f64, s: f64| (((a - hi) / s).floor(), ((b - lo) / s).ceil());
            (f(r.x0, r.x1, u.x0, u.x1, p.w), f(r.y0, r.y1, u.y0, u.y1, p.h))
        };
        let total: f64 = us.iter().map(|(_, u, n)| { let (x, y) = range(u); (x.1 - x.0 + 1.) * (y.1 - y.0 + 1.) * *n as f64 }).sum();
        if self.cx.native && total > MANY_SVG as f64 {
            let mesh = Arc::new(Mesh::default());
            self.out.push(Cmd::Draw(Draw { path: Arc::new(b), mesh, bb, xf: Affine::IDENTITY, paint: Paint::Pattern { id, xf: m, fixed: false }, tex: None, alpha, overprint: over, evenodd, src: None }));
            return;
        }
        // dentro un altro motivo ogni pezzo si moltiplica ancora
        if !(total <= (if self.cx.busy.is_empty() { MANY } else { 6_000 }) as f64) {
            // mattonelle quasi invisibili: da questa distanza se ne vede solo il colore medio
            return self.fill(b, Paint::Solid(mean_color(self.cx.doc, id, self.proof, &self.cx.busy)), evenodd, alpha, over, None);
        }
        let shape = if evenodd { geom::poly_path(&geom::to_poly(&b, true)) } else { b };
        let clip = (Arc::new(shape.clone()), Arc::new(tessellate(&shape, false, self.tol)), Affine::IDENTITY);
        let mode = if over && *self.proof != Proof::Off { BlendMode::Multiply } else { BlendMode::Normal };
        self.out.push(Cmd::Push(Layer { opacity: alpha, mode, clip: Some(clip), ..Default::default() }));
        for (u, ub, _) in us {
            let ((x0, x1), (y0, y1)) = range(&ub);
            let mut at = vec![];
            for j in y0 as i64..=y1 as i64 { for i in x0 as i64..=x1 as i64 {
                let v = Vec2::new(i as f64 * p.w, j as f64 * p.h);
                let q = ub + v;
                if q.x1 >= r.x0 && q.x0 <= r.x1 && q.y1 >= r.y0 && q.y0 <= r.y1 { at.push(v) }
            } }
            match u {
                [Cmd::Draw(d)] if d.tex.is_none() && matches!(d.paint, Paint::Solid(_)) => {
                    let one = d.xf * if d.evenodd { geom::poly_path(&geom::to_poly(&d.path, true)) } else { (*d.path).clone() };
                    let mut all = BezPath::new();
                    at.iter().for_each(|v| all.extend((Affine::translate(*v) * one.clone()).elements().iter().copied()));
                    let eps = 1e-6 * p.w.max(p.h);
                    let touch = ub.width() >= p.w - eps || ub.height() >= p.h - eps;
                    let mesh = if touch && all.elements().len() < 60_000 {
                        // forme che si toccano da una mattonella all'altra: si fondono davvero
                        all = geom::poly_path(&geom::to_poly(&all, false));
                        tessellate(&all, false, self.tol / k)
                    } else if d.evenodd {
                        tessellate(&all, false, self.tol / k)
                    } else {
                        let mut o = Mesh::default();
                        for v in &at {
                            let (a, n) = (Affine::translate(*v) * d.xf, o.v.len() as u32);
                            o.v.extend(d.mesh.v.iter().map(|q| { let q = a * Point::new(q[0] as f64, q[1] as f64); [q.x as f32, q.y as f32] }));
                            o.i.extend(d.mesh.i.iter().map(|i| i + n));
                        }
                        o
                    };
                    if all.elements().is_empty() { continue }
                    let bb = all.bounding_box();
                    self.out.push(Cmd::Draw(Draw { path: Arc::new(all), mesh: Arc::new(mesh), bb, xf: m, evenodd: false, src: None, overprint: d.overprint || over, ..d.clone() }));
                }
                _ => for v in at {
                    let mut c = moved(u, m * Affine::translate(v));
                    if over { c.iter_mut().for_each(|c| if let Cmd::Draw(d) = c { d.overprint = true }) }
                    self.out.extend(c);
                }
            }
        }
        self.out.push(Cmd::Pop);
    }
    fn styled(&mut self, b: &BezPath, style: &Style) {
        for s in style.iter().filter(|s| s.visible) {
            match &s.look {
                Look::Fill { paint, evenodd } => self.fill(b.clone(), paint.clone(), *evenodd, s.opacity, s.overprint, None),
                Look::Stroke(k) => {
                    let src = k.plain().then(|| (Arc::new(b.clone()), k.clone()));
                    self.fill(geom::stroke_outline(b, k, self.tol), k.paint.clone(), false, s.opacity, s.overprint, src)
                }
            }
        }
    }
}
fn shaded(c: &Color, l: f32) -> Color {
    let (t, o) = if l < 0. { (-l * 0.65, Color::black()) } else { (l * 0.35, Color::white()) };
    let mut r = c.lerp(&if let Space::Cmyk(_) = c.space {
        if l < 0. { Color::cmyk(0., 0., 0., 1.) } else { Color::cmyk(0., 0., 0., 0.) }
    } else { o }, t);
    r.a = c.a;
    r
}
/// Disegna una foglia nelle proprie coordinate locali.
fn leaf(cx: &Ctx, n: &Node, tol: f64, world: Affine) -> Vec<Cmd> {
    let (doc, proof) = (cx.doc, &cx.proof);
    let mut e = Em { out: vec![], tol, proof, cx, world };
    match &n.kind {
        Kind::Image(i) => {
            if let Some(t) = img_tex(i, proof) {
                let b = node_path(doc, n).unwrap();
                let bb = b.bounding_box();
                let mesh = Arc::new(tessellate(&b, false, tol));
                e.out.push(Cmd::Draw(Draw {
                    path: Arc::new(b), mesh, bb, xf: Affine::IDENTITY, paint: Paint::Solid(Color::white()),
                    tex: Some((t, Rect::new(0., 0., i.w as f64, i.h as f64))), alpha: 1., overprint: false, evenodd: false, src: None,
                }));
            }
        }
        Kind::Net(net) => {
            for (b, c) in seams(net) {
                e.fill(b, Paint::Solid(c), false, 1., false, None);
            }
            for f in &net.faces {
                if let Some(p) = &f.paint {
                    e.fill(net.face_path(f), p.clone(), true, 1., false, None);
                }
            }
            let ed = net.edges_path();
            for s in n.style.iter().filter(|s| s.visible) {
                if let Look::Stroke(k) = &s.look {
                    let mut k = k.clone();
                    k.join = Join::Round;
                    k.cap = Cap::Round;
                    e.fill(geom::stroke_outline(&ed, &k, tol), k.paint.clone(), false, s.opacity, s.overprint, None);
                }
            }
        }
        Kind::Graph(g) => {
            for it in g.eval(&|id| obj_items(doc, id)) {
                e.styled(&it.path, &it.look(&n.style));
            }
        }
        Kind::Blend { a, b, steps, ease } => {
            e.out.extend(leaf_xf(cx, a, tol, world));
            if let Some(m) = crate::morph::Between::new(doc, a, b) {
                let mid: Vec<Node> = (1..=(*steps).min(500)).into_par_iter().flat_map(|i| m.nodes((i as f64 / (*steps + 1) as f64).powf(ease.max(0.05)))).collect();
                for n in mid { e.out.extend(leaf(cx, &n, tol, world)) }
            }
            e.out.extend(leaf_xf(cx, b, tol, world));
        }
        Kind::Chart(c) => for (b, st) in c.draw(&n.style) { e.styled(&b, &st) },
        _ => {
            let pieces = text_pieces(doc, n).unwrap_or_else(|| node_path(doc, n).map(|b| vec![(b, None)]).unwrap_or_default());
            let pieces: Vec<(BezPath, Style)> = pieces.into_iter().filter(|p| !p.0.elements().is_empty()).map(|(b, s)| (b, s.unwrap_or_else(|| n.style.clone()))).collect();
            let Some(whole) = pieces.iter().map(|p| p.0.bounding_box()).reduce(|a, b| a.union(b)) else { return vec![] };
            if let Some(x) = &n.extrude { for (b, style) in &pieces {
                let c = style.iter().find(|s| s.visible).map(|s| s.paint().main_color()).unwrap_or(Color::black());
                for (f, l, front) in geom::extrude_faces(b, x, whole.center()) {
                    if front {
                        e.styled(&f, style);
                    } else {
                        // un filo di contorno chiude le giunzioni fra le facce
                        let mut col = shaded(&c, l);
                        col.a = c.a;
                        let k = Stroke { join: Join::Round, ..Stroke::new(col.clone(), 0.35) };
                        let edge = geom::stroke_outline(&f, &k, tol);
                        e.fill(f, Paint::Solid(col.clone()), false, 1., false, None);
                        e.fill(edge, Paint::Solid(col), false, 1., false, None);
                    }
                }
            } } else if let Some(f) = &n.fold {
                let all: BezPath = pieces.iter().flat_map(|p| p.0.elements().iter().copied()).collect();
                let (keep, flap, (l0, l1)) = geom::fold_path(&all, f, whole);
                for (b, style) in &pieces { e.styled(&geom::fold_path(b, f, whole).0, style) }
                let mut sh = Color::black();
                sh.a = f.shade;
                let mut clear = sh.clone();
                clear.a = 0.;
                let g = |a: Color, b: Color, p1: Point| Paint::Grad {
                    kind: GradKind::Linear, stops: vec![Stop { t: 0., color: a }, Stop { t: 1., color: b }], p0: l0, p1, ratio: 1., spread: Spread::Pad, focus: Vec2::ZERO,
                };
                // ombra proiettata sulla parte ferma, poi il retro
                let cast = geom::boolean(&geom::to_poly(&keep, false), &geom::to_poly(&geom::offset(&flap, (l1 - l0).hypot() * 0.12), false), Op::Intersect);
                sh.a *= 0.5;
                e.fill(geom::poly_path(&cast), Paint::Solid(sh.clone()), false, 0.6, false, None);
                e.fill(flap.clone(), Paint::Solid(f.back.clone()), false, 1., false, None);
                sh.a = f.shade;
                e.fill(flap, g(sh, clear, l1), false, 1., false, None);
            } else {
                pieces.iter().for_each(|(b, s)| e.styled(b, s));
            }
        }
    }
    e.out
}
/// Strisce da mettere sotto i bordi fra due regioni piene. Senza, lungo ogni bordo condiviso l'antialiasing
/// di browser, PDF e GPU lascerebbe trasparire una riga sottile del fondo.
fn seams(net: &Network) -> Vec<(BezPath, Color)> {
    let solid = |f: &NetFace| match &f.paint { Some(Paint::Solid(c)) if c.a > 0.999 => Some(c.clone()), _ => None };
    let mut by: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (i, f) in net.faces.iter().enumerate().filter(|f| solid(f.1).is_some()) {
        f.cycles.iter().flatten().for_each(|(e, _)| by.entry(*e).or_default().push(i));
    }
    let mut pairs: std::collections::BTreeMap<(usize, usize), Vec<usize>> = Default::default();
    for (e, f) in by {
        if let [a, b] = f[..] { if a != b { pairs.entry((a.min(b), a.max(b))).or_default().push(e) } }
    }
    pairs.into_par_iter().filter_map(|((a, b), edges)| {
        let mut l = BezPath::new();
        for e in edges {
            let e = net.edges.get(e)?;
            l.move_to(net.verts[e.a]);
            l.curve_to(e.ha, e.hb, net.verts[e.b]);
        }
        let s = Stroke { cap: Cap::Square, join: Join::Round, ..Stroke::new(Color::black(), 2.) };
        let p = |i: usize| geom::to_poly(&net.face_path(&net.faces[i]), true);
        // mai oltre le due regioni: il contorno esterno resta quello di prima
        let r = geom::boolean(&geom::to_poly(&geom::stroke_outline(&l, &s, 0.05), false), &geom::boolean(&p(a), &p(b), Op::Union), Op::Intersect);
        (!r.is_empty()).then(|| (geom::poly_path(&r), solid(&net.faces[a]).unwrap()))
    }).collect()
}
fn leaf_xf(cx: &Ctx, n: &Node, tol: f64, world: Affine) -> Vec<Cmd> {
    moved(&leaf(cx, n, tol, world * n.xf), n.xf)
}
fn scale_of(a: Affine) -> f64 {
    a.determinant().abs().sqrt().max(1e-9)
}
pub fn moved(c: &[Cmd], a: Affine) -> Vec<Cmd> {
    let k = scale_of(a);
    c.iter().map(|c| match c {
        Cmd::Draw(d) => Cmd::Draw(Draw { xf: a * d.xf, ..d.clone() }),
        Cmd::Push(l) => {
            let mut l = l.clone();
            l.blur *= k;
            if let Some(s) = &mut l.shadow {
                (s.dx, s.dy, s.blur) = (s.dx * k, s.dy * k, s.blur * k);
            }
            if let Some(c) = &mut l.clip {
                c.2 = a * c.2;
            }
            Cmd::Push(l)
        }
        Cmd::Pop => Cmd::Pop,
    }).collect()
}
impl Ctx<'_> {
    fn bucket(&self, w: Affine) -> i32 {
        (self.zoom * scale_of(w)).log2().ceil().clamp(-8., 14.) as i32
    }
    fn cacheable(n: &Node) -> bool {
        // un motivo fermo sulla pagina dipende da dove si trova l'oggetto
        if n.styles().into_iter().flatten().any(|s| matches!(s.paint(), Paint::Pattern { fixed: true, .. })) { return false }
        match &n.kind {
            Kind::Text(t) => t.on_path.is_none(),
            Kind::Graph(g) => !g.nodes.iter().any(|n| n.object.is_some()),
            _ => true,
        }
    }
    fn leaf(&self, n: &Arc<Node>, w: Affine) -> Arc<Vec<Cmd>> {
        let b = self.bucket(w);
        let gen = self.cache.gen.load(std::sync::atomic::Ordering::Relaxed);
        let key = (Arc::as_ptr(n) as usize, b);
        let ok = Self::cacheable(n);
        if ok {
            if let Some(c) = self.cache.map.lock().unwrap().get_mut(&key) {
                c.2 = gen;
                return c.1.clone();
            }
        }
        let v = Arc::new(leaf(self, n, 0.18 / 2f64.powi(b), w));
        if ok {
            self.cache.map.lock().unwrap().insert(key, (n.clone(), v.clone(), gen));
        }
        v
    }
    fn clip(&self, b: BezPath, xf: Affine) -> Option<(Arc<BezPath>, Arc<Mesh>, Affine)> {
        let m = tessellate(&b, false, 0.18 / 2f64.powi(self.bucket(xf)));
        Some((Arc::new(b), Arc::new(m), xf))
    }
    pub fn emit(&self, n: &Arc<Node>, parent: Affine, out: &mut Vec<Cmd>, depth: u32) {
        if !n.visible || depth > 40 {
            return;
        }
        let w = parent * n.xf;
        let k = scale_of(w);
        let layer = n.opacity < 1. || n.mode != BlendMode::Normal || n.blur > 0. || n.shadow.is_some();
        if layer {
            out.push(Cmd::Push(Layer {
                opacity: n.opacity, mode: n.mode, blur: n.blur * k,
                shadow: n.shadow.clone().map(|s| Shadow { dx: s.dx * k, dy: s.dy * k, blur: s.blur * k, ..s }),
                clip: None,
            }));
        }
        if let Some(c) = n.crop {
            out.push(Cmd::Push(Layer { opacity: 1., clip: self.clip(c.to_path(0.1), w), ..Default::default() }));
        }
        match &n.kind {
            Kind::Group { children, clip, .. } => {
                let mut vis = &children[..];
                let mut clipped = false;
                if *clip && children.len() > 1 {
                    let m = children.last().unwrap();
                    if let Some(p) = node_path(self.doc, m) {
                        out.push(Cmd::Push(Layer { opacity: 1., clip: self.clip(p, w * m.xf), ..Default::default() }));
                        clipped = true;
                        vis = &children[..children.len() - 1];
                    }
                }
                for c in vis {
                    self.emit(c, w, out, depth + 1);
                    self.weave(c, w, out, depth);
                }
                if clipped {
                    out.push(Cmd::Pop);
                }
            }
            Kind::Clone(id) => {
                if let Some((t, _)) = self.doc.find(*id) {
                    self.emit(t, w, out, depth + 8);
                }
            }
            _ => out.extend(moved(&self.leaf(n, w), w)),
        }
        if n.crop.is_some() {
            out.push(Cmd::Pop);
        }
        if layer {
            out.push(Cmd::Pop);
        }
    }
    pub fn weave_cmds(&self, c: &Arc<Node>, parent: Affine, out: &mut Vec<Cmd>) {
        self.weave(c, parent, out, 1);
    }
    /// Local layering: in un singolo incrocio l'oggetto inferiore passa sopra.
    fn weave(&self, c: &Arc<Node>, parent: Affine, out: &mut Vec<Cmd>, depth: u32) {
        for wv in self.doc.weaves.iter().filter(|w| w.upper == c.id) {
            let Some((low, lp)) = self.doc.find(wv.lower) else { continue };
            let Some(reg) = weave_region(self, c, parent, low, lp, parent * c.xf * wv.at) else { continue };
            let mut under = vec![];
            self.emit(low, lp, &mut under, depth + 1);
            // ridisegnare un oggetto pieno un po' oltre l'incrocio non si vede e nasconde il segno del taglio;
            // con uno semitrasparente raddoppierebbe la tinta
            let full = under.iter().all(|c| match c { Cmd::Push(l) => l.opacity > 0.999 && l.blur == 0. && l.shadow.is_none(), Cmd::Draw(d) => d.alpha > 0.999 && d.paint.clone().colors_mut().iter().all(|c| c.a > 0.999), _ => true });
            let reg = geom::offset(&geom::poly_path(&reg), if full { (0.4 / self.zoom).max(1.) } else { 0.4 / self.zoom });
            out.push(Cmd::Push(Layer { opacity: 1., clip: self.clip(reg, Affine::IDENTITY), ..Default::default() }));
            out.extend(under);
            out.push(Cmd::Pop);
        }
    }
    pub fn silhouette(&self, n: &Arc<Node>, parent: Affine) -> geom::Poly {
        let mut c = vec![];
        // un motivo conta come una superficie piena: la sagoma è la forma, non i suoi puntini
        let mut n = n.clone();
        Arc::make_mut(&mut n).paints_mut(&mut |p| if matches!(p, Paint::Pattern { .. }) { *p = Paint::Solid(Color::black()) });
        self.emit(&n, parent, &mut c, 1);
        c.iter().fold(vec![], |a, c| match c {
            Cmd::Draw(d) => geom::boolean(&a, &geom::to_poly(&(d.xf * (*d.path).clone()), d.evenodd), Op::Union),
            _ => a,
        })
    }
    pub fn build(&self) -> Scene {
        let gen = self.cache.gen.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        {
            let mut p = self.cache.pats.lock().unwrap();
            if *p != self.doc.patterns {
                *p = self.doc.patterns.clone();
                self.cache.clear();
            }
        }
        // foglie in parallelo su tutti i core
        fn gather(v: &[Arc<Node>], a: Affine, o: &mut Vec<(Arc<Node>, Affine)>) {
            for n in v.iter().filter(|n| n.visible) {
                match n.children() {
                    Some(c) => gather(c, a * n.xf, o),
                    None => o.push((n.clone(), a * n.xf)),
                }
            }
        }
        let mut l = vec![];
        gather(&self.doc.layers, Affine::IDENTITY, &mut l);
        l.par_iter().filter(|n| !matches!(n.0.kind, Kind::Clone(_)) && Self::cacheable(&n.0)).for_each(|(n, w)| drop(self.leaf(n, *w)));
        let mut cmds = vec![];
        let mut layers = vec![];
        for n in &self.doc.layers {
            let s = cmds.len();
            self.emit(n, Affine::IDENTITY, &mut cmds, 0);
            self.weave(n, Affine::IDENTITY, &mut cmds, 0);
            layers.push((n.name.clone(), s..cmds.len()));
        }
        self.cache.map.lock().unwrap().retain(|_, v| gen.wrapping_sub(v.2) < 6);
        Scene { cmds, proof: self.proof.clone(), layers }
    }
}
pub fn weave_region(c: &Ctx, up: &Arc<Node>, uw: Affine, low: &Arc<Node>, lw: Affine, at: Point) -> Option<geom::Poly> {
    let x = geom::boolean(&c.silhouette(up, uw), &c.silhouette(low, lw), Op::Intersect);
    geom::components(&x).into_iter().filter_map(|p| {
        let d = if geom::poly_contains(&p, at) { 0. } else { (geom::centroid(&p)?.0 - at).hypot() };
        Some((d, p))
    }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|p| p.1)
}
pub fn build(doc: &Doc, zoom: f64, proof: Proof) -> Scene {
    Ctx::new(doc, zoom, proof, &Cache::default()).build()
}
pub fn cmds_bounds(c: &[Cmd]) -> Rect {
    let mut r: Option<Rect> = None;
    let mut pad = 0f64;
    for c in c {
        match c {
            Cmd::Draw(d) => {
                let b = d.xf.transform_rect_bbox(d.bb);
                r = Some(r.map_or(b, |r| r.union(b)));
            }
            Cmd::Push(l) => {
                pad = pad.max(l.blur * 3.);
                if let Some(s) = &l.shadow {
                    pad = pad.max(s.blur * 3. + s.dx.abs().max(s.dy.abs()));
                }
            }
            _ => {}
        }
    }
    r.unwrap_or(Rect::ZERO).inflate(pad, pad)
}
/// Indice del Pop corrispondente al Push in posizione i.
pub fn matching(c: &[Cmd], i: usize) -> usize {
    let mut d = 0;
    for (j, c) in c.iter().enumerate().skip(i) {
        match c {
            Cmd::Push(_) => d += 1,
            Cmd::Pop => {
                d -= 1;
                if d == 0 {
                    return j;
                }
            }
            _ => {}
        }
    }
    c.len()
}
