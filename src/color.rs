//! Gestione colore: RGB, CMYK nativo, tinte piatte e profili ICC.
use crate::i18n::{tr, trf};
use crate::model::*;
use moxcms::{ColorProfile, DataColorSpace, Layout, RenderingIntent, TransformF32BitExecutor, TransformOptions};
use std::sync::{Arc, RwLock};

pub struct Icc {
    pub name: String,
    pub bytes: Arc<Vec<u8>>,
    to_rgb: Box<TransformF32BitExecutor>,
    to_cmyk: Option<Box<TransformF32BitExecutor>>,
}
static ICC: RwLock<Option<Icc>> = RwLock::new(None);

pub fn load_icc(name: &str, bytes: Vec<u8>) -> Result<(), String> {
    let p = ColorProfile::new_from_slice(&bytes).map_err(|e| trf("ui.invalid_icc_profile", &[format!("{:?}", e)]))?;
    if p.color_space != DataColorSpace::Cmyk {
        return Err(tr("ui.a_cmyk_icc_profile_is_required").into());
    }
    let srgb = ColorProfile::new_srgb();
    let o = TransformOptions { rendering_intent: RenderingIntent::RelativeColorimetric, ..Default::default() };
    // In moxcms il CMYK usa il formato a quattro canali "Rgba"
    let to_rgb = p.create_transform_f32(Layout::Rgba, &srgb, Layout::Rgb, o).map_err(|e| format!("{e:?}"))?;
    let to_cmyk = srgb.create_transform_f32(Layout::Rgb, &p, Layout::Rgba, o).ok();
    *ICC.write().unwrap() = Some(Icc { name: name.into(), bytes: Arc::new(bytes), to_rgb, to_cmyk });
    Ok(())
}
pub fn clear_icc() {
    *ICC.write().unwrap() = None;
}
pub fn icc_info() -> Option<(String, Arc<Vec<u8>>)> {
    ICC.read().unwrap().as_ref().map(|i| (i.name.clone(), i.bytes.clone()))
}

pub fn cmyk_to_rgb(c: [f32; 4]) -> [f32; 3] {
    if let Some(i) = ICC.read().unwrap().as_ref() {
        let mut o = [0f32; 3];
        if i.to_rgb.transform(&c, &mut o).is_ok() {
            return o.map(|v| v.clamp(0., 1.));
        }
    }
    // Senza profilo: miscela multilineare di primari di stampa tipici
    let [c, m, y, k] = c.map(|v| v.clamp(0., 1.));
    std::array::from_fn(|i| (pass(0, c, i) * pass(1, m, i) * pass(2, y, i) * (1. - k * BLACK)).clamp(0., 1.))
}
/// Quanto rosso, verde e blu lasciano passare ciano, magenta e giallo pieni, e quanto ne toglie il nero.
const INKS: [[f32; 3]; 3] = [[0.0, 0.62, 0.88], [0.90, 0.0, 0.49], [1.0, 0.93, 0.0]];
const BLACK: f32 = 0.92;
fn pass(ink: usize, v: f32, ch: usize) -> f32 { 1. - v * (1. - INKS[ink][ch]) }
/// Con questo nero, gli inchiostri che più si avvicinano al colore, e di quanto sbagliano.
fn inks(t: [f32; 3], k: f32) -> ([f32; 3], f32) {
    let g = 1. - k * BLACK;
    let mut v = [0f32; 3];
    for _ in 0..40 {
        let mut step = 0f32;
        for j in 0..3 {
            // gli altri due fermi, il migliore per questo si calcola direttamente
            let (mut a, mut b) = (0., 0.);
            for (i, t) in t.iter().enumerate() {
                let p = g * (0..3).filter(|o| *o != j).map(|o| pass(o, v[o], i)).product::<f32>();
                let s = p * (1. - INKS[j][i]);
                a += s * (p - t);
                b += s * s;
            }
            let x = if b > 1e-9 { (a / b).clamp(0., 1.) } else { 0. };
            step = step.max((x - v[j]).abs());
            v[j] = x;
        }
        if step < 1e-4 { break }
    }
    let off = (0..3).map(|i| (g * (0..3).map(|o| pass(o, v[o], i)).product::<f32>() - t[i]).powi(2)).sum::<f32>().sqrt();
    (v, off)
}
pub fn rgb_to_cmyk(r: [f32; 3]) -> [f32; 4] {
    if r.iter().all(|v| *v <= 0.001) {
        return [0., 0., 0., 1.]; // nero testo: solo K, evita il fuori registro
    }
    if let Some(t) = ICC.read().unwrap().as_ref().and_then(|i| i.to_cmyk.as_ref()) {
        let mut o = [0f32; 4];
        if t.transform(&r, &mut o).is_ok() {
            return o.map(|v| v.clamp(0., 1.));
        }
    }
    // l'esatto contrario di `cmyk_to_rgb`: un colore stampabile torna identico, per gli altri vale il più vicino.
    // Si usa più nero possibile: meno inchiostro, e i grigi restano neutri
    let r = r.map(|v| v.clamp(0., 1.));
    let most = ((1. - r[0].max(r[1]).max(r[2])) / BLACK).clamp(0., 1.);
    let (none, best) = inks(r, 0.);
    let (v, off) = inks(r, most);
    if off <= best + 0.002 { return [v[0], v[1], v[2], most] }
    let (mut lo, mut hi, mut out) = (0., most, [none[0], none[1], none[2], 0.]);
    for _ in 0..7 {
        let k = (lo + hi) / 2.;
        let (v, off) = inks(r, k);
        if off <= best + 0.002 { lo = k; out = [v[0], v[1], v[2], k] } else { hi = k }
    }
    out
}
#[cfg(test)]
mod press {
    use super::*;
    #[test]
    fn printable_colors_come_back() {
        // ogni colore stampabile sopravvive ad andata e ritorno, anche più volte
        let (mut n, mut worst) = (0, 0f32);
        for i in 0..7usize.pow(4) {
            let c: [f32; 4] = std::array::from_fn(|j| (i / 7usize.pow(j as u32) % 7) as f32 / 6.);
            let a = cmyk_to_rgb(c);
            if a.iter().all(|v| *v <= 0.001) { continue }
            let b = cmyk_to_rgb(rgb_to_cmyk(a));
            worst = worst.max((0..3).map(|i| (a[i] - b[i]).abs()).fold(0., f32::max));
            n += 1;
        }
        assert!(n > 2000 && worst < 0.01, "{worst}");
        // i grigi restano senza colore
        for v in 1..10 { let c = rgb_to_cmyk([v as f32 / 10.; 3]); assert!(c[..3].iter().all(|v| *v < 0.01), "{c:?}") }
        assert_eq!(rgb_to_cmyk([1.; 3]), [0.; 4]);
        // un azzurro troppo acceso diventa ciano pieno, non blu
        let c = rgb_to_cmyk([0., 0.733, 1.]);
        assert!(c[0] > 0.9 && c[1] < 0.02 && c[3] < 0.02, "{c:?}");
    }
}
pub fn to_rgba(c: &Color) -> [f32; 4] {
    let r = match &c.space {
        Space::Rgb(r) => *r,
        Space::Cmyk(k) => cmyk_to_rgb(*k),
        Space::Spot(_, k, t) => cmyk_to_rgb(k.map(|v| v * t)),
    };
    [r[0], r[1], r[2], c.a]
}
pub fn to_cmyk(c: &Color) -> [f32; 4] {
    match &c.space {
        Space::Rgb(r) => rgb_to_cmyk(*r),
        Space::Cmyk(k) => *k,
        Space::Spot(_, k, t) => k.map(|v| v * t),
    }
}
/// Converte in CMYK un colore RGB; CMYK e tinte piatte restano invariati.
pub fn make_cmyk(c: &mut Color) {
    if let Space::Rgb(_) = c.space {
        c.space = Space::Cmyk(to_cmyk(c));
    }
}
static CMYK_DOC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Modalità colore del documento in primo piano.
pub fn set_doc_mode(cmyk: bool) {
    CMYK_DOC.store(cmyk, std::sync::atomic::Ordering::Relaxed);
}
/// Colore appena scelto, nello spazio del documento.
pub fn native(mut c: Color) -> Color {
    if CMYK_DOC.load(std::sync::atomic::Ordering::Relaxed) {
        make_cmyk(&mut c);
    }
    c
}
/// Simulazione di stampa / separazioni a schermo.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Proof {
    #[default]
    Off,
    Cmyk,
    /// 0..3 = C M Y K
    Plate(usize),
    SpotPlate(String),
}
pub fn proofed(c: &Color, p: &Proof) -> [f32; 4] {
    match p {
        Proof::Off => to_rgba(c),
        Proof::Cmyk => {
            let r = cmyk_to_rgb(to_cmyk(c));
            [r[0], r[1], r[2], c.a]
        }
        Proof::Plate(i) => {
            let v = if matches!(c.space, Space::Spot(..)) { 0. } else { to_cmyk(c)[*i] };
            [1. - v, 1. - v, 1. - v, c.a]
        }
        Proof::SpotPlate(n) => {
            let v = match &c.space {
                Space::Spot(m, _, t) if m == n => *t,
                _ => 0.,
            };
            [1. - v, 1. - v, 1. - v, c.a]
        }
    }
}
pub fn hex(c: &Color) -> String {
    let r = to_rgba(c);
    format!("#{:02x}{:02x}{:02x}", b8(r[0]), b8(r[1]), b8(r[2]))
}
pub fn b8(v: f32) -> u8 {
    (v.clamp(0., 1.) * 255.).round() as u8
}
/// Le funzioni di colore di CSS 4: `color(display-p3 …)`, `lab`, `lch`, `oklab`, `oklch`, `hwb`. Ciò che sta fuori da sRGB si taglia.
fn modern(f: &str, arg: &str) -> Option<Color> {
    let mut w: Vec<&str> = arg.trim().strip_suffix(')')?.split([' ', '/', '\t', '\n']).filter(|s| !s.is_empty()).collect();
    let space = if f == "color" { if w.is_empty() { return None } w.remove(0) } else { "" };
    if !matches!(w.len(), 3 | 4) { return None }
    // il 100% vale `full`
    let g = |i: usize, full: f64| -> Option<f64> {
        let t = w[i];
        let v = if t == "none" { 0. } else if let Some(p) = t.strip_suffix('%') { p.parse::<f64>().ok()? / 100. * full } else { t.trim_end_matches("deg").parse().ok()? };
        v.is_finite().then_some(v)
    };
    let mul = |m: [[f64; 3]; 3], v: [f64; 3]| -> [f64; 3] { std::array::from_fn(|i| (0..3).map(|j| m[i][j] * v[j]).sum()) };
    let curve = |v: f64| if v.abs() <= 0.04045 { v / 12.92 } else { ((v.abs() + 0.055) / 1.055).powf(2.4).copysign(v) };
    let gamma = |v: f64| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1. / 2.4) - 0.055 };
    // da XYZ (bianco D65) a sRGB lineare
    let xyz = |v: [f64; 3]| mul([[3.2409699419, -1.5373831776, -0.4986107603], [-0.9692436363, 1.8759675015, 0.0415550574], [0.0556300797, -0.2039769589, 1.0569715142]], v);
    let polar = |l: f64, c: f64, h: f64| { let (s, k) = h.to_radians().sin_cos(); [l, c * k, c * s] };
    let lin = match f {
        "color" => {
            let v = [g(0, 1.)?, g(1, 1.)?, g(2, 1.)?];
            match space {
                "srgb" => v.map(curve),
                "srgb-linear" => v,
                "display-p3" => mul([[1.2249401763, -0.2249401763, 0.], [-0.0420569547, 1.0420569547, 0.], [-0.0196375546, -0.0786360456, 1.0982736001]], v.map(curve)),
                "xyz" | "xyz-d65" => xyz(v),
                _ => return None,
            }
        }
        "hwb" => {
            let (h, w, b) = (g(0, 360.)?.rem_euclid(360.) / 60., g(1, 1.)?.clamp(0., 1.), g(2, 1.)?.clamp(0., 1.));
            let k = |n: f64| ((h + n).rem_euclid(6.) - 3.).abs().clamp(1., 2.) - 1.;
            let sum = (w + b).max(1.);
            [k(0.), k(4.), k(2.)].map(|v| curve(v * (1. - (w + b) / sum) + w / sum))
        }
        "lab" | "lch" => {
            let [l, a, b] = if f == "lab" { [g(0, 100.)?, g(1, 125.)?, g(2, 125.)?] } else { polar(g(0, 100.)?, g(1, 150.)?, g(2, 360.)?) };
            let y = (l + 16.) / 116.;
            let inv = |t: f64| if t > 6. / 29. { t * t * t } else { (t - 4. / 29.) * 108. / 841. };
            let d50 = [0.9642956764 * inv(y + a / 500.), inv(y), 0.8251046025 * inv(y - b / 200.)];
            xyz(mul([[0.9554734215, -0.0230984549, 0.0632592432], [-0.0283697093, 1.0099953980, 0.0210414002], [0.0123140148, -0.0205076493, 1.3303659009]], d50))
        }
        _ => {
            let v = if f == "oklab" { [g(0, 1.)?, g(1, 0.4)?, g(2, 0.4)?] } else { polar(g(0, 1.)?, g(1, 0.4)?, g(2, 360.)?) };
            let lms = mul([[1., 0.3963377774, 0.2158037573], [1., -0.1055613458, -0.0638541728], [1., -0.0894841775, -1.2914855480]], v).map(|v| v * v * v);
            mul([[4.0767416621, -3.3077115913, 0.2309699292], [-1.2684380046, 2.6097574011, -0.3413193965], [-0.0041960863, -0.7034186147, 1.7076147010]], lms)
        }
    };
    let [r, gr, b] = lin.map(|v| gamma(v.clamp(0., 1.)).clamp(0., 1.) as f32);
    let mut c = Color::rgb(r, gr, b);
    if w.len() == 4 { c.a = g(3, 1.)?.clamp(0., 1.) as f32 }
    Some(c)
}
pub fn parse_css(s: &str) -> Option<Color> {
    let s = s.trim().to_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        if !h.is_ascii() {
            return None;
        }
        let v = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
        return match h.len() {
            3 | 4 => {
                let mut c = Color::rgb8(v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17);
                if h.len() == 4 { c.a = v(3, 1)? as f32 / 15. }
                Some(c)
            }
            6 | 8 => {
                let mut c = Color::rgb8(v(0, 2)?, v(2, 2)?, v(4, 2)?);
                if h.len() == 8 { c.a = v(6, 2)? as f32 / 255. }
                Some(c)
            }
            _ => None,
        };
    }
    if let Some(a) = s.strip_prefix("hsl").and_then(|s| s.split_once('(')) {
        let v: Vec<&str> = a.1.trim_end_matches(')').split([',', ' ', '/']).filter(|s| !s.is_empty()).collect();
        let g = |i: usize| -> Option<f32> { let t = v.get(i)?; match t.strip_suffix('%') { Some(p) => p.parse::<f32>().ok().map(|v| v / 100.), None => t.trim_end_matches("deg").parse::<f32>().ok() } };
        let (h, sat, l) = (g(0)?.rem_euclid(360.) / 60., g(1)?.clamp(0., 1.), g(2)?.clamp(0., 1.));
        let q = (1. - (2. * l - 1.).abs()) * sat;
        let x = q * (1. - (h % 2. - 1.).abs());
        let (r, gr, b) = match h as u8 { 0 => (q, x, 0.), 1 => (x, q, 0.), 2 => (0., q, x), 3 => (0., x, q), 4 => (x, 0., q), _ => (q, 0., x) };
        let m = l - q / 2.;
        let mut c = Color::rgb(r + m, gr + m, b + m);
        c.a = if v.len() > 3 { g(3)?.clamp(0., 1.) } else { 1. };
        return Some(c);
    }
    if let Some((f, a)) = s.split_once('(').filter(|a| matches!(a.0, "color" | "lab" | "lch" | "oklab" | "oklch" | "hwb")) { return modern(f, a) }
    if let Some(a) = s.strip_prefix("rgb").and_then(|s| s.split_once('(')) {
        let n: Vec<f32> = a.1.trim_end_matches(')')
            .split([',', ' ', '/']).filter(|s| !s.is_empty()).enumerate()
            .filter_map(|(i, s)| match s.strip_suffix('%') {
                Some(p) => p.parse::<f32>().ok().map(|v| v / 100.),
                None => s.parse::<f32>().ok().map(|v| if i < 3 { v / 255. } else { v }),
            })
            .collect();
        if n.len() >= 3 {
            let mut c = Color::rgb(n[0], n[1], n[2]);
            c.a = n.get(3).copied().unwrap_or(1.);
            return Some(c);
        }
        return None;
    }
    const N: &[(&str, u32)] = &[
        ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4), ("azure", 0xf0ffff),
        ("beige", 0xf5f5dc), ("bisque", 0xffe4c4), ("black", 0x000000), ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff),
        ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a), ("burlywood", 0xdeb887), ("cadetblue", 0x5f9ea0), ("chartreuse", 0x7fff00),
        ("chocolate", 0xd2691e), ("coral", 0xff7f50), ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("crimson", 0xdc143c),
        ("cyan", 0x00ffff), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b), ("darkgoldenrod", 0xb8860b), ("darkgray", 0xa9a9a9),
        ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b), ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f),
        ("darkorange", 0xff8c00), ("darkorchid", 0x9932cc), ("darkred", 0x8b0000), ("darksalmon", 0xe9967a), ("darkseagreen", 0x8fbc8f),
        ("darkslateblue", 0x483d8b), ("darkslategray", 0x2f4f4f), ("darkslategrey", 0x2f4f4f), ("darkturquoise", 0x00ced1), ("darkviolet", 0x9400d3),
        ("deeppink", 0xff1493), ("deepskyblue", 0x00bfff), ("dimgray", 0x696969), ("dimgrey", 0x696969), ("dodgerblue", 0x1e90ff),
        ("firebrick", 0xb22222), ("floralwhite", 0xfffaf0), ("forestgreen", 0x228b22), ("fuchsia", 0xff00ff), ("gainsboro", 0xdcdcdc),
        ("ghostwhite", 0xf8f8ff), ("gold", 0xffd700), ("goldenrod", 0xdaa520), ("gray", 0x808080), ("green", 0x008000),
        ("greenyellow", 0xadff2f), ("grey", 0x808080), ("honeydew", 0xf0fff0), ("hotpink", 0xff69b4), ("indianred", 0xcd5c5c),
        ("indigo", 0x4b0082), ("ivory", 0xfffff0), ("khaki", 0xf0e68c), ("lavender", 0xe6e6fa), ("lavenderblush", 0xfff0f5),
        ("lawngreen", 0x7cfc00), ("lemonchiffon", 0xfffacd), ("lightblue", 0xadd8e6), ("lightcoral", 0xf08080), ("lightcyan", 0xe0ffff),
        ("lightgoldenrodyellow", 0xfafad2), ("lightgray", 0xd3d3d3), ("lightgreen", 0x90ee90), ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1),
        ("lightsalmon", 0xffa07a), ("lightseagreen", 0x20b2aa), ("lightskyblue", 0x87cefa), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
        ("lightsteelblue", 0xb0c4de), ("lightyellow", 0xffffe0), ("lime", 0x00ff00), ("limegreen", 0x32cd32), ("linen", 0xfaf0e6),
        ("magenta", 0xff00ff), ("maroon", 0x800000), ("mediumaquamarine", 0x66cdaa), ("mediumblue", 0x0000cd), ("mediumorchid", 0xba55d3),
        ("mediumpurple", 0x9370db), ("mediumseagreen", 0x3cb371), ("mediumslateblue", 0x7b68ee), ("mediumspringgreen", 0x00fa9a), ("mediumturquoise", 0x48d1cc),
        ("mediumvioletred", 0xc71585), ("midnightblue", 0x191970), ("mintcream", 0xf5fffa), ("mistyrose", 0xffe4e1), ("moccasin", 0xffe4b5),
        ("navajowhite", 0xffdead), ("navy", 0x000080), ("oldlace", 0xfdf5e6), ("olive", 0x808000), ("olivedrab", 0x6b8e23),
        ("orange", 0xffa500), ("orangered", 0xff4500), ("orchid", 0xda70d6), ("palegoldenrod", 0xeee8aa), ("palegreen", 0x98fb98),
        ("paleturquoise", 0xafeeee), ("palevioletred", 0xdb7093), ("papayawhip", 0xffefd5), ("peachpuff", 0xffdab9), ("peru", 0xcd853f),
        ("pink", 0xffc0cb), ("plum", 0xdda0dd), ("powderblue", 0xb0e0e6), ("purple", 0x800080), ("rebeccapurple", 0x663399),
        ("red", 0xff0000), ("rosybrown", 0xbc8f8f), ("royalblue", 0x4169e1), ("saddlebrown", 0x8b4513), ("salmon", 0xfa8072),
        ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57), ("seashell", 0xfff5ee), ("sienna", 0xa0522d), ("silver", 0xc0c0c0),
        ("skyblue", 0x87ceeb), ("slateblue", 0x6a5acd), ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xfffafa),
        ("springgreen", 0x00ff7f), ("steelblue", 0x4682b4), ("tan", 0xd2b48c), ("teal", 0x008080), ("thistle", 0xd8bfd8),
        ("tomato", 0xff6347), ("turquoise", 0x40e0d0), ("violet", 0xee82ee), ("wheat", 0xf5deb3), ("white", 0xffffff),
        ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00), ("yellowgreen", 0x9acd32),
    ];
    if s == "transparent" {
        let mut c = Color::black();
        c.a = 0.;
        return Some(c);
    }
    N.iter().find(|n| n.0 == s).map(|n| Color::rgb8((n.1 >> 16) as u8, (n.1 >> 8) as u8, n.1 as u8))
}
pub fn default_swatches() -> Vec<Color> {
    let mut v: Vec<Color> = [
        0x000000u32, 0x444444, 0x888888, 0xcccccc, 0xffffff, 0xe63946, 0xf3722c, 0xf9c74f, 0x90be6d, 0x43aa8b,
        0x277da1, 0x3a56d4, 0x7b2cbf, 0xe5989b, 0x8d6e63,
    ]
    .iter()
    .map(|n| Color::rgb8((n >> 16) as u8, (n >> 8) as u8, *n as u8))
    .collect();
    v.extend([Color::cmyk(1., 0., 0., 0.), Color::cmyk(0., 1., 0., 0.), Color::cmyk(0., 0., 1., 0.), Color::cmyk(0., 0., 0., 1.)]);
    v.push(Color { space: Space::Spot(tr("ui.orange_spot").into(), [0., 0.6, 1., 0.], 1.), a: 1. });
    v.push(Color { space: Space::Spot(tr("ui.blue_spot").into(), [1., 0.7, 0., 0.05], 1.), a: 1. });
    v
}
