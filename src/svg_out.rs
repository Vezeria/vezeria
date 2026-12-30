//! Esportazione SVG. Il file resta un SVG valido per qualunque programma; i dati modificabili
//! di Vezeria viaggiano compressi in <metadata>.
use crate::i18n::{tr, trf};
use crate::color::{hex, Proof};
use crate::model::*;
use crate::scene::{self, Cmd, Ctx, Tex};
use crate::vcs::Repo;
use base64::{engine::general_purpose::STANDARD, Engine};
use kurbo::{Affine, BezPath, PathEl, Rect, Shape, Vec2};
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::io::{Read, Write as _};
use std::sync::Arc;

#[derive(Clone, Serialize, Deserialize)]
pub struct Project {
    pub doc: Doc,
    pub repo: Repo,
}
thread_local! {
    /// cifre decimali: aumentano quando l'oggetto è ingrandito dalla propria trasformazione
    static DIGITS: std::cell::Cell<usize> = const { std::cell::Cell::new(4) };
    /// cifre di partenza, e se scrivere il file più corto possibile
    static BASE: std::cell::Cell<(usize, bool)> = const { std::cell::Cell::new((4, false)) };
}
fn compact() -> bool {
    BASE.get().1
}
fn plain_digits() {
    DIGITS.set(BASE.get().0)
}
fn precision_for(a: Affine) {
    let c = a.as_coeffs();
    let k = c[0].hypot(c[1]).max(c[2].hypot(c[3])).max(1.);
    let b = BASE.get().0;
    DIGITS.set(if k.is_finite() { b + (k.log10().ceil() as usize).min(6) } else { b });
}
fn n(v: f64) -> String {
    let s = format!("{:.*}", DIGITS.get(), if v.is_finite() { v } else { 0. });
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() { return "0".into() }
    if compact() { short(s) } else { s.into() }
}
/// 0.5 -> .5
fn short(s: &str) -> String {
    if let Some(r) = s.strip_prefix("0.") { format!(".{r}") } else if let Some(r) = s.strip_prefix("-0.") { format!("-.{r}") } else { s.into() }
}
/// Colore; in forma compatta #aabbcc diventa #abc.
fn hx(c: &Color) -> String {
    let h = hex(c);
    let b = h.as_bytes();
    if compact() && b.len() == 7 && b[1] == b[2] && b[3] == b[4] && b[5] == b[6] { format!("#{}{}{}", b[1] as char, b[3] as char, b[5] as char) } else { h }
}
/// Gruppo; in forma compatta sparisce quando non serve.
fn group(attrs: &str, body: &str) -> String {
    if compact() && (attrs.is_empty() || body.is_empty()) { return body.into() }
    format!("<g{attrs}>\n{body}</g>\n")
}
/// Tracciato più corto possibile: comandi relativi o assoluti, scorciatoie h v s, niente lettere e spazi superflui.
fn d_short(b: &BezPath) -> String {
    let digits = DIGITS.get();
    let k = 10f64.powi(digits as i32);
    // si lavora su posizioni già arrotondate: gli errori non si accumulano lungo il tracciato
    let q = |p: kurbo::Point| ((p.x * k).round() as i64, (p.y * k).round() as i64);
    let num = |v: i64| {
        if digits == 0 { return v.to_string() }
        let u = v.unsigned_abs() as u128;
        let t = format!("{}{}.{:0w$}", if v < 0 { "-" } else { "" }, u / k as u128, u % k as u128, w = digits);
        let t = t.trim_end_matches('0').trim_end_matches('.');
        if t == "-0" || t.is_empty() { "0".into() } else { short(t) }
    };
    let (mut s, mut last) = (String::new(), ' ');
    let (mut cur, mut start, mut ctrl) = ((0i64, 0i64), (0i64, 0i64), None::<(i64, i64)>);
    let mut put = |c: char, abs: &[i64], at: (i64, i64), axis: u8| {
        let write = |rel: bool| {
            let l = if rel { c.to_ascii_lowercase() } else { c };
            // dopo un m le coordinate senza lettera sono già linee
            let same = l == last || (last == 'm' && l == 'l') || (last == 'M' && l == 'L');
            let mut o = String::new();
            if !same { o.push(l) }
            for (i, v) in abs.iter().enumerate() {
                let base = match axis { 1 => at.0, 2 => at.1, _ => if i % 2 == 0 { at.0 } else { at.1 } };
                let t = num(if rel { v - base } else { *v });
                if (i > 0 || same) && !t.starts_with('-') { o.push(' ') }
                o += &t;
            }
            (o, l)
        };
        let (a, r) = (write(false), write(true));
        let (o, l) = if r.0.len() <= a.0.len() { r } else { a };
        s += &o;
        last = l;
    };
    for e in b.elements() {
        let mut c2 = None;
        match *e {
            PathEl::MoveTo(p) => { let p = q(p); put('M', &[p.0, p.1], cur, 0); (cur, start) = (p, p) }
            PathEl::LineTo(p) => {
                let p = q(p);
                if p.1 == cur.1 && p.0 != cur.0 { put('H', &[p.0], cur, 1) } else if p.0 == cur.0 && p.1 != cur.1 { put('V', &[p.1], cur, 2) } else { put('L', &[p.0, p.1], cur, 0) }
                cur = p;
            }
            PathEl::QuadTo(a, p) => { let (a, p) = (q(a), q(p)); put('Q', &[a.0, a.1, p.0, p.1], cur, 0); cur = p }
            PathEl::CurveTo(a, b, p) => {
                let (a, b, p) = (q(a), q(b), q(p));
                if ctrl.map_or(false, |c| (2 * cur.0 - c.0, 2 * cur.1 - c.1) == a) { put('S', &[b.0, b.1, p.0, p.1], cur, 0) } else { put('C', &[a.0, a.1, b.0, b.1, p.0, p.1], cur, 0) }
                (cur, c2) = (p, Some(b));
            }
            PathEl::ClosePath => { put('Z', &[], cur, 0); cur = start }
        }
        ctrl = c2;
    }
    s
}
pub fn d(b: &BezPath) -> String {
    if compact() { return d_short(b) }
    let mut s = String::new();
    for e in b.elements() {
        let _ = match *e {
            PathEl::MoveTo(p) => write!(s, "M{} {}", n(p.x), n(p.y)),
            PathEl::LineTo(p) => write!(s, "L{} {}", n(p.x), n(p.y)),
            PathEl::QuadTo(a, p) => write!(s, "Q{} {} {} {}", n(a.x), n(a.y), n(p.x), n(p.y)),
            PathEl::CurveTo(a, b, p) => write!(s, "C{} {} {} {} {} {}", n(a.x), n(a.y), n(b.x), n(b.y), n(p.x), n(p.y)),
            PathEl::ClosePath => write!(s, "Z"),
        };
    }
    s
}
pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
        .chars().filter(|c| (*c >= ' ' && !matches!(*c, '\u{fffe}' | '\u{ffff}')) || *c == '\n' || *c == '\t').collect()
}
fn mat(a: Affine) -> String {
    if a == Affine::IDENTITY {
        return String::new();
    }
    let c = a.as_coeffs();
    // più cifre per la parte lineare, che viene moltiplicata per le coordinate
    let k = |v: f64, w: f64| (v - w).abs() < 1e-9;
    if compact() && k(c[1], 0.) && k(c[2], 0.) && k(c[0], 1.) && k(c[3], 1.) {
        return format!(" transform=\"translate({} {})\"", n(c[4]), n(c[5]));
    }
    let d = DIGITS.replace(if compact() { (BASE.get().0 + 4).min(8) } else { 8 });
    let mut m: Vec<String> = c[..4].iter().map(|v| n(*v)).collect();
    DIGITS.set(d);
    m.extend(c[4..].iter().map(|v| n(*v)));
    format!(" transform=\"matrix({})\"", m.join(" "))
}
/// Vero se blur e ombre calcolati in queste coordinate vengono uguali a quelli del documento:
/// nel documento l'ombra cade sempre dalla stessa parte, anche dentro un gruppo ruotato o riflesso.
fn upright(a: Affine) -> bool {
    let c = a.as_coeffs();
    let k = c[0].abs().max(c[3].abs()) * 1e-4;
    c[0] > 0. && (c[0] - c[3]).abs() <= k && c[1].abs() <= k && c[2].abs() <= k
}
fn usable(a: Affine) -> bool {
    a.as_coeffs().iter().all(|v| v.is_finite()) && a.determinant().abs() > 1e-14
}
struct S<'a> {
    cx: Ctx<'a>,
    defs: String,
    n: usize,
    /// diverso per ogni disegno: due SVG nella stessa pagina non si scambiano gradienti e ritagli
    prefix: String,
    o: SvgOpts<'a>,
}
#[derive(Clone, Default)]
pub struct SvgOpts<'a> {
    /// Some per includere i dati modificabili di Vezeria
    pub repo: Option<&'a Repo>,
    /// solo questa zona invece di tutte le pagine
    pub only: Option<Rect>,
    /// il file più corto possibile: niente nomi, meno decimali
    pub compact: bool,
    /// scrive anche gli oggetti nascosti, che restano nascosti
    pub hidden: bool,
    /// riduce e ricomprime le immagini alla misura a cui si vedono
    pub shrink: bool,
    /// rientri che mostrano la struttura
    pub indent: bool,
}
impl S<'_> {
    fn id(&mut self) -> String {
        self.n += 1;
        format!("{}{}", self.prefix, self.n)
    }
    /// Riempimenti che SVG non conosce: un'immagine o spicchi colorati, visti attraverso la forma.
    fn through(&mut self, path: &BezPath, evenodd: bool, p: &Paint, bb: Rect, tex: &Option<(Arc<Tex>, Rect)>, alpha: f32, xf: Affine) -> String {
        if let (None, Paint::Grad { kind: GradKind::Conic, stops, p0, p1, .. }) = (tex, p) {
            if stops.iter().all(|s| s.color.a > 0.999) && !stops.is_empty() {
                // con un ritaglio gli spicchi sovrapposti renderebbero seghettato il bordo: qui serve un motivo
                let (i, r) = (self.id(), bb.inflate(bb.width() * 0.02 + 1., bb.height() * 0.02 + 1.));
                let body = wedges(stops, *p0 - r.origin().to_vec2(), *p1 - r.origin().to_vec2(), r - r.origin().to_vec2());
                let _ = writeln!(self.defs, "<pattern id=\"{i}\" patternUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\">{body}</pattern>", n(r.x0), n(r.y0), n(r.width()), n(r.height()));
                let op = if alpha < 0.999 { format!(" fill-opacity=\"{}\"", n(alpha as f64)) } else { String::new() };
                return format!("<path d=\"{}\" fill=\"url(#{i})\"{op}{}{}/>\n", d(path), if evenodd { " fill-rule=\"evenodd\"" } else { "" }, mat(xf));
            }
        }
        let Some((t, r)) = tex.clone().or_else(|| scene::paint_tex(p, bb, &Proof::Off, 0.)) else { return String::new() };
        // immagine vista attraverso un ritaglio: più semplice di un <pattern>, e la leggono tutti
        let body = image_tag("", r, "png", &png(&t), Affine::IDENTITY);
        let i = self.id();
        let _ = writeln!(self.defs, "<clipPath id=\"{i}\"><path d=\"{}\"{}/></clipPath>", d(path), if evenodd { " clip-rule=\"evenodd\"" } else { "" });
        let op = if alpha < 0.999 { format!(" opacity=\"{}\"", n(alpha as f64)) } else { String::new() };
        format!("<g clip-path=\"url(#{i})\"{op}{}>{body}</g>\n", mat(xf))
    }
    /// valore di fill/stroke con opacità; `None` se SVG non sa esprimerlo
    fn paint(&mut self, p: &Paint, attr: &str, alpha: f32) -> Option<String> {
        let op = |a: f32| if a < 0.999 { format!(" {attr}-opacity=\"{}\"", n(a as f64)) } else { String::new() };
        match p {
            Paint::Solid(c) => Some(format!(" {attr}=\"{}\"{}", hx(c), op(alpha * c.a))),
            // asse di lunghezza zero: i programmi non sono d'accordo, la specifica chiede l'ultimo colore
            Paint::Grad { stops, p0, p1, kind, .. } if *kind != GradKind::Conic && (*p1 - *p0).hypot() < 1e-6 => {
                let c = stops.last().map(|s| s.color.clone()).unwrap_or(Color::black());
                Some(format!(" {attr}=\"{}\"{}", hx(&c), op(alpha * c.a)))
            }
            Paint::Grad { kind, stops, p0, p1, ratio, spread, focus } if *kind != GradKind::Conic => {
                let i = self.id();
                let sp = match spread { Spread::Pad => "", Spread::Repeat => " spreadMethod=\"repeat\"", Spread::Reflect => " spreadMethod=\"reflect\"" };
                let st: String = stops.iter().map(|s| format!("<stop offset=\"{}\" stop-color=\"{}\"{}/>", n(s.t as f64), hx(&s.color), if s.color.a < 0.999 { format!(" stop-opacity=\"{}\"", n(s.color.a as f64)) } else { String::new() })).collect();
                let _ = if *kind == GradKind::Linear {
                    writeln!(self.defs, "<linearGradient id=\"{i}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"{sp}>{st}</linearGradient>", n(p0.x), n(p0.y), n(p1.x), n(p1.y))
                } else {
                    let v = *p1 - *p0;
                    let m = Affine::new([v.x, v.y, -v.y * ratio, v.x * ratio, p0.x, p0.y]);
                    let f = inside(*focus);
                    let fo = if f == Vec2::ZERO { String::new() } else { format!(" fx=\"{}\" fy=\"{}\"", n(f.x), n(f.y)) };
                    writeln!(self.defs, "<radialGradient id=\"{i}\" gradientUnits=\"userSpaceOnUse\" cx=\"0\" cy=\"0\" r=\"1\"{fo}{}{sp}>{st}</radialGradient>", mat(m).replace(" transform", " gradientTransform"))
                };
                Some(format!(" {attr}=\"url(#{i})\"{}", op(alpha)))
            }
            Paint::Pattern { id, xf, .. } => {
                let p = self.cx.doc.pattern(*id)?.clone();
                let c = scene::tile_cmds(&self.cx, &p, 0.045 / xf.determinant().abs().sqrt().max(1e-9));
                let (tile, b) = (Rect::new(0., 0., p.w, p.h), scene::cmds_bounds(&c));
                // ciò che esce da un lato della mattonella rientra dall'altro
                let mut all = vec![];
                let r = |lo: f64, hi: f64, s: f64| ((-hi / s).floor().max(-3.) as i64, ((s - lo) / s).ceil().min(3.) as i64);
                let ((x0, x1), (y0, y1)) = (r(b.x0, b.x1, p.w), r(b.y0, b.y1, p.h));
                for j in y0..=y1 { for i in x0..=x1 {
                    let v = kurbo::Vec2::new(i as f64 * p.w, j as f64 * p.h);
                    if (b + v).intersect(tile).area() > 0. { all.extend(scene::moved(&c, Affine::translate(v))) }
                } }
                let d = DIGITS.get();
                let body = self.cmds(&all);
                DIGITS.set(d);
                let i = self.id();
                let name = if compact() { String::new() } else { format!(" data-nome=\"{}\"", esc(&p.name)) };
                let _ = writeln!(self.defs, "<pattern id=\"{i}\"{name} patternUnits=\"userSpaceOnUse\" width=\"{}\" height=\"{}\"{}>{body}</pattern>", n(p.w), n(p.h), mat(*xf).replace(" transform", " patternTransform"));
                Some(format!(" {attr}=\"url(#{i})\"{}", op(alpha)))
            }
            _ => None,
        }
    }
    fn stroke_attrs(k: &Stroke) -> String {
        let mut s = format!(" stroke-width=\"{}\"", n(k.width));
        s += match k.cap { Cap::Butt => "", Cap::Round => " stroke-linecap=\"round\"", Cap::Square => " stroke-linecap=\"square\"" };
        if k.join == Join::Miter && k.miter != 4. { s += &format!(" stroke-miterlimit=\"{}\"", n(k.miter)) }
        s += match k.join { Join::Miter => "", Join::Round => " stroke-linejoin=\"round\"", Join::Bevel => " stroke-linejoin=\"bevel\"" };
        if k.dash.iter().sum::<f64>() > 0.01 {
            let _ = write!(s, " stroke-dasharray=\"{}\"", k.dash.iter().map(|v| n(*v)).collect::<Vec<_>>().join(" "));
            if k.dash_off != 0. {
                let _ = write!(s, " stroke-dashoffset=\"{}\"", n(k.dash_off));
            }
        }
        s
    }
    /// `area`: ingombro del contenuto nelle coordinate in cui il gruppo viene scritto.
    fn wrap(&mut self, l: &scene::Layer, body: &str, area: Rect) -> String {
        let (mut css, mut at) = (String::new(), String::new());
        if l.opacity < 0.999 {
            let _ = write!(at, " opacity=\"{}\"", n(l.opacity as f64));
        }
        if l.mode != BlendMode::Normal {
            let _ = write!(css, "mix-blend-mode:{};", l.mode.info().1);
        }
        if l.blur > 0. || l.shadow.is_some() {
            let i = self.id();
            let mut f = String::new();
            let mut src = "SourceGraphic";
            let mut r = area.inflate(l.blur * 3.2 + 1., l.blur * 3.2 + 1.);
            if l.blur > 0. {
                let _ = write!(f, "<feGaussianBlur in=\"SourceGraphic\" stdDeviation=\"{}\" result=\"b\"/>", n(l.blur));
                src = "b";
            }
            if let Some(s) = &l.shadow {
                // scritta per esteso: feDropShadow manca in Inkscape e in altri programmi
                let mut from = src;
                if s.blur > 0.001 {
                    let _ = write!(f, "<feGaussianBlur in=\"{src}\" stdDeviation=\"{}\" result=\"s\"/>", n(s.blur));
                    from = "s";
                }
                if s.spread > 0.001 {
                    let _ = write!(f, "<feComponentTransfer in=\"{from}\" result=\"p\"><feFuncA type=\"linear\" slope=\"{}\"/></feComponentTransfer>", n(s.gain()));
                    from = "p";
                }
                let _ = write!(f, "<feOffset in=\"{from}\" dx=\"{}\" dy=\"{}\" result=\"o\"/><feFlood flood-color=\"{}\" flood-opacity=\"{}\" result=\"c\"/><feComposite in=\"c\" in2=\"o\" operator=\"in\" result=\"d\"/><feMerge><feMergeNode in=\"d\"/><feMergeNode in=\"{src}\"/></feMerge>",
                    n(s.dx), n(s.dy), hx(&s.color), n(s.color.a as f64));
                // anche la sfocatura prima dello spostamento deve starci tutta
                let wide = r.inflate(s.blur * 3.2, s.blur * 3.2);
                r = wide.union(wide + kurbo::Vec2::new(s.dx, s.dy));
            }
            // area in unità vere: in percentuale taglierebbe le ombre grandi e farebbe sparire le linee dritte
            let _ = writeln!(self.defs, "<filter id=\"{i}\" filterUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" color-interpolation-filters=\"sRGB\">{f}</filter>", n(r.x0), n(r.y0), n(r.width()), n(r.height()));
            let _ = write!(at, " filter=\"url(#{i})\"");
        }
        if let Some((p, _, xf)) = &l.clip {
            let i = self.id();
            let _ = writeln!(self.defs, "<clipPath id=\"{i}\"><path d=\"{}\"/></clipPath>", d(&(*xf * (**p).clone())));
            let _ = write!(at, " clip-path=\"url(#{i})\"");
            // un ritaglio isola le fusioni al suo interno; WebKit e librsvg lo fanno solo se glielo si dice
            if body.contains("mix-blend-mode") {
                css += "isolation:isolate;";
            }
        }
        if !css.is_empty() {
            let _ = write!(at, " style=\"{css}\"");
        }
        group(&at, body)
    }
    /// Comandi in coordinate documento, da scrivere dentro un genitore con trasformazione `parent`.
    fn placed(&mut self, c: &[Cmd], parent: Affine) -> String {
        if upright(parent) || !c.iter().any(|c| matches!(c, Cmd::Push(l) if l.blur > 0. || l.shadow.is_some())) {
            return self.cmds(&scene::moved(c, parent.inverse()));
        }
        group(&mat(parent.inverse()), &self.cmds(c))
    }
    fn cmds(&mut self, c: &[Cmd]) -> String {
        let mut s = String::new();
        let mut i = 0;
        while i < c.len() {
            match &c[i] {
                Cmd::Draw(k) => {
                    precision_for(k.xf);
                    let line = match (&k.src, k.tex.is_none()) {
                        (Some((p, st)), true) => self.paint(&k.paint, "stroke", k.alpha).map(|a| format!("<path d=\"{}\" fill=\"none\"{a}{}{}/>\n", d(p), Self::stroke_attrs(st), mat(k.xf))),
                        (_, true) => self.paint(&k.paint, "fill", k.alpha).map(|a| format!("<path d=\"{}\"{a}{}{}/>\n", d(&k.path), if k.evenodd { " fill-rule=\"evenodd\"" } else { "" }, mat(k.xf))),
                        _ => None,
                    };
                    s += &match line { Some(l) => l, None => self.through(&k.path, k.evenodd, &k.paint, k.bb, &k.tex, k.alpha, k.xf) };
                    plain_digits();
                }
                Cmd::Push(l) => {
                    let e = scene::matching(c, i);
                    let inner = &c[i + 1..e.min(c.len())];
                    let b = self.cmds(inner);
                    s += &self.wrap(l, &b, scene::cmds_bounds(inner));
                    i = e;
                }
                Cmd::Pop => {}
            }
            i += 1;
        }
        s
    }
    /// Forma con al più un riempimento e un contorno semplice sopra: resta un elemento nativo.
    fn simple(&mut self, nd: &Node, head: &str) -> Option<String> {
        if !nd.effects.is_empty() || nd.corners.r > 0. || nd.extrude.is_some() || nd.fold.is_some() || nd.crop.is_some() {
            return None;
        }
        let vis: Vec<&AppItem> = nd.style.iter().filter(|s| s.visible).collect();
        let (mut f, mut k) = (None, None);
        for (i, it) in vis.iter().enumerate() {
            match &it.look {
                Look::Fill { .. } if i == 0 => f = Some(*it),
                Look::Stroke(s) if k.is_none() && i + 1 == vis.len() && s.plain() => k = Some(*it),
                _ => return None,
            }
        }
        // gradienti che SVG non ha: ci pensa il percorso generale
        if vis.iter().any(|s| matches!(s.paint(), Paint::Freeform(_) | Paint::Diffusion(_) | Paint::Pattern { .. } | Paint::Grad { kind: GradKind::Conic, .. })) {
            return None;
        }
        let geo = match &nd.kind {
            Kind::Path(_) | Kind::Star { .. } | Kind::Spiral { .. } => format!("path d=\"{}\"", d(&nd.base_path()?)),
            // il tratteggio di <rect> arrotondato parte da un altro angolo: meglio il tracciato
            Kind::Rect { r, .. } if *r > 0. && k.is_some_and(|k| matches!(&k.look, Look::Stroke(s) if !s.dash.is_empty())) => format!("path d=\"{}\"", d(&nd.base_path()?)),
            Kind::Rect { x, y, w, h, r } => format!("rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{}", n(*x), n(*y), n(*w), n(*h), if *r > 0. { format!(" rx=\"{}\"", n(*r)) } else { String::new() }),
            Kind::Ellipse { arc: Some(_), .. } => format!("path d=\"{}\"", d(&nd.base_path()?)),
            Kind::Ellipse { cx, cy, rx, ry, arc: None } => format!("ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"{}\"", n(*cx), n(*cy), n(*rx), n(*ry)),
            _ => return None,
        };
        let mut a = match f {
            Some(it) => {
                let e = matches!(it.look, Look::Fill { evenodd: true, .. });
                self.paint(it.paint(), "fill", it.opacity)? + if e { " fill-rule=\"evenodd\"" } else { "" }
            }
            None => " fill=\"none\"".into(),
        };
        if let Some(it) = k {
            let Look::Stroke(s) = &it.look else { return None };
            a += &self.paint(&s.paint, "stroke", it.opacity)?;
            a += &Self::stroke_attrs(s);
        }
        Some(format!("<{geo}{head}{a}{}/>\n", mat(nd.xf)))
    }
    fn node(&mut self, nd: &Arc<Node>, parent: Affine) -> String {
        let world = parent * nd.xf;
        if !usable(world) {
            return String::new();
        }
        if !nd.visible {
            if !self.o.hidden { return String::new() }
            let b = self.node(&Arc::new(Node { visible: true, ..(**nd).clone() }), parent);
            return if b.is_empty() { b } else { group(" display=\"none\"", &b) };
        }
        precision_for(world);
        let head = if compact() { String::new() } else { format!(" id=\"n{}\" data-nome=\"{}\"", nd.id, esc(&nd.name)) };
        let fx = nd.opacity < 1. || nd.mode != BlendMode::Normal || nd.blur > 0. || nd.shadow.is_some();
        let inner = match &nd.kind {
            Kind::Group { children, clip: false, .. } if nd.crop.is_none() => {
                let mut b = String::new();
                for c in children {
                    b += &self.node(c, parent * nd.xf);
                    if self.cx.doc.weaves.iter().any(|w| w.upper == c.id) {
                        b += &self.weaves(c, parent * nd.xf);
                    }
                }
                let ly = if nd.is_layer() && !compact() { format!(" inkscape:groupmode=\"layer\" inkscape:label=\"{}\"", esc(&nd.name)) } else { String::new() };
                { precision_for(parent); group(&format!("{head}{ly}{}", mat(nd.xf)), &b) }
            }
            Kind::Image(im) if nd.effects.is_empty() && nd.corners.r == 0. => {
                let r = Rect::new(0., 0., im.w as f64, im.h as f64);
                match web_image(&im.bytes, self.o.shrink.then(|| world.determinant().abs().sqrt())) {
                    Some((ty, b)) if nd.crop.is_some() => {
                        let i = self.id();
                        let _ = writeln!(self.defs, "<clipPath id=\"{i}\"><path d=\"{}\"/></clipPath>", d(&nd.crop.unwrap().to_path(0.1)));
                        format!("<g{head} clip-path=\"url(#{i})\"{}>{}</g>\n", mat(nd.xf), image_tag("", r, ty, &b, Affine::IDENTITY))
                    }
                    Some((ty, b)) => image_tag(&head, r, ty, &b, nd.xf),
                    None => String::new(),
                }
            }
            _ => match self.simple(nd, &head) {
                Some(s) => s,
                None => {
                    let mut plain = (**nd).clone();
                    (plain.opacity, plain.mode, plain.blur, plain.shadow) = (1., BlendMode::Normal, 0., None);
                    let mut c = vec![];
                    self.cx.emit(&Arc::new(plain), parent, &mut c, 0);
                    plain_digits();
                    group(&head, &self.placed(&c, parent))
                }
            },
        };
        plain_digits();
        if fx {
            let filter = nd.blur > 0. || nd.shadow.is_some();
            // con sfocatura o ombra si lavora in coordinate documento, salvo che il genitore sia già dritto
            let doc_space = filter && !upright(parent);
            let k = if doc_space { world.determinant() } else { nd.xf.determinant() }.abs().sqrt();
            let l = scene::Layer {
                opacity: nd.opacity, mode: nd.mode, blur: nd.blur * k, clip: None,
                shadow: nd.shadow.clone().map(|s| Shadow { dx: s.dx * k, dy: s.dy * k, blur: s.blur * k, ..s }),
            };
            let mut area = Rect::ZERO;
            if filter {
                let mut plain = (**nd).clone();
                (plain.opacity, plain.mode, plain.blur, plain.shadow) = (1., BlendMode::Normal, 0., None);
                let mut c = vec![];
                self.cx.emit(&Arc::new(plain), parent, &mut c, 0);
                area = scene::cmds_bounds(&if doc_space { c } else { scene::moved(&c, parent.inverse()) });
            }
            if doc_space {
                let b = self.wrap(&l, &group(&mat(parent), &inner), area);
                return group(&mat(parent.inverse()), &b);
            }
            return self.wrap(&l, &inner, area);
        }
        inner
    }
    fn weaves(&mut self, c: &Arc<Node>, parent: Affine) -> String {
        let mut o = vec![];
        self.cx.weave_cmds(c, parent, &mut o);
        self.placed(&o, parent)
    }
}
pub fn png(t: &Tex) -> Vec<u8> {
    use image::{codecs::png::*, ExtendedColorType::*, ImageEncoder};
    let mut o = vec![];
    let e = PngEncoder::new_with_quality(&mut o, CompressionType::Best, FilterType::Adaptive);
    // senza trasparenza bastano tre canali: file più piccoli
    let _ = if t.px.chunks_exact(4).all(|p| p[3] == 255) {
        let v: Vec<u8> = t.px.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        e.write_image(&v, t.w, t.h, Rgb8)
    } else {
        e.write_image(&t.px, t.w, t.h, Rgba8)
    };
    o
}
fn image_tag(head: &str, r: Rect, ty: &str, b: &[u8], xf: Affine) -> String {
    // xlink:href e non href: lo leggono tutti, anche i programmi più vecchi
    format!("<image{head} x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" preserveAspectRatio=\"none\"{} xlink:href=\"data:image/{ty};base64,{}\"/>\n", n(r.x0), n(r.y0), n(r.width()), n(r.height()), mat(xf), STANDARD.encode(b))
}
/// Byte da incorporare: quelli originali quando ogni programma li mostra come Vezeria, altrimenti un PNG nuovo.
/// `shown`: quanto l'immagine è rimpicciolita nel disegno; se dato, si tolgono i pixel che non si vedrebbero.
fn web_image(b: &[u8], shown: Option<f64>) -> Option<(&'static str, Vec<u8>)> {
    let full = original_image(b);
    let Some(k) = shown else { return full };
    let im = image::load_from_memory(b).ok()?;
    // il doppio della misura a schermo: resta nitida anche sui monitor ad alta densità
    let k = (k * 2.).min(1.);
    let (w, h) = (((im.width() as f64 * k).ceil() as u32).max(1), ((im.height() as f64 * k).ceil() as u32).max(1));
    let im = if k < 0.95 { im.resize_exact(w, h, image::imageops::FilterType::CatmullRom) } else { im };
    let px = im.to_rgba8();
    let small = if px.pixels().all(|p| p[3] == 255) {
        let mut o = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut o, 82).encode_image(&im.to_rgb8()).ok()?;
        ("jpeg", o)
    } else {
        let (w, h) = px.dimensions();
        ("png", png(&Tex { w, h, px: px.into_raw() }))
    };
    match full { Some(f) if f.1.len() <= small.1.len() => Some(f), _ => Some(small) }
}
fn original_image(b: &[u8]) -> Option<(&'static str, Vec<u8>)> {
    let has = |k: &[u8]| b.windows(k.len()).any(|w| w == k);
    match image::guess_format(b).ok() {
        // profili, gamma, rotazioni e animazioni cambierebbero l'aspetto nel browser
        Some(image::ImageFormat::Png) if ![&b"iCCP"[..], b"gAMA", b"cHRM", b"eXIf", b"acTL"].iter().any(|k| has(k)) => return Some(("png", b.to_vec())),
        Some(image::ImageFormat::Jpeg) => if let Some(j) = plain_jpeg(b) { return Some(("jpeg", j)) },
        _ => {}
    }
    let im = image::load_from_memory(b).ok()?.to_rgba8();
    let (w, h) = im.dimensions();
    Some(("png", png(&Tex { w, h, px: im.into_raw() })))
}
/// JPEG senza rotazione EXIF né profilo colore, che i browser applicherebbero e Vezeria no. `None` se è in CMYK.
fn plain_jpeg(b: &[u8]) -> Option<Vec<u8>> {
    let mut o = b.get(..2)?.to_vec();
    let mut i = 2;
    loop {
        while *b.get(i)? == 0xff && *b.get(i + 1)? == 0xff { i += 1 }
        if b[i] != 0xff { return None }
        let m = b[i + 1];
        if m == 0xda {
            o.extend(&b[i..]);
            return Some(o);
        }
        let l = u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]) as usize;
        let seg = b.get(i..i + 2 + l)?;
        if matches!(m, 0xc0..=0xc2) && *seg.get(9)? == 4 { return None }
        if !matches!(m, 0xe1 | 0xe2) { o.extend(seg) }
        i += 2 + l;
    }
}
/// Gradiente conico come ventaglio di spicchi: nitido a ogni ingrandimento, con lo stacco finale netto.
fn wedges(stops: &[Stop], p0: kurbo::Point, p1: kurbo::Point, bb: Rect) -> String {
    let mut st = stops.to_vec();
    st.sort_by(|a, b| a.t.total_cmp(&b.t));
    if st[0].t > 0. { st.insert(0, Stop { t: 0., color: st[0].color.clone() }) }
    if st.last().unwrap().t < 1. { st.push(Stop { t: 1., color: st.last().unwrap().color.clone() }) }
    let rgb = |c: &Color| crate::color::to_rgba(c);
    let mut v: Vec<(f64, f64, String)> = vec![];
    for w in st.windows(2) {
        let (a, b, l) = (rgb(&w[0].color), rgb(&w[1].color), (w[1].t - w[0].t) as f64);
        if l <= 0. { continue }
        // uno spicchio per ogni gradazione visibile, e mai troppo largo
        let steps = (0..3).map(|i| (a[i] - b[i]).abs() * 255.).fold(0f32, f32::max).ceil().max((l * 32.) as f32).max(1.) as usize;
        for i in 0..steps {
            let k = (i as f32 + 0.5) / steps as f32;
            let c = Color::rgb(a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k);
            v.push((w[0].t as f64 + l * i as f64 / steps as f64, w[0].t as f64 + l * (i + 1) as f64 / steps as f64, hx(&c)));
        }
    }
    let far = [(bb.x0, bb.y0), (bb.x1, bb.y0), (bb.x0, bb.y1), (bb.x1, bb.y1)].iter().map(|c| (kurbo::Point::from(*c) - p0).hypot()).fold(0., f64::max) * 1.1 + 1.;
    let o = (p1 - p0).atan2();
    let at = |t: f64| p0 + kurbo::Vec2::from_angle(o + t * std::f64::consts::TAU) * far;
    let last = v.len() - 1;
    let mut s = String::from("\n");
    for (i, (a, b, c)) in v.iter().enumerate() {
        // ognuno prosegue sotto il successivo e il primo sotto l'ultimo: nessuna fessura fra i bordi
        let (a, b) = (if i == 0 { a - 0.03 } else { *a }, if i == last { *b } else { (b + 0.03).min(1.) });
        let (p, q) = (at(a), at(b));
        let _ = writeln!(s, "<path d=\"M{} {}L{} {}L{} {}Z\" fill=\"{c}\"/>", n(p0.x), n(p0.y), n(p.x), n(p.y), n(q.x), n(q.y));
    }
    s
}
fn hash(s: &str) -> u64 {
    s.bytes().filter(|b| !b.is_ascii_whitespace()).fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}
const OPEN: &str = "<metadata id=\"vezeria-dati\">";
/// Il programma si è chiamato Vettoria e poi Vezier: i file di allora si aprono ancora, con tutti i dati.
const OPEN_OLD: [&str; 2] = ["<metadata id=\"vettoria-dati\">", "<metadata id=\"vezier-dati\">"];
const SPLIT: &str = "<desc/>";
const CHUNK: usize = 4_000_000;
const CLOSE: &str = "</metadata>";

/// Un numero non valido (NaN, infinito) diventerebbe `null` nel file e renderebbe illeggibili tutti i dati nativi.
fn heal(doc: &Doc) -> Doc {
    let mut d = doc.clone();
    for (n, _) in doc.walk() {
        let bad = |b: Option<BezPath>| b.is_some_and(|b| b.elements().iter().any(|e| match e {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => !p.is_finite(),
            PathEl::QuadTo(p, q) => !p.is_finite() || !q.is_finite(),
            PathEl::CurveTo(p, q, r) => !p.is_finite() || !q.is_finite() || !r.is_finite(),
            PathEl::ClosePath => false,
        }));
        let shape = bad(n.base_path());
        let rest = [n.blur, n.corners.r].iter().any(|v| !v.is_finite()) || !n.opacity.is_finite() || n.style.iter().any(|s| matches!(&s.look, Look::Stroke(k) if !k.width.is_finite()));
        if n.xf.is_finite() && !shape && !rest { continue }
        d.edit(n.id, |m| {
            // l'oggetto non era visibile: resta nel documento, nascosto, senza trascinare con sé gli altri
            if !m.xf.is_finite() { (m.xf, m.visible) = (Affine::IDENTITY, false) }
            if shape { m.kind = Kind::Path(vec![]) }
            if !m.blur.is_finite() { m.blur = 0. }
            if !m.corners.r.is_finite() { m.corners.r = 0. }
            if !m.opacity.is_finite() { m.opacity = 1. }
            for s in &mut m.style { if let Look::Stroke(k) = &mut s.look { if !k.width.is_finite() { k.width = 0. } } }
        });
    }
    d
}
/// SVG completo; `repo` = Some per includere i dati modificabili.
pub fn export(doc: &Doc, repo: Option<&Repo>, only: Option<Rect>) -> String {
    export_with(doc, SvgOpts { repo, only, ..Default::default() })
}
pub fn export_with(doc: &Doc, o: SvgOpts) -> String {
    let r = o.only.unwrap_or(doc.bounds());
    // un ventimillesimo di pagina non si vede nemmeno ingrandendo molto
    let digits = if o.compact { (20_000. / r.width().max(r.height()).max(1e-3)).log10().ceil().clamp(1., 4.) as usize } else { 4 };
    let old = BASE.replace((digits, o.compact));
    let s = write_svg(doc, &o, r);
    BASE.set(old);
    plain_digits();
    s
}
/// Un rientro per ogni livello; il contenuto non cambia.
fn indented(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + s.len() / 10);
    let mut k = 0usize;
    for l in s.lines() {
        if l.starts_with("</") { k = k.saturating_sub(1) }
        for _ in 0..k { o += "  " }
        o += l;
        o.push('\n');
        // apre un livello la riga che contiene solo un'apertura
        if l.starts_with('<') && !l.starts_with("</") && !l.starts_with("<?") && !l.ends_with("/>") && l.matches('<').count() == 1 { k += 1 }
    }
    o
}
fn write_svg(doc: &Doc, o: &SvgOpts, r: Rect) -> String {
    let (repo, cache) = (o.repo, scene::Cache::default());
    plain_digits();
    let key = hash(&serde_json::to_string(doc).unwrap_or_default());
    let prefix = if o.compact { format!("v{:06x}-", key as u32 & 0xffffff) } else { format!("v{:08x}-", key as u32) };
    let mut s = S { cx: Ctx { native: true, ..Ctx::new(doc, 4., Proof::Off, &cache) }, defs: String::new(), n: 0, prefix, o: o.clone() };
    let mut body = String::new();
    for l in &doc.layers {
        body += &s.node(l, Affine::IDENTITY);
    }
    let head = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\" width=\"{w}\" height=\"{h}\" viewBox=\"{} {} {w} {h}\" overflow=\"hidden\">\n",
        n(r.x0), n(r.y0), w = n(r.width()), h = n(r.height())
    );
    let mut rest = format!("<defs>\n{}</defs>\n{body}</svg>\n", s.defs);
    let mut head = head;
    if o.compact {
        if s.defs.is_empty() { rest = format!("{body}</svg>") }
        // i testi contengono solo ciò che è stato scritto qui: gli a capo stanno sempre fra un elemento e l'altro
        rest = rest.replace('\n', "");
        head = head.replace("<?xml version=\"1.0\" encoding=\"UTF-8\"?>", "").replace(" xmlns:inkscape=\"http://www.inkscape.org/namespaces/inkscape\"", "").replace('\n', "");
        if !rest.contains("xlink:") { head = head.replace(" xmlns:xlink=\"http://www.w3.org/1999/xlink\"", "") }
    } else if o.indent {
        rest = indented(&rest);
    }
    let Some(repo) = repo else { return head + &rest };
    let p = serde_json::to_vec(&Project { doc: heal(doc), repo: repo.clone() }).unwrap_or_default();
    let mut z = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::default());
    let _ = z.write_all(&p);
    let h = hash(&format!("{head}{rest}"));
    // libxml2 (Inkscape, librsvg) rifiuta il file se un solo testo supera 10 MB: si spezza
    let data = STANDARD.encode(z.finish().unwrap_or_default());
    let parts: Vec<&str> = data.as_bytes().chunks(CHUNK).map(|c| std::str::from_utf8(c).unwrap_or("")).collect();
    format!("{head}{OPEN}{h:016x}:{}{CLOSE}\n{rest}", parts.join(SPLIT))
}
/// Recupera i dati nativi, solo se il disegno non è stato cambiato da altri programmi.
pub fn restore(s: &str) -> Result<Option<Project>, String> {
    let Some((a, open)) = [OPEN, OPEN_OLD[0], OPEN_OLD[1]].iter().find_map(|o| s.find(o).map(|a| (a, *o))) else { return Ok(None) };
    let st = a + open.len();
    let e = s[st..].find(CLOSE).ok_or(tr("ui.truncated_metadata"))? + st;
    let (h, data) = s[st..e].split_once(':').ok_or(tr("ui.invalid_metadata"))?;
    let rest = format!("{}{}", &s[..a], &s[e + CLOSE.len()..]);
    if u64::from_str_radix(h, 16).ok() != Some(hash(&rest)) {
        return Err(tr("ui.the_file_was_changed_by_another_program").into());
    }
    let z = STANDARD.decode(data.replace(SPLIT, "").trim()).map_err(|e| e.to_string())?;
    let mut o = vec![];
    // limite di sicurezza contro file malevoli
    flate2::read::DeflateDecoder::new(&z[..]).take(2_000_000_000).read_to_end(&mut o).map_err(|e| e.to_string())?;
    // gruppi dentro gruppi: il limite normale di serde_json rifiuterebbe un disegno con una quarantina di livelli
    crate::svg_in::roomy(|| {
        let mut j = serde_json::Deserializer::from_slice(&o);
        j.disable_recursion_limit();
        serde::Deserialize::deserialize(&mut j)
    }).map(Some).map_err(|e| trf("ui.vezeria_data_unreadable_importing_the", &[e.to_string()]))
}
pub fn rect_path(r: Rect) -> BezPath {
    r.to_path(0.1)
}
