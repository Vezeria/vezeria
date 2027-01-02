//! Pannelli laterali e inferiori.
#[path = "palette.rs"]
mod palette;
use crate::i18n::{tr, trf};
use crate::app::*;
use crate::color;
use crate::constraints::{self, CKind, Constraint, PRef};
use crate::icons::{self, Tool};
use crate::model::*;
use crate::nodes::{self, GNode, GOp};
use crate::ops::{self, Al};
use crate::sheet::{self, Bind, Prop};
use crate::vcs::{self, Change};
use egui::{pos2, vec2, Align2, Color32, FontId, RichText, Sense, Stroke as Line, StrokeKind, Ui};
use kurbo::{Affine, Point, Rect, Vec2};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub enum Bottom {
    Graph,
    Sheet,
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Hsv,
    Rgb,
    Cmyk,
    Spot,
}
pub struct Panels {
    pub bottom: Option<Bottom>,
    /// voce dell'aspetto scelta; None = quella in cima
    pub item: Option<usize>,
    /// punto di colore scelto dentro un gradiente
    pub stop: usize,
    pub width_base: Option<Doc>,
    mode: Mode,
    pub tab1: u8,
    tab2: u8,
    tab3: u8,
    /// ultima posizione mostrata nella Cronologia, per seguirla quando cambia
    hist: (Id, At),
    /// tracciati a Penna con i punti in vista
    open: std::collections::HashSet<Id>,
    right: bool,
    spot: String,
    rename: Option<(Id, String)>,
    /// righe dell'elenco che si stanno trascinando
    drag: Vec<Id>,
    base: crate::rows::Base,
    /// riga dei livelli sotto il mouse, e ciò che accende sulla tela
    pub over: Option<Id>,
    pub glow: crate::thumbs::Glow,
    thumbs: crate::thumbs::Thumbs,
    closed: std::collections::HashSet<Id>,
    msg: String,
    branch: String,
    conflicts: Vec<String>,
    dist: f64,
    font: String,
    cell: Option<String>,
    /// cella che riceve il fuoco al fotogramma successivo
    next: Option<(usize, usize)>,
    prop: Prop,
    expr: String,
    gpan: egui::Vec2,
    wire: Option<(Id, bool)>,
    /// nodi scelti nel grafo
    gsel: std::collections::HashSet<Id>,
    /// selezione rettangolare in corso: da dove parte e cosa era già scelto
    gmark: Option<(egui::Vec2, std::collections::HashSet<Id>)>,
    /// l'ultimo clic è stato nel pannello dei nodi: Canc riguarda i nodi, non l'oggetto
    gkey: bool,
    /// ingrandimento del grafo e punto in cui aggiungere un nodo
    gz: f32,
    gspot: egui::Vec2,
    optical: bool,
    to_board: bool,
}
impl Default for Panels {
    fn default() -> Self {
        Panels {
            bottom: None, item: None, stop: 0, width_base: None, mode: Mode::Hsv, tab1: 0, tab2: 0, tab3: 0, hist: Default::default(), open: Default::default(), right: true, spot: tr("ui.spot_name_sample").into(),
            rename: None, drag: vec![], base: None, over: None, glow: Default::default(), thumbs: Default::default(), closed: Default::default(), msg: String::new(), branch: String::new(), conflicts: vec![], dist: 50.,
            font: String::new(), cell: None, next: None, prop: Prop::W, expr: String::new(), gpan: egui::Vec2::ZERO, wire: None, gsel: Default::default(), gmark: None, gkey: false, gz: 1., gspot: egui::Vec2::ZERO, optical: false, to_board: false,
        }
    }
}
impl Panels {
    pub fn color_mode(&mut self, cmyk: bool) {
        self.mode = if cmyk { Mode::Cmyk } else { Mode::Hsv };
    }
    /// Riporta il pannello dei nodi alla vista di partenza.
    pub fn graph_home(&mut self) {
        (self.gpan, self.gz) = (egui::Vec2::ZERO, 1.);
        self.gsel.clear();
    }
    pub fn window_menu(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.right, tr("ui.side_panels"));
        let mut g = self.bottom == Some(Bottom::Graph);
        let mut s = self.bottom == Some(Bottom::Sheet);
        if ui.checkbox(&mut g, tr("ui.procedural_nodes")).changed() { self.bottom = g.then_some(Bottom::Graph) }
        if ui.checkbox(&mut s, tr("ui.spreadsheet")).changed() { self.bottom = s.then_some(Bottom::Sheet) }
        ui.separator();
        for (n, a, b) in [(tr("ui.color"), 1, 0), (tr("ui.swatches"), 1, 1), (tr("ui.patterns"), 1, 2), (tr("ui.gradient"), 1, 3), (tr("ui.properties"), 2, 0), (tr("ui.appearance"), 2, 1), (tr("ui.effects"), 2, 2), (tr("ui.constraints"), 2, 3), (tr("ui.layers"), 3, 0), (tr("ui.history"), 3, 1), (tr("ui.versions"), 3, 2), (tr("ui.artboards"), 3, 3)] {
            if ui.button(n).clicked() {
                self.right = true;
                match a { 1 => self.tab1 = b, 2 => self.tab2 = b, _ => self.tab3 = b }
                ui.close_menu();
            }
        }
    }
}
pub fn effects_menu() -> Vec<Effect> {
    vec![
        Effect::Offset(6.), Effect::RoundCorners(12.), Effect::Roughen { size: 2., detail: 6., seed: 1 }, Effect::ZigZag { size: 4., period: 16., smooth: false },
        Effect::Twist(40.), Effect::Arc(90.), Effect::Wave { size: 8., period: 60. }, Effect::Mirror { vertical: false, gap: 0. },
        Effect::RepeatGrid { cols: 4, rows: 3, gx: 10., gy: 10., sx: 0., sy: 0., brick: Brick::No }, Effect::RepeatRadial { n: 8, radius: 80. }, Effect::Perspective([Point::ZERO; 4]),
    ]
}
fn c32(c: &Color) -> Color32 {
    let r = color::to_rgba(c);
    Color32::from_rgba_unmultiplied(color::b8(r[0]), color::b8(r[1]), color::b8(r[2]), color::b8(r[3]))
}
/// Pulsante colore compatto con selettore a comparsa.
pub fn swatch(ui: &mut Ui, c: &mut Color) -> bool {
    let mut k = c32(c);
    let r = ui.color_edit_button_srgba(&mut k);
    if r.changed() {
        let [a, b, d, e] = k.to_srgba_unmultiplied();
        *c = color::native(Color { a: e as f32 / 255., ..Color::rgb8(a, b, d) });
    }
    r.changed()
}
fn num(ui: &mut Ui, v: &mut f64, speed: f64) -> bool {
    ui.add(egui::DragValue::new(v).speed(speed).max_decimals(2)).changed()
}
/// Schede con icona. Se il pannello è stretto si legge solo il nome di quella aperta; gli altri sono nel suggerimento.
fn icon_tabs(ui: &mut Ui, cur: &mut u8, names: &[(&str, &str)]) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 25.), Sense::hover());
    ui.painter().rect_filled(r, 0., Color32::from_gray(44));
    let text: Vec<_> = names.iter().map(|n| ui.painter().layout_no_wrap(n.1.to_string(), FontId::proportional(12.), Color32::PLACEHOLDER)).collect();
    let wide = text.iter().map(|g| g.size().x + 31.).sum::<f32>() + names.len() as f32 <= r.width();
    let mut x = r.min.x;
    for (i, ((icon, name), g)) in names.iter().zip(text).enumerate() {
        let on = *cur == i as u8;
        let named = wide || on;
        let w = if named { g.size().x + 31. } else { 40. };
        let b = egui::Rect::from_min_size(pos2(x, r.min.y), vec2(w, 25.));
        let resp = ui.interact(b, ui.id().with(("tab", *name)), Sense::click());
        if on { ui.painter().rect_filled(b, 0., Color32::from_gray(56)); }
        let c = Color32::from_gray(if on || resp.hovered() { 240 } else { 165 });
        let at = if named { b.min.x + 14. } else { b.center().x };
        icons::draw(ui.painter(), egui::Rect::from_center_size(pos2(at, b.center().y), vec2(15., 15.)), icon, c);
        if named { ui.painter().galley(pos2(b.min.x + 25., b.center().y - g.size().y / 2.), g, c); }
        if (if named { resp } else { resp.on_hover_text(*name) }).clicked() { *cur = i as u8 }
        x += w + 1.;
    }
    ui.add_space(3.);
}
fn tabs(ui: &mut Ui, cur: &mut u8, names: &[&str]) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 25.), Sense::hover());
    ui.painter().rect_filled(r, 0., Color32::from_gray(44));
    let mut x = r.min.x;
    for (i, n) in names.iter().enumerate() {
        let on = *cur == i as u8;
        let g = ui.painter().layout_no_wrap(n.to_string(), FontId::proportional(12.), Color32::from_gray(if on { 240 } else { 165 }));
        let b = egui::Rect::from_min_size(pos2(x, r.min.y), vec2(g.size().x + 16., 25.));
        let resp = ui.interact(b, ui.id().with(("tab", *n)), Sense::click());
        if on { ui.painter().rect_filled(b, 0., Color32::from_gray(56)); }
        ui.painter().galley(pos2(x + 8., r.center().y - g.size().y / 2.), g, Color32::WHITE);
        if resp.clicked() { *cur = i as u8 }
        x += b.width() + 1.;
    }
    ui.add_space(3.);
}
/// Contenuto di una sezione della colonna. La barra di scorrimento ha il suo spazio a destra: non copre mai colori e pulsanti.
fn column(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    let side = |left, right, y| egui::Margin { left, right, top: y, bottom: y };
    egui::Frame::new().inner_margin(side(9, 2, 4)).show(ui, |ui| egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| egui::Frame::new().inner_margin(side(0, 12, 0)).show(ui, add)));
}
fn when(t: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    match now.saturating_sub(t) {
        s if s < 60 => tr("ui.just_now").into(),
        s if s < 3600 => trf("ui.min_ago", &[format!("{}", s / 60)]),
        s if s < 86400 => trf("ui.h_ago", &[format!("{}", s / 3600)]),
        s => trf("ui.days_ago", &[format!("{}", s / 86400)]),
    }
}
impl App {
    pub fn panels(&mut self, ctx: &egui::Context) {
        if !self.pn.right || self.pn.tab3 != 1 { self.cv.light = None }
        if let Some(b) = self.pn.bottom {
            egui::TopBottomPanel::bottom("sotto").resizable(true).default_height(230.).height_range(140. ..=600.).show(ctx, |ui| match b {
                Bottom::Graph => self.graph_panel(ui),
                Bottom::Sheet => self.sheet_panel(ui),
            });
        }
        self.pn.over = None;
        if !self.pn.right { return }
        let f = egui::Frame::new().fill(Color32::from_gray(56));
        egui::SidePanel::right("pannelli").resizable(true).default_width(316.).width_range(270. ..=460.).frame(f).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            let h = ui.available_height();
            egui::TopBottomPanel::top("p1").resizable(true).default_height(236.).height_range(215. ..=(h - 270.).clamp(240., 510.)).frame(f).show_inside(ui, |ui| {
                tabs(ui, &mut self.pn.tab1, &[tr("ui.color"), tr("ui.swatches"), tr("ui.patterns"), tr("ui.gradient")]);
                let picker_height = (ui.available_height() - 106.).clamp(80., 320.);
                column(ui, "s1", |ui| self.on_part(|a| match a.pn.tab1 {
                    0 => a.color_panel(ui, picker_height),
                    1 => a.swatches(ui),
                    2 => a.pattern_swatches(ui),
                    _ => a.gradient_panel(ui),
                }));
            });
            egui::TopBottomPanel::bottom("p3").resizable(true).default_height(h * 0.34).height_range(120. ..=(h - 420.).max(121.)).frame(f).show_inside(ui, |ui| {
                icon_tabs(ui, &mut self.pn.tab3, &[(icons::LAYERS, tr("ui.layers")), (icons::WATCH, tr("ui.history")), (icons::CARD, tr("ui.versions")), (icons::PAGE_PLUS, tr("ui.artboards"))]);
                self.pn.over = None;
                match self.pn.tab3 {
                    0 => self.layers(ui),
                    k => column(ui, "s3", |ui| match k { 1 => self.history_panel(ui), 2 => self.versions(ui), _ => self.boards(ui) }),
                }
            });
            egui::CentralPanel::default().frame(f).show_inside(ui, |ui| {
                icon_tabs(ui, &mut self.pn.tab2, &[(icons::SLIDERS, tr("ui.properties")), (icons::LOOK, tr("ui.appearance")), (icons::SPARKLE, tr("ui.effects")), (icons::LINK, tr("ui.constraints"))]);
                column(ui, "s2", |ui| match self.pn.tab2 {
                    0 => self.on_part(|a| a.props(ui)),
                    1 => self.on_part(|a| a.appearance(ui)),
                    2 => self.effects(ui),
                    _ => self.constraint_panel(ui),
                });
            });
        });
    }
    /// Ingombro locale dell'oggetto, o solo delle lettere o del pezzo di grafico scelti.
    fn part_bounds(&self, id: Id) -> kurbo::Rect {
        use crate::richtext::Part;
        let d = &self.t().doc;
        let n = d.node(id).unwrap();
        let all = crate::scene::local_bounds(d, n);
        match (self.part(), &n.kind) {
            (Some(Part::Text(i, r)), _) if i == id => crate::scene::text_layout(d, n).and_then(|(l, m)| l.cells.iter().filter(|c| r.contains(&c.at)).map(|c| (m * c.m).transform_rect_bbox(kurbo::Rect::new(0., -c.up, c.adv, c.down))).reduce(|a, b| a.union(b))),
            (Some(Part::Face(i, k)), Kind::Net(net)) if i == id => net.faces.get(k).map(|f| path_bbox(&net.face_path(f))),
            (Some(Part::Chart(i, k)), Kind::Chart(c)) if i == id => Some(path_bbox(&c.part_path(k))),
            _ => None,
        }.filter(|r| r.area() > 0.).unwrap_or(all)
    }
    fn first(&self) -> Option<&Node> {
        self.t().sel.first().and_then(|i| self.seen(*i))
    }
    fn cur_color(&mut self) -> Color {
        let stop = self.pn.stop;
        let p = match self.first().filter(|_| !self.only_images()) {
            Some(n) => self.item_of(n).map(|i| n.style[i].paint().clone()),
            None => if self.slot == Slot::Fill { self.fill.clone() } else { self.stroke.as_ref().map(|s| s.paint.clone()) },
        };
        let mut p = p.unwrap_or(Paint::Solid(Color::black()));
        let shown = self.t().doc.sign(&p);
        let mut v = p.colors_mut();
        let i = stop.min(v.len().saturating_sub(1));
        let c = v.get_mut(i).map(|c| (**c).clone()).unwrap_or_else(|| shown);
        // senza selezione si mostra il colore come nascerà in questo documento
        if self.t().sel.is_empty() || self.only_images() { color::native(c) } else { c }
    }
    // ---------- Colore ----------
    fn color_panel(&mut self, ui: &mut Ui, height: f32) {
        let mut c = self.cur_color();
        let old = c.clone();
        let state = egui::Id::new("color_picker_session");
        let target = egui::Id::new((self.t().uid, &self.t().sel, self.slot == Slot::Fill, self.pn.item, self.pn.stop));
        let mut picker: Picker = ui.data(|d| d.get_temp(state)).unwrap_or_default();
        picker.sync(target, &c);
        ui.horizontal(|ui| {
            for (m, n) in [(Mode::Hsv, "HSB"), (Mode::Rgb, "RGB"), (Mode::Cmyk, "CMYK"), (Mode::Spot, tr("ui.spot_color"))] { ui.selectable_value(&mut self.pn.mode, m, n); }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                if icons::button(ui, icons::icon(icons::info(Tool::SameColor)), 22., self.tool == Tool::SameColor, tr("ui.select_by_color")).clicked() { self.set_tool(Tool::SameColor) }
                if icons::button(ui, icons::icon(icons::info(Tool::Picker)), 22., self.cv.dropper, tr("ui.dropper_hint")).clicked() { self.cv.dropper = !self.cv.dropper }
            });
        });
        let slider = |ui: &mut Ui, n: &str, v: &mut f32, k: f32, suf: &str| {
            ui.horizontal(|ui| {
                ui.add_sized([14., 16.], egui::Label::new(n));
                ui.spacing_mut().slider_width = ui.available_width() - 62.;
                // valore già arrotondato: altrimenti il cursore segnalerebbe una modifica mai fatta
                let mut x = (*v * k).round();
                if ui.add(egui::Slider::new(&mut x, 0. ..=k).suffix(suf).max_decimals(0)).changed() { *v = x / k; true } else { false }
            }).inner
        };
        let a = c.a;
        match self.pn.mode {
            Mode::Hsv => {
                hsb_area(ui, &mut picker, &mut c, height, true);
            }
            Mode::Rgb => {
                let r = color::to_rgba(&c);
                let id = ui.id().with("rgb");
                let mut v = match ui.data(|d| d.get_temp::<([f32; 3], Color)>(id)) { Some((v, s)) if s == c => v, _ => [r[0], r[1], r[2]] };
                let mut ch = false;
                for (i, n) in ["R", "G", "B"].iter().enumerate() { ch |= slider(ui, n, &mut v[i], 255., "") }
                if ch { c = color::native(Color { space: Space::Rgb(v), a }); ui.data_mut(|d| d.insert_temp(id, (v, c.clone()))) }
            }
            Mode::Cmyk => {
                let mut v = color::to_cmyk(&c);
                let mut ch = false;
                for (i, n) in ["C", "M", "Y", "K"].iter().enumerate() { ch |= slider(ui, n, &mut v[i], 100., "%") }
                if ch { c = Color { space: Space::Cmyk(v), a } }
                let tac: f32 = v.iter().sum::<f32>() * 100.;
                if tac > 300. { ui.colored_label(Color32::from_rgb(255, 170, 70), trf("ui.coverage_too_much_ink_for_many_papers", &[format!("{:.0}", tac)])); }
                if !matches!(c.space, Space::Cmyk(_)) { ui.weak(tr("ui.move_a_slider_to_switch_to_native_cmyk")); }
            }
            Mode::Spot => {
                let (mut nm, mut alt, mut t) = match &c.space { Space::Spot(n, k, t) => (n.clone(), *k, *t), _ => (self.pn.spot.clone(), color::to_cmyk(&c), 1.) };
                let mut ch = false;
                ui.horizontal(|ui| { ui.label(tr("ui.name")); ch |= ui.text_edit_singleline(&mut nm).changed() });
                ch |= slider(ui, "%", &mut t, 100., "%");
                ui.weak(tr("ui.cmyk_equivalent_for_the_screen"));
                for (i, n) in ["C", "M", "Y", "K"].iter().enumerate() { ch |= slider(ui, n, &mut alt[i], 100., "%") }
                self.pn.spot = nm.clone();
                let is = matches!(c.space, Space::Spot(..));
                if ch && is || (!is && ui.button(tr("ui.apply_as_spot_color")).clicked()) { c = Color { space: Space::Spot(nm, alt, t), a } }
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.spacing_mut().interact_size.x = 30.;
            ui.label(tr("ui.opacity"));
            let mut o = c.a * 100.;
            if ui.add(egui::DragValue::new(&mut o).range(0. ..=100.).suffix("%").max_decimals(0)).changed() { c.a = o / 100. }
            let id = ui.id().with("hex");
            let mut h: String = ui.data(|d| d.get_temp(id)).unwrap_or_else(|| color::hex(&c));
            let r = ui.add(egui::TextEdit::singleline(&mut h).desired_width(62.));
            if r.changed() { if let Some(n) = color::parse_css(&h) { c = color::native(Color { a: c.a, ..n }) } }
            if r.has_focus() { ui.data_mut(|d| d.insert_temp(id, h)) } else { ui.data_mut(|d| d.remove::<String>(id)) }
            // resta acceso un attimo: copiato
            if icons::button(ui, icons::COPY, 18., picker.copied > ui.input(|i| i.time), tr("ui.picker_copy")).clicked() {
                ui.ctx().copy_text(color::hex(&c));
                picker.copied = ui.input(|i| i.time) + 1.;
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
            }
            // gli ultimi colori, pochi e piccoli: gli altri sono nel selettore grande
            if picker.strip(ui, &mut c, 4, 15.) { self.clear_slot() }
        });
        if picker.large {
            let mut open = true;
            egui::Window::new(tr("ui.picker_title")).id(state.with("large")).open(&mut open)
                .default_width(430.).default_height(430.).min_width(260.).min_height(245.)
                .show(ui.ctx(), |ui| {
                    let height = (ui.available_height() - 122.).max(106.);
                    hsb_area(ui, &mut picker, &mut c, height, false);
                    if !picker.recent.is_empty() { ui.strong(tr("ui.picker_recent")); }
                    if picker.strip(ui, &mut c, 16, 21.) { self.clear_slot() }
                    if ui.button(format!("{}   {}", color::hex(&c), tr("ui.picker_copy"))).clicked() {
                        ui.ctx().copy_text(color::hex(&c));
                    }
                });
            picker.large = open;
        }
        let busy = ui.input(|i| i.pointer.any_down()) || ui.ctx().wants_keyboard_input();
        picker.update(&old, &c, busy);
        ui.data_mut(|d| d.insert_temp(state, picker));
        if c != old { self.set_color(c) }
    }
    fn clear_slot(&mut self) {
        if self.t().sel.is_empty() {
            if self.slot == Slot::Fill { self.fill = None } else { self.stroke = None }
            return;
        }
        let v: Vec<(Id, usize)> = self.t().sel.iter().filter_map(|i| Some((*i, self.item_of(self.seen(*i)?)?))).collect();
        self.change(tr("ui.remove_color"), |d| for (i, k) in v { d.edit(i, |n| drop(n.style.remove(k))); });
        self.pn.item = None;
    }
    fn swatches(&mut self, ui: &mut Ui) {
        egui::CollapsingHeader::new(tr("ui.pal_document")).default_open(true).show(ui, |ui| self.document_swatches(ui));
        palette::panel(self, ui);
    }
    fn document_swatches(&mut self, ui: &mut Ui) {
        let v = self.t().doc.swatches.clone();
        let (mut set, mut del) = (None, None);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4., 4.);
            for (i, c) in v.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(24., 24.), Sense::click());
                // come nascerà in questo documento: in uno CMYK le tinte RGB si convertono
                let c = &color::native(c.clone());
                ui.painter().rect_filled(r, 2., c32(c));
                if let Space::Spot(..) = c.space { ui.painter().circle_filled(r.right_bottom() - vec2(5., 5.), 3., Color32::WHITE); }
                if resp.hovered() { ui.painter().rect_stroke(r, 2., Line::new(2_f32, Color32::WHITE), StrokeKind::Outside); }
                if resp.clicked() { set = Some(c.clone()) }
                if resp.secondary_clicked() { del = Some(i) }
                resp.on_hover_text(match &c.space {
                    Space::Rgb(_) => color::hex(c),
                    Space::Cmyk(k) => format!("C{:.0} M{:.0} Y{:.0} K{:.0}", k[0] * 100., k[1] * 100., k[2] * 100., k[3] * 100.),
                    Space::Spot(n, _, t) => trf("ui.spot_color_tooltip", &[n.to_string(), format!("{:.0}", t * 100.)]),
                });
            }
        });
        if let Some(c) = set { self.set_color(c) }
        if let Some(i) = del { self.change(tr("ui.delete_swatch"), |d| d.swatches.remove(i)); }
        ui.add_space(4.);
        if ui.button(tr("ui.add_the_current_color")).clicked() { let c = self.cur_color(); self.change(tr("ui.add_swatch"), |d| d.swatches.push(c)) }
        ui.weak(tr("ui.right_click_a_swatch_to_delete_it"));
    }
    fn gradient_panel(&mut self, ui: &mut Ui) {
        let Some((id, k, p)) = self.first().and_then(|n| { let i = self.item_of(n)?; Some((n.id, i, n.style[i].paint().clone())) }) else {
            ui.weak(tr("ui.select_an_object_with_a_fill_or_a"));
            return;
        };
        let bb = self.part_bounds(id);
        let world = self.t().doc.world(id);
        let mut np = p.clone();
        let c = self.t().doc.sign(&p);
        let mut e = c.lerp(&Color::white(), 0.85);
        e.a = c.a;
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(matches!(p, Paint::Solid(_)), tr("ui.solid")).clicked() { np = Paint::Solid(c.clone()) }
            for (g, n) in [(GradKind::Linear, tr("ui.linear")), (GradKind::Radial, tr("ui.radial")), (GradKind::Conic, tr("ui.conic"))] {
                if ui.selectable_label(matches!(&p, Paint::Grad { kind, .. } if *kind == g), n).clicked() {
                    let (p0, p1) = if g == GradKind::Linear { (Point::new(bb.x0, bb.center().y), Point::new(bb.x1, bb.center().y)) } else { (bb.center(), Point::new(bb.x1, bb.center().y)) };
                    let stops = if let Paint::Grad { stops, .. } = &p { stops.clone() } else { vec![Stop { t: 0., color: c.clone() }, Stop { t: 1., color: e.clone() }] };
                    np = Paint::Grad { kind: g, stops, p0, p1, ratio: 1., spread: Spread::Pad, focus: Vec2::ZERO };
                    self.cv.gmode = GMode::Kind(g);
                }
            }
            if ui.selectable_label(matches!(p, Paint::Freeform(_)), tr("ui.freeform")).clicked() && !matches!(p, Paint::Freeform(_)) {
                np = Paint::Freeform(vec![(bb.origin().lerp(bb.center(), 0.4), c.clone()), (Point::new(bb.x1, bb.y1).lerp(bb.center(), 0.4), e.clone())]);
                self.cv.gmode = GMode::Free;
            }
            if ui.selectable_label(matches!(p, Paint::Diffusion(_)), tr("ui.diffusion")).clicked() && !matches!(p, Paint::Diffusion(_)) {
                let l = SubPath { nodes: vec![PNode::corner(Point::new(bb.x0, bb.center().y)), PNode::corner(Point::new(bb.x1, bb.center().y))], closed: false };
                np = Paint::Diffusion(vec![DiffCurve { path: l, left: e.clone(), right: c.clone() }]);
                self.cv.gmode = GMode::Diff;
            }
            if ui.selectable_label(matches!(p, Paint::Pattern { .. }), tr("ui.pattern")).clicked() && !matches!(p, Paint::Pattern { .. }) {
                match self.t().doc.patterns.first() { Some(q) => np = Paint::Pattern { id: q.id, xf: Affine::IDENTITY, fixed: false }, None => self.pn.tab1 = 2 }
            }
        });
        if matches!(np, Paint::Pattern { .. }) { self.pattern_controls(ui, &mut np, bb, world) }
        let stop = &mut self.pn.stop;
        let row = |ui: &mut Ui, i: usize, stop: &mut usize| if ui.selectable_label(*stop == i, format!("{}", i + 1)).clicked() { *stop = i };
        match &mut np {
            Paint::Pattern { .. } => {}
            Paint::Solid(c) => drop(ui.horizontal(|ui| { ui.label(tr("ui.color")); swatch(ui, c) })),
            Paint::Grad { stops, spread, kind, ratio, focus, .. } => {
                let mut del = None;
                let n = stops.len();
                for (i, s) in stops.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        row(ui, i, stop);
                        swatch(ui, &mut s.color);
                        let mut t = s.t * 100.;
                        if ui.add(egui::DragValue::new(&mut t).range(0. ..=100.).suffix("%").max_decimals(1)).changed() { s.t = t / 100. }
                        if n > 2 && icons::button(ui, icons::TRASH, 18., false, tr("ui.delete")).clicked() { del = Some(i) }
                    });
                }
                if let Some(i) = del { stops.remove(i); }
                ui.horizontal(|ui| {
                    if ui.button(tr("ui.add_color")).clicked() && n < 32 {
                        let i = (*stop).min(n - 2);
                        let (a, b) = (stops[i].clone(), stops[i + 1].clone());
                        stops.insert(i + 1, Stop { t: (a.t + b.t) / 2., color: a.color.lerp(&b.color, 0.5) });
                        *stop = i + 1;
                    }
                    if ui.button(tr("ui.reverse")).clicked() { stops.reverse(); stops.iter_mut().for_each(|s| s.t = 1. - s.t) }
                    egui::ComboBox::from_id_salt("spread").width(80.).selected_text([tr("ui.pad"), tr("ui.repeat"), tr("ui.reflect")][*spread as usize]).show_ui(ui, |ui| for (s, n) in [(Spread::Pad, tr("ui.pad")), (Spread::Repeat, tr("ui.repeat")), (Spread::Reflect, tr("ui.reflect"))] { ui.selectable_value(spread, s, n); });
                });
                stops.sort_by(|a, b| a.t.total_cmp(&b.t));
                if *kind == GradKind::Radial {
                    ui.horizontal(|ui| { ui.label(tr("ui.squash")); ui.add(egui::DragValue::new(ratio).range(0.05..=20.).speed(0.01)) });
                    ui.horizontal(|ui| {
                        ui.label(tr("ui.focus")).on_hover_text(tr("ui.focus_hint"));
                        let (mut x, mut y) = (focus.x * 100., focus.y * 100.);
                        let a = ui.add(egui::DragValue::new(&mut x).range(-99. ..=99.).suffix("%").max_decimals(0)).on_hover_text(tr("ui.focus_hint")).changed();
                        let b = ui.add(egui::DragValue::new(&mut y).range(-99. ..=99.).suffix("%").max_decimals(0)).on_hover_text(tr("ui.focus_hint")).changed();
                        if a || b { *focus = inside(kurbo::Vec2::new(x, y) / 100.) }
                    });
                }
            }
            Paint::Freeform(v) => {
                let (mut del, n) = (None, v.len());
                for (i, s) in v.iter_mut().enumerate() { ui.horizontal(|ui| { row(ui, i, stop); swatch(ui, &mut s.1); if n > 1 && icons::button(ui, icons::TRASH, 18., false, tr("ui.delete")).clicked() { del = Some(i) } }); }
                if let Some(i) = del { v.remove(i); }
                ui.weak(tr("ui.gradient_tool_g_click_to_add_points"));
            }
            Paint::Diffusion(v) => {
                let (mut del, n) = (None, v.len());
                for (i, s) in v.iter_mut().enumerate() { ui.horizontal(|ui| { ui.label(trf("ui.curve_n", &[format!("{}", i + 1)])); swatch(ui, &mut s.left); swatch(ui, &mut s.right); if n > 1 && icons::button(ui, icons::TRASH, 18., false, tr("ui.delete")).clicked() { del = Some(i) } }); }
                if let Some(i) = del { v.remove(i); }
                ui.weak(tr("ui.gradient_tool_g_diffusion_curves_draw"));
            }
        }
        if np != p { self.change(tr("ui.gradient"), |d| d.edit(id, |n| *n.style[k].paint_mut() = np)); }
    }
    // ---------- Proprietà ----------
    pub fn align_bar(&mut self, ui: &mut Ui) {
        let a = [(Al::L, tr("ui.align_left")), (Al::CX, tr("ui.align_horizontal_centers")), (Al::R, tr("ui.align_right")), (Al::T, tr("ui.align_top")), (Al::CY, tr("ui.align_vertical_centers")), (Al::B, tr("ui.align_bottom"))];
        ui.spacing_mut().item_spacing.x = 2.;
        for (i, (k, n)) in a.into_iter().enumerate() {
            if icons::button(ui, icons::ALIGN[i], 22., false, n).clicked() { let (b, o) = (self.pn.to_board, self.pn.optical); self.do_align(k, b, o) }
        }
        ui.spacing_mut().item_spacing.x = 6.;
        ui.checkbox(&mut self.pn.optical, tr("ui.optical")).on_hover_text(tr("ui.centers_on_visual_weight_instead_of_the"));
        ui.checkbox(&mut self.pn.to_board, tr("ui.to_artboard"));
    }
    /// Raggio degli angoli di tutte le forme scelte, anche dentro i gruppi.
    fn corners(&mut self, ui: &mut Ui) {
        let d = &self.t().doc;
        let mut stack: Vec<Id> = ops::tops(d, &self.t().sel);
        let mut v: Vec<(Id, bool, Corners)> = vec![];
        while let Some(i) = stack.pop() {
            let Some(n) = d.node(i) else { continue };
            match &n.kind {
                Kind::Group { children, .. } => stack.extend(children.iter().map(|c| c.id)),
                Kind::Rect { r, .. } if n.corners.r == 0. => v.push((i, true, Corners { r: *r, which: Which::All })),
                Kind::Rect { .. } | Kind::Path(_) | Kind::Star { .. } | Kind::Ellipse { arc: Some(_), .. } | Kind::Text(_) => v.push((i, false, n.corners)),
                _ => {}
            }
        }
        let Some(cur) = v.iter().find(|x| !x.1).or(v.first()).copied() else { return };
        let mut c = cur.2;
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(tr("ui.corner_radius"));
            ui.add(egui::DragValue::new(&mut c.r).range(0. ..=5000.).speed(0.3).max_decimals(1)).on_hover_text(tr("ui.corner_radius_hint"));
        });
        // in un rettangolo gli angoli sono tutti sporgenti
        if !cur.1 {
            ui.horizontal(|ui| for (w, k, h) in [(Which::All, "ui.corners_all", "ui.corners_all_hint"), (Which::Convex, "ui.corners_convex", "ui.corners_convex_hint"), (Which::Concave, "ui.corners_concave", "ui.corners_concave_hint")] {
                ui.selectable_value(&mut c.which, w, tr(k)).on_hover_text(tr(h));
            });
        }
        if c != cur.2 {
            self.change(tr("ui.corner_radius"), |d| for (i, rect, _) in &v {
                d.edit(*i, |n| match &mut n.kind {
                    Kind::Rect { r, .. } if *rect => *r = if c.which == Which::Concave { 0. } else { c.r },
                    _ => n.corners = c,
                });
            });
        }
    }
    /// Posto sulla griglia prospettica, al posto di X e Y. Falso: niente di scelto è in prospettiva.
    fn plane_props(&mut self, ui: &mut Ui) -> bool {
        use crate::persp::{self, Side};
        let ids = persp::placed(&self.t().doc, &self.t().sel);
        let Some(p) = ids.first().and_then(|i| self.t().doc.node(*i)?.plane.clone()) else { return false };
        let Some(r) = persp::span(&self.t().doc, &ids) else { return false };
        let mut side = p.side;
        ui.horizontal(|ui| {
            ui.label(tr("ui.persp_side"));
            for (s, k) in [(Side::Left, "ui.persp_left"), (Side::Right, "ui.persp_right"), (Side::Floor, "ui.persp_floor")] { ui.selectable_value(&mut side, s, tr(k)); }
        });
        if side != p.side { self.act(tr(match side { Side::Left => "ui.persp_to_left", Side::Right => "ui.persp_to_right", Side::Floor => "ui.persp_to_floor" }), |d, s| { persp::turn(d, s, side); None }) }
        let (mut x, mut y, mut z, mut w, mut h) = (r.x0, r.y0, p.z, r.width(), r.height());
        egui::Grid::new("piano").num_columns(4).show(ui, |ui| {
            let hint = if p.side == Side::Floor { ["ui.persp_fx", "ui.persp_fy", "ui.persp_fz"] } else { ["ui.persp_x", "ui.persp_y", "ui.persp_z"] };
            ui.label("X").on_hover_text(tr(hint[0])); let mut on = num(ui, &mut x, 0.5); ui.label(tr("ui.width_short")); let mut big = num(ui, &mut w, 0.5); ui.end_row();
            ui.label("Y").on_hover_text(tr(hint[1])); on |= num(ui, &mut y, 0.5); ui.label(tr("ui.height_short")); big |= num(ui, &mut h, 0.5); ui.end_row();
            ui.label("Z").on_hover_text(tr(hint[2])); on |= num(ui, &mut z, 0.5); ui.end_row();
            if on {
                // tutte insieme, della stessa quantità
                self.change(tr("ui.move"), |d| for i in &ids { d.edit(*i, |n| if let Some(q) = &mut n.plane { q.x += x - r.x0; q.y += y - r.y0; q.z += z - p.z }); });
            }
            if big && w > 0.01 && h > 0.01 && r.width() > 1e-9 && r.height() > 1e-9 {
                self.change(tr("ui.resize"), |d| persp::resize(d, &ids, w / r.width(), h / r.height()));
            }
        });
        true
    }
    fn props(&mut self, ui: &mut Ui) {
        let Some(n) = self.first().cloned() else {
            let mut g = self.t().doc.grid;
            ui.weak(tr("ui.nothing_selected"));
            let (mut cm, mut bl) = (self.t().doc.cmyk, self.t().doc.bleed * 25.4 / 96.);
            ui.horizontal(|ui| {
                ui.label(tr("ui.document_colors"));
                ui.selectable_value(&mut cm, false, "RGB").on_hover_text(tr("ui.rgb_hint"));
                ui.selectable_value(&mut cm, true, "CMYK").on_hover_text(tr("ui.cmyk_hint"));
                question(ui, tr("ui.color_mode_help"));
            });
            if cm != self.t().doc.cmyk { self.change(tr("ui.document_colors"), |d| d.cmyk = cm); self.pn.color_mode(cm) }
            if cm && ui.button(tr("ui.convert_existing_colors")).clicked() { self.change(tr("ui.convert_existing_colors"), ops::all_to_cmyk) }
            ui.horizontal(|ui| { ui.label(tr("ui.bleed")); if ui.add(egui::DragValue::new(&mut bl).range(0. ..=50.).suffix(" mm").speed(0.1).max_decimals(1)).changed() { self.change(tr("ui.bleed"), |d| d.bleed = bl * 96. / 25.4) } });
            ui.horizontal(|ui| { ui.label(tr("ui.grid_spacing")); if ui.add(egui::DragValue::new(&mut g).range(0.1..=1000.).speed(0.2)).changed() { self.change(tr("ui.grid"), |d| d.grid = g) } });
            return;
        };
        let many = self.t().sel.len() > 1;
        if self.plane_props(ui) {} else if let Some(b) = ops::sel_bounds(&self.t().doc, &self.t().sel) {
            let (mut x, mut y, mut w, mut h) = (b.x0, b.y0, b.width(), b.height());
            egui::Grid::new("pos").num_columns(4).show(ui, |ui| {
                ui.label("X"); let a = num(ui, &mut x, 0.5); ui.label(tr("ui.width_short")); let c = num(ui, &mut w, 0.5); ui.end_row();
                ui.label("Y"); let a2 = num(ui, &mut y, 0.5); ui.label(tr("ui.height_short")); let c2 = num(ui, &mut h, 0.5); ui.end_row();
                if a || a2 { self.act(tr("ui.move"), |d, s| { ops::transform(d, s, Affine::translate((x - b.x0, y - b.y0))); None }) }
                if (c || c2) && w > 0.01 && h > 0.01 {
                    let k = Affine::translate(b.origin().to_vec2()) * Affine::scale_non_uniform(if b.width() > 1e-9 { w / b.width() } else { 1. }, if b.height() > 1e-9 { h / b.height() } else { 1. }) * Affine::translate(-b.origin().to_vec2());
                    self.act(tr("ui.resize"), |d, s| {
                        for i in ops::tops(d, s) {
                            let world = d.world(i);
                            if !(world.as_coeffs()[1].abs() < 1e-9 && { let mut ok = false; d.edit(i, |n| ok = n.bake(world.inverse() * k * world)); ok }) { ops::transform(d, &[i], k) }
                        }
                        None
                    })
                }
                let c = n.xf.as_coeffs();
                let a0 = (c[1].atan2(c[0]).to_degrees() * 1e4).round() / 1e4 + 0.;
                let mut a = a0;
                ui.label("°");
                if num(ui, &mut a, 0.5) { self.act(tr("ui.rotate"), |d, s| { ops::transform(d, s, Affine::rotate_about((a - a0).to_radians(), b.center())); None }) }
                ui.end_row();
            });
        }
        ui.horizontal_wrapped(|ui| self.align_bar(ui));
        ui.horizontal(|ui| {
            if ui.button(tr("ui.distribute_horiz")).clicked() { self.act(tr("ui.distribute"), |d, s| { ops::distribute(d, s, false); None }) }
            if ui.button(tr("ui.distribute_vert")).clicked() { self.act(tr("ui.distribute"), |d, s| { ops::distribute(d, s, true); None }) }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(tr("ui.opacity"));
            let mut o = n.opacity * 100.;
            if ui.add(egui::DragValue::new(&mut o).range(0. ..=100.).suffix("%").max_decimals(0)).changed() { self.edit_sel(tr("ui.opacity"), |n| n.opacity = o / 100.) }
            let mut m = n.mode;
            egui::ComboBox::from_id_salt("fusione").width(120.).height(400.).selected_text(tr(m.info().0)).show_ui(ui, |ui| BlendMode::ALL.iter().for_each(|b| drop(ui.selectable_value(&mut m, b.0, tr(b.1)))));
            if m != n.mode { self.edit_sel(tr("ui.blend_mode"), |n| n.mode = m) }
        });
        let mut oi = n.optical_ignore;
        if ui.checkbox(&mut oi, tr("ui.ignore_in_optical_alignment_tm")).changed() { self.edit_sel(tr("ui.ignore_in_optical_alignment"), |n| n.optical_ignore = oi) }
        self.corners(ui);
        if many { return }
        ui.separator();
        let id = n.id;
        let mut k = n.kind.clone();
        let mut open_graph = false;
        match &mut k {
            Kind::Ellipse { arc, .. } => {
                let cur = arc.map_or(0, |a| 1 + a.mode as usize);
                let names = ["ui.arc_full", "ui.arc_pie", "ui.arc_chord", "ui.arc_open"];
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("arco").width(110.).selected_text(tr(names[cur])).show_ui(ui, |ui| for (i, k) in names.iter().enumerate() {
                        if ui.selectable_label(i == cur, tr(k)).clicked() {
                            let old = arc.unwrap_or(EArc { a0: 0., a1: 270., mode: ArcMode::Pie });
                            *arc = [ArcMode::Pie, ArcMode::Chord, ArcMode::Open].get(i.wrapping_sub(1)).map(|m| EArc { mode: *m, ..old });
                        }
                    });
                    if let Some(a) = arc {
                        ui.label(tr("ui.from")); ui.add(egui::DragValue::new(&mut a.a0).range(-360. ..=360.).suffix("°").max_decimals(1));
                        ui.label(tr("ui.to")); ui.add(egui::DragValue::new(&mut a.a1).range(-360. ..=720.).suffix("°").max_decimals(1));
                    }
                });
            }
            Kind::Star { n, r1, r2, poly, .. } => {
                ui.horizontal(|ui| { ui.label(tr("ui.points")); ui.add(egui::DragValue::new(n).range(3..=500)); ui.checkbox(poly, tr("ui.polygon")) });
                ui.horizontal(|ui| { ui.label(tr("ui.radii")); num(ui, r1, 0.3); if !*poly { num(ui, r2, 0.3); } });
            }
            Kind::Spiral { turns, r, .. } => drop(ui.horizontal(|ui| { ui.label(tr("ui.turns")); ui.add(egui::DragValue::new(turns).range(0.1..=100.).speed(0.05)); ui.label(tr("ui.radius")); num(ui, r, 0.3) })),
            Kind::Blend { steps, ease, .. } => {
                ui.horizontal(|ui| { ui.label(tr("ui.steps")); ui.add(egui::DragValue::new(steps).range(0..=500)); ui.label(tr("ui.easing")); ui.add(egui::DragValue::new(ease).range(0.1..=8.).speed(0.02)) });
                ui.weak(tr("ui.object_ungroup_gives_back_the_two_end"));
            }
            Kind::Group { layout: Some(l), .. } => {
                ui.strong(tr("ui.auto_layout"));
                ui.horizontal(|ui| { ui.selectable_value(&mut l.vertical, false, tr("ui.row")); ui.selectable_value(&mut l.vertical, true, tr("ui.column")); ui.label(tr("ui.gap")); num(ui, &mut l.gap, 0.3); ui.label(tr("ui.padding")); num(ui, &mut l.pad, 0.3) });
                ui.horizontal(|ui| for (i, s) in [tr("ui.start"), tr("ui.center"), tr("ui.end")].iter().enumerate() { ui.selectable_value(&mut l.align, i as u8, *s); });
                ui.weak(tr("ui.if_the_first_item_is_named_background"));
            }
            Kind::Graph(_) => open_graph = ui.button(tr("ui.open_the_node_graph")).clicked(),
            Kind::Image(i) => {
                if let Some(v) = &i.video { ui.add(egui::Label::new(trf("ui.video_from", &[v.path.rsplit(['/', '\\']).next().unwrap_or("").to_string(), format!("{:.2}", v.t)])).truncate()).on_hover_text(&v.path); }
                ui.label(trf("ui.image_px", &[i.w.to_string(), i.h.to_string()]));
                if ui.button(tr("ui.trace")).clicked() { self.start_trace() }
            }
            Kind::Net(net) => {
                ui.label(trf("ui.network_nodes_edges_regions", &[net.verts.len().to_string(), net.edges.len().to_string(), net.faces.len().to_string()]));
                ui.weak(tr("ui.net_hint"));
                ui.horizontal_wrapped(|ui| for f in net.faces.iter_mut() { if let Some(Paint::Solid(c)) = &mut f.paint { swatch(ui, c); } });
            }
            Kind::Clone(o) => if ui.button(tr("ui.select_the_original")).clicked() { let o = *o; self.tab().sel = vec![o] },
            Kind::Chart(c) => self.chart_props(ui, c, id),
            Kind::Text(t) => {
                if self.part().is_some() { ui.weak(tr("ui.styling_selected_letters")); }
                egui::ComboBox::from_id_salt("font").width(200.).height(420.).selected_text(&t.family).show_ui(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.pn.font).hint_text(tr("ui.search_fonts")));
                    let q = self.pn.font.to_lowercase();
                    crate::text::families().iter().filter(|f| f.to_lowercase().contains(&q)).for_each(|f| drop(ui.selectable_value(&mut t.family, f.clone(), f)));
                });
                ui.horizontal(|ui| {
                    ui.label(tr("ui.size")); ui.add(egui::DragValue::new(&mut t.size).range(1. ..=5000.).speed(0.3).max_decimals(1));
                    egui::ComboBox::from_id_salt("peso").width(90.).selected_text(format!("{}", t.weight)).show_ui(ui, |ui| for (w, s) in [(300, tr("ui.light_300")), (400, tr("ui.regular_400")), (500, tr("ui.medium_500")), (700, tr("ui.bold_700")), (900, tr("ui.black_900"))] { ui.selectable_value(&mut t.weight, w, s); });
                    ui.checkbox(&mut t.italic, tr("ui.italic"));
                });
                if t.on_path.is_none() {
                    ui.horizontal(|ui| dir_buttons(ui, &mut t.dir));
                    if t.vertical() { ui.horizontal(|ui| for (o, s, h) in [(Orient::Auto, "ui.letters_auto", "ui.letters_auto_hint"), (Orient::Upright, "ui.letters_upright", "ui.letters_upright_hint"), (Orient::Sideways, "ui.letters_sideways", "ui.letters_sideways_hint")] { ui.selectable_value(&mut t.orient, o, tr(s)).on_hover_text(tr(h)); }); }
                }
                let side = if t.vertical() { ["ui.start", "ui.center", "ui.end"] } else { ["ui.left", "ui.center", "ui.right"] }.map(tr);
                ui.horizontal(|ui| { for (i, s) in side.iter().enumerate() { ui.selectable_value(&mut t.align, i as u8, *s); } });
                ui.horizontal(|ui| { ui.label(tr("ui.line_height")); ui.add(egui::DragValue::new(&mut t.line_h).range(0.5..=5.).speed(0.01)); ui.label(tr("ui.spacing")); num(ui, &mut t.spacing, 0.05) });
                let mut bx = t.box_w.is_some();
                ui.horizontal(|ui| { if ui.checkbox(&mut bx, tr("ui.wrapping_text_box")).changed() { t.box_w = bx.then_some(240.) } if let Some(w) = &mut t.box_w { ui.add(egui::DragValue::new(w).range(5. ..=20000.)); } });
                if t.on_path.is_some() && ui.button(tr("ui.detach_from_path")).clicked() { t.on_path = None }
                if ui.button(tr("ui.edit_the_text")).clicked() { self.cv.edit_text = Some((id, true)) }
            }
            _ => {}
        }
        if open_graph { self.pn.bottom = Some(Bottom::Graph) }
        // cambiando direzione il testo resta dov'è
        if let (Kind::Text(a), Kind::Text(b)) = (&n.kind, &k) { if a.dir != b.dir { let dir = b.dir; self.raw_change(tr("ui.text_direction"), |d| ops::set_dir(d, id, dir)); return } }
        if k != n.kind && self.t().doc.node(id).is_some() { self.change(tr("ui.properties"), |d| d.edit(id, |n| n.kind = k)); }
    }
    fn chart_props(&mut self, ui: &mut Ui, c: &mut crate::chart::Chart, id: Id) {
        use crate::chart::{ChartKind, Key};
        ui.horizontal(|ui| for (k, n) in ChartKind::ALL { ui.selectable_value(&mut c.kind, k, tr(n)); });
        ui.horizontal(|ui| {
            ui.label(tr("ui.chart_data")).on_hover_text(tr("ui.chart_linked_hint"));
            ui.add(egui::TextEdit::singleline(&mut c.range).desired_width(80.)).on_hover_text(tr("ui.chart_linked_hint"));
            if ui.button(tr("ui.chart_open_sheet")).clicked() { self.pn.bottom = Some(Bottom::Sheet) }
        });
        if sheet::parse_range(&c.range).is_none() { ui.colored_label(Color32::from_rgb(255, 190, 90), trf("ui.chart_bad_range", &[c.range.clone()])); }
        if c.has_negative_pie() { ui.colored_label(Color32::from_rgb(255, 190, 90), tr("ui.chart_pie_negative")); }
        if c.kind == ChartKind::Pie && c.series.len() > 1 { ui.weak(tr("ui.chart_pie_first")); }
        ui.horizontal(|ui| { ui.checkbox(&mut c.legend, tr("ui.chart_legend")); ui.checkbox(&mut c.values, tr("ui.chart_values")); ui.checkbox(&mut c.flip, tr("ui.chart_flip")).on_hover_text(tr("ui.chart_flip_hint")) });
        ui.horizontal(|ui| {
            ui.label(tr("ui.size")); ui.add(egui::DragValue::new(&mut c.title.size).range(1. ..=1000.).speed(0.2).max_decimals(1));
            let mut g = c.gap * 100.;
            ui.label(tr("ui.gap")); if ui.add(egui::DragValue::new(&mut g).range(0. ..=95.).suffix("%").max_decimals(0)).changed() { c.gap = g / 100. }
            if ui.button(tr("ui.chart_edit_title")).clicked() { self.cv.edit_text = Some((id, true)) }
        });
        if ui.button(tr("ui.chart_own_data")).on_hover_text(tr("ui.chart_own_data_hint")).clicked() {
            let c = c.clone();
            self.raw_change(tr("ui.chart_own_data"), |d| {
                let r = crate::chart::copy_cells(&mut d.sheet, &c);
                d.edit(id, |n| if let Kind::Chart(c) = &mut n.kind { c.range = r });
            });
        }
        ui.separator();
        let cur = self.chart_part.filter(|p| p.0 == id).map(|p| p.1);
        ui.horizontal(|ui| { ui.strong(tr("ui.chart_parts")); if cur.is_some() && ui.button(tr("ui.chart_all")).clicked() { self.chart_part = None } });
        ui.weak(tr("ui.chart_parts_hint"));
        let mut keys: Vec<Key> = vec![];
        for s in 0..c.series.len().min(if c.kind == ChartKind::Pie { 1 } else { 40 }) {
            if c.kind != ChartKind::Pie { keys.push(Key { s, i: None }) }
            if c.kind == ChartKind::Pie || (c.kind == ChartKind::Bars && (c.series.len() == 1 || cur.is_some_and(|k| k.s == s))) { keys.extend((0..c.labels.len().min(60)).map(|i| Key { s, i: Some(i) })) }
        }
        let base = self.t().doc.node(id).map(|n| n.style.clone()).unwrap_or_default();
        for k in keys {
            ui.horizontal(|ui| {
                if k.i.is_some() && c.kind != ChartKind::Pie { ui.add_space(14.) }
                let col = c.style_of(k, &base).iter().find(|s| s.visible).map(|s| match s.paint() { p => self.t().doc.sign(p) });
                let (r, _) = ui.allocate_exact_size(vec2(16., 14.), Sense::hover());
                if let Some(col) = col { ui.painter().rect_filled(r, 2., c32(&col)); }
                if ui.selectable_label(cur == Some(k), c.part_name(k)).clicked() { self.chart_part = Some((id, k)); self.pn.item = None }
                if c.parts.iter().any(|p| p.key == k) && icons::button(ui, icons::RESET, 16., false, tr("ui.chart_reset_part")).clicked() { c.parts.retain(|p| p.key != k) }
            });
        }
    }
    // ---------- Aspetto ----------
    fn appearance(&mut self, ui: &mut Ui) {
        let Some(n) = self.first().cloned() else {
            ui.weak(tr("ui.style_for_new_objects"));
            let mut on = self.stroke.is_some();
            ui.horizontal(|ui| {
                if ui.checkbox(&mut on, tr("ui.stroke")).changed() { self.stroke = on.then(|| Stroke::new(Color::black(), 2.)) }
                if let Some(s) = &mut self.stroke { ui.add(egui::DragValue::new(&mut s.width).range(0. ..=1000.).speed(0.1)); }
            });
            return;
        };
        if matches!(n.kind, Kind::Group { .. } | Kind::Blend { .. } | Kind::Clone(_) | Kind::Image(_)) { ui.weak(tr("ui.this_item_has_no_appearance_of_its_own")); return }
        let mut st = n.style.clone();
        let mut new = None;
        ui.horizontal(|ui| {
            if ui.button(tr("ui.add_fill")).clicked() { st.push(AppItem::fill(Paint::Solid(Color::rgb8(120, 170, 255)))); new = Some(Slot::Fill) }
            if ui.button(tr("ui.add_stroke")).clicked() { let mut s = Stroke::new(Color::black(), 4.); s.join = Join::Round; st.push(AppItem::stroke(s)); new = Some(Slot::Stroke) }
        });
        // la voce appena aggiunta è quella su cui si vuole lavorare
        if let Some(s) = new { (self.pn.item, self.pn.stop, self.slot) = (Some(st.len() - 1), 0, s) }
        let cur = if new.is_some() { self.pn.item } else { self.item_of(&n) };
        let (mut mv, mut del) = (None, None);
        for i in (0..st.len()).rev() {
            let on = cur == Some(i);
            egui::Frame::new().fill(Color32::from_gray(if on { 72 } else { 62 })).inner_margin(6).corner_radius(3).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let it = &mut st[i];
                let stroke = matches!(it.look, Look::Stroke(_));
                ui.horizontal(|ui| {
                    if icons::button(ui, icons::EYE, 18., false, tr("ui.show_or_hide")).clicked() { it.visible = !it.visible }
                    let (r, resp) = ui.allocate_exact_size(vec2(20., 18.), Sense::click());
                    ui.painter().rect_filled(r, 2., c32(&self.t().doc.sign(it.paint())));
                    let t = RichText::new(if stroke { tr("ui.stroke") } else { tr("ui.fill") });
                    if resp.clicked() || ui.selectable_label(on, if it.visible { t } else { t.weak().strikethrough() }).clicked() {
                        self.pn.item = Some(i);
                        self.slot = if stroke { Slot::Stroke } else { Slot::Fill };
                    }
                    let mut o = it.opacity * 100.;
                    if ui.add(egui::DragValue::new(&mut o).range(0. ..=100.).suffix("%").max_decimals(0)).changed() { it.opacity = o / 100. }
                    if icons::button(ui, icons::UP, 18., false, tr("ui.move_up")).clicked() { mv = Some((i, i + 1)) }
                    if icons::button(ui, icons::DOWN, 18., false, tr("ui.move_down")).clicked() && i > 0 { mv = Some((i, i - 1)) }
                    if icons::button(ui, icons::TRASH, 18., false, tr("ui.delete")).clicked() { del = Some(i) }
                });
                if !on { return }
                match &mut it.look {
                    Look::Stroke(s) => {
                        ui.horizontal(|ui| {
                            ui.label(tr("ui.thickness")); ui.add(egui::DragValue::new(&mut s.width).range(0. ..=5000.).speed(0.1).max_decimals(2));
                            for (a, n) in [(Align::Inside, tr("ui.inside")), (Align::Center, tr("ui.center")), (Align::Outside, tr("ui.outside"))] { ui.selectable_value(&mut s.align, a, n); }
                        });
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("est").width(76.).selected_text([tr("ui.cap_butt"), tr("ui.cap_round"), tr("ui.cap_square")][s.cap as usize]).show_ui(ui, |ui| for (a, n) in [(Cap::Butt, tr("ui.cap_butt")), (Cap::Round, tr("ui.cap_round")), (Cap::Square, tr("ui.cap_square"))] { ui.selectable_value(&mut s.cap, a, n); });
                            egui::ComboBox::from_id_salt("giu").width(76.).selected_text([tr("ui.corner"), tr("ui.join_round"), tr("ui.join_bevel")][s.join as usize]).show_ui(ui, |ui| for (a, n) in [(Join::Miter, tr("ui.corner")), (Join::Round, tr("ui.join_round")), (Join::Bevel, tr("ui.join_bevel"))] { ui.selectable_value(&mut s.join, a, n); });
                            let b = BrushKind::ALL.iter().find(|b| Some(b.0) == s.brush).map(|b| tr(b.1)).unwrap_or(tr("ui.uniform"));
                            egui::ComboBox::from_id_salt("pen").width(90.).selected_text(b).show_ui(ui, |ui| { ui.selectable_value(&mut s.brush, None, tr("ui.uniform")); BrushKind::ALL.iter().for_each(|b| drop(ui.selectable_value(&mut s.brush, Some(b.0), tr(b.1)))) });
                        });
                        ui.horizontal(|ui| {
                            let mut d = !s.dash.is_empty();
                            if ui.checkbox(&mut d, tr("ui.dashes")).changed() { s.dash = if d { vec![s.width * 3., s.width * 2.] } else { vec![] } }
                            for v in s.dash.iter_mut() { ui.add(egui::DragValue::new(v).range(0. ..=5000.).speed(0.2)); }
                            if !s.profile.is_empty() && ui.button(tr("ui.uniform_width")).clicked() { s.profile.clear() }
                        });
                        let open = match &n.kind { Kind::Path(p) => p.iter().any(|p| !p.closed), Kind::Ellipse { arc: Some(a), .. } => a.mode == ArcMode::Open, Kind::Spiral { .. } => true, _ => false };
                        if open {
                            ui.horizontal(|ui| {
                                ui.label(tr("ui.tips"));
                                for (id, v) in [("p0", &mut s.start), ("p1", &mut s.end)] {
                                    let t = Tip::ALL.iter().find(|t| Some(t.0) == *v).map_or("ui.none", |t| t.1);
                                    egui::ComboBox::from_id_salt(id).width(76.).selected_text(tr(t)).show_ui(ui, |ui| {
                                        ui.selectable_value(v, None, tr("ui.none"));
                                        Tip::ALL.iter().for_each(|t| drop(ui.selectable_value(v, Some(t.0), tr(t.1))));
                                    });
                                }
                                ui.add(egui::DragValue::new(&mut s.tip_size).range(0.2..=10.).speed(0.02).suffix("×")).on_hover_text(tr("ui.tip_size"));
                            });
                        }
                    }
                    Look::Fill { evenodd, .. } => drop(ui.checkbox(evenodd, tr("ui.even_odd_rule_holes"))),
                }
                ui.checkbox(&mut it.overprint, tr("ui.overprint")).on_hover_text(tr("ui.in_print_it_does_not_knock_out_the"));
            });
        }
        if let Some((a, b)) = mv { if b < st.len() { st.swap(a, b); self.pn.item = Some(b) } }
        if let Some(i) = del { st.remove(i); self.pn.item = None }
        if st != n.style {
            if self.t().sel.len() == 1 { let id = n.id; self.change(tr("ui.appearance"), |d| d.edit(id, |n| n.style = st)); }
            else { self.edit_sel(tr("ui.appearance"), |x| if x.children().is_none() && !matches!(x.kind, Kind::Image(_)) { x.style = st.clone() }) }
        }
    }
    // ---------- Effetti ----------
    fn effects(&mut self, ui: &mut Ui) {
        let Some(n) = self.first().cloned() else { ui.weak(tr("ui.select_an_object")); return };
        let mut m = n.clone();
        let mut add = None;
        ui.menu_button(tr("ui.add_effect"), |ui| {
            for e in effects_menu() { if ui.button(e.name()).clicked() { add = Some(e); ui.close_menu() } }
            ui.separator();
            if ui.button(tr("ui.3d_extrusion")).clicked() { m.extrude = Some(Extrude { depth: 40., rx: 22., ry: -30., rz: 0., persp: 800. }); ui.close_menu() }
            if ui.button(tr("ui.2_5d_fold_with_back_side")).clicked() { m.fold = Some(Fold { pos: 0.7, angle: -45., back: Color::rgb8(240, 232, 215), shade: 0.35 }); ui.close_menu() }
            if ui.button(tr("ui.shadow_drop")).clicked() { m.shadow = Some(Shadow::drop()); ui.close_menu() }
            if ui.button(tr("ui.shadow_soft")).clicked() { m.shadow = Some(Shadow::soft()); ui.close_menu() }
        });
        ui.horizontal(|ui| { ui.label(tr("ui.blur")); ui.add(egui::DragValue::new(&mut m.blur).range(0. ..=500.).speed(0.1).max_decimals(1)) });
        let mut del = None;
        let head = |ui: &mut Ui, t: &str| { ui.add_space(2.); let mut x = false; ui.horizontal(|ui| { ui.strong(t); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| x = icons::button(ui, icons::TRASH, 18., false, tr("ui.delete")).clicked()) }); x };
        for (i, e) in m.effects.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                if head(ui, e.name()) { del = Some(i) }
                ui.horizontal(|ui| match e {
                    Effect::Offset(v) | Effect::RoundCorners(v) => drop(num(ui, v, 0.2)),
                    Effect::Twist(v) | Effect::Arc(v) => drop(ui.add(egui::DragValue::new(v).suffix("°"))),
                    Effect::Roughen { size, detail, seed } => { ui.label(tr("ui.amount")); num(ui, size, 0.05); ui.label(tr("ui.step")); ui.add(egui::DragValue::new(detail).range(0.2..=500.).speed(0.1)); ui.label(tr("ui.seed")); ui.add(egui::DragValue::new(seed)); }
                    Effect::ZigZag { size, period, smooth } => { num(ui, size, 0.1); ui.label(tr("ui.step")); ui.add(egui::DragValue::new(period).range(0.5..=5000.)); ui.checkbox(smooth, tr("ui.smooth")); }
                    Effect::Wave { size, period } => { num(ui, size, 0.1); ui.label(tr("ui.step")); ui.add(egui::DragValue::new(period).range(0.5..=5000.)); }
                    Effect::Mirror { vertical, gap } => { ui.checkbox(vertical, tr("ui.vertical")); ui.label(tr("ui.distance")); num(ui, gap, 0.2); }
                    Effect::RepeatLinear { n, dx, dy } => { ui.label(tr("ui.copies")); ui.add(egui::DragValue::new(n).range(1..=2000)); ui.label("X"); num(ui, dx, 0.3); ui.label("Y"); num(ui, dy, 0.3); }
                    Effect::RepeatGrid { cols, rows, gx, gy, sx, sy, brick } => drop(ui.vertical(|ui| {
                        egui::Grid::new("griglia").num_columns(6).show(ui, |ui| {
                            ui.label(tr("node.columns")); ui.add(egui::DragValue::new(cols).range(1..=200).speed(0.1)); ui.label(tr("ui.gap_x")); num(ui, gx, 0.3); ui.label(tr("ui.step_y")).on_hover_text(tr("ui.step_y_hint")); num(ui, sy, 0.3); ui.end_row();
                            ui.label(tr("node.rows")); ui.add(egui::DragValue::new(rows).range(1..=200).speed(0.1)); ui.label(tr("ui.gap_y")); num(ui, gy, 0.3); ui.label(tr("ui.step_x")).on_hover_text(tr("ui.step_x_hint")); num(ui, sx, 0.3); ui.end_row();
                        });
                        // una esclude l'altra
                        for (v, s) in [(Brick::Rows, "ui.brick_rows"), (Brick::Cols, "ui.brick_cols")] {
                            let mut on = *brick == v;
                            if ui.checkbox(&mut on, tr(s)).on_hover_text(tr("ui.brick_hint")).changed() { *brick = if on { v } else { Brick::No } }
                        }
                    })),
                    Effect::RepeatRadial { n, radius } => { ui.label(tr("ui.copies")); ui.add(egui::DragValue::new(n).range(1..=2000)); ui.label(tr("ui.radius")); num(ui, radius, 0.3); }
                    Effect::Perspective(q) => { ui.vertical(|ui| for (p, n) in q.iter_mut().zip([tr("ui.top_left"), tr("ui.top_right"), tr("ui.bottom_right"), tr("ui.bottom_left")]) { ui.horizontal(|ui| { ui.label(n); num(ui, &mut p.x, 0.3); num(ui, &mut p.y, 0.3) }); }); }
                });
            });
        }
        if let Some(i) = del { m.effects.remove(i); }
        if let Some(mut e) = m.extrude.take() {
            let x = head(ui, tr("ui.3d_extrusion"));
            egui::Grid::new("3d").num_columns(4).show(ui, |ui| {
                ui.label(tr("ui.depth")); ui.add(egui::DragValue::new(&mut e.depth).range(0. ..=5000.)); ui.label(tr("ui.perspective")); ui.add(egui::DragValue::new(&mut e.persp).range(0. ..=10000.).speed(5.)); ui.end_row();
                ui.label(tr("ui.rotate_x")); ui.add(egui::DragValue::new(&mut e.rx).suffix("°")); ui.label(tr("ui.rotate_y")); ui.add(egui::DragValue::new(&mut e.ry).suffix("°")); ui.end_row();
                ui.label(tr("ui.rotate_z")); ui.add(egui::DragValue::new(&mut e.rz).suffix("°")); ui.end_row();
            });
            if !x { m.extrude = Some(e) }
        }
        if let Some(mut f) = m.fold.take() {
            let x = head(ui, tr("ui.2_5d_fold"));
            ui.horizontal(|ui| { ui.label(tr("ui.position")); ui.add(egui::Slider::new(&mut f.pos, 0. ..=1.).show_value(false)); ui.label(tr("ui.back")); swatch(ui, &mut f.back) });
            ui.horizontal(|ui| { ui.label(tr("ui.angle")); ui.add(egui::DragValue::new(&mut f.angle).suffix("°")); ui.label(tr("ui.shadow")); ui.add(egui::DragValue::new(&mut f.shade).range(0. ..=1.).speed(0.01)) });
            if !x { m.fold = Some(f) }
        }
        if let Some(mut s) = m.shadow.take() {
            let x = head(ui, tr("ui.shadow"));
            ui.horizontal(|ui| for (soft, k) in [(false, "ui.shadow_kind_drop"), (true, "ui.shadow_kind_soft")] {
                // passando da un tipo all'altro resta il colore scelto
                if ui.selectable_label(s.soft == soft, tr(k)).clicked() && s.soft != soft { s = Shadow { color: s.color.clone(), ..if soft { Shadow::soft() } else { Shadow::drop() } } }
            });
            ui.horizontal(|ui| {
                if !s.soft { ui.label("X"); num(ui, &mut s.dx, 0.2); ui.label("Y"); num(ui, &mut s.dy, 0.2); }
                ui.label(tr(if s.soft { "ui.shadow_size" } else { "ui.soften" }));
                ui.add(egui::DragValue::new(&mut s.blur).range(0. ..=500.).speed(0.1).max_decimals(1));
                swatch(ui, &mut s.color);
            });
            ui.horizontal(|ui| {
                ui.label(tr("ui.opacity"));
                let mut a = s.color.a * 100.;
                if ui.add(egui::DragValue::new(&mut a).range(0. ..=100.).suffix("%").max_decimals(0)).changed() { s.color.a = a / 100. }
                ui.label(tr("ui.shadow_spread")).on_hover_text(tr("ui.shadow_spread_hint"));
                let mut p = s.spread * 100.;
                if ui.add(egui::DragValue::new(&mut p).range(0. ..=95.).suffix("%").max_decimals(0)).changed() { s.spread = p / 100. }
            });
            if !x { m.shadow = Some(s) }
        }
        if m != n { let id = n.id; self.change(tr("ui.effects"), |d| d.edit(id, |n| *n = m)); }
        if let Some(e) = add { self.add_effect(e) }
    }
    // ---------- Vincoli ----------
    fn constraint_panel(&mut self, ui: &mut Ui) {
        let p: Vec<PRef> = self.t().nsel.iter().map(|n| PRef { node: n.0, i: n.1 }).collect();
        let circ: Vec<Id> = self.t().sel.iter().copied().filter(|i| matches!(self.t().doc.node(*i).map(|n| &n.kind), Some(Kind::Ellipse { .. }))).collect();
        ui.weak(tr("ui.with_the_node_tool_a_select_points_in"));
        ui.label(trf("ui.points_selected_circles", &[p.len().to_string(), circ.len().to_string()]));
        let w = |r: &PRef| self.t().doc.world(r.node) * constraints::points(self.t().doc.node(r.node).unwrap())[r.i];
        let line: Vec<PRef> = p.iter().copied().filter(|r| !circ.contains(&r.node)).collect();
        let mut new: Vec<CKind> = vec![];
        ui.horizontal_wrapped(|ui| {
            let b = |ui: &mut Ui, on: bool, s: &str| ui.add_enabled(on, egui::Button::new(s)).clicked();
            if b(ui, !p.is_empty(), tr("ui.fix_point")) { new.extend(p.iter().map(|r| CKind::Fixed(*r, w(r)))) }
            if b(ui, p.len() >= 2, tr("ui.coincident")) { new.extend(p.windows(2).map(|q| CKind::Coincident(q[0], q[1]))) }
            if b(ui, p.len() >= 2, tr("ui.horizontal")) { new.extend(p.windows(2).map(|q| CKind::Horizontal(q[0], q[1]))) }
            if b(ui, p.len() >= 2, tr("ui.vertical")) { new.extend(p.windows(2).map(|q| CKind::Vertical(q[0], q[1]))) }
            if b(ui, p.len() == 2, tr("ui.distance")) { new.push(CKind::Distance(p[0], p[1], (w(&p[0]) - w(&p[1])).hypot())) }
            if b(ui, p.len() == 3, tr("ui.midpoint")) { new.push(CKind::Midpoint(p[0], p[1], p[2])) }
            if b(ui, p.len() == 4, tr("ui.parallel")) { new.push(CKind::Parallel(p[0], p[1], p[2], p[3])) }
            if b(ui, p.len() == 4, tr("ui.perpendicular")) { new.push(CKind::Perpendicular(p[0], p[1], p[2], p[3])) }
            if b(ui, p.len() == 4, tr("ui.same_length")) { new.push(CKind::EqualLen(p[0], p[1], p[2], p[3])) }
            if b(ui, p.len() == 4, tr("ui.angle")) {
                let (u, v) = (w(&p[1]) - w(&p[0]), w(&p[3]) - w(&p[2]));
                new.push(CKind::Angle(p[0], p[1], p[2], p[3], u.cross(v).atan2(u.dot(v)).to_degrees()));
            }
            if b(ui, line.len() == 2 && circ.len() == 1, tr("ui.tangent")) { new.push(CKind::Tangent(line[0], line[1], circ[0])) }
            if b(ui, !circ.is_empty(), tr("ui.radius")) {
                new.extend(circ.iter().filter_map(|i| if let Some(Kind::Ellipse { rx, .. }) = self.t().doc.node(*i).map(|n| &n.kind) { Some(CKind::Radius(*i, rx * self.t().doc.world(*i).determinant().abs().sqrt())) } else { None }));
            }
        });
        if !new.is_empty() { self.change(tr("ui.add_constraint"), |d| d.constraints.extend(new.into_iter().map(|k| Constraint { id: new_id(), kind: k }))) }
        ui.separator();
        let cs = self.t().doc.constraints.clone();
        let mut out = cs.clone();
        let mut del = None;
        for (i, c) in out.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let who: Vec<String> = { let mut v: Vec<Id> = c.kind.refs().iter().map(|r| r.node).collect(); v.dedup(); v.iter().filter_map(|i| self.t().doc.node(*i).map(|n| n.name.clone())).collect() };
                if ui.add(egui::Label::new(format!("{}  ", c.kind.name())).sense(Sense::click())).on_hover_text(who.join(", ")).clicked() {
                    let r = c.kind.refs();
                    let t = self.tab();
                    t.sel = r.iter().map(|r| r.node).collect();
                    t.sel.dedup();
                    t.nsel = r.iter().map(|r| (r.node, r.i)).collect();
                    self.tool = Tool::Node;
                }
                if let CKind::Distance(_, _, v) | CKind::Radius(_, v) = &mut c.kind { ui.add(egui::DragValue::new(v).range(0. ..=100000.).speed(0.3).max_decimals(3)); }
                if let CKind::Angle(.., v) = &mut c.kind { ui.add(egui::DragValue::new(v).suffix("°")); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| if icons::button(ui, icons::TRASH, 18., false, tr("ui.delete_constraint")).clicked() { del = Some(i) });
            });
        }
        if let Some(i) = del { out.remove(i); }
        if out != cs { self.change(tr("ui.constraints"), |d| d.constraints = out) }
        if cs.is_empty() { ui.weak(tr("ui.no_constraints_in_the_document")); }
    }
    // ---------- Livelli ----------
    fn layers(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add_space(6.);
            if icons::button(ui, icons::PLUS, 22., false, tr("ui.new_layer")).clicked() {
                let n = Node::group(&trf("ui.layer_n", &[format!("{}", self.t().doc.layers.len() + 1)]), vec![], true);
                let id = n.id;
                self.change(tr("ui.new_layer"), |d| d.layers.push(n.into()));
                self.tab().layer = id;
            }
            if icons::button(ui, icons::FOLDER, 22., false, tr("ui.group_the_selection")).clicked() { self.act(tr("ui.group"), |d, s| ops::group(d, s, false).map(|i| vec![i])) }
            if icons::button(ui, icons::UP, 22., false, tr("ui.bring_forward")).clicked() { self.order(2, true) }
            if icons::button(ui, icons::DOWN, 22., false, tr("ui.send_backward")).clicked() { self.order(1, true) }
            if icons::button(ui, icons::TRASH, 22., false, tr("ui.delete_the_selection")).clicked() {
                if !self.delete_layers(true) { self.act(tr("ui.delete"), |d, s| { ops::delete(d, s); Some(vec![]) }) }
            }
        });
        let mut rows: Vec<(Arc<Node>, usize)> = vec![];
        fn rec(v: &[Arc<Node>], d: usize, c: &std::collections::HashSet<Id>, o: &mut Vec<(Arc<Node>, usize)>) {
            for n in v.iter().rev() {
                o.push((n.clone(), d));
                if let (Some(k), false) = (n.children(), c.contains(&n.id)) { rec(k, d + 1, c, o) }
            }
        }
        rec(&self.t().doc.layers, 0, &self.pn.closed, &mut rows);
        let list: Vec<Id> = rows.iter().map(|r| r.0.id).collect();
        if !ui.input(|i| i.modifiers.shift) { self.pn.base = None }
        let picked = self.t().picked_layers();
        let h = 30.;
        let ppp = ui.ctx().pixels_per_point();
        let mut drop_at: Option<(Id, u8)> = None;
        let released = ui.input(|i| i.pointer.any_released());
        ui.spacing_mut().item_spacing.y = 1.;
        egui::ScrollArea::vertical().id_salt("livelli").auto_shrink(false).show_rows(ui, h, rows.len(), |ui, range| for (n, depth) in &rows[range] {
            let id = n.id;
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
            let t = self.t();
            let on = t.sel.contains(&id) || picked.contains(&id);
            let p = ui.painter().clone();
            p.rect_filled(r, 0., if on { Color32::from_rgb(44, 82, 130) } else if resp.hovered() { Color32::from_gray(70) } else { Color32::from_gray(if n.is_layer() { 62 } else { 56 }) });
            let cell = |x: f32, k: &str| { let b = egui::Rect::from_min_size(pos2(x, r.min.y), vec2(20., h)); (b, ui.interact(b, ui.id().with((id, k)), Sense::click())) };
            let (eb, er) = cell(r.min.x + 4., "occhio");
            if n.visible { icons::draw(&p, eb.shrink2(vec2(2., 7.)), icons::EYE, Color32::from_gray(200)) }
            let (lb, lr) = cell(r.min.x + 25., "lucchetto");
            if n.locked { icons::draw(&p, lb.shrink2(vec2(3., 8.)), icons::LOCK, Color32::from_gray(220)) } else if resp.hovered() || lr.hovered() { icons::draw(&p, lb.shrink2(vec2(3., 8.)), icons::LOCK, Color32::from_gray(100)) }
            if self.pn.drag.is_empty() && (resp.contains_pointer() || er.contains_pointer() || lr.contains_pointer()) { self.pn.over = Some(id) }
            let x = r.min.x + 46. + *depth as f32 * 13.;
            if n.children().is_some() {
                let (b, a) = cell(x, "apri");
                let cl = self.pn.closed.contains(&id);
                icons::draw(&p, b.shrink2(vec2(3., 8.)), if cl { icons::RIGHT } else { icons::DOWN }, Color32::from_gray(190));
                if a.clicked() { if cl { self.pn.closed.remove(&id); } else { self.pn.closed.insert(id); } }
            }
            // l'oggetto, o il livello, da solo
            let b = egui::Rect::from_min_size(pos2(x + 20., r.center().y - crate::thumbs::H / 2.), vec2(crate::thumbs::W, crate::thumbs::H));
            let uid = self.cur;
            let im = self.pn.thumbs.get(&self.tabs[uid], n, ppp);
            p.rect_filled(b, 2., if im.is_some_and(|i| i.1) { Color32::from_gray(95) } else { Color32::WHITE });
            if let Some((t, _)) = im { p.image(t, b, egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)), if n.visible { Color32::WHITE } else { Color32::from_white_alpha(110) }); }
            p.rect_stroke(b, 2., Line::new(1_f32, Color32::from_gray(35)), StrokeKind::Outside);
            let x = x + 38.;
            if er.clicked() { self.change(tr("ui.visibility"), |d| d.edit(id, |n| n.visible = !n.visible)); }
            if lr.clicked() { self.change(tr("ui.lock"), |d| d.edit(id, |n| n.locked = !n.locked)); }
            if let Some((_, s)) = self.pn.rename.as_mut().filter(|x| x.0 == id) {
                let e = ui.put(egui::Rect::from_min_max(pos2(x + 20., r.min.y + 1.), r.max), egui::TextEdit::singleline(s));
                e.request_focus();
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) || (e.lost_focus() || ui.input(|i| i.pointer.any_pressed()) && !e.hovered()) {
                    let s = s.clone();
                    self.pn.rename = None;
                    if !s.trim().is_empty() && s != n.name { self.change(tr("ui.rename"), |d| d.edit(id, |n| n.name = s)); }
                }
            } else {
                let c = Color32::from_gray(if n.visible { 225 } else { 130 });
                let g = p.layout(n.name.lines().next().unwrap_or("").chars().take(60).collect(), FontId::proportional(12.), c, f32::INFINITY);
                p.with_clip_rect(r).galley(pos2(x + 22., r.center().y - g.size().y / 2.), g, c);
                if resp.double_clicked() && ui.input(|i| i.modifiers.is_none()) { self.pn.rename = Some((id, n.name.clone())) } else if resp.clicked() {
                    let m = ui.input(|i| i.modifiers);
                    let now = self.t().picked_rows();
                    // finché Maiusc resta premuto si riparte da ciò che era scelto quando è stato premuto
                    let base = self.pn.base.take().filter(|b| b.1 == now).map_or_else(|| now.clone(), |b| b.0);
                    let v = crate::rows::pick(&self.t().doc, &list, &now, &base, id, m.command, m.shift);
                    self.tab().pick_rows(id, v);
                    if m.shift { self.pn.base = Some((base, self.t().picked_rows())) }
                    self.pn.item = None;
                }
            }
            if resp.drag_started() { self.pn.drag = self.t().dragged_rows(id) }
            if let (false, Some(q)) = (self.pn.drag.is_empty(), ui.input(|i| i.pointer.latest_pos())) {
                if let (true, Some((to, k))) = (r.contains(q), crate::rows::target(&self.t().doc, &self.pn.drag, id, (q.y - r.min.y) / h)) {
                    let l = Line::new(2_f32, Color32::WHITE);
                    match k { 1 => p.rect_stroke(r.shrink(1.), 2., l, StrokeKind::Middle), 0 => p.line_segment([r.left_top(), r.right_top()], l), _ => p.line_segment([r.left_bottom(), r.right_bottom()], l) };
                    drop_at = Some((to, k));
                }
            }
        });
        let uid = self.cur;
        self.pn.thumbs.work(ui.ctx(), &self.tabs[uid].doc);
        // quante righe si stanno portando
        if let (n @ 2.., Some(q)) = (self.pn.drag.len(), ui.input(|i| i.pointer.latest_pos())) {
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.id().with("quante")));
            let g = p.layout_no_wrap(n.to_string(), FontId::proportional(12.), Color32::WHITE);
            let b = egui::Rect::from_min_size(q + vec2(12., 10.), g.size() + vec2(12., 4.));
            p.rect_filled(b, 8., Color32::from_rgb(44, 82, 130));
            p.galley(b.min + vec2(6., 2.), g, Color32::WHITE);
        }
        if released {
            let ids = std::mem::take(&mut self.pn.drag);
            if let (false, Some((to, k))) = (ids.is_empty(), drop_at) { self.move_rows(ids, to, k) }
        }
    }
    // ---------- Versioni ----------
    /// Tutte le modifiche dall'apertura del documento: un clic riporta il disegno a quel momento.
    fn history_panel(&mut self, ui: &mut Ui) {
        struct Row { text: String, at: At, pen: Option<(Id, usize)>, on: bool, done: bool }
        let (v, cur) = self.history();
        // la più recente in alto, anche fra i punti di un tracciato
        let mut rows = vec![];
        for (i, e) in v.into_iter().enumerate().rev() {
            let open = e.pen.is_some_and(|p| self.pn.open.contains(&p.0));
            let half = i == cur.0 && cur.1 > 0;
            rows.push(Row { text: e.label, at: (i + 1, 0), pen: e.pen, on: cur == (i + 1, 0) || half && !open, done: i < cur.0 || half });
            for j in (1..=e.pen.filter(|_| open).map_or(0, |p| p.1)).rev() {
                rows.push(Row { text: trf("ui.pen_point_n", &[j.to_string()]), at: (i, j), pen: None, on: cur == (i, j), done: (i, j) <= cur });
            }
        }
        rows.push(Row { text: tr(if self.t().cut { "ui.history_oldest" } else { "ui.history_start" }).into(), at: (0, 0), pen: None, on: cur == (0, 0), done: true });
        let now = (self.t().uid, cur);
        let moved = std::mem::replace(&mut self.pn.hist, now) != now;
        let (mut go, mut over) = (None, None);
        ui.spacing_mut().item_spacing.y = 0.;
        for w in &rows {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.), Sense::click());
            if w.on && moved { resp.scroll_to_me(None) }
            if !ui.is_rect_visible(r) { continue }
            let arrow = w.pen.map(|p| {
                let b = egui::Rect::from_min_size(r.min, vec2(20., 22.));
                (p, b, ui.interact(b, ui.id().with(("punti", p.0)), Sense::click()))
            });
            if resp.hovered() || arrow.as_ref().is_some_and(|a| a.2.hovered()) { over = Some(w.at) }
            let hot = over == Some(w.at);
            if w.on || hot { ui.painter().rect_filled(r, 3., if w.on { ui.visuals().selection.bg_fill } else { Color32::from_gray(70) }); }
            let c = Color32::from_gray(if w.on { 255 } else if w.done { 215 } else { 125 });
            let mut end = r.max.x - 8.;
            if let Some((p, b, a)) = arrow {
                let open = self.pn.open.contains(&p.0);
                icons::draw(ui.painter(), egui::Rect::from_center_size(b.center(), vec2(12., 12.)), if open { icons::DOWN } else { icons::RIGHT }, c);
                if a.on_hover_text(tr("ui.pen_points_show")).clicked() { if open { self.pn.open.remove(&p.0); } else { self.pn.open.insert(p.0); } }
                let g = ui.painter().layout_no_wrap(trf("ui.pen_points", &[p.1.to_string()]), FontId::proportional(11.), c.gamma_multiply(0.75));
                end -= g.size().x;
                ui.painter().galley(pos2(end, r.center().y - g.size().y / 2.), g, c);
                end -= 6.;
            }
            let x = r.min.x + if w.at.1 > 0 { 38. } else { 22. };
            let mut job = egui::text::LayoutJob::simple_singleline(w.text.clone(), FontId::proportional(12.5), c);
            job.wrap = egui::text::TextWrapping::truncate_at_width(end - x);
            let g = ui.painter().layout_job(job);
            ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.), g, c);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { go = Some(w.at) }
        }
        if let Some(k) = go.filter(|k| *k != cur) { self.go_to(k) }
        self.light(over.filter(|_| go.is_none()));
    }
    fn versions(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let e = ui.add(egui::TextEdit::singleline(&mut self.pn.msg).hint_text(tr("ui.describe_this_version")).desired_width(ui.available_width() - 78.));
            if ui.button(tr("ui.commit")).clicked() || e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let m = if self.pn.msg.trim().is_empty() { tr("ui.no_description").into() } else { std::mem::take(&mut self.pn.msg) };
                let t = self.tab();
                t.repo.commit(&t.doc, &m, None);
                t.dirty = true;
                t.diff = None;
                self.say(tr("ui.version_recorded"));
            }
        });
        let br = self.t().repo.branches.clone();
        let cur = self.t().repo.cur;
        let (mut go, mut merge) = (None, None);
        ui.horizontal(|ui| {
            ui.label(tr("ui.branch"));
            egui::ComboBox::from_id_salt("ramo").width(110.).selected_text(&br[cur].0).show_ui(ui, |ui| for (i, b) in br.iter().enumerate() { if ui.selectable_label(i == cur, &b.0).clicked() { go = Some(i) } });
            ui.add(egui::TextEdit::singleline(&mut self.pn.branch).hint_text(tr("ui.new_branch")).desired_width(76.));
            if ui.button(tr("ui.create")).clicked() && !self.pn.branch.trim().is_empty() {
                let n = std::mem::take(&mut self.pn.branch);
                let r = &mut self.tab().repo;
                let h = r.branches[r.cur].1;
                r.branches.push((n, h));
                r.cur = r.branches.len() - 1;
                self.tab().dirty = true;
            }
        });
        ui.horizontal(|ui| {
            if br.len() > 1 { ui.menu_button(tr("ui.merge_into_this_branch"), |ui| for (i, b) in br.iter().enumerate().filter(|b| b.0 != cur) { if ui.button(&b.0).clicked() { merge = Some(i); ui.close_menu() } }); }
            if ui.button(tr("ui.import_from_another_copy")).on_hover_text(tr("ui.brings_in_the_history_of_a_copy_of_this")).clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter(tr("ui.vezeria_svg"), &["svg"]).pick_file() {
                    match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|s| crate::svg_out::restore(&s)) {
                        Ok(Some(pr)) => {
                            let n = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
                            let k = self.tab().repo.import(&pr.repo, &n);
                            self.tab().dirty |= k.is_some();
                            self.say(if k.is_some() { trf("ui.imported_as_branch_you_can_merge_it_now", &[n.to_string()]) } else { tr("ui.that_copy_has_no_recorded_versions").into() });
                        }
                        _ => self.say(tr("ui.the_file_contains_no_vezeria_data")),
                    }
                }
            }
        });
        if let Some(i) = go.filter(|i| *i != cur) {
            if self.save_state(tr("ui.before_switching_branch")) {}
            self.tab().repo.cur = i;
            if let Some(d) = self.t().repo.head().map(|c| c.doc.clone()) { self.change(tr("ui.switch_branch"), |x| *x = d) }
        }
        if let Some(i) = merge { self.merge(i, false) }
        if !self.pn.conflicts.is_empty() {
            ui.colored_label(Color32::from_rgb(255, 180, 80), trf("ui.conflicts_your_version_was_kept", &[self.pn.conflicts.len().to_string()]));
            self.pn.conflicts.iter().take(6).for_each(|c| drop(ui.small(c)));
            if ui.button(tr("ui.ok")).clicked() { self.pn.conflicts.clear() }
        }
        if let Some((m, _, df)) = &self.t().diff {
            ui.separator();
            ui.strong(trf("ui.differences_from", &[m.to_string()]));
            let mut pick = None;
            for (id, n, c) in df {
                let (s, k) = match c { Change::Added => (tr("ui.diff_added"), Color32::from_rgb(90, 210, 110)), Change::Removed => (tr("ui.diff_deleted"), Color32::from_rgb(240, 100, 100)), Change::Modified => (tr("ui.diff_modified"), Color32::from_rgb(250, 190, 60)) };
                if ui.add(egui::Label::new(RichText::new(format!("{n}: {s}")).color(k)).sense(Sense::click())).clicked() { pick = Some(*id) }
            }
            if df.is_empty() { ui.weak(tr("ui.no_differences")); }
            if ui.button(tr("ui.close_comparison")).clicked() { self.tab().diff = None }
            if let Some(i) = pick.filter(|i| self.t().doc.node(*i).is_some()) { self.tab().sel = vec![i] }
        }
        ui.separator();
        let cs: Vec<(Id, String, u64, usize)> = self.t().repo.commits.iter().rev().map(|c| (c.id, c.msg.clone(), c.time, c.parents.len())).collect();
        if cs.is_empty() { ui.weak(tr("ui.no_recorded_versions_versions_are")); }
        for (id, m, t, np) in cs {
            let heads: Vec<&str> = br.iter().filter(|b| b.1 == Some(id)).map(|b| b.0.as_str()).collect();
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(10., 14.), Sense::hover());
                ui.painter().circle_filled(r.center(), if np > 1 { 5. } else { 3.5 }, if heads.is_empty() { Color32::from_gray(150) } else { Color32::from_rgb(90, 170, 255) });
                ui.add(egui::Label::new(if heads.is_empty() { m.clone() } else { format!("{m}  [{}]", heads.join(", ")) }).truncate()).on_hover_text(when(t));
            });
            ui.horizontal(|ui| {
                ui.add_space(16.);
                ui.small(when(t));
                if ui.small_button(tr("ui.compare")).clicked() { let d = self.t().repo.get(id).unwrap().doc.clone(); let df = vcs::diff(&d, &self.t().doc); self.tab().diff = Some((m.clone(), d, df)) }
                if ui.small_button(tr("ui.restore")).clicked() { let d = self.t().repo.get(id).unwrap().doc.clone(); self.change(tr("ui.restore_version"), |x| *x = d) }
            });
        }
    }
    fn save_state(&mut self, m: &str) -> bool {
        let t = self.tab();
        let changed = t.repo.head().is_none_or(|h| h.doc != t.doc);
        if changed { t.repo.commit(&t.doc, m, None); t.dirty = true }
        changed
    }
    fn merge(&mut self, i: usize, theirs: bool) {
        self.save_state(tr("ui.before_merging"));
        let r = &self.t().repo;
        let (name, h) = r.branches[i].clone();
        let (Some(their), Some(ours)) = (h, r.branches[r.cur].1) else { return self.say(tr("ui.the_branch_has_no_versions")) };
        let Some(b) = r.base(ours, their) else { return self.say(tr("ui.the_two_branches_share_no_common_origin")) };
        if b == their { return self.say(tr("ui.this_branch_already_contains_those")) }
        match vcs::merge3(&r.get(b).unwrap().doc, &r.get(ours).unwrap().doc, &r.get(their).unwrap().doc, theirs) {
            Ok((d, cf)) => {
                self.change(tr("ui.merge_branch"), |x| *x = d);
                let t = self.tab();
                t.repo.commit(&t.doc, &trf("ui.merge_of", &[name.to_string()]), Some(their));
                self.pn.conflicts = cf;
                self.say(tr("ui.branches_merged"));
            }
            Err(e) => self.say(e),
        }
    }
    fn boards(&mut self, ui: &mut Ui) {
        let b = self.t().doc.boards.clone();
        let mut o = b.clone();
        let mut del = None;
        for (i, a) in o.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut a.name).desired_width(96.));
                let (mut w, mut h) = (a.rect.width(), a.rect.height());
                let c = ui.add(egui::DragValue::new(&mut w).range(1. ..=100000.).max_decimals(1)).changed() | ui.add(egui::DragValue::new(&mut h).range(1. ..=100000.).max_decimals(1)).changed();
                if c { a.rect = Rect::new(a.rect.x0, a.rect.y0, a.rect.x0 + w, a.rect.y0 + h) }
                if b.len() > 1 && icons::button(ui, icons::TRASH, 18., false, tr("ui.delete_artboard")).clicked() { del = Some(i) }
            });
        }
        if let Some(i) = del { o.remove(i); }
        if ui.button(tr("ui.new_artboard")).clicked() {
            let l = o.iter().map(|b| b.rect).reduce(|a, b| a.union(b)).unwrap_or_default();
            let s = o.last().map(|b| b.rect.size()).unwrap_or(kurbo::Size::new(800., 600.));
            o.push(Artboard { name: trf("ui.artboard_n", &[format!("{}", o.len() + 1)]), rect: Rect::from_origin_size((l.x1 + 60., l.y0), s) });
        }
        if o != b { self.change(tr("ui.artboards"), |d| d.boards = o) }
        if ui.button(tr("ui.page_resize")).clicked() { self.open_page_size() }
        if ui.button(tr("ui.page_to_drawing")).clicked() { self.fit_page(false) }
    }
    // ---------- Foglio di calcolo ----------
    fn sheet_panel(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| { ui.strong(tr("ui.spreadsheet")); ui.weak(tr("ui.formula_help")); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| if ui.button(tr("ui.close")).clicked() { self.pn.bottom = None }) });
        ui.separator();
        if let Some(n) = self.pn.next.take() { ui.memory_mut(|m| m.request_focus(egui::Id::new(("cella", n.0, n.1)))) }
        let sh = self.t().doc.sheet.clone();
        let mut out = sh.clone();
        ui.horizontal_top(|ui| {
            let w = ui.available_width();
            ui.allocate_ui(vec2(w * 0.62, ui.available_height()), |ui| egui::ScrollArea::both().id_salt("celle").auto_shrink(false).show(ui, |ui| {
                let mut cache = Default::default();
                egui::Grid::new("foglio").spacing([2., 2.]).min_col_width(26.).show(ui, |ui| {
                    ui.label("");
                    for c in 0..8u8 { ui.vertical_centered(|ui| ui.weak(((b'A' + c) as char).to_string())); }
                    ui.end_row();
                    let rows = sh.cells.keys().filter_map(|k| sheet::parse_cell(k)).map(|c| c.1 + 1).max().unwrap_or(0);
                    for r in 0..(rows + 10).clamp(40, 999) {
                        // le righe fuori vista occupano solo il loro spazio
                        let top = ui.cursor().min.y;
                        if r > 0 && (top > ui.clip_rect().max.y + 40. || top < ui.clip_rect().min.y - 40.) && self.pn.cell.as_ref().and_then(|c| sheet::parse_cell(c)).is_none_or(|c| c.1 != r) {
                            ui.allocate_space(vec2(1., 20.));
                            ui.end_row();
                            continue;
                        }
                        ui.weak(format!("{}", r + 1));
                        for c in 0..8 {
                            let k = sheet::cell_name(c, r);
                            let editing = self.pn.cell.as_deref() == Some(&k);
                            let v = sh.get(&k, &mut cache, 0);
                            let mut s = if editing { sh.cells.get(&k).cloned().unwrap_or_default() } else { v.show() };
                            let mut e = egui::TextEdit::singleline(&mut s).id(egui::Id::new(("cella", c, r))).desired_width(74.).min_size(vec2(74., 18.));
                            if let sheet::Val::Err(_) = v { if !editing { e = e.text_color(Color32::from_rgb(255, 120, 120)) } }
                            // un blocco copiato da Excel o da Fogli Google si distribuisce sulle celle
                            let block = if ui.memory(|m| m.has_focus(egui::Id::new(("cella", c, r)))) { ui.input_mut(|i| { let k = i.events.iter().position(|e| matches!(e, egui::Event::Paste(s) if s.trim_end().contains(['\t', '\n'])))?; if let egui::Event::Paste(s) = i.events.remove(k) { Some(s) } else { None } }) } else { None };
                            if let Some(b) = block {
                                for (j, l) in b.trim_end().lines().enumerate() { for (i, s) in l.split('\t').enumerate() {
                                    if c + i < 26 && r + j < 999 { let k = sheet::cell_name(c + i, r + j); if s.trim().is_empty() { out.cells.remove(&k); } else { out.cells.insert(k, s.trim().into()); } }
                                } }
                            }
                            let resp = ui.add(e);
                            if resp.gained_focus() { self.pn.cell = Some(k.clone()) }
                            if resp.changed() && editing { if s.is_empty() { out.cells.remove(&k); } else { out.cells.insert(k.clone(), s); } }
                            if resp.lost_focus() {
                                if editing { self.pn.cell = None }
                                if ui.input(|i| i.key_pressed(egui::Key::Enter)) { self.pn.next = Some((c, r + 1)) }
                            }
                        }
                        ui.end_row();
                    }
                });
            }));
            ui.separator();
            ui.vertical(|ui| {
                ui.strong(tr("ui.link_to_properties"));
                match self.first().map(|n| (n.id, n.name.clone())) {
                    Some((id, n)) => {
                        ui.label(trf("ui.object_named", &[n.to_string()]));
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("prop").selected_text(self.pn.prop.name()).show_ui(ui, |ui| Prop::ALL.iter().for_each(|p| drop(ui.selectable_value(&mut self.pn.prop, p.0, tr(p.1)))));
                            ui.label("=");
                            ui.add(egui::TextEdit::singleline(&mut self.pn.expr).hint_text("A1*2").desired_width(90.));
                            if ui.button(tr("ui.link")).clicked() && !self.pn.expr.trim().is_empty() {
                                out.binds.retain(|b| !(b.node == id && b.prop == self.pn.prop));
                                out.binds.push(Bind { node: id, prop: self.pn.prop, expr: self.pn.expr.trim().into() });
                            }
                        });
                    }
                    None => drop(ui.weak(tr("ui.select_an_object_to_link"))),
                }
                ui.separator();
                let mut del = None;
                egui::ScrollArea::vertical().id_salt("legami").show(ui, |ui| for (i, b) in out.binds.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let n = self.t().doc.node(b.node).map(|n| n.name.clone()).unwrap_or(tr("ui.deleted_object").into());
                        if ui.add(egui::Label::new(format!("{n}: {}", b.prop.name())).sense(Sense::click())).clicked() { let k = b.node; self.tab().sel = vec![k] }
                        ui.add(egui::TextEdit::singleline(&mut b.expr).desired_width(90.));
                        if icons::button(ui, icons::TRASH, 18., false, tr("ui.unlink")).clicked() { del = Some(i) }
                    });
                });
                if let Some(i) = del { out.binds.remove(i); }
            });
        });
        if out != sh { self.change(tr("ui.spreadsheet"), |d| d.sheet = out) }
    }
    // ---------- Grafo ----------
    /// Canc con il pannello dei nodi attivo: toglie il nodo scelto. false: tocca all'oggetto.
    pub fn graph_delete(&mut self) -> bool {
        if self.pn.bottom != Some(Bottom::Graph) || !self.pn.gkey { return false }
        let Some((id, mut g)) = self.first().and_then(|n| if let Kind::Graph(g) = &n.kind { Some((n.id, g.clone())) } else { None }) else { return false };
        let some = g.nodes.iter().any(|n| self.pn.gsel.contains(&n.id));
        let gone = self.graph_picked(&g);
        if gone.is_empty() { self.say(tr(if some { "ui.graph_output_stays" } else { "ui.graph_pick_node" })) } else {
            gone.iter().for_each(|i| g.remove(*i));
            self.pn.gsel.clear();
            self.change(tr(if gone.len() > 1 { "ui.delete_nodes" } else { "ui.delete_node" }), |d| d.edit(id, |n| n.kind = Kind::Graph(g)));
        }
        true
    }
    /// Nodi scelti che si possono eliminare.
    fn graph_picked(&self, g: &nodes::Graph) -> Vec<Id> {
        g.nodes.iter().filter(|n| n.op != GOp::Output && self.pn.gsel.contains(&n.id)).map(|n| n.id).collect()
    }
    /// Esc con il pannello dei nodi attivo: lascia i nodi scelti, non il grafo.
    pub fn graph_none(&mut self) -> bool {
        let on = self.pn.bottom == Some(Bottom::Graph) && self.pn.gkey && self.first().is_some_and(|n| matches!(n.kind, Kind::Graph(_)));
        if on { self.pn.gsel.clear() }
        on
    }
    /// Ctrl+A con il pannello dei nodi attivo.
    pub fn graph_all(&mut self) -> bool {
        if self.pn.bottom != Some(Bottom::Graph) || !self.pn.gkey { return false }
        let Some(ids) = self.first().and_then(|n| if let Kind::Graph(g) = &n.kind { Some(g.nodes.iter().map(|n| n.id).collect()) } else { None }) else { return false };
        self.pn.gsel = ids;
        true
    }
    fn graph_panel(&mut self, ui: &mut Ui) {
        let sel = self.first().and_then(|n| if let Kind::Graph(g) = &n.kind { Some((n.id, g.clone())) } else { None });
        let (mut add, mut fit, mut step) = (None, false, 1_f32);
        ui.horizontal(|ui| {
            ui.strong(tr("ui.procedural_nodes"));
            if sel.is_some() {
                ui.menu_button(tr("ui.add_graph_node"), |ui| nodes::SPECS.iter().skip(1).for_each(|s| if ui.button(tr(s.name)).clicked() { add = Some((s.op, None)); ui.close_menu() }));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tr("ui.close")).clicked() { self.pn.bottom = None }
                if sel.is_some() {
                    ui.separator();
                    if ui.button(tr("ui.graph_fit")).clicked() { fit = true }
                    if ui.small_button("+").clicked() { step = 1.25 }
                    if ui.add(egui::Button::new(format!("{:.0}%", self.pn.gz * 100.)).frame(false)).on_hover_text("100%").clicked() { step = 1. / self.pn.gz }
                    if ui.small_button("-").clicked() { step = 0.8 }
                }
                if sel.is_some() { ui.add(egui::Label::new(egui::RichText::new(tr("ui.drag_from_an_output_right_to_an_input")).weak()).truncate()); }
            });
        });
        let Some((id, old)) = sel else { 
            ui.weak(tr("ui.select_a_graph_or_create_one_with"));
            // senza questo il pannello si restringe e resta piccolo anche dopo
            ui.allocate_space(ui.available_size());
            return
        };
        let mut g = old.clone();
        let (r, bg) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let p = ui.painter_at(r);
        p.rect_filled(r, 0., Color32::from_gray(40));
        // come sulla tavola: trascinare seleziona; Spazio, tasto centrale e rotellina spostano la vista
        const LEFT: egui::PointerButton = egui::PointerButton::Primary;
        let (space, mid, from, delta, scroll, add_to) = ui.input(|i| (i.key_down(egui::Key::Space), i.pointer.middle_down(), i.pointer.press_origin(), if i.pointer.any_pressed() { egui::Vec2::ZERO } else { i.pointer.delta() }, i.smooth_scroll_delta, i.modifiers.shift));
        let space = space && !ui.ctx().wants_keyboard_input();
        let inside = ui.rect_contains_pointer(r);
        let pan = (mid || space && ui.input(|i| i.pointer.primary_down())) && from.is_some_and(|m| r.contains(m)) && self.pn.gmark.is_none();
        if pan { self.pn.gpan += delta }
        let wheel = ui.input(|i| i.zoom_delta());
        if inside && wheel != 1. { step = wheel } else if inside { self.pn.gpan += scroll }
        if step != 1. {
            // il punto sotto il mouse resta fermo; con i pulsanti, il centro
            let at = ui.input(|i| i.pointer.hover_pos()).filter(|_| inside).unwrap_or(r.center()) - r.min;
            let z = (self.pn.gz * step).clamp(0.25, 2.5);
            self.pn.gpan = at - (at - self.pn.gpan) * (z / self.pn.gz);
            self.pn.gz = z;
        }
        if pan || space && inside { ui.ctx().set_cursor_icon(if pan { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab }) }
        let mut clear = false;
        let alone = old.nodes.iter().all(|n| n.op == GOp::Output);
        // i nodi si aggiungono dove si è fatto clic
        if bg.secondary_clicked() { self.pn.gspot = ui.input(|i| i.pointer.interact_pos()).map(|m| (m - r.min - self.pn.gpan) / self.pn.gz).unwrap_or_default() }
        bg.context_menu(|ui| {
            ui.weak(tr("ui.graph_add"));
            for s in nodes::SPECS.iter().skip(1) { if ui.button(tr(s.name)).clicked() { add = Some((s.op, Some(self.pn.gspot))); ui.close_menu() } }
            ui.separator();
            if ui.add_enabled(!alone, egui::Button::new(tr("ui.graph_clear"))).clicked() { clear = true; ui.close_menu() }
        });
        if bg.clicked() && !add_to && !space { self.pn.gsel.clear() }
        if let (true, false, Some(m)) = (bg.drag_started_by(LEFT), space, from) {
            self.pn.gmark = Some(((m - r.min - self.pn.gpan) / self.pn.gz, if add_to { self.pn.gsel.clone() } else { Default::default() }));
        }
        // i menu a comparsa stanno su un altro piano e non contano
        if let Some(m) = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()) {
            if ui.ctx().layer_id_at(m).is_none_or(|l| l.order == egui::Order::Background) { self.pn.gkey = r.contains(m) }
        }
        const W: f32 = 178.;
        const H: f32 = 21.;
        let size = |n: &GNode| vec2(W, 26. + H * (n.geo_in.len() + n.vals.len() + (n.op == GOp::Object) as usize) as f32 + 4.);
        if fit {
            if let Some(b) = g.nodes.iter().map(|n| egui::Rect::from_min_size(pos2(n.pos[0], n.pos[1]), size(n))).reduce(|a, b| a.union(b)) {
                self.pn.gz = ((r.width() - 40.) / b.width()).min((r.height() - 24.) / b.height()).clamp(0.25, 1.);
                self.pn.gpan = r.size() / 2. - b.center().to_vec2() * self.pn.gz;
            }
        }
        let z = self.pn.gz;
        let o = r.min + self.pn.gpan;
        if let Some((op, at)) = add {
            let c = at.unwrap_or((r.center() - o) / z - vec2(80., 40.));
            let n = GNode::new(op, [c.x, c.y]);
            (self.pn.gsel, self.pn.gkey) = ([n.id].into(), true);
            g.nodes.push(n);
        }
        // caselle e menu dentro i nodi seguono l'ingrandimento
        let outer = ui;
        let mut inner = outer.new_child(egui::UiBuilder::new().max_rect(r));
        let ui = &mut inner;
        ui.set_clip_rect(r.intersect(outer.clip_rect()));
        if z != 1. {
            let st = ui.style_mut();
            st.text_styles.values_mut().for_each(|f| f.size *= z);
            let s = &mut st.spacing;
            (s.button_padding, s.interact_size, s.item_spacing) = (s.button_padding * z, s.interact_size * z, s.item_spacing * z);
            (s.icon_width, s.icon_width_inner, s.icon_spacing, s.combo_width) = (s.icon_width * z, s.icon_width_inner * z, s.icon_spacing * z, s.combo_width * z);
        }
        let rect = |n: &GNode| egui::Rect::from_min_size(o + vec2(n.pos[0], n.pos[1]) * z, size(n) * z);
        let outp = |n: &GNode| rect(n).right_top() + vec2(0., 12.) * z;
        let inp = |n: &GNode, i: usize| rect(n).left_top() + vec2(0., 26. + H * (i as f32 + 0.5)) * z;
        let (geo_c, num_c) = (Color32::from_rgb(80, 200, 170), Color32::from_rgb(235, 180, 70));
        let wire = |a: egui::Pos2, b: egui::Pos2, c: Color32| {
            let k = ((b.x - a.x).abs() * 0.5).max(30. * z);
            p.add(egui::epaint::CubicBezierShape::from_points_stroke([a, a + vec2(k, 0.), b - vec2(k, 0.), b], false, Color32::TRANSPARENT, Line::new(2_f32, c)));
        };
        for n in &g.nodes {
            for (i, f) in n.geo_in.iter().chain(&n.num_in).enumerate() {
                if let Some(s) = f.and_then(|f| g.get(f)) { wire(outp(s), inp(n, i), if i < n.geo_in.len() { geo_c } else { num_c }) }
            }
        }
        // primi passi: aggiungere un nodo, poi collegarlo
        let tip = if g.nodes.iter().all(|n| n.op == GOp::Output) { Some("ui.graph_tip_add") } else if g.nodes.iter().any(|n| n.op == GOp::Output && n.geo_in[0].is_none()) { Some("ui.graph_tip_link") } else if g.nodes.iter().any(|n| n.op == GOp::Object && n.object.is_none_or(|i| self.t().doc.node(i).is_none())) { Some("ui.graph_tip_object") } else { None };
        if let Some(t) = tip { p.text(pos2(r.center().x, r.max.y - 18.), Align2::CENTER_CENTER, tr(t), FontId::proportional(13.), Color32::from_gray(190)); }
        let ptr = ui.input(|i| i.pointer.latest_pos());
        let mut del = false;
        let picked = self.graph_picked(&g).len();
        let mut link: Option<(Id, usize)> = None;
        let mut unlink = None;
        let doc_ids: Vec<(Id, String)> = self.t().sel.first().map(|_| self.t().doc.walk().iter().filter(|n| crate::scene::repeatable(&n.0)).map(|n| (n.0.id, n.0.name.clone())).collect()).unwrap_or_default();
        let mark = self.pn.gmark.as_ref().zip(ptr).map(|((a, _), m)| egui::Rect::from_two_pos(o + *a * z, m));
        if let (Some(q), Some((_, base))) = (mark, &self.pn.gmark) {
            let mut s = base.clone();
            s.extend(g.nodes.iter().filter(|n| rect(n).intersects(q)).map(|n| n.id));
            self.pn.gsel = s;
        }
        let mut shift = egui::Vec2::ZERO;
        for k in 0..g.nodes.len() {
            let n = &mut g.nodes[k];
            let sp = nodes::spec(n.op);
            let b = rect(n);
            if !r.expand(300.).intersects(b) { continue }
            let hd = egui::Rect::from_min_size(b.min, vec2(W, 24.) * z);
            let resp = ui.interact(b.intersect(r), ui.id().with(("nodo", n.id)), Sense::click_and_drag());
            if resp.dragged_by(LEFT) && !pan { shift = resp.drag_delta() / z }
            let had = self.pn.gsel.contains(&n.id);
            if resp.clicked() && !space {
                if !add_to { self.pn.gsel.clear() }
                if add_to && had { self.pn.gsel.remove(&n.id); } else { self.pn.gsel.insert(n.id); }
            } else if (resp.drag_started_by(LEFT) && !space || resp.secondary_clicked()) && !had {
                if !add_to { self.pn.gsel.clear() }
                self.pn.gsel.insert(n.id);
            }
            let on = self.pn.gsel.contains(&n.id);
            p.rect(b, 5. * z, Color32::from_gray(62), Line::new(if on { 2. } else { 1_f32 }, if on { Color32::from_rgb(90, 160, 255) } else { Color32::from_gray(28) }), StrokeKind::Middle);
            p.rect_filled(hd, 5. * z, if sp.out_num { Color32::from_rgb(120, 88, 30) } else if n.op == GOp::Output { Color32::from_rgb(130, 50, 60) } else { Color32::from_rgb(36, 98, 86) });
            p.with_clip_rect(hd.intersect(r)).text(hd.left_center() + vec2(10., 0.) * z, Align2::LEFT_CENTER, tr(sp.name), FontId::proportional(12. * z), Color32::WHITE);
            if n.op != GOp::Output {
                let q = hd.right_top() + vec2(0., 12.) * z;
                let resp = ui.interact(egui::Rect::from_center_size(q, vec2(18., 18.) * z.max(0.6)).intersect(r), ui.id().with(("uscita", n.id)), Sense::drag());
                p.circle_filled(q, 5. * z, if sp.out_num { num_c } else { geo_c });
                if resp.drag_started() { self.pn.wire = Some((n.id, sp.out_num)) }
            }
            let ng = n.geo_in.len();
            for i in 0..ng + n.vals.len() {
                let q = b.left_top() + vec2(0., 26. + H * (i as f32 + 0.5)) * z;
                let is_geo = i < ng;
                p.circle_filled(q, 4.5 * z, if is_geo { geo_c } else { num_c });
                let s = ui.interact(egui::Rect::from_center_size(q, vec2(16., 16.) * z).intersect(r), ui.id().with(("ingresso", n.id, i)), Sense::click());
                if s.clicked() { unlink = Some((n.id, i)) }
                if self.pn.wire.is_some_and(|w| w.1 != is_geo) && ptr.is_some_and(|m| m.distance(q) < 14. * z.max(0.7)) { link = Some((n.id, i)); p.circle_stroke(q, 8. * z, Line::new(2_f32, Color32::WHITE)); }
                p.text(q + vec2(10., 0.) * z, Align2::LEFT_CENTER, tr(if is_geo { sp.geo[i] } else { sp.num[i - ng].0 }), FontId::proportional(11. * z), Color32::from_gray(210));
                if !is_geo && n.num_in[i - ng].is_none() {
                    let vr = egui::Rect::from_min_size(pos2(b.max.x - 70. * z, q.y - 9. * z), vec2(62., 18.) * z);
                    if r.contains_rect(vr) {
                        let v = &mut n.vals[i - ng];
                        let opt: Vec<&str> = match (n.op, sp.num[i - ng].0) { (GOp::Boolean, _) => vec![tr("ui.union"), tr("ui.difference"), tr("ui.intersect_short"), tr("ui.exclude_short")], (GOp::Math, "node.operation") => vec!["A + B", "A - B", "A x B", "A / B", tr("ui.sin_a_x_b")], _ => vec![] };
                        if opt.is_empty() { ui.put(vr, egui::DragValue::new(v).speed(0.4).max_decimals(2)); } else {
                            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(vr.expand2(vec2(14., 0.) * z).translate(vec2(-14., 0.) * z)));
                            let k = (*v as usize).min(opt.len() - 1);
                            egui::ComboBox::from_id_salt(("op", n.id)).width(76. * z).selected_text(opt[k]).show_ui(&mut c, |ui| for (j, o) in opt.iter().enumerate() { if ui.selectable_label(j == k, *o).clicked() { *v = j as f64 } });
                        }
                    }
                }
            }
            if n.op == GOp::Object {
                let vr = egui::Rect::from_min_size(b.min + vec2(8., 27.) * z, vec2(W - 16., 20.) * z);
                if r.contains_rect(vr) {
                    let cur = n.object.and_then(|i| doc_ids.iter().find(|d| d.0 == i)).map(|d| d.1.clone()).unwrap_or(tr("ui.choose_object").into());
                    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(vr));
                    egui::ComboBox::from_id_salt(("ogg", n.id)).width((W - 24.) * z).selected_text(cur).show_ui(&mut c, |ui| {
                        // senza spazi: un clic fra due voci chiudeva l'elenco senza scegliere
                        ui.spacing_mut().item_spacing.y = 0.;
                        doc_ids.iter().filter(|d| d.0 != id).for_each(|d| drop(ui.selectable_value(&mut n.object, Some(d.0), &d.1)))
                    });
                }
            }
            // sull'uscita non c'è niente da fare: nessun menu
            if n.op != GOp::Output {
                resp.context_menu(|ui| if ui.button(tr(if picked > 1 { "ui.delete_nodes" } else { "ui.delete_node" })).clicked() { del = true; ui.close_menu() });
            }
        }
        if shift != egui::Vec2::ZERO {
            for n in g.nodes.iter_mut().filter(|n| self.pn.gsel.contains(&n.id)) { n.pos[0] += shift.x; n.pos[1] += shift.y }
        }
        if let Some(q) = mark {
            let c = Color32::from_rgb(90, 160, 255);
            p.rect(q, 0., c.gamma_multiply(0.12), Line::new(1_f32, c), StrokeKind::Middle);
        }
        if !ui.input(|i| i.pointer.primary_down()) { self.pn.gmark = None }
        if let (Some((f, num)), Some(m)) = (self.pn.wire, ptr) {
            if let Some(n) = g.get(f) { wire(outp(n), m, if num { num_c } else { geo_c }) }
        }
        let mut msg = None;
        if ui.input(|i| i.pointer.any_released()) {
            if let (Some((f, _)), Some((t, i))) = (self.pn.wire, link) {
                if g.cycle(f, t) { msg = Some(tr("ui.circular_connection_not_allowed")) } else if let Some(n) = g.nodes.iter_mut().find(|n| n.id == t) {
                    let ng = n.geo_in.len();
                    if i < ng { n.geo_in[i] = Some(f) } else { n.num_in[i - ng] = Some(f) }
                }
            }
            self.pn.wire = None;
        }
        if let Some((t, i)) = unlink { if let Some(n) = g.nodes.iter_mut().find(|n| n.id == t) { let ng = n.geo_in.len(); if i < ng { n.geo_in[i] = None } else { n.num_in[i - ng] = None } } }
        let mut label = "ui.graph";
        if del {
            let v = self.graph_picked(&g);
            v.iter().for_each(|i| g.remove(*i));
            label = if v.len() > 1 { "ui.delete_nodes" } else { "ui.delete_node" };
        }
        if clear {
            g.clear();
            self.pn.gsel.clear();
            label = "ui.graph_clear";
        }
        if let Some(m) = msg { self.say(m) }
        if g != old { self.change(tr(label), |d| d.edit(id, |n| n.kind = Kind::Graph(g))); }
        let _ = Vec2::ZERO;
    }
}
/// Scelta della direzione di scrittura.
pub fn dir_buttons(ui: &mut Ui, d: &mut Dir) {
    for (v, s, h) in [(Dir::Horizontal, "ui.text_horizontal", "ui.text_horizontal_hint"), (Dir::Rl, "ui.text_vertical", "ui.text_vertical_hint"), (Dir::Lr, "ui.text_vertical_lr", "ui.text_vertical_lr_hint")] {
        ui.selectable_value(d, v, tr(s)).on_hover_text(tr(h));
    }
}

/// Punto di domanda con una spiegazione, che appare appena ci passi sopra.
fn question(ui: &mut Ui, text: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(18., 18.), Sense::click());
    let c = Color32::from_gray(if resp.hovered() { 245 } else { 170 });
    ui.painter().circle_stroke(r.center(), 7.5, Line::new(1.2_f32, c));
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "?", FontId::proportional(11.), c);
    if resp.hovered() { resp.show_tooltip_ui(|ui| { ui.set_max_width(330.); ui.label(text); }) }
}

// Stato dell'editor: la cronologia è condivisa fra i documenti della sessione.
#[derive(Clone, Default)]
struct Picker {
    target: Option<egui::Id>,
    seen: Option<Color>,
    recent: Vec<Color>,
    editing: bool,
    large: bool,
    copied: f64,
    hsv: egui::ecolor::Hsva,
    source: Option<Color>,
}
impl Picker {
    fn remember(&mut self, c: Color) {
        self.recent.retain(|v| *v != c);
        self.recent.insert(0, c);
        self.recent.truncate(16);
    }
    fn sync(&mut self, target: egui::Id, c: &Color) {
        if self.target != Some(target) || self.seen.as_ref() != Some(c) {
            if self.editing {
                if let Some(last) = self.seen.take() { self.remember(last) }
            }
            self.editing = false;
            self.target = Some(target);
            self.seen = Some(c.clone());
        }
    }
    fn update(&mut self, old: &Color, c: &Color, busy: bool) {
        if old != c {
            if !self.editing {
                self.remember(old.clone());
            }
            self.editing = true;
            self.seen = Some(c.clone());
        }
        if self.editing && !busy {
            self.remember(c.clone());
            self.editing = false;
        }
    }
    /// Il primo pulsante resta fisso e non occupa un posto nella cronologia.
    fn strip(&self, ui: &mut Ui, c: &mut Color, limit: usize, most: f32) -> bool {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            // Un solo formato per Nessuno e i colori visibili, anche a cronologia parziale.
            let gaps = limit as f32 * ui.spacing().item_spacing.x;
            let side = ((ui.available_width() - gaps) / (limit + 1) as f32).floor().clamp(1., most);
            let size = vec2(side, side);
            let (r, none) = ui.allocate_exact_size(size, Sense::click());
            ui.painter().rect_filled(r, 2., Color32::WHITE);
            let d = r.shrink(1.5);
            ui.painter().line_segment([d.left_bottom(), d.right_top()], Line::new(2_f32, Color32::from_rgb(235, 35, 55)));
            if none.hovered() {
                ui.painter().rect_stroke(r, 2., ui.visuals().selection.stroke, StrokeKind::Inside);
            }
            for v in self.recent.iter().take(limit) {
                let (r, resp) = ui.allocate_exact_size(size, Sense::click());
                ui.painter().rect_filled(r, 2., c32(v));
                if resp.hovered() { ui.painter().rect_stroke(r, 2., Line::new(1_f32, Color32::WHITE), StrokeKind::Inside); }
                if resp.on_hover_text(format!("{} · {}", tr("ui.picker_recent"), color::hex(v))).clicked() { *c = v.clone() }
            }
            none.on_hover_text(tr("ui.none")).clicked()
        }).inner
    }
}

// HSB convenzionale sui canali sRGB, come nei campi RGB e HEX.
fn hsb_pixel(h: f32, s: f32, v: f32) -> Color32 {
    let [r,g,b] = egui::ecolor::rgb_from_hsv((h,s,v)).map(color::b8);
    Color32::from_rgb(r,g,b)
}
fn hsb_area(ui: &mut Ui, picker: &mut Picker, c: &mut Color, height: f32, inline: bool) {
    let h = &mut picker.hsv;
    if picker.source.as_ref() != Some(c) {
        let [r,g,b,_] = color::to_rgba(c);
        let (hue,s,v) = egui::ecolor::hsv_from_rgb([r,g,b]);
        if s > 0.00001 { h.h = hue }
        h.s = s;
        h.v = v;
        picker.source = Some(c.clone());
    }
    let w = ui.available_width();
    let (b, resp) = ui.allocate_exact_size(vec2(w, height), Sense::click_and_drag());
    let (hb, hr) = ui.allocate_exact_size(vec2(w, 14.), Sense::click_and_drag());
    let mut ch = false;
    if let Some(p) = resp.interact_pointer_pos() { h.s = ((p.x - b.min.x) / b.width()).clamp(0., 1.); h.v = 1. - ((p.y - b.min.y) / b.height()).clamp(0., 1.); ch = true }
    if let Some(p) = hr.interact_pointer_pos() { h.h = ((p.x - hb.min.x) / hb.width()).clamp(0., 0.9999); ch = true }
    let mut m = egui::Mesh::default();
    let n = 20;
    for y in 0..=n { for x in 0..=n {
        let (u, v) = (x as f32 / n as f32, y as f32 / n as f32);
        m.colored_vertex(b.min + vec2(u * b.width(), v * b.height()), hsb_pixel(h.h, u, 1. - v));
        if x < n && y < n { let i = y * (n + 1) + x; m.add_triangle(i, i + 1, i + n + 1); m.add_triangle(i + 1, i + n + 1, i + n + 2) }
    } }
    ui.painter().add(m);
    let mut m = egui::Mesh::default();
    for x in 0..=36u32 {
        let u = x as f32 / 36.;
        for v in [0., 1.] { m.colored_vertex(hb.min + vec2(u * hb.width(), v * hb.height()), hsb_pixel(u, 1., 1.)) }
        if x < 36 { let i = x * 2; m.add_triangle(i, i + 1, i + 2); m.add_triangle(i + 1, i + 2, i + 3) }
    }
    ui.painter().add(m);
    ui.painter().circle_stroke(b.min + vec2(h.s * b.width(), (1. - h.v) * b.height()), 6.5, Line::new(1.5_f32, Color32::from_black_alpha(180)));
    ui.painter().circle_stroke(b.min + vec2(h.s * b.width(), (1. - h.v) * b.height()), 5., Line::new(1.8_f32, if h.v > 0.6 { Color32::BLACK } else { Color32::WHITE }));
    let hx = hb.min.x + h.h * hb.width();
    ui.painter().rect_stroke(egui::Rect::from_center_size(pos2(hx, hb.center().y), vec2(5., 16.)), 1., Line::new(1.5_f32, Color32::WHITE), StrokeKind::Middle);
    if inline && resp.double_clicked() { picker.large = true }
    // in un documento CMYK i colori più accesi non si possono stampare: si vede subito quello che si avrà davvero
    let (want, real) = (hsb_pixel(h.h, h.s, h.v), c32(c));
    if want.to_array().iter().zip(real.to_array()).take(3).any(|(a, b)| a.abs_diff(b) > 10) {
        let g = ui.painter().layout_no_wrap("CMYK".into(), FontId::proportional(10.5), Color32::from_gray(235));
        let r = egui::Rect::from_min_size(b.left_bottom() + vec2(5., -23.), vec2(g.size().x + 30., 18.));
        let p = ui.painter();
        p.rect_filled(r, 4., Color32::from_gray(40));
        p.rect(egui::Rect::from_min_size(r.min + vec2(3., 3.), vec2(18., 12.)), 2., Color32::from_rgb(real.r(), real.g(), real.b()), Line::new(1_f32, Color32::from_gray(200)), StrokeKind::Inside);
        p.galley(pos2(r.min.x + 25., r.center().y - g.size().y / 2.), g, Color32::WHITE);
        ui.interact(r, ui.id().with(("stampa", inline)), Sense::hover()).on_hover_text(trf("ui.picker_gamut", &[color::hex(c)]));
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        ui.spacing_mut().interact_size.x = 36.;
        for (label, val, scale, unit) in [("H", &mut h.h, 360., "°"), ("S", &mut h.s, 100., "%"), ("B", &mut h.v, 100., "%")] {
            ui.label(label);
            let mut x = (*val * scale).round();
            if ui.add(egui::DragValue::new(&mut x).range(0. ..=scale).suffix(unit).max_decimals(0)).changed() {
                *val = x / scale;
                ch = true;
            }
        }
        if inline && ui.small_button(format!("↗ {}", tr("ui.expand"))).on_hover_text(tr("ui.picker_expand")).clicked() { picker.large = true }
    });
    if ch {
        let [r,g,b,_] = hsb_pixel(h.h, h.s, h.v).to_array();
        *c = color::native(Color { a: c.a, ..Color::rgb8(r,g,b) });
        picker.source = Some(c.clone());
    }
}

#[cfg(test)]
mod picker_tests {
    use super::*;
    #[test]
    fn hsb_uses_srgb_channels() {
        assert_eq!(hsb_pixel(0., 0., 0.5), Color32::from_rgb(128,128,128));
        assert_eq!(hsb_pixel(0.5, 1., 1.), Color32::from_rgb(0,255,255));
        assert_eq!(hsb_pixel(1., 1., 1.), Color32::RED);
        for rgb in [[56,134,255], [175,45,103], [50,50,50], [0,0,0]] {
            let (h,s,v) = egui::ecolor::hsv_from_rgb(rgb.map(|x| x as f32 / 255.));
            assert_eq!(hsb_pixel(h,s,v).to_array()[..3], rgb);
        }
    }
    #[test]
    fn one_drag_keeps_the_start_and_end_only() {
        let mut p = Picker::default();
        let a = Color::black();
        let b = Color::rgb8(12,98,162);
        let c = Color::white();
        p.sync(egui::Id::new(1), &a);
        p.update(&a,&b,true);
        p.sync(egui::Id::new(1), &b);
        p.update(&b,&c,true);
        p.update(&c,&c,false);
        assert_eq!(p.recent, [c.clone(),a.clone()]);
        p.sync(egui::Id::new(2), &c);
        assert_eq!(p.recent.len(), 2);
    }
    #[test]
    fn recent_colors_are_unique_and_bounded() {
        let mut p = Picker::default();
        for r in 0..22 { p.remember(Color::rgb8(r,0,0)) }
        p.remember(Color::rgb8(9,0,0));
        assert_eq!(p.recent.len(),16);
        assert_eq!(p.recent[0], Color::rgb8(9,0,0));
        assert_eq!(p.recent[15], Color::rgb8(6,0,0));
        assert_eq!(p.recent.iter().filter(|v| **v == p.recent[0]).count(),1);
    }
}
