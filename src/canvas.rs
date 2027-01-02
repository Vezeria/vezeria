//! Tela: vista, strumenti, maniglie e sovraimpressioni.
use crate::i18n::{tr, trf};
use crate::magnet;
use crate::app::*;
use crate::constraints;
use crate::geom::{self, Arc1};
use crate::icons::{self, Tool};
use crate::model::*;
use crate::ops;
use crate::scene::{self, Cmd};
use crate::vcs::Change;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Key, Painter, Pos2, Stroke as Line, StrokeKind};
use kurbo::{Affine, BezPath, ParamCurve, ParamCurveNearest, Point, Rect, Shape, Vec2};
use std::sync::Arc;

const ACC: Color32 = Color32::from_rgb(38, 132, 255);
const SNAP: Color32 = Color32::from_rgb(255, 64, 160);

#[derive(Clone, Copy, Default)]
pub struct View {
    o: Pos2,
    z: f64,
    pan: Vec2,
}
impl View {
    fn s(&self, p: Point) -> Pos2 {
        pos2((p.x * self.z + self.pan.x) as f32 + self.o.x, (p.y * self.z + self.pan.y) as f32 + self.o.y)
    }
    fn d(&self, p: Pos2) -> Point {
        Point::new(((p.x - self.o.x) as f64 - self.pan.x) / self.z, ((p.y - self.o.y) as f64 - self.pan.y) / self.z)
    }
}
#[derive(Clone, Debug)]
enum Drag {
    Pan(Pos2, Vec2),
    Marquee(Point),
    Lasso(Point),
    Move(Point),
    Handle { i: usize, frame: Affine, r: Rect, id: Option<Id> },
    /// centro, angolo di partenza e dove si è premuto
    Rotate { c: Point, a0: f64, from: Point },
    Skew { vert: bool, frame: Affine, r: Rect, id: Option<Id>, from: Point },
    ArcH { id: Id, end: bool },
    Shape(Point),
    Free,
    /// selezione di lettere: testo e punto di partenza
    Letters(Id, usize),
    Seg(Point),
    Nodes(Point),
    Hnd { id: Id, sub: usize, i: usize, out: bool },
    NetH { id: Id, e: usize, b: bool },
    Bend { id: Id, sub: usize, i: usize, t: f64, from: Point },
    Grad { id: Id, item: usize, h: usize },
    GradNew { id: Id, item: usize, from: Point },
    Width { id: Id, item: usize, k: usize },
    Crop { id: Id, i: usize, r: Rect },
    Guide { vert: bool, i: usize },
    Board { i: usize, new: bool, from: Point, r: Rect, edge: Option<usize> },
    PageCrop { i: usize, from: Point },
    Persp(u8),
    PenH,
}
/// A cosa si attacca la calamita.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Magnet {
    pub on: bool,
    pub points: bool,
    pub edges: bool,
    pub bounds: bool,
    pub guides: bool,
    pub grid: bool,
}
impl Default for Magnet {
    fn default() -> Self {
        Magnet { on: true, points: true, edges: true, bounds: true, guides: true, grid: true }
    }
}
impl Magnet {
    pub fn load() -> Magnet {
        let Some(s) = crate::i18n::setting("magnet").filter(|s| s.len() == 6) else { return Magnet::default() };
        let b: Vec<bool> = s.chars().map(|c| c == '1').collect();
        Magnet { on: b[0], points: b[1], edges: b[2], bounds: b[3], guides: b[4], grid: b[5] }
    }
    pub fn save(&self) {
        let s: String = [self.on, self.points, self.edges, self.bounds, self.guides, self.grid].iter().map(|b| if *b { '1' } else { '0' }).collect();
        crate::i18n::set_setting("magnet", &s);
    }
}
pub struct Canvas {
    pub center: Point,
    /// parte di documento visibile sullo schermo
    pub vis: Rect,
    pub edit_text: Option<(Id, bool)>,
    pub preview: Option<Doc>,
    pub menu: Option<crate::menu::Menu>,
    /// forma intermedia del menu: 0 come la prima, 1 come la seconda
    pub half: f64,
    /// dove sta la tela nella finestra
    pub area: egui::Rect,
    pub deco: crate::decorate::Deco,
    drag: Option<(Drag, String)>,
    base: Option<Doc>,
    pen: Vec<PNode>,
    /// tracciato esistente che la Penna sta prolungando: oggetto, sottotracciato, nodi di partenza
    cont: Option<(Id, usize, usize)>,
    /// tracciato in corso prima di ogni clic della Penna, e passi annullati da ripetere
    pen_past: Vec<PenStep>,
    pen_next: Vec<PenStep>,
    /// revisione del documento all'ultimo annullamento: se poi cambia, i passi non si possono più ripetere
    pen_rev: u64,
    /// distingue un disegno a Penna dagli altri nella Cronologia
    pen_id: Id,
    /// i punti in corso sono quelli di un tracciato già finito, riaperto dalla Cronologia e non ancora cambiato
    pen_replay: bool,
    /// figure della voce di Cronologia sotto il mouse
    pub light: Option<Light>,
    pub tidy: crate::tidy::TidyState,
    /// grafi che adesso non disegnano niente e dove si trovano: sulla tela ne resta un'icona
    ghosts: ((Id, u64), Vec<(Id, Point)>),
    /// spazi che il Secchiello considera chiusi, in pixel dello schermo
    pub gap: f64,
    pts: Vec<Point>,
    snaps: (Vec<f64>, Vec<f64>),
    /// righe della parete a cui è agganciata la figura in prospettiva
    walls: crate::persp::Hits,
    knife: Blade,
    build: Builder,
    /// punti (e se sono centri) e tracciati a cui la calamita può attaccarsi, in coordinate documento
    targets: (Vec<(Point, &'static str)>, Vec<(Rect, BezPath)>),
    /// per cosa sono stati raccolti i bersagli: scheda, revisione, vista, calamita, esclusi
    seen_for: Option<(usize, u64, Rect, Magnet, Vec<Id>)>,
    /// dove atterrerà il prossimo clic, e i nodi con cui è allineato
    aim: Option<Point>,
    hit_from: Vec<Point>,
    pen_hit: Option<Point>,
    /// Alt toccato: il prossimo punto prosegue dritto
    straight: bool,
    tap: Tap,
    /// punto agganciato e tipo: chiave del testo da mostrare
    hitp: Option<(Point, &'static str)>,
    pub lasso: bool,
    /// direzione dei testi nuovi
    pub text_dir: Dir,
    hit: (Option<f64>, Option<f64>),
    blend: Option<Id>,
    measure: Option<(Point, Point)>,
    pub star_n: u32,
    pub poly: bool,
    pub brush: Option<BrushKind>,
    pub size: f64,
    pub radius: f64,
    pub gmode: GMode,
    pub diff: (Color, Color),
    pub deep: bool,
    pub board: usize,
    /// il prossimo trascinamento con lo strumento Tavole ritaglia la pagina
    pub page_crop: bool,
    /// contagocce del pannello Colore: il prossimo clic prende un colore dallo schermo
    pub dropper: bool,
    /// lente: punto, revisione, zoom e colori attorno
    loupe: Option<(Point, u64, f64, Vec<Color32>)>,
    pub color_tol: f64,
    pub color_strokes: bool,
    /// stato della penna per ogni punto di `pts`
    pen_in: Vec<crate::pen::Touch>,
    pen_now: crate::pen::Touch,
    /// una penna con pressione è stata usata almeno una volta
    pub pen_seen: bool,
    pub pen_force: bool,
    pub pen_tilt: bool,
    /// larghezza del tratto più leggero
    pub pen_min: f64,
    /// strumento da riprendere dopo aver usato la gomma sul retro
    flip: Option<Tool>,
    /// Ctrl mentre si disegna: origine e punto sulla direzione bloccata
    lock: Option<(Point, Point)>,
    /// dove si è premuto con la Penna, finché non è un vero trascinamento
    pen_at: Option<Pos2>,
    last_sp: Pos2,
    /// selezione per cui si è già deciso se il colore va al riempimento o al contorno
    slot_for: Option<Id>,
    slot_auto: bool,
    /// altezza della tela all'ultimo fotogramma
    tall: f32,
    /// ultimo colore scelto con "Seleziona per colore"
    picked: Option<Color>,
}
impl Default for Canvas {
    fn default() -> Self {
        Canvas {
            center: Point::ZERO, vis: Rect::ZERO, edit_text: None, preview: None, menu: None, half: 0.5, area: egui::Rect::NOTHING, deco: Default::default(), drag: None, base: None, pen: vec![], cont: None, pen_past: vec![], pen_next: vec![], pen_rev: 0, pen_id: 0, pen_replay: false, light: None, tidy: crate::tidy::TidyState::new(), ghosts: Default::default(), gap: 6., pts: vec![], snaps: Default::default(), walls: [None; 2], knife: Default::default(), build: Builder { zones: crate::i18n::setting("builder").as_deref() == Some("zones"), ..Default::default() }, targets: Default::default(), seen_for: None, aim: None, hit_from: vec![], pen_hit: None, straight: false, tap: Tap::default(), hitp: None, lasso: false, text_dir: Dir::Horizontal,
            hit: (None, None), blend: None, measure: None, star_n: 5, poly: false, brush: Some(BrushKind::Taper), size: 12., radius: 0.,
            gmode: GMode::Kind(GradKind::Linear), diff: (Color::rgb8(255, 170, 90), Color::rgb8(50, 70, 170)), deep: false, board: 0, page_crop: false, dropper: false, loupe: None, color_tol: 2., color_strokes: false, picked: None, pen_in: vec![], pen_now: Default::default(), pen_seen: false, pen_force: true, pen_tilt: true, pen_min: 0.03, flip: None, lock: None, pen_at: None, slot_for: None, slot_auto: false, tall: 0., last_sp: Pos2::ZERO,
        }
    }
}
type PenStep = (Vec<PNode>, Option<(Id, usize, usize)>);
/// Come è nato un tracciato: lo stato della Penna prima del primo clic e dopo ognuno.
pub struct PenLog {
    pub id: Id,
    pub steps: Vec<PenStep>,
}
impl Canvas {
    /// Da chiamare prima di ogni clic che cambia il tracciato in corso.
    fn pen_mark(&mut self) {
        if self.pen_past.is_empty() { self.pen_id = new_id() }
        self.pen_past.push((self.pen.clone(), self.cont));
        self.pen_next.clear();
        self.pen_replay = false;
    }
    fn pen_log(&self) -> PenLog {
        let mut steps = self.pen_past.clone();
        steps.push((self.pen.clone(), self.cont));
        // il doppio clic finale lascia due passi uguali
        steps.dedup();
        PenLog { id: self.pen_id, steps }
    }
    /// Riprende un tracciato finito com'era dopo il clic `j`.
    pub fn pen_load(&mut self, l: &PenLog, j: usize, rev: u64) {
        self.pen_clear();
        let j = j.min(l.steps.len() - 1);
        self.pen_past = l.steps[..j].to_vec();
        (self.pen, self.cont) = l.steps[j].clone();
        self.pen_next = l.steps[j + 1..].iter().rev().cloned().collect();
        (self.pen_id, self.pen_rev, self.pen_replay) = (l.id, rev, true);
    }
    /// Il tracciato in corso, se è ancora quello finito e annullato `l`.
    pub fn pen_same(&self, l: Option<&PenLog>) -> bool {
        self.pen_replay && l.is_some_and(|l| l.id == self.pen_id)
    }
    pub fn pen_live(&self) -> (Id, bool) {
        (self.pen_id, self.cont.is_some() || self.pen_next.last().is_some_and(|s| s.1.is_some()))
    }
    pub fn pen_clear(&mut self) {
        self.pen_replay = false;
        self.pen.clear();
        self.cont = None;
        self.pen_past.clear();
        self.pen_next.clear();
    }
    /// I nodi del tracciato in corso dopo il clic `j` (0: prima del primo).
    pub fn pen_nodes(&self, j: usize) -> Option<&Vec<PNode>> {
        let n = self.pen_past.len();
        match j.cmp(&n) {
            std::cmp::Ordering::Less => Some(&self.pen_past[j].0),
            std::cmp::Ordering::Equal => Some(&self.pen),
            _ => self.pen_next.get((self.pen_next.len() + n).checked_sub(j)?).map(|s| &s.0),
        }
    }
    pub fn pen_can(&self, redo: bool, rev: u64) -> bool {
        if redo { !self.pen_next.is_empty() && (!self.pen.is_empty() || self.pen_rev == rev) } else { !self.pen.is_empty() }
    }
    /// Clic della Penna annullabili e ripetibili adesso.
    pub fn pen_steps(&self, rev: u64) -> (usize, usize) {
        (self.pen_past.len(), if self.pen_can(true, rev) { self.pen_next.len() } else { 0 })
    }
    /// Annulla o ripete un clic della Penna. false: la Penna non sta disegnando, quindi tocca al documento.
    pub fn pen_step(&mut self, redo: bool, rev: u64) -> bool {
        // a metà tracciato il documento non deve cambiare, nemmeno se non c'è un passo da ripetere
        if !self.pen_can(redo, rev) { return !self.pen.is_empty() }
        let to = if redo { self.pen_next.pop() } else { self.pen_past.pop() }.unwrap_or_default();
        let from = (std::mem::replace(&mut self.pen, to.0), std::mem::replace(&mut self.cont, to.1));
        if redo { self.pen_past.push(from) } else { self.pen_next.push(from) }
        // il pulsante può essere ancora premuto: la maniglia che si stava tirando non esiste più
        if matches!(self.drag, Some((Drag::PenH, _))) { self.drag = None }
        (self.pen_at, self.lock, self.pen_rev) = (None, None, rev);
        true
    }
    /// Nessuna operazione in corso con il mouse o la penna.
    pub fn idle(&self) -> bool {
        self.drag.is_none() && self.pen.is_empty()
    }
    fn clear_hits(&mut self) { (self.hit, self.hitp) = ((None, None), None); self.pen_hit = None; self.hit_from.clear() }
    pub fn reset(&mut self) {
        (self.aim, self.seen_for) = (None, None);
        self.pen_hit = None; self.hit_from.clear();
        self.menu = None;
        self.page_crop = false;
        self.dropper = false;
        self.picked = None;
        (self.drag, self.base, self.blend, self.measure, self.edit_text, self.preview) = (None, None, None, None, None, None);
        self.pen_clear();
        self.pts.clear();
        self.hit = (None, None);
        self.hitp = None;
        self.knife = Default::default();
    }
}
/// Un tasto premuto e lasciato subito, senza fare altro. Su molti Linux Alt+clic muove la finestra e il clic non arriva:
/// toccare Alt e poi cliccare funziona dappertutto.
#[derive(Default)]
struct Tap(Option<(f64, bool)>);
impl Tap {
    /// `busy`: nel frattempo è successo altro. Vero nel momento in cui il tasto è stato toccato.
    fn feed(&mut self, on: bool, busy: bool, time: f64) -> bool {
        match (on, self.0) {
            (true, None) => { self.0 = Some((time, busy)); false }
            (true, Some((t, b))) => { self.0 = Some((t, b || busy)); false }
            (false, Some((t, b))) => { self.0 = None; !b && !busy && time - t < 0.5 }
            _ => false,
        }
    }
}
/// Costruttore di forme: che cosa c'è sotto il puntatore e che cosa si è già attraversato.
#[derive(Default)]
struct Builder {
    /// unisce le zone invece di togliere le linee
    zones: bool,
    plan: Option<crate::build::Plan>,
    over: Option<usize>,
    hit: Vec<usize>,
}
/// Coltello: da dove parte il taglio e dove può finire.
#[derive(Default)]
pub struct Blade {
    edges: Option<crate::knife::Edges>,
    start: Option<(Id, Point)>,
    /// punto del bordo sotto il puntatore
    over: Option<(Id, Point)>,
    /// da `start` a `over` si divide davvero qualcosa
    ready: bool,
    down: Option<Pos2>,
}
/// Figure da illuminare. Di quelle che adesso non ci sono si vede la sagoma che avevano.
pub struct Light {
    /// scheda, revisione e voce per cui è stato calcolato
    pub key: (Id, u64, usize),
    pub shapes: Vec<BezPath>,
    pub point: Option<Point>,
}
fn line(p: &Painter, v: &View, b: &BezPath, st: Line) {
    let k = v.z;
    let m = Affine::translate(Vec2::new(v.o.x as f64, v.o.y as f64) + v.pan) * Affine::scale(k);
    for (l, c) in geom::flatten(&(m * b.clone()), 0.3) {
        let mut q: Vec<Pos2> = l.iter().map(|p| pos2(p.x as f32, p.y as f32)).collect();
        // negli spigoli molto acuti il disegno allungherebbe una punta anche per tutto lo schermo: lì la linea si divide
        let ends = (q[0], q[q.len() - 1]);
        q.dedup_by(|b, a| (*b - *a).length() < 0.4);
        if q.len() < 2 { q = vec![ends.0, ends.1] }
        let n = q.len();
        let sharp = |i: usize| { let (a, b) = (q[i] - q[(i + n - 1) % n], q[(i + 1) % n] - q[i]); a.dot(b) < -0.3 * a.length() * b.length() };
        let cuts: Vec<usize> = (if c { 0 } else { 1 }..if c { n } else { n - 1 }).filter(|i| sharp(*i)).collect();
        if cuts.is_empty() {
            p.add(if c { egui::Shape::closed_line(q, st) } else { egui::Shape::line(q, st) });
            continue;
        }
        let run = |a: usize, b: usize| { p.add(egui::Shape::line((a..=b).map(|i| q[i % n]).collect(), st)); };
        if !c { run(0, cuts[0]) }
        cuts.windows(2).for_each(|w| run(w[0], w[1]));
        let last = cuts[cuts.len() - 1];
        if c { run(last, cuts[0] + n) } else { run(last, n - 1) }
    }
}
fn square(p: &Painter, c: Pos2, r: f32, on: bool) {
    p.rect(egui::Rect::from_center_size(c, vec2(r * 2., r * 2.)), 0., if on { ACC } else { Color32::WHITE }, Line::new(1.2_f32, ACC), StrokeKind::Middle);
}
fn dot(p: &Painter, c: Pos2, r: f32, on: bool) {
    p.circle(c, r, if on { ACC } else { Color32::WHITE }, Line::new(1.2_f32, ACC));
}
fn label(p: &Painter, at: Pos2, s: String) {
    let g = p.layout_no_wrap(s, FontId::proportional(12.), Color32::WHITE);
    let r = egui::Rect::from_min_size(at, g.size()).expand2(vec2(5., 2.));
    p.rect_filled(r, 3., Color32::from_rgba_unmultiplied(20, 20, 20, 225));
    p.galley(at, g, Color32::WHITE);
}
/// Passo della griglia visibile a questo ingrandimento: rimpicciolendo resta una linea ogni 5, poi ogni 25...
/// Lo usano sia il disegno sia la calamita, così ci si aggancia soltanto a ciò che si vede.
fn grid_step(g: f64, zoom: f64) -> Option<f64> {
    if !(g > 0. && g.is_finite() && zoom > 0.) { return None }
    let mut g = g;
    while g * zoom < 8. { g *= 5. }
    Some(g)
}
/// Quadretti della griglia prospettica: cinque passi di quella normale, come le sue righe più scure.
fn persp_step(d: &Doc, zoom: f64) -> Option<f64> { grid_step(d.grid * 5., zoom) }
fn corner(r: Rect, i: usize) -> Point {
    let (x, y) = [(0., 0.), (0.5, 0.), (1., 0.), (1., 0.5), (1., 1.), (0.5, 1.), (0., 1.), (0., 0.5)][i];
    Point::new(r.x0 + r.width() * x, r.y0 + r.height() * y)
}
fn egc(c: &Color) -> Color32 {
    let r = crate::color::to_rgba(c);
    Color32::from_rgba_unmultiplied(crate::color::b8(r[0]), crate::color::b8(r[1]), crate::color::b8(r[2]), crate::color::b8(r[3]))
}
fn flat_index(s: &[SubPath], mut i: usize) -> Option<(usize, usize)> {
    for (k, p) in s.iter().enumerate() {
        if i < p.nodes.len() {
            return Some((k, i));
        }
        i -= p.nodes.len();
    }
    None
}
fn grad_points(p: &Paint) -> Vec<Point> {
    match p {
        Paint::Solid(_) | Paint::Pattern { .. } => vec![],
        Paint::Grad { stops, p0, p1, .. } => {
            let mut v = vec![*p0, *p1];
            if stops.len() > 2 {
                v.extend(stops[1..stops.len() - 1].iter().map(|s| p0.lerp(*p1, s.t as f64)));
            }
            v
        }
        Paint::Freeform(v) => v.iter().map(|p| p.0).collect(),
        Paint::Diffusion(v) => v.iter().flat_map(|c| c.path.nodes.iter().map(|n| n.p)).collect(),
    }
}
impl App {
    fn frame(&self) -> Option<(Affine, Rect, Option<Id>)> {
        let t = self.t();
        let s = ops::tops(&t.doc, &t.sel);
        match s.len() {
            0 => None,
            1 => {
                if self.cv.ghosts.1.iter().any(|g| g.0 == s[0]) { return None }
                let n = t.doc.node(s[0])?;
                Some((t.doc.world(s[0]), scene::local_bounds(&t.doc, n), Some(s[0])))
            }
            _ => Some((Affine::IDENTITY, ops::sel_bounds(&t.doc, &s)?, None)),
        }
    }
    /// voce dell'aspetto su cui lavorano colore, gradiente e larghezza
    pub fn item_of(&self, n: &Node) -> Option<usize> {
        self.pn.item.filter(|i| *i < n.style.len()).or_else(|| n.style.iter().rposition(|s| matches!(s.look, Look::Stroke(_)) == (self.slot == Slot::Stroke)))
    }
    /// Un oggetto con il solo contorno (una pennellata, un anello) riceve il colore sul contorno, non su un riempimento che non ha.
    fn follow_slot(&mut self) {
        let id = self.t().sel.first().copied();
        if self.cv.slot_for == id { return }
        self.cv.slot_for = id;
        if std::mem::take(&mut self.cv.slot_auto) { self.slot = Slot::Fill }
        let only = id.and_then(|i| self.t().doc.node(i)).is_some_and(|n| !n.style.is_empty() && n.style.iter().all(|s| matches!(s.look, Look::Stroke(_))) && !matches!(n.kind, Kind::Net(_)));
        if only && self.slot == Slot::Fill { self.slot = Slot::Stroke; self.cv.slot_auto = true }
    }
    fn find_ghosts(&mut self) {
        let t = self.t();
        let key = (t.uid, t.rev);
        if self.cv.ghosts.0 == key { return }
        let v = t.doc.walk_editable().iter().filter(|(n, _)| matches!(n.kind, Kind::Graph(_)) && scene::local_bounds(&t.doc, n).size().max_side() < 1e-6).map(|(n, w)| (n.id, *w * Point::ZERO)).collect();
        self.cv.ghosts = (key, v);
    }
    fn ghost_at(&self, v: &View, sp: Pos2) -> Option<Id> {
        self.cv.ghosts.1.iter().rev().find(|g| (v.s(g.1) - sp).abs().max_elem() <= 15.).map(|g| g.0)
    }
    /// Se un pannello si apre in basso e copre l'oggetto scelto, la vista si sposta quanto basta.
    fn keep_in_view(&mut self, r: egui::Rect) {
        let was = std::mem::replace(&mut self.cv.tall, r.height());
        if was - r.height() < 60. || self.t().sel.is_empty() { return }
        let Some(b) = ops::sel_bounds(&self.t().doc, &self.t().sel) else { return };
        let v = View { o: r.min, z: self.t().zoom, pan: self.t().pan };
        let over = v.s(Point::new(b.x1, b.y1)).y + 24. - r.max.y;
        // senza far sparire il bordo alto di un oggetto più grande della tela
        let room = (v.s(b.origin()).y - 24. - r.min.y).max(0.);
        if over > 0. { self.tab().pan.y -= over.min(room) as f64 }
    }
    fn begin(&mut self, d: Drag, label: &str) {
        self.cv.base = Some(self.t().doc.clone());
        self.cv.drag = Some((d, label.into()));
    }
    fn live(&mut self, f: impl FnOnce(&mut Doc)) {
        let mut d = self.cv.base.clone().unwrap_or_else(|| self.t().doc.clone());
        f(&mut d);
        let s = self.t().sel.clone();
        let m = ops::settle(&mut d, &s);
        let t = self.tab();
        t.doc = d;
        t.rev += 1;
        if let Some(m) = m.first() {
            self.say(m.clone());
        }
    }
    /// Calamita sulla griglia prospettica: le stesse scelte di quella normale.
    fn pull(&self, v: &View, off: bool) -> Option<crate::persp::Pull> {
        let (m, d) = (self.magnet, &self.t().doc);
        (m.on && !off).then(|| crate::persp::Pull { step: persp_step(d, v.z).filter(|_| m.grid && d.persp.on), bounds: m.bounds, zoom: v.z })
    }
    fn collect_snaps(&mut self) {
        // disegnando, anche l'oggetto scelto attira: di solito è quello appena fatto
        let skip: Vec<Id> = if matches!(self.tool, Tool::Select | Tool::Node | Tool::Persp) { self.t().sel.clone() } else { vec![] };
        let (t, m) = (self.t(), self.magnet);
        let key = (self.cur, t.rev, self.cv.vis, m, skip.clone());
        if self.cv.seen_for.as_ref() == Some(&key) && self.tool != Tool::Node { return }
        self.collect(&skip);
        self.cv.seen_for = Some(key);
    }
    fn collect(&mut self, skip: &[Id]) {
        let (t, m) = (self.t(), self.magnet);
        // un oggetto fuori dallo schermo attirerebbe verso linee di cui non si vede l'origine
        let vis = self.cv.vis;
        let seen = |r: &Rect| r.x0 <= vis.x1 && r.x1 >= vis.x0 && r.y0 <= vis.y1 && r.y1 >= vis.y0;
        let (mut x, mut y, mut pts, mut paths) = (vec![], vec![], vec![], vec![]);
        if !m.on {
            (self.cv.snaps, self.cv.targets) = Default::default();
            return;
        }
        let mut add = |r: Rect| {
            x.extend([r.x0, r.center().x, r.x1]);
            y.extend([r.y0, r.center().y, r.y1]);
        };
        if m.bounds {
            t.doc.boards.iter().for_each(|b| add(b.rect));
            for l in t.doc.layers.iter().filter(|l| l.visible) {
                for c in l.children().unwrap().iter().filter(|c| c.visible && !c.locked && !skip.contains(&c.id)).take(3000) {
                    if let Some(r) = ops::world_bounds(&t.doc, c.id).filter(|r| r.width() < 1e6 && seen(r)) {
                        add(r);
                    }
                }
            }
        }
        if m.points || m.edges {
            // foglie visibili non selezionate; con lo strumento Nodi valgono anche i nodi fermi dell'oggetto stesso
            fn leaves(v: &[Arc<Node>], a: Affine, sel: &[Id], o: &mut Vec<(Arc<Node>, Affine)>) {
                for n in v.iter().filter(|n| n.visible && !sel.contains(&n.id)) {
                    match n.children() {
                        Some(c) => leaves(c, a * n.xf, sel, o),
                        None => o.push((n.clone(), a * n.xf)),
                    }
                }
            }
            let mut l = vec![];
            leaves(&t.doc.layers, Affine::IDENTITY, skip, &mut l);
            for (n, w) in l {
                if ops::world_bounds(&t.doc, n.id).is_some_and(|r| !seen(&r)) { continue }
                if m.points {
                    if let Some(r) = ops::world_bounds(&t.doc, n.id).filter(|r| r.area() > 0.) { pts.push((r.center(), magnet::CENTER)) }
                }
                // le lettere avrebbero centinaia di punti: per il testo basta l'ingombro
                if matches!(n.kind, Kind::Text(_) | Kind::Clone(_) | Kind::Graph(_) | Kind::Blend { .. }) { continue }
                let b = match &n.kind { Kind::Net(net) => Some(net.edges_path()), _ => scene::node_path(&t.doc, &n) };
                let Some(b) = b.map(|b| w * b).filter(|b| !b.elements().is_empty() && b.elements().len() < 4000) else { continue };
                if m.points && pts.len() < 40_000 { pts.extend(b.segments().flat_map(|s| [Some((s.start(), magnet::POINT)), Some((s.end(), magnet::POINT)), if let kurbo::PathSeg::Line(l) = s { Some((l.eval(0.5), magnet::MIDDLE)) } else { None }]).flatten()) }
                if m.edges && paths.len() < 5000 { paths.push((b.bounding_box(), b)) }
            }
            if self.tool == Tool::Node && m.points {
                for id in self.node_targets() {
                    let w = t.doc.world(id);
                    pts.extend(constraints::points(t.doc.node(id).unwrap()).iter().enumerate().filter(|(k, _)| !t.nsel.contains(&(id, *k))).map(|(_, p)| (w * *p, magnet::POINT)));
                }
            }
        }
        (self.cv.snaps, self.cv.targets) = ((x, y), (pts, paths));
    }
    /// Scarto da applicare per agganciare i punti dati: prima ai punti, poi ai lati, infine agli allineamenti.
    fn snap_d(&mut self, moving: &[Point], xs: &[f64], ys: &[f64], v: &View, off: bool) -> Vec2 {
        self.cv.clear_hits();
        if !self.magnet.on || off {
            return Vec2::ZERO;
        }
        let near_pt = 9. / v.z;
        let mut best: Option<(f64, Vec2, Point, &'static str)> = None;
        for a in moving {
            for (t, c) in &self.cv.targets.0 {
                let d = *t - *a;
                if d.x.abs() < near_pt && d.y.abs() < near_pt && d.hypot() < best.map_or(near_pt, |b| b.0) {
                    best = Some((d.hypot(), d, *t, *c));
                }
            }
        }
        if best.is_none() {
            let tol = 7. / v.z;
            for a in moving {
                for (r, b) in &self.cv.targets.1 {
                    if !r.inflate(tol, tol).contains(*a) { continue }
                    for s in b.segments() {
                        let n = s.nearest(*a, 1e-3);
                        let d = n.distance_sq.sqrt();
                        if d < best.map_or(tol, |b| b.0) {
                            let q = s.eval(n.t);
                            best = Some((d, q - *a, q, magnet::EDGE));
                        }
                    }
                }
            }
        }
        if let Some((_, d, q, k)) = best {
            self.cv.hitp = Some((q, k));
            return d;
        }
        let tol = 6. / v.z;
        // solo le linee disegnate adesso: quelle nascoste dallo zoom non devono attirare
        let g = grid_step(self.t().doc.grid, v.z).filter(|_| self.magnet.grid && self.grid);
        // fra due linee resta sempre spazio per appoggiarsi liberamente
        let grid_tol = g.map_or(0., |g| tol.min(g * 0.3));
        let near = |c: &[f64], s: &[f64]| {
            let mut b: Option<(f64, f64)> = None;
            for a in c {
                for (t, tol) in s.iter().map(|t| (*t, tol)).chain(g.map(|g| ((a / g).round() * g, grid_tol))) {
                    if (t - a).abs() < b.map_or(tol, |b| b.0.abs().min(tol)) {
                        b = Some((t - a, t));
                    }
                }
            }
            b
        };
        let guides = |vert: bool| self.t().doc.guides.iter().filter(|g| self.magnet.guides && g.0 == vert).map(|g| g.1).collect::<Vec<_>>();
        let (a, b) = (near(xs, &[&self.cv.snaps.0[..], &guides(true)].concat()), near(ys, &[&self.cv.snaps.1[..], &guides(false)].concat()));
        self.cv.hit = (a.map(|a| a.1), b.map(|b| b.1));
        Vec2::new(a.map_or(0., |a| a.0), b.map_or(0., |b| b.0))
    }
    fn snap_p(&mut self, p: Point, v: &View, off: bool) -> Point {
        self.aim_at(p, v, off, &[], true, None)
    }
    /// Porta un punto sul bersaglio più importante lì vicino. `own`: nodi del tracciato in corso; `edges`: anche lati e curve;
    /// `ray`: senza lasciare la semiretta che parte da quel punto in quella direzione.
    fn aim_at(&mut self, p: Point, v: &View, off: bool, own: &[PNode], edges: bool, ray: Option<(Point, Vec2)>) -> Point {
        self.cv.clear_hits();
        let m = self.magnet;
        let aim = if !m.on || off { ray.map(|r| magnet::Field { zoom: v.z, ..Default::default() }.along(r.0, r.1, p)) } else {
            let d = &self.t().doc;
            let guides = |vert: bool| d.guides.iter().filter(|g| m.guides && g.0 == vert).map(|g| g.1).collect::<Vec<_>>();
            let (last, rest) = own.split_last().map_or((None, own), |(l, r)| (Some(l.p), r));
            let path = SubPath { nodes: own.to_vec(), closed: false };
            let pen_grid = (self.tool == Tool::Pen && d.persp.on).then_some(&d.persp);
            let f = magnet::Field {
                pen_grid,
                zoom: v.z, points: &self.cv.targets.0, paths: if m.edges && edges { &self.cv.targets.1 } else { &[] }, bounds: if pen_grid.is_some() { (&[], &[]) } else { (&self.cv.snaps.0, &self.cv.snaps.1) }, guides: (guides(true), guides(false)),
                own: if m.points || m.bounds { rest.iter().map(|n| n.p).collect() } else { vec![] }, last, align: m.bounds,
                own_path: if m.edges && edges && own.len() > 1 { path.bez() } else { BezPath::new() },
                grid: grid_step(d.grid, v.z).filter(|_| m.grid && self.grid && pen_grid.is_none()), crossings: self.tool == Tool::Pen,
                persp: persp_step(d, v.z).filter(|_| m.grid && d.persp.on).map(|s| (&d.persp, s)),
                own_points: m.points,
            };
            match ray { Some(r) => Some(f.along(r.0, r.1, p)), None => f.snap(p) }
        };
        let Some(a) = aim else { return p };
        if self.tool == Tool::Pen && self.t().doc.persp.on && !a.from.is_empty() {
            self.cv.pen_hit = Some(a.p);
        }
        (self.cv.hit, self.cv.hitp, self.cv.hit_from) = (a.lines, a.what.map(|k| (a.p, k)), a.from);
        if let Some(r) = ray { self.cv.lock = Some((r.0, a.p)) }
        a.p
    }
    /// Dove va la punta della Penna. Maiusc: a passi di 15°. Alt: dritta lungo la tangente dell'ultimo nodo. Ctrl: senza calamita.
    fn pen_aim(&mut self, q: Point, v: &View, m: egui::Modifiers) -> Point {
        let own = self.cv.pen.clone();
        let ray = own.last().and_then(|n| if let Some(s) = step(m) { Some(lock_angle(n.p, q, s) - n.p) } else if m.alt { tangent(&own, false) } else { None }.map(|u| (n.p, u))).filter(|r| r.1.hypot() > 1e-9);
        self.aim_at(q, v, m.command, &own, true, ray)
    }
    /// Punti dell'oggetto trascinato che la calamita prova ad attaccare.
    fn own_points(doc: &Doc, sel: &[Id]) -> Vec<Point> {
        let mut o: Vec<Point> = vec![];
        for id in ops::tops(doc, sel) {
            let Some(n) = doc.node(id) else { continue };
            if !matches!(n.kind, Kind::Text(_)) {
                if let Some(b) = ops::doc_path(doc, id) { o.extend(b.segments().map(|s| s.start())) }
            }
            if let Some(r) = ops::world_bounds(doc, id) { o.push(r.center()) }
        }
        let k = o.len().div_ceil(48).max(1);
        o.into_iter().step_by(k).collect()
    }
    /// Oggetti toccati dal lazo.
    fn in_lasso(doc: &Doc, id: Id, lasso: &geom::Poly) -> bool {
        let Some(n) = doc.node(id).filter(|n| n.visible && !n.locked) else { return false };
        if let Some(c) = n.children() {
            return c.iter().any(|c| Self::in_lasso(doc, c.id, lasso));
        }
        match ops::doc_path(doc, id) {
            Some(b) => geom::flatten(&b, 1.).iter().any(|l| l.0.iter().any(|p| geom::poly_contains(lasso, *p))),
            None => ops::world_bounds(doc, id).is_some_and(|r| (0..8).any(|i| geom::poly_contains(lasso, corner(r, i))) || geom::poly_contains(lasso, r.center())),
        }
    }
    /// Estremità dei tracciati aperti: oggetto, indice del nodo, posizione nel documento.
    fn open_ends(&self) -> Vec<(Id, usize, Point)> {
        let d = &self.t().doc;
        let mut o = vec![];
        for (n, w) in &d.walk_editable() {
            if let Kind::Path(s) = &n.kind {
                let mut k = 0;
                for p in s {
                    if !p.closed && p.nodes.len() > 1 {
                        o.push((n.id, k, *w * p.nodes[0].p));
                        o.push((n.id, k + p.nodes.len() - 1, *w * p.nodes[p.nodes.len() - 1].p));
                    }
                    k += p.nodes.len();
                }
            }
        }
        o
    }
    fn end_at(&self, v: &View, sp: Pos2) -> Option<(Id, usize)> {
        self.open_ends().into_iter().map(|(i, k, p)| (v.s(p).distance(sp), i, k)).filter(|e| e.0 < 9.).min_by(|a, b| a.0.total_cmp(&b.0)).map(|e| (e.1, e.2))
    }
    /// Nodi di un tracciato aperto in coordinate documento, orientati in modo che `flat` sia l'ultimo.
    fn nodes_to(&self, id: Id, flat: usize) -> Option<(usize, Vec<PNode>)> {
        let d = &self.t().doc;
        let Kind::Path(s) = &d.node(id)?.kind else { return None };
        let (i, start) = ops::open_end(s, flat)?;
        let mut q = s[i].clone();
        q.transform(d.world(id));
        if start { ops::reverse_sub(&mut q) }
        Some((i, q.nodes))
    }
    pub fn finish_pen(&mut self, closed: bool) {
        // riaperto dalla Cronologia e lasciato intero: torna quello che era, con le modifiche che lo seguono
        if !closed && self.cv.pen_same(self.t().redo.last().and_then(|r| r.2.as_deref())) && !self.cv.pen.is_empty() && self.cv.pen_steps(self.t().rev).1 == 0 {
            return self.undo(true);
        }
        self.end_pen(closed, None);
    }
    /// `other`: tracciato raggiunto dalla Penna, assorbito nel risultato.
    fn end_pen(&mut self, closed: bool, other: Option<(Id, usize)>) {
        let log = self.cv.pen_log();
        self.end_pen_as(closed, other, log);
    }
    /// `log`: i clic da tenere nella Cronologia insieme al tracciato.
    fn end_pen_as(&mut self, closed: bool, other: Option<(Id, usize)>, log: PenLog) {
        let t = self.tab();
        t.last = Default::default();
        let before = t.rev;
        self.put_pen(closed, other);
        let t = self.tab();
        if let Some(u) = t.undo.last_mut().filter(|_| t.rev != before) { u.2 = Some(Arc::new(log)) }
    }
    fn put_pen(&mut self, closed: bool, other: Option<(Id, usize)>) {
        let n = std::mem::take(&mut self.cv.pen);
        self.cv.drag = None;
        let cont = self.cv.cont.take();
        self.cv.pen_clear();
        if let Some((id, i)) = cont.map(|c| (c.0, c.1)).or(other) {
            if other.is_none() && !closed && cont.is_some_and(|c| c.2 == n.len()) { return }
            let gone = other.filter(|o| *o != (id, i));
            self.change(tr("ui.continue_path"), |d| {
                let inv = d.world(id).inverse();
                let mut q = SubPath { nodes: n, closed };
                q.transform(inv);
                d.edit(id, |x| if let Kind::Path(s) = &mut x.kind {
                    s[i] = q;
                    if let Some((_, k)) = gone.filter(|g| g.0 == id) { s.remove(k); }
                });
                if let Some((o, k)) = gone.filter(|g| g.0 != id) {
                    let mut empty = false;
                    d.edit(o, |x| if let Kind::Path(s) = &mut x.kind { s.remove(k); empty = s.is_empty() });
                    if empty { d.remove(o); }
                }
            });
            self.tab().sel = vec![id];
            return;
        }
        if n.len() > 1 {
            let mut st = self.current_style();
            if !closed && self.stroke.is_none() {
                st.push(AppItem::stroke(Stroke::new(Color::black(), 1.5)));
                st.retain(|s| matches!(s.look, Look::Stroke(_)));
            }
            self.insert(tr("ui.pen_path"), Node::new(tr("ui.path"), Kind::Path(vec![SubPath { nodes: n, closed }]), st));
        }
    }
    /// Unisce i due nodi scelti, o le estremità più vicine degli oggetti selezionati.
    /// Due nodi scelti della stessa rete: si collegano con un bordo nuovo. false: non è il caso.
    fn join_net(&mut self) -> bool {
        let t = self.t();
        let v: Vec<(Id, usize)> = t.nsel.iter().copied().filter(|x| matches!(t.doc.node(x.0).map(|n| &n.kind), Some(Kind::Net(_)))).collect();
        let net = |i: Id| matches!(t.doc.node(i).map(|n| &n.kind), Some(Kind::Net(_)));
        if v.is_empty() {
            // solo la rete, senza nodi scelti
            if self.tool == Tool::Node && t.sel.len() == 1 && net(t.sel[0]) { self.say(tr("ui.net_pick_two")); return true }
            return false;
        }
        let [(id, a), (other, b)] = v[..] else { self.say(tr("ui.net_pick_two")); return true };
        if id != other { self.say(tr("ui.net_pick_two")); return true }
        let mut d = t.doc.clone();
        let mut ok = false;
        d.edit(id, |n| if let Kind::Net(n) = &mut n.kind { ok = n.connect(a, b) });
        if !ok { return true }
        self.face = None;
        self.change(tr("ui.join"), |x| *x = d);
        true
    }
    /// Sostituisce i nodi scelti con uno solo, nel loro baricentro.
    pub fn fuse(&mut self) {
        let t = self.t();
        let v = if self.tool == Tool::Node && !t.nsel.is_empty() { t.nsel.clone() } else { ops::nearest_ends(&t.doc, &t.sel).map(|(a, b)| vec![a, b]).unwrap_or_default() };
        let Some((id, _)) = v.first().copied() else { return self.say(tr("ui.fuse_needs")) };
        let mut d = t.doc.clone();
        let r = if matches!(d.node(id).map(|n| &n.kind), Some(Kind::Net(_))) && v.iter().all(|x| x.0 == id) {
            let k: Vec<usize> = v.iter().map(|x| x.1).collect();
            let mut r = None;
            d.edit(id, |n| if let Kind::Net(n) = &mut n.kind { r = n.fuse(&k) });
            r.map(|k| (id, k)).ok_or("ui.fuse_needs")
        } else { ops::fuse(&mut d, &v) };
        match r {
            Ok(x) => {
                self.face = None;
                self.change(tr("ui.fuse_nodes"), |y| *y = d);
                let node = self.tool == Tool::Node;
                let t = self.tab();
                t.nsel = if node { vec![x] } else { vec![] };
                t.sel.retain(|i| t.doc.find(*i).is_some());
                if !t.sel.contains(&x.0) { t.sel.push(x.0) }
            }
            Err(e) => self.say(tr(e)),
        }
    }
    /// I due nodi scelti sono già uniti: Collega diventa Scollega.
    pub fn joined(&self) -> bool { self.tool == Tool::Node && ops::linked(&self.t().doc, &self.t().nsel) }
    pub fn join(&mut self) {
        if self.joined() {
            let v = self.t().nsel.clone();
            self.face = None;
            let o = self.change(tr("ui.unlink"), |d| ops::unlink(d, &v)).unwrap_or_default();
            self.tab().nsel = o;
            return self.clean_sel();
        }
        if self.join_net() { return }
        let ends: Vec<(Id, usize)> = self.t().nsel.iter().copied().filter(|(i, k)| matches!(self.t().doc.node(*i).map(|n| &n.kind), Some(Kind::Path(s)) if ops::open_end(s, *k).is_some())).collect();
        let pair = if self.tool == Tool::Node && ends.len() == 2 { Some((ends[0], ends[1])) } else { ops::nearest_ends(&self.t().doc, &self.t().sel) };
        let Some((a, b)) = pair else { return self.say(tr("ui.join_needs_ends")) };
        let mut d = self.t().doc.clone();
        match ops::join(&mut d, a, b) {
            Ok(id) => {
                self.change(tr("ui.join"), |x| *x = d);
                let t = self.tab();
                t.nsel.clear();
                t.sel.retain(|i| t.doc.find(*i).is_some());
                if !t.sel.contains(&id) { t.sel.push(id) }
            }
            Err(e) => self.say(tr(e)),
        }
    }
    fn pour(&mut self, v: &View, q: Point) {
        let c = self.slot_colors().0.or_else(|| self.fill.as_ref().map(|p| p.main_color())).unwrap_or(Color::black());
        let (l, gap) = (self.t().layer, self.cv.gap / v.z);
        let mut d = self.t().doc.clone();
        match ops::bucket(&mut d, q, gap, Paint::Solid(crate::color::native(c)), l) {
            Ok(id) => {
                self.change(tr("tool.bucket"), |x| *x = d);
                // una zona di rete non diventa la selezione: il colore scelto dopo serve alla prossima
                let net = matches!(self.t().doc.node(id).map(|n| &n.kind), Some(Kind::Net(_)));
                self.tab().sel = if net { vec![] } else { vec![id] };
                self.slot = Slot::Fill;
                self.pn.item = None;
            }
            Err(e) => self.say(tr(e)),
        }
    }
    pub fn delete_nodes(&mut self) {
        let s = self.t().nsel.clone();
        self.change(tr("ui.delete_nodes"), |d| {
            let ids: std::collections::HashSet<Id> = s.iter().map(|x| x.0).collect();
            for id in ids {
                let mut empty = false;
                d.edit(id, |n| if let Kind::Net(net) = &mut n.kind {
                    net.drop_verts(&s.iter().filter(|x| x.0 == id).map(|x| x.1).collect::<Vec<_>>());
                    empty = net.edges.is_empty();
                } else if let Kind::Path(p) = &mut n.kind {
                    let mut k = 0;
                    for q in p.iter_mut() {
                        q.nodes.retain(|_| { k += 1; !s.contains(&(id, k - 1)) });
                    }
                    p.retain(|q| q.nodes.len() > 1);
                    empty = p.is_empty();
                });
                if empty { d.remove(id); }
            }
        });
        self.tab().nsel.clear();
        self.face = None;
        self.clean_sel();
    }
    /// modifica i nodi selezionati: riceve il sottotracciato e gli indici scelti
    fn nodes_op(&mut self, label: &str, f: impl Fn(&mut SubPath, &[usize])) {
        let s = self.t().nsel.clone();
        if s.is_empty() {
            return self.say(tr("ui.select_some_nodes"));
        }
        self.change(label, |d| {
            let ids: std::collections::BTreeSet<Id> = s.iter().map(|x| x.0).collect();
            for id in ids {
                d.edit(id, |n| if let Kind::Path(p) = &mut n.kind {
                    let mut k = 0;
                    for q in p.iter_mut() {
                        let l = q.nodes.len();
                        let v: Vec<usize> = (0..l).filter(|i| s.contains(&(id, k + i))).collect();
                        k += l;
                        if !v.is_empty() { f(q, &v) }
                    }
                });
            }
        });
    }
    pub fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing = vec2(2., 2.);
        let mut pick = None;
        for r in icons::TOOLS.chunks(2) {
            ui.horizontal(|ui| for t in r {
                let tip = format!("{}{}\n{}", tr(t.name), if t.key.is_empty() { String::new() } else { format!(" ({})", t.key) }, tr(t.hint));
                let d = icons::icon(t);
                if icons::button(ui, d, 30., self.tool == t.t, &tip).clicked() { pick = Some(t.t) }
            });
        }
        if let Some(t) = pick { self.set_tool(t) }
        ui.add_space(10.);
        // riempimento e contorno correnti, come primo piano / sfondo
        let (r, resp) = ui.allocate_exact_size(vec2(62., 52.), egui::Sense::click());
        let (f, s) = (egui::Rect::from_min_size(r.min + vec2(4., 2.), vec2(30., 30.)), egui::Rect::from_min_size(r.min + vec2(24., 18.), vec2(30., 30.)));
        let (fc, sc) = self.slot_colors();
        let p = ui.painter().clone();
        let none = |r: egui::Rect| { p.rect_filled(r, 0., Color32::WHITE); p.line_segment([r.left_bottom(), r.right_top()], Line::new(2_f32, Color32::RED)); };
        let ds = || {
            match &sc { Some(c) => { p.rect_filled(s, 0., egc(c)); p.rect_filled(s.shrink(8.), 0., Color32::from_gray(56)); } None => none(s) }
            p.rect_stroke(s, 0., Line::new(if self.slot == Slot::Stroke { 2. } else { 1_f32 }, if self.slot == Slot::Stroke { Color32::WHITE } else { Color32::BLACK }), StrokeKind::Outside);
        };
        let df = || {
            match &fc { Some(c) => { p.rect_filled(f, 0., egc(c)); } None => none(f) }
            p.rect_stroke(f, 0., Line::new(if self.slot == Slot::Fill { 2. } else { 1_f32 }, if self.slot == Slot::Fill { Color32::WHITE } else { Color32::BLACK }), StrokeKind::Outside);
        };
        if self.slot == Slot::Fill { ds(); df() } else { df(); ds() }
        if let (true, Some(q)) = (resp.clicked(), resp.interact_pointer_pos()) {
            let (a, b) = (f.contains(q), s.contains(q));
            self.slot = if a && b { self.slot } else if b { Slot::Stroke } else { Slot::Fill };
            self.pn.item = None;
        }
        resp.on_hover_text(tr("ui.fill_and_stroke_click_to_choose_which"));
    }
    fn slot_colors(&self) -> (Option<Color>, Option<Color>) {
        let part = self.part().and_then(|p| Some(p.view(self.t().doc.node(p.id())?)));
        match part.as_ref().or_else(|| self.t().sel.first().and_then(|i| self.t().doc.node(*i))).filter(|n| !n.style.is_empty()) {
            Some(n) => {
                let g = |st: bool| n.style.iter().rev().find(|s| matches!(s.look, Look::Stroke(_)) == st).map(|s| self.t().doc.sign(s.paint()));
                (g(false), g(true))
            }
            None => (self.fill.as_ref().map(|p| crate::color::native(self.t().doc.sign(p))), self.stroke.as_ref().map(|s| crate::color::native(self.t().doc.sign(&s.paint)))),
        }
    }
    pub fn options(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            self.magnet_buttons(ui);
            ui.separator();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| self.tool_options(ui));
        });
    }
    fn magnet_buttons(&mut self, ui: &mut egui::Ui) {
        let old = self.magnet;
        ui.spacing_mut().item_spacing.x = 2.;
        let arrow = ui.menu_button("  ", |ui| {
            ui.set_min_width(190.);
            ui.strong(tr("ui.snap_to"));
            let m = &mut self.magnet;
            for (v, k) in [(&mut m.points, "ui.snap_points"), (&mut m.guides, "ui.snap_guides"), (&mut m.edges, "ui.snap_edges"), (&mut m.bounds, "ui.snap_bounds"), (&mut m.grid, "ui.snap_grid")] {
                ui.add_enabled(m.on, egui::Checkbox::new(v, tr(k)));
            }
            ui.separator();
            ui.weak(tr("ui.snap_hint"));
        }).response.on_hover_text(tr("ui.snap_to"));
        icons::draw(ui.painter(), egui::Rect::from_center_size(arrow.rect.center(), vec2(13., 13.)), icons::DOWN, Color32::from_gray(210));
        if icons::button(ui, icons::MAGNET, 26., self.magnet.on, tr("ui.snap_tooltip")).clicked() { self.magnet.on = !self.magnet.on }
        ui.spacing_mut().item_spacing.x = 6.;
        // agganciarsi a una griglia invisibile confonderebbe: la si mostra
        if self.magnet.grid && !old.grid { self.grid = true }
        if self.magnet != old { self.magnet.save() }
    }
    /// Oggetto, tracciato o riempimento: tre modi di lavorare sulla stessa selezione.
    pub const MODES: [(Tool, &'static str, &'static str); 3] = [(Tool::Select, "ui.mode_object", "ui.mode_object_hint"), (Tool::Node, "ui.mode_path", "ui.mode_path_hint"), (Tool::Gradient, "ui.mode_fill", "ui.mode_fill_hint")];
    pub fn next_mode(&mut self) {
        let i = Self::MODES.iter().position(|m| m.0 == self.tool).map_or(0, |i| (i + 1) % 3);
        self.set_mode(Self::MODES[i].0);
    }
    pub fn set_mode(&mut self, t: Tool) {
        self.set_tool(t);
        if t == Tool::Node && !self.t().sel.is_empty() && self.node_targets().is_empty() { self.say(tr("ui.no_nodes_here")) }
    }
    fn selection_shape(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.x = 2.;
        if icons::button(ui, icons::MARQUEE, 26., !self.cv.lasso, tr("ui.marquee_tooltip")).clicked() { self.cv.lasso = false }
        if icons::button(ui, icons::LASSO, 26., self.cv.lasso, tr("ui.lasso_tooltip")).clicked() { self.cv.lasso = true }
        ui.spacing_mut().item_spacing.x = 6.;
        ui.separator();
    }
    fn tool_options(&mut self, ui: &mut egui::Ui) {
        let i = icons::info(self.tool);
        let wide = ui.available_width() > 1060.;
        let mut go = None;
        ui.spacing_mut().item_spacing.x = 2.;
        for (t, k, h) in Self::MODES {
            let tip = format!("{} ({})\n{}\n{}", tr(k), icons::info(t).key, tr(h), tr("ui.tab_changes_mode"));
            let on = self.tool == t;
            if wide {
                let b = egui::Button::new(egui::RichText::new(tr(k)).color(if on { Color32::WHITE } else { Color32::from_gray(215) })).fill(if on { crate::dialogs::ACCENT } else { Color32::from_gray(74) });
                if ui.add(b).on_hover_text(tip).clicked() { go = Some(t) }
            } else if icons::button(ui, icons::icon(icons::info(t)), 26., on, &tip).clicked() { go = Some(t) }
        }
        ui.spacing_mut().item_spacing.x = 6.;
        if let Some(t) = go { self.set_mode(t) }
        ui.separator();
        if !Self::MODES.iter().any(|m| m.0 == self.tool) {
            ui.strong(tr(i.name));
            ui.separator();
        }
        if matches!(self.tool, Tool::Select | Tool::Node) { self.selection_shape(ui) }
        match self.tool {
            Tool::Select => {
                ui.checkbox(&mut self.scale_strokes, tr("ui.scale_strokes"));
                ui.checkbox(&mut self.cv.deep, tr("ui.direct_selection_inside_groups"));
                ui.separator();
                self.align_bar(ui);
            }
            Tool::Node => {
                if ui.button(tr("ui.corner")).clicked() { self.nodes_op(tr("ui.corner"), |s, v| v.iter().for_each(|i| s.nodes[*i] = PNode::corner(s.nodes[*i].p))) }
                if ui.button(tr("ui.smooth")).clicked() { self.nodes_op(tr("ui.smooth_node"), |s, v| geom::auto_smooth(s, Some(v))) }
                if ui.button(tr("ui.g2_curvature")).on_hover_text(tr("ui.makes_the_curvature_of_the_path")).clicked() { self.nodes_op(tr("ui.g2_continuity"), |s, _| geom::make_g2(s)) }
                if ui.button(tr("ui.split_here")).clicked() { self.split_nodes() }
                let (name, hint) = if self.joined() { ("ui.unlink", "ui.unlink_hint") } else { ("ui.join", "ui.join_hint") };
                if ui.button(tr(name)).on_hover_text(tr(hint)).clicked() { self.join() }
                if ui.button(tr("ui.fuse")).on_hover_text(tr("ui.fuse_hint")).clicked() { self.fuse() }
                if ui.button(tr("ui.close_open")).clicked() { self.nodes_op(tr("ui.close_open_path"), |s, _| s.closed = !s.closed) }
                if ui.button(tr("ui.convert_to_path")).clicked() { self.convert_to_path() }
                ui.checkbox(&mut self.comb, tr("ui.curvature_comb"));
            }
            Tool::Brush | Tool::Pencil | Tool::Eraser => {
                if self.tool == Tool::Brush {
                    self.brush_combo(ui);
                    ui.checkbox(&mut self.cv.pen_force, tr("ui.pen_pressure")).on_hover_text(tr(if self.cv.pen_seen { "ui.pen_found" } else { "ui.pen_hint" }));
                    ui.checkbox(&mut self.cv.pen_tilt, tr("ui.pen_tilt"));
                    if self.cv.pen_force {
                        let mut m = self.cv.pen_min * 100.;
                        ui.label(tr("ui.pen_min"));
                        if ui.add(egui::DragValue::new(&mut m).range(0. ..=100.).suffix("%").max_decimals(0)).changed() { self.cv.pen_min = m / 100. }
                    }
                }
                ui.label(tr("ui.thickness"));
                ui.add(egui::DragValue::new(&mut self.cv.size).range(0.2..=500.).speed(0.2).max_decimals(1));
            }
            Tool::Star => {
                ui.label(tr("ui.points"));
                ui.add(egui::DragValue::new(&mut self.cv.star_n).range(3..=200));
                ui.checkbox(&mut self.cv.poly, tr("ui.polygon"));
            }
            Tool::Rect => {
                ui.label(tr("ui.corner_radius"));
                ui.add(egui::DragValue::new(&mut self.cv.radius).range(0. ..=1000.).max_decimals(1));
            }
            Tool::Gradient => {
                for (m, n) in [(GMode::Kind(GradKind::Linear), tr("ui.linear")), (GMode::Kind(GradKind::Radial), tr("ui.radial")), (GMode::Kind(GradKind::Conic), tr("ui.conic")), (GMode::Free, tr("ui.freeform")), (GMode::Diff, tr("ui.diffusion_curves"))] {
                    ui.selectable_value(&mut self.cv.gmode, m, n);
                }
                if self.cv.gmode == GMode::Diff {
                    ui.label(tr("ui.left"));
                    crate::panels::swatch(ui, &mut self.cv.diff.0);
                    ui.label(tr("ui.right"));
                    crate::panels::swatch(ui, &mut self.cv.diff.1);
                }
            }
            Tool::Persp => {
                let mut inside = self.t().doc.persp.inside;
                for (val, icon, k, hint) in [(false, icons::CORNER_OUT, "ui.persp_out", "ui.persp_out_hint"), (true, icons::CORNER_IN, "ui.persp_in", "ui.persp_in_hint")] {
                    ui.spacing_mut().item_spacing.x = 2.;
                    if icons::button(ui, icon, 26., inside == val, tr(hint)).clicked() | ui.selectable_label(inside == val, tr(k)).on_hover_text(tr(hint)).clicked() { inside = val }
                    ui.add_space(6.);
                }
                ui.spacing_mut().item_spacing.x = 6.;
                if inside != self.t().doc.persp.inside { self.change(tr("ui.perspective_grid"), |d| (d.persp.inside, d.persp.on) = (inside, true)) }
                ui.separator();
                let mut on = self.t().doc.persp.on;
                if ui.checkbox(&mut on, tr("ui.show_grid")).changed() { self.tab().doc.persp.on = on }
            }
            Tool::Text => { crate::panels::dir_buttons(ui, &mut self.cv.text_dir); }
            Tool::Build => {
                for (val, k, hint) in [(false, "ui.build_lines", "ui.build_lines_hint"), (true, "ui.build_zones", "ui.build_zones_hint")] {
                    if ui.selectable_label(self.cv.build.zones == val, tr(k)).on_hover_text(tr(hint)).clicked() && self.cv.build.zones != val {
                        self.cv.build = Builder { zones: val, ..Default::default() };
                        crate::i18n::set_setting("builder", if val { "zones" } else { "lines" });
                    }
                }
            }
            Tool::Decorate => self.deco_options(ui),
            Tool::Tidy => self.tidy_options(ui),
            Tool::SameColor => {
                if let Some(c) = &self.cv.picked {
                    let (r, _) = ui.allocate_exact_size(vec2(18., 18.), egui::Sense::hover());
                    ui.painter().rect(r, 3., egc(c), Line::new(1_f32, Color32::from_gray(150)), StrokeKind::Inside);
                }
                ui.label(tr("ui.color_tolerance"));
                let a = ui.add(egui::Slider::new(&mut self.cv.color_tol, 0. ..=50.).suffix("%").max_decimals(0)).changed();
                let b = ui.checkbox(&mut self.cv.color_strokes, tr("ui.color_strokes")).changed();
                if a || b { self.apply_color_selection() }
            }
            Tool::Board => {
                if ui.button(tr("ui.page_resize")).clicked() { self.open_page_size() }
                if ui.selectable_label(self.cv.page_crop, tr("ui.page_crop")).clicked() { self.cv.page_crop = !self.cv.page_crop }
                if ui.button(tr("ui.page_to_drawing")).clicked() { self.fit_page(false) }
            }
            Tool::Bucket => {
                ui.label(tr("ui.close_gaps")).on_hover_text(tr("ui.close_gaps_hint"));
                ui.add(egui::DragValue::new(&mut self.cv.gap).range(0. ..=60.).speed(0.2).suffix(" px").max_decimals(0));
            }
            Tool::Crop => if ui.button(tr("ui.remove_crop")).clicked() { self.edit_sel(tr("ui.remove_crop"), |n| n.crop = None) },
            _ => {}
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(egui::RichText::new(tr(i.hint)).weak()).truncate()));
    }
    fn brush_combo(&mut self, ui: &mut egui::Ui) {
        let n = BrushKind::ALL.iter().find(|b| Some(b.0) == self.cv.brush).map(|b| tr(b.1)).unwrap_or(tr("ui.uniform"));
        egui::ComboBox::from_id_salt("pennello").selected_text(n).show_ui(ui, |ui| {
            ui.selectable_value(&mut self.cv.brush, None, tr("ui.uniform"));
            BrushKind::ALL.iter().for_each(|b| drop(ui.selectable_value(&mut self.cv.brush, Some(b.0), tr(b.1))));
        });
    }
    fn split_nodes(&mut self) {
        let s = self.t().nsel.clone();
        self.change(tr("ui.split_path"), |d| for (id, k) in s {
            d.edit(id, |n| if let Kind::Path(p) = &mut n.kind {
                if let Some((a, i)) = flat_index(p, k) {
                    let q = &mut p[a];
                    if q.closed {
                        q.nodes.rotate_left(i);
                        let f = q.nodes[0];
                        q.nodes.push(f);
                        q.closed = false;
                    } else if i > 0 && i + 1 < q.nodes.len() {
                        let t = q.nodes[i..].to_vec();
                        q.nodes.truncate(i + 1);
                        p.insert(a + 1, SubPath { nodes: t, closed: false });
                    }
                }
            });
        });
        self.tab().nsel.clear();
    }
    pub fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let mut z = self.t().zoom * 100.;
            if ui.add(egui::DragValue::new(&mut z).range(1. ..=25600.).suffix("%").max_decimals(0)).changed() { self.zoom_to(z / 100.) }
            ui.separator();
            let t = self.t();
            match ops::sel_bounds(&t.doc, &t.sel) {
                Some(r) => ui.label(trf("ui.selected_x_y_w_h", &[t.sel.len().to_string(), format!("{:.1}", r.x0), format!("{:.1}", r.y0), format!("{:.1}", r.width()), format!("{:.1}", r.height())])),
                None => ui.label(tr("ui.nothing_selected")),
            };
            if let (s, Some(i)) = &self.status {
                if i.elapsed().as_secs() < 6 { ui.separator(); ui.colored_label(Color32::from_rgb(140, 200, 255), s); }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(trf("ui.computed_in_ms", &[format!("{:.0}", self.build_ms)]));
                if self.proof != Default::default() { ui.colored_label(Color32::from_rgb(255, 190, 90), tr("ui.print_proof")); }
            });
        });
    }
    pub fn zoom_to(&mut self, z: f64) {
        let c = self.cv.center;
        let t = self.tab();
        let k = z.clamp(0.01, 256.);
        t.pan += c.to_vec2() * (t.zoom - k);
        t.zoom = k;
    }
    fn local(&self, id: Id, p: Point) -> Point {
        self.t().doc.world(id).inverse() * p
    }

    // ---------- Ciclo della tela ----------
    pub fn canvas(&mut self, ui: &mut egui::Ui) {
        let full = ui.available_rect_before_wrap();
        let k = if self.rulers { 18. } else { 0. };
        let r = egui::Rect::from_min_max(full.min + vec2(k, k), full.max);
        let ppp = ui.ctx().pixels_per_point() as f64;
        {
            let t = self.tab();
            if t.fit && r.width() > 50. {
                t.fit = false;
                let b = t.doc.bounds();
                t.zoom = ((r.width() as f64 - 60.) / b.width()).min((r.height() as f64 - 60.) / b.height()).clamp(0.01, 256.);
                t.pan = Vec2::new(r.width() as f64 / 2., r.height() as f64 / 2.) - b.center().to_vec2() * t.zoom;
            }
        }
        let resp = ui.allocate_rect(r, egui::Sense::click_and_drag());
        let (scroll, zd, m) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta() as f64, i.modifiers));
        if let Some(p) = resp.hover_pos() {
            let t = self.tab();
            let q = Vec2::new((p.x - r.min.x) as f64, (p.y - r.min.y) as f64);
            if zd != 1. {
                let z = (t.zoom * zd).clamp(0.01, 256.);
                t.pan = q - (q - t.pan) * (z / t.zoom);
                t.zoom = z;
            } else {
                t.pan += Vec2::new(scroll.x as f64, scroll.y as f64);
            }
        }
        let v = View { o: r.min, z: self.t().zoom, pan: self.t().pan };
        self.follow_slot();
        self.find_ghosts();
        self.keep_in_view(r);
        self.cv.area = r;
        self.cv.center = v.d(r.center());
        self.cv.vis = Rect::from_points(v.d(r.min), v.d(r.max));
        if self.cv.menu.is_none() && !self.modal_open() {
            self.input(ui, &resp, &v, m);
        }
        if resp.secondary_clicked() && self.tool == Tool::Decorate && !self.modal_open() {
            let deep = self.cv.deep || m.command;
            if let Some(p) = resp.interact_pointer_pos().or(resp.hover_pos()) { self.deco_click(v.d(p), 5. / v.z, deep, false) }
        }
        self.deco_refresh();
        if resp.secondary_clicked() && self.menu_allowed() && !self.modal_open() {
            if let Some(p) = resp.interact_pointer_pos().or(resp.hover_pos()) {
                // con la Griglia prospettica il tasto destro riguarda solo la prospettiva
                let h = ops::hit(&self.t().doc, v.d(p), 5. / v.z, false).filter(|_| self.tool == Tool::Persp);
                if let Some(h) = h {
                    let t = self.tab();
                    if !t.sel.contains(&h) { t.sel = vec![h]; t.nsel.clear() }
                    self.open_plane_menu(p, self.cv.area, |q| v.s(q))
                } else { let s = ui.ctx().screen_rect(); self.open_menu(p, v.d(p), 5. / v.z, s, |q| v.s(q)) }
            }
        }
        let v = View { o: r.min, z: self.t().zoom, pan: self.t().pan };
        let p = ui.painter_at(r);
        let t = self.t();
        let doc = self.cv.preview.as_ref().unwrap_or(&t.doc);
        if self.outline {
            p.rect_filled(r, 0., Color32::from_gray(250));
            doc.boards.iter().for_each(|b| line(&p, &v, &b.rect.to_path(0.1), Line::new(1_f32, Color32::GRAY)));
            t.scene.cmds.iter().for_each(|c| if let Cmd::Draw(d) = c {
                let b = match &d.src { Some((b, _)) => b, None => &d.path };
                line(&p, &v, &(d.xf * (**b).clone()), Line::new(1_f32, Color32::BLACK))
            });
        } else {
            let f = crate::gpu::Frame {
                scene: t.scene.clone(), view: Affine::scale(ppp) * Affine::translate(v.pan) * Affine::scale(v.z),
                boards: doc.boards.iter().map(|b| b.rect).collect(), paste: [0.15; 3],
            };
            let g = self.gpu.clone();
            p.add(egui::PaintCallback { rect: r, callback: Arc::new(egui_glow::CallbackFn::new(move |i, p| {
                if let Some(g) = g.lock().unwrap().as_mut() {
                    let v = i.viewport_in_pixels();
                    g.paint(p.gl(), &f, (v.left_px, v.from_bottom_px, v.width_px, v.height_px));
                }
            })) });
        }
        // la lente si ricalcola solo quando serve
        let over = ui.input(|i| i.pointer.hover_pos()).filter(|p| r.contains(*p));
        let taking = self.cv.dropper || self.tool == Tool::SameColor || self.tool == Tool::Picker && over.is_some_and(|m| ui.input(|i| i.modifiers.alt) || self.picks_pixel(v.d(m), 5. / v.z, &v));
        if !taking { self.cv.loupe = None }
        if let (true, Some(m)) = (taking, over) {
            let (q, rev, z) = (v.d(m), self.t().rev, v.z);
            if self.cv.loupe.as_ref().is_none_or(|l| l.0 != q || l.1 != rev || l.2 != z) { self.cv.loupe = Some((q, rev, z, self.pixels_at(q, z, 11))) }
        }
        self.glow_update();
        self.overlay(&p, &v, r, ui.input(|i| i.pointer.hover_pos()).filter(|p| r.contains(*p)));
        if self.rulers { self.draw_rulers(ui, full, r, &v) }
        self.text_editor(ui, &v);
        self.video_poll();
        if self.cv.drag.is_none() && !self.modal_open() { self.video_bar(ui, |p| v.s(p), r) }
    }
    fn input(&mut self, ui: &mut egui::Ui, resp: &egui::Response, v: &View, mut m: egui::Modifiers) {
        let ctx = ui.ctx().clone();
        let (press, down, release, pos, mid, space) = ctx.input(|i| (
            i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released(), i.pointer.interact_pos(),
            i.pointer.button_pressed(egui::PointerButton::Middle), i.key_down(Key::Space),
        ));
        self.cv.lock = None;
        // la penna è uscita dalla finestra o si è passati a un altro programma: il gesto finisce lì
        let away = !ctx.input(|i| i.focused);
        let pen = crate::pen::read(&ctx);
        if self.cv.drag.is_some() && (away || (pos.is_none() && !down)) {
            let sp = self.cv.last_sp;
            self.release(v, v.d(sp), m, resp);
            return self.unflip();
        }
        // Alt+Tab, Alt con un clic o con un altro tasto non sono un tocco
        let (busy, time) = ctx.input(|i| (away || m.command || m.shift || i.pointer.any_down() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. } | egui::Event::MouseWheel { .. } | egui::Event::PointerButton { .. })), i.time));
        let tap = self.cv.tap.feed(m.alt, busy, time);
        if self.tool != Tool::Pen || self.cv.pen.is_empty() { self.cv.straight = false } else if tap { self.cv.straight = !self.cv.straight }
        m.alt |= self.cv.straight;
        let Some(sp) = pos else { return };
        self.cv.last_sp = sp;
        let q = v.d(sp);
        // prima ancora del clic si vede dove cadrà il punto
        if self.cv.drag.is_none() {
            self.cv.clear_hits();
            self.cv.aim = None;
            if resp.contains_pointer() && self.cv.menu.is_none() && !(space || self.cv.dropper) && matches!(self.tool, Tool::Pen | Tool::Line | Tool::Measure) {
                self.collect_snaps();
                if self.tool == Tool::Pen {
                    // su un'estremità da proseguire o da unire conta quella
                    let end = self.end_at(v, sp).and_then(|e| self.open_ends().into_iter().find(|o| (o.0, o.1) == e)).map(|o| o.2);
                    let aim = self.pen_aim(q, v, m);
                    // sul primo nodo il clic chiude
                    let end = end.or(self.cv.pen.first().map(|n| n.p).filter(|p| self.cv.pen.len() > 1 && (v.s(*p).distance(sp) < 9. || *p == aim)));
                    if end.is_some() { self.cv.clear_hits(); self.cv.lock = None }
                    self.cv.aim = Some(end.unwrap_or(aim));
                } else { self.cv.aim = Some(self.snap_p(q, v, m.command)) }
            }
        }
        if self.tool == Tool::Tidy { let id = ops::hit(&self.t().doc, q, 5. / v.z, true); self.tidy_over(id) }
        if self.tool == Tool::Knife { self.knife_over(v, q, m) }
        if self.tool == Tool::Build { self.build_over(v, q) } else { self.cv.build.plan = None }
        self.pen_samples(&pen, press, v, ctx.pixels_per_point() as f64);
        let typing = ctx.wants_keyboard_input();
        if !typing {
            if self.tool == Tool::Decorate && ctx.input(|i| i.key_pressed(Key::Escape)) { self.deco_cancel() }
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                if let (Some(b), true) = (self.cv.base.take(), self.cv.drag.is_some()) {
                    let t = self.tab();
                    t.doc = b;
                    t.rev += 1;
                    self.cv.drag = None;
                } else if self.cv.knife.start.take().is_some() {} else if !self.cv.pen.is_empty() { self.finish_pen(false) } else if self.cv.edit_text.is_none() && !self.graph_none() {
                    let t = self.tab();
                    if t.nsel.is_empty() { t.sel.clear() } else { t.nsel.clear() }
                }
                self.cv.blend = None;
                if std::mem::take(&mut self.cv.page_crop) { self.set_tool(Tool::Select) }
            }
            if ctx.input(|i| i.key_pressed(Key::Enter)) { if self.tool == Tool::Decorate { self.deco_enter() } else { self.finish_pen(false) } }
        }
        if resp.hovered() || self.cv.drag.is_some() {
            ctx.set_cursor_icon(self.cursor(v, sp, space && !typing));
        }
        if self.cv.dropper {
            ctx.set_cursor_icon(CursorIcon::Crosshair);
            if ctx.input(|i| i.key_pressed(Key::Escape)) { self.cv.dropper = false }
            if press && resp.hovered() && resp.contains_pointer() {
                if let Some(c) = self.color_at(q, v) { self.set_color(c) }
                // con Maiusc si continua a provare
                if !m.shift { self.cv.dropper = false }
                return;
            }
        }
        if (press || mid) && resp.hovered() && resp.contains_pointer() {
            // togliere il fuoco ai campi conferma le modifiche in corso
            ctx.memory_mut(|m| if let Some(f) = m.focused() { m.surrender_focus(f) });
            if mid || (space && !typing) || self.tool == Tool::Hand {
                self.cv.drag = Some((Drag::Pan(sp, self.t().pan), String::new()));
            } else {
                self.press(v, sp, q, m, resp.double_clicked() || ctx.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary)));
            }
        }
        if resp.double_clicked() { self.double(v, q) }
        // anche trascinando da un bordo all'altro, come si farebbe con la penna
        if release && self.tool == Tool::Knife && self.cv.knife.down.take().is_some_and(|p| p.distance(sp) > 8.) && self.cv.knife.ready { self.knife_cut() }
        if self.cv.drag.is_some() {
            let still = down || ctx.input(|i| i.pointer.middle_down());
            if still || release { self.moving(v, sp, q, m) }
            if !still { self.release(v, q, m, resp); self.unflip() }
        }
    }
    /// Aggiunge al tratto tutte le posizioni della penna dall'ultimo fotogramma, ognuna con la sua pressione.
    fn pen_samples(&mut self, pen: &[crate::pen::Sample], press: bool, v: &View, ppp: f64) {
        if pen.is_empty() { if press { self.cv.pen_now = Default::default() } return }
        self.cv.pen_seen = true;
        let last = pen[pen.len() - 1];
        self.cv.pen_now = last.into();
        if press && last.eraser && matches!(self.tool, Tool::Brush | Tool::Pencil) {
            self.cv.flip = Some(self.tool);
            self.tool = Tool::Eraser;
        }
        if press || !matches!(self.cv.drag, Some((Drag::Free, _))) { return }
        for s in pen {
            let q = v.d(pos2((s.px.0 / ppp) as f32, (s.px.1 / ppp) as f32));
            self.free_point(q, (*s).into(), 0.8 / v.z);
        }
    }
    fn free_point(&mut self, q: Point, t: crate::pen::Touch, step: f64) {
        let c = &mut self.cv;
        c.pen_in.resize(c.pts.len(), c.pen_in.last().copied().unwrap_or(t));
        if c.pts.last().is_none_or(|p| (*p - q).hypot() > step) { c.pts.push(q); c.pen_in.push(t) }
    }
    fn build_over(&mut self, v: &View, q: Point) {
        if self.cv.drag.is_some() { return }
        let key = (self.cur, self.t().rev, self.t().sel.clone(), self.cv.build.zones);
        if self.cv.build.plan.as_ref().is_none_or(|p| p.key != key) { self.cv.build.plan = Some(crate::build::Plan::new(&self.t().doc, key)) }
        let b = &mut self.cv.build;
        b.hit.clear();
        let p = b.plan.as_ref().unwrap();
        b.over = if b.zones { p.zone_at(q) } else { p.piece_at(q, 7. / v.z) };
    }
    /// Passando sopra si raccolgono i pezzi; il disegno cambia quando si lascia, in un passo solo della cronologia.
    fn build_sweep(&mut self, a: Point, b: Point) {
        let k = &mut self.cv.build;
        let Some(p) = &k.plan else { return };
        let v = if k.zones { (0..=12).filter_map(|i| p.zone_at(a.lerp(b, i as f64 / 12.))).collect() } else { p.crossed(a, b) };
        for i in v { if !k.hit.contains(&i) { k.hit.push(i) } }
    }
    fn build_done(&mut self, erase: bool) {
        let hit = std::mem::take(&mut self.cv.build.hit);
        let zones = self.cv.build.zones;
        let Some(p) = self.cv.build.plan.take().filter(|_| !hit.is_empty()) else { return };
        let mut d = self.t().doc.clone();
        let r = if zones { p.merge(&mut d, &hit, erase) } else { Some(p.drop_pieces(&mut d, &hit.into_iter().collect())) };
        let Some(r) = r else { return };
        self.change(tr(match (zones, erase) { (false, _) => "ui.build_lines", (_, false) => "ui.build_zones", _ => "ui.build_erase" }), |x| *x = d);
        if !self.t().sel.is_empty() { self.tab().sel = r }
        self.pn.item = None;
    }
    fn knife_over(&mut self, v: &View, q: Point, m: egui::Modifiers) {
        let key = (self.cur, self.t().rev);
        if self.cv.knife.edges.as_ref().is_none_or(|e| e.key != key) {
            // il disegno è cambiato: il punto di partenza potrebbe non essere più su un bordo
            self.cv.knife = Blade { edges: Some(crate::knife::Edges::new(&self.t().doc, key)), down: self.cv.knife.down, ..Default::default() };
        }
        let (k, tol) = (&self.cv.knife, 12. / v.z);
        let e = k.edges.as_ref().unwrap();
        let nodes = self.magnet.on && self.magnet.points && !m.command;
        let over = match k.start {
            Some((_, a)) => match step(m) { Some(s) => e.along(a, lock_angle(a, q, s), q, tol), None => e.near(q, tol, nodes) }.filter(|o| (o.1 - a).hypot() * v.z > 5.),
            None => e.near(q, tol, nodes),
        };
        if over == k.over { return }
        let ready = k.start.zip(over).is_some_and(|(a, b)| crate::knife::slice(&mut self.t().doc.clone(), &e.hit(a, b), a.1, b.1).is_some());
        (self.cv.knife.over, self.cv.knife.ready) = (over, ready);
    }
    fn knife_click(&mut self, sp: Pos2) {
        let k = &mut self.cv.knife;
        k.down = Some(sp);
        match (k.start, k.over) {
            (Some(_), Some(_)) if k.ready => self.knife_cut(),
            (Some(_), Some(_)) => self.say(tr("ui.knife_nothing")),
            (Some(_), None) => self.say(tr("ui.knife_end")),
            (None, Some(o)) => (k.start, k.over, k.ready) = (Some(o), None, false),
            (None, None) => self.say(tr("ui.knife_start")),
        }
    }
    fn knife_cut(&mut self) {
        let k = &mut self.cv.knife;
        let (Some(a), Some(b), Some(e)) = (k.start.take(), k.over.take(), &k.edges) else { return };
        let ids = e.hit(a, b);
        (k.ready, k.down) = (false, None);
        let mut d = self.t().doc.clone();
        let Some(r) = crate::knife::slice(&mut d, &ids, a.1, b.1) else { return };
        self.change(tr("ui.knife"), |x| *x = d);
        let t = self.tab();
        t.sel = r;
        t.nsel.clear();
        self.pn.item = None;
    }
    fn unflip(&mut self) { if let Some(t) = self.cv.flip.take() { self.tool = t } }
    fn cursor(&self, v: &View, sp: Pos2, space: bool) -> CursorIcon {
        if let Some((Drag::Pan(..), _)) = self.cv.drag { return CursorIcon::Grabbing }
        if space || self.tool == Tool::Hand { return CursorIcon::Grab }
        match self.tool {
            Tool::Select | Tool::Persp => match self.handle_at(v, sp) {
                Some(8) => CursorIcon::AllScroll,
                Some(9) => CursorIcon::ResizeHorizontal,
                Some(10) => CursorIcon::ResizeVertical,
                Some(i) => [CursorIcon::ResizeNwSe, CursorIcon::ResizeVertical, CursorIcon::ResizeNeSw, CursorIcon::ResizeHorizontal][i % 4],
                None => CursorIcon::Default,
            },
            Tool::Board if self.cv.page_crop => CursorIcon::Crosshair,
            Tool::Board => match self.board_handle(v, sp) {
                Some((_, i)) => [CursorIcon::ResizeNwSe, CursorIcon::ResizeVertical, CursorIcon::ResizeNeSw, CursorIcon::ResizeHorizontal][i % 4],
                None => CursorIcon::Default,
            },
            Tool::Node => CursorIcon::Default,
            Tool::Text => CursorIcon::Text,
            Tool::Zoom => CursorIcon::ZoomIn,
            // al suo posto c'è un cerchio largo quanto il tratto
            Tool::Brush | Tool::Pencil | Tool::Eraser => CursorIcon::None,
            _ => CursorIcon::Crosshair,
        }
    }
    /// Le otto maniglie e il centro del riquadro, nel disegno: sulla parete, per chi è in prospettiva.
    fn grips(&self) -> Option<([Point; 8], Point)> {
        let t = self.t();
        let (f, r, _) = self.frame()?;
        if let Some(s) = crate::persp::Sheet::new(&t.doc, &t.sel) { return Some((std::array::from_fn(|i| s.at(corner(s.r, i))), s.at(s.r.center()))) }
        Some((std::array::from_fn(|i| f * corner(r, i)), f * r.center()))
    }
    fn rot_handle(g: &([Point; 8], Point), v: &View) -> Pos2 {
        let (a, c) = (v.s(g.0[1]), v.s(g.1));
        let d = a - c;
        a + if d.length() < 1. { vec2(0., -1.) } else { d.normalized() } * 24.
    }
    /// Rombi per inclinare: sotto (in orizzontale) e a destra (in verticale).
    fn skew_handles(g: &([Point; 8], Point), v: &View) -> Option<[Pos2; 2]> {
        let c = v.s(g.1);
        let h = |i: usize| {
            let a = v.s(g.0[i]);
            (a.distance(c), a + (a - c).normalized() * 19.)
        };
        let (a, b) = (h(5), h(3));
        (a.0 > 9. && b.0 > 9.).then_some([a.1, b.1])
    }
    fn handle_at(&self, v: &View, sp: Pos2) -> Option<usize> {
        let g = self.grips()?;
        if let Some(i) = Self::skew_handles(&g, v).and_then(|h| h.iter().position(|h| h.distance(sp) < 8.)) { return Some(9 + i) }
        if Self::rot_handle(&g, v).distance(sp) < 9. { return Some(8) }
        // prima gli angoli: su oggetti piccoli sono i più utili
        [0, 2, 4, 6, 1, 3, 5, 7].into_iter().find(|i| v.s(g.0[*i]).distance(sp) < 7.)
    }
    /// Maniglie di inizio e fine dell'arco (una sola se l'ellisse è intera).
    fn arc_handles(n: &Node) -> Vec<(Point, bool)> {
        let Kind::Ellipse { cx, cy, rx, ry, arc } = &n.kind else { return vec![] };
        let at = |g: f64| Point::new(cx + rx * g.to_radians().cos(), cy + ry * g.to_radians().sin());
        match arc {
            Some(a) => vec![(at(a.a1), true), (at(a.a0), false)],
            None => vec![(at(0.), true)],
        }
    }
    /// Maniglia di una tavola sotto il puntatore: tavola e angolo o lato.
    fn board_handle(&self, v: &View, sp: Pos2) -> Option<(usize, usize)> {
        let b = &self.t().doc.boards;
        let one = |i: usize| b.get(i).and_then(|b| [0, 2, 4, 6, 1, 3, 5, 7].into_iter().find(|k| v.s(corner(b.rect, *k)).distance(sp) < 10.)).map(|k| (i, k));
        one(self.cv.board).or_else(|| (0..b.len()).find_map(one))
    }
    fn node_targets(&self) -> Vec<Id> {
        let t = self.t();
        ops::tops(&t.doc, &t.sel).into_iter().filter(|i| t.doc.node(*i).is_some_and(|n| !constraints::points(n).is_empty())).collect()
    }
    /// Senza oggetti scelti, il modo Tracciato prende i nodi racchiusi e i loro tracciati.
    fn grab_nodes(&mut self, inside: impl Fn(Point) -> bool) -> bool {
        let mut got = vec![];
        for (n, w) in self.t().doc.walk_editable() {
            if n.children().is_some() { continue }
            got.extend(constraints::points(&n).iter().enumerate().filter(|(_, p)| inside(w * **p)).map(|(k, _)| (n.id, k)));
        }
        if got.is_empty() { return false }
        let t = self.tab();
        t.sel = got.iter().map(|g| g.0).collect();
        t.sel.dedup();
        t.nsel = got;
        self.pn.item = None;
        true
    }
    /// Maniglie del riquadro: misura, rotazione, inclinazione.
    fn press_handle(&mut self, v: &View, sp: Pos2, q: Point) -> bool {
        let (Some(k), Some((frame, r, id))) = (self.handle_at(v, sp), self.frame()) else { return false };
        match k {
            8 => { let c = frame * r.center(); self.begin(Drag::Rotate { c, a0: (q - c).angle(), from: q }, tr("ui.rotate")) }
            i @ (9 | 10) => self.begin(Drag::Skew { vert: i == 10, frame, r, id, from: frame.inverse() * q }, tr("ui.skew")),
            i => self.begin(Drag::Handle { i, frame, r, id }, tr("ui.resize")),
        }
        true
    }
    fn press(&mut self, v: &View, sp: Pos2, q: Point, m: egui::Modifiers, _dbl: bool) {
        self.collect_snaps();
        let tol = 5. / v.z;
        if let Some((id, _)) = self.cv.edit_text {
            // un clic sul testo che si sta scrivendo sposta il cursore, trascinando si selezionano le lettere
            if self.t().doc.node(id).is_some() && self.text_hit(id, q) {
                let at = self.caret_at(id, q);
                self.ed.want = Some(at..at);
                self.cv.edit_text = Some((id, true));
                self.cv.drag = Some((Drag::Letters(id, at), String::new()));
                return;
            }
        }
        self.cv.edit_text = None;
        self.ed.sel = 0..0;
        // con un pezzo di grafico scelto, un clic su un altro pezzo passa a quello
        if let (Some((id, _)), Tool::Select, true) = (self.chart_part.take(), self.tool, self.t().sel.len() == 1) { self.pick_part(id, q, 4. / v.z); }
        match self.tool {
            Tool::Select => {
                if let Some(id) = self.ghost_at(v, sp) {
                    let t = self.tab();
                    if m.shift { if t.sel.contains(&id) { t.sel.retain(|i| *i != id) } else { t.sel.push(id) } } else if !t.sel.contains(&id) { t.sel = vec![id] }
                    self.pn.item = None;
                    self.collect_snaps();
                    return self.begin(Drag::Move(q), tr("ui.move"));
                }
                if self.press_handle(v, sp, q) { return }
                if let Some(i) = self.t().doc.guides.iter().position(|(vv, g)| if *vv { (g - q.x).abs() < tol } else { (g - q.y).abs() < tol }) {
                    if ops::hit(&self.t().doc, q, 0., true).is_none() {
                        let vert = self.t().doc.guides[i].0;
                        return self.begin(Drag::Guide { vert, i }, tr("ui.move_guide"));
                    }
                }
                let found = ops::hit(&self.t().doc, q, tol, self.cv.deep || m.command);
                // il lazo può partire anche sopra un oggetto, purché non sia già selezionato
                let own = found.is_some_and(|f| std::iter::successors(Some(f), |i| self.t().doc.parent(*i)).any(|i| self.t().sel.contains(&i)));
                match found.filter(|_| !self.cv.lasso || own) {
                    Some(id) => {
                        let t = self.tab();
                        // se il genitore o un suo antenato è già selezionato, si trascina quello
                        let mut up = Some(id);
                        while let Some(u) = up {
                            if t.sel.contains(&u) { break }
                            up = t.doc.parent(u);
                        }
                        if m.shift {
                            if t.sel.contains(&id) { t.sel.retain(|i| *i != id) } else { t.sel.push(id) }
                        } else if up.is_none() {
                            t.sel = vec![id];
                        }
                        self.pn.item = None;
                        self.collect_snaps();
                        self.begin(Drag::Move(q), tr("ui.move"));
                    }
                    None => self.begin(if self.cv.lasso { Drag::Lasso(q) } else { Drag::Marquee(q) }, ""),
                }
            }
            Tool::Node => self.press_node(v, sp, q, m),
            Tool::Pen => {
                self.cv.pen_at = Some(sp);
                let near = self.end_at(v, sp);
                if self.cv.pen.is_empty() {
                    if let Some((id, i, n)) = near.and_then(|(id, k)| self.nodes_to(id, k).map(|(i, n)| (id, i, n))) {
                        self.cv.pen_mark();
                        self.cv.cont = Some((id, i, n.len()));
                        self.cv.pen = n;
                        self.tab().sel = vec![id];
                        self.cv.drag = Some((Drag::PenH, String::new()));
                        return;
                    }
                }
                let q = self.pen_aim(q, v, m);
                if self.cv.pen.len() > 1 && (v.s(self.cv.pen[0].p).distance(sp) < 9. || (q - self.cv.pen[0].p).hypot() * v.z < 0.5) { return self.finish_pen(true) }
                // arrivare sull'estremità di un altro tracciato li unisce
                if let Some((id, i, mut n)) = near.and_then(|(id, k)| self.nodes_to(id, k).map(|(i, n)| (id, i, n))).filter(|o| self.cv.cont.is_none_or(|c| (c.0, c.1) != (o.0, o.1))) {
                    let mut s = SubPath { nodes: std::mem::take(&mut n), closed: false };
                    ops::reverse_sub(&mut s);
                    let log = self.cv.pen_log();
                    self.cv.pen.extend(s.nodes);
                    return self.end_pen_as(false, Some((id, i)), log);
                }
                self.cv.pen_mark();
                self.cv.pen.push(PNode::corner(q));
                self.cv.drag = Some((Drag::PenH, String::new()));
            }
            Tool::Build => {
                if self.cv.build.plan.as_ref().is_some_and(|p| p.too_many) { return self.say(tr("ui.build_too_many")) }
                let b = &mut self.cv.build;
                b.hit = b.over.into_iter().collect();
                self.cv.pts = vec![q];
                self.begin(Drag::Free, "");
            }
            Tool::Pencil | Tool::Brush | Tool::Eraser => {
                self.cv.pts = vec![q];
                self.cv.pen_in = vec![self.cv.pen_now];
                self.begin(Drag::Free, "");
            }
            Tool::Knife => self.knife_click(sp),
            Tool::Line | Tool::Measure => {
                let q = self.snap_p(q, v, m.command);
                self.cv.pts = vec![q, q];
                self.begin(Drag::Seg(q), "");
            }
            Tool::Rect | Tool::Ellipse | Tool::Star | Tool::Spiral | Tool::Text => {
                if self.tool == Tool::Text {
                    if let Some(id) = ops::hit(&self.t().doc, q, tol, true).filter(|i| self.text_hit(*i, q)) {
                        self.tab().sel = vec![id];
                        self.cv.edit_text = Some((id, true));
                        let at = self.caret_at(id, q);
                        self.ed.want = Some(at..at);
                        return;
                    }
                }
                let q = self.snap_p(q, v, m.command);
                self.cv.pts = vec![q, q];
                self.begin(Drag::Shape(q), "");
            }
            Tool::Gradient => self.press_grad(v, sp, q, m),
            Tool::Width => self.press_width(v, sp, q, m),
            Tool::Crop => {
                if self.t().sel.len() != 1 || self.crop_rect().is_none_or(|c| (0..8).all(|i| v.s(c.1 * corner(c.2, i)).distance(sp) > 9.)) {
                    let h = ops::hit(&self.t().doc, q, tol, false);
                    self.tab().sel = h.into_iter().collect();
                    return;
                }
                let (id, f, r) = self.crop_rect().unwrap();
                if let Some(i) = [0, 2, 4, 6, 1, 3, 5, 7].into_iter().find(|i| v.s(f * corner(r, *i)).distance(sp) < 9.) {
                    self.begin(Drag::Crop { id, i, r }, tr("ui.crop"));
                }
            }
            Tool::Blend => {
                let h = ops::hit(&self.t().doc, q, tol, false);
                match (self.cv.blend, h) {
                    (Some(a), Some(b)) if a != b => { self.cv.blend = None; self.make_blend(a, b) }
                    (_, Some(a)) => { self.cv.blend = Some(a); self.say(tr("ui.now_click_the_second_object")) }
                    _ => self.cv.blend = None,
                }
            }
            Tool::Tidy => if let Some(id) = ops::hit(&self.t().doc, q, 5. / v.z, true) { self.tidy_click(id) },
            Tool::Decorate => { let deep = self.cv.deep || m.command; self.deco_click(q, 5. / v.z, deep, true) }
            Tool::Weave => self.weave_at(q),
            Tool::Persp => {
                let g = &self.t().doc.persp;
                let k = [g.left, g.right, g.origin].iter().position(|p| v.s(*p).distance(sp) < 11.);
                if let Some(k) = k { self.begin(Drag::Persp(k as u8), tr("ui.perspective_grid")) } else if !self.press_handle(v, sp, q) {
                    let h = ops::hit(&self.t().doc, q, tol, false);
                    let t = self.tab();
                    if h.is_none_or(|h| !t.sel.contains(&h)) { t.sel = h.into_iter().collect() }
                    self.pn.item = None;
                    if h.is_some() { self.begin(Drag::Move(q), tr("ui.move")) }
                }
            }
            Tool::Picker => self.pick(q, tol, m.alt, v),
            Tool::Board => {
                let b = self.t().doc.boards.clone();
                if self.cv.page_crop {
                    let i = self.cv.board.min(b.len() - 1);
                    let from = self.snap_p(q, v, m.command);
                    return self.begin(Drag::PageCrop { i, from }, tr("ui.page_crop"));
                }
                let e = self.board_handle(v, sp);
                let i = e.map(|e| e.0).or(b.iter().rposition(|b| b.rect.contains(q)));
                if let Some(i) = i { self.cv.board = i }
                let r = i.map(|i| b[i].rect).unwrap_or(Rect::from_points(q, q));
                self.begin(Drag::Board { i: i.unwrap_or(b.len()), new: i.is_none(), from: q, r, edge: e.map(|e| e.1) }, tr("ui.artboard"));
            }
            Tool::Zoom => {
                let t = self.tab();
                let z = (t.zoom * if m.alt { 1. / 1.5 } else { 1.5 }).clamp(0.01, 256.);
                t.pan += q.to_vec2() * (t.zoom - z);
                t.zoom = z;
            }
            Tool::Bucket => self.pour(v, q),
            Tool::SameColor => self.select_color(q, v, m.shift),
            Tool::Hand => {}
        }
    }
    fn press_node(&mut self, v: &View, sp: Pos2, q: Point, m: egui::Modifiers) {
        let ids = self.node_targets();
        let t = self.t();
        // maniglie dei nodi selezionati
        for id in &ids {
            let n = t.doc.node(*id).unwrap();
            let w = t.doc.world(*id);
            if let Some((_, end)) = Self::arc_handles(n).into_iter().find(|(h, _)| v.s(w * *h).distance(sp) < 8.) {
                return self.begin(Drag::ArcH { id: *id, end }, tr("ui.arc"));
            }
            match &n.kind {
                Kind::Path(s) => for (_, k) in t.nsel.iter().filter(|x| x.0 == *id) {
                    let Some((a, i)) = flat_index(s, *k) else { continue };
                    let nd = s[a].nodes[i];
                    for (h, out) in [(nd.hout, true), (nd.hin, false)] {
                        if h != nd.p && v.s(w * h).distance(sp) < 7. {
                            return self.begin(Drag::Hnd { id: *id, sub: a, i, out }, tr("ui.handle"));
                        }
                    }
                    // Alt sul nodo estrae una maniglia nuova
                    if m.alt && v.s(w * nd.p).distance(sp) < 7. {
                        return self.begin(Drag::Hnd { id: *id, sub: a, i, out: true }, tr("ui.handle"));
                    }
                },
                Kind::Net(net) => for (e, x) in net.edges.iter().enumerate() {
                    for (h, b, vi) in [(x.ha, false, x.a), (x.hb, true, x.b)] {
                        if t.nsel.contains(&(*id, vi)) && v.s(w * h).distance(sp) < 7. {
                            return self.begin(Drag::NetH { id: *id, e, b }, tr("ui.shared_edge"));
                        }
                    }
                },
                _ => {}
            }
        }
        for id in &ids {
            let w = t.doc.world(*id);
            let k = constraints::points(t.doc.node(*id).unwrap()).iter().position(|p| v.s(w * *p).distance(sp) < 7.);
            if let Some(k) = k {
                let x = (*id, k);
                let t = self.tab();
                if m.shift {
                    if t.nsel.contains(&x) { t.nsel.retain(|y| *y != x) } else { t.nsel.push(x) }
                } else if !t.nsel.contains(&x) {
                    t.nsel = vec![x];
                }
                return self.begin(Drag::Nodes(q), tr("ui.move_nodes"));
            }
        }
        // trascinare un segmento lo piega
        for id in &ids {
            if let Kind::Path(s) = &t.doc.node(*id).unwrap().kind {
                let l = self.local(*id, q);
                let k = 6. / v.z / t.doc.world(*id).determinant().abs().sqrt();
                for (a, p) in s.iter().enumerate() {
                    for i in 0..p.nodes.len() - !p.closed as usize {
                        let n = geom::seg(p, i).nearest(l, 1e-3);
                        if n.distance_sq < k * k {
                            return self.begin(Drag::Bend { id: *id, sub: a, i, t: n.t.clamp(0.1, 0.9), from: l }, tr("ui.bend_segment"));
                        }
                    }
                }
            }
        }
        match ops::hit(&t.doc, q, 5. / v.z, true) {
            Some(id) if !t.sel.contains(&id) => {
                let t = self.tab();
                if m.shift { t.sel.push(id) } else { t.sel = vec![id]; t.nsel.clear() }
                self.pn.item = None;
            }
            _ => self.begin(if self.cv.lasso { Drag::Lasso(q) } else { Drag::Marquee(q) }, ""),
        }
    }
    fn press_grad(&mut self, v: &View, sp: Pos2, q: Point, m: egui::Modifiers) {
        let id = match self.t().sel.first().copied() {
            Some(i) if self.t().doc.node(i).is_some_and(|n| !n.style.is_empty()) => i,
            _ => {
                let h = ops::hit(&self.t().doc, q, 5. / v.z, true);
                self.tab().sel = h.into_iter().collect();
                return;
            }
        };
        let (n, w) = (self.t().doc.node(id).unwrap(), self.t().doc.world(id));
        let Some(item) = self.item_of(n) else { return self.say(tr("ui.add_a_fill_or_a_stroke_first")) };
        let pt = n.style[item].paint().clone();
        if let Some(h) = grad_points(&pt).iter().position(|p| v.s(w * *p).distance(sp) < 9.) {
            if m.alt {
                self.change(tr("ui.delete_point"), |d| d.edit(id, |n| match n.style[item].paint_mut() {
                    Paint::Freeform(p) if p.len() > 1 => drop(p.remove(h)),
                    Paint::Diffusion(c) if c.len() > 1 => {
                        let mut k = h;
                        if let Some(i) = c.iter().position(|c| { if k < c.path.nodes.len() { true } else { k -= c.path.nodes.len(); false } }) { c.remove(i); }
                    }
                    Paint::Grad { stops, .. } if h > 1 && stops.len() > 2 => drop(stops.remove(h - 1)),
                    _ => {}
                }));
                return;
            }
            self.pn.stop = match &pt {
                Paint::Grad { stops, .. } => match h { 0 => 0, 1 => stops.len() - 1, h => h - 1 },
                Paint::Freeform(_) => h,
                _ => self.pn.stop,
            };
            return self.begin(Drag::Grad { id, item, h }, tr("ui.move_gradient_point"));
        }
        let l = w.inverse() * q;
        match self.cv.gmode {
            GMode::Kind(_) => self.begin(Drag::GradNew { id, item, from: l }, tr("ui.gradient")),
            GMode::Free => {
                let c = pt.main_color();
                self.change(tr("ui.color_point"), |d| d.edit(id, |n| {
                    let p = n.style[item].paint_mut();
                    match p {
                        Paint::Freeform(v) => { let c = v.last().map(|x| x.1.clone()).unwrap_or(c); v.push((l, c)) }
                        _ => *p = Paint::Freeform(vec![(l, c)]),
                    }
                }));
                if let Some(Paint::Freeform(p)) = self.t().doc.node(id).map(|n| n.style[item].paint()) { self.pn.stop = p.len() - 1 }
                self.say(tr("ui.pick_the_points_color_in_the_color"));
            }
            GMode::Diff => {
                self.cv.pts = vec![q];
                self.begin(Drag::Free, "");
            }
        }
    }
    fn width_item(&self) -> Option<(Id, usize, Affine, Arc1, Stroke)> {
        let t = self.t();
        let id = *t.sel.first()?;
        let n = t.doc.node(id)?;
        let i = self.pn.item.filter(|i| matches!(n.style.get(*i).map(|s| &s.look), Some(Look::Stroke(_)))).or_else(|| n.style.iter().rposition(|s| matches!(s.look, Look::Stroke(_))))?;
        let Look::Stroke(s) = &n.style[i].look else { return None };
        let b = scene::node_path(&t.doc, n)?;
        let (p, c) = geom::flatten(&b, geom::auto_tol(&b)).into_iter().next()?;
        Some((id, i, t.doc.world(id), Arc1::new(&p, c), s.clone()))
    }
    fn press_width(&mut self, v: &View, sp: Pos2, q: Point, m: egui::Modifiers) {
        let Some((id, item, w, a, s)) = self.width_item() else {
            let h = ops::hit(&self.t().doc, q, 5. / v.z, true);
            self.tab().sel = h.into_iter().collect();
            if self.t().sel.first().is_some() && self.width_item().is_none() { self.say(tr("ui.this_object_has_no_stroke")) }
            return;
        };
        let l = w.inverse() * q;
        let (d, dist, _) = a.nearest(l);
        let t = d / a.len().max(1e-9);
        let near = s.profile.iter().position(|p| v.s(w * a.at(p.0 * a.len()).0).distance(sp) < 9.
            || { let (c, tg) = a.at(p.0 * a.len()); let n = Vec2::new(tg.y, -tg.x) * s.width / 2.; v.s(w * (c + n * p.1)).distance(sp) < 9. || v.s(w * (c - n * p.2)).distance(sp) < 9. });
        if let Some(k) = near {
            if m.alt {
                self.change(tr("ui.delete_width_point"), |d| d.edit(id, |n| if let Look::Stroke(s) = &mut n.style[item].look { s.profile.remove(k); if s.profile.len() < 2 { s.profile.clear() } }));
                return;
            }
            return self.begin(Drag::Width { id, item, k }, tr("ui.stroke_width"));
        }
        if dist * w.determinant().abs().sqrt() > s.width + 12. / v.z {
            let h = ops::hit(&self.t().doc, q, 5. / v.z, true);
            self.tab().sel = h.into_iter().collect();
            return;
        }
        let mut k = 0;
        let base = self.t().doc.clone();
        self.tab().doc.edit(id, |n| if let Look::Stroke(s) = &mut n.style[item].look {
            if s.profile.is_empty() { s.profile = vec![(0., 1., 1.), (1., 1., 1.)] }
            let x = geom::profile_at(&s.profile, t);
            k = s.profile.partition_point(|p| p.0 < t);
            s.profile.insert(k, (t, x.0, x.1));
        });
        self.begin(Drag::Width { id, item, k }, tr("ui.stroke_width"));
        // l'annullamento deve tornare a prima dell'inserimento
        self.pn.width_base = Some(base);
    }
    fn crop_rect(&self) -> Option<(Id, Affine, Rect)> {
        let t = self.t();
        let id = *t.sel.first()?;
        let n = t.doc.node(id)?;
        Some((id, t.doc.world(id), n.crop.unwrap_or_else(|| scene::local_bounds(&t.doc, n))))
    }
    /// Colori dello schermo attorno a un punto: `n` × `n` pixel.
    fn pixels_at(&self, q: Point, z: f64, n: u32) -> Vec<Color32> {
        let s = &self.t().scene;
        let r = Rect::from_center_size(q, (n as f64 / z, n as f64 / z));
        crate::raster::render(&s.cmds, r, z, Some(Color::white()), &s.proof).map(|p| p.pixels().iter().map(|p| Color32::from_rgb(p.red(), p.green(), p.blue())).collect()).unwrap_or_default()
    }
    /// Colore visibile in un punto. Se è proprio il riempimento di un oggetto ne conserva la natura: CMYK o tinta piatta.
    fn color_at(&self, q: Point, v: &View) -> Option<Color> {
        let k = *self.pixels_at(q, v.z, 1).first()?;
        let own = ops::hit(&self.t().doc, q, 0., true).and_then(|i| self.t().doc.node(i)).and_then(|n| n.style.iter().rev().find_map(|s| match s.paint() { Paint::Solid(c) if s.visible => Some(c.clone()), _ => None }));
        let same = |c: &Color| { let e = egc(c); c.a > 0.999 && e.r().abs_diff(k.r()) < 2 && e.g().abs_diff(k.g()) < 2 && e.b().abs_diff(k.b()) < 2 };
        Some(own.filter(same).unwrap_or_else(|| crate::color::native(Color::rgb8(k.r(), k.g(), k.b()))))
    }
    /// Seleziona tutto ciò che ha il colore cliccato.
    fn select_color(&mut self, q: Point, v: &View, add: bool) {
        let hit = ops::hit(&self.t().doc, q, 0., true);
        // il colore dell'oggetto, anche se trasparenze o fusioni sullo schermo lo fanno apparire diverso
        let own = hit.and_then(|i| self.t().doc.node(i)).and_then(|n| n.style.iter().rev().find_map(|s| match &s.look { Look::Fill { paint: Paint::Solid(c), .. } if s.visible => Some(c.clone()), _ => None }));
        let Some(c) = own.or_else(|| self.color_at(q, v)) else { return };
        self.cv.picked = Some(c);
        let old = if add { self.t().sel.clone() } else { vec![] };
        self.apply_color_selection();
        let t = self.tab();
        let mut s = old;
        // un gradiente cliccato in mezzo fra due colori fa comunque parte della scelta
        for i in t.sel.iter().copied().chain(hit.filter(|i| t.doc.node(*i).is_some_and(|n| !matches!(n.kind, Kind::Image(_))))) { if !s.contains(&i) { s.push(i) } }
        t.sel = s;
        let n = self.t().sel.len();
        self.say(trf("ui.color_selected", &[n.to_string()]));
    }
    fn apply_color_selection(&mut self) {
        let Some(c) = self.cv.picked.clone() else { return };
        let s = ops::by_color(&self.t().doc, &c, self.cv.color_tol, self.cv.color_strokes);
        let t = self.tab();
        t.sel = s;
        t.nsel.clear();
        self.pn.item = None;
    }
    /// Un'immagine non ha un aspetto da copiare: lì conta il colore del punto. Vale anche se è bloccata.
    fn picks_pixel(&self, q: Point, tol: f64, v: &View) -> bool {
        match ops::hit(&self.t().doc, q, tol, true).and_then(|i| self.t().doc.node(i)) {
            Some(n) => matches!(n.kind, Kind::Image(_)),
            None => {
                let s = &self.t().scene;
                crate::raster::render(&s.cmds, Rect::from_center_size(q, (1. / v.z, 1. / v.z)), v.z, None, &s.proof).is_some_and(|p| p.pixel(0, 0).is_some_and(|p| p.alpha() > 0))
            }
        }
    }
    fn pick(&mut self, q: Point, tol: f64, pixel: bool, v: &View) {
        if pixel || self.picks_pixel(q, tol, v) {
            if let Some(c) = self.color_at(q, v) {
                let hex = crate::color::hex(&c);
                self.set_color(c);
                self.say(trf("ui.color_taken", &[hex]));
            }
            return;
        }
        let Some(id) = ops::hit(&self.t().doc, q, tol, true) else { return };
        let st = self.t().doc.node(id).unwrap().style.clone();
        if self.t().sel.is_empty() || self.t().sel == [id] {
            self.fill = st.iter().rev().find(|s| matches!(s.look, Look::Fill { .. })).map(|s| s.paint().clone());
            self.stroke = st.iter().rev().find_map(|s| if let Look::Stroke(k) = &s.look { Some(k.clone()) } else { None });
            self.say(tr("ui.appearance_copied_it_applies_to_new"));
        } else {
            self.edit_sel(tr("ui.eyedropper"), |n| if n.children().is_none() { n.style = st.clone() });
        }
    }
    /// imposta un colore sulla selezione o sullo stile corrente
    pub fn set_color(&mut self, c: Color) {
        self.on_part(|a| a.set_color_here(c))
    }
    /// Aspetto della voce attiva, se è già un motivo o un gradiente e non un colore.
    pub fn active_paint(&self) -> Option<Paint> {
        match self.t().sel.first().and_then(|i| self.seen(*i)) {
            Some(n) => self.item_of(n).map(|i| n.style[i].paint().clone()),
            None => if self.slot == Slot::Fill { self.fill.clone() } else { self.stroke.as_ref().map(|s| s.paint.clone()) },
        }
    }
    /// Colore da dare a un motivo nuovo.
    pub fn cur_color_plain(&self) -> Color {
        self.active_paint().map(|p| self.t().doc.sign(&p)).unwrap_or(Color::black())
    }
    /// Mette un riempimento qualsiasi nella voce attiva.
    pub fn set_paint(&mut self, label: &str, p: Paint) {
        self.on_part(|a| {
            if a.t().sel.is_empty() {
                match a.slot { Slot::Fill => a.fill = Some(p), Slot::Stroke => a.stroke.get_or_insert(Stroke::new(Color::black(), 8.)).paint = p }
                return;
            }
            let v: Vec<(Id, Option<usize>)> = a.t().sel.iter().filter_map(|i| Some((*i, a.item_of(a.seen(*i)?)))).collect();
            let slot = a.slot;
            a.change(label, |d| for (id, k) in v {
                d.edit(id, |n| if n.children().is_none() && !matches!(n.kind, Kind::Image(_) | Kind::Clone(_) | Kind::Blend { .. }) {
                    match (k, slot) {
                        (Some(k), _) => *n.style[k].paint_mut() = p.clone(),
                        (None, Slot::Fill) => n.style.insert(0, AppItem::fill(p.clone())),
                        (None, _) => n.style.push(AppItem::stroke(Stroke { paint: p.clone(), ..Stroke::new(Color::black(), 8.) })),
                    }
                });
            });
        })
    }
    /// Sono scelte solo immagini: non prendono un colore, che quindi vale per ciò che si disegnerà.
    pub fn only_images(&self) -> bool {
        let t = self.t();
        !t.sel.is_empty() && t.sel.iter().all(|i| t.doc.node(*i).is_some_and(|n| matches!(n.kind, Kind::Image(_)) && n.style.is_empty()))
    }
    fn set_color_here(&mut self, c: Color) {
        // tutto il testo: anche le parole che avevano un colore loro
        let whole = self.part().is_none();
        let (stop, has) = (self.pn.stop, !self.t().sel.is_empty() && !self.only_images());
        if has {
            let s: Vec<(Id, usize)> = self.t().sel.iter().filter_map(|i| Some((*i, self.item_of(self.seen(*i)?)?))).collect();
            if !s.is_empty() {
                self.change(tr("ui.color"), |d| for (id, k) in s {
                    d.edit(id, |n| {
                        if let (Kind::Text(t), true) = (&mut n.kind, whole) { if !t.runs.is_empty() { t.format(0..t.s.len(), |f| f.style = None) } }
                        let p = n.style[k].paint_mut();
                        if matches!(p, Paint::Pattern { .. }) { return *p = Paint::Solid(c.clone()) }
                        let mut v = p.colors_mut();
                        let i = stop.min(v.len().saturating_sub(1));
                        if let Some(x) = v.get_mut(i) { **x = c.clone() }
                    });
                });
                return;
            }
            if self.t().sel.iter().all(|i| self.t().doc.node(*i).is_some_and(|n| matches!(n.kind, Kind::Blend { .. }))) { return self.say(tr("ui.object_ungroup_gives_back_the_two_end")) }
            // niente voce di quel tipo: la si crea
            let slot = self.slot;
            self.edit_sel(tr("ui.color"), |n| if n.children().is_none() && !matches!(n.kind, Kind::Image(_) | Kind::Clone(_) | Kind::Blend { .. }) {
                match slot {
                    Slot::Fill => n.style.insert(0, AppItem::fill(Paint::Solid(c.clone()))),
                    Slot::Stroke => n.style.push(AppItem::stroke(Stroke::new(c.clone(), 2.))),
                }
            });
            return;
        }
        match self.slot {
            Slot::Fill => self.fill = Some(Paint::Solid(c)),
            Slot::Stroke => {
                let mut s = self.stroke.take().unwrap_or(Stroke::new(Color::black(), 2.));
                s.paint = Paint::Solid(c);
                self.stroke = Some(s);
            }
        }
    }
    fn weave_at(&mut self, q: Point) {
        let d = &self.t().doc;
        let cache = scene::Cache::default();
        let cx = scene::Ctx::new(d, 1., Default::default(), &cache);
        // gli incroci vanno valutati senza gli scambi già attivi
        let Some((up, low)) = ops::crossing(d, q) else { return self.say(tr("ui.no_two_objects_cross_here")) };
        let ((un, uw), (ln, lw)) = (d.find(up).unwrap(), d.find(low).unwrap());
        let same = d.weaves.iter().position(|w| w.upper == up && w.lower == low && scene::weave_region(&cx, un, uw, ln, lw, uw * un.xf * w.at).is_some_and(|r| geom::poly_contains(&r, q)));
        let at = (uw * un.xf).inverse() * q;
        self.change(tr("ui.weave"), |d| match same {
            Some(i) => drop(d.weaves.remove(i)),
            None => d.weaves.push(Weave { upper: up, lower: low, at }),
        });
    }
    fn moving(&mut self, v: &View, sp: Pos2, q: Point, m: egui::Modifiers) {
        let Some((d, _)) = self.cv.drag.clone() else { return };
        let off = m.command;
        let sel = self.t().sel.clone();
        match d {
            Drag::Pan(p, pan) => self.tab().pan = pan + Vec2::new((sp.x - p.x) as f64, (sp.y - p.y) as f64),
            Drag::Marquee(_) => {}
            Drag::Letters(id, from) => {
                let at = self.caret_at(id, q);
                self.ed.want = Some(from..at);
                self.cv.edit_text = Some((id, true));
            }
            Drag::Lasso(a) => {
                if self.cv.pts.is_empty() { self.cv.pts.push(a) }
                if self.cv.pts.last().is_none_or(|p| (*p - q).hypot() > 2. / v.z) { self.cv.pts.push(q) }
            }
            Drag::Move(a) => {
                let mut dl = q - a;
                if v.s(a).distance(sp) < 3. && self.t().doc == *self.cv.base.as_ref().unwrap() { return }
                if crate::persp::together(&self.t().doc, &sel).is_some() {
                    let (k, mut hits) = (self.pull(v, off), Default::default());
                    self.live(|d| hits = crate::persp::drag(d, &sel, dl, m.shift, k));
                    return self.cv.walls = hits;
                }
                if m.shift { if dl.x.abs() > dl.y.abs() { dl.y = 0. } else { dl.x = 0. } }
                if let Some(r) = self.cv.base.as_ref().and_then(|b| ops::sel_bounds(b, &sel)).map(|r| r + dl) {
                    let own: Vec<Point> = self.cv.base.as_ref().map(|b| Self::own_points(b, &sel)).unwrap_or_default().into_iter().map(|p| p + dl).collect();
                    let s = self.snap_d(if m.shift { &[] } else { &own }, &[r.x0, r.center().x, r.x1], &[r.y0, r.center().y, r.y1], v, off);
                    dl += Vec2::new(if m.shift && dl.x == 0. { 0. } else { s.x }, if m.shift && dl.y == 0. { 0. } else { s.y });
                }
                self.live(|d| ops::transform(d, &sel, Affine::translate(dl)));
            }
            Drag::Handle { i, frame, r, id } => {
                // la maniglia laterale di un testo cambia il riquadro, anche in prospettiva
                let text = id.and_then(|i| self.t().doc.node(i)).is_some_and(|n| matches!(&n.kind, Kind::Text(t) if t.on_path.is_none() && i % 4 == if t.vertical() { 1 } else { 3 }));
                let sheet = self.cv.base.as_ref().and_then(|b| crate::persp::Sheet::new(b, &sel));
                if let Some(s) = sheet.as_ref().filter(|_| !text) {
                    let (k, ss, mut hits) = (self.pull(v, off), self.scale_strokes, Default::default());
                    self.live(|d| hits = s.stretch(d, i, q, m.shift, m.alt, ss, k));
                    return self.cv.walls = hits;
                }
                let (l, r) = match &sheet { Some(s) => { let Some(l) = s.local(q) else { return }; (l, s.r) } None => (frame.inverse() * self.snap_p(q, v, off), r) };
                let (h, mut a) = (corner(r, i), corner(r, (i + 4) % 8));
                if m.alt { a = r.center() }
                let f = |l: f64, a: f64, h: f64| { if (h - a).abs() < 1e-9 { 1. } else { let s = (l - a) / (h - a); if s.abs() < 1e-3 { 1e-3 } else { s } } };
                let (mut sx, mut sy) = (f(l.x, a.x, h.x), f(l.y, a.y, h.y));
                if i % 2 == 1 { if i % 4 == 1 { sx = 1. } else { sy = 1. } }
                if m.shift { if i % 2 == 0 { let s = sx.abs().max(sy.abs()); (sx, sy) = (s * sx.signum(), s * sy.signum()) } else { let s = if i % 4 == 1 { sy } else { sx }; (sx, sy) = (s, s) } }
                let lm = Affine::translate(a.to_vec2()) * Affine::scale_non_uniform(sx, sy) * Affine::translate(-a.to_vec2());
                let ss = self.scale_strokes;
                self.live(|d| { match id {
                    Some(id) => drop(d.edit(id, |n| {
                        if let Kind::Text(t) = &mut n.kind {
                            // la maniglia laterale cambia il riquadro, non deforma le lettere
                            if t.vertical() && i % 4 == 1 {
                                let h = (r.height() * sy).abs().max(t.size);
                                if t.box_w.is_none() { n.xf *= Affine::translate((if t.dir == Dir::Rl { r.x1 } else { r.x0 }, r.y0)) }
                                t.box_w = Some(h);
                                if i == 1 { n.xf *= Affine::translate((0., r.height() - h)) }
                                return;
                            }
                            if t.on_path.is_none() && !t.vertical() && i % 4 == 3 {
                                let w = (r.width() * sx).abs().max(t.size);
                                if t.box_w.is_none() { n.xf *= Affine::translate((0., r.y0)) }
                                t.box_w = Some(w);
                                if i == 7 { n.xf *= Affine::translate((r.width() - w, 0.)) }
                                return;
                            }
                        }
                        if n.bake(lm) {
                            if ss {
                                let k = (sx * sy).abs().sqrt();
                                n.style.iter_mut().for_each(|s| if let Look::Stroke(s) = &mut s.look { s.width *= k; s.dash.iter_mut().for_each(|d| *d *= k) });
                            }
                        } else { n.xf *= lm }
                    })),
                    None => ops::transform(d, &sel, lm),
                } if let Some(s) = &sheet { s.pin(d, &sel, (i + 4) % 8) } });
            }
            Drag::Skew { vert, frame, r, id, from } => {
                let sheet = self.cv.base.as_ref().and_then(|b| crate::persp::Sheet::new(b, &sel));
                let (l, from, r) = match &sheet {
                    Some(s) => { let (Some(l), Some(a)) = (s.local(q), s.local(frame * from)) else { return }; (l, a, s.r) }
                    None => (frame.inverse() * q, from, r),
                };
                let (mv, len, a) = if vert { (l.y - from.y, r.width(), corner(r, 7)) } else { (l.x - from.x, r.height(), corner(r, 1)) };
                let mut k = mv / len.max(1e-9);
                if m.shift { let st = 15f64.to_radians(); k = ((k.atan() / st).round() * st).clamp(-1.4, 1.4).tan() }
                let sk = Affine::new(if vert { [1., k, 0., 1., 0., 0.] } else { [1., 0., k, 1., 0., 0.] });
                let lm = Affine::translate(a.to_vec2()) * sk * Affine::translate(-a.to_vec2());
                self.live(|d| match (&sheet, id) {
                    (Some(s), _) => s.skew(d, lm),
                    (_, Some(id)) => drop(d.edit(id, |n| if !n.bake(lm) { n.xf *= lm })),
                    _ => ops::transform(d, &sel, lm),
                });
                self.say(trf("ui.skew_readout", &[format!("{:.1}", k.atan().to_degrees())]));
            }
            Drag::ArcH { id, end } => {
                let l = self.local(id, q);
                self.live(|d| drop(d.edit(id, |n| if let Kind::Ellipse { cx, cy, rx, ry, arc } = &mut n.kind {
                    let mut g = ((l.y - *cy) / ry.max(1e-9)).atan2((l.x - *cx) / rx.max(1e-9)).to_degrees().rem_euclid(360.);
                    if m.shift { g = (g / 15.).round() * 15. }
                    let mut a = arc.unwrap_or(EArc { a0: 0., a1: 360., mode: ArcMode::Pie });
                    if end { a.a1 = g } else { a.a0 = g }
                    // riportare le due maniglie insieme ricompone l'ellisse
                    *arc = (3. ..=357.).contains(&a.sweep()).then_some(a);
                })));
            }
            Drag::Rotate { c, a0, from } => {
                let sheet = self.cv.base.as_ref().and_then(|b| crate::persp::Sheet::new(b, &sel));
                let mut a = match &sheet {
                    // l'angolo si misura sulla parete
                    Some(s) => { let (Some(p), Some(o)) = (s.uv(q), s.uv(from)) else { return }; (p - s.center()).angle() - (o - s.center()).angle() }
                    None => (q - c).angle() - a0,
                };
                // l'angolo di partenza dell'oggetto conta: 0° è l'oggetto dritto, non com'era prima di ruotarlo
                let was = match (&sel[..], &self.cv.base) { ([id], Some(b)) => b.node(*id).map_or(0., |n| { let k = b.world(*id).as_coeffs(); k[1].atan2(k[0]) + if let Kind::Star { rot, .. } = n.kind { rot } else { 0. } }), _ => 0. };
                if step(m).is_some() { let k = std::f64::consts::PI / 12.; a = ((was + a) / k).round() * k - was }
                self.say(format!("{}: {:.1}°", tr("ui.rotate"), ((was + a).to_degrees() + 180.).rem_euclid(360.) - 180. + 0.));
                self.live(|d| match &sheet { Some(s) => s.rotate(d, a), None => ops::transform(d, &sel, Affine::rotate_about(a, c)) });
            }
            Drag::Shape(a) => {
                let mut q = self.snap_p(q, v, off);
                if self.tool == Tool::Star {
                    // 0° è la punta in alto
                    if m.shift { q = self.lock(a, q, m) } else if m.alt { q = a - Vec2::new(0., (q - a).hypot()); self.cv.lock = Some((a, q)) }
                }
                if m.shift && self.tool != Tool::Star { let d = q - a; let s = d.x.abs().max(d.y.abs()); q = a + Vec2::new(s * d.x.signum(), s * d.y.signum()) }
                self.cv.pts = vec![if m.alt && self.tool != Tool::Star { a - (q - a) } else { a }, q];
            }
            Drag::Free => {
                let was = self.cv.pts.last().copied();
                self.free_point(q, self.cv.pen_now, 1.5 / v.z);
                if let (Tool::Build, Some(a), Some(b)) = (self.tool, was, self.cv.pts.last().copied()) { if a != b { self.build_sweep(a, b) } }
            }
            Drag::Seg(a) => {
                let ray = step(m).map(|s| (a, lock_angle(a, q, s) - a)).filter(|r| r.1.hypot() > 1e-9);
                let q = self.aim_at(q, v, off, &[PNode::corner(a)], true, ray);
                self.cv.pts = vec![a, q];
                if self.tool == Tool::Measure { self.cv.measure = Some((a, q)) }
            }
            Drag::Nodes(a) => {
                if v.s(a).distance(sp) < 3. && self.t().doc == *self.cv.base.as_ref().unwrap() { return }
                // si aggancia il nodo afferrato, non il cursore
                let ns = self.t().nsel.clone();
                let grab = self.cv.base.as_ref().and_then(|b| ns.iter().filter_map(|(id, k)| Some(b.world(*id) * *constraints::points(b.node(*id)?).get(*k)?)).min_by(|x, y| (*x - a).hypot().total_cmp(&(*y - a).hypot()))).unwrap_or(a);
                let mut dl = self.snap_p(grab + (q - a), v, off) - grab;
                if m.shift { if dl.x.abs() > dl.y.abs() { dl.y = 0. } else { dl.x = 0. } }
                let ns = self.t().nsel.clone();
                self.live(|d| {
                    let ids: std::collections::BTreeSet<Id> = ns.iter().map(|n| n.0).collect();
                    for id in ids {
                        let inv = d.world(id).inverse();
                        let l = (inv * dl.to_point()) - (inv * Point::ZERO);
                        d.edit(id, |n| {
                            let has = |k: usize| ns.contains(&(id, k));
                            match &mut n.kind {
                                Kind::Path(s) => { let mut k = 0; for n in s.iter_mut().flat_map(|s| s.nodes.iter_mut()) { if has(k) { n.shift(l) } k += 1 } }
                                Kind::Net(net) => (0..net.verts.len()).filter(|k| has(*k)).for_each(|k| net.move_vert(k, l)),
                                Kind::Ellipse { cx, cy, .. } => { *cx += l.x; *cy += l.y }
                                Kind::Rect { x, y, w, h, .. } => {
                                    let (mut x0, mut y0, mut x1, mut y1) = (*x, *y, *x + *w, *y + *h);
                                    if has(0) || has(3) { x0 += l.x } if has(1) || has(2) { x1 += l.x }
                                    if has(0) || has(1) { y0 += l.y } if has(2) || has(3) { y1 += l.y }
                                    (*x, *y, *w, *h) = (x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs());
                                }
                                _ => {}
                            }
                        });
                    }
                });
            }
            Drag::Hnd { id, sub, i, out } => {
                let at = self.t().doc.node(id).and_then(|n| if let Kind::Path(s) = &n.kind { Some(s.get(sub)?.nodes.get(i)?.p) } else { None });
                let q = match at { Some(p) if step(m).is_some() => { let p = self.t().doc.world(id) * p; self.lock(p, q, m) } _ => q };
                let l = self.local(id, q);
                self.live(|d| drop(d.edit(id, |n| if let Kind::Path(s) = &mut n.kind {
                    let n = &mut s[sub].nodes[i];
                    if m.alt && n.smooth && n.hin != n.p { n.smooth = false }
                    let fresh = n.hin == n.p && n.hout == n.p;
                    let (a, b) = if out { (&mut n.hout, &mut n.hin) } else { (&mut n.hin, &mut n.hout) };
                    *a = l;
                    if fresh { *b = n.p - (l - n.p); n.smooth = true } else if n.smooth {
                        let len = (*b - n.p).hypot();
                        let dv = l - n.p;
                        if dv.hypot() > 1e-9 { *b = n.p - dv.normalize() * len }
                    }
                })));
            }
            Drag::NetH { id, e, b } => {
                let l = self.local(id, q);
                self.live(|d| drop(d.edit(id, |n| if let Kind::Net(n) = &mut n.kind { if b { n.edges[e].hb = l } else { n.edges[e].ha = l } })));
            }
            Drag::Bend { id, sub, i, t, from } => {
                let l = self.local(id, q);
                self.live(|d| drop(d.edit(id, |n| if let Kind::Path(s) = &mut n.kind {
                    let p = &mut s[sub];
                    let j = (i + 1) % p.nodes.len();
                    let (a, b) = (p.nodes[i], p.nodes[j]);
                    let straight = a.hout == a.p && b.hin == b.p;
                    if straight { p.nodes[i].hout = a.p.lerp(b.p, 1. / 3.); p.nodes[j].hin = a.p.lerp(b.p, 2. / 3.) }
                    let dv = l - from;
                    let w = t;
                    let (b1, b2) = (3. * (1. - t).powi(2) * t, 3. * (1. - t) * t * t);
                    p.nodes[i].hout += dv * ((1. - w) / b1);
                    p.nodes[j].hin += dv * (w / b2);
                    // la somma dei contributi è 1-w + w = 1: il punto segue il cursore
                    p.nodes[i].smooth = false;
                    p.nodes[j].smooth = false;
                })));
            }
            Drag::Grad { id, item, h } => {
                let l = self.local(id, q);
                self.live(|d| drop(d.edit(id, |n| match n.style[item].paint_mut() {
                    Paint::Grad { p0, p1, stops, .. } => match h {
                        0 => *p0 = l,
                        1 => *p1 = l,
                        k => {
                            let dv = *p1 - *p0;
                            let t = ((l - *p0).dot(dv) / dv.hypot2().max(1e-9)) as f32;
                            let (a, b) = (stops[k - 2].t, stops[k].t);
                            stops[k - 1].t = t.clamp(a, b);
                        }
                    },
                    Paint::Freeform(p) => p[h].0 = l,
                    Paint::Diffusion(c) => { let mut k = h; for c in c { if k < c.path.nodes.len() { let dv = l - c.path.nodes[k].p; c.path.nodes[k].shift(dv); break } k -= c.path.nodes.len() } }
                    _ => {}
                })));
            }
            Drag::GradNew { id, item, from } => {
                let l = self.local(id, q);
                if (l - from).hypot() < 1e-6 { return }
                let GMode::Kind(kind) = self.cv.gmode else { return };
                self.live(|d| drop(d.edit(id, |n| {
                    let p = n.style[item].paint_mut();
                    match p {
                        Paint::Grad { kind: k, p0, p1, focus, .. } => (*k, *p0, *p1, *focus) = (kind, from, l, Vec2::ZERO),
                        _ => {
                            let c = p.main_color();
                            let mut e = c.lerp(&Color::white(), 0.85);
                            e.a = c.a;
                            *p = Paint::Grad { kind, stops: vec![Stop { t: 0., color: c }, Stop { t: 1., color: e }], p0: from, p1: l, ratio: 1., spread: Spread::Pad, focus: Vec2::ZERO };
                        }
                    }
                })));
            }
            Drag::Width { id, item, k } => {
                let Some((_, _, w, a, s)) = self.width_item() else { return };
                let l = w.inverse() * q;
                let t = s.profile.get(k).map(|p| p.0).unwrap_or(0.);
                let (c, tg) = a.at(t * a.len());
                let sd = Vec2::new(tg.y, -tg.x).dot(l - c);
                let val = (sd.abs() / (s.width / 2.).max(1e-6)).min(50.);
                self.live(|d| drop(d.edit(id, |n| if let Look::Stroke(s) = &mut n.style[item].look {
                    if let Some(p) = s.profile.get_mut(k) { if m.shift { if sd > 0. { p.1 = val } else { p.2 = val } } else { (p.1, p.2) = (val, val) } }
                })));
            }
            Drag::Crop { id, i, r } => {
                let l = self.local(id, q);
                let full = self.t().doc.node(id).map(|n| { let mut n = n.clone(); n.crop = None; scene::local_bounds(&self.t().doc, &n) }).unwrap_or(r);
                self.live(|d| drop(d.edit(id, |n| {
                    let mut c = r;
                    if [0, 6, 7].contains(&i) { c.x0 = l.x.clamp(full.x0, r.x1 - 1e-3) }
                    if [2, 3, 4].contains(&i) { c.x1 = l.x.clamp(r.x0 + 1e-3, full.x1) }
                    if [0, 1, 2].contains(&i) { c.y0 = l.y.clamp(full.y0, r.y1 - 1e-3) }
                    if [4, 5, 6].contains(&i) { c.y1 = l.y.clamp(r.y0 + 1e-3, full.y1) }
                    n.crop = Some(c);
                })));
            }
            Drag::Guide { vert, i } => {
                let x = if vert { q.x } else { q.y }.round();
                self.live(|d| if let Some(g) = d.guides.get_mut(i) { g.1 = x } else { d.guides.push((vert, x)) });
            }
            Drag::Board { i, new, from, r, edge } => {
                let q = self.snap_p(q, v, off);
                self.live(|d| {
                    if new { d.boards.push(Artboard { name: trf("ui.artboard_n", &[format!("{}", i + 1)]), rect: Rect::from_points(from, q) }) } else if let Some(k) = edge {
                        let (mut n, one) = (r, 1.);
                        if matches!(k, 0 | 6 | 7) { n.x0 = q.x.min(r.x1 - one) }
                        if matches!(k, 2..=4) { n.x1 = q.x.max(r.x0 + one) }
                        if matches!(k, 0..=2) { n.y0 = q.y.min(r.y1 - one) }
                        if matches!(k, 4..=6) { n.y1 = q.y.max(r.y0 + one) }
                        d.boards[i].rect = n;
                    } else { d.boards[i].rect = r + (q - from).round() }
                });
            }
            Drag::PageCrop { .. } => self.cv.center = q,
            Drag::Persp(k) => self.live(|d| match k { 0 => d.persp.left = q, 1 => d.persp.right = q, _ => d.persp.origin = q }),
            Drag::PenH => if let Some(a) = self.cv.pen.last().map(|n| n.p) {
                // il nodo può essere stato spostato dalla calamita o da Ctrl: conta quanto si è mosso il cursore
                if self.cv.pen_at.is_some_and(|p| p.distance(sp) <= 4.) { return }
                self.cv.pen_at = None;
                // anche la punta della maniglia si aggancia e si allinea; Alt la tiene in linea col tratto che arriva
                let own = self.cv.pen.clone();
                let ray = if let Some(s) = step(m) { Some(lock_angle(a, q, s) - a) } else if m.alt { tangent(&own, true) } else { None }.filter(|u| u.hypot() > 1e-9).map(|u| (a, u));
                let q = self.aim_at(q, v, off, &own, false, ray);
                // continuando un tracciato il tratto già disegnato non cambia: si regola solo la maniglia d'uscita
                let old = self.cv.cont.is_some_and(|c| c.2 == self.cv.pen.len());
                let n = self.cv.pen.last_mut().unwrap();
                n.hout = q;
                if !old { n.hin = n.p - (q - n.p); n.smooth = true }
            },
        }
    }
    fn release(&mut self, v: &View, q: Point, m: egui::Modifiers, resp: &egui::Response) {
        let Some((d, label)) = self.cv.drag.take() else { return };
        self.cv.clear_hits();
        let base = self.pn.width_base.take().or(self.cv.base.take());
        self.cv.base = None;
        let pts = std::mem::take(&mut self.cv.pts);
        let pen = std::mem::take(&mut self.cv.pen_in);
        match d {
            Drag::PenH => { self.cv.straight = false; return }
            Drag::Pan(..) | Drag::Letters(..) => return,
            Drag::Lasso(a) => {
                let small = pts.len() < 4 || Rect::from_points(a, q).area() * v.z * v.z < 4. && pts.iter().all(|p| (*p - a).hypot() * v.z < 4.);
                let poly: geom::Poly = vec![pts.iter().map(|p| [p.x, p.y]).collect()];
                let nodes = self.tool == Tool::Node && !self.node_targets().is_empty();
                let ids = self.node_targets();
                let click = small.then(|| ops::hit(&self.t().doc, q, 5. / v.z, self.cv.deep || self.tool == Tool::Node)).flatten();
                let t = self.tab();
                if nodes {
                    if !m.shift { t.nsel.clear() }
                    if small { if click.is_none() { t.sel.clear() } return }
                    for id in ids {
                        let w = t.doc.world(id);
                        for (k, p) in constraints::points(t.doc.node(id).unwrap()).iter().enumerate() {
                            if geom::poly_contains(&poly, w * *p) && !t.nsel.contains(&(id, k)) { t.nsel.push((id, k)) }
                        }
                    }
                    return;
                }
                if !m.shift { t.sel.clear() }
                if self.tool == Tool::Node && !small && self.grab_nodes(|p| geom::poly_contains(&poly, p)) { return }
                let t = self.tab();
                let found: Vec<Id> = if small { click.into_iter().collect() } else {
                    t.doc.layers.iter().filter(|l| l.visible && !l.locked).flat_map(|l| l.children().unwrap()).filter(|c| Self::in_lasso(&t.doc, c.id, &poly)).map(|c| c.id).collect()
                };
                for f in found { if !t.sel.contains(&f) { t.sel.push(f) } }
                self.pn.item = None;
                return;
            }
            Drag::Marquee(a) => {
                let r = Rect::from_points(a, q);
                let small = r.width().max(r.height()) * v.z < 3.;
                if self.tool == Tool::Node && !self.node_targets().is_empty() {
                    let ids = self.node_targets();
                    let t = self.tab();
                    if !m.shift { t.nsel.clear() }
                    if small {
                        // un clic dentro una zona della rete la sceglie: il pannello Colore cambia solo quella
                        let one = if let [id] = ids[..] { Some(id) } else { None };
                        let hit = one.and_then(|id| if let Kind::Net(n) = &t.doc.node(id)?.kind { n.face_at(t.doc.world(id).inverse() * q).map(|k| (id, k)) } else { None });
                        self.face = hit;
                        if hit.is_some() { self.slot = Slot::Fill; self.pn.item = None; return }
                    }
                    let t = self.tab();
                    if small { if t.nsel.is_empty() && ops::hit(&t.doc, q, 5. / v.z, true).is_none() { t.sel.clear() } return }
                    for id in ids {
                        let w = t.doc.world(id);
                        for (k, p) in constraints::points(t.doc.node(id).unwrap()).iter().enumerate() {
                            if r.contains(w * *p) && !t.nsel.contains(&(id, k)) { t.nsel.push((id, k)) }
                        }
                    }
                    return;
                }
                if self.tool == Tool::Node && !small && self.grab_nodes(|p| r.contains(p)) { return }
                let t = self.tab();
                if !m.shift { t.sel.clear() }
                if !small {
                    for l in t.doc.layers.iter().filter(|l| l.visible && !l.locked) {
                        for c in l.children().unwrap().iter().filter(|c| c.visible && !c.locked) {
                            if t.sel.contains(&c.id) { continue }
                            // da sinistra a destra: dentro del tutto; al contrario: basta toccare
                            if ops::world_bounds(&t.doc, c.id).is_some_and(|b| if q.x >= a.x { r.union(b) == r } else { r.x0 <= b.x1 && b.x0 <= r.x1 && r.y0 <= b.y1 && b.y0 <= r.y1 }) { t.sel.push(c.id) }
                        }
                    }
                }
                self.pn.item = None;
                return;
            }
            Drag::Shape(a) => return self.make_shape(v, a, &pts),
            Drag::Seg(_) => {
                let (a, b) = (pts[0], pts[1]);
                if (b - a).hypot() * v.z < 3. { return }
                match self.tool {
                    Tool::Line => {
                        let s = self.stroke.clone().unwrap_or(Stroke::new(Color::black(), 2.));
                        self.insert(tr("ui.line"), Node::new(tr("ui.line"), Kind::Path(vec![SubPath { nodes: vec![PNode::corner(a), PNode::corner(b)], closed: false }]), vec![AppItem::stroke(s)]));
                    }
                    _ => {}
                }
                return;
            }
            Drag::Free => {
                if self.tool == Tool::Build { return self.build_done(m.alt) }
                let b = if pts.len() == 1 { let mut b = BezPath::new(); b.move_to(pts[0]); b.line_to(pts[0] + Vec2::new(0.01, 0.)); b } else { geom::fit_curve(&pts, 2.5 / v.z, false) };
                match self.tool {
                    Tool::Eraser => {
                        let c = geom::kstroke_of(&b, &kurbo::Stroke::new(self.cv.size).with_caps(kurbo::Cap::Round), 0.05);
                        let s = self.t().sel.clone();
                        let r = self.change(tr("ui.eraser"), |d| ops::cut(d, &s, &c));
                        if !s.is_empty() { self.tab().sel = r }
                    }
                    Tool::Gradient => {
                        let Some((id, item)) = self.t().sel.first().and_then(|i| Some((*i, self.item_of(self.t().doc.node(*i)?)?))) else { return };
                        if pts.len() < 3 { return }
                        let inv = self.t().doc.world(id).inverse();
                        let Some(path) = bez_to_subs(&(inv * b)).into_iter().next() else { return };
                        let c = DiffCurve { path, left: self.cv.diff.0.clone(), right: self.cv.diff.1.clone() };
                        self.change(tr("ui.diffusion_curve"), |d| d.edit(id, |n| match n.style[item].paint_mut() {
                            Paint::Diffusion(v) => v.push(c),
                            p => *p = Paint::Diffusion(vec![c]),
                        }));
                    }
                    _ => {
                        if pts.len() < 2 { return }
                        let mut s = self.stroke.clone().unwrap_or(Stroke::new(Color::black(), 1.));
                        (s.width, s.cap, s.join) = (self.cv.size, Cap::Round, Join::Round);
                        if self.tool == Tool::Brush {
                            s.brush = self.cv.brush;
                            let c = &self.cv;
                            let pen: Vec<crate::pen::Touch> = pen.iter().map(|p| crate::pen::Touch { force: if c.pen_force { p.force } else { 1. }, flat: if c.pen_tilt { p.flat } else { 0. }, ..*p }).collect();
                            (s.profile, s.nib) = crate::pen::profile(&pts, &pen, c.pen_min);
                        }
                        self.insert(if self.tool == Tool::Brush { tr("ui.brush") } else { tr("ui.pencil") }, Node::new(tr("ui.object_freehand"), Kind::Path(bez_to_subs(&b)), vec![AppItem::stroke(s)]));
                    }
                }
                return;
            }
            Drag::Move(_) if m.alt && base.is_some() => {
                // Alt al rilascio: la copia resta al posto dell'originale
                let b = base.clone().unwrap();
                let s = ops::tops(&b, &self.t().sel);
                let t = self.tab();
                for id in s {
                    let Some(n) = b.node(id) else { continue };
                    let mut n = n.clone();
                    reid(&mut n);
                    t.doc.siblings(id, |v, i| v.insert(i, n.into()));
                }
            }
            Drag::Guide { vert, i } => {
                let out = resp.interact_pointer_pos().or(resp.ctx.input(|x| x.pointer.latest_pos())).is_some_and(|p| if vert { p.x < resp.rect.min.x } else { p.y < resp.rect.min.y });
                if out { let g = &mut self.tab().doc.guides; if i < g.len() { g.remove(i); } }
            }
            Drag::PageCrop { i, from } => {
                let q = self.snap_p(q, v, m.command);
                let r = Rect::from_points(from, q);
                // un semplice clic non ritaglia
                if r.width().min(r.height()) * v.z < 4. { return }
                self.cv.page_crop = false;
                self.change(tr("ui.page_crop"), |d| if let Some(b) = d.boards.get_mut(i) { b.rect = r });
                self.set_tool(Tool::Select);
                self.tab().fit = true;
                self.say("");
                return;
            }
            Drag::Board { .. } => self.tab().doc.boards.retain(|b| b.rect.width() > 2. && b.rect.height() > 2.),
            _ => {}
        }
        if let Some(b) = base.filter(|b| *b != self.t().doc) {
            let t = self.tab();
            t.push_undo(&label, b);
            self.clean_sel();
        } else {
            // semplice clic: nessuna voce nella cronologia
            self.tab().rev += 1;
        }
    }
    /// Porta `q` sulla direzione comune più vicina partendo da `a`, e la ricorda per mostrarla.
    fn lock(&mut self, a: Point, q: Point, m: egui::Modifiers) -> Point {
        let q = lock_angle(a, q, step(m).unwrap_or(15.));
        self.cv.lock = Some((a, q));
        q
    }
    fn make_shape(&mut self, v: &View, a: Point, pts: &[Point]) {
        let r = Rect::from_points(pts[0], pts[1]);
        let click = r.width().max(r.height()) * v.z < 4.;
        let st = self.current_style();
        let rad = (pts[1] - a).hypot();
        let n = match self.tool {
            Tool::Text => {
                let c = self.fill.as_ref().map(|p| p.main_color()).unwrap_or(Color::black());
                let mut n = crate::demo::text("", a.x, a.y, 32., 400, c);
                n.name = tr("ui.text").into();
                let dir = self.cv.text_dir;
                if let Kind::Text(t) = &mut n.kind {
                    t.dir = dir;
                    if !click { t.box_w = Some(if t.vertical() { r.height() } else { r.width() }.max(20.)); t.size = 24. }
                }
                if !click { n.xf = Affine::translate((if dir == Dir::Rl { r.x1 } else { r.x0 }, r.y0)) }
                let id = n.id;
                self.insert(tr("ui.text"), n);
                self.cv.edit_text = Some((id, true));
                return;
            }
            _ if click => return,
            Tool::Rect => Node::new(tr("ui.rectangle"), Kind::Rect { x: r.x0, y: r.y0, w: r.width(), h: r.height(), r: self.cv.radius }, st),
            Tool::Ellipse => Node::new(tr("ui.ellipse"), Kind::Ellipse { cx: r.center().x, cy: r.center().y, rx: r.width() / 2., ry: r.height() / 2., arc: None }, st),
            Tool::Star => {
                let rot = (pts[1] - a).angle() + std::f64::consts::FRAC_PI_2;
                Node::new(if self.cv.poly { tr("ui.polygon") } else { tr("ui.star") }, Kind::Star { cx: a.x, cy: a.y, n: self.cv.star_n, r1: rad, r2: rad * 0.45, rot, poly: self.cv.poly }, st)
            }
            _ => Node::new(tr("ui.spiral"), Kind::Spiral { cx: a.x, cy: a.y, r: rad, turns: 3. }, vec![AppItem::stroke(self.stroke.clone().unwrap_or(Stroke::new(Color::black(), 2.)))]),
        };
        self.insert(&n.name.clone(), n);
    }
    /// Il punto cade sul testo dell'oggetto (o sul titolo del grafico)?
    fn text_hit(&self, id: Id, q: Point) -> bool {
        let Some(n) = self.t().doc.node(id) else { return false };
        let l = self.local(id, q);
        match &n.kind {
            Kind::Text(_) => crate::scene::local_bounds(&self.t().doc, n).inflate(4., 4.).contains(l),
            Kind::Chart(c) => crate::scene::text_layout(&self.t().doc, n).is_some_and(|(t, m)| t.cells.iter().any(|k| { let p = (m * k.m).inverse() * l; p.x >= 0. && p.x <= k.adv && p.y >= -k.up && p.y <= k.down }) && !c.title.s.is_empty()),
            _ => false,
        }
    }
    /// Posizione nel testo più vicina a un punto della tela.
    fn caret_at(&self, id: Id, q: Point) -> usize {
        let Some(n) = self.t().doc.node(id) else { return 0 };
        let (Some((t, m)), Some(s)) = (crate::scene::text_layout(&self.t().doc, n), n.text().map(|t| &t.s)) else { return 0 };
        let l = self.local(id, q);
        let best = t.cells.iter().map(|c| {
            let p = (m * c.m).inverse() * l;
            let dx = (-p.x).max(p.x - c.adv).max(0.);
            let dy = (-c.up - p.y).max(p.y - c.down).max(0.);
            (dx + dy * 4., c, p.x > c.adv / 2.)
        }).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, c, after)) = best else { return s.len() };
        if !after { return c.at }
        t.cells.iter().map(|k| k.at).filter(|a| *a > c.at).min().unwrap_or(s.len()).min(s[c.at..].find('\n').map_or(s.len(), |i| c.at + i.max(1)))
    }
    /// Sceglie il pezzo di grafico sotto il puntatore.
    fn pick_part(&mut self, id: Id, q: Point, tol: f64) -> bool {
        let l = self.local(id, q);
        let k = self.t().doc.node(id).and_then(|n| if let Kind::Chart(c) = &n.kind { c.part_at(l, tol) } else { None });
        self.chart_part = k.map(|k| (id, k));
        self.pn.item = None;
        k.is_some()
    }
    fn double(&mut self, v: &View, q: Point) {
        match self.tool {
            Tool::Pen => {
                // il doppio clic ha aggiunto due volte lo stesso punto
                if self.cv.pen.len() > 1 && self.cv.cont.is_none_or(|c| self.cv.pen.len() > c.2) { self.cv.pen.pop(); }
                self.finish_pen(false)
            }
            Tool::Persp => if ops::hit(&self.t().doc, q, 5. / v.z, false).is_some_and(|h| self.t().sel.contains(&h)) {
                self.cv.drag = None;
                self.open_plane_menu(v.s(q), self.cv.area, |q| v.s(q))
            }
            Tool::Select => {
                let Some(id) = self.ghost_at(v, v.s(q)).or_else(|| ops::hit(&self.t().doc, q, 5. / v.z, true)) else { return };
                let k = self.t().doc.node(id).map(|n| n.kind.clone());
                self.tab().sel = vec![id];
                // chi sta su una parete non ha nodi da mostrare così com'è: si aprono le voci della prospettiva. Un testo si continua a scrivere
                if self.t().doc.node(id).is_some_and(|n| n.plane.is_some()) && !matches!(k, Some(Kind::Text(_))) {
                    self.cv.drag = None;
                    return self.open_plane_menu(v.s(q), self.cv.area, |q| v.s(q));
                }
                match k {
                    _ if self.text_hit(id, q) => {
                        // doppio clic: apre il testo con la parola già scelta
                        let s = self.t().doc.node(id).and_then(|n| n.text()).map(|t| t.s.clone()).unwrap_or_default();
                        let at = self.caret_at(id, q).min(s.len());
                        let a = s[..at].rfind(char::is_whitespace).map_or(0, |i| i + s[i..].chars().next().map_or(1, |c| c.len_utf8()));
                        let b = s[at..].find(char::is_whitespace).map_or(s.len(), |i| at + i);
                        self.ed.want = Some(if self.cv.edit_text.is_some_and(|e| e.0 == id) { a..b } else { 0..0 });
                        self.cv.edit_text = Some((id, true));
                    }
                    Some(Kind::Chart(_)) => if !self.pick_part(id, q, 5. / v.z) { self.pn.bottom = Some(crate::panels::Bottom::Sheet) },
                    Some(Kind::Graph(_)) => self.pn.bottom = Some(crate::panels::Bottom::Graph),
                    Some(Kind::Net(_)) => self.tool = Tool::Node,
                    Some(Kind::Blend { .. }) => self.say(tr("ui.object_ungroup_gives_back_the_two_end")),
                    Some(Kind::Path(_) | Kind::Rect { .. } | Kind::Ellipse { .. } | Kind::Star { .. }) => {
                        // punti e curve di colore si modificano con lo strumento Gradiente
                        let free = self.t().doc.node(id).and_then(|n| n.style[self.item_of(n)?].paint().clone().into()).is_some_and(|p| matches!(p, Paint::Freeform(_) | Paint::Diffusion(_)));
                        if free { self.set_tool(Tool::Gradient) } else { self.set_mode(Tool::Node) }
                    }
                    _ => {}
                }
                self.cv.drag = None;
            }
            Tool::Node => for id in self.node_targets() {
                let l = self.local(id, q);
                let k = 7. / v.z / self.t().doc.world(id).determinant().abs().sqrt();
                if let Some(Kind::Net(n)) = self.t().doc.node(id).map(|n| &n.kind) {
                    if n.verts.iter().any(|p| (*p - l).hypot() < k) { return }
                    let Some((e, t, _)) = n.nearest_edge(l).filter(|x| x.2 < k) else { continue };
                    self.cv.drag = None;
                    let v = self.change(tr("ui.add_node"), |d| { let mut v = 0; d.edit(id, |x| if let Kind::Net(n) = &mut x.kind { v = n.add_vert(e, t) }); v });
                    self.face = None;
                    self.tab().nsel = vec![(id, v)];
                    return;
                }
                let Some(Kind::Path(s)) = self.t().doc.node(id).map(|n| n.kind.clone()) else { continue };
                if s.iter().flat_map(|s| &s.nodes).any(|n| (n.p - l).hypot() < k) { return }
                for (a, p) in s.iter().enumerate() {
                    for i in 0..p.nodes.len() - !p.closed as usize {
                        let n = geom::seg(p, i).nearest(l, 1e-3);
                        if n.distance_sq < k * k {
                            self.cv.drag = None;
                            self.change(tr("ui.add_node"), |d| d.edit(id, |x| if let Kind::Path(s) = &mut x.kind { geom::split_seg(&mut s[a], i, n.t); }));
                            let f = s[..a].iter().map(|s| s.nodes.len()).sum::<usize>() + i + 1;
                            self.tab().nsel = vec![(id, f)];
                            return;
                        }
                    }
                }
            },
            _ => {}
        }
    }
    // ---------- Sovraimpressioni ----------
    fn overlay(&self, p: &Painter, v: &View, r: egui::Rect, mouse: Option<Pos2>) {
        let t = self.t();
        let doc = self.cv.preview.as_ref().unwrap_or(&t.doc);
        let vis = Rect::from_points(v.d(r.min), v.d(r.max));
        if let Some(g) = grid_step(doc.grid, v.z).filter(|_| self.grid) {
            for vert in [true, false] {
                let (a, b) = if vert { (vis.x0, vis.x1) } else { (vis.y0, vis.y1) };
                for k in (a / g).floor() as i64..=(b / g).ceil() as i64 {
                    let c = Color32::from_rgba_unmultiplied(60, 110, 200, if k % 5 == 0 { 150 } else { 80 });
                    let s = v.s(Point::new(k as f64 * g, k as f64 * g));
                    p.line_segment(if vert { [pos2(s.x, r.min.y), pos2(s.x, r.max.y)] } else { [pos2(r.min.x, s.y), pos2(r.max.x, s.y)] }, Line::new(1_f32, c));
                }
            }
        }
        for (i, b) in doc.boards.iter().enumerate() {
            let q = v.s(b.rect.origin());
            // sopra la linea dell'abbondanza, che altrimenti lo attraversa
            p.text(q - vec2(0., 5. + (doc.bleed.max(0.) * v.z) as f32), Align2::LEFT_BOTTOM, &b.name, FontId::proportional(11.), Color32::from_gray(170));
            if doc.bleed > 0. {
                let e = b.rect.inflate(doc.bleed, doc.bleed);
                let c: Vec<Pos2> = [(e.x0, e.y0), (e.x1, e.y0), (e.x1, e.y1), (e.x0, e.y1), (e.x0, e.y0)].iter().map(|q| v.s(Point::from(*q))).collect();
                p.extend(egui::Shape::dashed_line(&c, Line::new(1_f32, Color32::from_rgb(230, 70, 70)), 6., 4.));
            }
            if self.tool == Tool::Board {
                line(p, v, &b.rect.to_path(0.1), Line::new(if i == self.cv.board { 2. } else { 1_f32 }, ACC));
                if !self.cv.page_crop && (i == self.cv.board || doc.boards.len() == 1) { (0..8).for_each(|k| square(p, v.s(corner(b.rect, k)), 4.5, false)) }
            }
        }
        for (vert, g) in &doc.guides {
            let s = v.s(Point::new(*g, *g));
            p.line_segment(if *vert { [pos2(s.x, r.min.y), pos2(s.x, r.max.y)] } else { [pos2(r.min.x, s.y), pos2(r.max.x, s.y)] }, Line::new(1_f32, Color32::from_rgb(0, 190, 220)));
        }
        if doc.persp.on {
            let g = &doc.persp;
            let (mut h, l) = doc.boards.first().map_or((360., 700.), |b| (b.rect.height() * 0.6, b.rect.width() * 0.9));
            if let Some(s) = persp_step(doc, v.z) {
                h = (h / s).ceil().clamp(1., 400.) * s;
                for (a, b, floor) in g.lines(s, h, l) { p.line_segment([v.s(a), v.s(b)], Line::new(1_f32, Color32::from_rgba_unmultiplied(190, 90, 220, if floor { 95 } else { 120 }))); }
            }
            let c = Color32::from_rgb(190, 90, 220);
            p.line_segment([v.s(g.origin), v.s(g.show(0., 0., h))], Line::new(2_f32, c));
            if self.tool == Tool::Persp { [g.left, g.right, g.origin].iter().for_each(|q| dot(p, v.s(*q), 6., false)) }
        }
        if let Some((_, _, df)) = t.diff.as_ref() {
            for (id, _, ch) in df {
                let (d, c) = match ch {
                    Change::Added => (&t.doc, Color32::from_rgb(60, 200, 90)),
                    Change::Removed => (&t.diff.as_ref().unwrap().1, Color32::from_rgb(240, 70, 70)),
                    Change::Modified => (&t.doc, Color32::from_rgb(250, 180, 40)),
                };
                if d.node(*id).is_none_or(|n| n.is_layer()) { continue }
                if let Some(b) = ops::world_bounds(d, *id) {
                    let s = egui::Rect::from_two_pos(v.s(b.origin()), v.s(Point::new(b.x1, b.y1))).expand(3.);
                    p.rect(s, 2., c.gamma_multiply(0.12), Line::new(2_f32, c), StrokeKind::Middle);
                }
            }
        }
        // riga dell'elenco dei livelli sotto il mouse: il suo oggetto si accende
        if self.pn.over.is_some() {
            for (_, m) in &self.pn.glow.shapes {
                if let Some(m) = m { p.add(App::glow_mesh(m, ACC.gamma_multiply(0.3), |q| v.s(q))); }
            }
            for (w, c) in [(9_f32, ACC.gamma_multiply(0.35)), (5., Color32::WHITE), (2.5, ACC)] { for (b, _) in &self.pn.glow.shapes { line(p, v, b, Line::new(w, c)) } }
        }
        if let Some(l) = &self.cv.light {
            // arancione: il blu si confonderebbe con la selezione
            let c = Color32::from_rgb(255, 120, 0);
            for b in &l.shapes {
                line(p, v, b, Line::new(8_f32, Color32::WHITE));
                line(p, v, b, Line::new(4_f32, c));
            }
            if let Some(q) = l.point {
                p.circle(v.s(q), 8., Color32::WHITE, Line::new(3_f32, c));
            }
        }
        if let Some((text, ids)) = self.preview_info() {
            for id in ids.iter().take(500) {
                if let Some(b) = ops::doc_path(doc, *id).filter(|b| b.elements().len() < 4000) {
                    // bordo chiaro sotto: si vede anche su forme dello stesso blu
                    line(p, v, &b, Line::new(3_f32, Color32::WHITE));
                    line(p, v, &b, Line::new(1.2_f32, ACC));
                }
            }
            label(p, r.left_bottom() + vec2(14., -30.), text);
            if self.cv.preview.is_some() { return }
        }
        if let (Tool::Tidy, Some((id, text, found)), Some(_)) = (self.tool, self.tidy_info(), mouse) {
            if let Some(b) = ops::doc_path(doc, id).filter(|b| b.elements().len() < 4000) { line(p, v, &b, Line::new(1.5_f32, ACC)) }
            if let Some((r, b)) = found {
                let c = Color32::from_rgb(255, 120, 0);
                // come diventerebbe
                if b.elements().len() < 4000 { line(p, v, b, Line::new(4_f32, Color32::WHITE)); line(p, v, b, Line::new(2_f32, c)) }
                // nodi che se ne vanno
                for q in &r.nodes {
                    let s = v.s(*q);
                    for w in [Line::new(4_f32, Color32::WHITE), Line::new(2_f32, Color32::from_rgb(220, 30, 50))] { for d in [vec2(4., 4.), vec2(4., -4.)] { p.line_segment([s - d, s + d], w); } }
                }
                // il punto com'è e dove andrebbe: a volte la differenza è meno di un pixel, quindi conta il cerchio
                for m in &r.points {
                    p.line_segment([v.s(m.from), v.s(m.to)], Line::new(1.5_f32, c));
                    p.circle(v.s(m.to), 7., Color32::from_white_alpha(120), Line::new(4_f32, Color32::WHITE));
                    p.circle_stroke(v.s(m.to), 7., Line::new(2_f32, c));
                }
            }
            label(p, r.left_bottom() + vec2(14., -30.), text);
        }
        if self.tool == Tool::Decorate {
            // verde: da decorare; arancione: decori
            for (ids, c) in [(&self.cv.deco.picks.0, Color32::from_rgb(20, 170, 80)), (&self.cv.deco.picks.1, Color32::from_rgb(240, 120, 0))] {
                for id in ids {
                    let Some(b) = ops::world_bounds(doc, *id) else { continue };
                    let s = egui::Rect::from_two_pos(v.s(b.origin()), v.s(Point::new(b.x1, b.y1))).expand(4.);
                    p.rect(s, 3., Color32::TRANSPARENT, Line::new(4_f32, Color32::WHITE), StrokeKind::Middle);
                    p.rect(s, 3., Color32::TRANSPARENT, Line::new(2_f32, c), StrokeKind::Middle);
                }
            }
            label(p, r.left_bottom() + vec2(14., -30.), self.deco_message());
            if self.cv.deco.busy() { return }
        }
        for (id, q) in &self.cv.ghosts.1 {
            let on = t.sel.contains(id);
            let b = egui::Rect::from_center_size(v.s(*q), vec2(28., 28.));
            p.rect(b, 6., Color32::from_gray(48), Line::new(if on { 2. } else { 1_f32 }, if on { ACC } else { Color32::from_gray(150) }), StrokeKind::Middle);
            icons::draw(p, b.shrink(5.), icons::DIAGRAM, Color32::from_gray(235));
        }
        for id in ops::tops(doc, &t.sel) {
            if let Some(b) = ops::doc_path(doc, id).filter(|b| b.elements().len() < 4000) {
                // qui non c'è riquadro: il bordo chiaro fa vedere la selezione su qualsiasi colore
                if self.tool == Tool::SameColor { line(p, v, &b, Line::new(4_f32, Color32::WHITE)); line(p, v, &b, Line::new(2_f32, ACC)) }
                else { line(p, v, &b, Line::new(1_f32, ACC)) }
            }
        }
        if let (Some(g), true) = (self.grips(), matches!(self.tool, Tool::Select | Tool::Persp)) {
            p.add(egui::Shape::closed_line([0, 2, 4, 6].map(|i| v.s(g.0[i])).to_vec(), Line::new(1_f32, ACC)));
            if !matches!(self.cv.drag, Some((Drag::Move(_), _))) {
                let rh = Self::rot_handle(&g, v);
                p.line_segment([v.s(g.0[1]), rh], Line::new(1_f32, ACC));
                dot(p, rh, 4.5, false);
                for h in Self::skew_handles(&g, v).into_iter().flatten() {
                    p.add(egui::Shape::convex_polygon(vec![h + vec2(0., -5.), h + vec2(5., 0.), h + vec2(0., 5.), h + vec2(-5., 0.)], Color32::WHITE, Line::new(1.2_f32, ACC)));
                }
                (0..8).for_each(|i| square(p, v.s(g.0[i]), 3.5, false));
            }
        }
        if let Some(part) = self.part() { if let Some(n) = t.doc.node(part.id()) {
            let w = t.doc.world(n.id);
            match (&part, &n.kind) {
                (crate::richtext::Part::Text(_, r), _) => if let Some((l, m)) = crate::scene::text_layout(&t.doc, n) {
                    for c in l.cells.iter().filter(|c| r.contains(&c.at)) {
                        let q = [(0., -c.up), (c.adv, -c.up), (c.adv, c.down), (0., c.down)].map(|q| v.s(w * m * c.m * Point::from(q)));
                        p.add(egui::Shape::convex_polygon(q.to_vec(), ACC.gamma_multiply(0.28), Line::NONE));
                    }
                },
                (crate::richtext::Part::Chart(_, k), Kind::Chart(c)) => {
                    let b = w * c.part_path(*k);
                    line(p, v, &b, Line::new(4_f32, Color32::WHITE));
                    line(p, v, &b, Line::new(2_f32, ACC));
                }
                _ => {}
            }
        } }
        if self.tool == Tool::Node { self.node_overlay(p, v) }
        if self.comb {
            for id in &t.sel {
                if let Some(Kind::Path(s)) = t.doc.node(*id).map(|n| &n.kind) {
                    let w = t.doc.world(*id);
                    for q in s { for i in 0..q.nodes.len() - !q.closed as usize {
                        let c = geom::seg(q, i);
                        let l = kurbo::ParamCurveArclen::arclen(&c, 0.1);
                        let mut prev = None;
                        for k in 0..=24 {
                            let u = k as f64 / 24.;
                            let (a, b) = (c.eval((u - 0.001).max(0.)), c.eval((u + 0.001).min(1.)));
                            let tg = b - a;
                            if tg.hypot() < 1e-12 { continue }
                            let tg = tg.normalize();
                            let x = c.eval(u);
                            let y = x + Vec2::new(tg.y, -tg.x) * (geom::curvature(&c, u) * l * l * 0.12).clamp(-400., 400.);
                            p.line_segment([v.s(w * x), v.s(w * y)], Line::new(0.8_f32, Color32::from_rgba_unmultiplied(220, 60, 220, 130)));
                            if let Some(o) = prev { p.line_segment([o, v.s(w * y)], Line::new(1.3_f32, Color32::from_rgb(220, 60, 220))); }
                            prev = Some(v.s(w * y));
                        }
                    } }
                }
            }
        }
        match self.tool {
            Tool::Gradient => if let Some((id, n)) = t.sel.first().and_then(|i| Some((*i, t.doc.node(*i)?))) {
                if let Some(i) = self.item_of(n) {
                    let w = t.doc.world(id);
                    let mut pt = n.style[i].paint().clone();
                    let g = grad_points(&pt);
                    if let Paint::Grad { p0, p1, .. } = &pt { p.line_segment([v.s(w * *p0), v.s(w * *p1)], Line::new(3_f32, Color32::from_black_alpha(120))); p.line_segment([v.s(w * *p0), v.s(w * *p1)], Line::new(1.5_f32, Color32::WHITE)); }
                    if let Paint::Diffusion(c) = &pt { c.iter().for_each(|c| line(p, v, &(w * c.path.bez()), Line::new(1.5_f32, Color32::WHITE))) }
                    let ord: Vec<usize> = match &pt { Paint::Grad { stops, .. } => (0..g.len()).map(|h| match h { 0 => 0, 1 => stops.len() - 1, h => h - 1 }).collect(), _ => (0..g.len()).collect() };
                    let diff = matches!(pt, Paint::Diffusion(_));
                    let cs: Vec<Color> = pt.colors_mut().iter().map(|c| (**c).clone()).collect();
                    for (h, q) in g.iter().enumerate() {
                        let s = v.s(w * *q);
                        if diff { dot(p, s, 4., false); continue }
                        p.circle(s, if ord[h] == self.pn.stop { 8. } else { 6. }, cs.get(ord[h]).map(egc).unwrap_or(Color32::WHITE), Line::new(2_f32, Color32::WHITE));
                        p.circle_stroke(s, if ord[h] == self.pn.stop { 9.5 } else { 7.5 }, Line::new(1_f32, Color32::BLACK));
                    }
                }
            },
            Tool::Width => if let Some((_, _, w, a, s)) = self.width_item() {
                for q in &s.profile {
                    let (c, tg) = a.at(q.0 * a.len());
                    let n = Vec2::new(tg.y, -tg.x) * s.width / 2.;
                    let (x, y) = (v.s(w * (c + n * q.1)), v.s(w * (c - n * q.2)));
                    p.line_segment([x, y], Line::new(1.2_f32, ACC));
                    dot(p, x, 3.5, false);
                    dot(p, y, 3.5, false);
                    dot(p, v.s(w * c), 4., true);
                }
            },
            Tool::Crop => if let Some((_, f, c)) = self.crop_rect() {
                line(p, v, &(f * c.to_path(0.1)), Line::new(2_f32, Color32::WHITE));
                line(p, v, &(f * c.to_path(0.1)), Line::new(1_f32, Color32::BLACK));
                (0..8).for_each(|i| square(p, v.s(f * corner(c, i)), 4.5, false));
            },
            Tool::Weave => for w in &doc.weaves {
                p.circle_stroke(v.s(doc.world(w.upper) * w.at), 9., Line::new(2_f32, SNAP));
            },
            _ => {}
        }
        if let Some(b) = self.cv.blend.and_then(|i| ops::doc_path(doc, i)) { line(p, v, &b, Line::new(2.5_f32, SNAP)) }
        if let Some((q, k)) = self.cv.hitp {
            let s = v.s(q);
            // quadrato = nodo, triangolo = metà, crocetta = centro, X = incrocio, rombo = lato, più = griglia
            let c = Color32::from_rgb(255, 130, 0);
            let cross = |r: f32, d: bool, w: f32, c: Color32| { let (a, b) = if d { (vec2(r, r), vec2(r, -r)) } else { (vec2(r, 0.), vec2(0., r)) }; p.line_segment([s - a, s + a], Line::new(w, c)); p.line_segment([s - b, s + b], Line::new(w, c)); };
            match k {
                magnet::POINT => drop(p.rect(egui::Rect::from_center_size(s, vec2(11., 11.)), 0., c.gamma_multiply(0.35), Line::new(2_f32, c), StrokeKind::Middle)),
                magnet::MIDDLE => drop(p.add(egui::Shape::convex_polygon(vec![s + vec2(0., -7.), s + vec2(7., 5.), s + vec2(-7., 5.)], c.gamma_multiply(0.35), Line::new(2_f32, c)))),
                magnet::CENTER => { p.circle_stroke(s, 7., Line::new(1.5_f32, c)); cross(4., false, 1.5, c) }
                magnet::CROSS => cross(6., true, 2.5, c),
                magnet::GRID => cross(6., false, 1.5, SNAP),
                magnet::GUIDE => { p.circle(s, 4., Color32::WHITE, Line::new(2_f32, SNAP)); }
                _ => drop(p.add(egui::Shape::convex_polygon(vec![s + vec2(0., -7.), s + vec2(7., 0.), s + vec2(0., 7.), s + vec2(-7., 0.)], SNAP.gamma_multiply(0.35), Line::new(2_f32, SNAP)))),
            }
            // guide e griglia si vedono già: un'etichetta che segue il puntatore darebbe fastidio
            if !matches!(k, magnet::GRID | magnet::GUIDE) { label(p, s + vec2(12., -24.), tr(k).to_string()) }
        }
        if let Some(hit) = self.cv.pen_hit {
            if self.cv.hit_from.len() == 2 {
                p.circle(v.s(hit), 6., Color32::WHITE, Line::new(2_f32, SNAP));
            }
            for q in &self.cv.hit_from {
                let (a, b) = (v.s(*q), v.s(hit));
                if a.distance(b) > 0.5 {
                    let ext = (b - a).normalized() * r.size().length();
                    p.line_segment([a - ext, b + ext], Line::new(1_f32, SNAP));
                }
            }
        }
        for q in &self.cv.hit_from { p.circle(v.s(*q), 5., Color32::WHITE, Line::new(2_f32, SNAP)); }
        for (a, b) in self.cv.walls.iter().flatten().filter(|_| self.cv.drag.is_some()) { p.line_segment([v.s(*a), v.s(*b)], Line::new(1.5_f32, SNAP)); }
        for (x, vert) in [(self.cv.hit.0, true), (self.cv.hit.1, false)] {
            if let Some(x) = x {
                let s = v.s(Point::new(x, x));
                p.line_segment(if vert { [pos2(s.x, r.min.y), pos2(s.x, r.max.y)] } else { [pos2(r.min.x, s.y), pos2(r.max.x, s.y)] }, Line::new(1_f32, SNAP));
            }
        }
        if let (true, Some(m)) = (self.cv.loupe.is_some(), mouse) { self.draw_loupe(p, v, m) }
        // la Penna segnala le estremità da cui si può proseguire
        if self.tool == Tool::Pen && self.cv.drag.is_none() {
            if let Some((_, _, q)) = mouse.and_then(|m| { let e = self.end_at(v, m)?; self.open_ends().into_iter().find(|o| (o.0, o.1) == e) }) {
                p.circle_stroke(v.s(q), 8., Line::new(2_f32, SNAP));
                label(p, v.s(q) + vec2(12., -24.), tr(if self.cv.pen.is_empty() { "ui.pen_continue" } else { "ui.pen_join" }).to_string());
            } else if let Some(q) = self.cv.aim.filter(|a| self.cv.pen.len() > 1 && *a == self.cv.pen[0].p) {
                p.circle_stroke(v.s(q), 8., Line::new(2_f32, SNAP));
                label(p, v.s(q) + vec2(12., -24.), tr("ui.pen_close").to_string());
            }
        }
        if self.tool == Tool::Build {
            let (b, red) = (&self.cv.build, Color32::from_rgb(230, 38, 38));
            let drag = matches!(self.cv.drag, Some((Drag::Free, _)));
            if let Some(k) = b.plan.as_ref().filter(|_| drag || mouse.is_some()) {
                let show: Vec<usize> = if drag { b.hit.clone() } else { b.over.into_iter().collect() };
                let erase = p.ctx().input(|i| i.modifiers.alt);
                for i in show {
                    if !b.zones {
                        line(p, v, &k.pieces[i].path, Line::new(5_f32, Color32::from_white_alpha(210)));
                        line(p, v, &k.pieces[i].path, Line::new(3_f32, red));
                        continue;
                    }
                    let c = if erase { red } else { ACC };
                    let m = crate::scene::tessellate(k.zone_path(i), true, 0.4 / v.z);
                    let mut e = egui::Mesh::default();
                    m.v.iter().for_each(|q| e.colored_vertex(v.s(Point::new(q[0] as f64, q[1] as f64)), c.gamma_multiply(0.45)));
                    e.indices = m.i.clone();
                    p.add(egui::Shape::mesh(e));
                    line(p, v, k.zone_path(i), Line::new(2_f32, c));
                }
            }
        }
        if let (Tool::Brush | Tool::Pencil | Tool::Eraser, Some(m), false) = (self.tool, mouse, self.cv.dropper) {
            let moving = matches!(self.cv.drag, Some((Drag::Pan(..), _))) || p.ctx().input(|i| i.key_down(Key::Space)) && self.cv.drag.is_none() && !p.ctx().wants_keyboard_input();
            if !moving {
                let r = (self.cv.size * v.z / 2.) as f32;
                let (dark, light) = (Color32::from_black_alpha(210), Color32::from_white_alpha(230));
                // chiaro fuori e scuro dentro: si vede su qualunque colore
                p.circle_stroke(m, r.max(1.) + 1., Line::new(1_f32, light));
                p.circle_stroke(m, r.max(1.), Line::new(1_f32, dark));
                // un cerchio minuscolo si perderebbe: quattro tacche lo indicano; in uno enorme un punto segna il centro
                if r < 5. {
                    for d in [vec2(1., 0.), vec2(-1., 0.), vec2(0., 1.), vec2(0., -1.)] {
                        let l = [m + d * (r + 4.), m + d * (r + 9.)];
                        p.line_segment(l, Line::new(3_f32, light));
                        p.line_segment(l, Line::new(1_f32, dark));
                    }
                } else if r > 40. { p.circle(m, 1.5, dark, Line::new(1_f32, light)); }
            }
        }
        if self.tool == Tool::Knife {
            let (k, red) = (&self.cv.knife, Color32::from_rgb(230, 38, 38));
            let over = k.over.filter(|_| mouse.is_some()).map(|o| v.s(o.1));
            let point = |c: Pos2, on: bool| { p.circle(c, 5., if on { red } else { Color32::from_gray(150) }, Line::new(1.5_f32, Color32::WHITE)); };
            if let (Some(a), Some(b), true) = (k.start, over, k.ready) {
                p.line_segment([v.s(a.1), b], Line::new(4_f32, Color32::from_white_alpha(200)));
                p.line_segment([v.s(a.1), b], Line::new(2_f32, red));
            }
            if let Some(o) = over { point(o, k.start.is_none() || k.ready) }
            if let Some(a) = k.start { point(v.s(a.1), true) }
        }
        // anteprime
        if !self.cv.pen.is_empty() {
            let mut n = self.cv.pen.clone();
            if let (Some(m), None) = (mouse, &self.cv.drag) { n.push(PNode::corner(self.cv.aim.unwrap_or(v.d(m)))) }
            line(p, v, &SubPath { nodes: n, closed: false }.bez(), Line::new(1.5_f32, ACC));
            for (i, n) in self.cv.pen.iter().enumerate() {
                if i + 1 == self.cv.pen.len() && n.hout != n.p {
                    p.line_segment([v.s(n.hin), v.s(n.hout)], Line::new(1_f32, ACC));
                    dot(p, v.s(n.hin), 3., false);
                    dot(p, v.s(n.hout), 3., false);
                }
                square(p, v.s(n.p), 3.5, i == 0);
            }
        }
        if let Some((a, q)) = self.cv.lock.filter(|l| (l.1 - l.0).hypot() * v.z > 6.) {
            // direzione bloccata: la retta su cui ci si muove e il suo angolo
            let (x, y) = (v.s(a), v.s(q));
            let d = (y - x).normalized() * 4000.;
            p.line_segment([x - d, x + d], Line::new(1_f32, SNAP.gamma_multiply(0.55)));
            // per la stella lo zero è la punta in alto, come per gli oggetti ruotati
            let g = (q - a).angle().to_degrees();
            let g = if self.tool == Tool::Star { g + 90. } else { -g };
            label(p, y + vec2(14., -26.), format!("{:.0}°", g.rem_euclid(360.).round() % 360. + 0.));
        }
        let q = &self.cv.pts;
        match (&self.cv.drag, mouse) {
            (Some((Drag::PageCrop { from, .. }, _)), Some(m)) => {
                // ciò che resterà fuori si scurisce
                let k = egui::Rect::from_two_pos(v.s(*from), m).intersect(r);
                for o in [egui::Rect::from_min_max(r.min, pos2(r.max.x, k.min.y)), egui::Rect::from_min_max(pos2(r.min.x, k.max.y), r.max), egui::Rect::from_min_max(pos2(r.min.x, k.min.y), pos2(k.min.x, k.max.y)), egui::Rect::from_min_max(pos2(k.max.x, k.min.y), pos2(r.max.x, k.max.y))] { p.rect_filled(o, 0., Color32::from_black_alpha(130)); }
                p.rect_stroke(k, 0., Line::new(1.5_f32, ACC), StrokeKind::Middle);
                let q = v.d(m);
                label(p, m + vec2(14., 14.), format!("{:.0} × {:.0}", (q.x - from.x).abs(), (q.y - from.y).abs()));
            }
            (Some((Drag::Marquee(a), _)), Some(m)) => { p.rect(egui::Rect::from_two_pos(v.s(*a), m), 0., ACC.gamma_multiply(0.12), Line::new(1_f32, ACC), StrokeKind::Middle); }
            (Some((Drag::Lasso(_), _)), _) if q.len() > 1 => {
                let l: Vec<Pos2> = q.iter().map(|q| v.s(*q)).collect();
                p.add(egui::Shape::line_segment([l[l.len() - 1], l[0]], Line::new(1_f32, ACC.gamma_multiply(0.5))));
                p.add(egui::Shape::line(l, Line::new(1.5_f32, ACC)));
            }
            (Some((Drag::Shape(a), _)), _) if q.len() == 2 => {
                let r = Rect::from_points(q[0], q[1]);
                let rad = (q[1] - *a).hypot();
                let k = match self.tool {
                    Tool::Ellipse => Kind::Ellipse { cx: r.center().x, cy: r.center().y, rx: r.width() / 2., ry: r.height() / 2., arc: None },
                    Tool::Star => Kind::Star { cx: a.x, cy: a.y, n: self.cv.star_n, r1: rad, r2: rad * 0.45, rot: (q[1] - *a).angle() + std::f64::consts::FRAC_PI_2, poly: self.cv.poly },
                    Tool::Spiral => Kind::Spiral { cx: a.x, cy: a.y, r: rad.max(0.1), turns: 3. },
                    _ => Kind::Rect { x: r.x0, y: r.y0, w: r.width(), h: r.height(), r: if self.tool == Tool::Rect { self.cv.radius } else { 0. } },
                };
                if let Some(b) = Node::new("", k, vec![]).base_path() { line(p, v, &b, Line::new(1.5_f32, ACC)) }
                if let Some(m) = mouse { label(p, m + vec2(14., 14.), format!("{:.1} × {:.1}", r.width(), r.height())) }
            }
            (Some((Drag::Seg(_) | Drag::Free, _)), _) if q.len() > 1 => {
                let w = if matches!(self.tool, Tool::Eraser | Tool::Brush | Tool::Pencil) { (self.cv.size * v.z) as f32 } else { 1.5 };
                let c = match self.tool { Tool::Eraser => Color32::from_white_alpha(140), Tool::Build => Color32::from_gray(if self.cv.build.zones { 200 } else { 160 }), Tool::Brush | Tool::Pencil => self.stroke.as_ref().map(|s| egc(&s.paint.main_color())).unwrap_or(Color32::BLACK), _ => ACC };
                let pen = &self.cv.pen_in;
                if self.tool == Tool::Brush && self.cv.pen_force && pen.len() >= q.len() && pen.iter().any(|p| p.force < 0.999) {
                    // anteprima già larga quanto si preme
                    for (k, s) in q.windows(2).enumerate() {
                        let f = (self.cv.pen_min + (1. - self.cv.pen_min) * pen[k + 1].force) as f32;
                        p.line_segment([v.s(s[0]), v.s(s[1])], Line::new((w * f).max(0.5), c));
                        if w * f > 3. { p.circle_filled(v.s(s[1]), w * f / 2., c); }
                    }
                } else { p.add(egui::Shape::line(q.iter().map(|q| v.s(*q)).collect(), Line::new(w, c))); }
            }
            _ => {}
        }
        if let (Some((a, b)), Tool::Measure) = (self.cv.measure, self.tool) {
            let (x, y) = (v.s(a), v.s(b));
            p.line_segment([x, y], Line::new(1.5_f32, SNAP));
            let d = b - a;
            label(p, y + vec2(12., 10.), trf("ui.measure_readout", &[format!("{:.2}", d.hypot()), format!("{:.2}", d.hypot() * 25.4 / 96.), format!("{:.1}", -d.angle().to_degrees()), format!("{:.1}", d.x), format!("{:.1}", d.y)]));
        }
    }
    /// Lente accanto al puntatore: i pixel ingranditi e il colore che si prenderebbe.
    fn draw_loupe(&self, p: &Painter, v: &View, m: Pos2) {
        const N: u32 = 11;
        const S: f32 = 9.;
        let Some((q, _, _, px)) = &self.cv.loupe else { return };
        if px.len() != (N * N) as usize || v.s(*q).distance(m) > 3. { return }
        let side = N as f32 * S;
        // dall'altra parte del puntatore vicino ai bordi
        let c = p.clip_rect();
        let o = pos2(if m.x + 24. + side < c.max.x { m.x + 24. } else { m.x - 24. - side }, if m.y + 24. + side + 24. < c.max.y { m.y + 24. } else { m.y - 48. - side });
        let r = egui::Rect::from_min_size(o, vec2(side, side));
        for (i, k) in px.iter().enumerate() { p.rect_filled(egui::Rect::from_min_size(o + vec2((i as u32 % N) as f32 * S, (i as u32 / N) as f32 * S), vec2(S + 0.5, S + 0.5)), 0., *k); }
        let mid = egui::Rect::from_center_size(r.center(), vec2(S + 2., S + 2.));
        p.rect_stroke(mid, 0., Line::new(3_f32, Color32::BLACK), StrokeKind::Outside);
        p.rect_stroke(mid, 0., Line::new(1.5_f32, Color32::WHITE), StrokeKind::Outside);
        p.rect_stroke(r, 2., Line::new(3_f32, Color32::from_gray(35)), StrokeKind::Outside);
        p.rect_stroke(r, 2., Line::new(1_f32, Color32::WHITE), StrokeKind::Outside);
        let k = px[px.len() / 2];
        label(p, o + vec2(4., side + 7.), format!("#{:02x}{:02x}{:02x}", k.r(), k.g(), k.b()));
    }
    fn node_overlay(&self, p: &Painter, v: &View) {
        let t = self.t();
        for id in self.node_targets() {
            let n = t.doc.node(id).unwrap();
            let w = t.doc.world(id);
            let on = |k| t.nsel.contains(&(id, k));
            let hnd = |a: Point, b: Point| { p.line_segment([v.s(w * a), v.s(w * b)], Line::new(1_f32, ACC)); dot(p, v.s(w * b), 3., false) };
            Self::arc_handles(n).iter().for_each(|(h, _)| dot(p, v.s(w * *h), 5., true));
            match &n.kind {
                Kind::Path(s) => {
                    line(p, v, &(w * subs_to_bez(s)), Line::new(1_f32, ACC));
                    let mut k = 0;
                    for n in s.iter().flat_map(|s| &s.nodes) {
                        if on(k) { if n.hin != n.p { hnd(n.p, n.hin) } if n.hout != n.p { hnd(n.p, n.hout) } }
                        if n.smooth { dot(p, v.s(w * n.p), 4., on(k)) } else { square(p, v.s(w * n.p), 3.5, on(k)) }
                        k += 1;
                    }
                }
                Kind::Net(net) => {
                    if let Some(f) = self.face.filter(|f| f.0 == n.id).and_then(|f| net.faces.get(f.1)) {
                        let b = w * net.face_path(f);
                        line(p, v, &b, Line::new(6_f32, Color32::WHITE));
                        line(p, v, &b, Line::new(3_f32, ACC));
                    }
                    line(p, v, &(w * net.edges_path()), Line::new(1.2_f32, ACC));
                    for e in &net.edges { if on(e.a) { hnd(net.verts[e.a], e.ha) } if on(e.b) { hnd(net.verts[e.b], e.hb) } }
                    net.verts.iter().enumerate().for_each(|(k, q)| square(p, v.s(w * *q), 3.5, on(k)));
                }
                _ => constraints::points(n).iter().enumerate().for_each(|(k, q)| square(p, v.s(w * *q), 3.5, on(k))),
            }
        }
        for c in &t.doc.constraints {
            let r = c.kind.refs();
            let pt: Vec<Pos2> = r.iter().filter_map(|r| { let n = t.doc.node(r.node)?; Some(v.s(t.doc.world(r.node) * *constraints::points(n).get(r.i)?)) }).collect();
            if pt.is_empty() { continue }
            let m = pt.iter().fold(vec2(0., 0.), |a, b| a + b.to_vec2()) / pt.len() as f32;
            let s = match &c.kind { constraints::CKind::Distance(_, _, d) => format!("{d:.1}"), constraints::CKind::Radius(_, d) => format!("R {d:.1}"), k => k.name().chars().take(3).collect() };
            p.text(m.to_pos2() + vec2(8., -8.), Align2::LEFT_BOTTOM, s, FontId::proportional(10.5), Color32::from_rgb(230, 90, 30));
        }
    }
    fn draw_rulers(&mut self, ui: &mut egui::Ui, full: egui::Rect, r: egui::Rect, v: &View) {
        let bg = Color32::from_gray(48);
        for vert in [false, true] {
            let b = if vert { egui::Rect::from_min_max(pos2(full.min.x, r.min.y), pos2(r.min.x, r.max.y)) } else { egui::Rect::from_min_max(pos2(r.min.x, full.min.y), pos2(r.max.x, r.min.y)) };
            let resp = ui.interact(b, ui.id().with(("righello", vert)), egui::Sense::drag());
            let p = ui.painter_at(b);
            p.rect_filled(b, 0., bg);
            let mut s = 1.;
            for k in [1., 2., 5., 10., 20., 50., 100., 200., 500., 1000., 2000., 5000., 10000.] { s = k; if k * v.z > 55. { break } }
            let (a, z) = if vert { (v.d(b.min).y, v.d(b.max).y) } else { (v.d(b.min).x, v.d(b.max).x) };
            for k in (a / s * 5.).floor() as i64..=(z / s * 5.).ceil() as i64 {
                let x = k as f64 * s / 5.;
                let q = v.s(Point::new(x, x));
                let big = k % 5 == 0;
                let l = if big { 18. } else { 5. };
                let c = Line::new(1_f32, Color32::from_gray(if big { 105 } else { 90 }));
                p.line_segment(if vert { [pos2(b.max.x - l, q.y), pos2(b.max.x, q.y)] } else { [pos2(q.x, b.max.y - l), pos2(q.x, b.max.y)] }, c);
                if big {
                    let f = FontId::proportional(9.);
                    if vert { let g = p.layout_no_wrap(format!("{x}"), f, Color32::from_gray(170)); p.add(egui::epaint::TextShape::new(pos2(b.min.x + 1., q.y - 2.), g, Color32::from_gray(170)).with_angle(-std::f32::consts::FRAC_PI_2)); }
                    else { p.text(pos2(q.x + 3., b.min.y + 1.), Align2::LEFT_TOP, format!("{x}"), f, Color32::from_gray(170)); }
                }
            }
            if resp.drag_started() {
                // dal righello orizzontale nasce una guida orizzontale
                let i = self.t().doc.guides.len();
                self.begin(Drag::Guide { vert, i }, tr("ui.new_guide"));
            }
        }
        ui.painter().rect_filled(egui::Rect::from_min_max(full.min, r.min), 0., bg);
    }
    fn text_editor(&mut self, ui: &mut egui::Ui, v: &View) {
        let Some((id, focus)) = self.cv.edit_text else { return };
        if self.t().doc.node(id).is_none_or(|n| n.text().is_none()) {
            self.cv.edit_text = None;
            return;
        }
        let b = ops::world_bounds(&self.t().doc, id).filter(|r| r.width() > 0.);
        let at = b.map(|r| v.s(Point::new(r.x0, r.y1))).unwrap_or_else(|| v.s(self.t().doc.world(id) * Point::ZERO)) + vec2(0., 12.);
        self.cv.edit_text = Some((id, false));
        let done = self.text_box(ui, id, at, focus);
        if done {
            self.cv.edit_text = None;
            self.ed.sel = 0..0;
            if self.t().doc.node(id).is_some_and(|n| matches!(&n.kind, Kind::Text(t) if t.s.is_empty())) { self.change(tr("ui.delete_empty_text"), |d| d.remove(id)); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn magnet_follows_visible_grid() {
        assert_eq!(grid_step(10., 1.), Some(10.));
        assert_eq!(grid_step(10., 4.), Some(10.));
        assert_eq!(grid_step(10., 0.5), Some(50.));
        assert_eq!(grid_step(10., 0.1), Some(250.));
        assert_eq!((grid_step(0., 1.), grid_step(f64::NAN, 1.)), (None, None));
        for z in [0.01, 0.07, 0.3, 0.79, 0.8, 2., 60.] { assert!(grid_step(10., z).unwrap() * z >= 8.) }
    }
}

#[cfg(test)]
mod pen_tests {
    use super::*;
    fn click(c: &mut Canvas, x: f64) {
        c.pen_mark();
        c.pen.push(PNode::corner(Point::new(x, 0.)));
    }
    fn xs(c: &Canvas) -> Vec<f64> { c.pen.iter().map(|n| n.p.x).collect() }
    #[test]
    fn undo_removes_one_point_at_a_time() {
        let mut c = Canvas::default();
        assert!(!c.pen_step(false, 1) && !c.pen_step(true, 1));
        for x in [1., 2., 3.] { click(&mut c, x) }
        assert!(c.pen_step(false, 1));
        assert_eq!(xs(&c), [1., 2.]);
        assert!(c.pen_step(true, 1));
        assert_eq!(xs(&c), [1., 2., 3.]);
        // niente da ripetere, ma il documento non si tocca a metà tracciato
        assert!(c.pen_step(true, 1));
        assert_eq!(xs(&c), [1., 2., 3.]);
        for _ in 0..3 { assert!(c.pen_step(false, 1)) }
        assert!(xs(&c).is_empty() && !c.pen_step(false, 1));
        // anche il primo punto torna, se nel frattempo il documento non è cambiato
        assert!(!c.pen_can(true, 2) && !c.pen_step(true, 2));
        assert!(c.pen_step(true, 1));
        assert_eq!(xs(&c), [1.]);
        // un punto nuovo cancella quelli annullati
        click(&mut c, 9.);
        assert!(!c.pen_can(true, 1));
        assert_eq!(xs(&c), [1., 9.]);
    }
    #[test]
    fn a_finished_path_reopens_at_any_point() {
        let mut c = Canvas::default();
        for x in [1., 2., 3., 4.] { click(&mut c, x) }
        let l = c.pen_log();
        assert_eq!(l.steps.len(), 5);
        c.pen_clear();
        c.pen_load(&l, 2, 7);
        assert_eq!((xs(&c), c.pen_steps(7)), (vec![1., 2.], (2, 2)));
        assert!(c.pen_same(Some(&l)));
        for j in 0..=4 { assert_eq!(c.pen_nodes(j).unwrap().len(), j) }
        assert!(c.pen_nodes(5).is_none());
        assert!(c.pen_step(true, 7) && c.pen_step(true, 7) && c.pen_same(Some(&l)));
        assert_eq!(xs(&c), [1., 2., 3., 4.]);
        // un punto nuovo ne fa un altro tracciato
        click(&mut c, 9.);
        assert!(!c.pen_same(Some(&l)));
        // il doppio clic finale non lascia un punto in più
        c.pen.pop();
        assert_eq!(c.pen_log().steps.len(), 5);
    }
    #[test]
    fn undo_while_dragging_a_handle_and_continuing_a_path() {
        let mut c = Canvas::default();
        // si prolunga un tracciato di due nodi
        c.pen_mark();
        (c.pen, c.cont) = (vec![PNode::corner(Point::new(1., 0.)), PNode::corner(Point::new(2., 0.))], Some((7, 0, 2)));
        c.pen.last_mut().unwrap().hout = Point::new(2., 5.);
        click(&mut c, 3.);
        c.drag = Some((Drag::PenH, String::new()));
        assert!(c.pen_step(false, 1) && c.drag.is_none());
        assert_eq!((xs(&c), c.cont, c.pen[1].hout.y), (vec![1., 2.], Some((7, 0, 2)), 5.));
        assert!(c.pen_step(false, 1));
        assert!(c.pen.is_empty() && c.cont.is_none());
    }
}

/// Passo degli angoli disegnando: Maiusc, 15°. Ctrl è della calamita.
fn step(m: egui::Modifiers) -> Option<f64> { m.shift.then_some(15.) }
/// Direzione in cui prosegue dritto un tracciato. `incoming`: quella con cui arriva all'ultimo nodo, qualunque maniglia abbia in uscita.
fn tangent(n: &[PNode], incoming: bool) -> Option<Vec2> {
    let (l, r) = n.split_last()?;
    let back = r.last().map(|p| if (p.hout - p.p).hypot() > 1e-9 { l.p - p.hout } else { l.p - p.p });
    if incoming { return back.filter(|v| v.hypot() > 1e-9).or((r.is_empty()).then_some(l.p - l.hin).filter(|v| v.hypot() > 1e-9)) }
    [Some(l.hout - l.p), Some(l.p - l.hin), back].into_iter().flatten().find(|v| v.hypot() > 1e-9)
}
/// Il punto più vicino a `q` su una retta per `a` inclinata di un multiplo di `step` gradi.
fn lock_angle(a: Point, q: Point, step: f64) -> Point {
    let d = q - a;
    if d.hypot() < 1e-12 { return q }
    let g = (d.angle().to_degrees() / step).round() * step;
    let (s, c) = g.to_radians().sin_cos();
    // seno e coseno esatti: una linea orizzontale deve essere orizzontale davvero
    let u = Vec2::new(if c.abs() < 1e-12 { 0. } else { c }, if s.abs() < 1e-12 { 0. } else { s });
    a + u * d.dot(u)
}
#[cfg(test)]
mod lock_tests {
    use super::*;
    #[test]
    fn a_tap_is_quick_and_alone() {
        let run = |v: &[(bool, bool, f64)]| { let mut t = Tap::default(); v.iter().filter(|e| t.feed(e.0, e.1, e.2)).count() };
        assert_eq!(run(&[(false, false, 0.), (true, false, 1.), (true, false, 1.1), (false, false, 1.2), (false, false, 1.3)]), 1);
        // tenuto a lungo, usato con un clic, o finito in un'altra finestra
        assert_eq!(run(&[(true, false, 1.), (false, false, 2.)]), 0);
        assert_eq!(run(&[(true, false, 1.), (true, true, 1.1), (false, false, 1.2)]), 0);
        assert_eq!(run(&[(true, false, 1.), (false, true, 1.1)]), 0);
        assert_eq!(run(&[(true, false, 1.), (false, false, 1.1), (true, false, 1.2), (false, false, 1.3)]), 2);
    }
    #[test]
    fn ctrl_and_shift_share_their_zero() {
        let a = Point::new(10., 20.);
        for q in [Point::new(110., 23.), Point::new(-90., 18.), Point::new(12., 90.), Point::new(100., 112.)] {
            assert_eq!(lock_angle(a, q, 15.), lock_angle(a, q, 45.));
        }
    }
    #[test]
    fn steps_of_fifteen_degrees() {
        let a = Point::new(10., 20.);
        let all: Vec<i32> = (0..360).step_by(15).collect();
        for i in 0..3600 {
            let g = i as f64 / 10.;
            let q = lock_angle(a, a + Vec2::from_angle(g.to_radians()) * 100., 15.);
            let r = (q - a).angle().to_degrees().rem_euclid(360.);
            let k = all.iter().map(|g| *g as f64).min_by(|x, y| { let d = |z: f64| { let d = (z - g).rem_euclid(360.); d.min(360. - d) }; d(*x).total_cmp(&d(*y)) }).unwrap();
            let e = (r - k).rem_euclid(360.);
            assert!(e.min(360. - e) < 1e-6 || (i % 75 == 0), "{g}: {r} invece di {k}");
            assert!((q - a).hypot() > 96.);
        }
        assert_eq!(lock_angle(a, Point::new(110., 23.), 15.).y, 20.);
        assert_eq!(lock_angle(a, Point::new(12., -80.), 15.).x, 10.);
        assert_eq!(lock_angle(a, a, 15.), a);
    }
}
