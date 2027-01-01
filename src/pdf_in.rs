//! Apre i PDF e i file .ai che contengono un PDF. hayro legge il file e dice che cosa disegnare; qui ogni disegno
//! diventa un oggetto di Vezeria: tracciati, tratti, gradienti, motivi, ritagli, immagini e, se il carattere è
//! installato, testo che si può riscrivere. Ciò che non ha un equivalente diventa un'immagine, e lo si dice.
use crate::geom::{self, Op};
use crate::i18n::{tr, trf};
use crate::model::{self, *};
use hayro_interpret::encode::EncodedShadingType;
use hayro_interpret::font::{FontQuery, Glyph, GlyphRun};
use hayro_interpret::gradient::SvgGradientKind;
use hayro_interpret::hayro_cmap::BfString;
use hayro_interpret::hayro_syntax::object::{Array, Dict, Name, Object};
use hayro_interpret::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro_interpret::pattern::Pattern as PdfPattern;
use hayro_interpret::{
    interpret_page, CacheKey, ClipPath, Context, Device, DrawMode, DrawProps, FillRule, Function, Image, ImageDrawProps, InterpreterCache, InterpreterSettings,
    MaskType, Paint as PdfPaint, SoftMask, StrokeProps, TransformExt,
};
use kurbo::{Affine, BezPath, ParamCurve, Point, Rect, Shape, Vec2};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::sync::Arc;

/// Punti tipografici in pixel del documento.
const PX: f64 = 96. / 72.;
/// Distanza fra una pagina e l'altra.
const GAP: f64 = 60.;

pub fn is_pdf(b: &[u8]) -> bool { b[..b.len().min(1024)].windows(5).any(|w| w == b"%PDF-") }
fn load(b: Vec<u8>) -> Result<Pdf, String> {
    Pdf::new(b).map_err(|e| match e {
        LoadPdfError::Decryption(DecryptionError::PasswordProtected) => tr("ui.pdf_password").to_string(),
        _ => tr("ui.pdf_unreadable").to_string(),
    })
}
/// Quante pagine ha.
pub fn pages(b: &[u8]) -> Result<usize, String> {
    if !is_pdf(b) { return Err(tr("ui.ai_without_pdf").into()) }
    let b = b.to_vec();
    guard(move || load(b).map(|p| p.pages().len()))
}
/// Un file rovinato non deve chiudere il programma.
fn guard<R: Send>(f: impl FnOnce() -> Result<R, String> + Send) -> Result<R, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::svg_in::roomy(f))).unwrap_or_else(|_| Err(tr("ui.pdf_unreadable").into()))
}
/// Importa le pagine scelte (da zero). Restituisce il documento e ciò che non si è potuto tenere.
pub fn import(b: Vec<u8>, which: std::ops::Range<usize>) -> Result<(Doc, Vec<String>), String> {
    if !is_pdf(&b) { return Err(tr("ui.ai_without_pdf").into()) }
    guard(move || {
        let pdf = load(b)?;
        let all = pdf.pages();
        let which: Vec<usize> = which.filter(|i| *i < all.len()).collect();
        if which.is_empty() { return Err(tr("ui.pdf_unreadable").into()) }
        let cache = InterpreterCache::new();
        // i caratteri che il file nomina ma non contiene si cercano fra quelli installati
        let set = InterpreterSettings { font_resolver: Arc::new(|q| match q {
            FontQuery::Standard(s) => Some(s.get_font_data()),
            FontQuery::Fallback(f) => {
                let asian = f.character_collection.as_ref().and_then(|c| { let c = format!("{c:?}"); [("Japan", '\u{3042}'), ("Korea", '\u{AC00}'), ("KR", '\u{AC00}'), ("CNS", '\u{7684}'), ("GB", '\u{7684}')].iter().find(|k| c.contains(k.0)).map(|k| k.1) });
                let names: Vec<&str> = [&f.post_script_name, &f.font_name, &f.font_family].into_iter().flatten().map(|s| s.as_str()).collect();
                match crate::text::stand_in(&names, f.font_weight.max(if f.is_bold { 700 } else { 0 }) as u16, f.is_italic, asian) {
                    Some((d, i)) => Some((d as _, i)),
                    None => Some(f.pick_standard_font().get_font_data()),
                }
            }
        }), ..Default::default() };
        let (spots, bent) = spots(&pdf);
        let mut g = Sink { spots, bent, old: old_fonts(&pdf), absent: absent_fonts(&pdf), ..Sink::new() };
        let mut doc = Doc::new(1., 1.);
        doc.layers.clear();
        doc.boards.clear();
        let cols = if which.len() <= 4 { which.len() } else { (which.len() as f64).sqrt().ceil() as usize };
        let (mut x, mut y, mut tall) = (0., 0., 0f64);
        for (k, i) in which.iter().enumerate() {
            let page = &all[*i];
            let (w, h) = page.render_dimensions();
            let (w, h) = ((w as f64 * PX).clamp(1., 2e5), (h as f64 * PX).clamp(1., 2e5));
            if k > 0 && k % cols == 0 { (x, y, tall) = (0., y + tall + GAP, 0.) }
            let r = Rect::new(x, y, x + w, y + h);
            let t = page.initial_transform(true);
            let t = Affine::translate((x, y)) * Affine::scale(PX) * t.to_kurbo();
            let mut ctx = Context::new(t, r, &cache, page.xref(), set.clone());
            g.page = r;
            g.stack = vec![Frame::new(What::Base)];
            g.marks.clear();
            interpret_page(page, &mut ctx, &mut g);
            while g.stack.len() > 1 { g.close() }
            g.flush();
            let items = g.stack.pop().unwrap().items;
            if k == 0 && g.hollow > 1 { return Err(tr("ui.ai_without_pdf").into()) }
            let name = if which.len() > 1 { trf("ui.page_n", &[(i + 1).to_string()]) } else { tr("ui.first_artboard").into() };
            if which.len() > 1 {
                doc.layers.push(Arc::new(Node::group(&name, items.into_iter().map(|i| i.n).collect(), true)));
            } else {
                // i livelli di Illustrator restano livelli; ciò che sta fuori ne forma altri, nello stesso ordine
                let mut loose: Vec<Arc<Node>> = vec![];
                for i in items {
                    if !i.layer { loose.push(i.n); continue }
                    if !loose.is_empty() { doc.layers.push(Arc::new(Node::group(tr("ui.first_layer"), std::mem::take(&mut loose), true))) }
                    let mut n = Arc::unwrap_or_clone(i.n);
                    if let Kind::Group { layer, .. } = &mut n.kind { *layer = true }
                    doc.layers.push(Arc::new(n));
                }
                if !loose.is_empty() || doc.layers.is_empty() { doc.layers.push(Arc::new(Node::group(tr("ui.first_layer"), loose, true))) }
            }
            doc.boards.push(Artboard { name, rect: r });
            x += w + GAP;
            tall = tall.max(h);
        }
        doc.patterns = std::mem::take(&mut g.pats);
        doc.cmyk = g.inks.0 > g.inks.1;
        let mut warn = vec![];
        if !g.missing.is_empty() { warn.push(trf("ui.pdf_fonts_missing", &[g.missing.iter().cloned().collect::<Vec<_>>().join(", ")])) }
        if g.flat > 0 { warn.push(trf("ui.pdf_flattened", &[g.flat.to_string()])) }
        Ok((doc, warn))
    })
}

/// Tinte piatte dichiarate nel file: il nome e come si rendono in quadricromia.
struct Spot { name: String, cmyk: [f32; 4], rgb: Option<[f32; 3]> }
/// Dice anche se il file cambia i colori con delle curve: la stessa immagine può allora apparire in modi diversi.
fn spots(pdf: &Pdf) -> (Vec<Spot>, bool) {
    fn curves(o: &Object, d: u8) -> bool {
        let m = match o { Object::Dict(m) => m.clone(), Object::Stream(s) => s.dict().clone(), _ => return false };
        [&b"TR"[..], &b"TR2"[..]].iter().any(|k| matches!(m.get::<Object>(*k), Some(v) if !matches!(v, Object::Name(_))))
            || d < 4 && m.keys().any(|k| matches!(m.get_raw::<Object>(&*k), Some(hayro_interpret::hayro_syntax::object::MaybeRef::NotRef(o)) if curves(&o, d + 1)))
    }
    fn array(a: &Array, out: &mut Vec<Spot>, d: u8) {
        let mut it = a.flex_iter();
        if it.next::<Name>().is_some_and(|n| &*n == b"Separation") {
            let (Some(name), Some(alt), Some(f)) = (it.next::<Name>(), it.next::<Object>(), it.next::<Object>()) else { return };
            let name = String::from_utf8_lossy(&name).to_string();
            if name == "None" || out.iter().any(|s| s.name == name) { return }
            let four = match &alt {
                Object::Name(n) => &**n == b"DeviceCMYK",
                Object::Array(a) => { let mut i = a.flex_iter(); i.next::<Name>().is_some_and(|n| &*n == b"ICCBased") && i.next::<hayro_interpret::hayro_syntax::object::Stream>().is_some_and(|s| s.dict().get::<u32>(&b"N"[..]) == Some(4)) }
                _ => false,
            };
            let Some(f) = Function::new(&f) else { return };
            let mut v = vec![0f32; f.num_outputs().max(4)];
            if f.eval(&[1.], &mut v[..f.num_outputs()]).is_none() { return }
            let rgb3 = matches!(&alt, Object::Name(n) if &**n == b"DeviceRGB") || f.num_outputs() == 3 && matches!(&alt, Object::Array(a) if a.flex_iter().next::<Name>().is_some_and(|n| &*n == b"ICCBased"));
            if four { out.push(Spot { name, cmyk: [v[0], v[1], v[2], v[3]], rgb: None }) }
            else if rgb3 { out.push(Spot { name, cmyk: crate::color::rgb_to_cmyk([v[0], v[1], v[2]]), rgb: Some([v[0], v[1], v[2]]) }) }
            return;
        }
        if d < 4 { a.iter::<Object>().take(64).for_each(|o| walk(&o, out, d + 1)) }
    }
    fn walk(o: &Object, out: &mut Vec<Spot>, d: u8) {
        match o {
            Object::Array(a) => array(a, out, d),
            Object::Dict(m) if d < 4 => m.keys().for_each(|k| if let Some(o) = m.get_raw::<Object>(&*k).and_then(|o| match o { hayro_interpret::hayro_syntax::object::MaybeRef::NotRef(o) => Some(o), _ => None }) { walk(&o, out, d + 1) }),
            Object::Stream(s) => walk(&Object::Dict(s.dict().clone()), out, d),
            _ => {}
        }
    }
    let mut out = vec![];
    let mut bent = false;
    for o in pdf.objects() { walk(&o, &mut out, 0); bent |= curves(&o, 0) }
    (out, bent)
}

/// I nomi dei caratteri PostScript (Type 1), senza la sigla del sottoinsieme.
fn old_fonts(pdf: &Pdf) -> Vec<String> {
    let mut v: Vec<String> = pdf.objects().into_iter().filter_map(|o| {
        let Object::Dict(d) = o else { return None };
        if !matches!(&*d.get::<Name>(&b"Subtype"[..])?, b"Type1" | b"MMType1") { return None }
        let n = String::from_utf8_lossy(&d.get::<Name>(&b"BaseFont"[..])?).to_string();
        Some(bare_font(n))
    }).collect();
    v.sort();
    v.dedup();
    v
}
/// I caratteri che il file nomina senza contenerli, salvo i 14 che ogni lettore di PDF ha di suo.
fn absent_fonts(pdf: &Pdf) -> Vec<String> {
    let mut v: Vec<String> = pdf.objects().into_iter().filter_map(|o| {
        let Object::Dict(d) = o else { return None };
        if !matches!(&*d.get::<Name>(&b"Subtype"[..])?, b"Type1" | b"TrueType") { return None }
        let inside = d.get::<Dict>(&b"FontDescriptor"[..]).is_some_and(|f| [&b"FontFile"[..], b"FontFile2", b"FontFile3"].iter().any(|k| f.contains_key(*k)));
        (!inside).then(|| d.get::<Name>(&b"BaseFont"[..]).map(|n| bare_font(String::from_utf8_lossy(&n).to_string()))).flatten()
    }).collect();
    v.sort();
    v.dedup();
    v
}
fn bare_font(n: String) -> String { match n.split_once('+') { Some((a, b)) if a.len() == 6 => b.to_string(), _ => n } }
#[derive(Clone)]
struct Item {
    n: Arc<Node>,
    b: Rect,
    layer: bool,
    /// tracciato e matrice di partenza, per riunire riempimento e bordo dello stesso disegno
    raw: Option<(BezPath, Affine)>,
}
enum What<'a> {
    Base,
    Clip(ClipPath),
    Group { opacity: f32, mask: Option<SoftMask<'a>>, mode: BlendMode },
    Layer(String),
}
struct Frame<'a> { what: What<'a>, items: Vec<Item> }
impl<'a> Frame<'a> { fn new(what: What<'a>) -> Self { Frame { what, items: vec![] } } }

/// Una riga di testo che si sta componendo.
struct Line {
    s: String,
    path: BezPath,
    /// dalla misura del carattere (1 = corpo) alla pagina, senza spostamento
    m: [f64; 4],
    from: Point,
    /// dove arriva la penna
    pen: Point,
    font: Option<String>,
    key: u128,
    paint: (u128, bool),
    style: Style,
    mode: BlendMode,
    /// qualche lettera non dice quale carattere è
    blind: bool,
    /// carattere di riserva, allargato o stretto lettera per lettera: quello vero non è nel file
    fake: bool,
    upright: bool,
}
struct Sink<'a> {
    stack: Vec<Frame<'a>>,
    marks: Vec<Option<usize>>,
    page: Rect,
    line: Option<Line>,
    pats: Vec<model::Pattern>,
    seen: HashMap<u128, Option<Id>>,
    spots: Vec<Spot>,
    missing: BTreeSet<String>,
    flat: usize,
    /// quanti colori in quadricromia e quanti no
    inks: (usize, usize),
    depth: u8,
    bent: bool,
    /// caratteri PostScript nominati nel file, e quale si è riconosciuto per ognuno di quelli usati
    old: Vec<String>,
    /// caratteri nominati ma non inclusi
    absent: Vec<String>,
    known: HashMap<u128, String>,
    /// quante volte c'è scritto che il file è stato salvato senza il PDF
    hollow: u8,
    photos: HashMap<(u128, u32), (Arc<Vec<u8>>, u32, u32)>,
}
/// Come si colora un disegno.
enum Ink { Paint(Paint), Picture(Node) }

/// Solo l'inizio della descrizione: basta a riconoscere il tipo di colore, che la libreria non dice.
fn kind_of(c: &hayro_interpret::color::ColorSpace) -> String {
    struct Few(String);
    impl Write for Few {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.push_str(s);
            if self.0.len() > 26 { Err(std::fmt::Error) } else { Ok(()) }
        }
    }
    let mut f = Few(String::new());
    let _ = write!(f, "{c:?}");
    f.0.trim_start_matches("ColorSpace(").into()
}
fn blend(m: hayro_interpret::BlendMode) -> BlendMode {
    let s = format!("{m:?}");
    BlendMode::ALL.iter().map(|b| b.0).find(|b| format!("{b:?}") == s).unwrap_or_default()
}
fn size_of(m: Affine) -> f64 { m.determinant().abs().sqrt() }
/// Ruota, sposta e ingrandisce soltanto: un tratto resta dello stesso spessore in ogni direzione.
fn even(m: Affine) -> bool {
    let [a, b, c, d, ..] = m.as_coeffs();
    let (u, v) = (Vec2::new(a, b), Vec2::new(c, d));
    let l = u.hypot().max(v.hypot());
    (u.hypot() - v.hypot()).abs() < l * 0.01 && u.dot(v).abs() < l * l * 0.01
}
fn finite(b: &BezPath) -> bool { b.elements().iter().all(|e| e.end_point().is_none_or(|p| p.x.abs() < 1e7 && p.y.abs() < 1e7 && p.is_finite())) }
/// Se il tracciato è un rettangolo dritto, quale.
fn as_rect(b: &BezPath) -> Option<Rect> {
    if b.segments().any(|s| !matches!(s, kurbo::PathSeg::Line(_))) || b.elements().iter().filter(|e| matches!(e, kurbo::PathEl::MoveTo(_))).count() > 2 { return None }
    let r = b.bounding_box();
    let e = 1e-3 * (1. + r.width().max(r.height()));
    let side = |p: Point| ((p.x - r.x0).abs() < e || (p.x - r.x1).abs() < e) && ((p.y - r.y0).abs() < e || (p.y - r.y1).abs() < e);
    let pts: Vec<Point> = b.segments().map(|s| s.start()).collect();
    (pts.len() >= 4 && pts.len() <= 6 && pts.iter().all(|p| side(*p)) && b.segments().all(|s| { let (a, z) = (s.start(), s.end()); (a.x - z.x).abs() < e || (a.y - z.y).abs() < e }) && (b.area().abs() - r.area()).abs() < e * (1. + r.width() + r.height())).then_some(r)
}
fn holds(a: Rect, b: Rect, e: f64) -> bool { b.x0 >= a.x0 - e && b.y0 >= a.y0 - e && b.x1 <= a.x1 + e && b.y1 <= a.y1 + e }
fn png(w: u32, h: u32, data: Vec<u8>, ch: usize) -> Option<Vec<u8>> {
    let mut o = std::io::Cursor::new(vec![]);
    let d = if ch == 4 { image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, data)?) } else { image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, data)?) };
    d.write_to(&mut o, image::ImageFormat::Png).ok()?;
    Some(o.into_inner())
}
fn picture(w: u32, h: u32, data: Vec<u8>, ch: usize, xf: Affine) -> Option<Node> {
    let mut n = Node::new(tr("ui.image"), Kind::Image(ImageData { bytes: Arc::new(png(w, h, data, ch)?), w, h, video: None }), vec![]);
    n.xf = xf;
    Some(n)
}
fn clipped(name: &str, mut v: Vec<Arc<Node>>, c: &ClipPath) -> Node {
    let many = c.path.elements().iter().filter(|e| matches!(e, kurbo::PathEl::MoveTo(_))).count() > 1;
    // i ritagli di Vezeria non conoscono la regola pari-dispari: si rifà il contorno in modo che non serva
    let p = if c.fill == FillRule::EvenOdd && many { geom::refit(&geom::boolean(&geom::to_poly(&c.path, true), &vec![], Op::Union)) } else { c.path.clone() };
    v.push(Arc::new(Node::new(tr("ui.clip"), Kind::Path(bez_to_subs(&p)), vec![])));
    Node::new(name, Kind::Group { children: v, layer: false, clip: true, layout: None }, vec![])
}
fn stroke_of(p: &StrokeProps, k: f64, paint: Paint) -> Stroke {
    let mut s = Stroke::new(Color::black(), (p.line_width as f64 * k).max(if p.line_width == 0. { 0.5 } else { 0.05 }));
    s.paint = paint;
    s.cap = match p.line_cap { kurbo::Cap::Butt => Cap::Butt, kurbo::Cap::Round => Cap::Round, kurbo::Cap::Square => Cap::Square };
    s.join = match p.line_join { kurbo::Join::Miter => Join::Miter, kurbo::Join::Round => Join::Round, kurbo::Join::Bevel => Join::Bevel };
    s.miter = p.miter_limit as f64;
    s.dash = p.dash_array.iter().map(|d| *d as f64 * k).collect();
    if s.dash.iter().sum::<f64>() < 1e-6 { s.dash.clear() }
    s.dash_off = p.dash_offset as f64 * k;
    s
}

impl<'a> Sink<'a> {
    fn new() -> Self {
        Sink { stack: vec![Frame::new(What::Base)], marks: vec![], page: Rect::ZERO, line: None, pats: vec![], seen: HashMap::new(), spots: vec![], missing: BTreeSet::new(), flat: 0, inks: (0, 0), depth: 0, bent: false, old: vec![], absent: vec![], known: HashMap::new(), hollow: 0, photos: HashMap::new() }
    }
    fn top(&mut self) -> &mut Vec<Item> { &mut self.stack.last_mut().unwrap().items }
    fn put(&mut self, n: Node, b: Rect) { self.top().push(Item { n: Arc::new(n), b, layer: false, raw: None }) }

    // ---------- Colori ----------
    fn color(&mut self, c: &hayro_interpret::color::Color) -> Color {
        let [r, g, b, a] = c.to_rgba().components();
        let (v, k) = (c.components(), kind_of(c.color_space()));
        let space = if v.len() == 4 && (k.starts_with("DeviceCmyk") || k.starts_with("ICCBased")) {
            self.inks.0 += 1;
            Space::Cmyk([v[0], v[1], v[2], v[3]].map(|v| v.clamp(0., 1.)))
        } else if let Some(s) = (k.starts_with("Separation") && v.len() == 1).then(|| self.spot(c).map(|s| (s.name.clone(), s.cmyk))).flatten() {
            self.inks.0 += 1;
            let t = v[0].clamp(0., 1.);
            match s.0.as_str() {
                "Black" | "Cyan" | "Magenta" | "Yellow" => Space::Cmyk(s.1.map(|v| v * t)),
                "All" => Space::Cmyk([t; 4]),
                _ => Space::Spot(s.0, s.1, t),
            }
        } else {
            // il nero e il grigio non dicono nulla sul tipo di documento
            if (r - g).abs() + (g - b).abs() > 0.01 { self.inks.1 += 1 }
            Space::Rgb([r, g, b])
        };
        Color { space, a }
    }
    /// A quale tinta piatta del file corrisponde: la libreria ne dà il colore, non il nome.
    fn spot(&self, c: &hayro_interpret::color::Color) -> Option<&Spot> {
        let full = c.color_space().to_rgba(&[1.], 1.).components();
        let far = |s: &Spot| { let r = s.rgb.unwrap_or_else(|| crate::color::cmyk_to_rgb(s.cmyk)); (0..3).map(|i| (r[i] - full[i]).abs()).fold(0., f32::max) };
        let mut v: Vec<(f32, &Spot)> = self.spots.iter().map(|s| (far(s), s)).collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        // due tinte quasi uguali: meglio nessun nome che quello sbagliato
        if v.len() > 1 && v[1].0 - v[0].0 < 0.02 { return None }
        v.first().filter(|s| s.0 < 0.25).map(|s| s.1)
    }
    /// `b`: la zona da coprire, in coordinate di pagina.
    fn ink(&mut self, p: &PdfPaint<'a>, b: Rect) -> Option<Ink> {
        let p = match p {
            PdfPaint::Color(c) => return Some(Ink::Paint(Paint::Solid(self.color(c)))),
            PdfPaint::Pattern(p) => p,
        };
        match &**p {
            PdfPattern::Shading(s) => {
                let e = s.encode();
                if let EncodedShadingType::RadialAxial(g) = &e.shading_type {
                    if let Some(p) = g.as_svg_gradient(&e, 0.01).and_then(|g| gradient(&g)) { self.inks.1 += 1; return Some(Ink::Paint(p)) }
                }
                let b = b.inflate(1., 1.).intersect(self.page.inflate(self.page.width(), self.page.height()));
                if b.width() <= 0. || b.height() <= 0. { return None }
                let k = (2000. / b.width().max(b.height())).min(2.);
                let t = e.render_texture(b, k as f32);
                self.flat += 1;
                Some(Ink::Picture(picture(t.width, t.height, t.data, 4, t.transform)?))
            }
            PdfPattern::Tiling(t) => {
                let key = t.cache_key();
                let k = size_of(t.matrix).clamp(1e-3, 1e4);
                let (w, h) = (t.x_step.abs() as f64 * k, t.y_step.abs() as f64 * k);
                let id = match self.seen.get(&key) {
                    Some(i) => *i,
                    None => {
                        if self.depth > 4 { return None }
                        let v = self.aside(Rect::new(0., 0., w, h), |s| { t.interpret(s, Affine::scale(k) * Affine::translate((-t.bbox.x0, -t.bbox.y0))); });
                        let id = (!v.is_empty()).then(new_id);
                        if let Some(id) = id {
                            let name = trf("ui.pattern_n", &[(self.pats.len() + 1).to_string()]);
                            self.pats.push(model::Pattern { id, name, w, h, nodes: v.into_iter().map(|i| i.n).collect() });
                        }
                        self.seen.insert(key, id);
                        id
                    }
                }?;
                Some(Ink::Paint(Paint::Pattern { id, xf: t.matrix * Affine::translate((t.bbox.x0, t.bbox.y0)) * Affine::scale(1. / k), fixed: false }))
            }
        }
    }
    /// Disegna qualcosa a parte, senza toccare la pagina.
    fn aside(&mut self, page: Rect, f: impl FnOnce(&mut Self)) -> Vec<Item> {
        self.flush();
        let st = std::mem::replace(&mut self.stack, vec![Frame::new(What::Base)]);
        let (mk, pg) = (std::mem::take(&mut self.marks), std::mem::replace(&mut self.page, page));
        self.depth += 1;
        f(self);
        while self.stack.len() > 1 { self.close() }
        self.flush();
        self.depth -= 1;
        (self.marks, self.page) = (mk, pg);
        std::mem::replace(&mut self.stack, st).pop().map(|f| f.items).unwrap_or_default()
    }

    // ---------- Disegni ----------
    fn shape(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        let t = props.transform;
        if path.elements().len() < 2 || !finite(path) || !t.is_finite() || t.determinant().abs() < 1e-14 { return }
        let (fill, line) = match mode { DrawMode::Fill(r) => (Some(*r), None), DrawMode::Stroke(s) => (None, Some(s)), DrawMode::FillAndStroke(r, s) => (Some(*r), Some(s)), DrawMode::Invisible => return };
        let mode = blend(props.blend_mode);
        if let Some(m) = props.soft_mask.clone() {
            self.stack.push(Frame::new(What::Group { opacity: 1., mask: Some(m), mode }));
            self.shape(path, DrawProps { soft_mask: None, blend_mode: Default::default(), ..props }, &match (fill, line) { (Some(r), Some(s)) => DrawMode::FillAndStroke(r, s.clone()), (Some(r), _) => DrawMode::Fill(r), (_, Some(s)) => DrawMode::Stroke(s.clone()), _ => return });
            return self.close();
        }
        let bez = t * path.clone();
        if !finite(&bez) { return }
        if let Some(c) = own_clip(&props.paint) {
            self.stack.push(Frame::new(What::Clip(ClipPath { path: c, fill: FillRule::NonZero })));
            self.plain(path, bez, t, &props.paint, mode, fill, line);
            return self.close();
        }
        self.plain(path, bez, t, &props.paint, mode, fill, line);
    }
    fn plain(&mut self, path: &BezPath, bez: BezPath, t: Affine, color: &PdfPaint<'a>, mode: BlendMode, fill: Option<FillRule>, line: Option<&StrokeProps>) {
        let bb = bez.bounding_box();
        if let Some(rule) = fill {
            match self.ink(color, bb) {
                Some(Ink::Paint(p)) => {
                    let mut it = AppItem::fill(p);
                    it.opacity = tile_alpha(color);
                    if let Look::Fill { evenodd, .. } = &mut it.look { *evenodd = rule == FillRule::EvenOdd }
                    let mut n = Node::new(tr("ui.path"), geometry(&bez), vec![it]);
                    n.mode = mode;
                    self.top().push(Item { n: Arc::new(n), b: bb, layer: false, raw: Some((path.clone(), t)) });
                }
                Some(Ink::Picture(i)) => {
                    let mut n = if as_rect(&bez).is_some_and(|r| holds(r, self.page, 0.5)) { i } else { clipped(tr("ui.image"), vec![Arc::new(i)], &ClipPath { path: bez.clone(), fill: rule }) };
                    n.mode = mode;
                    self.put(n, bb);
                }
                None => {}
            }
        }
        let Some(s) = line else { return };
        let k = size_of(t);
        let wide = s.line_width as f64 * k * if s.line_join == kurbo::Join::Miter { 1.5 } else { 0.5 };
        let bb = bb.inflate(wide, wide);
        let paint = match self.ink(color, bb) { Some(Ink::Paint(p)) => p, Some(Ink::Picture(i)) => Paint::Solid(average(&i)), None => return };
        let round = even(t);
        // riempito e contornato è un oggetto solo
        if let Some(last) = self.top().last_mut() {
            if round && last.n.mode == mode && last.n.opacity == 1. && last.raw.as_ref().is_some_and(|r| r.1 == t && r.0 == *path) {
                last.b = last.b.union(bb);
                last.raw = None;
                let mut it = AppItem::stroke(stroke_of(s, k, paint));
                it.opacity = tile_alpha(color);
                Arc::make_mut(&mut last.n).style.push(it);
                return;
            }
        }
        let (mut paint, mut xf, mut geo, mut w) = (paint, Affine::IDENTITY, bez, k);
        if !round {
            // tratto schiacciato in una direzione: la deformazione resta nell'oggetto
            paint.transform(t.inverse());
            (xf, geo, w) = (t, path.clone(), 1.);
        }
        let mut it = AppItem::stroke(stroke_of(s, w, paint));
        it.opacity = tile_alpha(color);
        let mut n = Node::new(tr(if geo.segments().count() == 1 && geo.segments().all(|s| matches!(s, kurbo::PathSeg::Line(_))) { "ui.line" } else { "ui.path" }), geometry(&geo), vec![it]);
        n.mode = mode;
        n.xf = xf;
        self.put(n, bb);
    }

    // ---------- Testo ----------
    fn flush(&mut self) {
        let Some(l) = self.line.take() else { return };
        let b = l.path.bounding_box();
        let text = l.s.trim_end().to_string();
        if text.contains("Adobe") && text.contains("Illustrator") || text.contains("without PDF Content") { self.hollow = self.hollow.saturating_add(1) }
        if l.path.elements().is_empty() || !finite(&l.path) { return }
        let name = l.font.clone().or_else(|| self.known.get(&l.key).cloned());
        let live = if !l.upright { None } else if let Some(n) = &name { self.written(&l, &text, n, 0.06).map(|n| n.0) } else {
            // la libreria non dice come si chiama: fra i nomi del file vale quello che dà le stesse lettere
            let best = |v: &[String], tol: f64| v.iter().filter_map(|o| self.written(&l, &text, o, tol).map(|(n, off)| (off, n, o.clone()))).min_by(|a, b| a.0.total_cmp(&b.0));
            let own = if l.fake { None } else { best(&self.old, 0.06).filter(|b| b.0 < 0.03) };
            // un carattere nominato ma non incluso arriva con le lettere di uno di riserva, solo simile
            let sure = own.as_ref().filter(|_| text.chars().count() > 3).map(|b| b.2.clone());
            let node = own.or_else(|| best(&self.absent, 0.3)).map(|b| b.1);
            if let Some(n) = sure { self.known.insert(l.key, n); }
            node
        };
        if live.is_none() && !text.is_empty() {
            if let Some(n) = name { self.missing.insert(n); } else {
                let v: Vec<String> = if l.fake { &self.absent } else { &self.old }.iter().chain(&self.absent).filter(|o| crate::text::by_postscript(o).is_none()).cloned().collect();
                self.missing.extend(v);
            }
        }
        let mut n = live.unwrap_or_else(|| {
            let name: String = text.chars().filter(|c| !c.is_control()).take(40).collect();
            Node::new(if name.trim().is_empty() { tr("ui.text") } else { &name }, Kind::Path(bez_to_subs(&l.path)), l.style.clone())
        });
        n.mode = l.mode;
        let w = n.style.iter().map(|s| if let Look::Stroke(s) = &s.look { s.width } else { 0. }).fold(0., f64::max);
        self.put(n, b.inflate(w, w));
    }
    /// Testo vero, se il carattere c'è e la riga viene lunga uguale. Dà anche di quanto si discosta, in parti del corpo.
    fn written(&self, l: &Line, text: &str, name: &str, tol: f64) -> Option<(Node, f64)> {
        if text.trim().is_empty() || l.blind { return None }
        let (family, weight, italic) = crate::text::by_postscript(name)?;
        let [a, b, c, d] = l.m;
        let size = Vec2::new(c, d).hypot();
        if size < 1e-3 { return None }
        let xf = Affine::new([a / size, b / size, c / size, d / size, l.from.x, l.from.y]);
        let mut t = Text { s: text.into(), family, size, weight, italic, box_w: None, align: 0, line_h: 1.25, spacing: 0., dir: Dir::Horizontal, orient: Orient::Auto, on_path: None, runs: vec![] };
        let want = (xf.inverse() * l.path.clone()).bounding_box();
        let have = |t: &Text| crate::text::outline(t, None).bounding_box();
        let got = have(&t);
        let n = text.chars().count();
        if n > 1 { t.spacing = (want.width() - got.width()) / (n - 1) as f64 }
        if t.spacing.abs() > size * 0.25 { return None }
        if t.spacing.abs() < size * 0.0005 { t.spacing = 0. }
        let got = have(&t);
        let e = size * tol;
        let off = (got.x0 - want.x0).abs().max((got.x1 - want.x1).abs()).max((got.y0 - want.y0).abs()).max((got.y1 - want.y1).abs());
        if off > e { return None }
        let off = off / size + t.spacing.abs() / size * 0.5;
        let mut style = l.style.clone();
        style.iter_mut().for_each(|s| {
            s.paint_mut().transform(xf.inverse());
            if let Look::Stroke(s) = &mut s.look { let k = size_of(xf); s.width /= k; s.dash.iter_mut().for_each(|d| *d /= k) }
        });
        let name: String = text.chars().take(40).collect();
        let mut n = Node::new(&name, Kind::Text(t), style);
        n.xf = xf;
        Some((n, off))
    }
    /// Ritaglio, gruppo o livello finito: lo si tiene solo se serve.
    fn close(&mut self) {
        self.flush();
        if self.stack.len() < 2 { return }
        let Frame { what, mut items } = self.stack.pop().unwrap();
        if items.is_empty() { return }
        let all = items.iter().map(|i| i.b).reduce(|a, b| a.union(b)).unwrap();
        match what {
            What::Base => self.top().extend(items),
            What::Layer(name) => {
                let n = Node::group(&name, items.into_iter().map(|i| i.n).collect(), false);
                self.top().push(Item { n: Arc::new(n), b: all, layer: true, raw: None });
            }
            What::Clip(c) => {
                let cb = c.path.bounding_box();
                let rect = as_rect(&c.path);
                if rect.is_some_and(|r| holds(r, all, 0.2)) { return self.top().extend(items) }
                // un rettangolo colorato visto attraverso una sagoma è la sagoma colorata
                if let [one] = &mut items[..] {
                    let full = one.n.opacity == 1. && one.n.style.len() == 1 && matches!(one.n.style[0].look, Look::Fill { .. }) && one.n.xf == Affine::IDENTITY && one.n.base_path().and_then(|p| as_rect(&p)).is_some_and(|r| holds(r, cb, 0.1));
                    if full {
                        let n = Arc::make_mut(&mut one.n);
                        n.kind = geometry(&c.path);
                        if let Look::Fill { evenodd, .. } = &mut n.style[0].look { *evenodd = c.fill == FillRule::EvenOdd }
                        (one.b, one.raw) = (cb, None);
                        return self.top().extend(items);
                    }
                }
                let b = all.intersect(cb);
                // tutto fuori dal ritaglio: non si vede
                if b.width() < 0. || b.height() < 0. || cb.area() <= 0. { return }
                let n = clipped(tr("ui.clip_group"), items.into_iter().map(|i| i.n).collect(), &c);
                self.put(n, b);
            }
            What::Group { opacity, mask, mode } => {
                if opacity <= 0. { return }
                if let Some(m) = mask { items = self.masked(items, all, &m) }
                if items.is_empty() { return }
                if opacity >= 0.999 && mode == BlendMode::Normal { return self.top().extend(items) }
                if let [one] = &mut items[..] {
                    if one.n.mode == BlendMode::Normal || mode == BlendMode::Normal {
                        let n = Arc::make_mut(&mut one.n);
                        n.opacity *= opacity;
                        if mode != BlendMode::Normal { n.mode = mode }
                        one.raw = None;
                        return self.top().extend(items);
                    }
                }
                let b = items.iter().map(|i| i.b).reduce(|a, b| a.union(b)).unwrap();
                let mut n = Node::group(tr("ui.object_group"), items.into_iter().map(|i| i.n).collect(), false);
                (n.opacity, n.mode) = (opacity, mode);
                self.put(n, b);
            }
        }
    }

    // ---------- Maschere sfumate ----------
    /// Vezeria non ha maschere sfumate: le più comuni diventano trasparenze del colore, le altre un'immagine.
    fn masked(&mut self, items: Vec<Item>, all: Rect, m: &SoftMask<'a>) -> Vec<Item> {
        if self.depth > 4 { return items }
        let inks = self.inks;
        let flat = self.flat;
        let page = self.page;
        let mut kids = self.aside(page, |s| m.interpret(s));
        self.inks = inks;
        self.flat = flat;
        let alpha = m.mask_type() == MaskType::Alpha;
        let back = m.background_color().to_rgba().components();
        let light = |c: &Color| { let v = crate::color::to_rgba(c); if alpha { v[3] } else { (0.299 * v[0] + 0.587 * v[1] + 0.114 * v[2]) * v[3] } };
        let dark = alpha || back[..3].iter().all(|v| *v < 0.01);
        if kids.is_empty() && dark && m.transfer_function().is_none() { return vec![] }
        if let (1, true, None) = (kids.len(), dark, m.transfer_function()) {
            let k = &mut kids[0];
            let plain = k.n.style.len() == 1 && k.n.xf == Affine::IDENTITY && k.n.mode == BlendMode::Normal;
            if let (true, Some(Look::Fill { paint, evenodd })) = (plain, k.n.style.first().map(|s| &s.look)) {
                let how = k.n.opacity * k.n.style[0].opacity;
                let shape = k.n.base_path().unwrap_or_default();
                let fill = if *evenodd { FillRule::EvenOdd } else { FillRule::NonZero };
                let covers = as_rect(&shape).is_some_and(|r| holds(r, all.intersect(page), 0.5));
                let done = match paint {
                    Paint::Solid(c) => {
                        let w = light(c) * how;
                        let mut v = items.clone();
                        if w < 0.999 { v.iter_mut().for_each(|i| { i.raw = None; Arc::make_mut(&mut i.n).opacity *= w }) }
                        (w >= 0.999 || v.len() == 1).then_some(v)
                    }
                    Paint::Grad { .. } => fade(&items, paint, &|c| light(c) * how),
                    _ => None,
                };
                if let Some(v) = done {
                    if covers { return v }
                    let b = all.intersect(shape.bounding_box());
                    if b.width() <= 0. || b.height() <= 0. { return vec![] }
                    return vec![Item { n: Arc::new(clipped(tr("ui.clip_group"), v.into_iter().map(|i| i.n).collect(), &ClipPath { path: shape, fill })), b, layer: false, raw: None }];
                }
            }
        }
        let b = all.intersect(page.inflate(page.width() * 0.5, page.height() * 0.5));
        if b.width() <= 0. || b.height() <= 0. { return vec![] }
        let k = (3000. / b.width().max(b.height())).min(3.);
        let draw = |v: Vec<Item>, bg: Option<Color>| {
            let mut d = Doc::new(1., 1.);
            d.patterns = self.pats.clone();
            d.layers = vec![Arc::new(Node::group("", v.into_iter().map(|i| i.n).collect(), true))];
            crate::raster::render(&crate::scene::build(&d, k, crate::color::Proof::Off).cmds, b, k, bg, &crate::color::Proof::Off)
        };
        let (Some(a), Some(c)) = (draw(items.clone(), None), draw(kids, (!alpha).then(|| Color::rgb(back[0], back[1], back[2])))) else { return items };
        let mut out = Vec::with_capacity(a.data().len());
        for (p, q) in a.pixels().iter().zip(c.pixels()) {
            let w = if alpha { q.alpha() as f32 / 255. } else { (0.299 * q.red() as f32 + 0.587 * q.green() as f32 + 0.114 * q.blue() as f32) / 255. };
            let w = match m.transfer_function() { Some(f) => { let mut v = [(w * 255.) as u8]; f.apply_to(&mut v); v[0] as f32 / 255. } None => w };
            let p = p.demultiply();
            out.extend([p.red(), p.green(), p.blue(), (p.alpha() as f32 * w).round() as u8]);
        }
        self.flat += 1;
        let Some(n) = picture(a.width(), a.height(), out, 4, Affine::translate(b.origin().to_vec2()) * Affine::scale(1. / k)) else { return items };
        vec![Item { n: Arc::new(n), b, layer: false, raw: None }]
    }
    fn photo(&mut self, image: Image<'a, '_>, t: Affine) {
        // le dimensioni dichiarate e quelle lette possono non coincidere
        let (w0, h0) = (image.width() as f64, image.height() as f64);
        let c = t.as_coeffs();
        let shown = (Vec2::new(c[0], c[1]).hypot() * w0, Vec2::new(c[2], c[3]).hypot() * h0);
        let b = (t * Rect::new(0., 0., w0, h0).to_path(0.1)).bounding_box();
        // la stessa immagine usata più volte occupa memoria una volta sola
        let key = (!self.bent && matches!(image, Image::Raster(_))).then(|| (image.cache_key(), (shown.0 as u32).max(1).ilog2() + 64 * (shown.1 as u32).max(1).ilog2()));
        if let Some((bytes, w, h)) = key.and_then(|k| self.photos.get(&k)) {
            let mut n = Node::new(tr("ui.image"), Kind::Image(ImageData { bytes: bytes.clone(), w: *w, h: *h, video: None }), vec![]);
            n.xf = t * Affine::scale_non_uniform(w0 / *w as f64, h0 / *h as f64);
            return self.put(n, b);
        }
        let mut made: Option<(u32, u32, Vec<u8>, usize)> = None;
        let mut paint = None;
        match image {
            Image::Raster(r) => r.with_rgba(|c, a| {
                let (w, h) = (c.width(), c.height());
                let rgb = match c { hayro_interpret::ImageData::Rgb(r) => r.data, hayro_interpret::ImageData::Luma(l) => l.data.iter().flat_map(|g| [*g; 3]).collect() };
                made = Some(match a {
                    None => (w, h, rgb, 3),
                    Some(a) => {
                        // colore e trasparenza possono avere misure diverse: si tiene la più fine
                        // oltre i 600 punti per pollice non si vede più nulla: una maschera enorme si riduce
                        let fit = |v: u32, px: f64, least: u32| v.min(((px * 6.25) as u32).max(least).max(64));
                        let (ow, oh) = (fit(w.max(a.width), shown.0, w), fit(h.max(a.height), shown.1, h));
                        let pick = |x: u32, y: u32, iw: u32, ih: u32| ((y as u64 * ih as u64 / oh as u64) * iw as u64 + x as u64 * iw as u64 / ow as u64) as usize;
                        let mut o = Vec::with_capacity((ow * oh * 4) as usize);
                        for y in 0..oh { for x in 0..ow {
                            let i = pick(x, y, w, h) * 3;
                            o.extend_from_slice(rgb.get(i..i + 3).unwrap_or(&[0; 3]));
                            o.push(a.data.get(pick(x, y, a.width, a.height)).copied().unwrap_or(0));
                        } }
                        (ow, oh, o, 4)
                    }
                });
            }, None),
            Image::Stencil(s) => s.with_stencil(|l, p| {
                paint = Some(p.clone());
                made = Some((l.width, l.height, l.data, 1));
            }, None),
        }
        let Some((w, h, mut data, mut ch)) = made else { return };
        if w == 0 || h == 0 || !t.is_finite() || t.determinant().abs() < 1e-14 { return }
        if ch == 1 {
            let c = match self.ink(&paint.unwrap(), b) { Some(Ink::Paint(Paint::Solid(c))) => c, Some(Ink::Paint(p)) => p.main_color(), Some(Ink::Picture(n)) => average(&n), None => return };
            let c = crate::color::to_rgba(&c).map(crate::color::b8);
            data = data.iter().flat_map(|d| [c[0], c[1], c[2], (*d as u32 * c[3] as u32 / 255) as u8]).collect();
            ch = 4;
        }
        let Some(n) = picture(w, h, data, ch, t * Affine::scale_non_uniform(w0 / w as f64, h0 / h as f64)) else { return };
        if let (Some(k), Kind::Image(i)) = (key, &n.kind) { self.photos.insert(k, (i.bytes.clone(), i.w, i.h)); }
        self.put(n, b);
    }
}
/// Una sfumatura può avere un riquadro oltre il quale non colora nulla.
fn own_clip(p: &PdfPaint) -> Option<BezPath> { match p { PdfPaint::Pattern(p) => match &**p { PdfPattern::Shading(s) => s.shading.clip_path.clone(), _ => None }, _ => None } }
/// Nei motivi la trasparenza vale per tutta la mattonella.
fn tile_alpha(p: &PdfPaint) -> f32 { match p { PdfPaint::Pattern(p) => match &**p { PdfPattern::Tiling(t) => t.opacity, _ => 1. }, _ => 1. } }
fn geometry(b: &BezPath) -> Kind {
    match as_rect(b) {
        Some(r) if r.width() > 0. && r.height() > 0. && b.elements().iter().filter(|e| matches!(e, kurbo::PathEl::MoveTo(_))).count() == 1 && matches!(b.elements().last(), Some(kurbo::PathEl::ClosePath)) => Kind::Rect { x: r.x0, y: r.y0, w: r.width(), h: r.height(), r: 0. },
        _ => Kind::Path(bez_to_subs(b)),
    }
}
fn average(n: &Node) -> Color {
    let Kind::Image(i) = &n.kind else { return Color::black() };
    let Ok(p) = image::load_from_memory(&i.bytes) else { return Color::black() };
    let (mut s, mut w) = ([0f64; 3], 0f64);
    for p in p.to_rgba8().pixels() { let a = p.0[3] as f64; (0..3).for_each(|i| s[i] += p.0[i] as f64 * a); w += a }
    if w == 0. { return Color::black() }
    let v = s.map(|v| (v / w / 255.) as f32);
    Color::rgb(v[0], v[1], v[2])
}
fn gradient(g: &hayro_interpret::gradient::SvgGradient) -> Option<Paint> {
    let t = g.transform;
    if !t.is_finite() || t.determinant().abs() < 1e-14 { return None }
    let mut stops: Vec<Stop> = g.stops.iter().map(|s| { let c = s.color; Stop { t: s.offset.clamp(0., 1.), color: Color { a: c[3].clamp(0., 1.), ..Color::rgb(c[0], c[1], c[2]) } } }).collect();
    if stops.is_empty() { return None }
    match g.kind {
        SvgGradientKind::Linear { start, end } => {
            // se la trasformazione inclina, le fasce di colore non sono più perpendicolari all'asse: conta la loro direzione
            let (p0, d) = (t * start, end - start);
            let a = t * end - p0;
            let side = t * (start + Vec2::new(-d.y, d.x)) - p0;
            let n = Vec2::new(-side.y, side.x);
            if n.hypot() < 1e-9 { return None }
            let p1 = p0 + n * (a.dot(n) / n.hypot2());
            if (p1 - p0).hypot() < 1e-6 { return Some(Paint::Solid(stops.pop()?.color)) }
            Some(Paint::Grad { kind: GradKind::Linear, stops, p0, p1, ratio: 1., spread: Spread::Pad, focus: Vec2::ZERO })
        }
        SvgGradientKind::Radial { start_center, start_radius, end_center, end_radius } => {
            let (mut c0, mut r0, mut c1, mut r1) = (start_center, start_radius as f64, end_center, end_radius as f64);
            if r0 > r1 {
                (c0, r0, c1, r1) = (c1, r1, c0, r0);
                stops.reverse();
                stops.iter_mut().for_each(|s| s.t = 1. - s.t);
            }
            if r1 < 1e-9 { return None }
            let f = (c0 - c1) / r1;
            // due cerchi che non stanno uno dentro l'altro disegnano un cono: qui non c'è
            if f.hypot() > 1. - r0 / r1 + 0.02 { return None }
            if r0 > 0. {
                let k = (r0 / r1) as f32;
                stops.iter_mut().for_each(|s| s.t = k + s.t * (1. - k));
            }
            let mut p = Paint::Grad { kind: GradKind::Radial, stops, p0: c1, p1: c1 + Vec2::new(r1, 0.), ratio: 1., spread: Spread::Pad, focus: crate::model::inside(if r0 > 0. { f / (1. - r0 / r1).max(1e-3) } else { f }) };
            p.transform(t);
            Some(p)
        }
    }
}
/// Il gradiente di una maschera passa alla trasparenza dei colori che copre. Solo se i colori sono pieni.
fn fade(items: &[Item], mask: &Paint, light: &dyn Fn(&Color) -> f32) -> Option<Vec<Item>> {
    let mut m = mask.clone();
    let Paint::Grad { stops, .. } = &mut m else { return None };
    let mut v: Vec<(f32, f32)> = vec![];
    for w in stops.windows(2) { for i in 0..4 { let f = i as f32 / 4.; v.push((w[0].t + (w[1].t - w[0].t) * f, light(&w[0].color.lerp(&w[1].color, f)))) } }
    v.extend(stops.last().map(|s| (s.t, light(&s.color))));
    fn apply(n: &mut Node, m: &Paint, v: &[(f32, f32)]) -> bool {
        if n.xf != Affine::IDENTITY && !matches!(n.kind, Kind::Text(_) | Kind::Path(_)) { return false }
        if let Some(c) = n.children_mut() { return c.len() == 1 && c.iter_mut().all(|c| apply(Arc::make_mut(c), m, v)) }
        let back = n.xf.inverse();
        n.style.len() == 1 && n.style.iter_mut().all(|s| {
            let mut q = m.clone();
            q.transform(back);
            let c = match s.paint() {
                Paint::Solid(c) => c.clone(),
                // un gradiente con colori trasparenti arriva come due gradienti uguali, uno per il colore e uno per la maschera
                Paint::Grad { .. } => return twin(s.paint_mut(), &q, v),
                _ => return false,
            };
            if let Paint::Grad { stops, .. } = &mut q { *stops = v.iter().map(|(t, a)| Stop { t: *t, color: Color { a: a * c.a, ..c.clone() } }).collect() }
            *s.paint_mut() = q;
            true
        })
    }
    let mut out = items.to_vec();
    out.iter_mut().all(|i| { i.raw = None; apply(Arc::make_mut(&mut i.n), &m, &v) }).then_some(out)
}

/// Colore e maschera lungo lo stesso asse: un gradiente solo.
fn twin(p: &mut Paint, m: &Paint, alpha: &[(f32, f32)]) -> bool {
    let (Paint::Grad { kind, stops, p0, p1, ratio, focus, .. }, Paint::Grad { kind: k, p0: a, p1: b, ratio: r, focus: f, .. }) = (p, m) else { return false };
    let d = *p1 - *p0;
    let len = d.hypot2();
    // la maschera può coprire un altro tratto dello stesso asse, o andare al contrario
    let (u, w) = ((*a - *p0).dot(d) / len, (*b - *p0).dot(d) / len);
    let e = len.sqrt() * 0.01;
    let on = |q: Point, t: f64| (q - (*p0 + d * t)).hypot() < e;
    let same = *kind == *k && (*ratio - *r).abs() < 0.02 && (*focus - *f).hypot() < 0.02 && (w - u).abs() > 1e-3
        && match kind { GradKind::Linear => on(*a, u) && on(*b, w), GradKind::Radial => (*a - *p0).hypot() < e && ((*b - *a).hypot() / len.sqrt() - 1.).abs() < 0.02, _ => false };
    if !same { return false }
    let (u, w) = if *kind == GradKind::Radial { (0., 1.) } else { (u as f32, w as f32) };
    let at = |v: &[(f32, f32)], t: f32| match v.iter().position(|s| s.0 >= t) { Some(0) => v[0].1, None => v.last().unwrap().1, Some(i) => { let (a, b) = (v[i - 1], v[i]); if b.0 - a.0 < 1e-6 { b.1 } else { a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0) } } };
    let color = |t: f32| match stops.iter().position(|s| s.t >= t) { Some(0) => stops[0].color.clone(), None => stops.last().unwrap().color.clone(), Some(i) => { let (a, b) = (&stops[i - 1], &stops[i]); a.color.lerp(&b.color, ((t - a.t) / (b.t - a.t).max(1e-6)).clamp(0., 1.)) } };
    let mut ts: Vec<f32> = stops.iter().map(|s| s.t).chain(alpha.iter().map(|s| u + s.0 * (w - u))).filter(|t| (0. ..=1.).contains(t)).collect();
    ts.sort_by(f32::total_cmp);
    ts.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    let out = ts.into_iter().map(|t| { let c = color(t); let a = at(alpha, (t - u) / (w - u)); Stop { t, color: Color { a: c.a * a, ..c } } }).collect();
    *stops = out;
    true
}

impl<'a> Device<'a> for Sink<'a> {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        self.flush();
        self.shape(path, props, mode);
    }
    fn push_clip_path(&mut self, c: &ClipPath) {
        self.flush();
        self.stack.push(Frame::new(What::Clip(c.clone())));
    }
    fn pop_clip(&mut self) { self.end(|w| matches!(w, What::Clip(_))) }
    fn push_transparency_group(&mut self, opacity: f32, mask: Option<SoftMask<'a>>, mode: hayro_interpret::BlendMode, _isolated: bool, _knockout: bool) {
        self.flush();
        self.stack.push(Frame::new(What::Group { opacity, mask, mode: blend(mode) }));
    }
    fn pop_transparency_group(&mut self) { self.end(|w| matches!(w, What::Group { .. })) }
    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        self.flush();
        let wrap = props.soft_mask.is_some() || props.blend_mode != Default::default();
        if wrap { self.stack.push(Frame::new(What::Group { opacity: 1., mask: props.soft_mask.clone(), mode: blend(props.blend_mode) })) }
        self.photo(image, props.transform);
        if wrap { self.close() }
    }
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, mode: &DrawMode) {
        if matches!(mode, DrawMode::Invisible) { return }
        for g in run.glyphs() {
            let m = props.transform * g.transform();
            if !m.is_finite() { continue }
            match &**g {
                Glyph::Type3(t) => {
                    self.flush();
                    t.interpret(self, props.transform, g.transform(), &props.paint);
                }
                Glyph::Outline(o) => {
                    let s = match o.as_unicode() { Some(BfString::Char(c)) => c.to_string(), Some(BfString::String(s)) => s, None => String::new() };
                    let shape = m * o.outline();
                    // il contorno è in millesimi del corpo
                    let c = m.as_coeffs();
                    let em = [c[0] * 1000., c[1] * 1000., -c[2] * 1000., -c[3] * 1000.];
                    let at = Point::new(c[4], c[5]);
                    let pen = at + Vec2::new(c[0], c[1]) * o.advance_width().unwrap_or(500.) as f64;
                    let special = props.soft_mask.is_some() || !matches!(props.paint, PdfPaint::Color(_));
                    let key = (props.paint.cache_key(), matches!(mode, DrawMode::Fill(_)));
                    let size = Vec2::new(em[2], em[3]).hypot();
                    let ahead = Vec2::new(em[0], em[1]) / Vec2::new(em[0], em[1]).hypot().max(1e-12);
                    if let Some(l) = &mut self.line {
                        let d = at - l.pen;
                        let (along, off) = (d.dot(ahead), d.cross(ahead));
                        let same = !special && l.key == o.identifier().font_key() && l.paint == key && l.mode == blend(props.blend_mode) && (l.m[2] - em[2]).abs().max((l.m[3] - em[3]).abs()) < size * 1e-3 && (Vec2::new(l.m[0], l.m[1]) / Vec2::new(l.m[0], l.m[1]).hypot().max(1e-12) - ahead).hypot() < 1e-3 && off.abs() < size * 0.02 && along > -size * 0.25 && along < size * 1.2;
                        if same {
                            if along > size * 0.18 && !l.s.ends_with(' ') && !s.starts_with(' ') { l.s.push(' ') }
                            l.s.push_str(&s);
                            l.blind |= s.is_empty() || s.chars().any(|c| c.is_control() || ('\u{e000}'..'\u{f8ff}').contains(&c));
                            l.path.extend(shape);
                            let wide = Vec2::new(em[0], em[1]).hypot();
                            if l.fake || (wide - Vec2::new(l.m[0], l.m[1]).hypot()).abs() > size * 1e-3 { l.fake = true; (l.m[0], l.m[1]) = (ahead.x * size, ahead.y * size) }
                            l.pen = pen;
                            continue;
                        }
                    }
                    self.flush();
                    if shape.elements().is_empty() && s.trim().is_empty() { continue }
                    let b = if shape.elements().is_empty() { Rect::from_points(at, pen) } else { shape.bounding_box() };
                    let wrap = props.soft_mask.clone();
                    if let Some(m) = &wrap { self.stack.push(Frame::new(What::Group { opacity: 1., mask: Some(m.clone()), mode: BlendMode::Normal })) }
                    let Some(ink) = self.ink(&props.paint, b) else { if wrap.is_some() { self.close() } continue };
                    let paint = match ink { Ink::Paint(p) => p, Ink::Picture(n) => Paint::Solid(average(&n)) };
                    let style = match mode {
                        DrawMode::Fill(_) | DrawMode::Invisible => vec![AppItem::fill(paint)],
                        DrawMode::Stroke(s) => vec![AppItem::stroke(stroke_of(s, size_of(props.transform), paint))],
                        DrawMode::FillAndStroke(_, s) => vec![AppItem::fill(paint.clone()), AppItem::stroke(stroke_of(s, size_of(props.transform), paint))],
                    };
                    self.line = Some(Line {
                        blind: s.is_empty() || s.chars().any(|c| c.is_control() || ('\u{e000}'..'\u{f8ff}').contains(&c)),
                        fake: false, s, path: shape, m: em, from: at, pen, font: o.font_data().and_then(|f| f.postscript_name).map(bare_font),
                        key: o.identifier().font_key(), paint: key, style, mode: blend(props.blend_mode),
                        upright: run.writing_mode() == hayro_interpret::hayro_cmap::WritingMode::Horizontal,
                    });
                    if special { self.flush() }
                    if wrap.is_some() { self.close() }
                }
            }
        }
    }
    fn begin_marked_content(&mut self, tag: &[u8], props: Option<&Dict<'_>>) {
        let name = props.filter(|_| tag == b"OC").and_then(|d| d.get::<hayro_interpret::hayro_syntax::object::String>(&b"Name"[..])).map(|s| label(s.as_bytes()));
        let at = name.map(|n| {
            self.flush();
            self.stack.push(Frame::new(What::Layer(n)));
            self.stack.len()
        });
        self.marks.push(at);
    }
    fn end_marked_content(&mut self) {
        // se dentro è rimasto aperto un ritaglio, il livello si chiude con quello che lo contiene
        if let Some(Some(d)) = self.marks.pop() { if self.stack.len() == d && matches!(self.stack[d - 1].what, What::Layer(_)) { self.close() } }
    }
}
impl<'a> Sink<'a> {
    fn end(&mut self, is: impl Fn(&What) -> bool) {
        self.flush();
        while self.stack.len() > 1 && matches!(self.stack.last().unwrap().what, What::Layer(_)) { self.close() }
        if self.stack.last().is_some_and(|f| is(&f.what)) { self.close() }
    }
}
fn label(b: &[u8]) -> String {
    if b.starts_with(&[0xFE, 0xFF]) { return String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()) }
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) { return String::from_utf8_lossy(&b[3..]).into() }
    b.iter().map(|c| *c as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Un PDF minimo: la pagina, le sue risorse e gli altri oggetti. Senza indice, che il lettore ricostruisce.
    fn file(page: &str, res: &str, more: &[&str]) -> Vec<u8> {
        let mut s = format!("%PDF-1.7\n1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n2 0 obj\n<</Type/Pages/Kids[3 0 R]/Count 1>>\nendobj\n3 0 obj\n<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 150]/Contents 4 0 R/Resources<<{res}>>>>\nendobj\n4 0 obj\n<</Length {}>>\nstream\n{page}\nendstream\nendobj\n", page.len());
        for (i, o) in more.iter().enumerate() { s += &format!("{} 0 obj\n{o}\nendobj\n", i + 5) }
        (s + "trailer\n<</Root 1 0 R/Size 20>>\n%%EOF\n").into_bytes()
    }
    fn open(page: &str, res: &str, more: &[&str]) -> Doc { import(file(page, res, more), 0..1).unwrap().0 }
    fn kids(d: &Doc) -> &Vec<Arc<Node>> { d.layers[0].children().unwrap() }
    fn paint(n: &Node) -> Paint { n.style[0].paint().clone() }

    #[test]
    fn shapes_become_objects() {
        let d = open("1 0 0 rg 0 0 1 RG 3 w 30 30 60 45 re B  0 0 0 1 k 150 30 m 200 130 250 130 280 30 c h f  q 100 0 0 50 0 0 cm 0.02 w 0 0 m 1 1 l S Q", "", &[]);
        assert_eq!(d.boards[0].rect, Rect::new(0., 0., 400., 200.));
        let k = kids(&d);
        assert_eq!(k.len(), 3);
        // riempimento e bordo sullo stesso oggetto, in pixel e con l'asse verticale verso il basso
        assert_eq!(k[0].style.len(), 2);
        assert!(matches!(k[0].kind, Kind::Rect { x, y, w, h, .. } if (x - 40.).abs() < 1e-3 && (y - 100.).abs() < 1e-3 && (w - 80.).abs() < 1e-3 && (h - 60.).abs() < 1e-3));
        assert!(matches!(&k[0].style[1].look, Look::Stroke(s) if (s.width - 4.).abs() < 1e-3));
        assert_eq!(paint(&k[1]), Paint::Solid(Color::cmyk(0., 0., 0., 1.)));
        // un tratto deformato tiene la sua deformazione
        assert!(k[2].xf != Affine::IDENTITY);
    }
    #[test]
    fn clips_only_when_needed() {
        let d = open("q 0 0 300 150 re W n 1 0 0 rg 10 10 20 20 re f Q  q 150 75 m 200 75 l 175 120 l h W n 0 1 0 rg 100 0 200 150 re f Q  q 150 75 m 200 75 l 175 120 l h W n 0 1 0 rg 160 80 90 90 re f Q", "", &[]);
        let k = kids(&d);
        assert_eq!(k.len(), 3);
        assert!(matches!(k[0].kind, Kind::Rect { .. }));
        // un fondo pieno dentro una sagoma è la sagoma colorata
        assert!(matches!(&k[1].kind, Kind::Path(p) if p[0].nodes.len() == 3) && !k[1].is_clip());
        assert!(k[2].is_clip());
    }
    #[test]
    fn gradients_masks_and_opacity() {
        let sh = "<</ShadingType 2/ColorSpace/DeviceRGB/Coords[0 0 300 0]/Extend[true true]/Function<</FunctionType 2/Domain[0 1]/C0[1 0 0]/C1[0 0 1]/N 1>>>>";
        let gray = "<</ShadingType 2/ColorSpace/DeviceGray/Coords[0 0 300 0]/Extend[true true]/Function<</FunctionType 2/Domain[0 1]/C0[1]/C1[0]/N 1>>>>";
        let form = "<</Type/XObject/Subtype/Form/BBox[0 0 300 150]/Group<</S/Transparency/CS/DeviceGray>>/Resources<</Shading<</G 6 0 R>>>>/Length 5>>\nstream\n/G sh\nendstream";
        let d = open("q 20 20 m 120 20 l 70 120 l h W n /S sh Q  q /M gs 0 1 0 rg 150 20 100 100 re f Q  q /H gs 1 0 0 rg 0 0 10 10 re f Q",
            "/Shading<</S 5 0 R>>/ExtGState<</M<</SMask<</S/Luminosity/G 7 0 R>>>>/H<</ca .5/BM/Multiply>>>>", &[sh, gray, form]);
        let k = kids(&d);
        assert_eq!(k.len(), 3);
        let Paint::Grad { p0, p1, stops, .. } = paint(&k[0]) else { panic!() };
        assert!((p0.x, p1.x) == (0., 400.) && stops.len() == 2 && matches!(&k[0].kind, Kind::Path(p) if p[0].nodes.len() == 3));
        // la maschera sfumata diventa trasparenza del verde
        let Paint::Grad { stops, .. } = paint(&k[1]) else { panic!("{:?}", k[1].kind) };
        assert!(stops[0].color.a > 0.98 && stops.last().unwrap().color.a < 0.02 && crate::color::to_rgba(&stops[0].color)[1] > 0.98);
        assert!(k[2].mode == BlendMode::Multiply);
        let Paint::Solid(c) = paint(&k[2]) else { panic!() };
        assert!((c.a * k[2].opacity - 0.5).abs() < 0.01);
    }
    #[test]
    fn layers_spots_and_patterns() {
        let cell = "<</PatternType 1/PaintType 1/TilingType 1/BBox[0 0 10 10]/XStep 15/YStep 30/Resources<<>>/Length 20>>\nstream\n1 0 0 rg 2 2 4 4 re f\nendstream";
        let d = open("/OC /A BDC /Sp cs 0.5 scn 0 0 50 50 re f EMC  /OC /B BDC /Pattern cs /P scn 100 0 100 100 re f EMC",
            "/Properties<</A 6 0 R/B 7 0 R>>/Pattern<</P 5 0 R>>/ColorSpace<</Sp[/Separation/Acme#20Red/DeviceCMYK<</FunctionType 2/Domain[0 1]/C0[0 0 0 0]/C1[0 1 .9 0]/N 1>>]>>",
            &[cell, "<</Type/OCG/Name(Sfondo)>>", "<</Type/OCG/Name(Disegno)>>"]);
        assert_eq!(d.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Sfondo", "Disegno"]);
        assert!(d.layers.iter().all(|l| l.is_layer()));
        let Paint::Solid(Color { space: Space::Spot(n, c, t), .. }) = paint(&kids(&d)[0]) else { panic!() };
        assert!(n == "Acme Red" && (c[1] - 1.).abs() < 1e-3 && (t - 0.5).abs() < 1e-3);
        assert_eq!(d.patterns.len(), 1);
        assert!((d.patterns[0].w - 20.).abs() < 1e-3 && (d.patterns[0].h - 40.).abs() < 1e-3);
    }
    #[test]
    fn text_stays_text_when_the_font_is_here() {
        // tutti quelli che ci sono: su Windows e macOS c'è Arial, che la libreria sostituisce in un altro modo
        for (font, family) in ["DejaVuSans", "ArialMT", "Arial", "TimesNewRomanPSMT", "CourierNewPSMT", "Verdana", "LiberationSans"].iter().filter_map(|n| crate::text::by_postscript(n).map(|f| (*n, f.0))) {
        // non incorporato: si usa quello installato
        let wide = |c: u8| crate::text::advance(&Text { s: (c as char).to_string(), family: family.clone(), size: 1000., weight: 400, italic: false, box_w: None, align: 0, line_h: 1.25, spacing: 0., dir: Dir::Horizontal, orient: Orient::Auto, on_path: None, runs: vec![] }).round().to_string();
        let w = (32..=126).map(wide).collect::<Vec<_>>().join(" ");
        let d = open("BT 0 0 1 rg /F 24 Tf 20 50 Td (Listino 2027) Tj ET", "/Font<</F 5 0 R>>", &[&format!("<</Type/Font/Subtype/TrueType/BaseFont/{font}/Encoding/WinAnsiEncoding/FirstChar 32/LastChar 126/Widths[{w}]/FontDescriptor<</Type/FontDescriptor/FontName/{font}/Flags 32>>>>")]);
        let k = kids(&d);
        assert_eq!(k.len(), 1, "{font}");
        let Kind::Text(t) = &k[0].kind else { panic!("{font}: {:?}", k[0].name) };
        assert!(t.s == "Listino 2027" && t.family == family && (t.size - 32.).abs() < 0.01, "{t:?}");
        }
    }
    #[test]
    fn refuses_what_it_cannot_read() {
        assert!(pages(b"%!PS-Adobe-3.0 EPSF-3.0").is_err());
        assert!(import(b"%PDF-1.7 niente".to_vec(), 0..1).is_err());
        let d = file("BT /F 12 Tf 10 10 Td (This is an Adobe Illustrator File that was) Tj 0 20 Td (This is an Adobe Illustrator File that was) Tj ET", "/Font<</F<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>", &[]);
        assert_eq!(import(d, 0..1).unwrap_err(), tr("ui.ai_without_pdf"));
    }
    /// Un disegno di Vezeria esportato in PDF e riaperto deve sembrare lo stesso.
    #[test]
    fn there_and_back() {
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 200 200'><defs><linearGradient id='a' gradientTransform='rotate(30)'><stop stop-color='#f00'/><stop offset='1' stop-color='#00f'/></linearGradient><radialGradient id='b'><stop stop-color='#ff0'/><stop offset='1' stop-color='#080'/></radialGradient></defs><rect x='10' y='10' width='80' height='60' rx='12' fill='url(#a)'/><ellipse cx='150' cy='50' rx='40' ry='25' fill='url(#b)' stroke='#000' stroke-width='5'/><g opacity='.5'><circle cx='60' cy='140' r='35' fill='#c0c'/><circle cx='95' cy='140' r='35' fill='#0cc'/></g><path d='M130 190L160 110L190 190' fill='none' stroke='#333' stroke-width='8' stroke-linejoin='round' stroke-dasharray='20 6'/></svg>";
        let a = crate::svg_in::import(svg).unwrap().0;
        let draw = |d: &Doc| crate::raster::render(&crate::scene::build(d, 2., crate::color::Proof::Off).cmds, d.boards[0].rect, 2., Some(Color::white()), &crate::color::Proof::Off).unwrap();
        let pdf = crate::pdf::export(&a, &crate::scene::build(&a, 4., crate::color::Proof::Off), crate::pdf::Opts { cmyk: false, marks: false, bleed: 0. });
        let (b, w) = import(pdf, 0..1).unwrap();
        assert!(w.is_empty(), "{w:?}");
        let (x, y) = (draw(&a), draw(&b));
        assert_eq!((x.width(), x.height()), (y.width(), y.height()));
        let off = x.data().chunks(4).zip(y.data().chunks(4)).filter(|(p, q)| p.iter().zip(*q).any(|(a, b)| a.abs_diff(*b) > 40)).count();
        assert!(off * 200 < (x.width() * x.height()) as usize, "{off}");
    }
}
