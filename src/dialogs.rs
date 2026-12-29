//! Finestre modali: aspetto comune e dialogo "Nuovo documento".
use crate::i18n::{tr, trf};
use crate::icons;
use crate::model::Doc;
use egui::{pos2, vec2, Align, Align2, Button, Color32, Context, CornerRadius, FontId, Frame, Id, Key, Layout, Margin, RichText, Sense, Shadow, Stroke, StrokeKind, Ui};

/// Lo stesso accento degli strumenti e delle schede attive.
pub const ACCENT: Color32 = Color32::from_rgb(28, 88, 168);
pub const MM: f64 = 96. / 25.4;

/// Finestra modale con velo, titolo e ×. Restituisce true se l'utente chiede di chiuderla (× o Esc).
pub fn modal(ctx: &Context, id: &str, title: &str, width: f32, content: impl FnOnce(&mut Ui)) -> bool {
    let mut x = false;
    let frame = Frame::new()
        .fill(Color32::from_gray(56))
        .stroke(Stroke::new(1_f32, Color32::from_gray(84)))
        .corner_radius(CornerRadius::same(8))
        .shadow(Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(110) });
    let r = egui::Modal::new(Id::new(("modale", id))).frame(frame).backdrop_color(Color32::from_black_alpha(115)).show(ctx, |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing = vec2(8., 0.);
        Frame::new().inner_margin(Margin { left: 20, right: 10, top: 9, bottom: 9 }).show(ui, |ui| ui.horizontal(|ui| {
            ui.label(RichText::new(title).size(15.).color(Color32::from_gray(240)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| x = icons::button(ui, icons::CLOSE, 24., false, tr("ui.close")).clicked());
        }));
        let y = ui.cursor().min.y;
        ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1_f32, Color32::from_gray(42)));
        Frame::new().inner_margin(Margin { left: 20, right: 20, top: 16, bottom: 18 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(8., 8.);
            content(ui)
        });
    });
    // un clic sul velo non chiude: si perderebbero i dati già scritti
    x || (r.should_close() && !r.backdrop_response.clicked())
}
pub fn primary(ui: &mut Ui, text: &str, enabled: bool) -> egui::Response {
    let b = Button::new(RichText::new(text).color(Color32::WHITE)).fill(ACCENT).min_size(vec2(92., 28.));
    ui.add_enabled(enabled, b)
}
pub fn secondary(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add(Button::new(text).fill(Color32::TRANSPARENT).stroke(Stroke::new(1_f32, Color32::from_gray(104))).min_size(vec2(92., 28.)))
}
/// Riga finale: azione principale a destra, Annulla alla sua sinistra. (confermato, annullato)
pub fn actions(ui: &mut Ui, ok: &str, enabled: bool) -> (bool, bool) {
    ui.add_space(6.);
    ui.separator();
    ui.add_space(6.);
    let (mut a, mut b) = (false, false);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.), Layout::right_to_left(Align::Center), |ui| {
        a = primary(ui, ok, enabled).clicked();
        b = secondary(ui, tr("ui.cancel")).clicked();
    });
    let enter = enabled && ui.input(|i| i.key_pressed(Key::Enter)) && !ui.memory(|m| m.any_popup_open());
    ((a || enter) && !b, b)
}
/// Campo numerico della larghezza data, con il testo allineato a sinistra come nei menu.
pub fn field(ui: &mut Ui, w: f32, enabled: bool, d: egui::DragValue) -> bool {
    ui.allocate_ui_with_layout(vec2(w, 24.), Layout::left_to_right(Align::Center).with_main_align(Align::Min), |ui| {
        ui.spacing_mut().interact_size = vec2(w, 24.);
        ui.add_enabled(enabled, d).changed()
    }).inner
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewDoc {
    /// misure in unità documento (px CSS)
    pub w: f64,
    pub h: f64,
    /// 0 px, 1 mm, 2 pollici
    pub unit: usize,
    pub cmyk: bool,
    pub bleed: f64,
}
pub struct Preset {
    pub key: &'static str,
    w: f64,
    h: f64,
    pub print: bool,
}
pub const PRESETS: [Preset; 6] = [
    Preset { key: "ui.preset_a4", w: 210., h: 297., print: true },
    Preset { key: "ui.preset_a3", w: 297., h: 420., print: true },
    Preset { key: "ui.business_card", w: 85., h: 55., print: true },
    Preset { key: "ui.full_hd", w: 1920., h: 1080., print: false },
    Preset { key: "ui.square_post", w: 1080., h: 1080., print: false },
    Preset { key: "ui.512_icon", w: 512., h: 512., print: false },
];
impl Preset {
    pub fn px(&self) -> (f64, f64) {
        let k = if self.print { MM } else { 1. };
        (self.w * k, self.h * k)
    }
}
impl Default for NewDoc {
    fn default() -> Self {
        NewDoc { w: 1920., h: 1080., unit: 0, cmyk: false, bleed: 0. }
    }
}
impl NewDoc {
    /// Ultime impostazioni usate.
    pub fn last() -> NewDoc {
        crate::i18n::setting("new_doc").and_then(|s| NewDoc::parse(&s)).unwrap_or_default()
    }
    fn parse(s: &str) -> Option<NewDoc> {
        let v: Vec<f64> = s.split(' ').map(|v| v.parse().ok().filter(|v: &f64| v.is_finite())).collect::<Option<_>>()?;
        let &[w, h, u, c, b] = &v[..] else { return None };
        let d = NewDoc { w, h, unit: (u as usize).min(2), cmyk: c > 0., bleed: b.clamp(0., 50. * MM) };
        d.valid().then_some(d)
    }
    pub fn remember(&self) {
        crate::i18n::set_setting("new_doc", &format!("{} {} {} {} {}", self.w, self.h, self.unit, self.cmyk as u8, self.bleed));
    }
    pub fn valid(&self) -> bool {
        (1. ..=200_000.).contains(&self.w) && (1. ..=200_000.).contains(&self.h)
    }
    pub fn build(&self) -> Doc {
        let mut d = Doc::new(self.w, self.h);
        d.cmyk = self.cmyk;
        d.bleed = self.bleed;
        if self.cmyk {
            d.swatches.iter_mut().for_each(crate::color::make_cmyk);
        }
        d
    }
    fn matches(&self, p: &Preset) -> bool {
        let (w, h) = p.px();
        let eq = |a: f64, b: f64| (a - b).abs() < 0.2;
        (eq(self.w, w) && eq(self.h, h)) || (eq(self.w, h) && eq(self.h, w))
    }
    fn apply(&mut self, p: &Preset) {
        (self.w, self.h) = p.px();
        self.unit = p.print as usize;
        self.set_mode(p.print);
    }
    pub fn set_mode(&mut self, cmyk: bool) {
        if self.cmyk != cmyk {
            self.bleed = if cmyk { 3. * MM } else { 0. };
        }
        self.cmyk = cmyk;
    }
    fn orientation(&self) -> &'static str {
        tr(if (self.w - self.h).abs() < 0.2 { "ui.square" } else if self.w > self.h { "ui.landscape" } else { "ui.portrait" })
    }
    /// (crea, chiudi)
    pub fn show(&mut self, ctx: &Context) -> (bool, bool) {
        let (mut ok, mut no) = (false, false);
        let x = modal(ctx, "nuovo", tr("ui.new_document"), 500., |ui| {
            const LABEL: f32 = 84.;
            const FIELD: f32 = 132.;
            let label = |ui: &mut Ui, s: &str| {
                ui.allocate_ui_with_layout(vec2(LABEL, 24.), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_width(LABEL);
                    ui.label(s)
                });
            };
            for (print, name) in [(true, "ui.preset_print"), (false, "ui.preset_screen")] {
                ui.horizontal(|ui| {
                    label(ui, tr(name));
                    for p in PRESETS.iter().filter(|p| p.print == print) {
                        let on = self.matches(p);
                        let t = RichText::new(tr(p.key)).color(if on { Color32::WHITE } else { Color32::from_gray(222) });
                        let b = Button::new(t).fill(if on { ACCENT } else { Color32::from_gray(74) }).min_size(vec2(112., 26.));
                        if ui.add(b).on_hover_text(format!("{} × {} {}", p.w, p.h, if print { "mm" } else { "px" })).clicked() {
                            self.apply(p);
                        }
                    }
                });
            }
            ui.add_space(4.);
            ui.separator();
            ui.add_space(4.);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(LABEL + FIELD + 48.);
                    let units = ["px", "mm", tr("ui.inches")];
                    let f = [1., MM, 96.][self.unit];
                    ui.horizontal(|ui| {
                        label(ui, tr("ui.units"));
                        ui.spacing_mut().interact_size.y = 24.;
                        egui::ComboBox::from_id_salt("unita").width(FIELD).selected_text(units[self.unit]).show_ui(ui, |ui| for (i, n) in units.iter().enumerate() {
                            ui.selectable_value(&mut self.unit, i, *n);
                        });
                    });
                    let dec = [0, 1, 3][self.unit];
                    for (i, name) in ["ui.width", "ui.height"].into_iter().enumerate() {
                        ui.horizontal(|ui| {
                            label(ui, tr(name));
                            let v = if i == 0 { &mut self.w } else { &mut self.h };
                            let mut x = *v / f;
                            let d = egui::DragValue::new(&mut x).range(0. ..=200_000. / f).min_decimals(dec.min(1)).max_decimals(dec.max(2)).speed(1. / f.sqrt());
                            if field(ui, FIELD, true, d) {
                                *v = x * f;
                            }
                            if i == 1 && ui.add_enabled_ui((self.w - self.h).abs() > 0.2, |ui| icons::button(ui, icons::SWAP, 24., false, tr("ui.swap_orientation")).clicked()).inner {
                                std::mem::swap(&mut self.w, &mut self.h);
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        label(ui, tr("ui.bleed"));
                        let mut mm = self.bleed / MM;
                        if field(ui, FIELD, self.cmyk, egui::DragValue::new(&mut mm).range(0. ..=50.).speed(0.1).suffix(" mm").fixed_decimals(1)) {
                            self.bleed = mm * MM;
                        }
                    });
                    ui.horizontal(|ui| {
                        label(ui, tr("ui.color"));
                        ui.spacing_mut().item_spacing.x = 4.;
                        for (c, n, tip) in [(false, "RGB", "ui.rgb_hint"), (true, "CMYK", "ui.cmyk_hint")] {
                            let on = self.cmyk == c;
                            let b = Button::new(RichText::new(n).color(if on { Color32::WHITE } else { Color32::from_gray(222) })).fill(if on { ACCENT } else { Color32::from_gray(74) }).min_size(vec2((FIELD - 4.) / 2., 24.));
                            if ui.add(b).on_hover_text(tr(tip)).clicked() {
                                self.set_mode(c);
                            }
                        }
                    });
                });
                self.preview(ui);
            });
            (ok, no) = actions(ui, tr("ui.create"), self.valid());
        });
        (ok, no || (x && !ok))
    }
    fn preview(&self, ui: &mut Ui) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 152.), Sense::hover());
        let p = ui.painter_at(r);
        p.rect_filled(r, 4., Color32::from_gray(40));
        let area = egui::Rect::from_min_max(r.min + vec2(14., 12.), r.max - vec2(14., 28.));
        let cap = r.center_bottom() - vec2(0., 13.);
        if !self.valid() {
            p.text(cap, Align2::CENTER_CENTER, tr("ui.invalid_size"), FontId::proportional(11.), Color32::from_rgb(255, 170, 70));
            return;
        }
        let e = if self.cmyk { self.bleed } else { 0. };
        let k = (area.width() as f64 / (self.w + 2. * e)).min(area.height() as f64 / (self.h + 2. * e));
        let size = vec2((self.w * k) as f32, (self.h * k) as f32).max(vec2(1., 1.));
        let page = egui::Rect::from_center_size(area.center(), size);
        p.rect_filled(page, 0., Color32::WHITE);
        if e > 0. {
            // l'abbondanza vera sarebbe quasi invisibile: almeno 3 punti
            let b = page.expand(((e * k) as f32).max(3.));
            let c = [b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom(), b.left_top()];
            p.extend(egui::Shape::dashed_line(&c, Stroke::new(1_f32, Color32::from_rgb(240, 80, 80)), 4., 3.));
        } else {
            p.rect_stroke(page, 0., Stroke::new(1_f32, Color32::from_gray(90)), StrokeKind::Outside);
        }
        let name = match PRESETS.iter().find(|p| self.matches(p)) {
            Some(p) => tr(p.key).to_string(),
            None => {
                let f = [1., MM, 96.][self.unit];
                let n = |v: f64| { let s = format!("{:.1}", v / f); s.trim_end_matches('0').trim_end_matches('.').to_string() };
                format!("{} × {}", n(self.w), n(self.h))
            }
        };
        p.text(pos2(cap.x, cap.y), Align2::CENTER_CENTER, trf("ui.preview_caption", &[name, self.orientation().into()]), FontId::proportional(11.), Color32::from_gray(190));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_and_modes() {
        let mut d = NewDoc::default();
        d.apply(&PRESETS[0]);
        assert!(d.cmyk && d.unit == 1 && (d.bleed - 3. * MM).abs() < 1e-9 && d.matches(&PRESETS[0]));
        std::mem::swap(&mut d.w, &mut d.h);
        assert!(d.matches(&PRESETS[0]), "A4 orizzontale resta A4");
        assert_eq!(NewDoc::parse(&format!("{} {} 1 1 {}", d.w, d.h, d.bleed)), Some(d.clone()));
        let doc = d.build();
        assert!(doc.cmyk && doc.swatches.iter().all(|c| !matches!(c.space, crate::model::Space::Rgb(_))));
        d.apply(&PRESETS[3]);
        assert!(!d.cmyk && d.bleed == 0. && d.unit == 0);
        d.w = 0.;
        assert!(!d.valid() && NewDoc::parse("0 10 0 0 0").is_none() && NewDoc::parse("NaN 1 1 1 1").is_none() && NewDoc::parse("boh").is_none());
    }
}
