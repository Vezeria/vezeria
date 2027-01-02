//! Menu contestuale: resta aperto finché non si fa clic altrove e mostra in anteprima ogni comando.
use crate::app::*;
use crate::geom::Op;
use crate::i18n::{keys, tr, trf};
use crate::icons::{self, Tool};
use crate::model::*;
use crate::ops::{self, Al};
use crate::persp;
use egui::{vec2, Color32, Key, Pos2, RichText, Sense};
use kurbo::{Affine, Point, Vec2};
use std::time::{Duration, Instant};

type Run = fn(&mut Doc, &[Id]) -> Result<Vec<Id>, String>;
#[derive(Clone, Copy, PartialEq)]
enum Need { Any, One, Two, Many, Line, Text, Plane, Wall(persp::Side), Holes }
/// Un comando: la stessa funzione serve per l'anteprima e per l'esecuzione, quindi coincidono sempre.
#[derive(Clone, Copy)]
struct Item { key: &'static str, sc: &'static str, need: Need, run: Run }
pub struct Menu {
    at: Pos2,
    many: bool,
    empty: bool,
    /// voce sotto il puntatore e da quando
    hover: Option<(&'static str, Instant)>,
    /// voce già mostrata in anteprima, con l'eventuale motivo per cui non si può applicare
    shown: Option<(&'static str, Option<String>)>,
    /// oggetti prodotti dal comando in anteprima
    result: Vec<Id>,
    /// voce appena applicata: niente anteprima finché il puntatore non la lascia
    quiet: Option<&'static str>,
    rev: u64,
    /// primo fotogramma: il clic che apre il menu non deve anche chiuderlo
    fresh: bool,
    /// forma intermedia scelta: il menu sparisce, sulla tela restano la figura e il suo cursore finché non si accetta
    held: bool,
    /// angolo del cursore sotto la figura
    spot: Option<Pos2>,
    /// solo le voci della prospettiva
    wall: bool,
}
const HALF: &str = "ui.morph_half";
fn keep(s: &[Id]) -> Result<Vec<Id>, String> { Ok(s.to_vec()) }
fn made(o: Option<Id>) -> Result<Vec<Id>, String> { o.map(|i| vec![i]).ok_or(tr("ui.the_operation_failed").into()) }
fn about_center(d: &mut Doc, s: &[Id], m: Affine) -> Result<Vec<Id>, String> {
    if let Some(c) = ops::sel_bounds(d, s).map(|r| r.center().to_vec2()) { ops::transform(d, s, Affine::translate(c) * m * Affine::translate(-c)) }
    keep(s)
}
fn align(d: &mut Doc, s: &[Id], a: Al) -> Result<Vec<Id>, String> {
    ops::align(d, &ops::shapes(d, s), a, None, false);
    keep(s)
}
fn order(d: &mut Doc, s: &[Id], h: u8) -> Result<Vec<Id>, String> { ops::order(d, s, h); keep(s) }
fn joined(d: &mut Doc, s: &[Id]) -> Result<Vec<Id>, String> {
    let (a, b) = ops::nearest_ends(d, &ops::shapes(d, s)).ok_or(tr("ui.join_needs_ends"))?;
    ops::join(d, a, b).map(|i| vec![i]).map_err(|e| tr(e).into())
}
fn morph(d: &mut Doc, s: &[Id]) -> Result<Vec<Id>, String> {
    let [a, b] = ops::shapes(d, s)[..] else { return Err(tr("ui.a_blend_needs_two_different_shapes").into()) };
    let group = [a, b].iter().any(|i| d.node(*i).is_some_and(|n| n.children().is_some()));
    ops::blend(d, a, b, 6).map(|i| vec![i]).ok_or(tr(if group { "ui.morph_group" } else { "ui.a_blend_needs_two_different_shapes" }).into())
}
use Need::*;
const fn i(key: &'static str, sc: &'static str, need: Need, run: Run) -> Item { Item { key, sc, need, run } }
static SHAPES: &[Item] = &[
    i("ui.union", "Ctrl++", Many, |d, s| ops::boolean(d, s, Op::Union).map(|i| vec![i])),
    i("ui.subtract_front", "Ctrl+-", Many, |d, s| ops::boolean(d, s, Op::Difference).map(|i| vec![i])),
    i("ui.subtract_back", "", Many, ops::subtract_below),
    i("ui.intersection", "", Many, |d, s| ops::boolean(d, s, Op::Intersect).map(|i| vec![i])),
    i("ui.exclusion", "", Many, |d, s| ops::boolean(d, s, Op::Xor).map(|i| vec![i])),
    i("ui.divide", "", Many, ops::divide),
    i("ui.trim_overlaps", "", Many, ops::trim),
    i("ui.combine", "Ctrl+K", Many, |d, s| made(ops::combine(d, &ops::shapes(d, s)))),
];
static RELATE: &[Item] = &[
    i("ui.morph_steps", "", Two, morph),
    i("ui.morph_half", "", Two, |d, s| ops::halfway(d, s, 0.5)),
    i("ui.along_line", "", Line, |d, s| ops::along_line(d, s, false)),
    i("ui.along_line_turn", "", Line, |d, s| ops::along_line(d, s, true)),
    i("ui.clip_with_topmost_shape", "Ctrl+7", Many, |d, s| made(ops::group(d, &ops::shapes(d, s), true))),
    i("ui.join_ends", "Ctrl+J", Many, joined),
    i("ui.shared_edge_network", "", Many, |d, s| ops::network(d, &ops::shapes(d, s)).map(|i| vec![i])),
];
static ABOVE: &[Item] = &[
    i("ui.union_above", "", One, |d, s| ops::with_above(d, ops::shapes(d, s)[0], Op::Union).map(|i| vec![i])),
    i("ui.punch_above", "", One, |d, s| ops::with_above(d, ops::shapes(d, s)[0], Op::Difference).map(|i| vec![i])),
];
static SINGLE: &[Item] = &[
    i("ui.convert_to_path", "Ctrl+Shift+C", Any, |d, s| { let v = ops::to_paths(d, s); if v.is_empty() { Err(tr("ui.nothing_to_convert").into()) } else { Ok(v) } }),
    i("ui.expand_appearance_strokes_and_effects", "", Any, |d, s| Ok(ops::expand(d, s))),
    i("ui.break_apart_subpaths", "Ctrl+Shift+K", Any, ops::break_apart),
    i("ui.split_holes", "", Holes, ops::split_holes),
];
const PLANE: [Item; 4] = [
    i("ui.persp_to_left", "", Wall(persp::Side::Left), |d, s| { persp::turn(d, s, persp::Side::Left); keep(s) }),
    i("ui.persp_to_right", "", Wall(persp::Side::Right), |d, s| { persp::turn(d, s, persp::Side::Right); keep(s) }),
    i("ui.persp_to_floor", "", Wall(persp::Side::Floor), |d, s| { persp::turn(d, s, persp::Side::Floor); keep(s) }),
    i("ui.persp_take", "", Plane, |d, s| { persp::lift(d, s); keep(s) }),
];
/// Doppio clic con la Griglia prospettica: una figura piatta ha una voce sola.
static PUT: &[Item] = &[i("ui.persp_put", "", Any, |d, s| if persp::place(d, s) { d.persp.on = true; keep(s) } else { Err(tr("ui.persp_cannot").into()) })];
static PLACED: &[Item] = &PLANE;
static GROUPS: &[Item] = &[
    i("ui.text_flip", "", Text, ops::flip_text),
    i("ui.group", "Ctrl+G", Any, |d, s| made(ops::group(d, s, false))),
    i("ui.ungroup", "Ctrl+Shift+G", Any, |d, s| Ok(ops::ungroup(d, s))),
];
static ORDER: &[Item] = &[
    i("ui.bring_to_front", "Ctrl+Shift+]", Any, |d, s| order(d, s, 3)),
    i("ui.bring_forward", "Ctrl+]", Any, |d, s| order(d, s, 2)),
    i("ui.send_backward", "Ctrl+[", Any, |d, s| order(d, s, 1)),
    i("ui.send_to_back", "Ctrl+Shift+[", Any, |d, s| order(d, s, 0)),
];
static TURN: &[Item] = &[
    i("ui.flip_horizontally", "", Any, |d, s| about_center(d, s, Affine::scale_non_uniform(-1., 1.))),
    i("ui.flip_vertically", "", Any, |d, s| about_center(d, s, Affine::scale_non_uniform(1., -1.))),
    i("ui.rotate_90", "", Any, |d, s| about_center(d, s, Affine::rotate(std::f64::consts::FRAC_PI_2))),
];
static EDIT: &[Item] = &[
    i("ui.duplicate", "Ctrl+D", Any, |d, s| Ok(ops::duplicate(d, s, Vec2::new(12., 12.)))),
    i("ui.delete", "Del", Any, |d, s| { ops::delete(d, s); Ok(vec![]) }),
];
static ALIGN: &[Item] = &[
    i("ui.align_left", "", Many, |d, s| align(d, s, Al::L)),
    i("ui.align_horizontal_centers", "", Many, |d, s| align(d, s, Al::CX)),
    i("ui.align_right", "", Many, |d, s| align(d, s, Al::R)),
    i("ui.align_top", "", Many, |d, s| align(d, s, Al::T)),
    i("ui.align_vertical_centers", "", Many, |d, s| align(d, s, Al::CY)),
    i("ui.align_bottom", "", Many, |d, s| align(d, s, Al::B)),
];

const WIDTH: f32 = 292.;
const NARROW: f32 = 196.;
impl App {
    /// Tasto destro sulla tela: `at` sullo schermo, `q` nel documento.
    pub fn open_menu(&mut self, at: Pos2, q: Point, tol: f64, scr: egui::Rect, to_screen: impl Fn(Point) -> Pos2) {
        self.close_menu();
        let t = self.tab();
        let on_sel = ops::sel_bounds(&t.doc, &t.sel).is_some_and(|r| r.inflate(tol, tol).contains(q));
        // dentro la selezione resta la selezione; fuori si prende l'oggetto sotto il puntatore
        if !on_sel {
            t.sel = ops::hit(&t.doc, q, tol, false).into_iter().collect();
            t.nsel.clear();
        }
        let n = ops::shapes(&t.doc, &t.sel).len();
        let (empty, rev) = (t.sel.is_empty(), t.rev);
        // di fianco alla selezione, se c'è posto: coprirla nasconderebbe l'anteprima
        let mut at = at;
        if let Some(b) = ops::sel_bounds(&t.doc, &t.sel) {
            let (l, r) = (to_screen(Point::new(b.x0, b.y0)).x - 24., to_screen(Point::new(b.x1, b.y0)).x + 34.);
            if r + WIDTH + 24. < scr.right() { at.x = r.max(scr.left()) } else if l - WIDTH - 24. > scr.left() { at.x = l - WIDTH - 24. }
        }
        let need = if empty { 180. } else if n > 1 { 826. } else { 510. } + if persp::placed(&self.t().doc, &self.t().sel).is_empty() { 0. } else { 120. };
        at.y = at.y.min(scr.bottom() - need).max(scr.top() + 6.);
        self.cv.menu = Some(Menu { at, many: n > 1, empty, hover: None, shown: None, result: vec![], quiet: None, rev, fresh: true, held: false, spot: None, wall: false });
        // si parte sempre da metà strada, non da dove era rimasto il cursore l'ultima volta
        self.cv.half = 0.5;
    }
    /// Menu della Griglia prospettica: di fianco alla figura, all'altezza del puntatore, così l'anteprima si vede.
    pub fn open_plane_menu(&mut self, at: Pos2, scr: egui::Rect, to_screen: impl Fn(Point) -> Pos2) {
        self.close_menu();
        let t = self.t();
        let (l, r) = ops::sel_bounds(&t.doc, &t.sel).map_or((at.x, at.x), |b| (to_screen(Point::new(b.x0, b.y0)).x, to_screen(Point::new(b.x1, b.y0)).x));
        let w = NARROW + 24.;
        let x = if r + 24. + w < scr.right() { r + 24. } else if l - 24. - w > scr.left() { l - 24. - w } else { (at.x + 14.).min(scr.right() - w) };
        let at = egui::pos2(x.max(scr.left() + 6.), (at.y - 14.).min(scr.bottom() - 110.).max(scr.top() + 6.));
        let rev = t.rev;
        self.cv.menu = Some(Menu { at, many: false, empty: false, hover: None, shown: None, result: vec![], quiet: None, rev, fresh: true, held: false, spot: None, wall: true });
    }
    pub fn close_menu(&mut self) {
        self.cv.menu = None;
        self.end_preview();
    }
    fn end_preview(&mut self) {
        if self.cv.preview.take().is_some() { self.tab().rev += 1 }
        let r = self.t().rev;
        if let Some(m) = &mut self.cv.menu { (m.shown, m.rev) = (None, r) }
    }
    /// Testo da mostrare sulla tela e oggetti da evidenziare mentre il puntatore è su una voce.
    pub fn preview_info(&self) -> Option<(String, &[Id])> {
        let m = self.cv.menu.as_ref()?;
        let (k, fail) = m.shown.as_ref()?;
        Some(match fail {
            Some(f) => (format!("{}: {f}", tr(k)), &[]),
            None if m.held => (tr("ui.morph_hold").into(), &m.result),
            None => (trf("ui.preview_of", &[tr(k).into()]), &m.result),
        })
    }
    pub fn context_menu(&mut self, ctx: &egui::Context) {
        let Some(m) = &self.cv.menu else { return };
        if m.held { return self.between(ctx) }
        let (at, many, empty, quiet, new, wall) = (m.at, m.many, m.empty, m.quiet, m.fresh, m.wall);
        // una scorciatoia ha cambiato il documento: l'anteprima non vale più
        if m.rev != self.t().rev { self.end_preview() }
        let count = ops::shapes(&self.t().doc, &self.t().sel).len();
        let has = !self.t().sel.is_empty();
        let line = many && ops::guide_line(&self.t().doc, &self.t().sel).is_some();
        let text = self.t().sel.iter().any(|i| self.t().doc.node(*i).is_some_and(|n| matches!(&n.kind, Kind::Text(t) if t.on_path.is_none())));
        let plane = has && !persp::placed(&self.t().doc, &self.t().sel).is_empty();
        let holes = has && ops::holed(&self.t().doc, &self.t().sel);
        let ok = |n: Need| has && match n { Any => true, One => count == 1, Two => count == 2, Many => count > 1, Line => line, Text => text, Plane => plane, Holes => holes, Wall(s) => plane && persp::can_turn(&self.t().doc, &self.t().sel, s) };
        let (mut over, mut run, mut other): (Option<&'static Item>, Option<&'static Item>, Option<u8>) = (None, None, None);
        let scr = ctx.screen_rect();
        let area = egui::Area::new(egui::Id::new("menu_contestuale")).order(egui::Order::Foreground).fixed_pos(at).default_size(vec2(WIDTH + 24., scr.height())).constrain_to(scr.shrink(6.));
        // egui ricorda l'altezza dell'ultimo menu aperto: senza ridarla ogni volta, quello lungo resterebbe schiacciato in quella del corto
        let tall = scr.height() - 28.;
        let r = area.show(ctx, |ui| {
            ui.set_max_height(tall + 16.);
            let mut list = egui::ScrollArea::vertical().max_height(tall);
            // si riapre sempre dall'inizio
            if new { list = list.vertical_scroll_offset(0.) }
            egui::Frame::popup(ui.style()).show(ui, |ui| list.show(ui, |ui| {
                ui.set_width(if wall { NARROW } else { WIDTH });
                ui.spacing_mut().item_spacing.y = 1.;
                if empty {
                    for (i, (k, sc)) in [("ui.paste", "Ctrl+V"), ("ui.select_all", "Ctrl+A"), ("ui.fit_to_window", "Ctrl+0")].into_iter().enumerate() {
                        if row(ui, tr(k), sc, true).clicked() { other = Some(i as u8) }
                    }
                    ui.separator();
                    for (i, (k, sc)) in [("ui.page_resize", "Ctrl+Alt+P"), ("ui.page_crop", ""), ("ui.page_to_drawing", "")].into_iter().enumerate() {
                        if row(ui, tr(k), sc, true).clicked() { other = Some(3 + i as u8) }
                    }
                    return;
                }
                let lists: &[(&str, &'static [Item])] = if wall { if plane { &[("", PLACED)] } else { &[("", PUT)] } } else if many {
                    &[("ui.shapes", SHAPES), ("ui.together", RELATE), ("ui.arrange", GROUPS), ("", ORDER), ("", TURN), ("", EDIT)]
                } else {
                    &[("ui.shapes", ABOVE), ("", SINGLE), ("ui.arrange", GROUPS), ("", ORDER), ("", TURN), ("", EDIT)]
                };
                // chi è in prospettiva ha le sue voci in cima, sotto il loro nome
                let first: &[(&str, &'static [Item])] = if plane && !wall { &[("ui.perspective", PLACED)] } else { &[] };
                for (k, (title, l)) in first.iter().chain(lists).enumerate() {
                    if k > 0 { ui.separator(); }
                    if !title.is_empty() { ui.label(RichText::new(tr(title)).small().weak()); }
                    for x in l.iter().filter(|x| !matches!(x.need, Text | Plane | Wall(_) | Holes) || ok(x.need)) {
                        let r = row(ui, tr(x.key), x.sc, ok(x.need));
                        if r.hovered() && ok(x.need) { over = Some(x) }
                        if r.clicked() { run = Some(x) }
                    }
                    if *title == "ui.together" {
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.;
                            for (k, x) in ALIGN.iter().enumerate() {
                                ui.add_enabled_ui(ok(x.need), |ui| {
                                    let r = icons::button(ui, icons::ALIGN[k], 26., false, tr(x.key));
                                    if r.hovered() && ok(x.need) { over = Some(x) }
                                    if r.clicked() { run = Some(x) }
                                });
                            }
                        });
                    }
                }
            }));
        }).response.rect;

        if run.is_some_and(|x| x.key == "ui.convert_to_path") {
            // si passa ai nodi: il menu aperto li coprirebbe
            self.close_menu();
            return self.convert_to_path();
        }
        if let Some(x) = run.filter(|x| x.key == HALF) {
            // non si applica ancora: prima si sceglie a chi somigliare
            if self.cv.menu.as_ref().is_some_and(|m| m.shown.as_ref().is_none_or(|s| s.0 != HALF)) { self.try_out(x) }
            let fail = self.cv.menu.as_ref().and_then(|m| m.shown.as_ref()?.1.clone());
            match fail { Some(e) => { self.close_menu(); self.say(e) } None => if let Some(m) = &mut self.cv.menu { m.held = true } }
            ctx.request_repaint();
            return;
        }
        if let Some(x) = run {
            self.end_preview();
            let s = self.t().sel.clone();
            let mut d = self.t().doc.clone();
            match self.apply(x, &mut d, &s) {
                Ok(v) => {
                    self.change(tr(x.key), |o| *o = d);
                    let t = self.tab();
                    t.sel = v;
                    t.nsel.clear();
                    self.pn.item = None;
                    self.clean_sel();
                }
                Err(e) => self.say(e),
            }
            if wall { return self.close_menu() }
            let r = self.t().rev;
            if let Some(m) = &mut self.cv.menu { (m.quiet, m.rev) = (Some(x.key), r) }
        } else if let Some(o) = other {
            self.close_menu();
            match o { 0 => self.paste_any(), 1 => self.select_all(), 2 => self.tab().fit = true, 3 => self.open_page_size(), 4 => self.start_page_crop(), _ => self.fit_page(false) }
            return;
        } else {
            let key = over.map(|x| x.key);
            if key != quiet { if let Some(m) = &mut self.cv.menu { m.quiet = None } }
            match over.filter(|x| Some(x.key) != quiet) {
                None => if self.cv.menu.as_ref().is_some_and(|m| m.shown.is_some()) { self.end_preview() },
                Some(x) => {
                    let m = self.cv.menu.as_mut().unwrap();
                    if m.hover.is_none_or(|h| h.0 != x.key) { m.hover = Some((x.key, Instant::now())) }
                    let since = m.hover.unwrap().1.elapsed();
                    if m.shown.as_ref().is_none_or(|s| s.0 != x.key) {
                        // un attimo di attesa: scorrendo il menu non si calcola ogni voce
                        if since < Duration::from_millis(70) { ctx.request_repaint_after(Duration::from_millis(75)) } else { self.try_out(x) }
                    }
                }
            }
            if over.is_none() { if let Some(m) = &mut self.cv.menu { m.hover = None } }
        }
        let fresh = self.cv.menu.as_mut().is_some_and(|m| std::mem::take(&mut m.fresh));
        let away = !fresh && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p)));
        if away || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) || self.modal_open() { self.close_menu() }
    }
    /// Cursore sotto la forma intermedia: appare dopo il clic sulla voce, non mentre la si guarda in anteprima.
    fn between(&mut self, ctx: &egui::Context) {
        let rev = self.t().rev;
        let Some(m) = &self.cv.menu else { return };
        let on = m.rev == rev && matches!(&m.shown, Some((k, None)) if *k == HALF);
        let fig = self.cv.preview.as_ref().filter(|_| on).and_then(|d| ops::sel_bounds(d, &m.result));
        // una scorciatoia ha cambiato il documento, o non c'è più niente da mostrare
        let Some(fig) = fig else { return self.close_menu() };
        let (t, r) = (self.t(), self.cv.area);
        let y = |y: f64| (y * t.zoom + t.pan.y) as f32 + r.min.y;
        let (x, top, bottom) = ((fig.center().x * t.zoom + t.pan.x) as f32 + r.min.x, y(fig.y0), y(fig.y1));
        const W: f32 = 292.;
        const H: f32 = 40.;
        // sotto la figura; sopra se lì non ci sta
        let y = if bottom + 14. + H < r.bottom() || top - 14. - H < r.top() { bottom + 14. } else { top - 14. - H };
        let goal = egui::pos2((x - W / 2.).min(r.right() - W - 6.).max(r.left() + 6.), y.min(r.bottom() - H - 6.).max(r.top() + 6.));
        let spot = m.spot.unwrap_or(goal);
        let (was, mut half) = (self.cv.half * 100., self.cv.half * 100.);
        // l'Invio che conferma un numero scritto a mano non accetta anche la forma
        let typing = ctx.wants_keyboard_input();
        let mut yes = false;
        let a = egui::Area::new(egui::Id::new("forma_intermedia")).order(egui::Order::Foreground).fixed_pos(spot).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| ui.horizontal(|ui| {
                ui.spacing_mut().slider_width = 168.;
                let r = ui.add(egui::Slider::new(&mut half, 0.0..=100.).smart_aim(false).fixed_decimals(0).suffix("%"));
                // il cursore di egui ascolta solo il trascinamento: il doppio clic si legge da qui
                let two = ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary) && i.pointer.interact_pos().is_some_and(|p| r.rect.contains(p) && p.x < r.rect.left() + 168.));
                if two { half = 50. }
                yes = ui.add(egui::Button::new(RichText::new(tr("ui.morph_accept")).color(Color32::WHITE)).fill(Color32::from_rgb(38, 132, 255))).clicked();
            }));
        });
        // tenendo premuto il cursore, anche senza muoverlo, la barra non deve spostarsi: scivolando sotto il puntatore cambierebbe valore da sola
        let held = ctx.input(|i| i.pointer.any_down() && i.pointer.press_origin().is_some_and(|p| a.response.rect.contains(p)));
        // mentre si trascina il cursore resta fermo sotto il puntatore; poi raggiunge la figura
        let step = if held { 0. } else { 1. - (-18. * ctx.input(|i| i.stable_dt)).exp() };
        let next = spot + (goal - spot) * step;
        if !held && (goal - next).length() > 0.5 { ctx.request_repaint() }
        if let Some(m) = &mut self.cv.menu { m.spot = Some(if (goal - next).length() > 0.5 { next } else { goal }) }
        let half_item = RELATE.iter().find(|x| x.key == HALF).unwrap();
        if half != was { self.cv.half = half / 100.; self.try_out(half_item) }
        let (enter, esc) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::Enter), i.consume_key(egui::Modifiers::NONE, Key::Escape)));
        if yes || enter && !typing {
            self.close_menu();
            let s = self.t().sel.clone();
            let mut d = self.t().doc.clone();
            match self.apply(half_item, &mut d, &s) {
                Ok(v) => {
                    self.change(tr(HALF), |o| *o = d);
                    let t = self.tab();
                    t.sel = v;
                    t.nsel.clear();
                    self.pn.item = None;
                    self.clean_sel();
                }
                Err(e) => self.say(e),
            }
            return;
        }
        // un clic altrove annulla: le due forme non sono mai state toccate
        let away = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !a.response.rect.contains(p)));
        if away || esc || self.modal_open() { self.close_menu() }
    }
    fn apply(&self, x: &Item, d: &mut Doc, s: &[Id]) -> Result<Vec<Id>, String> {
        if x.key == HALF { ops::halfway(d, s, self.cv.half) } else { (x.run)(d, s) }
    }
    fn try_out(&mut self, x: &'static Item) {
        self.end_preview();
        let s = self.t().sel.clone();
        // su selezioni enormi il calcolo fermerebbe la finestra
        let mut result = vec![];
        let fail = if s.len() > 400 { Some(tr("ui.preview_too_large").to_string()) } else {
            let mut d = self.t().doc.clone();
            match self.apply(x, &mut d, &s) {
                Ok(v) => {
                    ops::settle(&mut d, &v);
                    result = v;
                    self.cv.preview = Some(d);
                    self.tab().rev += 1;
                    None
                }
                Err(e) => Some(e),
            }
        };
        let r = self.t().rev;
        if let Some(m) = &mut self.cv.menu { (m.shown, m.result, m.rev) = (Some((x.key, fail)), result, r) }
    }
    pub fn menu_allowed(&self) -> bool {
        self.cv.idle() && !matches!(self.tool, Tool::Hand | Tool::Decorate)
    }
}
fn row(ui: &mut egui::Ui, text: &str, sc: &str, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.), if on { Sense::click() } else { Sense::hover() });
    let hot = on && resp.hovered();
    if hot { ui.painter().rect_filled(r, 3., Color32::from_rgb(28, 88, 168)); }
    let c = if !on { Color32::from_gray(105) } else if hot { Color32::WHITE } else { Color32::from_gray(220) };
    let f = egui::TextStyle::Button.resolve(ui.style());
    let k = ui.painter().text(r.right_center() - vec2(8., 0.), egui::Align2::RIGHT_CENTER, keys(sc), f.clone(), if hot { c } else { Color32::from_gray(if on { 140 } else { 90 }) });
    let g = ui.painter().layout(text.to_string(), f, c, (k.left() - r.left() - 14.).max(40.));
    ui.painter().with_clip_rect(r).galley(r.left_center() + vec2(8., -g.size().y / 2.), g, c);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, on, text));
    resp
}
