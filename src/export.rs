//! "Esporta come…": un'unica finestra per tutti i formati, con preset rapidi.
use crate::app::*;
use crate::color;
use crate::dialogs::{actions, field, modal, ACCENT, MM};
use crate::i18n::{tr, trf};
use crate::model::*;
use crate::svg_out::SvgOpts;
use crate::{page, pdf, raster, scene, svg_out};
use egui::{vec2, Align, Button, Color32, Context, FontId, Layout, RichText, Sense, Ui};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fmt { Svg, Pdf, Png, Jpg, WebP, Ai }
const FMTS: [(Fmt, &str); 6] = [(Fmt::Svg, "SVG"), (Fmt::Pdf, "PDF"), (Fmt::Png, "PNG"), (Fmt::Jpg, "JPG"), (Fmt::WebP, "WebP"), (Fmt::Ai, "AI")];
#[derive(Clone, PartialEq, Debug)]
pub struct Export {
    pub fmt: Fmt,
    pub images: bool,
    /// riduce le immagini alla misura a cui si vedono
    pub shrink: bool,
    /// toglie gli oggetti che non toccano la pagina
    pub trim: bool,
    /// SVG: 0 leggibile, 1 compatto, 2 compresso (.svgz)
    pub pack: u8,
    /// SVG: dati per riaprirlo in Vezeria con vincoli, effetti e testo modificabile
    pub data: bool,
    pub hidden: bool,
    pub ppi: f64,
    pub white: bool,
    pub quality: u8,
    /// PNG: più lento ma più piccolo, senza perdita
    pub best: bool,
    pub cmyk: bool,
    pub marks: bool,
    pub bleed: f64,
    /// solo la pagina scelta
    pub one: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Preset { Web, Print, Source }
impl Export {
    fn base(d: &Doc) -> Export {
        Export { fmt: Fmt::Svg, images: true, shrink: false, trim: false, pack: 0, data: false, hidden: false, ppi: if d.ppi == 96. { 192. } else { d.ppi }, white: false, quality: 85, best: true, cmyk: true, marks: false, bleed: d.bleed, one: false }
    }
    fn preset(&self, p: Preset, d: &Doc) -> Export {
        let b = Export { one: self.one, ..Export::base(d) };
        match p {
            Preset::Web => Export { fmt: Fmt::Svg, pack: 1, shrink: true, trim: true, ..b },
            Preset::Print => Export { fmt: Fmt::Pdf, marks: true, bleed: if d.bleed > 0. { d.bleed } else { 3. * MM }, ..b },
            Preset::Source => Export { fmt: Fmt::Svg, data: true, hidden: true, ..b },
        }
    }
    /// Le scelte tornano com'erano la volta dopo; pagina e abbondanza dipendono dal documento.
    fn last(d: &Doc) -> Export {
        let b = Export::base(d);
        let Some(v) = crate::i18n::setting("export_as").map(|s| s.split(' ').map(|v| v.parse::<f64>().unwrap_or(-1.)).collect::<Vec<_>>()) else { return b.preset(Preset::Web, d) };
        if v.len() != 14 || v.iter().any(|v| !v.is_finite() || *v < 0.) { return b.preset(Preset::Web, d) }
        let f = |i: usize| v[i] > 0.;
        Export { fmt: FMTS[(v[0] as usize).min(5)].0, images: f(1), shrink: f(2), trim: f(3), pack: (v[4] as u8).min(2), data: f(5), hidden: f(6), ppi: v[7].clamp(10., 2400.), white: f(8), quality: (v[9] as u8).clamp(10, 100), best: f(10), cmyk: f(11), marks: f(12), bleed: if d.bleed > 0. { d.bleed } else { v[13].min(50. * MM) }, one: false }
    }
    fn remember(&self) {
        let i = FMTS.iter().position(|f| f.0 == self.fmt).unwrap_or(0);
        crate::i18n::set_setting("export_as", &format!("{i} {} {} {} {} {} {} {} {} {} {} {} {} {}", self.images as u8, self.shrink as u8, self.trim as u8, self.pack, self.data as u8, self.hidden as u8, self.ppi, self.white as u8, self.quality, self.best as u8, self.cmyk as u8, self.marks as u8, self.bleed));
    }
    fn ext(&self) -> &'static str {
        match self.fmt { Fmt::Svg if self.pack == 2 => "svgz", Fmt::Svg => "svg", Fmt::Pdf => "pdf", Fmt::Png => "png", Fmt::Jpg => "jpg", Fmt::WebP => "webp", Fmt::Ai => "ai" }
    }
    fn raster(&self) -> bool { matches!(self.fmt, Fmt::Png | Fmt::Jpg | Fmt::WebP) }
    /// Documento da esportare: l'originale non viene toccato.
    fn prepare(&self, doc: &Doc, page: usize) -> Doc {
        let mut d = doc.clone();
        if self.one && page < d.boards.len() { d.boards = vec![d.boards[page].clone()] }
        // il percorso del video racconterebbe com'è organizzato questo computer: basta il nome
        for (n, _) in d.walk() { if matches!(&n.kind, Kind::Image(i) if i.video.is_some()) { d.edit(n.id, |n| if let Kind::Image(ImageData { video: Some(v), .. }) = &mut n.kind { v.path = v.path.rsplit(['/', '\\']).next().unwrap_or("").to_string() }); } }
        if !self.images {
            let ids: Vec<Id> = d.walk().iter().filter(|(n, _)| matches!(n.kind, Kind::Image(_))).map(|n| n.0.id).collect();
            ids.iter().for_each(|i| drop(d.remove(*i)));
        }
        if self.trim && !self.raster() {
            if self.fmt != Fmt::Svg { d.bleed = self.bleed }
            page::drop_outside(&mut d, true);
            d.bleed = doc.bleed;
        }
        d
    }
    /// File da scrivere: di solito uno, uno per pagina nei formati a immagine. Il numero distingue le pagine.
    pub fn files(&self, doc: &Doc, page: usize) -> Result<Vec<Vec<u8>>, String> {
        let d = self.prepare(doc, page);
        match self.fmt {
            Fmt::Svg => {
                let repo = Default::default();
                let s = svg_out::export_with(&d, SvgOpts { repo: self.data.then_some(&repo), only: None, compact: self.pack > 0, hidden: self.hidden, shrink: self.shrink, indent: self.pack == 0 }).into_bytes();
                if self.pack < 2 { return Ok(vec![s]) }
                let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::best());
                z.write_all(&s).map_err(|e| e.to_string())?;
                Ok(vec![z.finish().map_err(|e| e.to_string())?])
            }
            Fmt::Pdf | Fmt::Ai => {
                let sc = scene::build(&d, 4., color::Proof::Off);
                let o = if self.fmt == Fmt::Ai { pdf::Opts { cmyk: self.cmyk, marks: false, bleed: 0. } } else { pdf::Opts { cmyk: self.cmyk, marks: self.marks, bleed: self.bleed } };
                Ok(vec![pdf::export(&d, &sc, o)])
            }
            _ => {
                let k = self.ppi / 96.;
                let sc = scene::build(&d, k, color::Proof::Off);
                let bg = (self.white || self.fmt == Fmt::Jpg).then(Color::white);
                d.boards.iter().map(|b| {
                    let p = raster::render(&sc.cmds, b.rect, k, bg.clone(), &color::Proof::Off).ok_or(tr("ui.the_image_is_too_large_at_this"))?;
                    self.encode(&p)
                }).collect()
            }
        }
    }
    fn encode(&self, p: &tiny_skia::Pixmap) -> Result<Vec<u8>, String> {
        let (w, h) = (p.width(), p.height());
        let px: Vec<u8> = p.pixels().iter().flat_map(|c| { let c = c.demultiply(); [c.red(), c.green(), c.blue(), c.alpha()] }).collect();
        let mut o = vec![];
        match self.fmt {
            Fmt::Jpg => {
                let rgb: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
                let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut o, self.quality);
                e.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(self.ppi.round() as u16));
                e.encode(&rgb, w, h, image::ExtendedColorType::Rgb8).map_err(|e| e.to_string())?;
            }
            Fmt::WebP => image::codecs::webp::WebPEncoder::new_lossless(&mut o).encode(&px, w, h, image::ExtendedColorType::Rgba8).map_err(|e| e.to_string())?,
            _ => o = page::png_with_ppi(if self.best { svg_out::png(&scene::Tex { w, h, px }) } else { p.encode_png().map_err(|e| e.to_string())? }, self.ppi),
        }
        Ok(o)
    }
}

type Made = Result<Vec<Vec<u8>>, String>;
/// Lavoro in un altro thread: la finestra mostra quanto peserà il file mentre si scelgono le opzioni.
#[derive(Default)]
struct Work { ready: Option<(Export, Arc<Made>)>, busy: bool }
pub struct ExportDlg {
    o: Export,
    page: usize,
    doc: Doc,
    changed: Instant,
    work: Arc<Mutex<Work>>,
}
fn pick(ui: &mut Ui, on: bool, text: &str, w: f32) -> bool {
    let b = Button::new(RichText::new(text).color(if on { Color32::WHITE } else { Color32::from_gray(222) })).fill(if on { ACCENT } else { Color32::from_gray(74) }).min_size(vec2(w, 26.));
    ui.add(b).clicked()
}
fn label(ui: &mut Ui, s: &str) {
    ui.allocate_ui_with_layout(vec2(104., 24.), Layout::left_to_right(Align::Center), |ui| { ui.set_min_width(104.); ui.label(s) });
}
/// Scheda di un preset: nome e una riga che dice cosa fa.
fn card(ui: &mut Ui, on: bool, name: &str, what: &str, w: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 74.), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, 5., if on { ACCENT } else if resp.hovered() { Color32::from_gray(84) } else { Color32::from_gray(70) });
    let g = p.layout_no_wrap(name.into(), FontId::proportional(14.), Color32::WHITE);
    p.galley(r.min + vec2(11., 9.), g, Color32::WHITE);
    let c = if on { Color32::from_gray(225) } else { Color32::from_gray(175) };
    let g = p.layout(what.into(), FontId::proportional(11.5), c, w - 22.);
    p.galley(r.min + vec2(11., 30.), g, c);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    resp.clicked()
}
pub fn human(n: usize) -> String {
    let (v, u) = if n < 1000 { return format!("{n} B") } else if n < 1_000_000 { (n as f64 / 1e3, "KB") } else { (n as f64 / 1e6, "MB") };
    if v < 10. { format!("{v:.1} {u}") } else { format!("{v:.0} {u}") }
}
impl App {
    pub fn open_export(&mut self) {
        self.video_settle();
        self.deco_finish();
        let doc = self.t().doc.clone();
        self.export_dlg = Some(ExportDlg { o: Export::last(&doc), page: self.page(), doc, changed: Instant::now() - Duration::from_secs(1), work: Default::default() });
    }
    pub fn export_window(&mut self, ctx: &Context) {
        let Some(mut x) = self.export_dlg.take() else { return };
        let (mut ok, mut no) = (false, false);
        let before = x.o.clone();
        // calcolo del peso, un attimo dopo l'ultima modifica
        let size = {
            let mut w = x.work.lock().unwrap();
            let done = w.ready.as_ref().filter(|r| r.0 == x.o).map(|r| r.1.clone());
            if done.is_none() {
                if !w.busy && x.changed.elapsed() > Duration::from_millis(200) {
                    w.busy = true;
                    let (o, d, page, out, c) = (x.o.clone(), x.doc.clone(), x.page, x.work.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| o.files(&d, page))).unwrap_or(Err(tr("ui.the_operation_failed").into()));
                        let mut w = out.lock().unwrap();
                        (w.ready, w.busy) = (Some((o, Arc::new(r))), false);
                        c.request_repaint();
                    });
                }
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            done
        };
        const W: f32 = 520.;
        let closed = modal(ctx, "esporta", tr("ui.export_as_title"), W + 40., |ui| {
            let o = &mut x.o;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                for (p, n, t) in [(Preset::Web, "ui.preset_web", "ui.preset_web_what"), (Preset::Print, "ui.preset_for_print", "ui.preset_for_print_what"), (Preset::Source, "ui.preset_source", "ui.preset_source_what")] {
                    let q = o.preset(p, &x.doc);
                    if card(ui, *o == q, tr(n), tr(t), (W - 16.) / 3.) { *o = q }
                }
            });
            ui.add_space(6.);
            ui.horizontal(|ui| {
                label(ui, tr("ui.page_format"));
                ui.spacing_mut().item_spacing.x = 4.;
                for (f, n) in FMTS { if pick(ui, o.fmt == f, n, 62.) { o.fmt = f } }
            });
            if x.doc.boards.len() > 1 {
                ui.horizontal(|ui| {
                    label(ui, tr("ui.export_pages"));
                    ui.spacing_mut().item_spacing.x = 4.;
                    if pick(ui, !o.one, tr("ui.export_all_pages"), 62.) { o.one = false }
                    if pick(ui, o.one, &trf("ui.export_only", &[x.doc.boards[x.page].name.clone()]), 62.) { o.one = true }
                });
            }
            ui.separator();
            // altezza fissa: cambiando formato la finestra non salta
            ui.allocate_ui_with_layout(vec2(W, 188.), Layout::top_down(Align::Min), |ui| {
                ui.set_min_height(188.);
                match o.fmt {
                    Fmt::Svg => {
                        ui.horizontal(|ui| {
                            label(ui, tr("ui.export_code"));
                            ui.spacing_mut().item_spacing.x = 4.;
                            for (i, k) in ["ui.export_readable", "ui.export_compact", "ui.export_max"].into_iter().enumerate() { if pick(ui, o.pack == i as u8, tr(k), 62.) { o.pack = i as u8 } }
                        });
                        common(ui, o);
                        ui.checkbox(&mut o.hidden, tr("ui.export_hidden"));
                        ui.checkbox(&mut o.data, tr("ui.export_data")).on_hover_text(tr("ui.export_data_hint"));
                        if o.pack == 2 { ui.add(egui::Label::new(RichText::new(tr("ui.export_svgz_note")).weak()).wrap()); }
                    }
                    Fmt::Pdf | Fmt::Ai => {
                        common(ui, o);
                        ui.checkbox(&mut o.cmyk, tr("ui.convert_everything_to_cmyk_spot_colors"));
                        if o.fmt == Fmt::Pdf {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut o.marks, tr("ui.crop_marks"));
                                ui.add_space(16.);
                                ui.label(tr("ui.bleed"));
                                let mut mm = o.bleed / MM;
                                if field(ui, 80., true, egui::DragValue::new(&mut mm).range(0. ..=50.).suffix(" mm").speed(0.1).fixed_decimals(1)) { o.bleed = mm * MM }
                            });
                        } else { ui.add(egui::Label::new(RichText::new(tr("ui.export_ai_note")).weak()).wrap()); }
                        if o.cmyk {
                            match color::icc_info() {
                                Some((n, _)) => drop(ui.label(trf("ui.output_profile", &[n]))),
                                None => drop(ui.add(egui::Label::new(RichText::new(tr("ui.no_icc_profile_rgb_to_cmyk_conversion")).color(Color32::from_rgb(255, 190, 90))).wrap())),
                            }
                        }
                        let s = spots(&x.doc);
                        if !s.is_empty() { ui.add(egui::Label::new(trf("ui.spot_colors_list", &[s.join(", ")])).truncate()); }
                    }
                    _ => {
                        ui.horizontal(|ui| {
                            label(ui, tr("ui.page_ppi"));
                            field(ui, 90., true, egui::DragValue::new(&mut o.ppi).range(10. ..=2400.).max_decimals(0));
                            ui.spacing_mut().item_spacing.x = 4.;
                            for v in [96., 192., 288., 300.] { if pick(ui, o.ppi == v, &format!("{v}"), 48.) { o.ppi = v } }
                        });
                        let r = x.doc.boards[if o.one || x.doc.boards.len() == 1 { x.page.min(x.doc.boards.len() - 1) } else { 0 }].rect;
                        ui.weak(trf("ui.image_px", &[format!("{:.0}", r.width() * o.ppi / 96.), format!("{:.0}", r.height() * o.ppi / 96.)]));
                        ui.checkbox(&mut o.images, tr("ui.export_images"));
                        match o.fmt {
                            Fmt::Jpg => {
                                ui.horizontal(|ui| { label(ui, tr("ui.export_quality")); ui.add(egui::Slider::new(&mut o.quality, 10..=100)) });
                                ui.weak(tr("ui.export_jpg_note"));
                            }
                            _ => {
                                ui.checkbox(&mut o.white, tr("ui.export_white"));
                                if o.fmt == Fmt::Png { ui.checkbox(&mut o.best, tr("ui.export_best")); } else { ui.weak(tr("ui.export_webp_note")); }
                            }
                        }
                    }
                }
            });
            ui.horizontal(|ui| {
                label(ui, tr("ui.export_size"));
                match size.as_ref().map(|s| s.as_ref()) {
                    None => drop(ui.weak(tr("ui.export_computing"))),
                    Some(Ok(v)) => {
                        ui.strong(human(v.iter().map(|v| v.len()).sum()));
                        if v.len() > 1 { ui.weak(trf("ui.export_n_files", &[v.len().to_string()])); }
                    }
                    Some(Err(e)) => drop(ui.colored_label(Color32::from_rgb(255, 170, 70), e)),
                }
            });
            (ok, no) = actions(ui, tr("ui.export"), !size.as_ref().is_some_and(|s| s.is_err()));
        });
        if x.o != before { x.changed = Instant::now() }
        if ok {
            x.o.remember();
            let made = size.unwrap_or_else(|| Arc::new(x.o.files(&x.doc, x.page)));
            self.save_export(&x, &made);
        } else if !no && !closed { self.export_dlg = Some(x) }
    }
    fn save_export(&mut self, x: &ExportDlg, made: &Made) {
        let v = match made { Ok(v) => v, Err(e) => return self.error(tr("ui.export_as_title"), e.clone()) };
        let path = self.t().path.clone();
        let base = path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or(tr("ui.drawing").into());
        let ext = x.o.ext();
        // stesso formato del file di lavoro: nome diverso, per non sostituirlo per sbaglio
        let same = path.as_ref().and_then(|p| p.extension()).is_some_and(|e| e.eq_ignore_ascii_case(ext));
        let name = format!("{base}{}.{ext}", if same { tr("ui.export_suffix") } else { "" });
        let desc = FMTS.iter().find(|f| f.0 == x.o.fmt).map_or("", |f| f.1);
        let Some(p) = rfd::FileDialog::new().add_filter(desc, &[ext]).set_file_name(name).save_file() else { return };
        let p = if p.extension().is_none() { p.with_extension(ext) } else { p };
        if path.as_ref() == Some(&p) { return self.error(tr("ui.export_as_title"), tr("ui.export_would_replace")) }
        self.write_export(&p, v);
    }
    fn write_export(&mut self, p: &PathBuf, v: &[Vec<u8>]) {
        for (i, b) in v.iter().enumerate() {
            let q = if v.len() == 1 { p.clone() } else { p.with_file_name(format!("{}-{}.{}", p.file_stem().unwrap_or_default().to_string_lossy(), i + 1, p.extension().unwrap_or_default().to_string_lossy())) };
            if !self.write(&q, b) { return }
        }
        self.say(format!("{} ({})", trf("ui.exported", &[p.display().to_string()]), human(v.iter().map(|b| b.len()).sum())));
    }
}
/// Scelte valide per tutti i formati vettoriali.
fn common(ui: &mut Ui, o: &mut Export) {
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.images, tr("ui.export_images"));
        if o.fmt == Fmt::Svg {
            ui.add_space(16.);
            ui.add_enabled(o.images, egui::Checkbox::new(&mut o.shrink, tr("ui.export_shrink"))).on_hover_text(tr("ui.export_shrink_hint"));
        }
    });
    ui.checkbox(&mut o.trim, tr("ui.page_drop_outside"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops;
    use kurbo::{Affine, Rect};
    fn sample() -> Doc {
        let mut d = Doc::new(200., 200.);
        let l = d.layers[0].id;
        let r = |x: f64, c| Node::new("rettangolo", Kind::Rect { x, y: 20., w: 50., h: 50., r: 0. }, vec![AppItem::fill(Paint::Solid(c))]);
        ops::add(&mut d, l, r(20., Color::rgb8(255, 0, 0)));
        ops::add(&mut d, l, r(900., Color::rgb8(0, 255, 0)));
        let h = ops::add(&mut d, l, r(100., Color::rgb8(0, 0, 255)));
        d.edit(h, |n| n.visible = false);
        let im = image::RgbImage::from_fn(600, 600, |x, y| image::Rgb([(x * y) as u8, (x / 3) as u8, (y / 2) as u8]));
        let mut b = std::io::Cursor::new(vec![]);
        im.write_to(&mut b, image::ImageFormat::Png).unwrap();
        let i = ops::add(&mut d, l, crate::svg_in::image_node(b.into_inner()).unwrap());
        d.edit(i, |n| n.xf = Affine::translate((100., 100.)) * Affine::scale(0.1));
        d
    }
    #[test]
    fn export_choices() {
        let d = sample();
        let b = Export::base(&d);
        let svg = |o: &Export| String::from_utf8(o.files(&d, 0).unwrap().remove(0)).unwrap();
        let (web, src) = (b.preset(Preset::Web, &d), b.preset(Preset::Source, &d));
        let (w, s) = (svg(&web), svg(&src));
        // web: corto, senza nomi, senza oggetti fuori pagina né nascosti
        assert!(w.len() * 4 < s.len(), "{} {}", w.len(), s.len());
        assert!(!w.contains('\n') && !w.contains("data-nome") && !w.contains("#0f0") && !w.contains("#00f") && w.contains("#f00") && w.contains("data:image/jpeg"));
        // sorgente: tutto, leggibile, e si riapre identico
        assert!(s.contains("#00ff00") && s.contains("display=\"none\"") && s.contains("\n    <rect") && s.contains("data:image/png"));
        assert!(svg_out::restore(&s).unwrap().unwrap().doc == d);
        assert!(!svg(&Export { images: false, ..web.clone() }).contains("<image"));
        let z = Export { pack: 2, ..web.clone() }.files(&d, 0).unwrap().remove(0);
        assert!(z.starts_with(&[0x1f, 0x8b]) && z.len() < w.len());
        // il documento aperto non cambia mai, e la versione compatta si reimporta
        assert!(d == d.clone() && crate::svg_in::import(&w).unwrap().0.boards[0].rect == Rect::new(0., 0., 200., 200.));
        for f in [Fmt::Png, Fmt::Jpg, Fmt::WebP] {
            let v = Export { fmt: f, ppi: 192., ..b.clone() }.files(&d, 0).unwrap();
            let im = image::load_from_memory(&v[0]).unwrap().to_rgba8();
            assert_eq!(im.dimensions(), (400, 400));
            let p = im.get_pixel(80, 80);
            assert!(p[0] > 245 && p[1] < 12 && p[3] == 255, "{f:?} {p:?}");
            assert_eq!(im.get_pixel(5, 5)[3], if f == Fmt::Jpg { 255 } else { 0 });
        }
        let p = b.preset(Preset::Print, &d).files(&d, 0).unwrap().remove(0);
        assert!(p.starts_with(b"%PDF") && !String::from_utf8_lossy(&p).contains("/DeviceRGB"));
        // più pagine: un'immagine per pagina, o solo quella scelta
        let mut e = d.clone();
        e.boards.push(Artboard { name: "due".into(), rect: Rect::new(880., 0., 980., 100.) });
        assert_eq!(Export { fmt: Fmt::Png, ..b.clone() }.files(&e, 0).unwrap().len(), 2);
        assert_eq!(Export { fmt: Fmt::Png, one: true, ..b.clone() }.files(&e, 1).unwrap().len(), 1);
        assert_eq!((human(999), human(34_200), human(1_250_000)), ("999 B".into(), "34 KB".into(), "1.2 MB".into()));
    }
}
