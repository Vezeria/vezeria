//! Testo: caratteri di sistema, composizione OpenType, a capo automatico, testo su tracciato.
use crate::geom::{flatten, Arc1};
use crate::model::{Dir, Orient, Text};
use fontdb::{Database, Family, Query, Style, Weight, ID};
use kurbo::{Affine, BezPath, Vec2};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

struct Fonts {
    db: Database,
    names: Vec<String>,
    data: Mutex<HashMap<ID, (Arc<Vec<u8>>, u32)>>,
}
fn fonts() -> &'static Fonts {
    static F: OnceLock<Fonts> = OnceLock::new();
    F.get_or_init(|| {
        let mut db = Database::new();
        db.load_font_data(epaint_default_fonts::UBUNTU_LIGHT.to_vec());
        db.load_font_data(epaint_default_fonts::HACK_REGULAR.to_vec());
        db.load_system_fonts();
        let mut names: Vec<String> = db.faces().filter_map(|f| f.families.first().map(|f| f.0.clone())).collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        Fonts { db, names, data: Default::default() }
    })
}
pub fn families() -> &'static [String] {
    &fonts().names
}
/// Il carattere installato con questo nome PostScript: famiglia, peso, corsivo.
pub fn by_postscript(name: &str) -> Option<(String, u16, bool)> {
    // «Arial,Bold» e «Arial-BoldMT» sono lo stesso carattere
    let bare = |s: &str| {
        let n = s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        match ["arial", "timesnewroman", "couriernew"].iter().find(|f| n.starts_with(**f)) { Some(f) => { let r = &n[f.len()..]; format!("{f}{}", r.strip_prefix("ps").unwrap_or(r).trim_end_matches("mt")) } None => n }
    };
    let n = bare(name);
    let n = match n.as_str() { "helvetica" => "arial", "helveticabold" => "arialbold", "helveticaoblique" => "arialitalic", "timesroman" => "timesnewroman", "courier" => "couriernew", o => o };
    let f = fonts().db.faces().find(|f| bare(&f.post_script_name) == n)?;
    let r = (f.families.first()?.0.clone(), f.weight.0, f.style != Style::Normal);
    // dev'essere proprio quello che si otterrebbe scegliendo famiglia e peso dal pannello
    let q = Query { families: &[Family::Name(&r.0)], weight: Weight(r.1), style: if r.2 { Style::Italic } else { Style::Normal }, ..Default::default() };
    (fonts().db.query(&q) == Some(f.id)).then_some(r)
}
/// Il carattere installato più vicino a uno che manca: stesso nome, poi stessa famiglia, poi uno che abbia quelle lettere.
pub fn stand_in(names: &[&str], weight: u16, italic: bool, must: Option<char>) -> Option<(Arc<Vec<u8>>, u32)> {
    let bare = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let f = fonts();
    let data = |id: ID| f.db.with_face_data(id, |d, i| (Arc::new(d.to_vec()), i));
    for n in names { if let Some(k) = f.db.faces().find(|k| bare(&k.post_script_name) == bare(n)) { return data(k.id) } }
    let style = if italic { Style::Italic } else { Style::Normal };
    for n in names {
        let n = bare(n);
        let like = [("arial", "Liberation Sans"), ("helvetica", "Liberation Sans"), ("timesnewroman", "Liberation Serif"), ("courier", "Liberation Mono")];
        let fam = f.names.iter().filter(|m| m.len() > 3 && n.starts_with(&bare(m))).max_by_key(|m| m.len()).map(|s| s.as_str()).or_else(|| like.iter().find(|l| n.starts_with(l.0)).map(|l| l.1));
        let Some(fam) = fam else { continue };
        let heavy = if n.contains("bold") { 700 } else { weight };
        if let Some(id) = f.db.query(&Query { families: &[Family::Name(fam)], weight: Weight(heavy), style, ..Default::default() }) { return data(id) }
    }
    // per cinese, giapponese e coreano serve un carattere che abbia anche numeri e parentesi
    static ASIAN: OnceLock<Mutex<HashMap<(char, bool), Option<ID>>>> = OnceLock::new();
    let c = must?;
    let heavy = weight >= 600;
    let id = *ASIAN.get_or_init(Default::default).lock().unwrap().entry((c, heavy)).or_insert_with(|| {
        let mut v: Vec<&fontdb::FaceInfo> = f.db.faces().filter(|k| k.style == Style::Normal).collect();
        v.sort_by_key(|k| (k.monospaced, k.weight.0.abs_diff(if heavy { 700 } else { 400 })));
        v.into_iter().find(|k| f.db.with_face_data(k.id, |d, i| rustybuzz::ttf_parser::Face::parse(d, i).is_ok_and(|a| [c, '5', '(', 'A'].iter().all(|c| a.glyph_index(*c).is_some()))).unwrap_or(false)).map(|k| k.id)
    });
    data(id?)
}
pub const DEFAULT: &str = "Ubuntu";
pub fn default_family() -> String {
    let n = families();
    for w in ["Inter", "Helvetica Neue", "Segoe UI", "Arial", "DejaVu Sans", "Ubuntu", "Ubuntu-Light", "Ubuntu Light"] {
        if n.iter().any(|x| x == w) {
            return w.into();
        }
    }
    n.first().cloned().unwrap_or(DEFAULT.into())
}
fn pick(fam: &str, weight: u16, italic: bool) -> Option<(Arc<Vec<u8>>, u32)> {
    let f = fonts();
    let q = Query {
        families: &[Family::Name(fam), Family::SansSerif, Family::Name("Ubuntu"), Family::Name("Ubuntu Light")],
        weight: Weight(weight),
        style: if italic { Style::Italic } else { Style::Normal },
        ..Default::default()
    };
    let id = f.db.query(&q).or_else(|| f.db.faces().next().map(|f| f.id))?;
    let mut c = f.data.lock().unwrap();
    if let Some(d) = c.get(&id) {
        return Some(d.clone());
    }
    let d = f.db.with_face_data(id, |d, i| (Arc::new(d.to_vec()), i))?;
    c.insert(id, d.clone());
    Some(d)
}
struct Pen(BezPath);
impl rustybuzz::ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((x as f64, y as f64))
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((x as f64, y as f64))
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to((a as f64, b as f64), (x as f64, y as f64))
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.curve_to((a as f64, b as f64), (c as f64, d as f64), (x as f64, y as f64))
    }
    fn close(&mut self) {
        self.0.close_path()
    }
}
/// Carattere di riserva per un simbolo che quello scelto non ha.
fn fallback(ch: char, weight: u16) -> Option<(Arc<Vec<u8>>, u32)> {
    static SEEN: OnceLock<Mutex<HashMap<char, Option<ID>>>> = OnceLock::new();
    let f = fonts();
    let load = |id: ID| {
        let mut c = f.data.lock().unwrap();
        if let Some(d) = c.get(&id) { return Some(d.clone()) }
        let d = f.db.with_face_data(id, |d, i| (Arc::new(d.to_vec()), i))?;
        c.insert(id, d.clone());
        Some(d)
    };
    let mut seen = SEEN.get_or_init(Default::default).lock().unwrap();
    if let Some(r) = seen.get(&ch) { return r.and_then(load) }
    let has = |id: ID| f.db.with_face_data(id, |d, i| {
        let Ok(face) = rustybuzz::ttf_parser::Face::parse(d, i) else { return false };
        // i caratteri a immagini (certe emoji) non hanno un contorno da disegnare
        face.glyph_index(ch).is_some_and(|g| face.outline_glyph(g, &mut Pen(BezPath::new())).is_some())
    }).unwrap_or(false);
    // prima quelli già serviti per altri simboli: uno stesso alfabeto resta in un carattere solo
    let known: Vec<ID> = seen.values().flatten().copied().collect();
    // per ultimi quelli a larghezza fissa e quelli d'emergenza, brutti ma pieni di simboli
    let poor = |f: &fontdb::FaceInfo| f.monospaced || f.families.first().is_some_and(|n| n.0.starts_with("Unifont") || n.0.starts_with("Last") || n.0.starts_with("Free"));
    let mut all: Vec<((bool, u16), ID)> = f.db.faces().filter(|f| f.style == Style::Normal).map(|f| ((poor(f), f.weight.0.abs_diff(weight)), f.id)).collect();
    all.sort_by_key(|f| f.0);
    let r = known.into_iter().chain(all.into_iter().map(|f| f.1)).find(|i| has(*i));
    seen.insert(ch, r);
    r.and_then(load)
}
struct Glyph {
    id: u16,
    adv: f64,
    off: Vec2,
    /// byte del testo da cui nasce
    at: usize,
    /// in una colonna: dritto, non coricato
    up: bool,
}
/// Un carattere (o una legatura) al suo posto, per il cursore e l'evidenziazione.
#[derive(Clone, Debug)]
pub struct Cell {
    pub at: usize,
    /// dall'origine sulla linea di base alle coordinate del testo
    pub m: Affine,
    pub adv: f64,
    pub up: f64,
    pub down: f64,
}
#[derive(Default, Debug)]
pub struct Layout {
    /// (tratto, tracciato delle sue lettere)
    pub pieces: Vec<(usize, BezPath)>,
    pub cells: Vec<Cell>,
}
/// Caratteristiche di un tratto, complete.
#[derive(Clone, PartialEq)]
struct Attr { family: String, weight: u16, italic: bool, size: f64, spacing: f64, shift: f64 }
struct Ch { at: usize, c: char, run: usize, face: usize, up: bool,
    /// livello bidirezionale: dispari = da destra a sinistra
    level: u8 }
fn is(c: char, v: &[(u32, u32)]) -> bool { v.iter().any(|r| (r.0..=r.1).contains(&(c as u32))) }
/// Lettere che nelle colonne restano dritte (Unicode UTR 50).
fn stands(c: char) -> bool {
    is(c, &[(0xA7, 0xA7), (0xA9, 0xA9), (0xAE, 0xAE), (0xB1, 0xB1), (0xBC, 0xBE), (0xD7, 0xD7), (0xF7, 0xF7), (0x1100, 0x11FF), (0x1401, 0x167F), (0x2016, 0x2016), (0x2020, 0x2021), (0x2030, 0x2031), (0x203B, 0x203C),
        (0x2042, 0x2042), (0x2047, 0x2049), (0x2051, 0x2051), (0x2100, 0x218F), (0x221E, 0x221E), (0x2234, 0x2235), (0x2460, 0x24FF), (0x25A0, 0x2767), (0x2776, 0x2793), (0x2B12, 0x2B2F), (0x2B50, 0x2B59), (0x2E80, 0xA4CF), (0xA960, 0xA97F), (0xAC00, 0xD7FF),
        (0xE000, 0xFAFF), (0xFE10, 0xFE1F), (0xFE30, 0xFE48), (0xFE50, 0xFE57), (0xFE5F, 0xFE62), (0xFE67, 0xFE6F), (0xFF01, 0xFF0C), (0xFF0E, 0xFF1B), (0xFF1F, 0xFF60), (0xFFE0, 0xFFE7), (0x13000, 0x1343F), (0x1B000, 0x1B2FF), (0x1D300, 0x1D37F), (0x1F000, 0x1FAFF), (0x20000, 0x3FFFD)])
}
/// Parentesi e trattini lunghi: nelle colonne hanno una forma apposta, oppure si coricano.
fn turns(c: char) -> bool { is(c, &[(0x2329, 0x232A), (0x3008, 0x3011), (0x3014, 0x301F), (0x3030, 0x3030), (0x30A0, 0x30A0), (0x30FC, 0x30FC), (0xFE59, 0xFE5E), (0xFF08, 0xFF09), (0xFF1A, 0xFF1B), (0xFF3B, 0xFF3B), (0xFF3D, 0xFF3D), (0xFF3F, 0xFF3F), (0xFF5B, 0xFF60), (0xFFE3, 0xFFE3)]) }
/// Cinese e giapponese vanno a capo fra una lettera e l'altra, ma non prima di un punto né dopo una parentesi aperta.
fn may_break(a: char, b: char) -> bool {
    let wide = |c| is(c, &[(0x2E80, 0x312F), (0x3190, 0xA4CF), (0xF900, 0xFAFF), (0xFF00, 0xFFEF), (0x20000, 0x3FFFD)]);
    (wide(a) || wide(b)) && !"、。，．,.・：；:;？！?!）］｝)]}」』】〉》〕〗ー…‥々ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ\u{3099}\u{309a}".contains(b) && !"（［｛([{「『【〈《〔〖".contains(a) && !is(b, &[(0xFE00, 0xFE0F), (0x300, 0x36F)])
}
/// Origine: angolo in alto a sinistra del riquadro (o linea di base se senza riquadro).
pub fn outline(t: &Text, along: Option<&BezPath>) -> BezPath {
    let l = layout(t, along);
    match &l.pieces[..] {
        [one] => one.1.clone(),
        v => v.iter().flat_map(|p| p.1.elements().iter().copied()).collect(),
    }
}
/// Compone il testo. Le ultime composizioni restano in memoria: vengono chieste più volte per ogni disegno.
pub fn layout(t: &Text, along: Option<&BezPath>) -> Arc<Layout> {
    type Seen = Vec<(Text, Option<BezPath>, Arc<Layout>)>;
    static LAST: Mutex<Seen> = Mutex::new(vec![]);
    // il colore non sposta le lettere, ma decide dove una legatura va spezzata: conta anche quello
    if let Some(l) = LAST.lock().unwrap().iter().find(|l| l.0 == *t && l.1.as_ref() == along) { return l.2.clone() }
    let l = Arc::new(compose(t, along));
    let mut c = LAST.lock().unwrap();
    if c.len() > 80 { c.drain(..40); }
    c.push((t.clone(), along.cloned(), l.clone()));
    l
}
/// Quanto avanza la penna scrivendo una riga sola, spazi finali compresi.
pub fn advance(t: &Text) -> f64 { let v = t.vertical(); layout(t, None).cells.iter().map(|c| { let p = c.m.translation(); (if v { p.y } else { p.x }) + c.adv }).fold(0., f64::max) }
fn compose(t: &Text, along: Option<&BezPath>) -> Layout {
    let ok = |v: f64, d: f64| if v.is_finite() { v } else { d };
    let base = Attr { family: t.family.clone(), weight: t.weight, italic: t.italic, size: ok(t.size, 16.).max(0.01), spacing: ok(t.spacing, 0.), shift: 0. };
    let spans = t.spans();
    let attrs: Vec<Attr> = spans.iter().map(|(_, f)| Attr {
        family: f.family.clone().unwrap_or(base.family.clone()), weight: f.weight.unwrap_or(base.weight), italic: f.italic.unwrap_or(base.italic),
        size: ok(f.size.unwrap_or(base.size), base.size).max(0.01), spacing: ok(f.spacing.unwrap_or(base.spacing), 0.), shift: ok(f.shift.unwrap_or(0.), 0.),
    }).collect();
    // caratteri tipografici: quelli scelti, poi quelli di riserva
    type Key = (Arc<Vec<u8>>, u32, u16);
    let mut data: Vec<Key> = vec![];
    let slot = |data: &mut Vec<Key>, d: (Arc<Vec<u8>>, u32), w: u16| data.iter().position(|k| Arc::ptr_eq(&k.0, &d.0) && k.1 == d.1 && k.2 == w).unwrap_or_else(|| { data.push((d.0, d.1, w)); data.len() - 1 });
    let mut own = vec![];
    for a in &attrs {
        let Some(d) = pick(&a.family, a.weight, a.italic) else { return Layout::default() };
        own.push(slot(&mut data, d, a.weight));
    }
    let mut chars: Vec<Ch> = vec![];
    {
        let maps: Vec<Option<rustybuzz::ttf_parser::Face>> = data.iter().map(|d| rustybuzz::ttf_parser::Face::parse(&d.0, d.1).ok()).collect();
        let mut run = 0;
        let bidi = unicode_bidi::BidiInfo::new(&t.s, None);
        let mut miss: Vec<usize> = vec![];
        for (at, c) in t.s.char_indices() {
            while spans.get(run).is_some_and(|s| at >= s.0.end) && run + 1 < spans.len() { run += 1 }
            let mark = matches!(c, '\u{200c}' | '\u{200d}' | '\u{fe00}'..='\u{fe0f}' | '\u{300}'..='\u{36f}');
            let face = if mark { chars.last().map_or(own[run], |c: &Ch| c.face) } else { own[run] };
            if !mark && !c.is_whitespace() && !c.is_control() && maps[face].as_ref().is_none_or(|f| f.glyph_index(c).is_none()) { miss.push(chars.len()) }
            chars.push(Ch { at, c, run, face, up: false, level: bidi.levels.get(at).map_or(0, |l| l.number()) });
        }
        drop(maps);
        for i in miss {
            let w = attrs[chars[i].run].weight;
            if let Some(d) = fallback(chars[i].c, w) { chars[i].face = slot(&mut data, d, w) }
        }
        // gli spazi fra parole di riserva scritte da destra restano con loro: un tratto solo, lettere legate
        for i in 1..chars.len() { if chars[i].c == ' ' && chars[i].level % 2 == 1 && chars[i - 1].level == chars[i].level && chars[i - 1].run == chars[i].run { chars[i].face = chars[i - 1].face } }
    }
    let faces: Vec<Option<rustybuzz::Face>> = data.iter().map(|d| {
        let mut f = rustybuzz::Face::from_slice(&d.0, d.1)?;
        if f.is_variable() { f.set_variations(&[rustybuzz::Variation { tag: rustybuzz::ttf_parser::Tag::from_bytes(b"wght"), value: d.2 as f32 }]) }
        Some(f)
    }).collect();
    let em = |f: usize| faces[f].as_ref().map_or(1000., |f| f.units_per_em() as f64).max(1.);
    let glyph = |f: usize, id: u16, size: f64| {
        let mut p = Pen(BezPath::new());
        if let Some(f) = &faces[f] { f.outline_glyph(rustybuzz::ttf_parser::GlyphId(id), &mut p); }
        let k = size / em(f);
        Affine::scale_non_uniform(k, -k) * p.0
    };
    let vert = t.vertical() && along.is_none();
    if vert {
        for i in 0..chars.len() {
            let c = chars[i].c;
            let mark = is(c, &[(0x200C, 0x200D), (0xFE00, 0xFE0F), (0x300, 0x36F), (0x3099, 0x309A), (0x1F3FB, 0x1F3FF)]);
            chars[i].up = match t.orient {
                _ if mark && i > 0 => chars[i - 1].up,
                Orient::Sideways => false,
                _ if turns(c) => faces[chars[i].face].as_ref().is_some_and(|f| {
                    let mut b = rustybuzz::UnicodeBuffer::new();
                    b.add(c, 0);
                    b.set_direction(rustybuzz::Direction::TopToBottom);
                    b.guess_segment_properties();
                    let g = rustybuzz::shape(f, &[], b);
                    g.glyph_infos().first().map(|g| g.glyph_id as u16) != f.glyph_index(c).map(|g| g.0)
                }),
                Orient::Upright => true,
                Orient::Auto => stands(c),
            };
        }
    }
    // tratti da comporre insieme: stesso carattere e stessa misura. Il solo colore non interrompe la crenatura.
    let items = |c: &[Ch]| {
        let mut v: Vec<std::ops::Range<usize>> = vec![];
        for i in 0..c.len() {
            match v.last_mut() {
                Some(r) if c[r.start].face == c[i].face && c[r.start].up == c[i].up && c[r.start].level == c[i].level && attrs[c[r.start].run] == attrs[c[i].run] => r.end = i + 1,
                _ => v.push(i..i + 1),
            }
        }
        v
    };
    let shape = |c: &[Ch]| -> Vec<Glyph> {
        let a = &attrs[c[0].run];
        let Some(face) = &faces[c[0].face] else { return vec![] };
        let k = a.size / em(c[0].face);
        let end = c.last().unwrap().at + c.last().unwrap().c.len_utf8();
        let go = |off: &[(usize, usize)]| {
            let mut b = rustybuzz::UnicodeBuffer::new();
            // tabulazioni e caratteri di controllo non hanno un glifo: uscirebbe un riquadro "NO GLYPH"
            for c in c.iter().filter(|c| !c.c.is_control() || c.c == '\t') { b.add(if c.c == '\t' { ' ' } else { c.c }, c.at as u32) }
            let up = c[0].up;
            b.set_direction(if up { rustybuzz::Direction::TopToBottom } else if c[0].level % 2 == 1 { rustybuzz::Direction::RightToLeft } else { rustybuzz::Direction::LeftToRight });
            b.guess_segment_properties();
            let fe: Vec<rustybuzz::Feature> = off.iter().flat_map(|r| [b"liga", b"clig", b"calt"].map(|t| rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(t), 0, r.0..r.1))).collect();
            let g = rustybuzz::shape(face, &fe, b);
            g.glyph_infos().iter().zip(g.glyph_positions()).map(|(i, p)| {
                let at = i.cluster as usize;
                let tab = t.s.as_bytes().get(at) == Some(&b'\t');
                let off = Vec2::new(p.x_offset as f64 * k, -p.y_offset as f64 * k);
                let (adv, lift) = if up { (-p.y_advance, Vec2::new(a.shift, 0.)) } else { (p.x_advance, Vec2::new(0., -a.shift)) };
                Glyph { id: i.glyph_id as u16, adv: adv as f64 * k * if tab { 4. } else { 1. } + a.spacing, off: off + lift * base.size, at, up }
            }).collect::<Vec<_>>()
        };
        let g = go(&[]);
        // una legatura a cavallo di due stili va divisa, altrimenti metà avrebbe il colore dell'altra
        let mut cl: Vec<usize> = g.iter().map(|g| g.at).collect();
        cl.sort();
        cl.dedup();
        cl.push(end);
        let cut: Vec<(usize, usize)> = cl.windows(2).filter(|w| c.windows(2).any(|p| p[0].run != p[1].run && p[1].at > w[0] && p[1].at < w[1])).map(|w| (w[0], w[1])).collect();
        if cut.is_empty() { g } else { go(&cut) }
    };
    // glifi di una riga: (glifo, tratto di stile, carattere tipografico, ascissa), larghezza senza spazi finali
    let line = |c: &[Ch]| {
        let mut parts: Vec<(usize, Vec<Glyph>)> = items(c).into_iter().map(|r| (r.start, shape(&c[r]))).collect();
        // ordine visivo: si capovolgono i gruppi di tratti dal livello più alto al primo
        let top = c.iter().map(|c| c.level).max().unwrap_or(0);
        for l in (1..=top).rev() {
            let mut i = 0;
            while i < parts.len() {
                let e = i + parts[i..].iter().take_while(|p| c[p.0].level >= l).count();
                parts[i..e].reverse();
                i = e.max(i + 1);
            }
        }
        let (mut x, mut w, mut v) = (0., 0f64, vec![]);
        let last = c.iter().rev().find(|c| !c.c.is_whitespace()).map_or(0, |c| c.at + 1);
        for (s, g) in parts {
            for g in g {
                let run = c[c.partition_point(|c| c.at <= g.at).max(1) - 1].run;
                x += g.adv;
                if g.at < last { w = w.max(x) }
                v.push((run, c[s].face, x - g.adv, g));
            }
        }
        (v, w)
    };
    let mut out = Layout::default();
    let mut put = |run: usize, face: usize, m: Affine, g: &Glyph| {
        let a = &attrs[run];
        let f = faces[face].as_ref();
        let k = a.size / em(face);
        let (mut up, mut down) = (f.map_or(0.8 * a.size, |f| f.ascender() as f64 * k), f.map_or(0.2 * a.size, |f| -f.descender() as f64 * k));
        // in una colonna `m` corre verso il basso, al centro: le lettere coricate si centrano, quelle dritte si raddrizzano
        let (m, mut turn) = if vert && !g.up { (m * Affine::translate((0., (up - down) / 2.)), Affine::IDENTITY) } else { (m, Affine::IDENTITY) };
        if vert && g.up { turn = Affine::rotate(-std::f64::consts::FRAC_PI_2); (up, down) = (a.size / 2., a.size / 2.) }
        let b = (m * turn * Affine::translate(g.off)) * glyph(face, g.id, a.size);
        match out.pieces.iter_mut().find(|p| p.0 == run) { Some(p) => p.1.extend(b.elements().iter().copied()), None => out.pieces.push((run, b)) }
        out.cells.push(Cell { at: g.at, m, adv: g.adv, up, down });
    };
    let f = [0., 0.5, 1.][t.align.min(2) as usize];
    if let Some(path) = along {
        chars.iter_mut().for_each(|c| if c.c == '\n' { c.c = ' ' });
        if let (Some((pts, closed)), false) = (flatten(path, 0.02).into_iter().next(), chars.is_empty()) {
            let a = Arc1::new(&pts, closed);
            let (g, w) = line(&chars);
            let st = ((a.len() - w) * f).max(0.);
            for (run, face, x, g) in g {
                let mid = st + x + g.adv / 2.;
                if mid > a.len() { break }
                let (p, d) = a.at_smooth(mid, attrs[run].size * 0.1);
                put(run, face, Affine::translate(p.to_vec2()) * Affine::rotate(d.angle()) * Affine::translate((-g.adv / 2., 0.)), &g);
            }
        }
        return out;
    }
    // righe come intervalli di caratteri
    let mut lines: Vec<std::ops::Range<usize>> = vec![];
    let mut s = 0;
    for i in 0..=chars.len() {
        if i < chars.len() && chars[i].c != '\n' { continue }
        let par = &chars[s..i];
        if let (Some(bw), false) = (t.box_w.filter(|w| w.is_finite()), par.is_empty()) {
            let mut adv = vec![0.; par.len()];
            for r in items(par) { for g in shape(&par[r]) { adv[par.partition_point(|c| c.at < g.at).min(par.len() - 1)] += g.adv } }
            let (mut from, mut k) = (0, 0);
            let mut w = 0.;
            while k < par.len() {
                let mut e = k;
                while e < par.len() && par[e].c != ' ' { e += 1; if e < par.len() && may_break(par[e - 1].c, par[e].c) { break } }
                let word: f64 = adv[k..e].iter().sum();
                // una parola più larga del riquadro sta da sola sulla sua riga
                if k > from && w + word > bw + 1e-6 { lines.push(s + from..s + k); from = k; w = 0. }
                if e < par.len() && par[e].c == ' ' { e += 1 }
                w += adv[k..e].iter().sum::<f64>();
                k = e;
            }
            lines.push(s + from..s + par.len());
        } else {
            lines.push(s..i);
        }
        s = i + 1;
    }
    let mut y = 0.;
    for (n, r) in lines.into_iter().enumerate() {
        let c = &chars[r.clone()];
        // la riga è alta quanto la sua lettera più grande; una riga vuota quanto il testo lì vicino
        let here = |i: usize| chars.get(i).or(chars.last()).map_or(0, |c| c.run);
        let (mut size, mut up) = (0f64, 0f64);
        let near = [Ch { at: 0, c: ' ', run: here(r.start), face: own[here(r.start).min(own.len() - 1)], up: false, level: 0 }];
        for c in if c.is_empty() { &near[..] } else { c } {
            let z = attrs[c.run].size;
            size = size.max(z);
            up = up.max(faces[own[c.run]].as_ref().map_or(0.8 * z, |f| f.ascender() as f64 * z / em(own[c.run])));
        }
        if vert {
            // colonna: la prima sta sull'origine, o dentro il suo riquadro
            let side = if t.dir == Dir::Rl { -1. } else { 1. };
            if n > 0 { y += side * size * ok(t.line_h, 1.25) } else if t.box_w.is_some() { y = side * size / 2. }
            if c.is_empty() { continue }
            let (g, w) = line(c);
            let m = Affine::translate((y, (t.box_w.unwrap_or(0.) - w) * f)) * Affine::rotate(std::f64::consts::FRAC_PI_2);
            for (run, face, x, g) in g { put(run, face, m * Affine::translate((x, 0.)), &g) }
            continue;
        }
        if n > 0 { y += size * ok(t.line_h, 1.25) } else if t.box_w.is_some() { y = up }
        if c.is_empty() { continue }
        let (g, w) = line(c);
        let x0 = (t.box_w.unwrap_or(0.) - w) * f;
        for (run, face, x, g) in g { put(run, face, Affine::translate((x0 + x, y)), &g) }
    }
    out
}
/// Aggiunge all'interfaccia i caratteri che servono a mostrare `s` (giapponese, cinese, arabo…), una volta sola e solo se servono.
pub fn show_in_ui(ctx: &egui::Context, s: &str) {
    if s.is_ascii() { return }
    static DONE: OnceLock<Mutex<(std::collections::HashSet<char>, Vec<usize>)>> = OnceLock::new();
    let mut d = DONE.get_or_init(Default::default).lock().unwrap();
    for c in s.chars().filter(|c| *c as u32 > 0x24F && !c.is_whitespace()) {
        if !d.0.insert(c) || ctx.fonts(|f| f.has_glyph(&egui::FontId::proportional(13.), c)) { continue }
        let Some((b, i)) = fallback(c, 400) else { continue };
        // fra due fotogrammi la stessa famiglia può servire per molte lettere
        if d.1.contains(&(Arc::as_ptr(&b) as usize)) { continue }
        d.1.push(Arc::as_ptr(&b) as usize);
        let mut f = egui::FontData::from_owned(b.to_vec());
        f.index = i;
        let to = [egui::FontFamily::Proportional, egui::FontFamily::Monospace].map(|family| egui::epaint::text::InsertFontFamily { family, priority: egui::epaint::text::FontPriority::Lowest });
        ctx.add_font(egui::epaint::text::FontInsert::new(&format!("riserva {}", d.1.len()), f, to.to_vec()));
    }
}
