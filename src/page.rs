//! Pagina: ridimensiona, cambia risoluzione, ritaglia, adatta alla selezione o al disegno.
use crate::app::*;
use crate::constraints::CKind;
use crate::dialogs::{actions, field, modal, NewDoc, ACCENT, MM, PRESETS};
use crate::i18n::{tr, trf};
use crate::icons::{self, Tool};
use crate::model::*;
use crate::ops;
use crate::scene::{self, Cmd};
use egui::{vec2, Align, Button, Color32, Context, Layout, RichText, Ui};
use kurbo::{Affine, Point, Rect, Vec2};

/// Ingombro di ciò che si vede davvero: contorni, sfocature e ombre compresi, parti ritagliate escluse.
pub fn visible_bounds(d: &Doc, ids: &[Id]) -> Option<Rect> {
    fn rec(c: &[Cmd]) -> Option<Rect> {
        let mut r: Option<Rect> = None;
        let mut i = 0;
        while i < c.len() {
            let b = match &c[i] {
                Cmd::Draw(k) => Some(k.xf.transform_rect_bbox(k.bb)),
                Cmd::Push(l) => {
                    let e = scene::matching(c, i);
                    let mut b = rec(&c[i + 1..e.min(c.len())]);
                    i = e;
                    if let (Some(q), Some((p, _, xf))) = (b, &l.clip) {
                        let k = q.intersect(path_bbox(&(*xf * (**p).clone())));
                        b = (k.width() > 0. && k.height() > 0.).then_some(k);
                    }
                    b.map(|b| {
                        let b = b.inflate(l.blur * 2.5, l.blur * 2.5);
                        match &l.shadow { Some(s) => b.union((b + Vec2::new(s.dx, s.dy)).inflate(s.blur * 2.5, s.blur * 2.5)), None => b }
                    })
                }
                Cmd::Pop => None,
            };
            if let Some(b) = b.filter(|b| b.is_finite()) { r = Some(r.map_or(b, |r| r.union(b))) }
            i += 1;
        }
        r
    }
    let cache = scene::Cache::default();
    let cx = scene::Ctx::new(d, 1., Default::default(), &cache);
    let mut c = vec![];
    for id in ops::tops(d, ids) {
        if let Some((n, p)) = d.find(id) { cx.emit(n, p, &mut c, 0) }
    }
    rec(&c)
}
fn everything(d: &Doc) -> Vec<Id> { d.layers.iter().filter(|l| l.visible).filter_map(|l| l.children()).flatten().map(|n| n.id).collect() }
/// Bordi interi: una pagina a metà pixel uscirebbe con il bordo sfumato.
fn whole(r: Rect) -> Option<Rect> { (r.width() > 1e-6 || r.height() > 1e-6).then(|| { let r = Rect::new((r.x0 + 0.02).floor(), (r.y0 + 0.02).floor(), (r.x1 - 0.02).ceil(), (r.y1 - 0.02).ceil()); Rect::new(r.x0, r.y0, r.x1.max(r.x0 + 1.), r.y1.max(r.y0 + 1.)) }) }
/// Oggetti che stanno su una pagina; con una sola pagina, tutti.
fn content(d: &Doc, page: usize) -> Vec<Id> {
    let all: Vec<Id> = d.layers.iter().filter_map(|l| l.children()).flatten().map(|n| n.id).collect();
    if d.boards.len() < 2 { return all }
    all.into_iter().filter(|i| {
        let Some(c) = ops::world_bounds(d, *i).map(|b| b.center()) else { return false };
        // appartiene alla pagina che contiene il suo centro, o alla più vicina
        let far = |r: Rect| Vec2::new((r.x0 - c.x).max(c.x - r.x1).max(0.), (r.y0 - c.y).max(c.y - r.y1).max(0.)).hypot2();
        (0..d.boards.len()).min_by(|a, b| far(d.boards[*a].rect).total_cmp(&far(d.boards[*b].rect))) == Some(page)
    }).collect()
}
fn scale_content(d: &mut Doc, ids: &[Id], m: Affine, all: bool) {
    ops::transform(d, ids, m);
    let c = m.as_coeffs();
    if (c[0] - c[3]).abs() < 1e-9 {
        for k in &mut d.constraints {
            match &mut k.kind {
                CKind::Fixed(r, p) if ids.contains(&r.node) => *p = m * *p,
                CKind::Distance(r, _, v) if ids.contains(&r.node) => *v *= c[0],
                CKind::Radius(i, v) if ids.contains(i) => *v *= c[0],
                _ => {}
            }
        }
    }
    if all {
        d.guides.iter_mut().for_each(|(vert, g)| *g = if *vert { (m * Point::new(*g, 0.)).x } else { (m * Point::new(0., *g)).y });
        for p in [&mut d.persp.left, &mut d.persp.right, &mut d.persp.origin] { *p = m * *p }
    }
}
/// `anchor`: 0, 0.5 o 1 per asse, il punto della pagina che resta fermo.
pub fn resize(d: &mut Doc, page: usize, w: f64, h: f64, anchor: (f64, f64), scale: bool) {
    let r = d.boards[page].rect;
    let (x, y) = (r.x0 + (r.width() - w) * anchor.0, r.y0 + (r.height() - h) * anchor.1);
    // scalando insieme il disegno conta solo la proporzione: l'angolo resta dov'era
    let to = if scale { Rect::new(r.x0, r.y0, r.x0 + w, r.y0 + h) } else { Rect::new(x, y, x + w, y + h) };
    if scale {
        let ids = content(d, page);
        let m = Affine::translate(r.origin().to_vec2()) * Affine::scale_non_uniform(w / r.width(), h / r.height()) * Affine::translate(-r.origin().to_vec2());
        scale_content(d, &ids, m, d.boards.len() == 1);
    }
    d.boards[page].rect = to;
}
/// Cambia i punti per pollice. Con `keep_pixels` cambia invece la misura di stampa: pagine e disegno si scalano.
pub fn set_ppi(d: &mut Doc, ppi: f64, keep_pixels: bool) {
    if keep_pixels {
        let k = d.ppi / ppi;
        let ids: Vec<Id> = d.layers.iter().filter_map(|l| l.children()).flatten().map(|n| n.id).collect();
        scale_content(d, &ids, Affine::scale(k), true);
        d.boards.iter_mut().for_each(|b| b.rect = b.rect.scale_from_origin(k));
        d.grid *= k;
    }
    d.ppi = ppi;
}
/// Elimina gli oggetti che non toccano nessuna pagina, abbondanza compresa.
/// `locked`: anche quelli bloccati, per l'esportazione.
pub fn drop_outside(d: &mut Doc, locked: bool) -> usize {
    let pages: Vec<Rect> = d.boards.iter().map(|b| b.rect.inflate(d.bleed, d.bleed)).collect();
    let ids: Vec<Id> = d.layers.iter().filter(|l| locked || !l.locked).filter_map(|l| l.children()).flatten().filter(|n| (locked || !n.locked) && n.visible).map(|n| n.id).filter(|i| {
        visible_bounds(d, &[*i]).is_some_and(|b| !pages.iter().any(|p| b.x0 < p.x1 && b.x1 > p.x0 && b.y0 < p.y1 && b.y1 > p.y0))
    }).collect();
    // un oggetto usato altrove (clone, guida di un testo) serve ancora
    let used = |i: &Id| d.walk().iter().any(|(n, _)| match &n.kind { Kind::Clone(o) => o == i, Kind::Text(t) => t.on_path == Some(*i), _ => false });
    let ids: Vec<Id> = ids.into_iter().filter(|i| !used(i)).collect();
    ids.iter().for_each(|i| drop(d.remove(*i)));
    ids.len()
}
/// Scrive nel PNG i punti per pollice, così i programmi di stampa lo aprono nella misura giusta.
pub fn png_with_ppi(b: Vec<u8>, ppi: f64) -> Vec<u8> {
    // dopo la firma (8 byte) c'è sempre IHDR (25 byte)
    if b.len() < 33 { return b }
    let m = (ppi / 0.0254).round() as u32;
    let mut c = b"pHYs".to_vec();
    c.extend(m.to_be_bytes());
    c.extend(m.to_be_bytes());
    c.push(1);
    let mut crc = flate2::Crc::new();
    crc.update(&c);
    [&b[..33], &9u32.to_be_bytes(), &c, &crc.sum().to_be_bytes(), &b[33..]].concat()
}

#[derive(Clone)]
pub enum PageDlg {
    Size { page: usize, name: Option<String>, w: f64, h: f64, from: (f64, f64), unit: usize, ratio: bool, scale: bool, anchor: (f64, f64) },
    Res { ppi: f64, from: f64, size: (f64, f64), keep_pixels: bool },
}
fn choice(ui: &mut Ui, on: bool, text: &str) -> bool {
    let b = Button::new(RichText::new(text).color(if on { Color32::WHITE } else { Color32::from_gray(222) })).fill(if on { ACCENT } else { Color32::from_gray(74) }).min_size(vec2(56., 24.));
    ui.add(b).clicked()
}
fn label(ui: &mut Ui, s: &str) {
    ui.allocate_ui_with_layout(vec2(96., 24.), Layout::left_to_right(Align::Center), |ui| { ui.set_min_width(96.); ui.label(s) });
}
impl App {
    /// Pagina su cui agire: quella della selezione, quella scelta con lo strumento Tavole o quella al centro della vista.
    pub fn page(&self) -> usize {
        let (d, sel) = (&self.t().doc, &self.t().sel);
        let at = |p: Point| d.boards.iter().rposition(|b| b.rect.contains(p));
        if self.tool == Tool::Board && self.cv.board < d.boards.len() { return self.cv.board }
        ops::sel_bounds(d, sel).and_then(|r| at(r.center())).or(at(self.cv.center)).unwrap_or(0)
    }
    pub fn open_page_size(&mut self) {
        let i = self.page();
        let d = &self.t().doc;
        let (w, h) = (d.boards[i].rect.width(), d.boards[i].rect.height());
        let name = (d.boards.len() > 1).then(|| d.boards[i].name.clone());
        self.page_dlg = Some(PageDlg::Size { page: i, name, w, h, from: (w, h), unit: NewDoc::last().unit, ratio: false, scale: false, anchor: (0.5, 0.5) });
    }
    pub fn open_page_res(&mut self) {
        let i = self.page();
        let d = &self.t().doc;
        self.page_dlg = Some(PageDlg::Res { ppi: d.ppi, from: d.ppi, size: (d.boards[i].rect.width(), d.boards[i].rect.height()), keep_pixels: false });
    }
    pub fn start_page_crop(&mut self) {
        self.cv.board = self.page();
        self.set_tool(Tool::Board);
        self.cv.page_crop = true;
        self.say(tr("ui.page_crop_hint"));
    }
    pub fn fit_page(&mut self, to_sel: bool) {
        let i = self.page();
        let ids = if to_sel { self.t().sel.clone() } else { everything(&self.t().doc) };
        // con più pagine "il disegno" è quello della pagina scelta
        let ids = if to_sel { ids } else { let c = content(&self.t().doc, i); ids.into_iter().filter(|i| c.contains(i)).collect() };
        let Some(r) = visible_bounds(&self.t().doc, &ids).and_then(whole) else { return self.say(tr(if to_sel { "ui.select_an_object_first" } else { "ui.page_nothing_to_fit" })) };
        self.change(tr(if to_sel { "ui.page_to_selection" } else { "ui.page_to_drawing" }), |d| d.boards[i].rect = r);
        self.tab().fit = true;
    }
    pub fn clean_outside(&mut self) {
        let mut d = self.t().doc.clone();
        let n = drop_outside(&mut d, false);
        if n > 0 { self.change(tr("ui.page_drop_outside"), |x| *x = d) }
        self.say(trf("ui.page_dropped", &[n.to_string()]));
    }
    pub fn page_menu(&mut self, ui: &mut Ui, mut it: impl FnMut(&mut Ui, &str, &str) -> bool) {
        if it(ui, tr("ui.page_resize"), "Ctrl+Alt+P") { self.open_page_size() }
        if it(ui, tr("ui.page_resolution"), "") { self.open_page_res() }
        if it(ui, tr("ui.page_crop"), "") { self.start_page_crop() }
        let has = !self.t().sel.is_empty();
        if ui.add_enabled_ui(has, |ui| it(ui, tr("ui.page_to_selection"), "Ctrl+Shift+R")).inner { self.fit_page(true) }
        if it(ui, tr("ui.page_to_drawing"), "") { self.fit_page(false) }
        if it(ui, tr("ui.page_drop_outside"), "") { self.clean_outside() }
    }
    pub fn page_window(&mut self, ctx: &Context) {
        let Some(mut p) = self.page_dlg.take() else { return };
        let (mut ok, mut no) = (false, false);
        let title = match &p { PageDlg::Size { .. } => tr("ui.page_resize_title"), PageDlg::Res { .. } => tr("ui.page_resolution_title") };
        let width = if matches!(p, PageDlg::Res { .. }) { 480. } else { 430. };
        let x = modal(ctx, "pagina", title, width, |ui| match &mut p {
            PageDlg::Size { name, w, h, from, unit, ratio, scale, anchor, .. } => {
                if let Some(n) = name { ui.weak(n.as_str()); }
                let units = ["px", "mm", tr("ui.inches")];
                let f = [1., MM, 96.][*unit];
                ui.horizontal(|ui| {
                    label(ui, tr("ui.page_format"));
                    ui.spacing_mut().interact_size.y = 24.;
                    let near = |a: f64, b: f64| (a - b).abs() < 0.2;
                    let cur = PRESETS.iter().find(|q| { let (a, b) = q.px(); (near(*w, a) && near(*h, b)) || (near(*w, b) && near(*h, a)) });
                    egui::ComboBox::from_id_salt("formato").width(150.).selected_text(cur.map_or(tr("ui.page_custom"), |q| tr(q.key))).show_ui(ui, |ui| for q in &PRESETS {
                        if ui.selectable_label(false, tr(q.key)).clicked() {
                            let (a, b) = q.px();
                            // il verso della pagina resta quello di adesso
                            (*w, *h) = if (*w > *h) == (a > b) { (a, b) } else { (b, a) };
                            (*unit, *ratio) = (q.print as usize, false);
                        }
                    });
                    egui::ComboBox::from_id_salt("unita_pagina").width(76.).selected_text(units[*unit]).show_ui(ui, |ui| for (i, n) in units.iter().enumerate() { ui.selectable_value(unit, i, *n); });
                });
                let dec = [0, 1, 3][*unit];
                for (i, n) in ["ui.width", "ui.height"].into_iter().enumerate() {
                    ui.horizontal(|ui| {
                        label(ui, tr(n));
                        let mut v = if i == 0 { *w } else { *h } / f;
                        if field(ui, 150., true, egui::DragValue::new(&mut v).range(1. / f..=200_000. / f).min_decimals(dec.min(1)).max_decimals(dec.max(2)).speed(1. / f.sqrt())) {
                            let v = v * f;
                            if i == 0 { if *ratio { *h = v * from.1 / from.0 } *w = v } else { if *ratio { *w = v * from.0 / from.1 } *h = v }
                        }
                        if i == 1 && icons::button(ui, icons::SWAP, 24., false, tr("ui.swap_orientation")).clicked() { std::mem::swap(w, h); *ratio = false }
                    });
                }
                if ui.checkbox(ratio, tr("ui.page_keep_ratio")).changed() && *ratio { *h = *w * from.1 / from.0 }
                ui.separator();
                ui.horizontal(|ui| {
                    label(ui, tr("ui.page_drawing"));
                    ui.spacing_mut().item_spacing.x = 4.;
                    if choice(ui, !*scale, tr("ui.page_leave")) { *scale = false }
                    if choice(ui, *scale, tr("ui.page_scale")) { *scale = true }
                });
                {
                    // resta al suo posto anche quando non serve: la finestra non cambia altezza
                    let stretch = *scale && ((*w / from.0) / (*h / from.1) - 1.).abs() > 0.002;
                    ui.add_enabled_ui(!*scale, |ui| ui.horizontal(|ui| {
                        label(ui, tr("ui.page_anchor"));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = vec2(3., 3.);
                            for y in [0., 0.5, 1.] { ui.horizontal(|ui| for x in [0., 0.5, 1.] {
                                let on = *anchor == (x, y);
                                if ui.add(Button::new("").fill(if on { ACCENT } else { Color32::from_gray(74) }).min_size(vec2(22., 22.))).clicked() { *anchor = (x, y) }
                            }); }
                        });
                        let t = if stretch { RichText::new(tr("ui.page_will_stretch")).color(Color32::from_rgb(255, 190, 90)) } else { RichText::new(tr("ui.page_anchor_hint")).weak() };
                        ui.add(egui::Label::new(t).wrap());
                    }));
                }
                (ok, no) = actions(ui, tr("ui.page_apply"), *w >= 1. && *h >= 1.);
            }
            PageDlg::Res { ppi, from, size, keep_pixels } => {
                ui.horizontal(|ui| {
                    label(ui, tr("ui.page_ppi"));
                    field(ui, 90., true, egui::DragValue::new(ppi).range(10. ..=2400.).speed(1.).max_decimals(1));
                    ui.spacing_mut().item_spacing.x = 4.;
                    for v in [72., 96., 150., 300.] { if choice(ui, *ppi == v, &format!("{v}")) { *ppi = v } }
                });
                ui.radio_value(keep_pixels, false, tr("ui.page_keep_size"));
                ui.radio_value(keep_pixels, true, tr("ui.page_keep_pixels"));
                ui.separator();
                let k = if *keep_pixels { *from / *ppi } else { 1. };
                let (w, h) = (size.0 * k, size.1 * k);
                ui.label(trf("ui.page_result", &[format!("{:.0}", w / 96. * *ppi), format!("{:.0}", h / 96. * *ppi), format!("{:.1}", w / MM), format!("{:.1}", h / MM)]));
                ui.add(egui::Label::new(RichText::new(tr("ui.page_ppi_hint")).weak()).wrap());
                (ok, no) = actions(ui, tr("ui.page_apply"), true);
            }
        });
        if ok {
            match p {
                PageDlg::Size { page, w, h, from, scale, anchor, .. } => if (w, h) != from {
                    self.change(tr("ui.page_resize_title"), |d| resize(d, page, w, h, anchor, scale));
                    self.tab().fit = true;
                },
                PageDlg::Res { ppi, from, keep_pixels, .. } => if ppi != from {
                    self.change(tr("ui.page_resolution_title"), |d| set_ppi(d, ppi, keep_pixels));
                    if keep_pixels { self.tab().fit = true }
                },
            }
        } else if !no && !x { self.page_dlg = Some(p) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    fn rect(x: f64, y: f64, w: f64, h: f64, s: Style) -> Node { Node::new("r", Kind::Rect { x, y, w, h, r: 0. }, s) }
    fn black() -> AppItem { AppItem::fill(Paint::Solid(Color::black())) }
    fn doc() -> (Doc, Vec<Id>) {
        let mut d = Doc::new(200., 100.);
        let l = d.layers[0].id;
        let a = ops::add(&mut d, l, rect(20., 20., 40., 30., vec![black(), AppItem::stroke(Stroke::new(Color::black(), 10.))]));
        let mut c = Node::new("c", Kind::Clone(a), vec![]);
        c.xf = Affine::translate((100., 0.));
        let c = ops::add(&mut d, l, c);
        (d, vec![a, c])
    }
    #[test]
    fn page_sizes() {
        let (mut d, ids) = doc();
        // il contorno conta: 5 di spessore verso l'esterno
        assert_eq!(visible_bounds(&d, &ids[..1]).and_then(whole), Some(Rect::new(15., 15., 65., 55.)));
        assert_eq!(visible_bounds(&d, &ids).and_then(whole), Some(Rect::new(15., 15., 165., 55.)));
        let same = d.layers.clone();
        resize(&mut d, 0, 300., 100., (1., 0.), false);
        assert!(d.boards[0].rect == Rect::new(-100., 0., 200., 100.) && d.layers == same);
        let (mut d, ids) = doc();
        d.guides = vec![(true, 50.), (false, 50.)];
        resize(&mut d, 0, 400., 200., (0.5, 0.5), true);
        assert_eq!(d.boards[0].rect, Rect::new(0., 0., 400., 200.));
        assert_eq!(d.guides, [(true, 100.), (false, 100.)]);
        // anche il clone raddoppia una volta sola
        assert_eq!(visible_bounds(&d, &ids).and_then(whole), Some(Rect::new(30., 30., 330., 110.)));
        // risoluzione: stessa misura, oppure stessi pixel
        let (mut d, ids) = doc();
        set_ppi(&mut d, 192., false);
        assert!(d.ppi == 192. && d.boards[0].rect.width() == 200.);
        set_ppi(&mut d, 384., true);
        assert_eq!((d.boards[0].rect.width(), visible_bounds(&d, &ids[..1]).unwrap().width()), (100., 25.));
    }
    #[test]
    fn page_cleanup_and_ppi() {
        let (mut d, ids) = doc();
        let l = d.layers[0].id;
        ops::add(&mut d, l, rect(500., 0., 10., 10., vec![black()]));
        ops::add(&mut d, l, rect(195., 0., 100., 10., vec![black()]));
        // l'originale di un clone resta anche se è fuori
        d.boards[0].rect = Rect::new(90., 0., 200., 100.);
        assert_eq!(drop_outside(&mut d, false), 1);
        assert!(d.node(ids[0]).is_some());
        // un ritaglio nasconde ciò che sporge
        let mut g = Node::group("g", vec![Arc::new(rect(0., 0., 1000., 1000., vec![black()])), Arc::new(rect(10., 10., 20., 20., vec![black()]))], false);
        if let Kind::Group { clip, .. } = &mut g.kind { *clip = true }
        let g = ops::add(&mut d, l, g);
        assert_eq!(visible_bounds(&d, &[g]), Some(Rect::new(10., 10., 30., 30.)));
        let p = tiny_skia::Pixmap::new(3, 2).unwrap().encode_png().unwrap();
        let q = png_with_ppi(p.clone(), 300.);
        assert_eq!(q.len(), p.len() + 21);
        assert!(image::load_from_memory(&q).is_ok() && q.windows(8).any(|w| w == [b'p', b'H', b'Y', b's', 0, 0, 0x2e, 0x23]));
    }
}
