//! Modello del documento. I nodi sono `Arc`: copiare un documento costa poco,
//! quindi annulla/ripristina e versioni sono semplici istantanee.
use crate::i18n::tr;
use kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape, Vec2};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

pub type Id = u64;

pub fn new_id() -> Id {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    // 53 bit: resta esatto anche se letto da JavaScript
    ((t ^ (n.wrapping_mul(0x9E37_79B9_7F4A_7C15))) & ((1 << 53) - 1)).max(1)
}

// ---------- Colore ----------
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Space {
    Rgb([f32; 3]),
    Cmyk([f32; 4]),
    /// Tinta piatta: nome, equivalente CMYK, intensità 0..1
    Spot(String, [f32; 4], f32),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Color {
    pub space: Space,
    pub a: f32,
}
impl Color {
    pub fn rgb(r: f32, g: f32, b: f32) -> Self {
        Color { space: Space::Rgb([r, g, b]), a: 1.0 }
    }
    pub fn rgb8(r: u8, g: u8, b: u8) -> Self {
        Self::rgb(r as f32 / 255., g as f32 / 255., b as f32 / 255.)
    }
    pub fn cmyk(c: f32, m: f32, y: f32, k: f32) -> Self {
        Color { space: Space::Cmyk([c, m, y, k]), a: 1.0 }
    }
    pub fn black() -> Self {
        Self::rgb(0., 0., 0.)
    }
    pub fn white() -> Self {
        Self::rgb(1., 1., 1.)
    }
    pub fn lerp(&self, o: &Color, t: f32) -> Color {
        let l = |a: f32, b: f32| a + (b - a) * t;
        let space = match (&self.space, &o.space) {
            (Space::Cmyk(a), Space::Cmyk(b)) => Space::Cmyk(std::array::from_fn(|i| l(a[i], b[i]))),
            (Space::Spot(n, c, t1), Space::Spot(m, _, t2)) if n == m => {
                Space::Spot(n.clone(), *c, l(*t1, *t2))
            }
            _ => {
                let (a, b) = (crate::color::to_rgba(self), crate::color::to_rgba(o));
                Space::Rgb(std::array::from_fn(|i| l(a[i], b[i])))
            }
        };
        Color { space, a: l(self.a, o.a) }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    pub t: f32,
    pub color: Color,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum Spread {
    #[default]
    Pad,
    Repeat,
    Reflect,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GradKind {
    Linear,
    Radial,
    Conic,
}
/// Curva di diffusione: un tracciato con un colore per lato.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiffCurve {
    pub path: SubPath,
    pub left: Color,
    pub right: Color,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Paint {
    Solid(Color),
    /// p0->p1: asse (lineare), centro->raggio (radiale), centro->direzione (conica).
    /// `focus`: nella radiale, da dove parte il primo colore. Zero è il centro; la misura è il raggio, lungo l'asse e di traverso.
    Grad { kind: GradKind, stops: Vec<Stop>, p0: Point, p1: Point, #[serde(default = "one")] ratio: f64, spread: Spread, #[serde(default, skip_serializing_if = "centred")] focus: Vec2 },
    /// Gradiente a punti liberi
    Freeform(Vec<(Point, Color)>),
    Diffusion(Vec<DiffCurve>),
    /// Motivo ripetuto. `xf`: dalla mattonella alle coordinate dell'oggetto, o a quelle della pagina se `fixed`.
    Pattern { id: Id, xf: Affine, #[serde(default)] fixed: bool },
}
fn one() -> f64 {
    1.0
}
fn centred(f: &Vec2) -> bool {
    *f == Vec2::ZERO
}
/// Un fuoco sul bordo o fuori non ha un disegno definito: si tiene appena dentro.
pub fn inside(f: Vec2) -> Vec2 {
    let l = f.hypot();
    if !l.is_finite() { Vec2::ZERO } else if l > 0.99 { f * (0.99 / l) } else { f }
}
/// Posizione nella sfumatura radiale di un punto `q`, con il centro in zero e il raggio lungo uno.
pub fn radial_at(q: Vec2, focus: Vec2) -> f64 {
    let d = q - focus;
    let (k, a) = (focus.dot(d), 1. - focus.hypot2());
    if a >= 1. { d.hypot() } else { (k + (k * k + d.hypot2() * a).max(0.).sqrt()) / a.max(1e-6) }
}
/// Rettangolo arrotondato che comincia dove dice SVG: in alto a sinistra, dopo l'angolo. Da lì partono i trattini.
pub fn round_rect(rc: Rect, r: f64, tol: f64) -> BezPath {
    let b = rc.to_rounded_rect(r).to_path(tol);
    let e = b.elements();
    let (Some(PathEl::MoveTo(from)), Some(i)) = (e.first().copied(), e.iter().position(|e| matches!(e, PathEl::LineTo(_)))) else { return b };
    let Some(st) = e[i - 1].end_point() else { return b };
    let mut o = BezPath::new();
    o.move_to(st);
    e[i..].iter().filter(|e| !matches!(e, PathEl::ClosePath)).for_each(|e| o.push(*e));
    if e[i..].iter().rev().find_map(|e| e.end_point()).is_some_and(|p| (p - from).hypot() > 1e-9) { o.line_to(from) }
    e[1..i].iter().for_each(|e| o.push(*e));
    o.close_path();
    o
}
fn four() -> f64 {
    4.0
}
impl Paint {
    pub fn main_color(&self) -> Color {
        match self {
            Paint::Solid(c) => c.clone(),
            Paint::Grad { stops, .. } => stops.first().map(|s| s.color.clone()).unwrap_or(Color::black()),
            Paint::Freeform(p) => p.first().map(|p| p.1.clone()).unwrap_or(Color::black()),
            Paint::Diffusion(c) => c.first().map(|c| c.left.clone()).unwrap_or(Color::black()),
            Paint::Pattern { .. } => Color::rgb(0.5, 0.5, 0.5),
        }
    }
    pub fn colors_mut(&mut self) -> Vec<&mut Color> {
        match self {
            Paint::Solid(c) => vec![c],
            Paint::Grad { stops, .. } => stops.iter_mut().map(|s| &mut s.color).collect(),
            Paint::Freeform(p) => p.iter_mut().map(|p| &mut p.1).collect(),
            Paint::Diffusion(c) => c.iter_mut().flat_map(|c| [&mut c.left, &mut c.right]).collect(),
            Paint::Pattern { .. } => vec![],
        }
    }
    pub fn transform(&mut self, a: Affine) {
        match self {
            Paint::Solid(_) => {}
            Paint::Grad { p0, p1, ratio, kind, focus, .. } => {
                if *kind == GradKind::Radial {
                    let d = *p1 - *p0;
                    let q = *p0 + Vec2::new(-d.y, d.x) * *ratio;
                    let n0 = a * *p0;
                    let (mut u, mut v) = (a * *p1 - n0, a * q - n0);
                    if u.dot(v).abs() > 1e-9 * (u.hypot2() + v.hypot2()) {
                        // inclinata: gli assi dell'ellisse non sono più questi due, si ruota il cerchio finché tornano perpendicolari
                        let mut k = (2. * u.dot(v)).atan2(u.hypot2() - v.hypot2()) / 2.;
                        // dei due assi si tiene quello più vicino alla maniglia di prima
                        if k.abs() > std::f64::consts::FRAC_PI_4 { k -= std::f64::consts::FRAC_PI_2.copysign(k) }
                        let (s, c) = k.sin_cos();
                        (u, v) = (u * c + v * s, v * c - u * s);
                        *focus = Vec2::new(focus.x * c + focus.y * s, focus.y * c - focus.x * s);
                    }
                    let l = u.hypot();
                    if l > 1e-9 {
                        *ratio = v.hypot() / l;
                    }
                    if u.cross(v) < 0. { focus.y = -focus.y }
                    (*p0, *p1) = (n0, n0 + u);
                    return;
                }
                *p0 = a * *p0;
                *p1 = a * *p1;
            }
            Paint::Freeform(p) => p.iter_mut().for_each(|p| p.0 = a * p.0),
            Paint::Diffusion(c) => c.iter_mut().for_each(|c| c.path.transform(a)),
            Paint::Pattern { xf, fixed, .. } => if !*fixed { *xf = a * *xf },
        }
    }
}

// ---------- Tracciati ----------
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PNode {
    pub p: Point,
    pub hin: Point,
    pub hout: Point,
    pub smooth: bool,
}
impl PNode {
    pub fn corner(p: Point) -> Self {
        PNode { p, hin: p, hout: p, smooth: false }
    }
    pub fn transform(&mut self, a: Affine) {
        self.p = a * self.p;
        self.hin = a * self.hin;
        self.hout = a * self.hout;
    }
    pub fn shift(&mut self, d: Vec2) {
        self.p += d;
        self.hin += d;
        self.hout += d;
    }
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct SubPath {
    pub nodes: Vec<PNode>,
    pub closed: bool,
}
impl SubPath {
    pub fn transform(&mut self, a: Affine) {
        self.nodes.iter_mut().for_each(|n| n.transform(a));
    }
    pub fn append_to(&self, b: &mut BezPath) {
        let Some(f) = self.nodes.first() else { return };
        b.move_to(f.p);
        let n = self.nodes.len();
        let segs = if self.closed { n } else { n - 1 };
        for i in 0..segs {
            let (s, e) = (&self.nodes[i], &self.nodes[(i + 1) % n]);
            if s.hout == s.p && e.hin == e.p {
                if !(self.closed && i == n - 1) {
                    b.line_to(e.p);
                }
            } else {
                b.curve_to(s.hout, e.hin, e.p);
            }
        }
        if self.closed {
            b.close_path();
        }
    }
    pub fn bez(&self) -> BezPath {
        let mut b = BezPath::new();
        self.append_to(&mut b);
        b
    }
}
pub fn subs_to_bez(s: &[SubPath]) -> BezPath {
    let mut b = BezPath::new();
    s.iter().for_each(|s| s.append_to(&mut b));
    b
}
pub fn bez_to_subs(b: &BezPath) -> Vec<SubPath> {
    let mut out: Vec<SubPath> = vec![];
    let mut cur = SubPath::default();
    let mut start = Point::ZERO;
    let flush = |c: &mut SubPath, out: &mut Vec<SubPath>| {
        if c.nodes.len() > 1 {
            for n in c.nodes.iter_mut() {
                let (a, b) = (n.p - n.hin, n.hout - n.p);
                n.smooth = a.hypot() > 1e-6
                    && b.hypot() > 1e-6
                    && (a.cross(b) / (a.hypot() * b.hypot())).abs() < 0.02
                    && a.dot(b) > 0.;
            }
            out.push(std::mem::take(c));
        } else {
            *c = SubPath::default();
        }
    };
    for el in b.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                flush(&mut cur, &mut out);
                cur.nodes.push(PNode::corner(p));
                start = p;
            }
            PathEl::ClosePath => {
                cur.closed = true;
                if cur.nodes.len() > 1 {
                    let l = *cur.nodes.last().unwrap();
                    if (l.p - cur.nodes[0].p).hypot() < 1e-6 && cur.nodes.len() > 2 {
                        cur.nodes[0].hin = l.hin;
                        cur.nodes.pop();
                    }
                }
                flush(&mut cur, &mut out);
            }
            ref e => {
                if cur.nodes.is_empty() {
                    cur.nodes.push(PNode::corner(start));
                }
                let l = cur.nodes.last_mut().unwrap();
                match *e {
                    PathEl::LineTo(p) => cur.nodes.push(PNode::corner(p)),
                    PathEl::QuadTo(c, p) => {
                        l.hout = l.p + (c - l.p) * (2. / 3.);
                        cur.nodes.push(PNode { p, hin: p + (c - p) * (2. / 3.), hout: p, smooth: false });
                    }
                    PathEl::CurveTo(a, c, p) => {
                        l.hout = a;
                        cur.nodes.push(PNode { p, hin: c, hout: p, smooth: false });
                    }
                    _ => {}
                }
            }
        }
    }
    flush(&mut cur, &mut out);
    out
}

// ---------- Rete topologica (bordi condivisi) ----------
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NetEdge {
    pub a: usize,
    pub b: usize,
    pub ha: Point,
    pub hb: Point,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NetFace {
    /// cicli di (bordo, percorso al contrario)
    pub cycles: Vec<Vec<(usize, bool)>>,
    pub paint: Option<Paint>,
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Network {
    pub verts: Vec<Point>,
    pub edges: Vec<NetEdge>,
    pub faces: Vec<NetFace>,
}
impl Network {
    pub fn face_path(&self, f: &NetFace) -> BezPath {
        let mut b = BezPath::new();
        for cyc in &f.cycles {
            for (i, &(e, rev)) in cyc.iter().enumerate() {
                let Some(e) = self.edges.get(e) else { continue };
                let (a, h1, h2, z) = if rev { (e.b, e.hb, e.ha, e.a) } else { (e.a, e.ha, e.hb, e.b) };
                if i == 0 {
                    b.move_to(self.verts[a]);
                }
                b.curve_to(h1, h2, self.verts[z]);
            }
            b.close_path();
        }
        b
    }
    pub fn edges_path(&self) -> BezPath {
        let mut b = BezPath::new();
        for e in &self.edges {
            b.move_to(self.verts[e.a]);
            b.curve_to(e.ha, e.hb, self.verts[e.b]);
        }
        b
    }
    pub fn move_vert(&mut self, i: usize, d: Vec2) {
        // un bordo dritto resta dritto finché non se ne tira una maniglia
        let flat: Vec<usize> = (0..self.edges.len()).filter(|k| { let e = &self.edges[*k]; (e.a == i || e.b == i) && crate::net::is_straight(self, *k) }).collect();
        self.verts[i] += d;
        for e in &mut self.edges {
            if e.a == i {
                e.ha += d;
            }
            if e.b == i {
                e.hb += d;
            }
        }
        for k in flat {
            let (a, b) = (self.verts[self.edges[k].a], self.verts[self.edges[k].b]);
            (self.edges[k].ha, self.edges[k].hb) = (a.lerp(b, 1. / 3.), a.lerp(b, 2. / 3.));
        }
    }
}

// ---------- Aspetto ----------
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Align {
    Inside,
    #[default]
    Center,
    Outside,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Cap {
    #[default]
    Butt,
    Round,
    Square,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Join {
    #[default]
    Miter,
    Round,
    Bevel,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BrushKind {
    Calligraphic,
    Taper,
    Ink,
    Charcoal,
    Dots,
    Leaves,
    Chain,
}
impl BrushKind {
    pub const ALL: [(BrushKind, &'static str); 7] = [
        (BrushKind::Calligraphic, "brush.calligraphic"),
        (BrushKind::Taper, "brush.tapered"),
        (BrushKind::Ink, "brush.ink"),
        (BrushKind::Charcoal, "brush.charcoal"),
        (BrushKind::Dots, "brush.dots"),
        (BrushKind::Leaves, "brush.leaves"),
        (BrushKind::Chain, "brush.chain"),
    ];
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub paint: Paint,
    pub width: f64,
    pub align: Align,
    pub cap: Cap,
    pub join: Join,
    pub dash: Vec<f64>,
    pub dash_off: f64,
    /// (posizione 0..1, moltiplicatore sinistro, destro)
    pub profile: Vec<(f64, f64, f64)>,
    pub brush: Option<BrushKind>,
    /// penna inclinata: (posizione 0..1, direzione in radianti, quanto 0..1)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nib: Vec<(f64, f64, f64)>,
    #[serde(default)]
    pub start: Option<Tip>,
    #[serde(default)]
    pub end: Option<Tip>,
    #[serde(default = "one")]
    pub tip_size: f64,
    /// quanto possono allungarsi gli angoli a punta prima di essere smussati
    #[serde(default = "four")]
    pub miter: f64,
}
/// Punta all'estremità di una linea.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tip {
    Triangle,
    Stealth,
    Open,
    Dot,
    Diamond,
    Bar,
}
impl Tip {
    pub const ALL: [(Tip, &'static str); 6] = [
        (Tip::Triangle, "tip.triangle"), (Tip::Stealth, "tip.stealth"), (Tip::Open, "tip.open"),
        (Tip::Dot, "tip.dot"), (Tip::Diamond, "tip.diamond"), (Tip::Bar, "tip.bar"),
    ];
}
impl Stroke {
    pub fn new(c: Color, width: f64) -> Self {
        Stroke {
            paint: Paint::Solid(c), width, align: Align::Center, cap: Cap::Butt, join: Join::Miter,
            dash: vec![], dash_off: 0., profile: vec![], brush: None, nib: vec![], start: None, end: None, tip_size: 1., miter: 4.,
        }
    }
    pub fn plain(&self) -> bool {
        self.align == Align::Center && self.profile.is_empty() && self.nib.is_empty() && self.brush.is_none() && self.start.is_none() && self.end.is_none()
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Look {
    Fill { paint: Paint, evenodd: bool },
    Stroke(Stroke),
}
/// Una voce del pannello Aspetto: se ne possono impilare quante se ne vuole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppItem {
    pub look: Look,
    pub opacity: f32,
    pub visible: bool,
    pub overprint: bool,
}
impl AppItem {
    pub fn fill(p: Paint) -> Self {
        AppItem { look: Look::Fill { paint: p, evenodd: false }, opacity: 1., visible: true, overprint: false }
    }
    pub fn stroke(s: Stroke) -> Self {
        AppItem { look: Look::Stroke(s), opacity: 1., visible: true, overprint: false }
    }
    pub fn paint(&self) -> &Paint {
        match &self.look {
            Look::Fill { paint, .. } => paint,
            Look::Stroke(s) => &s.paint,
        }
    }
    pub fn paint_mut(&mut self) -> &mut Paint {
        match &mut self.look {
            Look::Fill { paint, .. } => paint,
            Look::Stroke(s) => &mut s.paint,
        }
    }
}
/// Dal basso verso l'alto.
pub type Style = Vec<AppItem>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BlendMode {
    #[default]
    Normal, Multiply, Screen, Overlay, Darken, Lighten, ColorDodge, ColorBurn,
    HardLight, SoftLight, Difference, Exclusion, Hue, Saturation, Color, Luminosity,
}
impl BlendMode {
    pub const ALL: [(BlendMode, &'static str, &'static str, &'static str); 16] = [
        (BlendMode::Normal, "blend.normal", "normal", "Normal"),
        (BlendMode::Multiply, "blend.multiply", "multiply", "Multiply"),
        (BlendMode::Screen, "blend.screen", "screen", "Screen"),
        (BlendMode::Overlay, "blend.overlay", "overlay", "Overlay"),
        (BlendMode::Darken, "blend.darken", "darken", "Darken"),
        (BlendMode::Lighten, "blend.lighten", "lighten", "Lighten"),
        (BlendMode::ColorDodge, "blend.color_dodge", "color-dodge", "ColorDodge"),
        (BlendMode::ColorBurn, "blend.color_burn", "color-burn", "ColorBurn"),
        (BlendMode::HardLight, "blend.hard_light", "hard-light", "HardLight"),
        (BlendMode::SoftLight, "blend.soft_light", "soft-light", "SoftLight"),
        (BlendMode::Difference, "blend.difference", "difference", "Difference"),
        (BlendMode::Exclusion, "blend.exclusion", "exclusion", "Exclusion"),
        (BlendMode::Hue, "blend.hue", "hue", "Hue"),
        (BlendMode::Saturation, "blend.saturation", "saturation", "Saturation"),
        (BlendMode::Color, "blend.color", "color", "Color"),
        (BlendMode::Luminosity, "blend.luminosity", "luminosity", "Luminosity"),
    ];
    pub fn info(self) -> (&'static str, &'static str, &'static str) {
        let t = Self::ALL[self as usize];
        (t.1, t.2, t.3)
    }
}

// ---------- Effetti non distruttivi ----------
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    Offset(f64),
    RoundCorners(f64),
    Roughen { size: f64, detail: f64, seed: u32 },
    ZigZag { size: f64, period: f64, smooth: bool },
    Twist(f64),
    Arc(f64),
    Wave { size: f64, period: f64 },
    Mirror { vertical: bool, gap: f64 },
    /// non è più nel menu: lo fa la griglia. Resta per i documenti che lo usano
    RepeatLinear { n: u32, dx: f64, dy: f64 },
    /// colonne e righe, con lo spazio fra una copia e l'altra; ogni colonna scende di `sy` più della precedente, ogni riga va a destra di `sx`
    RepeatGrid { cols: u32, rows: u32, gx: f64, gy: f64, #[serde(default)] sx: f64, #[serde(default)] sy: f64, #[serde(default)] brick: Brick },
    RepeatRadial { n: u32, radius: f64 },
    /// quattro angoli in coordinate locali (NO, NE, SE, SO)
    Perspective([Point; 4]),
}
/// A mattoni: una riga sì e una no, o una colonna sì e una no, si sposta di mezzo passo. Mai tutte e due.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Brick { #[default] No, Rows, Cols }
impl Effect {
    pub fn name(&self) -> &'static str {
        match self {
            Effect::Offset(_) => tr("effect.offset"),
            Effect::RoundCorners(_) => tr("effect.rounded_corners"),
            Effect::Roughen { .. } => tr("effect.roughen"),
            Effect::ZigZag { .. } => tr("effect.zigzag"),
            Effect::Twist(_) => tr("effect.twist"),
            Effect::Arc(_) => tr("effect.arc"),
            Effect::Wave { .. } => tr("effect.wave"),
            Effect::Mirror { .. } => tr("effect.mirror"),
            Effect::RepeatLinear { .. } => tr("effect.repeat_in_a_line"),
            Effect::RepeatGrid { .. } => tr("effect.repeat_on_a_grid"),
            Effect::RepeatRadial { .. } => tr("effect.repeat_in_a_circle"),
            Effect::Perspective(_) => tr("effect.perspective"),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Extrude {
    pub depth: f64,
    pub rx: f64,
    pub ry: f64,
    pub rz: f64,
    pub persp: f64,
}
/// Piega 2.5D: la parte oltre la linea si ribalta e mostra il retro.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fold {
    /// posizione della linea 0..1 lungo la direzione
    pub pos: f64,
    pub angle: f64,
    pub back: Color,
    pub shade: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow {
    pub dx: f64,
    pub dy: f64,
    pub blur: f64,
    pub color: Color,
    /// 0..1: quanto l'ombra resta piena prima di sfumare
    #[serde(default)]
    pub spread: f64,
    /// diffusa: tutt'intorno, senza spostamento
    #[serde(default)]
    pub soft: bool,
}
impl Shadow {
    /// Ombra esterna: spostata, come da una luce di lato.
    pub fn drop() -> Shadow {
        Shadow { dx: 4., dy: 6., blur: 6., color: Color { a: 0.4, ..Color::black() }, spread: 0., soft: false }
    }
    /// Ombra diffusa: un alone morbido su tutti i lati.
    pub fn soft() -> Shadow {
        Shadow { dx: 0., dy: 0., blur: 16., color: Color { a: 0.5, ..Color::black() }, spread: 0.35, soft: true }
    }
    /// Fattore che applica `spread` alla trasparenza dopo la sfocatura.
    pub fn gain(&self) -> f64 {
        1. / (1. - self.spread.clamp(0., 0.95))
    }
}

// ---------- Nodi ----------
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoLayout {
    pub vertical: bool,
    pub gap: f64,
    pub pad: f64,
    /// 0 inizio, 1 centro, 2 fine
    pub align: u8,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub s: String,
    pub family: String,
    pub size: f64,
    pub weight: u16,
    pub italic: bool,
    /// larghezza del riquadro: il testo va a capo, non si deforma
    pub box_w: Option<f64>,
    pub align: u8,
    pub line_h: f64,
    pub spacing: f64,
    #[serde(default)]
    pub dir: Dir,
    #[serde(default)]
    pub orient: Orient,
    /// segue il tracciato di un altro oggetto
    pub on_path: Option<Id>,
    /// tratti con uno stile proprio; vuoto = tutto uguale. Le lunghezze sommate fanno quella del testo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<Run>,
}
impl Text {
    /// Scritto in colonne. Lungo un tracciato la direzione è quella del tracciato.
    pub fn vertical(&self) -> bool { self.dir != Dir::Horizontal && self.on_path.is_none() }
}
/// Direzione di scrittura.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dir {
    #[default]
    Horizontal,
    /// in colonne, da destra a sinistra: giapponese, cinese
    Rl,
    /// in colonne, da sinistra a destra: mongolo, scritte sui dorsi
    Lr,
}
/// Come stanno le lettere nel testo verticale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Orient {
    /// dritte quelle cinesi, giapponesi e coreane; coricate le altre
    #[default]
    Auto,
    Upright,
    Sideways,
}
/// Differenze di un tratto rispetto al resto del testo.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fmt {
    pub family: Option<String>,
    pub size: Option<f64>,
    pub weight: Option<u16>,
    pub italic: Option<bool>,
    pub spacing: Option<f64>,
    /// spostamento dalla linea di base, verso l'alto, in proporzione alla dimensione
    pub shift: Option<f64>,
    pub style: Option<Style>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// lunghezza in byte
    pub n: usize,
    #[serde(flatten)]
    pub f: Fmt,
}
/// Motivo: una mattonella w × h che si ripete.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub id: Id,
    pub name: String,
    pub w: f64,
    pub h: f64,
    pub nodes: Vec<Arc<Node>>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageData {
    #[serde(with = "b64")]
    pub bytes: Arc<Vec<u8>>,
    pub w: u32,
    pub h: u32,
    /// se l'immagine è un fotogramma: da quale video e da quale istante
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoRef>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoRef {
    /// il video resta un file a parte: nel documento c'è solo il fotogramma scelto
    pub path: String,
    pub t: f64,
    pub dur: f64,
    pub fps: f64,
}
mod b64 {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde::{Deserialize, Deserializer, Serializer};
    use std::sync::Arc;
    pub fn serialize<S: Serializer>(v: &Arc<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(v.as_slice()))
    }
    pub fn deserialize<'a, D: Deserializer<'a>>(d: D) -> Result<Arc<Vec<u8>>, D::Error> {
        STANDARD.decode(String::deserialize(d)?).map(Arc::new).map_err(serde::de::Error::custom)
    }
}
/// Parte di ellisse. Angoli in gradi, in senso orario da destra.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EArc {
    pub a0: f64,
    pub a1: f64,
    pub mode: ArcMode,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArcMode {
    /// chiuso sul centro
    Pie,
    /// chiuso dalla corda
    Chord,
    Open,
}
impl EArc {
    /// ampiezza in gradi, fra 0 escluso e 360
    pub fn sweep(&self) -> f64 {
        let s = (self.a1 - self.a0).rem_euclid(360.);
        if s < 1e-6 { 360. } else { s }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Group { children: Vec<Arc<Node>>, layer: bool, clip: bool, layout: Option<AutoLayout> },
    Path(Vec<SubPath>),
    Rect { x: f64, y: f64, w: f64, h: f64, r: f64 },
    Ellipse { cx: f64, cy: f64, rx: f64, ry: f64, #[serde(default)] arc: Option<EArc> },
    Star { cx: f64, cy: f64, n: u32, r1: f64, r2: f64, rot: f64, poly: bool },
    Spiral { cx: f64, cy: f64, r: f64, turns: f64 },
    Text(Text),
    Image(ImageData),
    /// Fusione dal vivo fra i due estremi
    Blend { a: Arc<Node>, b: Arc<Node>, steps: u32, ease: f64 },
    Net(Network),
    Clone(Id),
    Graph(crate::nodes::Graph),
    Chart(crate::chart::Chart),
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Which { #[default] All, Convex, Concave }
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Corners {
    pub r: f64,
    pub which: Which,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: Id,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub xf: Affine,
    pub opacity: f32,
    pub mode: BlendMode,
    pub blur: f64,
    pub shadow: Option<Shadow>,
    pub style: Style,
    /// raggio degli angoli: non tocca i nodi, a 0 si rivede il tracciato originale
    #[serde(default)]
    pub corners: Corners,
    pub effects: Vec<Effect>,
    /// posto sulla griglia prospettica; la deformazione è l'effetto Prospettiva, calcolato da qui
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<crate::persp::Plane>,
    pub extrude: Option<Extrude>,
    pub fold: Option<Fold>,
    /// ritaglio diretto non distruttivo, coordinate locali
    pub crop: Option<Rect>,
    /// ignorato dall'allineamento ottico (es. ® o ™)
    pub optical_ignore: bool,
    pub kind: Kind,
}
impl Node {
    pub fn new(name: &str, kind: Kind, style: Style) -> Node {
        Node {
            id: new_id(), name: name.into(), visible: true, locked: false, xf: Affine::IDENTITY,
            opacity: 1., mode: BlendMode::Normal, blur: 0., shadow: None, style, corners: Corners::default(), effects: vec![], plane: None,
            extrude: None, fold: None, crop: None, optical_ignore: false, kind,
        }
    }
    pub fn group(name: &str, children: Vec<Arc<Node>>, layer: bool) -> Node {
        Node::new(name, Kind::Group { children, layer, clip: false, layout: None }, vec![])
    }
    pub fn children(&self) -> Option<&Vec<Arc<Node>>> {
        match &self.kind {
            Kind::Group { children, .. } => Some(children),
            _ => None,
        }
    }
    pub fn children_mut(&mut self) -> Option<&mut Vec<Arc<Node>>> {
        match &mut self.kind {
            Kind::Group { children, .. } => Some(children),
            _ => None,
        }
    }
    /// Il testo dell'oggetto: di un testo o del titolo di un grafico.
    pub fn text(&self) -> Option<&Text> {
        match &self.kind { Kind::Text(t) => Some(t), Kind::Chart(c) => Some(&c.title), _ => None }
    }
    pub fn text_mut(&mut self) -> Option<&mut Text> {
        match &mut self.kind { Kind::Text(t) => Some(t), Kind::Chart(c) => Some(&mut c.title), _ => None }
    }
    /// Tutti gli aspetti dell'oggetto: il suo, quelli dei tratti di testo, quelli delle parti di un grafico.
    pub fn styles(&self) -> Vec<&Style> {
        let mut v = vec![&self.style];
        if let Some(t) = self.text() { v.extend(t.runs.iter().filter_map(|r| r.f.style.as_ref())) }
        if let Kind::Chart(c) = &self.kind { v.extend(c.parts.iter().map(|p| &p.style)) }
        v
    }
    pub fn styles_mut(&mut self) -> Vec<&mut Style> {
        let mut v = vec![&mut self.style];
        match &mut self.kind {
            Kind::Text(t) => v.extend(t.runs.iter_mut().filter_map(|r| r.f.style.as_mut())),
            Kind::Chart(c) => {
                v.extend(c.parts.iter_mut().map(|p| &mut p.style));
                v.extend(c.title.runs.iter_mut().filter_map(|r| r.f.style.as_mut()));
            }
            _ => {}
        }
        v
    }
    /// Ogni riempimento dell'oggetto, comprese le regioni di una rete e gli estremi di una fusione.
    pub fn paints_mut(&mut self, f: &mut dyn FnMut(&mut Paint)) {
        self.styles_mut().into_iter().flatten().for_each(|s| f(s.paint_mut()));
        match &mut self.kind {
            Kind::Net(n) => n.faces.iter_mut().filter_map(|f| f.paint.as_mut()).for_each(f),
            Kind::Blend { a, b, .. } => [a, b].into_iter().for_each(|n| Arc::make_mut(n).paints_mut(f)),
            Kind::Group { children, .. } => children.iter_mut().for_each(|n| Arc::make_mut(n).paints_mut(f)),
            _ => {}
        }
    }
    pub fn is_clip(&self) -> bool {
        matches!(self.kind, Kind::Group { clip: true, .. })
    }
    pub fn is_layer(&self) -> bool {
        matches!(self.kind, Kind::Group { layer: true, .. })
    }
    /// Contorno locale senza effetti (solo forme elementari).
    pub fn base_path(&self) -> Option<BezPath> {
        Some(match &self.kind {
            Kind::Path(s) => subs_to_bez(s),
            Kind::Rect { x, y, w, h, r } => {
                let rc = Rect::new(*x, *y, x + w, y + h);
                if *r > 0. {
                    round_rect(rc, r.min(w.abs() / 2.).min(h.abs() / 2.), 0.01)
                } else {
                    rc.to_path(0.1)
                }
            }
            Kind::Ellipse { cx, cy, rx, ry, arc: Some(a) } => {
                let mut b = BezPath::new();
                let (c, r) = (Point::new(*cx, *cy), Vec2::new(rx.abs(), ry.abs()));
                let arc = kurbo::Arc { center: c, radii: r, start_angle: a.a0.to_radians(), sweep_angle: a.sweep().to_radians(), x_rotation: 0. };
                let st = c + Vec2::new(r.x * arc.start_angle.cos(), r.y * arc.start_angle.sin());
                if a.mode == ArcMode::Pie {
                    b.move_to(c);
                    b.line_to(st);
                } else {
                    b.move_to(st);
                }
                b.extend(arc.append_iter(0.01));
                if a.mode != ArcMode::Open {
                    b.close_path();
                }
                b
            }
            Kind::Ellipse { cx, cy, rx, ry, arc: None } => {
                ellipse_path(Point::new(*cx, *cy), rx.abs(), ry.abs())
            }
            Kind::Star { cx, cy, n, r1, r2, rot, poly } => {
                let mut b = BezPath::new();
                let n = (*n).max(3);
                let m = if *poly { n } else { n * 2 };
                for i in 0..m {
                    let a = rot + std::f64::consts::TAU * i as f64 / m as f64 - std::f64::consts::FRAC_PI_2;
                    let r = if *poly || i % 2 == 0 { *r1 } else { *r2 };
                    let p = Point::new(cx + r * a.cos(), cy + r * a.sin());
                    if i == 0 { b.move_to(p) } else { b.line_to(p) }
                }
                b.close_path();
                b
            }
            Kind::Spiral { cx, cy, r, turns } => {
                let n = (turns.abs() * 24.).ceil().max(8.) as usize;
                let pts: Vec<Point> = (0..=n)
                    .map(|i| {
                        let t = i as f64 / n as f64;
                        let a = t * turns * std::f64::consts::TAU;
                        Point::new(cx + r * t * a.cos(), cy + r * t * a.sin())
                    })
                    .collect();
                crate::geom::fit_curve(&pts, r.abs() * 0.001 + 0.001, false)
            }
            _ => return None,
        })
    }
    /// Applica la trasformazione alla geometria (non ai contorni). false = tipo non supportato.
    pub fn bake(&mut self, a: Affine) -> bool {
        let c = a.as_coeffs();
        let axis = c[1].abs() < 1e-9 && c[2].abs() < 1e-9;
        let uniform = (c[0].abs() - c[3].abs()).abs() < 1e-9;
        let ok = match &mut self.kind {
            Kind::Path(s) => {
                s.iter_mut().for_each(|s| s.transform(a));
                true
            }
            Kind::Rect { x, y, w, h, .. } if axis => {
                let r = a.transform_rect_bbox(Rect::new(*x, *y, *x + *w, *y + *h));
                (*x, *y, *w, *h) = (r.x0, r.y0, r.width(), r.height());
                true
            }
            // un grafico si ricompone nelle nuove misure: testi e barre non si deformano
            Kind::Chart(g) if axis && c[0] > 0. && c[3] > 0. => {
                let r = a.transform_rect_bbox(g.frame());
                (g.x, g.y, g.w, g.h) = (r.x0, r.y0, r.width(), r.height());
                g.parts.iter_mut().flat_map(|p| p.style.iter_mut()).for_each(|s| s.paint_mut().transform(a));
                true
            }
            Kind::Ellipse { cx, cy, rx, ry, arc } if axis && (arc.is_none() || (c[0] > 0. && c[3] > 0.)) => {
                let p = a * Point::new(*cx, *cy);
                (*cx, *cy, *rx, *ry) = (p.x, p.y, *rx * c[0].abs(), *ry * c[3].abs());
                true
            }
            Kind::Star { cx, cy, r1, r2, .. } if axis && uniform && c[0] > 0. && c[3] > 0. => {
                let p = a * Point::new(*cx, *cy);
                (*cx, *cy, *r1, *r2) = (p.x, p.y, *r1 * c[0], *r2 * c[0]);
                true
            }
            Kind::Net(n) => {
                n.verts.iter_mut().for_each(|v| *v = a * *v);
                for e in &mut n.edges {
                    e.ha = a * e.ha;
                    e.hb = a * e.hb;
                }
                n.faces.iter_mut().filter_map(|f| f.paint.as_mut()).for_each(|p| p.transform(a));
                true
            }
            _ => false,
        };
        if ok {
            self.style.iter_mut().for_each(|s| s.paint_mut().transform(a));
            // specchiando il tratto si specchia anche l'inclinazione della penna, sempre per la via più corta
            for s in &mut self.style {
                let Look::Stroke(k) = &mut s.look else { continue };
                let mut last: Option<f64> = None;
                for n in &mut k.nib {
                    let v = Vec2::from_angle(n.1);
                    let g = Vec2::new(c[0] * v.x + c[2] * v.y, c[1] * v.x + c[3] * v.y).atan2();
                    let pi = std::f64::consts::PI;
                    n.1 = last.map_or(g, |l| l + (g - l) - ((g - l) / pi).round() * pi);
                    last = Some(n.1);
                }
            }
            for e in &mut self.effects {
                if let Effect::Perspective(q) = e {
                    q.iter_mut().for_each(|p| *p = a * *p);
                }
            }
            if let Some(r) = &mut self.crop {
                *r = a.transform_rect_bbox(*r);
            }
        }
        ok
    }
}

// ---------- Documento ----------
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Artboard {
    pub name: String,
    pub rect: Rect,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weave {
    pub upper: Id,
    pub lower: Id,
    /// punto dell'incrocio nelle coordinate locali di `upper`
    pub at: Point,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PerspGrid {
    pub on: bool,
    pub left: Point,
    pub right: Point,
    pub origin: Point,
    /// lo spigolo è in fondo e le pareti vengono avanti: una stanza vista da dentro
    #[serde(default)]
    pub inside: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub layers: Vec<Arc<Node>>,
    pub boards: Vec<Artboard>,
    pub swatches: Vec<Color>,
    pub guides: Vec<(bool, f64)>,
    pub grid: f64,
    pub weaves: Vec<Weave>,
    #[serde(default)]
    pub patterns: Vec<Pattern>,
    pub constraints: Vec<crate::constraints::Constraint>,
    pub sheet: crate::sheet::Sheet,
    pub persp: PerspGrid,
    pub bleed: f64,
    /// i colori nuovi nascono in CMYK
    #[serde(default)]
    pub cmyk: bool,
    /// punti per pollice delle immagini esportate; il disegno resta vettoriale
    #[serde(default = "ppi96")]
    pub ppi: f64,
}
fn ppi96() -> f64 {
    96.
}
impl Doc {
    pub fn new(w: f64, h: f64) -> Doc {
        Doc {
            layers: vec![Arc::new(Node::group(tr("ui.first_layer"), vec![], true))],
            boards: vec![Artboard { name: tr("ui.first_artboard").into(), rect: Rect::new(0., 0., w, h) }],
            swatches: crate::color::default_swatches(),
            guides: vec![], grid: 10., weaves: vec![], constraints: vec![],
            sheet: Default::default(), patterns: vec![],
            persp: PerspGrid {
                on: false,
                left: Point::new(-w * 0.4, h * 0.35), right: Point::new(w * 1.4, h * 0.35),
                origin: Point::new(w * 0.5, h * 0.8),
                inside: false,
            },
            bleed: 0.,
            cmyk: false,
            ppi: 96.,
        }
    }
    pub fn pattern(&self, id: Id) -> Option<&Pattern> {
        self.patterns.iter().find(|p| p.id == id)
    }
    /// Colore che rappresenta un riempimento nei pannelli: di un motivo, il primo che contiene.
    pub fn sign(&self, p: &Paint) -> Color {
        let mut p = p.clone();
        for _ in 0..4 {
            let Paint::Pattern { id, .. } = p else { break };
            let mut first = None;
            for n in self.pattern(id).map(|q| q.nodes.clone()).unwrap_or_default() { if first.is_none() { Arc::unwrap_or_clone(n).paints_mut(&mut |q| { first.get_or_insert(q.clone()); }) } }
            match first { Some(q) => p = q, None => break }
        }
        p.main_color()
    }
    /// Motivi usati da questi oggetti, compresi quelli dentro altri motivi.
    pub fn used_patterns(&self, nodes: &[Arc<Node>]) -> Vec<Pattern> {
        let mut out: Vec<Pattern> = vec![];
        let mut todo = nodes.to_vec();
        while let Some(mut n) = todo.pop() {
            let mut ids = vec![];
            Arc::make_mut(&mut n).paints_mut(&mut |p| if let Paint::Pattern { id, .. } = p { ids.push(*id) });
            for i in ids {
                if let Some(p) = self.pattern(i).filter(|p| !out.iter().any(|o| o.id == p.id)) {
                    out.push(p.clone());
                    todo.extend(p.nodes.iter().cloned());
                }
            }
        }
        out
    }
    /// Aggiunge i motivi che mancano, per oggetti arrivati da un altro documento.
    pub fn adopt(&mut self, v: &[Pattern]) {
        for p in v { if self.pattern(p.id).is_none() { self.patterns.push(p.clone()) } }
    }
    /// Cambia ogni riempimento del documento, motivi compresi.
    pub fn paints_mut(&mut self, f: &mut dyn FnMut(&mut Paint)) {
        self.layers.iter_mut().for_each(|l| Arc::make_mut(l).paints_mut(f));
        self.patterns.iter_mut().flat_map(|p| p.nodes.iter_mut()).for_each(|l| Arc::make_mut(l).paints_mut(f));
    }
    pub fn find(&self, id: Id) -> Option<(&Arc<Node>, Affine)> {
        fn rec(v: &[Arc<Node>], id: Id, a: Affine) -> Option<(&Arc<Node>, Affine)> {
            for n in v {
                if n.id == id {
                    return Some((n, a));
                }
                if let Some(c) = n.children() {
                    if let Some(r) = rec(c, id, a * n.xf) {
                        return Some(r);
                    }
                }
            }
            None
        }
        rec(&self.layers, id, Affine::IDENTITY)
    }
    pub fn node(&self, id: Id) -> Option<&Node> {
        self.find(id).map(|n| &**n.0)
    }
    /// Trasformazione locale -> documento, compresa quella del nodo.
    pub fn world(&self, id: Id) -> Affine {
        self.find(id).map(|(n, a)| a * n.xf).unwrap_or_default()
    }
    pub fn parent_world(&self, id: Id) -> Affine {
        self.find(id).map(|n| n.1).unwrap_or_default()
    }
    pub fn edit(&mut self, id: Id, f: impl FnOnce(&mut Node)) -> bool {
        fn contains(n: &Node, id: Id) -> bool {
            n.id == id || n.children().is_some_and(|c| c.iter().any(|c| contains(c, id)))
        }
        fn rec<'a>(v: &'a mut [Arc<Node>], id: Id) -> Option<&'a mut Node> {
            let i = v.iter().position(|n| contains(n, id))?;
            let n = Arc::make_mut(&mut v[i]);
            if n.id == id {
                return Some(n);
            }
            rec(n.children_mut()?, id)
        }
        match rec(&mut self.layers, id) {
            Some(n) => {
                f(n);
                true
            }
            None => false,
        }
    }
    /// Lista che contiene il nodo, con la sua posizione.
    pub fn siblings<R>(&mut self, id: Id, f: impl FnOnce(&mut Vec<Arc<Node>>, usize) -> R) -> Option<R> {
        if let Some(i) = self.layers.iter().position(|n| n.id == id) {
            return Some(f(&mut self.layers, i));
        }
        let p = self.parent(id)?;
        let mut out = None;
        self.edit(p, |n| {
            let c = n.children_mut().unwrap();
            let i = c.iter().position(|n| n.id == id).unwrap();
            out = Some(f(c, i));
        });
        out
    }
    pub fn parent(&self, id: Id) -> Option<Id> {
        fn rec(n: &Node, id: Id) -> Option<Id> {
            let c = n.children()?;
            if c.iter().any(|c| c.id == id) {
                return Some(n.id);
            }
            c.iter().find_map(|c| rec(c, id))
        }
        self.layers.iter().find_map(|l| rec(l, id))
    }
    pub fn remove(&mut self, id: Id) -> Option<Arc<Node>> {
        self.siblings(id, |v, i| v.remove(i))
    }
    /// Tutti i nodi in ordine di disegno (gruppi compresi).
    /// Come `walk`, ma salta ciò che è nascosto o bloccato, anche tramite livelli e gruppi.
    pub fn walk_editable(&self) -> Vec<(Arc<Node>, Affine)> {
        fn rec(v: &[Arc<Node>], a: Affine, out: &mut Vec<(Arc<Node>, Affine)>) {
            for n in v.iter().filter(|n| n.visible && !n.locked) {
                out.push((n.clone(), a * n.xf));
                if let Some(c) = n.children() { rec(c, a * n.xf, out) }
            }
        }
        let mut o = vec![];
        rec(&self.layers, Affine::IDENTITY, &mut o);
        o
    }
    pub fn walk(&self) -> Vec<(Arc<Node>, Affine)> {
        fn rec(v: &[Arc<Node>], a: Affine, out: &mut Vec<(Arc<Node>, Affine)>) {
            for n in v {
                out.push((n.clone(), a * n.xf));
                if let Some(c) = n.children() {
                    rec(c, a * n.xf, out);
                }
            }
        }
        let mut o = vec![];
        rec(&self.layers, Affine::IDENTITY, &mut o);
        o
    }
    pub fn bounds(&self) -> Rect {
        self.boards.iter().map(|b| b.rect).reduce(|a, b| a.union(b)).unwrap_or(Rect::new(0., 0., 100., 100.))
    }
}

pub fn reid(n: &mut Node) {
    n.id = new_id();
    if let Some(c) = n.children_mut() {
        c.iter_mut().for_each(|c| reid(Arc::make_mut(c)));
    }
}
/// L'ellisse di kurbo non termina con una chiusura: senza, sarebbe trattata da linea aperta.
pub fn ellipse_path(c: Point, rx: f64, ry: f64) -> BezPath {
    let mut b = kurbo::Ellipse::new(c, (rx, ry), 0.).to_path(0.01);
    if !matches!(b.elements().last(), Some(kurbo::PathEl::ClosePath)) { b.close_path() }
    b
}
pub fn path_bbox(b: &BezPath) -> Rect {
    if b.elements().is_empty() { Rect::ZERO } else { b.bounding_box() }
}
