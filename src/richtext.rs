//! Testo con stili misti: tratti con carattere, misura, colore e aspetto propri.
use crate::app::*;
use crate::i18n::tr;
use crate::icons;
use crate::model::*;
use std::ops::Range;

impl Fmt {
    fn plain(&self) -> bool { *self == Fmt::default() }
}
impl Text {
    /// Tratti che coprono esattamente il testo, anche se le lunghezze salvate non tornano.
    pub fn spans(&self) -> Vec<(Range<usize>, Fmt)> {
        let (mut v, mut a) = (vec![], 0usize);
        for r in &self.runs {
            let mut e = a.saturating_add(r.n).min(self.s.len());
            while !self.s.is_char_boundary(e) { e += 1 }
            v.push((a..e, r.f.clone()));
            a = e;
        }
        if a < self.s.len() || v.is_empty() { v.push((a..self.s.len(), Fmt::default())) }
        v
    }
    fn set_spans(&mut self, v: Vec<(Range<usize>, Fmt)>) {
        self.runs.clear();
        for (r, f) in v {
            if r.is_empty() { continue }
            match self.runs.last_mut() { Some(l) if l.f == f => l.n += r.len(), _ => self.runs.push(Run { n: r.len(), f }) }
        }
        if self.runs.iter().all(|r| r.f.plain()) { self.runs.clear() }
    }
    pub fn fmt_at(&self, at: usize) -> Fmt {
        self.spans().into_iter().find(|s| s.0.contains(&at)).or(self.spans().pop()).map(|s| s.1).unwrap_or_default()
    }
    /// Cambia lo stile delle lettere in `r`.
    pub fn format(&mut self, r: Range<usize>, f: impl Fn(&mut Fmt)) {
        let mut v = vec![];
        for (s, m) in self.spans() {
            let (a, b) = (r.start.clamp(s.start, s.end), r.end.clamp(s.start, s.end));
            let mut n = m.clone();
            f(&mut n);
            v.extend([(s.start..a, m.clone()), (a..b.max(a), n), (b.max(a)..s.end, m)]);
        }
        self.set_spans(v);
    }
    /// Sostituisce il testo lasciando ogni stile sulle sue lettere. `caret`: dove si trova il cursore dopo la modifica.
    /// Le lettere nuove prendono `new`, se dato, altrimenti lo stile di quelle subito prima.
    pub fn set_str(&mut self, s: &str, caret: Option<usize>, new: Option<&[Run]>) {
        if s == self.s { return }
        let (a, b) = (self.s.clone(), s);
        let caret = caret.filter(|c| b.is_char_boundary(*c));
        // parte finale rimasta uguale; con lettere ripetute è il cursore a dire quali sono nuove
        let mut tail: usize = a.chars().rev().zip(b.chars().rev()).take_while(|(x, y)| x == y).map(|c| c.0.len_utf8()).sum();
        if let Some(c) = caret { tail = tail.min(b.len() - c) }
        let head: usize = a[..a.len() - tail].chars().zip(b[..b.len() - tail].chars()).take_while(|(x, y)| x == y).map(|c| c.0.len_utf8()).sum();
        if self.runs.is_empty() && new.is_none() { self.s = s.into(); return }
        let (cut, ins) = (head..a.len() - tail, b.len() - tail - head);
        // scrivendo al posto di una selezione resta lo stile di quella
        let like = if !cut.is_empty() { self.fmt_at(cut.start) } else { self.fmt_at(head.saturating_sub(1)) };
        let old = self.spans();
        let part = |r: Range<usize>| old.iter().map(|(s, f)| (s.start.clamp(r.start, r.end)..s.end.clamp(r.start, r.end), f.clone())).collect::<Vec<_>>();
        let mut v = part(0..head);
        match new {
            Some(n) if n.iter().map(|r| r.n).sum::<usize>() == ins => v.extend(n.iter().map(|r| (0..r.n, r.f.clone()))),
            Some([r]) => v.push((0..ins, r.f.clone())),
            _ => v.push((0..ins, like)),
        }
        v.extend(part(cut.end..a.len()));
        self.s = s.into();
        self.set_spans(v);
    }
    /// Copia dei tratti in un intervallo.
    pub fn runs_in(&self, r: Range<usize>) -> Vec<Run> {
        self.spans().into_iter().map(|(s, f)| Run { n: s.end.clamp(r.start, r.end) - s.start.clamp(r.start, r.end), f }).filter(|r| r.n > 0).collect()
    }
}

/// Parte di un oggetto su cui agiscono i pannelli: alcune lettere, o un pezzo di grafico.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Text(Id, Range<usize>),
    Chart(Id, crate::chart::Key),
    /// una zona di una rete a bordi condivisi
    Face(Id, usize),
}
impl Part {
    pub fn id(&self) -> Id { match self { Part::Text(i, _) | Part::Chart(i, _) | Part::Face(i, _) => *i } }
    /// L'oggetto come se fosse fatto solo della parte scelta: i pannelli leggono e scrivono qui.
    pub fn view(&self, n: &Node) -> Node {
        let mut o = n.clone();
        match self {
            Part::Text(_, r) => {
                let Some(t) = o.text_mut() else { return o };
                let f = t.fmt_at(r.start);
                if let Some(v) = f.family { t.family = v }
                if let Some(v) = f.size { t.size = v }
                if let Some(v) = f.weight { t.weight = v }
                if let Some(v) = f.italic { t.italic = v }
                if let Some(v) = f.spacing { t.spacing = v }
                if let Some(s) = f.style { o.style = s }
            }
            Part::Chart(_, k) => if let Kind::Chart(c) = &n.kind { o.style = c.style_of(*k, &n.style) },
            Part::Face(_, k) => if let Kind::Net(net) = &n.kind { o.style = net.faces.get(*k).and_then(|f| f.paint.clone()).map(AppItem::fill).into_iter().collect() },
        }
        o
    }
    /// Riporta sull'oggetto vero ciò che è cambiato nella sua vista.
    pub fn store(&self, n: &mut Node, before: &Node, after: Node) {
        let real = n.clone();
        *n = after;
        let style = std::mem::replace(&mut n.style, real.style.clone());
        let changed = style != before.style;
        match self {
            Part::Text(_, r) => {
                let (Some(b), Some(o)) = (before.text(), real.text()) else { return };
                let Some(t) = n.text_mut() else { return };
                let now = t.clone();
                (t.family, t.size, t.weight, t.italic, t.spacing) = (o.family.clone(), o.size, o.weight, o.italic, o.spacing);
                let r = r.start.min(t.s.len())..r.end.min(t.s.len());
                t.format(r, |f| {
                    if now.family != b.family { f.family = Some(now.family.clone()) }
                    if now.size != b.size { f.size = Some(now.size) }
                    if now.weight != b.weight { f.weight = Some(now.weight) }
                    if now.italic != b.italic { f.italic = Some(now.italic) }
                    if now.spacing != b.spacing { f.spacing = Some(now.spacing) }
                    if changed { f.style = Some(style.clone()) }
                });
            }
            Part::Chart(_, k) => if let (Kind::Chart(c), true) = (&mut n.kind, changed) { c.set_style(*k, style) },
            Part::Face(_, k) => if let (Kind::Net(net), true) = (&mut n.kind, changed) {
                if let Some(f) = net.faces.get_mut(*k) { f.paint = style.iter().rev().find(|s| matches!(s.look, Look::Fill { .. })).map(|s| s.paint().clone()) }
            },
        }
    }
}
/// Cambiando carattere, misura o peso di tutto il testo, i tratti diversi seguono: le proporzioni restano.
pub fn follow(n: &mut Node, before: &Node) {
    let (Some(b), Some(t)) = (before.text().cloned(), n.text_mut()) else { return };
    if t.runs.is_empty() || t.runs != b.runs { return }
    let (fam, k) = (t.family != b.family, t.size / b.size.max(1e-6));
    let (w, i) = (t.weight != b.weight, t.italic != b.italic);
    t.format(0..t.s.len(), |f| {
        if fam { f.family = None }
        if w { f.weight = None }
        if i { f.italic = None }
        if let Some(s) = &mut f.size { *s *= k }
    });
}

/// Testo in modifica.
#[derive(Default)]
pub struct Editor {
    /// lettere selezionate, in byte (vuoto = solo il cursore)
    pub sel: Range<usize>,
    /// stile scelto senza selezione: vale per ciò che si scriverà lì
    next: Option<(usize, Fmt)>,
    /// ultimo pezzo copiato, con i suoi stili
    clip: Option<(String, Vec<Run>)>,
    /// selezione da imporre al campo di testo
    pub want: Option<Range<usize>>,
}
fn byte(s: &str, c: usize) -> usize { s.char_indices().nth(c).map_or(s.len(), |c| c.0) }
fn count(s: &str, b: usize) -> usize { s.char_indices().take_while(|c| c.0 < b).count() }
impl App {
    /// Riquadro di scrittura sotto il testo. Le modifiche si vedono subito sulla tela.
    pub fn text_box(&mut self, ui: &mut egui::Ui, id: Id, at: egui::Pos2, focus: bool) -> bool {
        // Annulla e Ripristina valgono per tutto il documento: gli stili tornano insieme alle lettere
        let undo = ui.input_mut(|i| {
            let c = egui::Modifiers::COMMAND;
            if i.consume_key(c | egui::Modifiers::SHIFT, egui::Key::Z) || i.consume_key(c, egui::Key::Y) { Some(true) } else if i.consume_key(c, egui::Key::Z) { Some(false) } else { None }
        });
        if let Some(r) = undo { self.undo(r) }
        let Some(t) = self.t().doc.node(id).and_then(|n| n.text().cloned()) else { return true };
        crate::text::show_in_ui(ui.ctx(), &t.s);
        let look = self.t().doc.node(id).map(|n| n.style.clone()).unwrap_or_default();
        let mut s = t.s.clone();
        let mut done = false;
        let mut set: Option<Fmt> = None;
        let mut clear: Option<Range<usize>> = None;
        let (kb, ki) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::COMMAND, egui::Key::B), i.consume_key(egui::Modifiers::COMMAND, egui::Key::I)));
        // copia interna: con le lettere viaggiano anche gli stili. Prima del campo, che tagliando svuota la selezione
        let sel = self.ed.sel.clone();
        if !sel.is_empty() && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy | egui::Event::Cut))) {
            if let Some(p) = t.s.get(sel.clone()) { self.ed.clip = Some((p.into(), t.runs_in(sel))) }
        }
        let fid = egui::Id::new(("scrivi", id));
        if let Some(w) = self.ed.want.take() {
            let mut st = egui::text_edit::TextEditState::load(ui.ctx(), fid).unwrap_or_default();
            let c = |b: usize| egui::text::CCursor::new(count(&s, b));
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(c(w.start), c(w.end))));
            st.store(ui.ctx(), fid);
        }
        let mut caret = self.ed.sel.end;
        egui::Area::new(egui::Id::new(("testo", id))).fixed_pos(at).constrain_to(ui.clip_rect()).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let cur = if self.ed.sel.is_empty() { self.ed.next.as_ref().filter(|n| n.0 == caret).map(|n| n.1.clone()).unwrap_or_else(|| t.fmt_at(caret.saturating_sub(1))) } else { t.fmt_at(self.ed.sel.start) };
                ui.horizontal(|ui| {
                    let mut f = cur.clone();
                    let (bold, it) = (f.weight.unwrap_or(t.weight) >= 600, f.italic.unwrap_or(t.italic));
                    if ui.selectable_label(bold, egui::RichText::new(tr("ui.bold_letter")).strong()).on_hover_text(tr("ui.bold_hint")).clicked() || kb { f.weight = Some(if bold { 400 } else { 700 }) }
                    if ui.selectable_label(it, egui::RichText::new(tr("ui.italic_letter")).italics()).on_hover_text(tr("ui.italic_hint")).clicked() || ki { f.italic = Some(!it) }
                    let mut z = f.size.unwrap_or(t.size);
                    if ui.add(egui::DragValue::new(&mut z).range(1. ..=5000.).speed(0.3).max_decimals(1)).on_hover_text(tr("ui.size")).changed() { f.size = Some(z) }
                    let st = f.style.clone().unwrap_or(look.clone());
                    let i = st.iter().position(|s| matches!(s.look, Look::Fill { .. }));
                    let mut c = i.map(|i| st[i].paint().main_color()).unwrap_or(Color::black());
                    if crate::panels::swatch(ui, &mut c) {
                        let mut st = st;
                        match i { Some(i) => *st[i].paint_mut() = Paint::Solid(c), None => st.insert(0, AppItem::fill(Paint::Solid(c))) }
                        f.style = Some(st);
                    }
                    for (k, n, d) in [(0.33, "ui.superscript", "x²"), (-0.18, "ui.subscript", "x₂")] {
                        let on = f.shift == Some(k);
                        if ui.selectable_label(on, d).on_hover_text(tr(n)).clicked() { (f.shift, f.size) = if on { (None, None) } else { (Some(k), Some(t.size * 0.6)) } }
                    }
                    let r = if self.ed.sel.is_empty() { 0..t.s.len() } else { self.ed.sel.clone() };
                    let some = t.runs_in(r.clone()).iter().any(|r| !r.f.plain()) || !cur.plain();
                    let tip = tr(if self.ed.sel.is_empty() { "ui.clear_formatting_all" } else { "ui.clear_formatting" });
                    // senza stili da togliere il pulsante non c'è
                    if some && icons::button(ui, icons::PLAIN, 18., false, tip).clicked() { clear = Some(r) }
                    if f != cur { set = Some(f) }
                });
                let mut layouter = |ui: &egui::Ui, s: &str, w: f32| ui.fonts(|f| f.layout_job(job(&t, &look, s, w)));
                let r = egui::TextEdit::multiline(&mut s).id(fid).desired_width(320.).desired_rows(2).hint_text(tr("ui.type_your_text_here")).layouter(&mut layouter).show(ui);
                if focus { r.response.request_focus() }
                if let Some(c) = r.state.cursor.char_range() {
                    let (a, b) = (byte(&s, c.primary.index), byte(&s, c.secondary.index));
                    self.ed.sel = a.min(b)..a.max(b);
                    caret = a;
                }
                // tenere la selezione visibile anche mentre si usano i pannelli
                r.state.store(ui.ctx(), fid);
                ui.horizontal(|ui| {
                    done = ui.button(tr("ui.done")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
                    ui.weak(tr("ui.select_letters_to_style"));
                });
            });
        });
        if s != t.s {
            let n = self.ed.next.take();
            let clip = self.ed.clip.clone();
            let pasted = ui.input(|i| i.events.iter().find_map(|e| if let egui::Event::Paste(p) = e { Some(p.clone()) } else { None }));
            self.raw_change(tr("ui.edit_text"), |d| d.edit(id, |x| if let Some(t) = x.text_mut() {
                let new = match (&clip, &pasted) {
                    (Some((c, r)), Some(p)) if c == p => Some(r.clone()),
                    _ => n.map(|n| vec![Run { n: 0, f: n.1 }]),
                };
                // cancellato tutto: il primo stile resta pronto per ciò che si riscrive
                let first = t.s.chars().next().map(|_| t.fmt_at(0));
                t.set_str(&s, Some(caret), new.as_deref());
                if let (true, Some(f)) = (t.s.is_empty(), first) { if !f.plain() { t.runs = vec![Run { n: 0, f }] } }
            }));
        }
        if let Some(r) = clear {
            self.ed.next = None;
            self.raw_change(tr("ui.clear_styles"), |d| d.edit(id, |n| if let Some(t) = n.text_mut() { if r.len() == t.s.len() { t.runs.clear() } else { t.format(r, |f| *f = Fmt::default()) } }));
        } else if let Some(f) = set {
            if self.ed.sel.is_empty() { self.ed.next = Some((caret, f)) } else {
                let r = self.ed.sel.clone();
                let was = t.fmt_at(r.start);
                self.raw_change(tr("ui.text_style"), |d| d.edit(id, |n| if let Some(t) = n.text_mut() {
                    t.format(r, |x| {
                        // solo ciò che è cambiato: il resto di ogni lettera non si tocca
                        if f.plain() { return *x = Fmt::default() }
                        if f.weight != was.weight { x.weight = f.weight }
                        if f.italic != was.italic { x.italic = f.italic }
                        if f.size != was.size { x.size = f.size }
                        if f.shift != was.shift { x.shift = f.shift }
                        if f.style != was.style { x.style = f.style.clone() }
                    });
                }));
            }
        }
        done
    }
}
/// Il testo nel campo di scrittura, con i colori veri quando si leggono sul fondo scuro.
fn job(t: &Text, look: &Style, s: &str, w: f32) -> egui::text::LayoutJob {
    let mut k = t.clone();
    k.set_str(s, None, None);
    let mut j = egui::text::LayoutJob::default();
    j.wrap.max_width = w;
    for (r, f) in k.spans() {
        let c = f.style.as_ref().unwrap_or(look).iter().find(|s| matches!(s.look, Look::Fill { .. })).map(|s| s.paint().main_color());
        let c = c.map(|c| crate::color::to_rgba(&c)).filter(|c| c[0] * 0.3 + c[1] * 0.6 + c[2] * 0.1 > 0.25).unwrap_or([0.85, 0.85, 0.85, 1.]);
        let b = f.weight.unwrap_or(t.weight) >= 600;
        let col = egui::Color32::from_rgb(crate::color::b8(c[0]), crate::color::b8(c[1]), crate::color::b8(c[2]));
        j.append(&s[r], 0., egui::TextFormat {
            font_id: egui::FontId::proportional(13.), color: col, italics: f.italic.unwrap_or(t.italic),
            underline: if b != (t.weight >= 600) { egui::Stroke::new(1_f32, col) } else { egui::Stroke::NONE }, ..Default::default()
        });
    }
    j
}

#[cfg(test)]
mod tests {
    use super::*;
    fn text(s: &str) -> Text { crate::demo::text(s, 0., 0., 20., 400, Color::black()).text().unwrap().clone() }
    fn bold(f: &mut Fmt) { f.weight = Some(700) }
    fn show(t: &Text) -> String { t.spans().iter().map(|(r, f)| format!("[{}{}]", if f.weight == Some(700) { "*" } else { "" }, &t.s[r.clone()])).collect() }
    #[test]
    fn styles_stay_on_their_letters() {
        let mut t = text("ciao mondo bello");
        t.format(5..10, bold);
        assert_eq!(show(&t), "[ciao ][*mondo][ bello]");
        // prima, dentro, dopo; lettere nuove come quella che precede
        t.set_str("oh, ciao mondo bello", Some(4), None);
        assert_eq!(show(&t), "[oh, ciao ][*mondo][ bello]");
        t.set_str("oh, ciao mooondo bello", Some(13), None);
        assert_eq!(show(&t), "[oh, ciao ][*mooondo][ bello]");
        // cancellare a cavallo di due stili
        t.set_str("oh, cindo bello", Some(6), None);
        assert_eq!(show(&t), "[oh, ci][*ndo][ bello]");
        t.set_str("", Some(0), None);
        assert!(t.runs.is_empty());
        // lettere uguali al confine: decide il cursore
        let mut t = text("aabb");
        t.format(2..4, bold);
        t.set_str("aaabb", Some(3), None);
        assert_eq!(show(&t), "[aaa][*bb]");
        t.set_str("aaabbb", Some(6), None);
        assert_eq!(show(&t), "[aaa][*bbb]");
        // incollare con gli stili
        let r = t.runs_in(2..4);
        t.set_str("aababbb", Some(4), Some(&r));
        assert_eq!(t.runs.iter().map(|r| r.n).sum::<usize>(), t.s.len());
    }
    #[test]
    fn vertical() {
        use crate::scene::local_bounds;
        let mut d = Doc::new(400., 400.);
        let l = d.layers[0].id;
        let mut n = crate::demo::text("Vezeria\nab", 100., 50., 20., 400, Color::black());
        let b = |t: &Text| path_bbox(&crate::text::outline(t, None));
        let flat = b(n.text().unwrap());
        n.text_mut().unwrap().dir = Dir::Rl;
        // coricate: colonne centrate sull'origine, la seconda a sinistra, stessa lunghezza
        let v = b(n.text().unwrap());
        assert!((v.height() - flat.width()).abs() < 0.01 && v.x0 < -25. && v.x1 < 12., "{v:?} {flat:?}");
        n.text_mut().unwrap().dir = Dir::Lr;
        assert!(b(n.text().unwrap()).x1 > 25.);
        // dritte: una sotto l'altra, ognuna centrata, il cursore trova la sua lettera
        n.text_mut().unwrap().orient = Orient::Upright;
        let t = n.text().unwrap();
        let c = crate::text::layout(t, None);
        assert_eq!(c.cells.len(), 9);
        assert!(c.cells.windows(2).take(6).all(|w| w[1].m.translation().y > w[0].m.translation().y + 15. && (w[1].m.translation().x - w[0].m.translation().x).abs() < 1e-6));
        assert!(b(t).height() > 7. * 15.);
        // riquadro: a capo in altezza; l'angolo resta fermo cambiando direzione; salvato e riaperto uguale
        let t = n.text_mut().unwrap();
        (t.s, t.box_w, t.dir, t.orient) = ("uno due tre quattro cinque".into(), Some(90.), Dir::Horizontal, Orient::Auto);
        let id = crate::ops::add(&mut d, l, n);
        let at = |d: &Doc| { let n = d.node(id).unwrap(); n.xf.transform_rect_bbox(local_bounds(d, n)) };
        let a = at(&d);
        crate::ops::set_dir(&mut d, id, Dir::Rl);
        let z = at(&d);
        assert!((z.origin() - a.origin()).hypot() < 1e-6 && z.height() == 90. && z.width() > 60., "{a:?} {z:?}");
        assert!(b(d.node(id).unwrap().text().unwrap()).height() <= 90.);
        let s = crate::svg_out::export(&d, Some(&Default::default()), None);
        assert!(crate::svg_out::restore(&s).unwrap().unwrap().doc == d);
        // da un altro programma
        let o = crate::svg_in::import("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 200 200'><text x='100' y='100' style='writing-mode:tb;text-orientation:upright' text-anchor='middle' font-size='20'>abc</text></svg>").unwrap().0;
        let (n, w) = o.walk().into_iter().find(|n| n.0.text().is_some()).unwrap();
        let t = n.text().unwrap();
        assert_eq!((t.dir, t.orient, t.align), (Dir::Rl, Orient::Upright, 1));
        let r = w.transform_rect_bbox(local_bounds(&o, &n));
        assert!((r.center() - kurbo::Point::new(100., 100.)).hypot() < 6., "{r:?}");
    }
    #[test]
    fn any_utf8() {
        let s = "è à ù È € ® ™ 👩‍🚀 fi日本e\u{301}\n\n\tfine ";
        let ix: Vec<usize> = s.char_indices().map(|c| c.0).chain([s.len()]).collect();
        for (i, a) in ix.iter().enumerate() { for b in &ix[i..] {
            let mut t = text(s);
            t.format(*a..*b, |f| { bold(f); f.size = Some(31.) });
            assert_eq!(t.spans().iter().map(|r| r.0.len()).sum::<usize>(), s.len());
            let l = crate::text::layout(&t, None);
            assert!(l.cells.iter().all(|c| c.m.is_finite() && c.adv.is_finite()));
            let cut = format!("{}{}", &s[..*a], &s[*b..]);
            t.set_str(&cut, Some(*a), None);
            assert!(t.runs.is_empty() || t.runs.iter().map(|r| r.n).sum::<usize>() == cut.len());
        } }
        // lunghezze sbagliate in un file rovinato: mai un errore, mai metà carattere
        let mut t = text("èèè");
        t.runs = vec![Run { n: 1, f: Fmt { weight: Some(700), ..Default::default() } }, Run { n: 400, f: Default::default() }];
        assert_eq!(show(&t), "[*è][èè]");
        crate::text::layout(&t, None);
    }
    #[test]
    fn layout_rules() {
        let b = |t: &Text| path_bbox(&crate::text::outline(t, None));
        // cambiare solo colore non sposta nulla
        let a = text("AV To Tavolo");
        let mut c = a.clone();
        c.format(1..2, |f| f.style = Some(vec![AppItem::fill(Paint::Solid(Color::rgb(1., 0., 0.)))]));
        assert!((b(&a).width() - b(&c).width()).abs() < 1e-6);
        assert_eq!(crate::text::layout(&c, None).pieces.len(), 3);
        // misure diverse: stessa linea di base, e righe che non si toccano
        let mut t = text("piccolo GRANDE piccolo\nsotto");
        t.size = 12.;
        t.format(8..14, |f| f.size = Some(48.));
        let l = crate::text::layout(&t, None);
        let y: Vec<f64> = l.cells.iter().map(|c| c.m.translation().y).collect();
        assert!(y[..22].iter().all(|v| *v == y[0]) && y[22] > y[0]);
        let mut t = text("sopra\nGRANDE");
        t.size = 12.;
        t.format(6..12, |f| f.size = Some(48.));
        let l = crate::text::layout(&t, None);
        assert!(l.cells[5].m.translation().y - l.cells[5].up > l.cells[0].m.translation().y - 1.);
        // riquadro più stretto di una parola: una parola per riga, e si ferma
        let mut t = text("parola lunghissima  qui");
        t.format(7..12, |f| f.size = Some(60.));
        t.box_w = Some(0.5);
        let l = crate::text::layout(&t, None);
        assert!(l.cells.len() > 15);
        // apice: più in alto
        let mut t = text("m2");
        t.format(1..2, |f| (f.shift, f.size) = (Some(0.33), Some(12.)));
        assert!(b(&t).y0 < b(&text("m2")).y0 + 8.);
        // un simbolo che manca arriva da un altro carattere, senza cambiare gli altri
        let l = crate::text::layout(&text("a✓b"), None);
        assert_eq!(l.cells.len(), 3);
    }
    #[test]
    fn part_view_round_trip() {
        let mut n = crate::demo::text("uno due tre", 0., 0., 20., 400, Color::black());
        let p = Part::Text(n.id, 4..7);
        let v = p.view(&n);
        let mut after = v.clone();
        *after.style[0].paint_mut() = Paint::Solid(Color::cmyk(0., 1., 0., 0.));
        after.text_mut().unwrap().size = 33.;
        after.text_mut().unwrap().align = 1;
        p.store(&mut n, &v, after);
        let t = n.text().unwrap();
        assert_eq!((t.size, t.align, t.runs.len()), (20., 1, 3));
        assert_eq!(t.runs[1].f.size, Some(33.));
        assert_eq!(n.style[0].paint(), &Paint::Solid(Color::black()));
        assert!(matches!(t.runs[1].f.style.as_ref().unwrap()[0].paint(), Paint::Solid(c) if matches!(c.space, Space::Cmyk(_))));
        // misura cambiata a tutto il testo: le proporzioni restano
        let b = n.clone();
        n.text_mut().unwrap().size = 40.;
        follow(&mut n, &b);
        assert_eq!(n.text().unwrap().runs[1].f.size, Some(66.));
    }
}
