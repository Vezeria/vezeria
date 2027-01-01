//! Armonie nel piano a,b di OKLab. La palette resta una bozza fino al salvataggio.
use super::{c32, color, tr, App, Color};
use egui::{vec2, Color32, Sense, Ui, Vec2};

const NAMES: [&str; 8] = [
    "ui.pal_complement",
    "ui.pal_analog",
    "ui.pal_triad",
    "ui.pal_tetrad",
    "ui.pal_split",
    "ui.pal_mono",
    "ui.pal_light",
    "ui.pal_dark",
];

#[derive(Clone, Copy)]
struct Lch {
    l: f32,
    c: f32,
    h: f32,
}

impl Lch {
    fn from(col: &Color) -> Self {
        let [r, g, b, _] = color::to_rgba(col).map(|v| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        let x = (0.41222147 * r + 0.53633255 * g + 0.05144599 * b).cbrt();
        let y = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
        let z = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
        let a = 1.9779985 * x - 2.4285922 * y + 0.4505937 * z;
        let b = 0.025904 * x + 0.78277177 * y - 0.80867577 * z;
        Self {
            l: 0.21045426 * x + 0.7936178 * y - 0.00407205 * z,
            c: a.hypot(b),
            h: b.atan2(a).to_degrees(),
        }
    }

    fn linear(self) -> [f32; 3] {
        let (sin, cos) = self.h.to_radians().sin_cos();
        let (a, b) = (self.c * cos, self.c * sin);
        let x = (self.l + 0.39633778 * a + 0.21580376 * b).powi(3);
        let y = (self.l - 0.10556135 * a - 0.06385417 * b).powi(3);
        let z = (self.l - 0.08948418 * a - 1.2914855 * b).powi(3);
        [
            4.076742 * x - 3.3077116 * y + 0.23096994 * z,
            -1.268438 * x + 2.6097574 * y - 0.3413194 * z,
            -0.004196086 * x - 0.7034186 * y + 1.7076147 * z,
        ]
    }

    // Riduci solo il croma finché il colore è rappresentabile in sRGB.
    fn rgb(self) -> Color {
        let mut v = self.linear();
        let valid = |rgb: [f32; 3]| rgb.iter().all(|n| (-0.000002..=1.000002).contains(n));
        if !valid(v) {
            let (mut lo, mut hi) = (0., self.c);
            for _ in 0..12 {
                let c = (lo + hi) * 0.5;
                if valid(Self { c, ..self }.linear()) {
                    lo = c
                } else {
                    hi = c
                }
            }
            v = Self { c: lo, ..self }.linear();
        }
        let [r, g, b] = v.map(|x| {
            color::b8(if x <= 0.0031308 {
                12.92 * x
            } else {
                1.055 * x.powf(1. / 2.4) - 0.055
            })
        });
        Color::rgb8(r, g, b)
    }
}

fn offsets(mode: usize) -> &'static [f32] {
    match mode {
        0 => &[0., 180.],
        1 => &[-60., -30., 0., 30., 60.],
        2 => &[0., 120., 240.],
        3 => &[0., 90., 180., 270.],
        4 => &[0., 150., 210.],
        _ => &[0.; 5],
    }
}

#[derive(Clone)]
struct Palette {
    source: Color,
    base: Lch,
    custom: bool,
    mode: usize,
    expanded: bool,
    grabbed: Option<f32>,
    count: usize,
    seed: u32,
    colors: Vec<Color>,
    locked: [bool; 10],
}

impl Palette {
    fn new(source: Color) -> Self {
        let mut p = Self {
            base: Lch::from(&source),
            source,
            custom: false,
            mode: 1,
            expanded: false,
            grabbed: None,
            count: 5,
            seed: 0,
            colors: vec![],
            locked: [false; 10],
        };
        p.generate();
        p
    }
    fn make(&self, x: Lch) -> Color {
        color::native(Color {
            a: self.source.a,
            ..x.rgb()
        })
    }
    fn harmony(&self) -> Vec<Color> {
        let b = self.base;
        offsets(self.mode)
            .iter()
            .enumerate()
            .map(|(i, dh)| {
                let t = i as f32 / 4.;
                let l = match self.mode {
                    5 if i < 2 => b.l * (0.36 + 1.28 * t),
                    5 => b.l + (1. - b.l) * (t - 0.5) * 1.6,
                    6 => b.l + (1. - b.l) * t * 0.9,
                    7 => b.l * (1. - t * 0.9),
                    _ => b.l,
                };
                if !self.custom && *dh == 0. && l == b.l {
                    self.source.clone()
                } else {
                    self.make(Lch {
                        l,
                        h: b.h + dh,
                        ..b
                    })
                }
            })
            .collect()
    }
    fn generate(&mut self) {
        // Variazioni ripetibili: un accento opposto e una scala di luminosità.
        self.seed = self.seed.wrapping_add(1);
        let mut state = self.seed.wrapping_mul(2654435761);
        let mut rand = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 8) as f32 / 16777216.
        };
        let spread = 30. + rand() * 85.;
        let shift = (rand() - 0.5) * 60.;
        for i in 0..self.count {
            if self.locked[i] && i < self.colors.len() {
                continue;
            }
            let t = i as f32 / (self.count - 1) as f32;
            let h = self.base.h
                + shift
                + if i == self.count - 1 {
                    165. + rand() * 30.
                } else {
                    (t - 0.4) * spread
                };
            let l = 0.29 + 0.6 * t + (rand() - 0.5) * 0.09;
            let c = self.base.c.clamp(0.10, 0.22) * (0.58 + rand() * 0.72);
            let col = self.make(Lch { l, c, h });
            if i == self.colors.len() {
                self.colors.push(col)
            } else {
                self.colors[i] = col
            }
        }
        self.colors.truncate(self.count);
        self.locked[self.count..].fill(false);
    }
    fn wheel(&mut self, ui: &mut Ui) {
        let w = ui.available_width();
        let radius = (w.min(295.) / 2. - 10.).max(40.);
        let (rect, resp) =
            ui.allocate_exact_size(vec2(w, 2. * radius + 20.), Sense::click_and_drag());
        let center = rect.center();
        let angles = offsets(self.mode);
        let at = |b: Lch, dh: f32| Vec2::angled((b.h + dh).to_radians()) * (b.c / 0.33 * radius);
        if resp.is_pointer_button_down_on() || resp.clicked() || resp.drag_stopped() {
            if let Some(q) = resp.interact_pointer_pos() {
                let delta = q - center;
                let b = self.base;
                let dh = *self.grabbed.get_or_insert_with(|| {
                    angles
                        .iter()
                        .copied()
                        .find(|h| (at(b, *h) - delta).length() < 11.)
                        .unwrap_or(0.)
                });
                self.base.h = delta.angle().to_degrees() - dh;
                self.base.c = (delta.length() / radius).min(1.) * 0.33;
                self.custom = true;
            }
        } else {
            self.grabbed = None
        }
        let mut mesh = egui::Mesh::default();
        for j in 0..=14 {
            for i in 0..=72 {
                let z = Lch {
                    l: self.base.l,
                    c: 0.33 * j as f32 / 14.,
                    h: i as f32 * 5.,
                };
                mesh.colored_vertex(center + at(z, 0.), c32(&z.rgb()));
                if j < 14 && i < 72 {
                    let k = j * 73 + i;
                    mesh.add_triangle(k, k + 1, k + 73);
                    mesh.add_triangle(k + 1, k + 74, k + 73);
                }
            }
        }
        ui.painter().add(mesh);
        for &dh in angles
            .iter()
            .take(if self.mode >= 5 { 1 } else { angles.len() })
        {
            let p = center + at(self.base, dh);
            ui.painter()
                .line_segment([center, p], (1_f32, Color32::from_white_alpha(160)));
            let size = if dh == 0. { 8. } else { 5. };
            ui.painter()
                .circle_stroke(p, size + 1., (3_f32, Color32::BLACK));
            ui.painter().circle_stroke(p, size, (2_f32, Color32::WHITE));
        }
        resp.on_hover_text(tr("ui.pal_tip"));
        let mut l = self.base.l * 100.;
        if ui
            .add(
                egui::Slider::new(&mut l, 0. ..=100.)
                    .text(tr("ui.pal_lum"))
                    .max_decimals(1)
                    .suffix("%"),
            )
            .changed()
        {
            self.base.l = l / 100.;
            self.custom = true;
        }
    }
    fn harmonies(&mut self, ui: &mut Ui, app: &mut App, large: bool) {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("harmony_kind")
                .width(145.)
                .selected_text(tr(NAMES[self.mode]))
                .show_ui(ui, |ui| {
                    for (i, key) in NAMES.iter().enumerate() {
                        ui.selectable_value(&mut self.mode, i, tr(key));
                    }
                });
            if !large && ui.small_button(format!("↗ {}", tr("ui.expand"))).clicked() {
                self.expanded = true
            }
            if self.custom && ui.small_button(tr("ui.pal_reset")).clicked() {
                self.base = Lch::from(&self.source);
                self.custom = false;
            }
        });
        if large {
            self.wheel(ui)
        }
        let colors = self.harmony();
        tiles(ui, app, &colors, None);
    }

    fn generator(&mut self, ui: &mut Ui, app: &mut App) {
        ui.horizontal(|ui| {
            ui.label(tr("ui.pal_count"));
            let resized = ui
                .add(egui::DragValue::new(&mut self.count).range(2..=10))
                .changed();
            let clicked = ui
                .add_enabled(
                    !self.locked[..self.count].iter().all(|v| *v),
                    egui::Button::new(tr("ui.pal_generate")),
                )
                .clicked();
            if resized || clicked {
                self.generate()
            }
        });
        tiles(ui, app, &self.colors, Some(&mut self.locked));
    }
}

fn tiles(ui: &mut Ui, app: &mut App, colors: &[Color], locks: Option<&mut [bool; 10]>) {
    let n = colors.len() as f32;
    let w = ((ui.available_width() - 3. * (n - 1.)) / n)
        .floor()
        .max(10.);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        for c in colors {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 31.), Sense::click());
            ui.painter().rect_filled(r, 3., c32(c));
            if resp.hovered() {
                ui.painter()
                    .rect_stroke(r, 3., (2_f32, Color32::WHITE), egui::StrokeKind::Inside);
            }
            if resp.on_hover_text(color::hex(c)).clicked() {
                app.set_color(c.clone())
            }
        }
    });
    if let Some(locks) = locks {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for lock in locks.iter_mut().take(colors.len()) {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 18.), Sense::click());
                if resp.clone().on_hover_text(tr("ui.pal_pin")).clicked() {
                    *lock = !*lock
                }
                let ink = if *lock {
                    Color32::WHITE
                } else if resp.hovered() {
                    Color32::LIGHT_BLUE
                } else {
                    Color32::GRAY
                };
                let p = r.center();
                let body = egui::Rect::from_center_size(p + vec2(0., 2.), vec2(10., 7.));
                ui.painter()
                    .rect_stroke(body, 2., (1.4_f32, ink), egui::StrokeKind::Inside);
                if *lock {
                    ui.painter().rect_filled(body, 2., ink);
                }
                let x = if *lock { 3. } else { -9. };
                ui.painter()
                    .line_segment([p + vec2(-3., -1.), p + vec2(-3., -6.)], (1.4_f32, ink));
                ui.painter()
                    .line_segment([p + vec2(-3., -6.), p + vec2(x, -6.)], (1.4_f32, ink));
                ui.painter()
                    .line_segment([p + vec2(x, -6.), p + vec2(x, -2.)], (1.4_f32, ink));
            }
        });
    }
    if ui.button(tr("ui.pal_save")).clicked() {
        let mut add = vec![];
        for c in colors {
            if !app.t().doc.swatches.contains(c) && !add.contains(c) {
                add.push(c.clone())
            }
        }
        if add.is_empty() {
            app.say(tr("ui.pal_already"))
        } else {
            app.change(tr("ui.pal_save"), |d| d.swatches.extend(add));
        }
    }
}

pub(super) fn panel(app: &mut App, ui: &mut Ui) {
    let id = egui::Id::new(("palette", app.t().uid));
    let c = app.cur_color();
    let mut p: Palette = ui
        .data(|d| d.get_temp(id))
        .unwrap_or_else(|| Palette::new(c.clone()));
    if p.source != c {
        p.source = c;
        p.base = Lch::from(&p.source);
        p.custom = false;
    }
    egui::CollapsingHeader::new(tr("ui.pal_harmonies"))
        .default_open(true)
        .show(ui, |ui| p.harmonies(ui, app, false));
    ui.collapsing(tr("ui.pal_generator"), |ui| p.generator(ui, app));
    if p.expanded {
        let mut open = true;
        egui::Window::new(tr("ui.pal_wheel"))
            .id(id.with("wheel"))
            .open(&mut open)
            .default_width(370.)
            .default_height(610.)
            .min_width(255.)
            .vscroll(true)
            .show(ui.ctx(), |ui| {
                p.harmonies(ui, app, true);
                ui.separator();
                ui.strong(tr("ui.pal_generator"));
                p.generator(ui, app);
            });
        p.expanded = open;
    }
    ui.data_mut(|d| d.insert_temp(id, p));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn srgb_round_trip() {
        for r in [0, 64, 128, 255] {
            for g in [0, 55, 167, 255] {
                for b in [0, 40, 180, 255] {
                    let col = Color::rgb8(r, g, b);
                    assert_eq!(Lch::from(&col).rgb(), col);
                }
            }
        }
    }
    #[test]
    fn harmonies_preserve_base_and_opacity() {
        let mut p = Palette::new(Color {
            a: 0.65,
            ..Color::rgb8(35, 110, 210)
        });
        for (i, n) in [2, 5, 3, 4, 3, 5, 5, 5].into_iter().enumerate() {
            p.mode = i;
            let v = p.harmony();
            assert_eq!(v.len(), n);
            assert!(v.contains(&p.source));
            assert!(v.iter().all(|c| c.a == 0.65));
            if i >= 5 {
                for pair in v.windows(2) {
                    assert_eq!(Lch::from(&pair[0]).l < Lch::from(&pair[1]).l, i != 7);
                }
            }
        }
    }
    #[test]
    fn generation_keeps_locked_colors() {
        let mut p = Palette::new(Color::black());
        let first = p.colors.clone();
        p.locked[1] = true;
        p.generate();
        assert_eq!(p.colors[1], first[1]);
        assert_ne!(p.colors[0], first[0]);
        for n in [10, 2, 6] {
            p.count = n;
            p.generate();
            assert_eq!(p.colors.len(), n);
            assert_eq!(p.colors[1], first[1]);
        }
    }
}
