//! Finestra principale: schede, menu, file, scorciatoie e thread di calcolo.
use crate::update::Answer;
use crate::dialogs::{self, modal, NewDoc};
use crate::i18n::{tr, trf};
use crate::color::{self, Proof};
use crate::geom::Op;
use crate::icons::{self, Tool};
use crate::model::*;
use crate::ops::{self, Al};
use crate::scene::{Cache, Ctx, Scene};
use crate::vcs::{Change, Repo};
use crate::{gpu, svg_in, svg_out};
use egui::{Color32, Key, Modifiers};
use kurbo::{Affine, Point, Rect, Vec2};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

pub struct Tab {
    pub uid: u64,
    pub doc: Doc,
    pub repo: Repo,
    pub undo: Vec<Past>,
    pub redo: Vec<Past>,
    /// i passaggi più vecchi sono stati scartati
    pub cut: bool,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub zoom: f64,
    pub pan: Vec2,
    pub fit: bool,
    pub sel: Vec<Id>,
    pub nsel: Vec<(Id, usize)>,
    pub layer: Id,
    /// livelli scelti insieme nel pannello: si legge con `picked_layers`
    pub lsel: Vec<Id>,
    pub scene: Arc<Scene>,
    pub rev: u64,
    sent: (u64, i32),
    pub last: (String, Option<Instant>),
    pub diff: Option<(String, Doc, Vec<(Id, String, Change)>)>,
    /// questa scheda modifica un motivo di un altro documento
    pub pat: Option<(u64, Id)>,
    pub pat_rev: u64,
}
/// Nome della modifica, documento dall'altra parte del passo e, per la Penna, i suoi clic.
pub type Past = (String, Doc, Option<Arc<crate::canvas::PenLog>>);
/// Momento della Cronologia: quante voci sono complete e quanti punti del tracciato che segue.
pub type At = (usize, usize);
pub struct Entry {
    pub label: String,
    /// tracciato a Penna: chi è e quanti punti ha
    pub pen: Option<(Id, usize)>,
}
impl Tab {
    fn new(doc: Doc, repo: Repo, path: Option<PathBuf>) -> Tab {
        let layer = doc.layers.last().map(|l| l.id).unwrap_or(0);
        Tab {
            uid: new_id(), doc, repo, undo: vec![], redo: vec![], cut: false, path, dirty: false, zoom: 1., pan: Vec2::ZERO, fit: true, sel: vec![], nsel: vec![],
            layer, lsel: vec![], scene: Default::default(), rev: 1, sent: (0, 0), last: Default::default(), diff: None, pat: None, pat_rev: 0,
        }
    }
    pub fn title(&self) -> String {
        if let Some(p) = self.pat.and_then(|p| self.doc.pattern(p.1)) { return trf("ui.pattern_tab", &[p.name.clone()]) }
        let n = self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or(tr("ui.untitled").into());
        if self.dirty { format!("{n} *") } else { n }
    }
    pub fn push_undo(&mut self, label: &str, before: Doc) {
        self.undo.push((label.into(), before, None));
        if self.undo.len() > 200 {
            self.undo.remove(0);
            self.cut = true;
        }
        self.redo.clear();
        self.dirty = true;
        self.rev += 1;
    }
    /// Un passaggio indietro o avanti; restituisce il nome della modifica.
    fn step(&mut self, redo: bool) -> Option<String> {
        let (a, b) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let (l, d, pen) = a.pop()?;
        b.push((l.clone(), std::mem::replace(&mut self.doc, d), pen));
        self.rev += 1;
        self.dirty = true;
        self.last = Default::default();
        Some(l)
    }
}
/// quale tinta modifica il pannello Colore
#[derive(Clone, Copy, PartialEq)]
pub enum Slot {
    Fill,
    Stroke,
}
#[derive(Clone, Copy, PartialEq)]
pub enum GMode {
    Kind(GradKind),
    Free,
    Diff,
}
enum Req {
    Build(Doc, f64, Proof, u64, u64),
    Clear,
}
type Built = Arc<Mutex<Option<(u64, u64, Arc<Scene>, f32)>>>;
struct PdfAsk { alone: bool, path: PathBuf, bytes: Vec<u8>, n: usize, from: usize, to: usize }
pub struct Dialog {
    pub title: String,
    pub text: String,
}
pub struct App {
    pub tabs: Vec<Tab>,
    pub cur: usize,
    pub tool: Tool,
    pub fill: Option<Paint>,
    pub stroke: Option<Stroke>,
    pub slot: Slot,
    pub cv: crate::canvas::Canvas,
    pub pn: crate::panels::Panels,
    pub proof: Proof,
    pub outline: bool,
    pub grid: bool,
    pub magnet: crate::canvas::Magnet,
    /// Tab premuto: passa al modo successivo
    cycle: bool,
    pub rulers: bool,
    pub comb: bool,
    pub scale_strokes: bool,
    pub status: (String, Option<Instant>),
    updates: crate::update::Updates,
    pub dialog: Option<Dialog>,
    pub gpu: Arc<Mutex<Option<gpu::Gpu>>>,
    pub build_ms: f32,
    tx: mpsc::Sender<Req>,
    built: Built,
    clip: Option<(String, Vec<Arc<Node>>, Vec<Pattern>)>,
    new_doc: Option<NewDoc>,
    pub page_dlg: Option<crate::page::PageDlg>,
    pub video: Option<crate::video::Live>,
    /// provini degli ultimi video usati: file, data, striscia
    pub strips: Vec<(PathBuf, Option<std::time::SystemTime>, std::sync::Arc<crate::video::Strip>)>,
    pub ed: crate::richtext::Editor,
    pub thumbs: crate::pattern::Thumbs,
    /// pezzo di grafico scelto
    pub chart_part: Option<(Id, crate::chart::Key)>,
    /// zona scelta in una rete a bordi condivisi
    pub face: Option<(Id, usize)>,
    /// mentre lavorano i pannelli: la parte scelta, vista come un oggetto a sé
    proxy: Option<(crate::richtext::Part, Node)>,
    pub export_dlg: Option<crate::export::ExportDlg>,
    closing: Option<usize>,
    quit: bool,
    about: bool,
    keys: bool,
    saved_at: Instant,
    trace: Arc<Mutex<Option<Result<Node, String>>>>,
    /// PDF con più pagine: quali aprire
    pdf_ask: Option<PdfAsk>,
    pdf_jobs: Vec<(PathBuf, std::sync::mpsc::Receiver<Result<(Doc, Vec<String>), String>>, bool)>,
    recover: Vec<PathBuf>,
    recent: Vec<PathBuf>,
    silent: crate::clip::Silent,
    /// appunti chiesti e non ancora arrivati
    clip_ask: Option<std::sync::mpsc::Receiver<crate::clip::Got>>,
}
fn theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut v = egui::Visuals::dark();
    let g = Color32::from_gray;
    v.panel_fill = g(56);
    v.window_fill = g(56);
    v.extreme_bg_color = g(36);
    v.faint_bg_color = g(64);
    v.popup_shadow = egui::Shadow { offset: [0, 3], blur: 10, spread: 0, color: Color32::from_black_alpha(100) };
    v.window_stroke = egui::Stroke::new(1_f32, g(30));
    v.selection.bg_fill = Color32::from_rgb(28, 88, 168);
    v.selection.stroke = egui::Stroke::new(1_f32, Color32::WHITE);
    v.hyperlink_color = Color32::from_rgb(110, 175, 255);
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = egui::Stroke::new(1_f32, g(40));
    w.noninteractive.fg_stroke = egui::Stroke::new(1_f32, g(212));
    for (s, bg, fg) in [(&mut w.inactive, 74u8, 224), (&mut w.hovered, 88, 255), (&mut w.active, 100, 255), (&mut w.open, 70, 240)] {
        s.bg_fill = g(bg.saturating_sub(40).max(34));
        s.weak_bg_fill = g(bg);
        s.fg_stroke = egui::Stroke::new(1_f32, g(fg));
        s.bg_stroke = egui::Stroke::NONE;
        s.corner_radius = egui::CornerRadius::same(3);
    }
    // Ctrl + e Ctrl − ingrandiscono il disegno, non l'interfaccia
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.spacing.item_spacing = egui::vec2(6., 5.);
        s.spacing.button_padding = egui::vec2(7., 2.);
        s.spacing.slider_width = 120.;
        for (k, z) in [(egui::TextStyle::Body, 12.5), (egui::TextStyle::Button, 12.5), (egui::TextStyle::Small, 10.5), (egui::TextStyle::Heading, 16.)] {
            s.text_styles.insert(k, egui::FontId::proportional(z));
        }
    });
}
impl App {
    pub fn new(cc: &eframe::CreationContext, files: Vec<PathBuf>, demo: bool) -> App {
        theme(&cc.egui_ctx);
        crate::pen::attach(cc);
        // se il sistema ha un carattere più leggibile, l'interfaccia lo usa
        let (tx, rx) = mpsc::channel::<Req>();
        let built: Built = Default::default();
        let (out, ctx) = (built.clone(), cc.egui_ctx.clone());
        std::thread::spawn(move || {
            let cache = Cache::default();
            while let Ok(mut r) = rx.recv() {
                // conta solo l'ultima richiesta
                loop {
                    if matches!(r, Req::Clear) {
                        cache.clear();
                    }
                    match rx.try_recv() {
                        Ok(n) => r = n,
                        _ => break,
                    }
                }
                if let Req::Build(doc, zoom, proof, tab, rev) = r {
                    let t = Instant::now();
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Ctx { live: true, ..Ctx::new(&doc, zoom, proof, &cache) }.build()));
                    if let Ok(s) = res {
                        *out.lock().unwrap() = Some((tab, rev, Arc::new(s), t.elapsed().as_secs_f32() * 1000.));
                        ctx.request_repaint();
                    }
                }
            }
        });
        let g = cc.gl.as_ref().map(|gl| gpu::Gpu::new(gl));
        let mut dialog = None;
        let gpu = match g {
            Some(Ok(g)) => Some(g),
            Some(Err(e)) => {
                dialog = Some(Dialog { title: tr("ui.graphics_card").into(), text: trf("ui.gpu_rendering_is_not_available", &[e.to_string()]) });
                None
            }
            None => None,
        };
        let recover = crate::i18n::data_dir().and_then(|d| std::fs::read_dir(d).ok()).map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "svg")).collect()).unwrap_or_default();
        let mut a = App {
            recent: crate::recent::load(), silent: Default::default(), clip_ask: None,
            tabs: vec![], cur: 0, tool: Tool::Select, fill: Some(Paint::Solid(Color::rgb8(58, 134, 255))), stroke: None, slot: Slot::Fill,
            cv: Default::default(), pn: Default::default(), proof: Proof::Off, outline: false, grid: false, magnet: crate::canvas::Magnet::load(), cycle: false, rulers: true, comb: false,
            scale_strokes: true, status: Default::default(), updates: crate::update::Updates::start(&cc.egui_ctx), dialog, gpu: Arc::new(Mutex::new(gpu)), build_ms: 0., tx, built,
            clip: None, new_doc: None, page_dlg: None, video: None, strips: vec![], ed: Default::default(), thumbs: Default::default(), chart_part: None, face: None, proxy: None, export_dlg: None, closing: None, quit: false, about: false, keys: false, saved_at: Instant::now(), trace: Default::default(), pdf_ask: None, pdf_jobs: vec![], recover,
        };
        if demo {
            a.open_tab(Tab::new(crate::demo::doc(), Repo::default(), None));
        }
        files.iter().for_each(|f| a.open(f));
        if a.tabs.is_empty() {
            a.open_tab(Tab::new(NewDoc::default().build(), Repo::default(), None));
        }
        a
    }
    fn open_tab(&mut self, t: Tab) {
        self.deco_finish();
        self.pn.color_mode(t.doc.cmyk);
        self.tabs.push(t);
        self.cur = self.tabs.len() - 1;
        self.cv.reset();
    }
    pub fn tab(&mut self) -> &mut Tab {
        &mut self.tabs[self.cur]
    }
    pub fn t(&self) -> &Tab {
        &self.tabs[self.cur]
    }
    pub fn say(&mut self, s: impl Into<String>) {
        self.status = (s.into(), Some(Instant::now()));
    }
    pub fn error(&mut self, title: &str, text: impl Into<String>) {
        self.dialog = Some(Dialog { title: title.into(), text: text.into() });
    }
    /// Lettere selezionate o pezzo di grafico scelto, se ce n'è uno.
    pub fn part(&self) -> Option<crate::richtext::Part> {
        use crate::richtext::Part;
        let t = self.t();
        if let Some((id, _)) = self.cv.edit_text {
            if self.ed.sel.is_empty() || t.doc.node(id)?.text()?.s.is_empty() { return None }
            return Some(Part::Text(id, self.ed.sel.clone()));
        }
        if let (Some((id, k)), Slot::Fill) = (self.face, self.slot) {
            if t.sel == [id] && matches!(&t.doc.node(id)?.kind, Kind::Net(n) if k < n.faces.len()) { return Some(Part::Face(id, k)) }
        }
        let (id, k) = self.chart_part?;
        (t.sel == [id] && matches!(t.doc.node(id)?.kind, Kind::Chart(_))).then_some(Part::Chart(id, k))
    }
    /// Mentre gira `f`, leggere e cambiare l'oggetto riguarda solo la parte scelta.
    pub fn on_part<R>(&mut self, f: impl FnOnce(&mut App) -> R) -> R {
        if self.proxy.is_some() { return f(self) }
        self.proxy = self.part().and_then(|p| { let v = p.view(self.t().doc.node(p.id())?); Some((p, v)) });
        let r = f(self);
        self.proxy = None;
        r
    }
    pub fn seen(&self, id: Id) -> Option<&Node> {
        self.proxy.as_ref().filter(|p| p.0.id() == id).map(|p| &p.1).or_else(|| self.t().doc.node(id))
    }
    /// Unico punto d'ingresso delle modifiche: annulla, formule, vincoli e layout seguono da qui.
    pub fn change<R>(&mut self, label: &str, f: impl FnOnce(&mut Doc) -> R) -> R {
        if let Some((p, _)) = self.proxy.clone() {
            let id = p.id();
            return self.raw_change(label, |d| {
                let Some(real) = d.node(id).cloned() else { return f(d) };
                let v = p.view(&real);
                d.edit(id, |n| *n = v.clone());
                let r = f(d);
                if let Some(after) = d.node(id).cloned() { d.edit(id, |n| { *n = real; p.store(n, &v, after) }); }
                r
            });
        }
        let texts: Vec<Node> = self.t().sel.iter().filter_map(|i| self.t().doc.node(*i)).filter(|n| n.text().is_some_and(|t| !t.runs.is_empty())).cloned().collect();
        self.raw_change(label, |d| {
            let r = f(d);
            for b in &texts { d.edit(b.id, |n| crate::richtext::follow(n, b)); }
            r
        })
    }
    pub fn raw_change<R>(&mut self, label: &str, f: impl FnOnce(&mut Doc) -> R) -> R {
        let t = &mut self.tabs[self.cur];
        let same = t.last.0 == label && t.last.1.is_some_and(|i| i.elapsed().as_millis() < 700) && !t.undo.is_empty();
        let before = t.doc.clone();
        let r = f(&mut t.doc);
        let sel = t.sel.clone();
        let msg = ops::settle(&mut t.doc, &sel);
        if same {
            t.rev += 1;
            t.redo.clear();
        } else {
            t.push_undo(label, before);
        }
        t.dirty = true;
        t.last = (label.into(), Some(Instant::now()));
        self.clean_sel();
        if let Some(m) = msg.first() {
            self.say(m.clone());
        }
        r
    }
    pub fn edit_sel(&mut self, label: &str, f: impl Fn(&mut Node)) {
        let s = self.t().sel.clone();
        if !s.is_empty() {
            self.change(label, |d| s.iter().for_each(|i| drop(d.edit(*i, &f))));
        }
    }
    pub fn clean_sel(&mut self) {
        let t = self.tab();
        let d = &t.doc;
        t.sel.retain(|i| d.find(*i).is_some());
        t.nsel.retain(|(i, k)| d.node(*i).is_some_and(|n| *k < crate::constraints::points(n).len()));
        if !t.doc.layers.iter().any(|l| l.id == t.layer) {
            t.layer = t.doc.layers.last().map(|l| l.id).unwrap_or(0);
        }
    }
    pub fn undo(&mut self, redo: bool) {
        if !redo && self.deco_undo() { return }
        let rev = self.t().rev;
        // tutti i punti ci sono già: il passo dopo è il tracciato finito
        if redo && self.replay() && self.cv.pen_steps(rev).1 == 0 { self.cv.pen_clear() }
        if self.cv.pen_step(redo, rev) { return }
        if let Some(l) = self.tab().step(redo) {
            self.clean_sel();
            self.say(trf("ui.done_label", &[format!("{}", if redo { tr("ui.redone") } else { tr("ui.undone") }), l.to_string()]));
        }
    }
    /// Il tracciato in corso è uno già finito, riaperto dalla Cronologia e rimasto uguale.
    fn replay(&self) -> bool {
        let t = self.t();
        self.cv.pen_steps(t.rev) != (0, 0) && self.cv.pen_same(t.redo.last().and_then(|r| r.2.as_deref()))
    }
    /// Voci della Cronologia, dalla più vecchia, e il punto in cui si trova il disegno.
    pub fn history(&self) -> (Vec<Entry>, At) {
        let t = self.t();
        let (a, b) = self.cv.pen_steps(t.rev);
        let entry = |u: &Past| Entry { label: u.0.clone(), pen: u.2.as_ref().map(|l| (l.id, l.steps.len() - 1)) };
        let mut v: Vec<Entry> = t.undo.iter().map(entry).collect();
        let at = (v.len(), a);
        // con la Penna in corso le modifiche annullate non si raggiungono: finire il tracciato le sostituisce
        if a + b > 0 && !self.replay() {
            let (id, cont) = self.cv.pen_live();
            v.push(Entry { label: tr(if cont { "ui.continue_path" } else { "ui.pen_path" }).into(), pen: Some((id, a + b)) });
        } else {
            v.extend(t.redo.iter().rev().map(entry));
        }
        (v, at)
    }
    /// Illumina sulla tavola le figure toccate da una voce della Cronologia, o il tracciato fino a un suo punto.
    pub fn light(&mut self, at: Option<At>) {
        self.cv.light = at.and_then(|at| {
            let t = self.t();
            let key = (t.uid, t.rev, at.0);
            if at.1 == 0 {
                if let Some(l) = self.cv.light.take().filter(|l| l.key == key && l.point.is_none()) { return Some(l) }
            }
            self.lit(at, key)
        });
    }
    fn lit(&self, (k, j): At, key: (Id, u64, usize)) -> Option<crate::canvas::Light> {
        let t = self.t();
        let n = t.undo.len();
        let live = self.cv.pen_steps(t.rev);
        let last = |i: usize| t.redo.get((t.redo.len() + n).checked_sub(i + 1)?);
        // la voce `i` porta dal documento `i` al documento `i + 1`
        let i = k.checked_sub((j == 0) as usize)?;
        let own = i == n && live != (0, 0) && !self.replay();
        if j > 0 || own {
            let j = if j > 0 { j } else { live.0 + live.1 };
            let log = if i < n { &t.undo[i].2 } else { last(i).map_or(&None, |r| &r.2) };
            let nodes = if own { self.cv.pen_nodes(j)? } else { &log.as_ref()?.steps.get(j)?.0 };
            let shapes = if nodes.len() > 1 { vec![SubPath { nodes: nodes.clone(), closed: false }.bez()] } else { vec![] };
            return Some(crate::canvas::Light { key: (0, 0, 0), shapes, point: nodes.last().map(|n| n.p) });
        }
        let state = |j: usize| match j.cmp(&n) {
            std::cmp::Ordering::Less => Some(&t.undo[j].1),
            std::cmp::Ordering::Equal => Some(&t.doc),
            _ => last(j - 1).map(|r| &r.1),
        };
        let (a, b) = (state(i)?, state(k)?);
        let shapes = crate::vcs::touched(a, b).into_iter().take(500).filter_map(|i| {
            let d = [&t.doc, b, a].into_iter().find(|d| d.find(i).is_some())?;
            let p = ops::doc_path(d, i).filter(|p| !p.elements().is_empty() && p.elements().len() < 4000);
            p.or_else(|| ops::world_bounds(d, i).filter(|r| r.width() + r.height() > 0.).map(|r| kurbo::Shape::to_path(&r, 0.1)))
        }).collect();
        Some(crate::canvas::Light { key, shapes, point: None })
    }
    /// Porta il disegno a un momento della Cronologia.
    pub fn go_to(&mut self, (k, j): At) {
        while self.deco_undo() {}
        let n = self.t().undo.len();
        let rev = self.t().rev;
        let (a, b) = self.cv.pen_steps(rev);
        let own = a + b > 0 && !self.replay();
        // punti del tracciato in corso; la sua voce intera vale come l'ultimo punto
        let to = if k == n && a + b > 0 { Some(j) } else if own && k == n + 1 && j == 0 { Some(a + b) } else { None };
        if let Some(j) = to {
            while self.cv.pen_steps(rev).0 != j && self.cv.pen_step(self.cv.pen_steps(rev).0 < j, rev) {}
        } else {
            // un tracciato nuovo lasciato a metà diventa una voce, così non si perde
            if own { self.finish_pen(false) }
            self.cv.pen_clear();
            let t = self.tab();
            while t.undo.len() != k && t.step(t.undo.len() < k).is_some() {}
            if j > 0 {
                if let Some(l) = self.t().redo.last().and_then(|r| r.2.clone()) {
                    self.set_tool(Tool::Pen);
                    let rev = self.t().rev;
                    self.cv.pen_load(&l, j, rev);
                }
            }
            self.clean_sel();
        }
        let (v, at) = self.history();
        let l = if at.1 > 0 { v.get(at.0).map(|e| format!("{}, {}", e.label, trf("ui.pen_point_n", &[at.1.to_string()]))) } else { at.0.checked_sub(1).map(|i| v[i].label.clone()) };
        let l = l.unwrap_or(tr(if self.t().cut { "ui.history_oldest" } else { "ui.history_start" }).into());
        self.say(format!("{}: {l}", tr("ui.history")));
    }
    pub fn current_style(&self) -> Style {
        let mut s = vec![];
        s.extend(self.fill.clone().map(AppItem::fill));
        s.extend(self.stroke.clone().map(AppItem::stroke));
        if s.is_empty() {
            s.push(AppItem::stroke(Stroke::new(Color::black(), 1.)));
        }
        s
    }
    pub fn insert(&mut self, label: &str, mut n: Node) {
        // in un documento CMYK gli oggetti nuovi nascono in CMYK
        if self.t().doc.cmyk {
            n.style.iter_mut().for_each(|s| s.paint_mut().colors_mut().into_iter().for_each(color::make_cmyk));
        }
        let l = self.t().layer;
        let id = self.change(label, |d| ops::add(d, l, n));
        self.tab().sel = vec![id];
        self.tab().nsel.clear();
    }

    // ---------- File ----------
    pub fn open(&mut self, p: &Path) {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if crate::video::EXT.contains(&ext.as_str()) {
            if self.tabs.is_empty() { self.open_tab(Tab::new(NewDoc::default().build(), Repo::default(), None)) }
            return self.insert_video(p);
        }
        let bytes = match std::fs::read(p) {
            Ok(b) => b,
            Err(e) => return self.error(tr("ui.open"), trf("ui.cannot_read", &[p.display().to_string(), e.to_string()])),
        };
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "webp" => match svg_in::image_node(bytes) {
                Ok(n) => {
                    if self.tabs.is_empty() {
                        let Kind::Image(i) = &n.kind else { return };
                        self.open_tab(Tab::new(Doc::new(i.w as f64, i.h as f64), Repo::default(), None));
                    }
                    self.insert(tr("ui.import_image"), n);
                }
                Err(e) => self.error(tr("ui.import_image"), e),
            },
            "icc" | "icm" => self.set_icc(p, bytes),
            _ if ext == "pdf" || ext == "ai" || crate::pdf_in::is_pdf(&bytes) => match crate::pdf_in::pages(&bytes) {
                Err(e) => self.error(tr("ui.open"), e),
                Ok(0 | 1) => self.open_pdf(self.tabs.is_empty(), p.into(), bytes, 0..1),
                Ok(n) => self.pdf_ask = Some(PdfAsk { alone: self.tabs.is_empty(), path: p.into(), bytes, n, from: 1, to: n.min(20) }),
            },
            _ => {
                let bytes = svg_in::unzip(bytes);
                let s = svg_in::decode(&bytes);
                let mut note = String::new();
                match svg_out::restore(&s) {
                    Ok(Some(pr)) if !pr.doc.layers.is_empty() && !pr.doc.boards.is_empty() && !pr.repo.branches.is_empty() => {
                        self.open_tab(Tab::new(pr.doc, pr.repo, Some(p.into())));
                        self.recent = crate::recent::add(p);
                        return;
                    }
                    Err(e) => note = e + "\n\n",
                    _ => {}
                }
                match svg_in::import_from(&s, p.parent()) {
                    Ok((d, w)) => {
                        self.open_tab(Tab::new(d, Repo::default(), Some(p.into())));
                        self.recent = crate::recent::add(p);
                        if !w.is_empty() || !note.is_empty() {
                            self.error(tr("ui.opened_with_warnings"), format!("{note}{}", w.join("\n")));
                        }
                    }
                    Err(e) => self.error(tr("ui.open"), e),
                }
            }
        }
    }
    /// Le pagine scelte si leggono in disparte: un file grande non blocca la finestra.
    fn open_pdf(&mut self, alone: bool, p: PathBuf, b: Vec<u8>, which: std::ops::Range<usize>) {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || { let _ = tx.send(crate::pdf_in::import(b, which)); });
        self.say(trf("ui.pdf_opening", &[p.file_name().unwrap_or_default().to_string_lossy().to_string()]));
        self.pdf_jobs.push((p, rx, alone));
    }
    fn pdf_poll(&mut self, ctx: &egui::Context) {
        let mut i = 0;
        while i < self.pdf_jobs.len() {
            let got = match self.pdf_jobs[i].1.try_recv() {
                Ok(r) => r,
                Err(std::sync::mpsc::TryRecvError::Empty) => { i += 1; ctx.request_repaint_after(std::time::Duration::from_millis(30)); continue }
                Err(_) => Err(tr("ui.pdf_unreadable").into()),
            };
            let (p, _, alone) = self.pdf_jobs.remove(i);
            match got {
                Ok((d, w)) => {
                    // all'avvio, in attesa del file, si era aperto un foglio bianco
                    if alone && self.tabs.len() == 1 && self.tabs[0].path.is_none() && self.tabs[0].undo.is_empty() && !self.tabs[0].dirty { self.tabs.clear(); self.cur = 0 }
                    self.open_tab(Tab::new(d, Repo::default(), Some(p.clone())));
                    self.recent = crate::recent::add(&p);
                    self.say("");
                    if !w.is_empty() { self.error(tr("ui.opened_with_warnings"), w.join("\n\n")) }
                }
                Err(e) => self.error(tr("ui.open"), e),
            }
        }
        let Some(a) = &mut self.pdf_ask else { return };
        let mut done = (false, false);
        let shut = modal(ctx, "pdf", tr("ui.pdf_pages"), 330., |ui| {
            ui.add(egui::Label::new(trf("ui.pdf_pages_text", &[a.path.file_name().unwrap_or_default().to_string_lossy().to_string(), a.n.to_string()])).wrap());
            ui.horizontal(|ui| {
                ui.label(tr("ui.pdf_from"));
                dialogs::field(ui, 64., true, egui::DragValue::new(&mut a.from).range(1..=a.n));
                ui.label(tr("ui.pdf_to"));
                dialogs::field(ui, 64., true, egui::DragValue::new(&mut a.to).range(1..=a.n));
            });
            ui.add(egui::Label::new(egui::RichText::new(tr("ui.pdf_pages_note")).weak()).wrap());
            done = dialogs::actions(ui, tr("ui.open"), a.from <= a.to);
        });
        if done.0 {
            let a = self.pdf_ask.take().unwrap();
            self.open_pdf(a.alone, a.path, a.bytes, a.from - 1..a.to);
        } else if done.1 || shut { self.pdf_ask = None }
    }
    fn set_icc(&mut self, p: &Path, b: Vec<u8>) {
        let n = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        match color::load_icc(&n, b) {
            Ok(()) => {
                self.say(trf("ui.icc_profile_active", &[n.to_string()]));
                self.refresh();
            }
            Err(e) => self.error(tr("ui.icc_profile"), e),
        }
    }
    pub fn refresh(&mut self) {
        let _ = self.tx.send(Req::Clear);
        self.tabs.iter_mut().for_each(|t| t.rev += 1);
    }
    pub fn write(&mut self, p: &Path, b: &[u8]) -> bool {
        // scrittura su file temporaneo e rinomina: un errore non rovina l'originale
        let tmp = p.with_extension("vezeria-tmp");
        let r = std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, p));
        if let Err(e) = &r {
            let _ = std::fs::remove_file(&tmp);
            self.error(tr("ui.could_not_save"), format!("{}\n{e}", p.display()));
        }
        r.is_ok()
    }
    fn ask_save(&self, ext: &str, desc: &str) -> Option<PathBuf> {
        let base = self.t().path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or(tr("ui.drawing").into());
        let p = rfd::FileDialog::new().add_filter(desc, &[ext]).set_file_name(format!("{base}.{ext}")).save_file()?;
        Some(if p.extension().is_none() { p.with_extension(ext) } else { p })
    }
    fn save(&mut self, as_new: bool) -> bool {
        self.video_settle();
        self.deco_finish();
        // un motivo si salva insieme al documento che lo usa
        if let Some((uid, _)) = self.t().pat {
            self.sync_pattern();
            let Some(i) = self.tabs.iter().position(|t| t.uid == uid) else { return false };
            let here = std::mem::replace(&mut self.cur, i);
            let r = self.save(as_new);
            self.cur = here;
            return r;
        }
        let p = match (&self.t().path, as_new) {
            (Some(p), false) if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) => p.clone(),
            _ => match self.ask_save("svg", "SVG") {
                Some(p) => p,
                None => return false,
            },
        };
        let s = svg_out::export(&self.t().doc, Some(&self.t().repo), None);
        if !self.write(&p, s.as_bytes()) {
            return false;
        }
        let t = self.tab();
        t.path = Some(p.clone());
        t.dirty = false;
        self.recent = crate::recent::add(&p);
        self.say(trf("ui.saved_to", &[p.display().to_string()]));
        true
    }
    fn autosave(&mut self) {
        if self.saved_at.elapsed().as_secs() < 60 {
            return;
        }
        self.saved_at = Instant::now();
        let Some(dir) = crate::i18n::data_dir() else { return };
        let v: Vec<(usize, Doc, Repo)> = self.tabs.iter().enumerate().filter(|t| t.1.dirty && t.1.pat.is_none()).map(|(i, t)| (i, t.doc.clone(), t.repo.clone())).collect();
        let pid = std::process::id();
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&dir);
            for (i, d, r) in v {
                let _ = std::fs::write(dir.join(format!("recupero-{pid}-{i}.svg")), svg_out::export(&d, Some(&r), None));
            }
        });
    }
    fn clear_autosave(&self) {
        if let Some(r) = crate::i18n::data_dir().and_then(|d| std::fs::read_dir(d).ok()) {
            let pre = format!("recupero-{}-", std::process::id());
            r.filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with(&pre)).for_each(|e| drop(std::fs::remove_file(e.path())));
        }
    }

    // ---------- Appunti ----------
    fn copy(&mut self, ctx: &egui::Context, cut: bool) {
        let ids = ops::tops(&self.t().doc, &self.t().sel);
        if ids.is_empty() {
            return;
        }
        let t = self.t();
        let v: Vec<Arc<Node>> = ids.iter().filter_map(|i| {
            let (n, p) = t.doc.find(*i)?;
            let mut n = (**n).clone();
            n.xf = p * n.xf;
            Some(Arc::new(n))
        }).collect();
        let mut d = Doc::new(10., 10.);
        let l = d.layers[0].id;
        d.edit(l, |n| *n.children_mut().unwrap() = v.clone());
        let r = ops::sel_bounds(&d, &ids).unwrap_or(Rect::new(0., 0., 10., 10.));
        d.patterns = self.t().doc.used_patterns(&v);
        let s = svg_out::export(&d, None, Some(r));
        ctx.copy_text(s.clone());
        self.clip = Some((s, v, d.patterns));
        if cut {
            self.change(tr("ui.cut"), |d| ops::delete(d, &ids));
        }
    }
    /// Un documento dall'elenco dei recenti: se è già aperto si passa alla sua scheda.
    fn open_recent(&mut self, p: &Path) {
        if let Some(i) = self.tabs.iter().position(|t| t.path.as_deref().is_some_and(|q| crate::recent::same(&std::path::absolute(q).unwrap_or(q.into()), p))) {
            self.deco_finish();
            self.cv.reset();
            return self.cur = i;
        }
        if !p.exists() {
            self.recent = crate::recent::forget(Some(p));
            return self.error(tr("ui.open"), trf("ui.recent_missing", &[p.display().to_string()]));
        }
        self.open(p);
    }
    /// Incolla quello che c'è negli appunti del sistema: testo e disegni, immagini, file d'immagine.
    pub fn paste_any(&mut self) {
        if self.clip_ask.is_none() { self.clip_ask = Some(crate::clip::ask()) }
    }
    fn paste_poll(&mut self, ctx: &egui::Context) {
        use crate::clip::Got;
        use std::sync::mpsc::TryRecvError;
        let Some(r) = &self.clip_ask else { return };
        let got = match r.try_recv() {
            Ok(g) => g,
            Err(TryRecvError::Empty) => { ctx.request_repaint_after(std::time::Duration::from_millis(15)); return }
            Err(TryRecvError::Disconnected) => Got::Nothing,
        };
        self.clip_ask = None;
        match got {
            Got::Text(s) => self.paste(&s),
            Got::Image(b) => self.paste_image(b),
            Got::Files(v) => for p in v { match std::fs::read(&p) { Ok(b) => self.paste_image(b), Err(e) => self.error(tr("ui.paste"), trf("ui.cannot_read", &[p.display().to_string(), e.to_string()])) } },
            Got::Closed if self.clip.is_some() => self.paste(""),
            Got::Nothing | Got::Closed => self.say(tr("ui.paste_nothing")),
        }
    }
    /// Al centro della vista, un pixel per unità; se è più grande della pagina si rimpicciolisce fino a starci.
    fn paste_image(&mut self, b: Vec<u8>) {
        let mut n = match svg_in::image_node(b) { Ok(n) => n, Err(e) => return self.error(tr("ui.paste"), e) };
        let Kind::Image(i) = &n.kind else { return };
        let (w, h, mut c) = (i.w as f64, i.h as f64, self.cv.center);
        let v = &self.t().doc.boards;
        let vis = self.cv.vis;
        let on = v.iter().find(|b| b.rect.contains(c)).or_else(|| {
            // la vista è centrata fuori dalla pagina: si va al centro di quella che si vede
            let b = v.iter().find(|b| b.rect.intersect(vis).area() > 0.)?;
            c = b.rect.center();
            Some(b)
        });
        let k = on.or(v.first()).map_or(1., |b| (b.rect.width() / w).min(b.rect.height() / h).min(1.));
        n.xf = Affine::translate((c.x - w * k / 2., c.y - h * k / 2.)) * Affine::scale(k);
        self.insert(tr("ui.paste"), n);
        if k < 1. { self.say(trf("ui.pasted_smaller", &[format!("{:.0}", k * 100.)])) }
    }
    pub fn paste(&mut self, s: &str) {
        let mut pats = vec![];
        let v: Vec<Arc<Node>> = match &self.clip {
            Some((c, v, p)) if c.trim() == s.trim() || s.is_empty() => { pats = p.clone(); v.clone() }
            _ if s.trim_start().starts_with("<svg") || s.trim_start().starts_with("<?xml") => match svg_in::import(s) {
                Ok((d, _)) => { pats = d.patterns.clone(); d.layers }.iter().map(|l| {
                    let mut n = (**l).clone();
                    if let Kind::Group { layer, .. } = &mut n.kind {
                        *layer = false;
                    }
                    Arc::new(n)
                }).collect(),
                Err(e) => return self.error(tr("ui.paste"), e),
            },
            _ if !s.trim().is_empty() => {
                let c = self.cv.center;
                vec![Arc::new(crate::demo::text(s.trim_end(), c.x, c.y, 24., 400, Color::black()))]
            }
            _ => return,
        };
        let l = self.t().layer;
        let ids = self.change(tr("ui.paste"), |d| { d.adopt(&pats); v.iter().map(|n| {
            let mut n = (**n).clone();
            reid(&mut n);
            n.xf = Affine::translate((12., 12.)) * n.xf;
            ops::add(d, l, n)
        }).collect::<Vec<_>>() });
        self.tab().sel = ids;
    }

    // ---------- Comandi ----------
    pub fn boolean(&mut self, op: Op, name: &str) {
        let s = self.t().sel.clone();
        let mut d = self.t().doc.clone();
        match ops::boolean(&mut d, &s, op) {
            Ok(id) => {
                self.change(name, |x| *x = d);
                self.tab().sel = vec![id];
            }
            Err(e) => self.say(e),
        }
    }
    pub fn act(&mut self, label: &str, f: impl FnOnce(&mut Doc, &[Id]) -> Option<Vec<Id>>) {
        let s = self.t().sel.clone();
        if s.is_empty() {
            return self.say(tr("ui.select_an_object_first"));
        }
        if let Some(v) = self.change(label, |d| f(d, &s)) {
            self.tab().sel = v;
        }
    }
    /// Mette gli oggetti scelti sulla griglia prospettica, o li riporta piatti.
    pub fn persp_toggle(&mut self) {
        let s = self.t().sel.clone();
        if s.is_empty() { return self.say(tr("ui.select_an_object_first")) }
        let mut d = self.t().doc.clone();
        if !crate::persp::toggle(&mut d, &s) { return self.say(tr("ui.persp_cannot")) }
        d.persp.on = true;
        self.change(tr("ui.perspective"), |o| *o = d);
    }
    /// Converte e passa al modo Tracciato: i nodi che compaiono mostrano che ha funzionato.
    pub fn convert_to_path(&mut self) {
        let s = self.t().sel.clone();
        if s.is_empty() { return self.say(tr("ui.select_an_object_first")) }
        let mut d = self.t().doc.clone();
        let v = ops::to_paths(&mut d, &s);
        if v.is_empty() { return self.say(tr("ui.nothing_to_convert")) }
        // era già un tracciato: niente voce inutile nella cronologia
        if d != self.t().doc { self.raw_change(tr("ui.convert_to_path"), |o| *o = d) }
        let nodes: usize = v.iter().filter_map(|i| self.t().doc.node(*i)).map(|n| if let Kind::Path(s) = &n.kind { s.iter().map(|s| s.nodes.len()).sum() } else { 0 }).sum();
        self.cv.edit_text = None;
        self.chart_part = None;
        self.pn.item = None;
        let t = self.tab();
        t.sel = v;
        t.nsel.clear();
        self.set_mode(Tool::Node);
        self.say(trf("ui.converted_nodes", &[nodes.to_string()]));
    }
    /// Divide la selezione in tracciati separati; se non c'è nulla da dividere lo dice.
    fn split(&mut self) {
        let s = self.t().sel.clone();
        if s.is_empty() { return self.say(tr("ui.select_an_object_first")) }
        let mut d = self.t().doc.clone();
        match ops::break_apart(&mut d, &s) {
            Ok(v) => {
                self.raw_change(tr("ui.break_apart"), |o| *o = d);
                self.say(trf("ui.split_into", &[v.len().to_string()]));
                self.tab().sel = v;
            }
            Err(e) => self.say(e),
        }
    }
    pub fn board_at_sel(&self) -> Option<Rect> {
        let t = self.t();
        let c = ops::sel_bounds(&t.doc, &t.sel).map(|r| r.center());
        t.doc.boards.iter().find(|b| c.is_some_and(|c| b.rect.contains(c))).or(t.doc.boards.first()).map(|b| b.rect)
    }
    pub fn do_align(&mut self, a: Al, board: bool, optical: bool) {
        let r = if board || self.t().sel.len() < 2 { self.board_at_sel() } else { None };
        self.act(tr("ui.align"), |d, s| {
            ops::align(d, s, a, r, optical);
            None
        });
    }
    pub fn make_blend(&mut self, a: Id, b: Id) {
        let group = [a, b].iter().any(|i| self.t().doc.node(*i).is_some_and(|n| n.children().is_some()));
        let id = self.change(tr("ui.blend"), |d| ops::blend(d, a, b, 6));
        match id {
            Some(i) => self.tab().sel = vec![i],
            None => {
                self.undo(false);
                self.say(tr(if group { "ui.morph_group" } else { "ui.a_blend_needs_two_different_shapes" }));
            }
        }
    }
    pub fn start_trace(&mut self) {
        let img = self.t().sel.first().and_then(|i| match &self.t().doc.node(*i)?.kind {
            Kind::Image(d) => Some((d.clone(), self.t().doc.world(*i))),
            _ => None,
        });
        let Some((d, xf)) = img else { return self.say(tr("ui.select_an_image_to_trace")) };
        let out = self.trace.clone();
        self.say(tr("ui.tracing"));
        std::thread::spawn(move || {
            let r = ops::trace(&d, 6, 4).map(|mut n| {
                n.xf = xf * n.xf;
                n
            });
            *out.lock().unwrap() = Some(r);
        });
    }
    pub fn network(&mut self) {
        let s = self.t().sel.clone();
        let mut d = self.t().doc.clone();
        match ops::network(&mut d, &s) {
            Ok(id) => {
                self.change(tr("ui.shared_edge_network"), |x| *x = d);
                self.tab().sel = vec![id];
                self.tool = Tool::Node;
                self.say(tr("ui.network_created_drag_its_nodes_and"));
            }
            Err(e) => self.say(e),
        }
    }
    fn menus(&mut self, ui: &mut egui::Ui) {
        fn it(ui: &mut egui::Ui, s: &str, k: &str) -> bool {
            let r = ui.add(egui::Button::new(s).shortcut_text(crate::i18n::keys(k))).clicked();
            if r {
                ui.close_menu();
            }
            r
        }
        egui::menu::bar(ui, |ui| {
            ui.menu_button(tr("ui.file"), |ui| {
                ui.set_min_width(260.);
                if it(ui, tr("ui.new"), "Ctrl+N") { self.new_doc = Some(NewDoc::last()) }
                if it(ui, tr("ui.open_ellipsis"), "Ctrl+O") { self.open_dialog() }
                if !self.recent.is_empty() {
                    ui.menu_button(tr("ui.open_recent"), |ui| {
                        ui.set_min_width(220.);
                        let v = self.recent.clone();
                        for (p, n) in v.iter().zip(crate::recent::names(&v)) {
                            if ui.add(egui::Button::new(n).wrap_mode(egui::TextWrapMode::Extend)).on_hover_text(p.display().to_string()).clicked() { ui.close_menu(); self.open_recent(p) }
                        }
                        ui.separator();
                        if it(ui, tr("ui.recent_clear"), "") { self.recent = crate::recent::forget(None) }
                    });
                }
                if it(ui, tr("ui.open_the_demo"), "") { self.open_tab(Tab::new(crate::demo::doc(), Repo::default(), None)) }
                if !self.recover.is_empty() {
                    ui.menu_button(tr("ui.recover_from_autosave"), |ui| {
                        for p in self.recover.clone() {
                            if it(ui, &p.file_name().unwrap_or_default().to_string_lossy(), "") {
                                self.open(&p);
                                self.tab().path = None;
                                self.tab().dirty = true;
                            }
                        }
                    });
                }
                ui.separator();
                if it(ui, tr("ui.save"), "Ctrl+S") { self.save(false); }
                if it(ui, tr("ui.save_as"), "Ctrl+Shift+S") { self.save(true); }
                if it(ui, tr("ui.close"), "Ctrl+W") { self.close_tab(self.cur) }
                ui.separator();
                if it(ui, tr("ui.place_an_image_or_svg"), "") { self.place() }
                ui.separator();
                if it(ui, tr("ui.export_as"), "Ctrl+Shift+E") { self.open_export() }
                ui.separator();
                if it(ui, tr("ui.quit"), "Ctrl+Q") { ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close) }
            });
            ui.menu_button(tr("ui.edit"), |ui| {
                ui.set_min_width(310.);
                let (u, r) = (self.t().undo.last().map(|u| u.0.clone()), self.t().redo.last().map(|u| u.0.clone()));
                let (rev, pen) = (self.t().rev, tr("ui.pen_point").into());
                let u = if self.cv.pen_can(false, rev) { Some(pen) } else { u };
                let r = if self.cv.pen_can(true, rev) { Some(tr("ui.pen_point").into()) } else { r };
                if ui.add_enabled_ui(u.is_some(), |ui| it(ui, &trf("ui.undo_action", &[u.unwrap_or_default().to_string()]), "Ctrl+Z")).inner { self.undo(false) }
                if ui.add_enabled_ui(r.is_some(), |ui| it(ui, &trf("ui.redo_action", &[r.unwrap_or_default().to_string()]), "Ctrl+Shift+Z")).inner { self.undo(true) }
                ui.separator();
                let c = ui.ctx().clone();
                if it(ui, tr("ui.cut"), "Ctrl+X") { self.copy(&c, true) }
                if it(ui, tr("ui.copy"), "Ctrl+C") { self.copy(&c, false) }
                if it(ui, tr("ui.paste"), "Ctrl+V") { self.paste_any() }
                if it(ui, tr("ui.duplicate"), "Ctrl+D") { self.act(tr("ui.duplicate"), |d, s| Some(ops::duplicate(d, s, Vec2::new(12., 12.)))) }
                if it(ui, tr("ui.create_linked_clone"), "Alt+D") { self.clone_sel() }
                if it(ui, tr("ui.delete"), "Del") { self.delete() }
                ui.separator();
                if it(ui, tr("ui.select_all"), "Ctrl+A") { self.select_all() }
                if it(ui, tr("ui.deselect"), "Esc") { self.tab().sel.clear() }
                if it(ui, tr("ui.select_same_fill"), "") { self.select_same() }
                if it(ui, tr("ui.select_by_color"), "Y") { self.set_tool(Tool::SameColor) }
                ui.separator();
                self.page_menu(ui, it);
            });
            ui.menu_button(tr("ui.object"), |ui| {
                ui.set_min_width(290.);
                if it(ui, tr("ui.group"), "Ctrl+G") { self.act(tr("ui.group"), |d, s| ops::group(d, s, false).map(|i| vec![i])) }
                if it(ui, tr("ui.ungroup"), "Ctrl+Shift+G") { self.act(tr("ui.ungroup"), |d, s| Some(ops::ungroup(d, s))) }
                if it(ui, tr("ui.clip_with_topmost_shape"), "Ctrl+7") { self.act(tr("ui.clipping_mask"), |d, s| ops::group(d, s, true).map(|i| vec![i])) }
                if it(ui, tr("ui.release_direct_crop"), "") { self.edit_sel(tr("ui.release_crop"), |n| n.crop = None) }
                ui.separator();
                for (n, k, h) in [(tr("ui.bring_to_front"), "Ctrl+Shift+]", 3), (tr("ui.bring_forward"), "Ctrl+]", 2), (tr("ui.send_backward"), "Ctrl+[", 1), (tr("ui.send_to_back"), "Ctrl+Shift+[", 0)] {
                    if it(ui, n, k) { self.order(h, false) }
                }
                ui.separator();
                if it(ui, tr("ui.flip_horizontally"), "") { self.flip(true) }
                if it(ui, tr("ui.flip_vertically"), "") { self.flip(false) }
                if it(ui, tr("ui.rotate_90"), "") { self.rotate(90.) }
                ui.separator();
                if it(ui, tr("ui.auto_layout_row"), "") { self.autolayout(false) }
                if it(ui, tr("ui.auto_layout_column"), "") { self.autolayout(true) }
                if it(ui, tr("ui.shared_edge_network"), "") { self.network() }
                if it(ui, tr("ui.new_procedural_graph"), "") { self.new_graph() }
                ui.menu_button(tr("ui.chart_insert"), |ui| for (k, n) in crate::chart::ChartKind::ALL { if it(ui, tr(n), "") { self.new_chart(k); ui.close_menu() } });
                if it(ui, tr("ui.pattern_from_selection"), "") { self.pattern_from_selection() }
                if it(ui, tr("ui.text_flip"), "") { self.act(tr("ui.text_direction"), |d, s| ops::flip_text(d, s).ok()) }
                if it(ui, tr("ui.text_on_selected_path"), "") { self.text_on_path() }
                if it(ui, tr("ui.persp_toggle"), "") { self.persp_toggle() }
                ui.separator();
                if it(ui, tr("ui.trace_image"), "") { self.start_trace() }
                if it(ui, tr("ui.unlock_and_show_all"), "") {
                    self.change(tr("ui.unlock_all"), |d| for (n, _) in d.walk() { d.edit(n.id, |n| (n.locked, n.visible) = (false, true)); });
                }
            });
            ui.menu_button(tr("ui.path"), |ui| {
                ui.set_min_width(250.);
                for (n, k, o) in [(tr("ui.union"), "Ctrl++", Op::Union), (tr("ui.difference"), "Ctrl+-", Op::Difference), (tr("ui.intersection"), "", Op::Intersect), (tr("ui.exclusion"), "", Op::Xor)] {
                    if it(ui, n, k) { self.boolean(o, n) }
                }
                ui.separator();
                if it(ui, tr("ui.convert_to_path"), "Ctrl+Shift+C") { self.convert_to_path() }
                if it(ui, tr("ui.expand_appearance_strokes_and_effects"), "") { self.act(tr("ui.expand"), |d, s| Some(ops::expand(d, s))) }
                if it(ui, if self.joined() { tr("ui.unlink") } else { tr("ui.join_ends") }, "Ctrl+J") { self.join() }
                if it(ui, tr("ui.fuse_nodes"), "Ctrl+Shift+J") { self.fuse() }
                if it(ui, tr("ui.combine"), "Ctrl+K") { self.act(tr("ui.combine"), |d, s| ops::combine(d, s).map(|i| vec![i])) }
                if it(ui, tr("ui.break_apart_subpaths"), "Ctrl+Shift+K") { self.split() }
                ui.separator();
                if it(ui, tr("ui.simplify"), "Ctrl+L") { self.simplify() }
                if it(ui, tr("ui.smooth_out"), "") { self.paths(tr("ui.smooth_out"), |s| s.iter_mut().for_each(|s| crate::geom::auto_smooth(s, None))) }
                if it(ui, tr("ui.g2_curvature_continuity"), "") { self.paths(tr("ui.g2_continuity"), |s| s.iter_mut().for_each(crate::geom::make_g2)) }
                if it(ui, tr("ui.reverse_direction"), "") { self.paths(tr("ui.reverse"), |s| s.iter_mut().for_each(|s| { s.nodes.reverse(); s.nodes.iter_mut().for_each(|n| std::mem::swap(&mut n.hin, &mut n.hout)); })) }
            });
            ui.menu_button(tr("ui.effect"), |ui| {
                ui.set_min_width(200.);
                for e in crate::panels::effects_menu() {
                    if it(ui, e.name(), "") { self.add_effect(e) }
                }
                ui.separator();
                if it(ui, tr("ui.3d_extrusion"), "") { self.edit_sel(tr("ui.3d_extrusion"), |n| n.extrude = Some(Extrude { depth: 40., rx: 22., ry: -30., rz: 0., persp: 800. })) }
                if it(ui, tr("ui.2_5d_fold_with_back_side"), "") { self.edit_sel(tr("ui.fold"), |n| n.fold = Some(Fold { pos: 0.7, angle: -45., back: Color::rgb8(240, 232, 215), shade: 0.35 })) }
                ui.separator();
                if it(ui, tr("ui.blur"), "") { self.edit_sel(tr("ui.blur"), |n| n.blur = 4.) }
                if it(ui, tr("ui.shadow_drop"), "") { self.edit_sel(tr("ui.shadow_drop"), |n| n.shadow = Some(Shadow::drop())) }
                if it(ui, tr("ui.shadow_soft"), "") { self.edit_sel(tr("ui.shadow_soft"), |n| n.shadow = Some(Shadow::soft())) }
            });
            ui.menu_button(tr("ui.view"), |ui| {
                ui.set_min_width(250.);
                if it(ui, tr("ui.fit_to_window"), "Ctrl+0") { self.tab().fit = true }
                if it(ui, tr("ui.actual_size"), "Ctrl+1") { self.tab().zoom = 1. }
                ui.separator();
                ui.checkbox(&mut self.rulers, tr("ui.rulers"));
                ui.checkbox(&mut self.grid, tr("ui.grid"));
                if ui.checkbox(&mut self.magnet.on, tr("ui.snapping")).changed() { self.magnet.save() }
                ui.checkbox(&mut self.outline, tr("ui.outline_mode"));
                ui.checkbox(&mut self.comb, tr("ui.curvature_comb"));
                let mut p = self.t().doc.persp.on;
                if ui.checkbox(&mut p, tr("ui.perspective_grid")).changed() { self.tab().doc.persp.on = p }
                if it(ui, tr("ui.delete_all_guides"), "") { self.change(tr("ui.delete_guides"), |d| d.guides.clear()) }
                ui.separator();
                let old = self.proof.clone();
                ui.weak(tr("ui.print_preview"));
                ui.radio_value(&mut self.proof, Proof::Off, tr("ui.print_preview_off"));
                ui.radio_value(&mut self.proof, Proof::Cmyk, tr("ui.cmyk_proof_with_overprint"));
                for (i, n) in [tr("ui.cyan"), tr("ui.magenta"), tr("ui.yellow"), tr("ui.black")].iter().enumerate() {
                    ui.radio_value(&mut self.proof, Proof::Plate(i), trf("ui.plate", &[n.to_string()]));
                }
                for n in spots(&self.t().doc) {
                    ui.radio_value(&mut self.proof, Proof::SpotPlate(n.clone()), trf("ui.plate", &[n.to_string()]));
                }
                if old != self.proof { self.refresh() }
                ui.separator();
                if it(ui, tr("ui.load_cmyk_icc_profile"), "") {
                    if let Some(p) = rfd::FileDialog::new().add_filter(tr("ui.icc_profile"), &["icc", "icm"]).pick_file() { self.open(&p) }
                }
                if let Some((n, _)) = color::icc_info() {
                    if it(ui, &trf("ui.remove_profile", &[n.to_string()]), "") { color::clear_icc(); self.refresh() }
                }
            });
            ui.menu_button(tr("ui.window"), |ui| self.pn.window_menu(ui));
            ui.menu_button(tr("ui.language"), |ui| {
                let cur = crate::i18n::current();
                for (c, n) in crate::i18n::available() {
                    if ui.radio(c == cur, n).clicked() {
                        crate::i18n::choose(&c);
                        self.say(tr("ui.language_changed"));
                        ui.close_menu();
                    }
                }
            });
            ui.menu_button(tr("ui.help"), |ui| {
                if it(ui, tr("ui.keyboard_shortcuts"), "F1") { self.keys = true }
                ui.separator();
                if ui.add_enabled(!self.updates.busy, egui::Button::new(tr("ui.update_check"))).clicked() {
                    self.say(tr("ui.update_checking"));
                    self.updates.check(ui.ctx(), true);
                    ui.close_menu();
                }
                let mut auto = crate::update::automatic();
                if ui.checkbox(&mut auto, tr("ui.update_auto")).on_hover_text(tr("ui.update_auto_hint")).changed() { crate::update::set_automatic(auto) }
                ui.separator();
                if it(ui, tr("ui.website"), "") { ui.ctx().open_url(egui::OpenUrl::new_tab(crate::update::home())) }
                if it(ui, tr("ui.about_vezeria"), "") { self.about = true }
            });
            use crate::update::Job;
            let job = self.updates.job.clone();
            let shown = match &job { Job::Ready(v) => Some(v.clone()), _ => self.updates.newer.clone() };
            if let Some(v) = shown {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let blue = |s: String| egui::Button::new(egui::RichText::new(s).color(Color32::WHITE)).fill(Color32::from_rgb(29, 98, 200));
                    match job {
                        Job::Ready(_) => if ui.add(blue(trf("ui.install_restart", &[v]))).on_hover_text(tr("ui.install_restart_hint")).clicked() {
                            crate::install::restart_with(Some(self.tabs.iter().filter_map(|t| t.path.clone()).collect()));
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        },
                        Job::Running => {
                            ui.label(trf("ui.install_running", &[v, self.updates.percent().to_string()]));
                            ui.spinner();
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                        }
                        Job::None => {
                            if ui.small_button("×").on_hover_text(tr("ui.update_skip")).clicked() { self.updates.skip() }
                            let site = |ui: &egui::Ui| ui.ctx().open_url(egui::OpenUrl::new_tab(crate::update::site()));
                            if crate::install::possible() {
                                egui::menu::menu_custom_button(ui, blue(trf("ui.update_available", &[v])), |ui| {
                                    if ui.button(tr("ui.install_now")).on_hover_text(tr("ui.install_now_hint")).clicked() { self.updates.install(ui.ctx()); ui.close_menu() }
                                    if ui.button(tr("ui.install_site")).clicked() { site(ui); ui.close_menu() }
                                });
                            } else if ui.add(blue(trf("ui.update_available", &[v]))).on_hover_text(tr("ui.update_open")).clicked() { site(ui) }
                        }
                    }
                });
            }
        });
    }
    fn open_dialog(&mut self) {
        if let Some(v) = rfd::FileDialog::new().add_filter(tr("ui.drawings_and_images"), &["svg", "svgz", "pdf", "ai", "png", "jpg", "jpeg", "webp"]).pick_files() {
            v.iter().for_each(|p| self.open(p));
        }
    }
    fn place(&mut self) {
        let Some(p) = rfd::FileDialog::new().add_filter(tr("ui.svg_and_images"), &[&["svg", "pdf", "ai", "png", "jpg", "jpeg", "webp"][..], &crate::video::EXT].concat()).pick_file() else { return };
        let is = |k: &str| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(k));
        let pdf = is("pdf") || is("ai");
        if is("svg") || pdf {
            // di un PDF si inserisce la prima pagina
            match std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| if pdf { crate::pdf_in::import(b, 0..1) } else { svg_in::import_from(&svg_in::decode(&b), p.parent()) }) {
                Ok((d, _)) => {
                    let n = Node::group(&p.file_stem().unwrap_or_default().to_string_lossy(), d.layers.iter().flat_map(|l| {
                        l.children().unwrap().iter().map(|c| { let mut c = (**c).clone(); c.xf = l.xf * c.xf; reid(&mut c); Arc::new(c) }).collect::<Vec<_>>()
                    }).collect(), false);
                    self.insert(tr("ui.import_svg"), n);
                    self.tab().doc.adopt(&d.patterns);
                }
                Err(e) => self.error(tr("ui.import"), e),
            }
        } else {
            self.open(&p)
        }
    }
    fn delete(&mut self) {
        if self.tool == Tool::Node && !self.t().nsel.is_empty() {
            return self.delete_nodes();
        }
        // zona di rete scelta: sparisce coi bordi che erano solo suoi, il resto della rete rimane
        if let (Tool::Node, Some(crate::richtext::Part::Face(id, k))) = (self.tool, self.part()) {
            self.raw_change(tr("ui.net_delete_region"), |d| {
                let mut empty = false;
                d.edit(id, |n| {
                    let bare = !n.style.iter().any(|s| s.visible && matches!(s.look, Look::Stroke(_)));
                    if let Kind::Net(n) = &mut n.kind { n.drop_face(k, bare); empty = n.edges.is_empty() }
                });
                if empty { d.remove(id); }
            });
            self.face = None;
            self.clean_sel();
            return;
        }
        if !self.delete_layers(false) { self.act(tr("ui.delete"), |d, s| { ops::delete(d, s); Some(vec![]) }) }
    }
    pub fn select_all(&mut self) {
        let t = self.tab();
        t.sel = t.doc.layers.iter().filter(|l| l.visible && !l.locked).flat_map(|l| l.children().unwrap().iter().filter(|n| n.visible && !n.locked).map(|n| n.id)).collect();
    }
    fn select_same(&mut self) {
        let t = self.tab();
        let f = |n: &Node| n.style.iter().find(|s| matches!(s.look, Look::Fill { .. })).map(|s| s.paint().clone());
        let Some(p) = t.sel.first().and_then(|i| t.doc.node(*i)).and_then(f) else { return };
        t.sel = t.doc.walk_editable().iter().filter(|(n, _)| f(n).as_ref() == Some(&p)).map(|n| n.0.id).collect();
    }
    fn clone_sel(&mut self) {
        let s = ops::tops(&self.t().doc, &self.t().sel);
        let ids = self.change(tr("ui.create_clone"), |d| s.iter().filter_map(|i| {
            let pw = d.parent_world(*i);
            let mut n = Node::new(tr("ui.clone"), Kind::Clone(*i), vec![]);
            n.xf = pw.inverse() * Affine::translate((20., 20.)) * pw;
            let k = n.id;
            d.siblings(*i, |v, j| v.insert(j + 1, n.into()));
            Some(k)
        }).collect::<Vec<_>>());
        self.tab().sel = ids;
    }
    fn flip(&mut self, h: bool) {
        if let Some(c) = ops::sel_bounds(&self.t().doc, &self.t().sel).map(|r| r.center().to_vec2()) {
            let m = if h { Affine::scale_non_uniform(-1., 1.) } else { Affine::scale_non_uniform(1., -1.) };
            self.act(tr("ui.flip"), |d, s| { ops::transform(d, s, Affine::translate(c) * m * Affine::translate(-c)); None });
        }
    }
    fn rotate(&mut self, a: f64) {
        if let Some(c) = ops::sel_bounds(&self.t().doc, &self.t().sel).map(|r| r.center()) {
            self.act(tr("ui.rotate"), |d, s| { ops::transform(d, s, Affine::rotate_about(a.to_radians(), c)); None });
        }
    }
    fn autolayout(&mut self, vertical: bool) {
        self.act(tr("ui.auto_layout"), |d, s| {
            let one = (s.len() == 1 && d.node(s[0]).is_some_and(|n| n.children().is_some())).then(|| s[0]);
            let id = one.or_else(|| ops::group(d, s, false))?;
            d.edit(id, |n| if let Kind::Group { layout, layer: false, .. } = &mut n.kind {
                *layout = Some(AutoLayout { vertical, gap: 12., pad: 16., align: 1 });
            });
            Some(vec![id])
        })
    }
    fn new_graph(&mut self) {
        let c = self.cv.center;
        let mut n = Node::new(tr("ui.graph"), Kind::Graph(crate::nodes::Graph::empty()), vec![AppItem::fill(self.fill.clone().unwrap_or(Paint::Solid(Color::black())))]);
        n.xf = Affine::translate(c.to_vec2());
        self.insert(tr("ui.new_graph"), n);
        self.pn.graph_home();
        self.pn.bottom = Some(crate::panels::Bottom::Graph);
    }
    /// Nuovo grafico al centro della vista. Usa le celle già scritte nel foglio, altrimenti ne prepara alcune di esempio.
    fn new_chart(&mut self, k: crate::chart::ChartKind) {
        let mut sh = self.t().doc.sheet.clone();
        let used: Vec<(usize, usize)> = sh.cells.iter().filter(|c| !c.1.trim().is_empty()).filter_map(|c| crate::sheet::parse_cell(c.0)).collect();
        // il primo blocco di celle, se comincia da A1; un altro grafico può poi indicare celle diverse
        let taken = self.t().doc.walk().iter().any(|(n, _)| matches!(n.kind, Kind::Chart(_)));
        let block = |used: &[(usize, usize)]| {
            let r = (0..).take_while(|r| used.iter().any(|u| u.1 == *r)).count();
            let c = (0..26).take_while(|c| used.iter().any(|u| u.0 == *c && u.1 < r)).count();
            (r > 1 && c > 0).then(|| format!("A1:{}", crate::sheet::cell_name(c - 1, r - 1)))
        };
        let range = block(&used).filter(|_| !taken).unwrap_or_else(|| crate::chart::sample(&mut sh));
        let mut c = crate::chart::Chart::new(k, range);
        c.values = k == crate::chart::ChartKind::Pie;
        let r = self.t().doc.boards[self.page()].rect;
        let z = (r.width() * 0.6 / c.w).min(r.height() * 0.6 / c.h).min(1.5);
        (c.w, c.h, c.title.size) = (c.w * z, c.h * z, c.title.size * z);
        let at = self.cv.center;
        (c.x, c.y) = (at.x - c.w / 2., at.y - c.h / 2.);
        let ink = if self.t().doc.cmyk { Color::cmyk(0., 0., 0., 1.) } else { Color::rgb8(30, 34, 42) };
        self.raw_change(tr("ui.chart_insert"), |d| d.sheet = sh);
        self.insert(tr("ui.chart_insert"), Node::new(tr("ui.chart"), Kind::Chart(c), vec![AppItem::fill(Paint::Solid(ink))]));
        self.set_tool(Tool::Select);
        (self.chart_part, self.pn.bottom) = (None, Some(crate::panels::Bottom::Sheet));
    }
    pub fn open_pattern_tab(&mut self, d: Doc, of: (u64, Id)) {
        let mut t = Tab::new(d, Repo::default(), None);
        t.pat = Some(of);
        self.open_tab(t);
    }
    fn simplify(&mut self) {
        self.paths(tr("ui.simplify"), |s| { let b = subs_to_bez(s); let r = path_bbox(&b); *s = bez_to_subs(&crate::geom::simplify(&b, r.width().max(r.height()) * 0.004)); })
    }
    fn text_on_path(&mut self) {
        let Some(id) = self.t().sel.iter().copied().find(|i| self.t().doc.node(*i).is_some_and(|n| n.base_path().is_some())) else { return self.say(tr("ui.select_a_path")) };
        let mut n = crate::demo::text(tr("ui.text_along_the_path"), 0., 0., 24., 400, Color::black());
        if let Kind::Text(t) = &mut n.kind {
            t.on_path = Some(id);
        }
        let k = n.id;
        self.insert(tr("ui.text_on_path"), n);
        self.cv.edit_text = Some((k, true));
    }
    pub fn add_effect(&mut self, e: Effect) {
        let t = self.t();
        let q: Vec<(Id, Rect)> = t.sel.iter().filter_map(|i| Some((*i, crate::scene::local_bounds(&t.doc, t.doc.node(*i)?)))).collect();
        self.change(e.name(), |d| for (i, r) in q {
            let mut e = e.clone();
            if let Effect::Perspective(p) = &mut e {
                let k = r.height() * 0.18;
                *p = [Point::new(r.x0, r.y0), Point::new(r.x1, r.y0 + k), Point::new(r.x1, r.y1 - k), Point::new(r.x0, r.y1)];
            }
            d.edit(i, |n| if n.children().is_none() { n.effects.push(e) });
        });
    }
    fn paths(&mut self, label: &str, f: impl Fn(&mut Vec<SubPath>)) {
        self.act(label, |d, s| {
            ops::to_path(d, s);
            s.iter().for_each(|i| drop(d.edit(*i, |n| if let Kind::Path(p) = &mut n.kind { f(p) })));
            None
        })
    }
    fn close_tab(&mut self, i: usize) {
        if self.tabs[i].dirty {
            self.closing = Some(i);
            return;
        }
        self.deco_finish();
        let gone = self.tabs.remove(i);
        // chiuso il documento, si chiudono i motivi che gli appartengono; chiuso un motivo, si torna al documento
        self.tabs.retain(|t| t.pat.is_none_or(|p| p.0 != gone.uid));
        if let Some(k) = gone.pat.and_then(|p| self.tabs.iter().position(|t| t.uid == p.0)) { self.cur = k } else if i < self.cur { self.cur -= 1 }
        if self.tabs.is_empty() {
            self.open_tab(Tab::new(NewDoc::default().build(), Repo::default(), None));
        }
        self.cur = self.cur.min(self.tabs.len() - 1);
        self.cv.reset();
    }
    fn shortcuts(&mut self, ctx: &egui::Context) {
        let ev = ctx.input(|i| i.events.clone());
        let silent = self.silent.feed(&ev);
        // salvare deve funzionare anche mentre si scrive in un campo
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S)) { self.save(true); }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) { self.save(false); }
        if ctx.wants_keyboard_input() {
            return;
        }
        if silent { self.paste_any() }
        for e in ev {
            match e {
                // egui trasforma in «copia» anche Ctrl+Maiusc+C, e il tasto C non arriva mai
                egui::Event::Copy if ctx.input(|i| i.modifiers.command && i.modifiers.shift) => self.convert_to_path(),
                egui::Event::Copy => self.copy(ctx, false),
                egui::Event::Cut => self.copy(ctx, true),
                egui::Event::Paste(s) => self.paste(&s),
                egui::Event::Text(t) if ctx.input(|i| !i.modifiers.command && !i.modifiers.alt) => {
                    let u = t.to_uppercase();
                    if t == "%" { self.magnet.on = !self.magnet.on; self.magnet.save() }
                    if u == "Q" { self.cv.lasso = !self.cv.lasso; if !matches!(self.tool, Tool::Select | Tool::Node) { self.set_tool(Tool::Select) } }
                    if t == "[" || t == "]" {
                        continue;
                    }
                    if let Some(k) = icons::TOOLS.iter().find(|k| k.key == u) {
                        self.set_tool(k.t);
                    } else if u == "D" {
                        (self.fill, self.stroke) = (Some(Paint::Solid(Color::white())), Some(Stroke::new(Color::black(), 1.)));
                    }
                }
                _ => {}
            }
        }
        let cs = Modifiers::COMMAND | Modifiers::SHIFT;
        let c = Modifiers::COMMAND;
        let k = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if k(cs, Key::Z) || k(c, Key::Y) { self.undo(true) }
        if k(c, Key::Z) { self.undo(false) }
        if k(c, Key::O) { self.open_dialog() }
        if k(c | Modifiers::ALT, Key::P) { self.open_page_size() }
        if k(cs, Key::R) { self.fit_page(true) }
        if k(c, Key::N) { self.new_doc = Some(NewDoc::last()) }
        if k(c, Key::W) { self.close_tab(self.cur) }
        if k(c, Key::Q) { ctx.send_viewport_cmd(egui::ViewportCommand::Close) }
        if k(cs, Key::E) { self.open_export() }
        if k(c, Key::D) { self.act(tr("ui.duplicate"), |d, s| Some(ops::duplicate(d, s, Vec2::new(12., 12.)))) }
        if k(Modifiers::ALT, Key::D) { self.clone_sel() }
        if k(c, Key::A) && !self.graph_all() { self.select_all() }
        if k(cs, Key::G) { self.act(tr("ui.ungroup"), |d, s| Some(ops::ungroup(d, s))) }
        if k(c, Key::G) { self.act(tr("ui.group"), |d, s| ops::group(d, s, false).map(|i| vec![i])) }
        if k(c, Key::Num7) { self.act(tr("ui.clipping_mask"), |d, s| ops::group(d, s, true).map(|i| vec![i])) }
        if k(cs, Key::J) { self.fuse() }
        if k(c, Key::J) { self.join() }
        if k(cs, Key::K) { self.split() }
        if k(c, Key::K) { self.act(tr("ui.combine"), |d, s| ops::combine(d, s).map(|i| vec![i])) }
        // con più oggetti scelti sono operazioni di forma, come in Inkscape; altrimenti ingrandiscono la vista
        let many = self.t().sel.len() > 1;
        if k(c, Key::Plus) || k(c, Key::Equals) { if many { self.boolean(Op::Union, tr("ui.union")) } else { self.zoom_to(self.t().zoom * 1.25) } }
        if k(c, Key::Minus) { if many { self.boolean(Op::Difference, tr("ui.difference")) } else { self.zoom_to(self.t().zoom / 1.25) } }
        for (m, q, h) in [(cs, Key::CloseBracket, 3), (c, Key::CloseBracket, 2), (cs, Key::OpenBracket, 0), (c, Key::OpenBracket, 1)] {
            if k(m, q) { self.order(h, false) }
        }
        if k(c, Key::L) { self.simplify() }
        if k(c, Key::Num0) { self.tab().fit = true }
        if k(c, Key::Num1) { self.tab().zoom = 1. }
        if k(Modifiers::NONE, Key::F1) { self.keys = true }
        if k(Modifiers::NONE, Key::Delete) || k(Modifiers::NONE, Key::Backspace) {
            // con la Penna a metà tracciato si toglie l'ultimo punto, non l'oggetto selezionato
            if self.cv.pen_can(false, 0) { self.undo(false) } else if !self.graph_delete() { self.delete() }
        }
        for (q, v) in [(Key::ArrowLeft, (-1., 0.)), (Key::ArrowRight, (1., 0.)), (Key::ArrowUp, (0., -1.)), (Key::ArrowDown, (0., 1.))] {
            for (m, s) in [(Modifiers::SHIFT, 10.), (Modifiers::NONE, 1.)] {
                if k(m, q) && !self.t().sel.is_empty() {
                    self.act(tr("ui.move"), |d, sel| { ops::transform(d, sel, Affine::translate(Vec2::from(v) * s)); None })
                }
            }
        }
    }
    pub fn set_tool(&mut self, t: Tool) {
        self.cv.page_crop = false;
        self.finish_pen(false);
        self.deco_finish();
        self.cv.reset();
        self.face = None;
        // il secchiello usa il colore del pannello: con una rete scelta il pannello cambierebbe la rete
        if t == Tool::Bucket && !self.t().sel.is_empty() && self.t().sel.iter().all(|i| matches!(self.t().doc.node(*i).map(|n| &n.kind), Some(Kind::Net(_)))) { self.tab().sel.clear() }
        if t == Tool::Decorate {
            // premuto di nuovo, ricomincia da capo invece di decorare le decorazioni appena fatte
            if self.tool == t { self.tab().sel.clear() }
            self.deco_start();
        }
        self.tool = t;
        if t == Tool::Persp {
            self.tab().doc.persp.on = true;
        }
        if t == Tool::Gradient {
            // la barra parte dal tipo di riempimento che l'oggetto ha già
            let m = self.t().sel.first().and_then(|i| self.t().doc.node(*i)).and_then(|n| Some(match n.style[self.item_of(n)?].paint() {
                Paint::Grad { kind, .. } => GMode::Kind(*kind),
                Paint::Freeform(_) => GMode::Free,
                Paint::Diffusion(_) => GMode::Diff,
                _ => return None,
            }));
            if let Some(m) = m { self.cv.gmode = m }
        }
    }
    pub fn modal_open(&self) -> bool {
        self.dialog.is_some() || self.new_doc.is_some() || self.page_dlg.is_some() || self.export_dlg.is_some() || self.closing.is_some() || self.about || self.keys
    }
    fn windows(&mut self, ctx: &egui::Context) {
        self.page_window(ctx);
        self.export_window(ctx);
        if let Some(mut d) = self.new_doc.take() {
            match d.show(ctx) {
                (true, _) => {
                    d.remember();
                    self.open_tab(Tab::new(d.build(), Repo::default(), None));
                }
                (_, true) => {}
                _ => self.new_doc = Some(d),
            }
        }
        if let Some(i) = self.closing {
            let mut r = 0;
            let x = modal(ctx, "chiudi", tr("ui.unsaved_changes"), 420., |ui| {
                ui.label(trf("ui.save_before_closing", &[self.tabs[i].title().trim_end_matches(" *").to_string()]));
                ui.add_space(12.);
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 28.), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if dialogs::primary(ui, tr("ui.save"), true).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) { r = 1 }
                    if dialogs::secondary(ui, tr("ui.dont_save")).clicked() { r = 2 }
                    if dialogs::secondary(ui, tr("ui.cancel")).clicked() { r = 3 }
                });
            });
            if x { r = 3 }
            match r {
                1 => { self.cur = i; if self.save(false) { self.closing = None; self.close_tab(i) } else if self.dialog.is_none() { self.closing = None; self.quit = false; crate::install::restart_with(None) } }
                2 => { self.closing = None; self.tabs[i].dirty = false; self.close_tab(i) }
                3 => { self.closing = None; self.quit = false; crate::install::restart_with(None) }
                _ => {}
            }
            if self.quit && self.closing.is_none() {
                match self.tabs.iter().position(|t| t.dirty) {
                    Some(i) => self.closing = Some(i),
                    None => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                }
            }
        }
        if self.about {
            let x = modal(ctx, "info", "Vezeria", 380., |ui| {
                ui.label(trf("ui.version_n", &[env!("CARGO_PKG_VERSION").to_string()]));
                ui.label(tr("ui.free_svg_editor_written_in_rust_mit"));
                ui.hyperlink_to(tr("ui.website_address"), crate::update::home());
                if let Some(g) = self.gpu.lock().unwrap().as_ref() { ui.label(trf("ui.rendering", &[g.info.to_string()])); }
            });
            if x { self.about = false }
        }
        if self.keys {
            let x = modal(ctx, "tasti", tr("ui.shortcuts"), 400., |ui| drop(egui::ScrollArea::vertical().max_height(480.).show(ui, |ui| {
                egui::Grid::new("tasti").striped(true).spacing([24., 6.]).show(ui, |ui| {
                    for t in icons::TOOLS.iter().filter(|t| !t.key.is_empty()) { ui.monospace(t.key); ui.label(tr(t.name)); ui.end_row(); }
                    for (k, n) in [(tr("key.space"), tr("ui.pan_the_view")), (tr("ui.ctrl_wheel"), tr("ui.zoom")), ("Ctrl++  Ctrl+-", tr("ui.zoom")), ("Ctrl+0", tr("ui.fit_to_window")), ("Ctrl+G", tr("ui.group")), ("Ctrl+7", tr("ui.clipping_mask")), ("Ctrl+J", tr("ui.join_ends")), ("Ctrl+Shift+J", tr("ui.fuse_nodes")), ("Ctrl+Shift+E", tr("ui.export_as_title")), ("Ctrl+Alt+P", tr("ui.page_resize_title")), ("Ctrl+Shift+R", tr("ui.page_to_selection")), ("Alt+D", tr("ui.linked_clone")), (tr("ui.arrow_keys"), tr("ui.move_by_1_shift_10")), (tr("ui.ctrl_while_dragging"), tr("ui.suspends_snapping")), (tr("ui.shift_while_drawing"), tr("ui.locks_angles")), ("D", tr("ui.default_colors")), ("Tab", tr("ui.next_mode")), ("Q", tr("ui.toggle_lasso")), ("%", tr("ui.toggle_snap"))] { ui.monospace(crate::i18n::keys(k)); ui.label(n); ui.end_row(); }
                });
            })));
            if x { self.keys = false }
        }
        // gli errori stanno sopra a tutto il resto
        if let Some(d) = &self.dialog {
            let mut ok = false;
            let x = modal(ctx, "avviso", &d.title, 460., |ui| {
                egui::ScrollArea::vertical().max_height(300.).show(ui, |ui| ui.label(&d.text));
                ui.add_space(12.);
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 28.), egui::Layout::right_to_left(egui::Align::Center), |ui| ok = dialogs::primary(ui, tr("ui.got_it"), true).clicked() || ui.input(|i| i.key_pressed(Key::Enter)));
            });
            if ok || x { self.dialog = None }
        }
    }
}
pub fn spots(d: &Doc) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    let mut f = |c: &Color| if let Space::Spot(n, ..) = &c.space { if !v.contains(n) { v.push(n.clone()) } };
    d.clone().paints_mut(&mut |p| p.colors_mut().iter().for_each(|c| f(c)));
    v
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_ok() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.quit = true;
            self.closing = self.tabs.iter().position(|t| t.dirty);
        }
        self.paste_poll(ctx);
        self.pdf_poll(ctx);
        for f in ctx.input(|i| i.raw.dropped_files.clone()) {
            if let Some(p) = f.path {
                self.open(&p);
            }
        }
        if let Some(r) = { let x = self.trace.lock().unwrap().take(); x } {
            match r {
                Ok(n) => { self.insert(tr("ui.trace"), n); self.say(tr("ui.tracing_complete")) }
                Err(e) => self.error(tr("ui.trace"), e),
            }
        }
        match self.updates.poll() {
            Some(Answer::Newer(v)) => self.say(trf("ui.update_available", &[v])),
            Some(Answer::Latest) => self.say(tr("ui.update_none")),
            Some(Answer::Failed) => self.say(tr("ui.update_failed")),
            None => {}
        }
        match self.updates.installed() {
            Some(Ok(v)) => self.say(trf("ui.install_done", &[v])),
            Some(Err(e)) => self.error(tr("ui.install_failed"), tr(e)),
            None => {}
        }
        color::set_doc_mode(self.t().doc.cmyk);
        if std::mem::take(&mut self.cycle) { self.next_mode() }
        if !self.modal_open() {
            self.shortcuts(ctx);
        }
        self.autosave();
        let bar = egui::Frame::new().fill(Color32::from_gray(50)).inner_margin(egui::Margin::symmetric(8, 3));
        egui::TopBottomPanel::top("menu").frame(bar).show(ctx, |ui| self.menus(ui));
        egui::TopBottomPanel::top("opzioni").exact_height(34.).frame(bar.fill(Color32::from_gray(60))).show(ctx, |ui| ui.horizontal_centered(|ui| self.options(ui)));
        egui::TopBottomPanel::bottom("stato").frame(bar).show(ctx, |ui| self.status_bar(ui));
        egui::SidePanel::left("strumenti").exact_width(74.).resizable(false).frame(egui::Frame::new().fill(Color32::from_gray(56)).inner_margin(5)).show(ctx, |ui| self.toolbar(ui));
        self.panels(ctx);
        egui::TopBottomPanel::top("schede").exact_height(27.).frame(egui::Frame::new().fill(Color32::from_gray(42))).show(ctx, |ui| {
            let mut close = None;
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 1.;
                for i in 0..self.tabs.len() {
                    let on = i == self.cur;
                    let r = egui::Frame::new().fill(Color32::from_gray(if on { 66 } else { 48 })).inner_margin(egui::Margin::symmetric(9, 4)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 7.;
                        let c = Color32::from_gray(if on { 240 } else { 170 });
                        let r = ui.add(egui::Label::new(egui::RichText::new(format!("{}  {:.0}% · {}", self.tabs[i].title(), self.tabs[i].zoom * 100., if self.tabs[i].doc.cmyk { "CMYK" } else { "RGB" })).color(c)).sense(egui::Sense::click()).selectable(false));
                        if r.clicked() && !on { self.deco_finish(); self.cur = i; self.cv.reset() }
                        if ui.add(egui::Label::new(egui::RichText::new("×").color(c)).sense(egui::Sense::click()).selectable(false)).clicked() { close = Some(i) }
                    });
                    let _ = r;
                }
            });
            if let Some(i) = close { self.close_tab(i) }
        });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::from_gray(38))).show(ctx, |ui| self.canvas(ui));
        self.context_menu(ctx);
        self.windows(ctx);
        // invio al thread di calcolo solo se qualcosa è cambiato
        let id = self.t().uid;
        if let Some((t, _, s, ms)) = self.built.lock().unwrap().take() {
            if t == id {
                self.build_ms = ms;
                self.tabs[self.cur].scene = s;
                ctx.request_repaint();
            }
        }
        self.sync_pattern();
        let z = self.t().zoom * ctx.pixels_per_point() as f64;
        let b = z.log2().ceil() as i32;
        let (doc, rev) = (self.cv.preview.clone().unwrap_or_else(|| self.t().doc.clone()), self.t().rev);
        if self.t().sent != (rev, b) {
            let _ = self.tx.send(Req::Build(doc, 2f64.powi(b), self.proof.clone(), id, rev));
            self.tab().sent = (rev, b);
        }
        if self.status.1.is_some_and(|t| t.elapsed().as_secs() < 6) {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
    }
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // fuori dai campi di testo Tab cambia modo, invece di spostare il fuoco fra i pulsanti
        if ctx.wants_keyboard_input() || self.modal_open() { return }
        raw.events.retain(|e| match e {
            egui::Event::Key { key: Key::Tab, pressed, modifiers, .. } if modifiers.is_none() => {
                self.cycle |= *pressed;
                false
            }
            _ => true,
        });
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.clear_autosave();
    }
}
impl App {
    fn quit_ok(&self) -> bool {
        self.tabs.iter().all(|t| !t.dirty)
    }
}
#[cfg(test)]
mod history_tests {
    use super::*;
    #[test]
    fn steps_walk_through_every_state() {
        let mut t = Tab::new(Doc::new(100., 100.), Repo::default(), None);
        let name = |t: &Tab| t.doc.layers[0].name.clone();
        for i in 1..=5 {
            let before = t.doc.clone();
            std::sync::Arc::make_mut(&mut t.doc.layers[0]).name = format!("s{i}");
            t.push_undo(&format!("m{i}"), before);
        }
        for i in (1..5).rev() {
            assert_eq!(t.step(false), Some(format!("m{}", i + 1)));
            assert_eq!(name(&t), format!("s{i}"));
        }
        for i in 2..=5 {
            assert_eq!(t.step(true), Some(format!("m{i}")));
            assert_eq!(name(&t), format!("s{i}"));
        }
        assert!(t.step(true).is_none() && !t.cut);
        for _ in 0..200 { let b = t.doc.clone(); t.push_undo("x", b) }
        assert!(t.cut && t.undo.len() == 200);
    }
}
