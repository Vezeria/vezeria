//! Foglio di calcolo integrato: formule e collegamenti alle proprietà degli oggetti.
use crate::i18n::tr;
use crate::model::*;
use kurbo::Affine;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Prop {
    X, Y, W, H, Rotation, Opacity, StrokeW, Fill, TextStr, FontSize,
}
impl Prop {
    pub const ALL: [(Prop, &'static str); 10] = [
        (Prop::X, "prop.x_position"), (Prop::Y, "prop.y_position"), (Prop::W, "prop.width"), (Prop::H, "prop.height"),
        (Prop::Rotation, "prop.rotation"), (Prop::Opacity, "prop.opacity"), (Prop::StrokeW, "prop.stroke_width"),
        (Prop::Fill, "prop.fill_color"), (Prop::TextStr, "prop.text"), (Prop::FontSize, "prop.font_size"),
    ];
    pub fn name(self) -> &'static str {
        tr(Self::ALL[self as usize].1)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bind {
    pub node: Id,
    pub prop: Prop,
    pub expr: String,
}
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Sheet {
    pub cells: BTreeMap<String, String>,
    pub binds: Vec<Bind>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Num(f64),
    Str(String),
    Err(String),
}
impl Val {
    pub fn show(&self) -> String {
        match self {
            Val::Num(n) => {
                let s = format!("{n:.4}");
                if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
            }
            Val::Str(s) => s.clone(),
            Val::Err(e) => format!("#{}", tr(&format!("sheet.err.{e}"))),
        }
    }
    fn num(&self) -> Result<f64, String> {
        match self {
            Val::Num(n) => Ok(*n),
            Val::Str(s) if s.is_empty() => Ok(0.),
            Val::Str(_) => Err("VALORE".into()),
            Val::Err(e) => Err(e.clone()),
        }
    }
}
pub fn cell_name(c: usize, r: usize) -> String {
    format!("{}{}", (b'A' + c as u8) as char, r + 1)
}
type Cache = HashMap<String, Val>;

impl Sheet {
    pub fn get(&self, name: &str, cache: &mut Cache, depth: u32) -> Val {
        if let Some(v) = cache.get(name) {
            return v.clone();
        }
        if depth > 60 {
            return Val::Err("CICLO".into());
        }
        let raw = self.cells.get(name).map(|s| s.trim()).unwrap_or("");
        let v = if let Some(f) = raw.strip_prefix('=') {
            cache.insert(name.into(), Val::Err("CICLO".into()));
            self.eval(f, cache, depth + 1)
        } else {
            match raw.replace(',', ".").parse::<f64>() {
                // "nan" e "inf" scritti in una cella sono parole, non numeri
                Ok(n) if n.is_finite() => Val::Num(n),
                _ => Val::Str(raw.into()),
            }
        };
        cache.insert(name.into(), v.clone());
        v
    }
    pub fn eval(&self, f: &str, cache: &mut Cache, depth: u32) -> Val {
        let mut p = Parser { s: f.chars().collect(), i: 0, sh: self, cache, depth, nest: 0 };
        let r = p.cmp();
        p.ws();
        match r {
            Ok(v) if p.i == p.s.len() => v,
            Ok(_) => Val::Err("SINTASSI".into()),
            Err(e) => Val::Err(e),
        }
    }
}
struct Parser<'a> {
    s: Vec<char>,
    i: usize,
    sh: &'a Sheet,
    cache: &'a mut Cache,
    depth: u32,
    nest: u32,
}
type R = Result<Val, String>;
impl Parser<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
    }
    fn eat(&mut self, t: &str) -> bool {
        self.ws();
        let t: Vec<char> = t.chars().collect();
        if self.s[self.i.min(self.s.len())..].starts_with(&t) {
            self.i += t.len();
            true
        } else {
            false
        }
    }
    fn cmp(&mut self) -> R {
        self.nest += 1;
        if self.nest > 100 {
            return Err("SINTASSI".into());
        }
        let a = self.cat()?;
        let mut out = a.clone();
        for op in ["<=", ">=", "<>", "<", ">", "="] {
            if self.eat(op) {
                let b = self.cat()?;
                let o = match (&a, &b) {
                    (Val::Str(x), Val::Str(y)) => x.cmp(y),
                    _ => a.num()?.total_cmp(&b.num()?),
                };
                out = Val::Num(match op { "<=" => o.is_le(), ">=" => o.is_ge(), "<>" => o.is_ne(), "<" => o.is_lt(), ">" => o.is_gt(), _ => o.is_eq() } as u8 as f64);
                break;
            }
        }
        self.nest -= 1;
        Ok(out)
    }
    fn cat(&mut self) -> R {
        let mut a = self.sum()?;
        while self.eat("&") {
            a = Val::Str(a.show() + &self.sum()?.show());
        }
        Ok(a)
    }
    fn sum(&mut self) -> R {
        let mut a = self.mul()?;
        loop {
            if self.eat("+") {
                a = Val::Num(a.num()? + self.mul()?.num()?)
            } else if self.eat("-") {
                a = Val::Num(a.num()? - self.mul()?.num()?)
            } else {
                return Ok(a);
            }
        }
    }
    fn mul(&mut self) -> R {
        let mut a = self.pow()?;
        loop {
            if self.eat("*") {
                a = Val::Num(a.num()? * self.pow()?.num()?)
            } else if self.eat("/") {
                let d = self.pow()?.num()?;
                if d == 0. {
                    return Err("DIV/0".into());
                }
                a = Val::Num(a.num()? / d)
            } else {
                return Ok(a);
            }
        }
    }
    fn pow(&mut self) -> R {
        if self.eat("-") {
            return Ok(Val::Num(-self.pow()?.num()?));
        }
        let a = self.atom()?;
        if self.eat("^") {
            return Ok(Val::Num(a.num()?.powf(self.pow()?.num()?)));
        }
        Ok(a)
    }
    fn atom(&mut self) -> R {
        self.ws();
        if self.eat("(") {
            let v = self.cmp()?;
            return if self.eat(")") { Ok(v) } else { Err("SINTASSI".into()) };
        }
        let Some(&c) = self.s.get(self.i) else { return Err("SINTASSI".into()) };
        if c == '"' {
            let st = self.i + 1;
            let e = self.s[st..].iter().position(|c| *c == '"').ok_or("SINTASSI")? + st;
            self.i = e + 1;
            return Ok(Val::Str(self.s[st..e].iter().collect()));
        }
        let st = self.i;
        if c.is_ascii_digit() || c == '.' {
            while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
                self.i += 1;
            }
            return self.s[st..self.i].iter().collect::<String>().parse().map(Val::Num).map_err(|_| "NUMERO".into());
        }
        while self.s.get(self.i).is_some_and(|c| c.is_alphanumeric()) {
            self.i += 1;
        }
        let w: String = self.s[st..self.i].iter().collect::<String>().to_uppercase();
        if w.is_empty() {
            return Err("SINTASSI".into());
        }
        if self.eat("(") {
            let mut a: Vec<Val> = vec![];
            if !self.eat(")") {
                loop {
                    self.ws();
                    if let Some(r) = self.range() {
                        a.extend(r);
                    } else {
                        a.push(self.cmp()?);
                    }
                    if self.eat(")") {
                        break;
                    }
                    if !self.eat(";") && !self.eat(",") {
                        return Err("SINTASSI".into());
                    }
                }
            }
            return func(&w, &a);
        }
        if w == "PI" || w == "PIGRECO" {
            return Ok(Val::Num(std::f64::consts::PI));
        }
        if parse_cell(&w).is_some() {
            return match self.sh.get(&w, self.cache, self.depth) {
                Val::Err(e) => Err(e),
                v => Ok(v),
            };
        }
        Err("NOME".into())
    }
    fn range(&mut self) -> Option<Vec<Val>> {
        let st = self.i;
        let word = |s: &mut Self| {
            let a = s.i;
            while s.s.get(s.i).is_some_and(|c| c.is_ascii_alphanumeric()) {
                s.i += 1;
            }
            s.s[a..s.i].iter().collect::<String>().to_uppercase()
        };
        let a = word(self);
        if self.s.get(self.i) == Some(&':') {
            self.i += 1;
            let b = word(self);
            if let (Some(a), Some(b)) = (parse_cell(&a), parse_cell(&b)) {
                let mut o = vec![];
                for r in a.1.min(b.1)..=a.1.max(b.1) {
                    for c in a.0.min(b.0)..=a.0.max(b.0) {
                        o.push(self.sh.get(&cell_name(c, r), self.cache, self.depth));
                    }
                }
                return Some(o);
            }
        }
        self.i = st;
        None
    }
}
/// "A1:C5" o una cella sola: (colonna, riga) dei due angoli, in ordine.
pub fn parse_range(s: &str) -> Option<((usize, usize), (usize, usize))> {
    let s = s.trim().to_uppercase().replace(['$', ' '], "");
    let (a, b) = s.split_once(':').unwrap_or((&s, &s));
    let (a, b) = (parse_cell(a)?, parse_cell(b)?);
    Some(((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1))))
}
pub fn parse_cell(s: &str) -> Option<(usize, usize)> {
    let c = *s.as_bytes().first()?;
    let r: usize = s.get(1..)?.parse().ok()?;
    (c.is_ascii_uppercase() && (1..=999).contains(&r)).then(|| ((c - b'A') as usize, r - 1))
}
fn func(n: &str, a: &[Val]) -> R {
    let nums = || -> Result<Vec<f64>, String> {
        a.iter().filter(|v| !matches!(v, Val::Str(_))).map(|v| v.num()).collect()
    };
    let g = |i: usize| a.get(i).ok_or("ARGOMENTI".to_string())?.num();
    Ok(Val::Num(match n {
        "SOMMA" | "SUM" => nums()?.iter().sum(),
        "MEDIA" | "AVERAGE" => {
            let v = nums()?;
            if v.is_empty() { return Err("DIV/0".into()) } else { v.iter().sum::<f64>() / v.len() as f64 }
        }
        "MIN" => nums()?.into_iter().reduce(f64::min).unwrap_or(0.),
        "MAX" => nums()?.into_iter().reduce(f64::max).unwrap_or(0.),
        "CONTA" | "COUNT" => nums()?.len() as f64,
        "SE" | "IF" => {
            let k = if g(0)? != 0. { 1 } else { 2 };
            return a.get(k).cloned().ok_or("ARGOMENTI".into());
        }
        "ASS" | "ABS" => g(0)?.abs(),
        "RADQ" | "SQRT" => g(0)?.sqrt(),
        "SEN" | "SIN" => g(0)?.sin(),
        "COS" => g(0)?.cos(),
        "TAN" => g(0)?.tan(),
        "RADIANTI" | "RADIANS" => g(0)?.to_radians(),
        "RESTO" | "MOD" => g(0)?.rem_euclid(g(1)?),
        "ARROTONDA" | "ROUND" => {
            let k = 10f64.powi(g(1).unwrap_or(0.) as i32);
            (g(0)? * k).round() / k
        }
        "RGB" => {
            let v = [g(0)?, g(1)?, g(2)?].map(|v| v.clamp(0., 255.) as u8);
            return Ok(Val::Str(format!("#{:02x}{:02x}{:02x}", v[0], v[1], v[2])));
        }
        "CONCATENA" | "CONCAT" => return Ok(Val::Str(a.iter().map(|v| v.show()).collect())),
        _ => return Err("NOME".into()),
    }))
}

/// Applica i collegamenti. Restituisce gli eventuali errori.
pub fn apply(doc: &mut Doc) -> Vec<String> {
    let sh = doc.sheet.clone();
    let mut cache = Cache::new();
    let mut errs = vec![];
    for b in &sh.binds {
        let v = sh.eval(b.expr.trim_start_matches('='), &mut cache, 0);
        if let Val::Err(_e) = &v {
            errs.push(format!("{} = {}: {}", b.prop.name(), b.expr, v.show()));
            continue;
        }
        if v == Val::Str(String::new()) && b.prop != Prop::TextStr {
            continue; // cella vuota: l'oggetto resta com'è
        }
        let Some(n) = doc.node(b.node) else { continue };
        let bb = crate::scene::local_bounds(doc, n);
        let xf = n.xf;
        let wb = xf.transform_rect_bbox(bb);
        let num = v.num().ok().filter(|v| v.is_finite());
        doc.edit(b.node, |n| match (b.prop, num) {
            (Prop::X, Some(v)) => n.xf = Affine::translate((v - wb.x0, 0.)) * n.xf,
            (Prop::Y, Some(v)) => n.xf = Affine::translate((0., v - wb.y0)) * n.xf,
            (Prop::W | Prop::H, Some(v)) => {
                let is_w = b.prop == Prop::W;
                let cur = if is_w { bb.width() } else { bb.height() };
                if cur > 1e-9 && (cur - v).abs() > 1e-6 {
                    let k = v.max(0.001) / cur;
                    let a = Affine::translate((bb.x0, bb.y0))
                        * Affine::scale_non_uniform(if is_w { k } else { 1. }, if is_w { 1. } else { k })
                        * Affine::translate((-bb.x0, -bb.y0));
                    if !n.bake(a) {
                        n.xf *= a;
                    }
                }
            }
            (Prop::Rotation, Some(v)) => {
                let c = n.xf.as_coeffs();
                let cur = c[1].atan2(c[0]);
                n.xf = Affine::rotate_about(v.to_radians() - cur, wb.center()) * n.xf;
            }
            (Prop::Opacity, Some(v)) => n.opacity = (v / 100.).clamp(0., 1.) as f32,
            (Prop::StrokeW, Some(v)) => {
                for s in &mut n.style {
                    if let Look::Stroke(s) = &mut s.look {
                        s.width = v.max(0.);
                    }
                }
            }
            (Prop::FontSize, Some(v)) => {
                if let Kind::Text(t) = &mut n.kind {
                    t.size = v.max(0.5);
                }
            }
            (Prop::Fill, _) => {
                if let (Val::Str(s), Some(p)) = (&v, n.style.iter_mut().find(|s| matches!(s.look, Look::Fill { .. }))) {
                    if let Some(c) = crate::color::parse_css(s) {
                        *p.paint_mut() = Paint::Solid(c);
                    }
                }
            }
            (Prop::TextStr, _) => {
                if let Kind::Text(t) = &mut n.kind {
                    t.set_str(&v.show(), None, None);
                }
            }
            _ => {}
        });
    }
    errs
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formulas() {
        let mut s = Sheet::default();
        for (k, v) in [("A1", "10"), ("A2", "=A1*2+1"), ("A3", "=SOMMA(A1:A2)"), ("B1", "=SE(A3>30;\"ok\";\"no\")"), ("C1", "=C2"), ("C2", "=C1"), ("D1", "=1/0")] {
            s.cells.insert(k.into(), v.into());
        }
        let mut c = Cache::new();
        assert_eq!(s.get("A3", &mut c, 0), Val::Num(31.));
        assert_eq!(s.get("B1", &mut c, 0), Val::Str("ok".into()));
        assert_eq!(s.get("C1", &mut c, 0), Val::Err("CICLO".into()));
        assert_eq!(s.get("D1", &mut c, 0), Val::Err("DIV/0".into()));
    }
}
