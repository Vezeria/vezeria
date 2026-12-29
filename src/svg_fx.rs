//! Filtri SVG tradotti in ciò che Vezeria sa modificare: sfocature, ombre, ombre interne e correzioni di colore.
//! Ogni passo del filtro produce una pila di sagome dell'oggetto; alla fine la pila diventa oggetti veri.
use crate::color;
use crate::model::*;
use roxmltree::Node as X;
use std::collections::HashMap;
use std::rc::Rc;

type Tint = Rc<dyn Fn([f64; 3]) -> [f64; 3]>;
#[derive(Clone, Copy, PartialEq)]
pub enum What {
    Shape,
    /// tutto ciò che sta fuori dalla sagoma: ombra interna, se tagliata dall'oggetto
    Hole,
    Flood,
}
#[derive(Clone)]
pub struct Lay {
    pub what: What,
    pub blur: f64,
    pub d: (f64, f64),
    /// tinta unita al posto dei colori dell'oggetto
    pub flat: Option<[f64; 3]>,
    pub map: Vec<Tint>,
    pub alpha: f64,
    pub spread: f64,
}
impl Lay {
    fn new(what: What, flat: Option<[f64; 3]>, alpha: f64) -> Lay { Lay { what, blur: 0., d: (0., 0.), flat, map: vec![], alpha, spread: 0. } }
    fn dye(&mut self, f: Tint) { match &mut self.flat { Some(c) => *c = f(*c), None => self.map.push(f) } }
    pub fn paint(&self, c: &Color) -> Color {
        let v = color::to_rgba(c);
        let q = self.flat.unwrap_or_else(|| self.map.iter().fold([0, 1, 2].map(|i| v[i] as f64), |c, f| f(c)));
        if self.flat.is_none() && self.map.is_empty() { return c.clone() }
        Color { a: v[3], ..Color::rgb(q[0] as f32, q[1] as f32, q[2] as f32) }
    }
}
fn lin(v: f64) -> f64 { if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } }
fn gam(v: f64) -> f64 { if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1. / 2.4) - 0.055 } }
fn space(linear: bool, f: impl Fn([f64; 3]) -> [f64; 3] + 'static) -> Tint {
    Rc::new(move |c| { let c = f(if linear { c.map(lin) } else { c }).map(|v| v.clamp(0., 1.)); if linear { c.map(gam) } else { c } })
}
/// Colori di una matrice 4×5; l'opacità conta solo se dipende da sé stessa.
fn matrix(v: &mut [Lay], m: [f64; 20], linear: bool) -> bool {
    if m[15..18].iter().any(|v| v.abs() > 1e-6) || (m[18].abs() < 1e-6 && m[19].abs() < 1e-6) { return false }
    let f = space(linear, move |c| [0, 1, 2].map(|r| m[r * 5] * c[0] + m[r * 5 + 1] * c[1] + m[r * 5 + 2] * c[2] + m[r * 5 + 3] + m[r * 5 + 4]));
    let same = (0..15).all(|i| (m[i] - if i % 6 == 0 { 1. } else { 0. }).abs() < 1e-6);
    let one = (0..3).all(|r| (0..3).all(|k| m[r * 5 + k].abs() < 1e-6));
    for l in v {
        if one { (l.flat, l.map) = (Some(f([0.; 3])), vec![]) } else if !same { l.dye(f.clone()) }
        slope(l, m[18] + m[19]);
    }
    true
}
fn slope(l: &mut Lay, k: f64) {
    // più di 1 su una sagoma sfumata la fa crescere; su una netta non cambia nulla
    if k <= 1. || l.alpha * k <= 1. { l.alpha *= k.max(0.) } else if l.blur > 0. { l.spread = (1. - 1. / (l.alpha * k)).clamp(0., 0.95); l.alpha = 1. }
}
fn saturate(s: f64) -> [f64; 20] {
    let w = [0.213, 0.715, 0.072];
    grid(|r, k| w[k] * (1. - s) + if r == k { s } else { 0. })
}
fn turn(a: f64) -> [f64; 20] {
    let (s, c) = a.to_radians().sin_cos();
    let w = [0.213, 0.715, 0.072];
    let q = [[-0.213, -0.715, 0.928], [0.143, 0.140, -0.283], [-0.787, 0.715, 0.072]];
    grid(|r, k| w[k] + c * (if r == k { 1. } else { 0. } - w[k]) + s * q[r][k])
}
fn grid(f: impl Fn(usize, usize) -> f64) -> [f64; 20] {
    let mut m = [0.; 20];
    (0..3).for_each(|r| (0..3).for_each(|k| m[r * 5 + k] = f(r, k)));
    m[18] = 1.;
    m
}
fn blur(v: &mut [Lay], s: f64) { v.iter_mut().for_each(|l| l.blur = l.blur.hypot(s)) }
fn cast(v: &[Lay], d: (f64, f64), s: f64, c: &Color) -> Vec<Lay> {
    let q = color::to_rgba(c);
    let mut o: Vec<Lay> = v.iter().filter(|l| l.what == What::Shape).cloned().map(|mut l| {
        (l.flat, l.map) = (Some([0, 1, 2].map(|i| q[i] as f64)), vec![]);
        l.alpha *= q[3] as f64;
        l.d = (l.d.0 + d.0, l.d.1 + d.1);
        l
    }).collect();
    blur(&mut o, s);
    o.extend(v.iter().cloned());
    o
}
/// A visto solo dove c'è (o, con `out`, dove non c'è) B.
fn within(a: &[Lay], b: &[Lay], out: bool) -> Vec<Lay> {
    let flood = |v: &[Lay]| matches!(v, [l] if l.what == What::Flood).then(|| v[0].clone());
    match (flood(a), flood(b), out) {
        (Some(f), _, _) => b.iter().filter(|l| l.what == What::Shape || !out).take(if out { 1 } else { usize::MAX }).cloned().map(|mut l| {
            if out { l.what = What::Hole }
            (l.flat, l.map) = (f.flat, vec![]);
            l.alpha = if out { f.alpha } else { l.alpha * f.alpha };
            l
        }).collect(),
        (None, Some(f), false) => a.iter().cloned().map(|mut l| { l.alpha *= f.alpha; l }).collect(),
        (None, Some(_), true) => vec![],
        // oggetto meno la sua copia spostata e sfocata: resta un bordo interno
        (None, None, true) if a.len() == 1 && b.len() == 1 && (b[0].blur > a[0].blur || b[0].d != a[0].d) && a[0].blur == 0. && a[0].d == (0., 0.) => vec![Lay { what: What::Hole, flat: Some(a[0].flat.unwrap_or([0.; 3])), alpha: a[0].alpha, ..b[0].clone() }],
        _ => a.to_vec(),
    }
}
pub struct Ask<'f> {
    pub num: &'f dyn Fn(&str) -> Vec<f64>,
    /// unità dei numeri: 1 oppure i lati del riquadro dell'oggetto
    pub unit: (f64, f64),
    pub color: &'f dyn Fn(X, &str) -> Option<Color>,
    pub miss: Vec<String>,
}
pub fn run(f: X, start: Vec<Lay>, q: &mut Ask) -> Vec<Lay> {
    let mut named: HashMap<String, Vec<Lay>> = HashMap::new();
    let mut last = start.clone();
    let prop = |e: X, k: &str| -> Option<String> {
        e.attribute("style").and_then(|s| s.split(';').rev().find_map(|d| d.split_once(':').filter(|(n, _)| n.trim() == k).map(|(_, v)| v.trim().to_string()))).or_else(|| e.attribute(k).map(str::to_string))
    };
    for e in f.children().filter(|e| e.is_element()) {
        let get = |k: &str| -> Vec<Lay> {
            match e.attribute(k).map(str::trim) {
                None | Some("") => last.clone(),
                Some("SourceGraphic") => start.clone(),
                Some("SourceAlpha") => start.iter().cloned().map(|mut l| { (l.flat, l.map) = (Some([0.; 3]), vec![]); l }).collect(),
                Some("BackgroundImage" | "BackgroundAlpha" | "FillPaint" | "StrokePaint") => vec![],
                Some(n) => named.get(n).cloned().unwrap_or_else(|| last.clone()),
            }
        };
        let nums = |k: &str| e.attribute(k).map(|v| (q.num)(v)).unwrap_or_default();
        let n = |k: &str, d: f64| nums(k).first().copied().unwrap_or(d);
        let sigma = |d: f64| { let v = nums("stdDeviation"); let a = v.first().copied().unwrap_or(d); let b = v.get(1).copied().unwrap_or(a); (a.max(0.) * q.unit.0 + b.max(0.) * q.unit.1) / 2. };
        let linear = prop(e, "color-interpolation-filters").or_else(|| prop(f, "color-interpolation-filters")).is_none_or(|v| v != "sRGB");
        let flood = || {
            let mut c = (q.color)(e, "flood-color").unwrap_or(Color::black());
            c.a *= prop(e, "flood-opacity").and_then(|v| (q.num)(&v).first().map(|k| if v.trim().ends_with('%') { k / 100. } else { *k })).unwrap_or(1.).clamp(0., 1.) as f32;
            c
        };
        let tag = e.tag_name().name();
        let mut a = get("in");
        let mut ok = true;
        match tag {
            "feGaussianBlur" => blur(&mut a, sigma(0.)),
            "feOffset" => { let d = (n("dx", 0.) * q.unit.0, n("dy", 0.) * q.unit.1); a.iter_mut().for_each(|l| l.d = (l.d.0 + d.0, l.d.1 + d.1)) }
            "feFlood" => { let c = flood(); let v = color::to_rgba(&c); a = vec![Lay::new(What::Flood, Some([0, 1, 2].map(|i| v[i] as f64)), v[3] as f64)] }
            "feDropShadow" => a = cast(&a, (n("dx", 2.) * q.unit.0, n("dy", 2.) * q.unit.1), sigma(2.), &flood()),
            "feMerge" => a = e.children().filter(|k| k.tag_name().name() == "feMergeNode").flat_map(|k| match k.attribute("in").map(str::trim) {
                Some("SourceGraphic") => start.clone(),
                Some("SourceAlpha") => start.iter().cloned().map(|mut l| { (l.flat, l.map) = (Some([0.; 3]), vec![]); l }).collect(),
                Some(n) if named.contains_key(n) => named[n].clone(),
                _ => last.clone(),
            }).collect(),
            "feBlend" => { let mut b = get("in2"); b.append(&mut a); a = b; ok = matches!(e.attribute("mode"), None | Some("normal")) }
            "feComposite" => {
                let b = get("in2");
                match e.attribute("operator").unwrap_or("over") {
                    "in" => a = within(&a, &b, false),
                    "out" => a = within(&a, &b, true),
                    "atop" => { let v = within(&a, &b, false); a = b; a.extend(v) }
                    "arithmetic" => {
                        let k = ["k1", "k2", "k3", "k4"].map(|k| n(k, 0.));
                        if k[1] < 0. && k[2] > 0. { a = within(&b, &a, true) }
                        else if k[1] > 0. && k[2] < 0. { a = within(&a, &b, true) }
                        else if k[1] == 0. && k[2] == 0. && k[0] > 0. { a = within(&a, &b, false); a.iter_mut().for_each(|l| slope(l, k[0])) }
                        else {
                            let mut v = b;
                            v.iter_mut().for_each(|l| slope(l, k[2]));
                            a.iter_mut().for_each(|l| slope(l, k[1]));
                            v.append(&mut a);
                            a = v;
                            a.retain(|l| l.alpha > 1e-4);
                            ok = k[0] == 0. && k[3] == 0.;
                        }
                    }
                    "xor" => { let mut b = b; b.append(&mut a); a = b; ok = false }
                    _ => { let mut b = b; b.append(&mut a); a = b }
                }
            }
            "feColorMatrix" => {
                let v = nums("values");
                let one = v.first().copied();
                ok = match e.attribute("type").unwrap_or("matrix") {
                    "saturate" => matrix(&mut a, saturate(one.unwrap_or(1.)), linear),
                    "hueRotate" => matrix(&mut a, turn(one.unwrap_or(0.)), linear),
                    "matrix" if v.is_empty() => true,
                    "matrix" => v.try_into().is_ok_and(|m| matrix(&mut a, m, linear)),
                    _ => false,
                };
            }
            "feComponentTransfer" => {
                let curve = |c: &str| -> Option<Rc<dyn Fn(f64) -> f64>> {
                    let f = e.children().rfind(|k| k.tag_name().name() == c)?;
                    let n = |k: &str, d: f64| f.attribute(k).and_then(|v| (q.num)(v).first().copied()).unwrap_or(d);
                    let t = f.attribute("tableValues").map(|v| (q.num)(v)).unwrap_or_default();
                    Some(match f.attribute("type")? {
                        "linear" => { let (s, i) = (n("slope", 1.), n("intercept", 0.)); Rc::new(move |v| s * v + i) }
                        "gamma" => { let (a, e, o) = (n("amplitude", 1.), n("exponent", 1.), n("offset", 0.)); Rc::new(move |v| a * v.powf(e) + o) }
                        "table" if t.len() > 1 => Rc::new(move |v| { let x = v.clamp(0., 1.) * (t.len() - 1) as f64; let i = (x as usize).min(t.len() - 2); t[i] + (x - i as f64) * (t[i + 1] - t[i]) }),
                        "discrete" if !t.is_empty() => Rc::new(move |v| t[((v * t.len() as f64) as usize).min(t.len() - 1)]),
                        _ => return None,
                    })
                };
                let c = ["feFuncR", "feFuncG", "feFuncB"].map(curve);
                if c.iter().any(|c| c.is_some()) {
                    let f = space(linear, move |v| [0, 1, 2].map(|i| c[i].as_ref().map_or(v[i], |f| f(v[i]))));
                    a.iter_mut().for_each(|l| l.dye(f.clone()));
                }
                if let Some(f) = curve("feFuncA") { let k = f(1.); let hard = f(0.) == 0.; a.iter_mut().for_each(|l| slope(l, k)); ok = hard }
            }
            "feMorphology" | "feConvolveMatrix" | "feDisplacementMap" | "feTile" => ok = false,
            _ => { ok = false; a = vec![] }
        }
        if !ok { q.miss.push(tag.into()) }
        // sfondi trasparenti: servono solo ad altri programmi
        if tag != "feFlood" { a.retain(|l| l.what != What::Flood || l.alpha > 0.) }
        a.truncate(64);
        if let Some(r) = e.attribute("result") { named.insert(r.into(), a.clone()); }
        last = a;
    }
    last
}
pub fn source() -> Vec<Lay> { vec![Lay::new(What::Shape, None, 1.)] }
/// Le funzioni CSS: `blur()`, `drop-shadow()`, `grayscale()`…
pub fn css(name: &str, arg: &str, mut v: Vec<Lay>, unit: &dyn Fn(&str) -> Option<f64>, color: &dyn Fn(&str) -> Option<Color>) -> Option<Vec<Lay>> {
    let k = || if arg.is_empty() { Some(1.) } else { let p = arg.strip_suffix('%'); p.unwrap_or(arg).trim().parse::<f64>().ok().filter(|v| *v >= 0.).map(|v| if p.is_some() { v / 100. } else { v }) };
    let m = match name {
        "blur" => { let s = if arg.is_empty() { 0. } else { unit(arg).filter(|v| *v >= 0.)? }; blur(&mut v, s); return Some(v) }
        "drop-shadow" => {
            let (mut n, mut c) = (vec![], Color::black());
            // il colore può contenere spazi: si toglie per primo
            let mut deep = 0;
            for w in arg.split(|ch: char| { if ch == '(' { deep += 1 } if ch == ')' { deep -= 1 } ch.is_whitespace() && deep == 0 }).filter(|w| !w.is_empty()) {
                match unit(w) { Some(x) => n.push(x), None => c = color(w)? }
            }
            if !(2..4).contains(&n.len()) { return None }
            return Some(cast(&v, (n[0], n[1]), n.get(2).copied().unwrap_or(0.), &c));
        }
        "opacity" => { let k = k()?.min(1.); v.iter_mut().for_each(|l| l.alpha *= k); return Some(v) }
        "grayscale" => saturate(1. - k()?.min(1.)),
        "saturate" => saturate(k()?),
        "sepia" => { let k = k()?.min(1.); let s = [[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]]; grid(|r, c| s[r][c] * k + if r == c { 1. - k } else { 0. }) }
        "brightness" => { let k = k()?; grid(|r, c| if r == c { k } else { 0. }) }
        "contrast" | "invert" => {
            let k = if name == "invert" { 1. - 2. * k()?.min(1.) } else { k()? };
            let mut m = grid(|r, c| if r == c { k } else { 0. });
            [4, 9, 14].into_iter().for_each(|i| m[i] = 0.5 - 0.5 * k);
            m
        }
        "hue-rotate" => {
            let a = if arg.is_empty() { "0" } else { arg };
            let f = [("deg", 1.), ("grad", 0.9), ("rad", 180. / std::f64::consts::PI), ("turn", 360.)].iter().find_map(|(u, k)| a.strip_suffix(u).and_then(|v| v.trim().parse::<f64>().ok()).map(|v| v * k)).or_else(|| a.parse().ok().filter(|v| *v == 0.))?;
            turn(f)
        }
        _ => return None,
    };
    matrix(&mut v, m, false);
    Some(v)
}
