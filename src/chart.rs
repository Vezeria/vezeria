//! Grafici a barre, a linee e a torta. I numeri arrivano dal foglio di calcolo del documento.
use crate::i18n::{tr, trf};
use crate::model::*;
use crate::sheet;
use kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};
use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_PI_2, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChartKind { Bars, Lines, Pie }
impl ChartKind {
    pub const ALL: [(ChartKind, &'static str); 3] = [(ChartKind::Bars, "ui.chart_bars"), (ChartKind::Lines, "ui.chart_lines"), (ChartKind::Pie, "ui.chart_pie")];
}
/// Serie, ed eventualmente una sola voce della serie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key { pub s: usize, pub i: Option<usize> }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PartStyle { pub key: Key, pub style: Style }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Series { pub name: String, pub v: Vec<Option<f64>> }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chart {
    pub kind: ChartKind,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// celle del foglio, es. A1:C5
    pub range: String,
    /// le serie sono nelle righe invece che nelle colonne
    pub flip: bool,
    /// ultimi dati letti
    pub labels: Vec<String>,
    pub series: Vec<Series>,
    pub title: Text,
    pub parts: Vec<PartStyle>,
    pub legend: bool,
    pub values: bool,
    /// distanza fra barre e fra spicchi, 0..1
    pub gap: f64,
    /// decimali con la virgola
    pub comma: bool,
}
/// Colori predefiniti, distinguibili anche da chi confonde rosso e verde.
const COLORS: [(u8, u8, u8); 8] = [(38, 112, 200), (240, 140, 40), (30, 150, 130), (205, 70, 90), (130, 95, 190), (120, 130, 145), (220, 185, 50), (80, 175, 220)];
/// Un pezzo del grafico pronto da disegnare. `key`: la parte che si può scegliere e colorare.
struct Piece { path: BezPath, key: Option<Key>, line: bool, faint: bool }

fn close(p: &[Point]) -> BezPath {
    let mut b = BezPath::new();
    p.iter().enumerate().for_each(|(i, p)| if i == 0 { b.move_to(*p) } else { b.line_to(*p) });
    b.close_path();
    b
}
fn seg(a: (f64, f64), z: (f64, f64)) -> BezPath { let mut b = BezPath::new(); b.move_to(a); b.line_to(z); b }
/// Passo "tondo" (1, 2, 5 × 10ⁿ) e limiti che comprendono lo zero.
pub fn ticks(lo: f64, hi: f64, n: f64) -> (f64, f64, f64) {
    let (lo, mut hi) = (lo.min(0.), hi.max(0.));
    if hi - lo < 1e-300 { hi = 1. }
    let raw = (hi - lo) / n.max(1.);
    let m = 10f64.powf(raw.log10().floor());
    let st = [1., 2., 5., 10.].iter().map(|k| k * m).find(|s| *s >= raw * 0.999).unwrap_or(10. * m);
    ((lo / st + 1e-9).floor() * st, (hi / st - 1e-9).ceil() * st, st)
}
/// Numero leggibile: migliaia separate, zeri finali tolti, notazione scientifica solo agli estremi.
pub fn number(v: f64, digits: usize, comma: bool) -> String {
    if v == 0. { return "0".into() }
    if !(1e-6..1e15).contains(&v.abs()) {
        let s = format!("{v:.2e}");
        return if comma { s.replace('.', ",") } else { s };
    }
    let s = format!("{:.*}", digits, v.abs());
    let (i, d) = s.split_once('.').unwrap_or((&s, ""));
    let d = d.trim_end_matches('0');
    let mut g = String::new();
    for (k, c) in i.chars().enumerate() {
        if k > 0 && (i.len() - k) % 3 == 0 && i.len() > 4 { g.push(if comma { '.' } else { ',' }) }
        g.push(c);
    }
    let neg = if v < 0. && (g != "0" || !d.is_empty()) { "−" } else { "" };
    if d.is_empty() { format!("{neg}{g}") } else { format!("{neg}{g}{}{d}", if comma { ',' } else { '.' }) }
}
fn free(v: f64, comma: bool) -> String {
    let d = if v == 0. { 0 } else { (3. - v.abs().log10().floor()).clamp(0., 6.) as usize };
    number(v, d, comma)
}
impl Chart {
    pub fn new(kind: ChartKind, range: String) -> Chart {
        let mut title = crate::demo::text(tr("ui.chart_title_sample"), 0., 0., 20., 700, Color::black());
        let mut title = title.text_mut().unwrap().clone();
        title.align = 0;
        Chart { kind, x: 0., y: 0., w: 480., h: 320., range, flip: false, labels: vec![], series: vec![], title, parts: vec![], legend: true, values: false, gap: 0.25, comma: crate::i18n::current() == "it" }
    }
    pub fn frame(&self) -> Rect { Rect::new(self.x, self.y, self.x + self.w.max(1.), self.y + self.h.max(1.)) }
    /// testi più piccoli del titolo, che si restringono in un grafico minuscolo
    fn size(&self) -> f64 { (self.title.size * 0.6).min(self.w.min(self.h) / 9.).max(0.5) }
    /// Linea di base della prima riga del titolo.
    pub fn title_at(&self) -> Point { Point::new(self.x, self.y + self.title.spans().iter().map(|s| s.1.size.unwrap_or(self.title.size)).fold(0., f64::max)) }
    fn word(&self, s: &str) -> BezPath {
        let t = Text { s: s.into(), family: self.title.family.clone(), size: self.size(), weight: 400, italic: false, box_w: None, align: 0, line_h: 1.2, spacing: 0., dir: Dir::Horizontal, orient: Orient::Auto, on_path: None, runs: vec![] };
        crate::text::outline(&t, None)
    }
    fn wide(&self, s: &str) -> f64 { let b = path_bbox(&self.word(s)); b.x1.max(0.) }
    /// Accorcia un'etichetta con i puntini perché stia in `w`.
    fn fit(&self, s: &str, w: f64) -> String {
        if self.wide(s) <= w { return s.into() }
        let c: Vec<char> = s.chars().collect();
        let (mut a, mut b) = (0, c.len());
        let cut = |n: usize| format!("{}…", c[..n].iter().collect::<String>().trim_end());
        while a < b { let m = (a + b).div_ceil(2); if self.wide(&cut(m)) <= w { a = m } else { b = m - 1 } }
        if a == 0 { "…".into() } else { cut(a) }
    }
    fn default_style(&self, k: Key) -> Style {
        let c = COLORS[if self.kind == ChartKind::Pie { k.i.unwrap_or(0) } else { k.s } % COLORS.len()];
        vec![AppItem::fill(Paint::Solid(crate::color::native(Color::rgb8(c.0, c.1, c.2))))]
    }
    /// Aspetto di una parte: il suo, altrimenti quello della serie, altrimenti quello predefinito.
    pub fn style_of(&self, k: Key, base: &Style) -> Style {
        let _ = base;
        let f = |k: Key| self.parts.iter().find(|p| p.key == k).map(|p| p.style.clone());
        f(k).or_else(|| f(Key { i: None, ..k }).filter(|_| self.kind != ChartKind::Pie)).unwrap_or_else(|| self.default_style(k))
    }
    pub fn set_style(&mut self, k: Key, s: Style) {
        match self.parts.iter_mut().find(|p| p.key == k) { Some(p) => p.style = s, None => self.parts.push(PartStyle { key: k, style: s }) }
    }
    /// Nome di una parte, per i pannelli.
    pub fn part_name(&self, k: Key) -> String {
        let s = self.series.get(k.s).map(|s| s.name.clone()).filter(|s| !s.is_empty());
        let i = k.i.and_then(|i| self.labels.get(i)).cloned();
        match (s, i) { (Some(s), Some(i)) if self.kind != ChartKind::Pie && self.series.len() > 1 => format!("{s}, {i}"), (_, Some(i)) => i, (Some(s), None) => s, _ => trf("ui.chart_series_n", &[(k.s + 1).to_string()]) }
    }
    pub fn has_negative_pie(&self) -> bool {
        self.kind == ChartKind::Pie && self.series.first().is_some_and(|s| s.v.iter().flatten().any(|v| *v < 0.))
    }
    fn pieces(&self) -> Vec<Piece> {
        let mut o: Vec<Piece> = vec![];
        let z = self.size();
        let r = self.frame();
        let mut area = r;
        if !self.title.s.trim().is_empty() {
            let b = path_bbox(&crate::text::outline(&self.title, None));
            area.y0 += (self.title_at().y - self.y + b.y1.max(self.title.size * 0.25) + z * 0.9).min(r.height() * 0.6);
        }
        let put = |o: &mut Vec<Piece>, s: &str, at: Point, align: f64, turn: f64| {
            let b = self.word(s);
            let w = path_bbox(&b).x1.max(0.);
            let m = Affine::translate(at.to_vec2()) * Affine::rotate(turn) * Affine::translate((-w * align, z * 0.35));
            o.push(Piece { path: m * b, key: None, line: false, faint: false });
        };
        // legenda in basso, su più righe se serve
        let keys: Vec<Key> = match self.kind {
            ChartKind::Pie => (0..self.labels.len()).filter(|i| self.series.first().is_some_and(|s| s.v.get(*i).copied().flatten().is_some_and(|v| v > 0.))).map(|i| Key { s: 0, i: Some(i) }).collect(),
            _ if self.series.len() > 1 => (0..self.series.len()).map(|s| Key { s, i: None }).collect(),
            _ => vec![],
        };
        if self.legend && !keys.is_empty() {
            let (max, row) = (r.width(), z * 1.7);
            let mut lines: Vec<Vec<(Key, String, f64)>> = vec![vec![]];
            let mut x = 0.;
            for k in keys {
                let s = self.fit(&self.part_name(k), max * 0.45);
                let w = self.wide(&s) + z * 2.4;
                if x + w > max && x > 0. {
                    if (lines.len() + 1) as f64 * row > area.height() * 0.35 { break }
                    lines.push(vec![]);
                    x = 0.;
                }
                lines.last_mut().unwrap().push((k, s, w));
                x += w;
            }
            area.y1 -= lines.len() as f64 * row + z * 0.4;
            for (j, l) in lines.iter().enumerate() {
                let mut x = r.x0 + (max - l.iter().map(|l| l.2).sum::<f64>()).max(0.) / 2.;
                let y = r.y1 - (lines.len() - j) as f64 * row + row / 2.;
                for (k, s, w) in l {
                    o.push(Piece { path: Rect::new(x, y - z * 0.4, x + z * 0.8, y + z * 0.4).to_path(0.1), key: Some(*k), line: false, faint: false });
                    put(&mut o, s, Point::new(x + z * 1.15, y), 0., 0.);
                    x += w;
                }
            }
        }
        if area.height() < z || area.width() < z { return o }
        if self.kind == ChartKind::Pie { self.pie(area, z, &mut o, &put) } else { self.axes(area, z, &mut o, &put) }
        o
    }
    fn pie(&self, area: Rect, z: f64, o: &mut Vec<Piece>, put: &dyn Fn(&mut Vec<Piece>, &str, Point, f64, f64)) {
        let v: Vec<(usize, f64)> = self.series.first().map(|s| s.v.iter().enumerate().filter_map(|(i, v)| v.filter(|v| *v > 0.).map(|v| (i, v))).collect()).unwrap_or_default();
        let top = v.iter().map(|v| v.1).fold(0., f64::max);
        let c = area.center();
        // spazio per le percentuali scritte fuori dagli spicchi stretti
        let rad = (area.width().min(area.height()) / 2. - z * 1.6).max(z * 0.5);
        if top <= 0. {
            o.push(Piece { path: ellipse_path(c, rad, rad), key: None, line: true, faint: true });
            return;
        }
        // prima diviso per il massimo: la somma non può traboccare
        let sum: f64 = v.iter().map(|v| v.1 / top).sum();
        let gap = (self.gap * rad * 0.06).min(rad * 0.1);
        let mut a = -FRAC_PI_2;
        let mut out: Vec<(f64, f64, String)> = vec![];
        for (i, x) in &v {
            let part = x / top / sum;
            let (a0, a1) = (a, a + part * TAU);
            a = a1;
            let key = Some(Key { s: 0, i: Some(*i) });
            let path = if part > 0.999999 { ellipse_path(c, rad, rad) } else {
                // lo stacco è uno spazio vero, largo uguale dal centro al bordo: niente fessure né linee da far combaciare
                let half = gap / 2.;
                let cut = if (a1 - a0) * rad > gap * 3. { (half / rad).asin() } else { 0. };
                let mid = (a0 + a1) / 2.;
                let tip = if cut > 0. { c + Vec2::from_angle(mid) * (half / ((a1 - a0) / 2.).sin().abs().max(half / rad * 1.2)) } else { c };
                let mut b = BezPath::new();
                b.move_to(tip);
                b.line_to(c + Vec2::from_angle(a0 + cut) * rad);
                b.extend(kurbo::Arc { center: c, radii: Vec2::new(rad, rad), start_angle: a0 + cut, sweep_angle: a1 - a0 - 2. * cut, x_rotation: 0. }.append_iter(0.01));
                b.close_path();
                b
            };
            o.push(Piece { path, key, line: false, faint: false });
            if self.values {
                let p = part * 100.;
                let s = format!("{}%", number(p, if p < 1. { 2 } else if p < 10. { 1 } else { 0 }, self.comma));
                out.push(((a0 + a1) / 2., part, s));
            }
        }
        // etichette fuori dal cerchio; quelle vicine si scostano, con una linea che le lega al loro spicchio
        let mut used: Vec<(bool, f64)> = vec![];
        for (m, _, s) in out {
            let d = Vec2::from_angle(m);
            let right = d.x >= 0.;
            let e = c + d * (rad + z * 0.9);
            let mut y = e.y;
            while used.iter().any(|(r, u)| *r == right && (u - y).abs() < z * 1.15) { y += if right { z * 0.3 } else { -z * 0.3 }; if !(area.y0 - z..area.y1 + z).contains(&y) { break } }
            if !(area.y0 - z..area.y1 + z).contains(&y) { continue }
            used.push((right, y));
            if (y - e.y).abs() > z * 0.2 { o.push(Piece { path: seg((c + d * rad).into(), (e.x, y)), key: None, line: true, faint: true }) }
            put(o, &s, Point::new(e.x + if right { z * 0.2 } else { -z * 0.2 }, y), if d.x.abs() < 0.25 { 0.5 } else if right { 0. } else { 1. }, 0.);
        }
    }
    fn axes(&self, area: Rect, z: f64, o: &mut Vec<Piece>, put: &dyn Fn(&mut Vec<Piece>, &str, Point, f64, f64)) {
        let all = || self.series.iter().flat_map(|s| s.v.iter().flatten().copied());
        let n = self.labels.len();
        let (lo, hi, st) = ticks(all().fold(0., f64::min), all().fold(0., f64::max), (area.height() / (z * 3.5)).clamp(2., 8.));
        let digits = if st >= 1. { 0 } else { (-st.log10().floor()).clamp(0., 12.) as usize };
        let count = ((hi - lo) / st).round().clamp(1., 40.) as usize;
        let marks: Vec<(f64, String)> = (0..=count).map(|i| { let v = lo + st * i as f64; let v = if v.abs() < st * 1e-6 { 0. } else { v }; (v, number(v, digits, self.comma)) }).collect();
        let left = marks.iter().map(|m| self.wide(&m.1)).fold(0., f64::max).min(area.width() * 0.4);
        let mut p = Rect::new(area.x0 + left + z * 0.8, area.y0 + z * 0.5, area.x1, area.y1 - z * 1.9);
        if self.values { p.y0 += z * 0.9 }
        let slot = p.width() / n.max(1) as f64;
        // etichette: dritte se ci stanno, altrimenti in diagonale e accorciate; se sono troppe se ne salta qualcuna
        let widest = self.labels.iter().map(|l| self.wide(l)).fold(0., f64::max);
        let slant = widest > slot * 0.92 && n > 1;
        let room = if slant { widest.min(area.height() * 0.3 / 0.707).min(area.width() * 0.45) } else { slot.max(z) };
        if slant { p.y1 = area.y1 - room * 0.707 - z * 1.4 }
        if p.height() < z || p.width() < z { return }
        let y = |v: f64| p.y1 - (v - lo) / (hi - lo) * p.height();
        for (v, s) in &marks {
            let q = y(*v);
            o.push(Piece { path: seg((p.x0, q), (p.x1, q)), key: None, line: true, faint: *v != 0. });
            put(o, s, Point::new(p.x0 - z * 0.6, q), 1., 0.);
        }
        let step = if n == 0 { 1 } else { ((z * 1.25) / slot).ceil().max(1.) as usize };
        for (i, l) in self.labels.iter().enumerate().step_by(step) {
            let x = p.x0 + slot * (i as f64 + 0.5);
            if slant {
                // un'etichetta in diagonale vicino al bordo sinistro si accorcia ancora: niente esce dal riquadro
                let s = self.fit(l, room.min((x - area.x0) / 0.707).max(z));
                put(o, &s, Point::new(x + z * 0.2, p.y1 + z * 0.9), 1., -std::f64::consts::FRAC_PI_4);
            } else { put(o, &self.fit(l, room), Point::new(x, p.y1 + z * 1.1), 0.5, 0.) }
        }
        if self.kind == ChartKind::Bars {
            let k = self.series.len().max(1) as f64;
            let inner = slot * (1. - self.gap.clamp(0., 0.95));
            let w = inner / k;
            // fra barre affiancate un filo d'aria, proporzionale
            let air = if k > 1. { w * 0.08 } else { 0. };
            for (s, se) in self.series.iter().enumerate() {
                for (i, v) in se.v.iter().enumerate() {
                    let Some(v) = v else { continue };
                    let x = p.x0 + slot * i as f64 + (slot - inner) / 2. + w * s as f64;
                    let (a, b) = (y(0.), y(*v));
                    if a != b { o.push(Piece { path: Rect::new(x + air / 2., a.min(b), x + w - air / 2., a.max(b)).to_path(0.1), key: Some(Key { s, i: Some(i) }), line: false, faint: false }) }
                    if self.values && w > z { put(o, &self.fit(&free(*v, self.comma), w.max(slot / k)), Point::new(x + w / 2., if *v < 0. { b + z * 0.8 } else { b - z * 0.8 }), 0.5, 0.) }
                }
            }
            return;
        }
        for (s, se) in self.series.iter().enumerate() {
            let key = Some(Key { s, i: None });
            let at = |i: usize, v: f64| Point::new(p.x0 + slot * (i as f64 + 0.5), y(v));
            // un valore che manca interrompe la linea; un punto isolato si vede come punto
            let (mut line, mut dots, mut run) = (BezPath::new(), BezPath::new(), vec![]);
            for i in 0..=se.v.len() {
                match se.v.get(i).copied().flatten() {
                    Some(v) => run.push(at(i, v)),
                    None => {
                        if run.len() == 1 || se.v.len() <= 40 { run.iter().for_each(|q| dots.extend(ellipse_path(*q, z * 0.3, z * 0.3))) }
                        if run.len() > 1 { run.iter().enumerate().for_each(|(k, q)| if k == 0 { line.move_to(*q) } else { line.line_to(*q) }) }
                        run.clear();
                    }
                }
            }
            if !line.elements().is_empty() { o.push(Piece { path: line, key, line: true, faint: false }) }
            if !dots.elements().is_empty() { o.push(Piece { path: dots, key, line: false, faint: false }) }
            if self.values && slot > z * 1.5 { for (i, v) in se.v.iter().enumerate() { if let Some(v) = v { put(o, &self.fit(&free(*v, self.comma), slot), at(i, *v) - Vec2::new(0., z), 0.5, 0.) } } }
        }
    }
    /// Tracciati con il loro aspetto. `ink`: aspetto di testi e assi.
    pub fn draw(&self, ink: &Style) -> Vec<(BezPath, Style)> {
        let z = self.size();
        let c = ink.iter().find(|s| s.visible).map(|s| s.paint().clone()).unwrap_or(Paint::Solid(Color::black()));
        let mut v: Vec<(BezPath, Style)> = vec![];
        for p in self.pieces() {
            let st = match (p.key, p.line) {
                (Some(k), false) => self.style_of(k, ink),
                // sulle linee il riempimento scelto diventa il colore del tratto
                (Some(k), true) => self.style_of(k, ink).into_iter().map(|mut s| {
                    if let Look::Fill { paint, .. } = &s.look { s.look = Look::Stroke(Stroke { paint: paint.clone(), cap: Cap::Round, join: Join::Round, ..Stroke::new(Color::black(), z * 0.24) }) }
                    s
                }).collect(),
                (None, true) => {
                    let mut s = AppItem::stroke(Stroke { paint: c.clone(), ..Stroke::new(Color::black(), z * 0.07) });
                    if p.faint { s.opacity = 0.25 }
                    vec![s]
                }
                (None, false) => ink.clone(),
            };
            v.push((p.path, st));
        }
        // titolo per ultimo, con i suoi stili
        let at = Affine::translate(self.title_at().to_vec2());
        for (r, b) in &crate::text::layout(&self.title, None).pieces {
            v.push((at * b.clone(), self.title.runs.get(*r).and_then(|r| r.f.style.clone()).unwrap_or_else(|| ink.clone())));
        }
        v
    }
    /// Parte sotto un punto: una barra, uno spicchio, una linea, una voce della legenda.
    pub fn part_at(&self, q: Point, tol: f64) -> Option<Key> {
        use kurbo::ParamCurveNearest;
        self.pieces().iter().rev().filter(|p| p.key.is_some()).find(|p| if p.line { p.path.segments().any(|s| s.nearest(q, 0.1).distance_sq.sqrt() < tol + self.size() * 0.2) } else { p.path.winding(q) != 0 }).and_then(|p| p.key)
    }
    pub fn part_path(&self, k: Key) -> BezPath {
        self.pieces().iter().filter(|p| p.key == Some(k) || (k.i.is_none() && p.key.is_some_and(|x| x.s == k.s))).flat_map(|p| p.path.elements().iter().copied()).collect()
    }
    /// Legge i numeri dal foglio. Errore se l'intervallo non è valido o non contiene più nulla: restano gli ultimi dati.
    pub fn read(&mut self, sh: &sheet::Sheet) -> Result<(), String> {
        let ((c0, r0), (c1, r1)) = sheet::parse_range(&self.range).ok_or_else(|| trf("ui.chart_bad_range", &[self.range.clone()]))?;
        let mut cache = Default::default();
        let mut t: Vec<Vec<sheet::Val>> = (r0..=r1).map(|r| (c0..=c1).map(|c| sh.get(&sheet::cell_name(c, r), &mut cache, 0)).collect()).collect();
        let blank = |v: &sheet::Val| matches!(v, sheet::Val::Str(s) if s.trim().is_empty());
        if t.iter().flatten().all(blank) { return Err(trf("ui.chart_empty_range", &[self.range.clone()])) }
        if self.flip { t = (0..t[0].len()).map(|c| t.iter().map(|r| r[c].clone()).collect()).collect() }
        let named = t[0].len() > 1;
        let first = named as usize;
        // intestazione: una prima riga di sole parole sopra ai numeri
        // "n/d" e simili nella prima riga sono dati mancanti, non nomi di serie
        let missing = |s: &str| matches!(s.trim().to_lowercase().as_str(), "" | "-" | "–" | "n/d" | "nd" | "n.d." | "n/a" | "na" | "nan" | "null" | "inf" | "-inf" | "infinity" | "-infinity");
        // angolo vuoto sopra ai nomi: è una tabella con intestazione, anche se le serie si chiamano 2025 e 2026
        let corner = t.len() > 1 && named && blank(&t[0][0]) && !blank(&t[1][0]) && !t[0].iter().all(blank);
        let head = corner || t.len() > 1 && t[0][first..].iter().all(|v| matches!(v, sheet::Val::Str(_))) && t[0][first..].iter().any(|v| !missing(&v.show())) && !t[0].iter().all(blank);
        // le righe vuote in fondo non contano
        while t.len() > 1 + head as usize && t.last().unwrap().iter().all(blank) { t.pop(); }
        let rows = &t[head as usize..];
        self.labels = rows.iter().enumerate().map(|(i, r)| if named { r[0].show() } else { (i + 1).to_string() }).collect();
        self.series = (first..t[0].len()).map(|c| Series {
            name: if head { t[0][c].show() } else { String::new() },
            v: rows.iter().map(|r| match &r[c] { sheet::Val::Num(v) if v.is_finite() && v.abs() < 1e200 => Some(*v), _ => None }).collect(),
        }).collect();
        // le colonne del tutto vuote in fondo non sono serie
        while self.series.len() > 1 && self.series.last().is_some_and(|s| s.name.is_empty() && s.v.iter().all(|v| v.is_none())) { self.series.pop(); }
        Ok(())
    }
}
/// Aggiorna i grafici con i numeri del foglio. Restituisce gli avvisi.
pub fn feed(d: &mut Doc) -> Vec<String> {
    let v: Vec<(Id, Chart)> = d.walk().iter().filter_map(|(n, _)| if let Kind::Chart(c) = &n.kind { Some((n.id, c.clone())) } else { None }).collect();
    let mut e = vec![];
    for (id, old) in v {
        let mut c = old.clone();
        if let Err(m) = c.read(&d.sheet) { e.push(m) }
        if c != old { d.edit(id, |n| n.kind = Kind::Chart(c)); }
    }
    e
}
/// Copia celle di esempio nella prima zona libera del foglio e ne restituisce l'intervallo.
pub fn sample(sh: &mut sheet::Sheet) -> String {
    let last = sh.cells.keys().filter_map(|k| sheet::parse_cell(k)).map(|c| c.1 + 1).max().unwrap_or(0);
    let r = if last == 0 { 0 } else { last + 1 };
    let rows = [["", tr("ui.chart_s1"), tr("ui.chart_s2")], [tr("ui.chart_q1"), "120", "90"], [tr("ui.chart_q2"), "180", "130"], [tr("ui.chart_q3"), "150", "160"], [tr("ui.chart_q4"), "230", "190"]];
    for (j, l) in rows.iter().enumerate() { for (i, s) in l.iter().enumerate() {
        if !s.is_empty() { sh.cells.insert(sheet::cell_name(i, r + j), s.to_string()); }
    } }
    format!("A{}:C{}", r + 1, r + 5)
}

/// Copia i dati di un grafico in celle nuove: da lì in poi cambia da solo.
pub fn copy_cells(sh: &mut sheet::Sheet, c: &Chart) -> String {
    let Some(((c0, r0), (c1, r1))) = sheet::parse_range(&c.range) else { return c.range.clone() };
    let last = sh.cells.keys().filter_map(|k| sheet::parse_cell(k)).map(|c| c.1 + 1).max().unwrap_or(0);
    let mut cache = Default::default();
    let v: Vec<(usize, usize, String)> = (r0..=r1).flat_map(|r| (c0..=c1).map(move |c| (c, r))).map(|(c, r)| (c - c0, r - r0 + last + 1, sh.get(&sheet::cell_name(c, r), &mut cache, 0).show())).collect();
    for (i, j, s) in v { if !s.is_empty() && j < 999 { sh.cells.insert(sheet::cell_name(i, j), s); } }
    format!("{}:{}", sheet::cell_name(0, last + 1), sheet::cell_name(c1 - c0, last + 1 + r1 - r0))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chart(kind: ChartKind, v: &[&str]) -> Chart {
        let mut sh = sheet::Sheet::default();
        for (i, s) in v.iter().enumerate() {
            sh.cells.insert(format!("A{}", i + 1), format!("voce {i}"));
            if !s.is_empty() { sh.cells.insert(format!("B{}", i + 1), s.to_string()); }
        }
        let mut c = Chart::new(kind, format!("A1:B{}", v.len().max(1)));
        let _ = c.read(&sh);
        c
    }
    fn ok(c: &Chart) -> Vec<(BezPath, Style)> {
        let v = c.draw(&vec![AppItem::fill(Paint::Solid(Color::black()))]);
        let f = c.frame().inflate(1., 1.);
        for (b, s) in &v {
            assert!(!b.elements().is_empty() && !s.is_empty());
            let r = b.bounding_box();
            assert!(r.is_finite(), "{c:?}");
            assert!(r.x0 >= f.x0 && r.x1 <= f.x1 && r.y0 >= f.y0 && r.y1 <= f.y1, "fuori: {r:?} da {f:?}, {:?} {:?}", c.kind, c.labels);
        }
        v
    }
    fn part(c: &Chart, i: usize) -> Rect { c.pieces().iter().rfind(|p| p.key == Some(Key { s: 0, i: Some(i) })).unwrap().path.bounding_box() }
    #[test]
    fn odd_data() {
        let many: Vec<String> = (0..500).map(|i| ((i * 37) % 91).to_string()).collect();
        let many: Vec<&str> = many.iter().map(|s| s.as_str()).collect();
        for k in [ChartKind::Bars, ChartKind::Lines, ChartKind::Pie] {
            for v in [&[][..], &["42"], &["0", "0", "0"], &["-30", "0", "50", "-10"], &["-5", "-9"], &["0,0001", "1000000"], &["NaN", "inf", "n/d", "", "12,5", "12.5"], &["=1/0", "=B1", "3"], &["1e308", "1e308"], &many[..]] {
                for vals in [false, true] {
                    let mut c = chart(k, v);
                    c.values = vals;
                    ok(&c);
                    (c.w, c.h) = (300., 80.);
                    ok(&c);
                    (c.w, c.h) = (30., 20.);
                    c.draw(&vec![]);
                }
            }
        }
        let c = chart(ChartKind::Bars, &["NaN", "inf", "n/d", "", "12,5", "12.5"]);
        assert_eq!(c.series[0].v, [None, None, None, None, Some(12.5), Some(12.5)]);
    }
    #[test]
    fn bars_and_zero() {
        let c = chart(ChartKind::Bars, &["-30", "0", "50", "-10"]);
        let (a, b, d) = (part(&c, 0), part(&c, 2), part(&c, 3));
        // le positive finiscono dove le negative cominciano: sulla linea dello zero
        assert!((a.y0 - b.y1).abs() < 1e-9 && (d.y0 - b.y1).abs() < 1e-9);
        assert!((b.height() / a.height() - 50. / 30.).abs() < 1e-6 && a.x1 < b.x0);
        assert_eq!(ticks(0., 0., 5.), (0., 1., 0.2));
        assert_eq!(ticks(-30., 50., 5.), (-40., 60., 20.));
        assert_eq!((number(1_000_000., 0, true).as_str(), number(-12.5, 2, true).as_str(), number(0.0001, 4, false).as_str()), ("1.000.000", "−12,5", "0.0001"));
    }
    #[test]
    fn pies() {
        let c = chart(ChartKind::Pie, &["7"]);
        let b = part(&c, 0);
        assert!(b.width() > 50. && (b.width() - b.height()).abs() < 0.1, "uno spicchio solo è un cerchio intero");
        // 75%, 24.95%, 0.05%: le aree tornano e la fetta minuscola c'è
        let mut c = chart(ChartKind::Pie, &["75", "24.95", "0.05"]);
        c.gap = 0.;
        let a: Vec<f64> = (0..3).map(|i| c.pieces().iter().rfind(|p| p.key == Some(Key { s: 0, i: Some(i) }) && !p.line).unwrap().path.area().abs()).collect();
        let t: f64 = a.iter().sum();
        assert!((a[0] / t - 0.75).abs() < 0.001 && (a[2] / t - 0.0005).abs() < 1e-5, "{a:?}");
        assert!(chart(ChartKind::Pie, &["5", "-3"]).has_negative_pie());
    }
    #[test]
    fn styles_survive() {
        let mut c = chart(ChartKind::Bars, &["1", "2", "3"]);
        let k = Key { s: 0, i: Some(1) };
        let red = vec![AppItem::fill(Paint::Solid(Color { space: Space::Spot("Oro".into(), [0., 0.2, 0.8, 0.1], 1.), a: 1. })), AppItem::stroke(Stroke::new(Color::black(), 2.))];
        c.set_style(k, red.clone());
        let mut sh = sheet::Sheet::default();
        for (a, b) in [("A1", "x"), ("B1", "9"), ("A2", "y"), ("B2", "=SOMMA(B1;1)*1.22"), ("A3", "z"), ("B3", "1")] { sh.cells.insert(a.into(), b.into()); }
        c.read(&sh).unwrap();
        assert_eq!(c.series[0].v, [Some(9.), Some(12.2), Some(1.)]);
        for kind in [ChartKind::Lines, ChartKind::Pie, ChartKind::Bars] { c.kind = kind; ok(&c); assert_eq!(c.style_of(k, &vec![]), red); }
        // serie che si chiamano come anni
        let mut y = sheet::Sheet::default();
        for (a, b) in [("B1", "2025"), ("C1", "2026"), ("A2", "x"), ("B2", "1"), ("C2", "2")] { y.cells.insert(a.into(), b.into()); }
        let mut g = Chart::new(ChartKind::Bars, "A1:C2".into());
        g.read(&y).unwrap();
        assert_eq!((g.series[1].name.as_str(), &g.series[1].v[..]), ("2026", &[Some(2.)][..]));
        // celle sparite: avviso, e il grafico resta com'era
        let old = c.clone();
        assert!(c.read(&sheet::Sheet::default()).is_err() && c == old);
        c.range = "pippo".into();
        assert!(c.read(&sh).is_err());
    }
    #[test]
    fn long_labels_stay_inside() {
        let mut sh = sheet::Sheet::default();
        for i in 0..40 { sh.cells.insert(format!("A{}", i + 1), format!("Fatturato quarto trimestre divisione nord {i}")); sh.cells.insert(format!("B{}", i + 1), format!("{}", i % 7)); }
        for k in [ChartKind::Bars, ChartKind::Lines, ChartKind::Pie] { let mut c = Chart::new(k, "A1:B40".into()); c.read(&sh).unwrap(); ok(&c); }
    }
}
