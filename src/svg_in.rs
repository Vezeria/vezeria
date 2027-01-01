//! Importazione di SVG qualsiasi in oggetti modificabili.
use crate::i18n::{tr, trf};
use crate::color::parse_css;
use crate::geom::{self, Op};
use crate::model::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use kurbo::{Affine, BezPath, ParamCurve, PathEl, PathSeg, Point, Rect, Shape, Vec2};
use roxmltree::{Document, Node as X};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use crate::svg_fx::{self, Lay, What};

type Css = HashMap<String, String>;
struct In<'a, 'i> {
    ids: HashMap<&'a str, X<'a, 'i>>,
    sheet: Vec<Rule<'a>>,
    warn: Vec<String>,
    pats: Vec<Pattern>,
    /// motivi già letti (per elemento e ingombro) e in corso di lettura
    seen: Vec<(roxmltree::NodeId, Option<Rect>, Paint)>,
    busy: Vec<roxmltree::NodeId>,
    /// riquadro a cui si riferiscono le percentuali
    vp: (f64, f64),
    /// elementi che si possono ancora creare: pochi <use> annidati possono chiederne miliardi
    left: usize,
    /// un ritaglio o una maschera che richiama sé stesso: non vale, e l'oggetto resta intero
    looped: bool,
    /// cartella del file, per le immagini collegate
    dir: Option<PathBuf>,
}
const MANY: usize = 400_000;
/// Livelli di annidamento oltre cui il disegno si ferma.
const DEEP: u32 = 200;
const INHERIT: &[&str] = &[
    "fill", "stroke", "fill-opacity", "stroke-opacity", "stroke-width", "stroke-linecap", "stroke-linejoin", "stroke-miterlimit", "stroke-dasharray",
    "stroke-dashoffset", "fill-rule", "clip-rule", "font-family", "font-size", "font-weight", "font-style", "text-anchor", "color", "letter-spacing", "visibility",
    "marker-start", "marker-mid", "marker-end", "paint-order", "dominant-baseline", "writing-mode", "text-orientation", "glyph-orientation-vertical",
];
const OWN: &[&str] = &["opacity", "display", "clip-path", "mask", "filter", "stop-color", "stop-opacity", "mix-blend-mode", "overflow", "baseline-shift", "transform-origin", "text-decoration"];
struct El<'a, 'i>(X<'a, 'i>);
impl simplecss::Element for El<'_, '_> {
    fn parent_element(&self) -> Option<Self> { self.0.parent_element().map(El) }
    fn prev_sibling_element(&self) -> Option<Self> { self.0.prev_sibling_element().map(El) }
    fn has_local_name(&self, name: &str) -> bool { self.0.tag_name().name() == name }
    fn attribute_matches(&self, name: &str, op: simplecss::AttributeOperator<'_>) -> bool { self.0.attribute(name).is_some_and(|v| op.matches(v)) }
    fn pseudo_class_matches(&self, c: simplecss::PseudoClass<'_>) -> bool { matches!(c, simplecss::PseudoClass::FirstChild) && self.0.prev_sibling_element().is_none() }
}
fn numbers(s: &str) -> Vec<f64> {
    let mut o = vec![];
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let st = i;
        if matches!(b[i], b'+' | b'-') {
            i += 1;
        }
        let (mut dot, mut dig) = (false, false);
        while i < b.len() && (b[i].is_ascii_digit() || (b[i] == b'.' && !dot)) {
            dot |= b[i] == b'.';
            dig |= b[i].is_ascii_digit();
            i += 1;
        }
        if dig && i < b.len() && matches!(b[i], b'e' | b'E') {
            let mut j = i + 1;
            if j < b.len() && matches!(b[j], b'+' | b'-') {
                j += 1;
            }
            if j < b.len() && b[j].is_ascii_digit() {
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                i = j;
            }
        }
        if dig {
            o.extend(s[st..i].parse::<f64>().ok());
        } else {
            i = st + 1;
        }
    }
    o
}
/// Misura con unità in pixel. `base`: a che cosa si riferisce il 100%; `em`: corpo del testo.
fn unit(s: &str, base: f64, em: f64) -> Option<f64> {
    let s = s.trim();
    let v = *numbers(s).first()?;
    if !s.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c)) || !v.is_finite() { return None }
    // la "e" di "em" non è un esponente
    let u = s.trim_end_matches(|c: char| !c.is_ascii_alphabetic() && c != '%');
    let u = &u[u.rfind(|c: char| !c.is_ascii_alphabetic() && c != '%').map_or(0, |i| i + 1)..];
    Some(v * match u {
        "mm" => 96. / 25.4, "cm" => 96. / 2.54, "Q" => 96. / 101.6, "in" => 96., "pt" => 96. / 72., "pc" => 16., "em" => em, "rem" => 16., "ex" | "ch" => em / 2., "%" => base / 100., _ => 1.,
    })
}
fn len(s: &str, base: f64) -> f64 { unit(s, base, 16.).unwrap_or(0.) }
fn em(c: &Css) -> f64 { c.get("font-size").and_then(|v| v.parse().ok()).unwrap_or(16.) }
/// `preserveAspectRatio`: dal viewBox al riquadro. Il secondo valore dice se il disegno sborda e va tagliato.
fn fit(par: Option<&str>, v: [f64; 4], w: f64, h: f64) -> (Affine, bool) {
    let par = par.unwrap_or("xMidYMid meet");
    let (sx, sy) = (w / v[2], h / v[3]);
    if par.contains("none") { return (Affine::scale_non_uniform(sx, sy) * Affine::translate((-v[0], -v[1])), false) }
    let slice = par.contains("slice");
    let s = if slice { sx.max(sy) } else { sx.min(sy) };
    let k = |a: &str| if par.contains(&format!("{a}Min")) { 0. } else if par.contains(&format!("{a}Max")) { 1. } else { 0.5 };
    (Affine::translate(((w - v[2] * s) * k("x"), (h - v[3] * s) * k("Y"))) * Affine::scale(s) * Affine::translate((-v[0], -v[1])), slice && (sx - sy).abs() > 1e-9 * s)
}
fn view_box(x: X) -> Option<[f64; 4]> { x.attribute("viewBox").map(numbers).filter(|v| v.len() == 4 && v[2] > 0. && v[3] > 0.).map(|v| [v[0], v[1], v[2], v[3]]) }
pub fn transform(s: &str) -> Affine {
    let mut a = Affine::IDENTITY;
    for p in s.split(')') {
        let Some((n, v)) = p.split_once('(') else { continue };
        let v = numbers(v);
        let g = |i: usize| v.get(i).copied();
        a *= match n.trim_matches(|c: char| c.is_whitespace() || c == ',') {
            "matrix" if v.len() == 6 => Affine::new([v[0], v[1], v[2], v[3], v[4], v[5]]),
            "translate" => Affine::translate((g(0).unwrap_or(0.), g(1).unwrap_or(0.))),
            "scale" => Affine::scale_non_uniform(g(0).unwrap_or(1.), g(1).or(g(0)).unwrap_or(1.)),
            "rotate" => Affine::rotate_about(g(0).unwrap_or(0.).to_radians(), Point::new(g(1).unwrap_or(0.), g(2).unwrap_or(0.))),
            "skewX" => Affine::new([1., 0., g(0).unwrap_or(0.).to_radians().tan(), 1., 0., 0.]),
            "skewY" => Affine::new([1., g(0).unwrap_or(0.).to_radians().tan(), 0., 1., 0., 0.]),
            _ => Affine::IDENTITY,
        };
    }
    a
}
/// Aggiunge una proprietà, sciogliendo le forme abbreviate.
type Decl<'a> = (&'a str, &'a str, bool);
struct Rule<'a> { sel: simplecss::Selector<'a>, set: Vec<Decl<'a>> }
/// Primo `stop` fuori da virgolette e parentesi.
fn until(s: &str, stop: &[char]) -> usize {
    let (mut deep, mut quote) = (0i32, None);
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (Some(q), c) => if c == q { quote = None },
            (None, '"' | '\'') => quote = Some(c),
            (None, c) if deep <= 0 && stop.contains(&c) => return i,
            (None, '(' | '{') => deep += 1,
            (None, ')' | '}') => deep -= 1,
            _ => {}
        }
    }
    s.len()
}
/// Dichiarazioni CSS: quelle incomprensibili si saltano da sole, senza trascinarsi dietro le altre.
fn decls(mut s: &str) -> Vec<Decl<'_>> {
    let mut o = vec![];
    while !s.is_empty() {
        let e = until(s, &[';']);
        if let Some((k, v)) = s[..e].split_once(':') {
            let (k, v) = (k.trim().trim_start_matches('*'), v.trim());
            let bare = v.rfind('!').filter(|i| v[i + 1..].trim().eq_ignore_ascii_case("important")).map(|i| v[..i].trim());
            if !k.is_empty() && !v.is_empty() && !k.contains(char::is_whitespace) { o.push((k, bare.unwrap_or(v), bare.is_some())) }
        }
        s = s.get(e + 1..).unwrap_or("");
    }
    o
}
fn rules<'a>(mut s: &'a str, o: &mut Vec<Rule<'a>>) {
    loop {
        s = s.trim_start_matches(|c: char| c.is_whitespace() || c == '}' || c == ';');
        if s.is_empty() { return }
        let at = s.starts_with('@');
        let a = until(s, if at { &['{', ';'] } else { &['{'] });
        if s[a..].starts_with(';') { s = &s[a + 1..]; continue }
        if a >= s.len() { return }
        let body = &s[a + 1..];
        let e = until(body, &['}']);
        let head = s[..a].trim();
        if at {
            // valgono solo le regole per lo schermo, in tema chiaro
            let q = head.strip_prefix("@media").map(|q| q.trim().to_lowercase());
            if q.is_some_and(|q| q.is_empty() || q == "all" || q == "screen" || q.contains("prefers-color-scheme") && q.contains("light")) { rules(&body[..e], o) }
        } else {
            let set = decls(&body[..e]);
            let mut h = head;
            while !h.is_empty() {
                let c = until(h, &[',']);
                if let Some(sel) = simplecss::Selector::parse(h[..c].trim()) { o.push(Rule { sel, set: set.clone() }) }
                h = h.get(c + 1..).unwrap_or("");
            }
        }
        s = body.get(e + 1..).unwrap_or("");
    }
}
/// Primo pezzo di un elenco separato da virgole, e il resto.
fn first(s: &str) -> (&str, &str) { let e = until(s, &[',']); (s[..e].trim(), s.get(e + 1..).unwrap_or("").trim()) }
/// Risolve ciò che dipende da dove si guarda il disegno: `light-dark(chiaro, scuro)` vale il primo, `env(nome, riserva)` la riserva.
fn settle(v: &str) -> String {
    let mut v = v.to_string();
    for (f, dark) in [("light-dark(", false), ("env(", true)] {
        for _ in 0..16 {
            let Some(a) = v.find(f) else { break };
            let b = a + f.len();
            let e = b + until(&v[b..], &[')']);
            let (x, y) = first(&v[b..e]);
            let w = if dark { y } else { x }.to_string();
            v.replace_range(a..(e + 1).min(v.len()), &w);
        }
    }
    v.trim().into()
}
/// Un browser che non capisce un colore salta la dichiarazione, e resta valida quella scritta prima.
fn understood(k: &str, v: &str) -> bool {
    !matches!(k, "fill" | "stroke" | "color" | "stop-color") || matches!(v, "inherit" | "unset" | "initial") || v.eq_ignore_ascii_case("currentcolor")
        || (k == "fill" || k == "stroke") && (v == "none" || v.contains("url(") || v.starts_with("context-")) || parse_css(v).is_some()
}
/// `var(--nome, riserva)`.
fn vars(v: &str, c: &Css) -> String {
    let mut v = v.to_string();
    for _ in 0..16 {
        let Some(a) = v.find("var(") else { break };
        let e = a + 4 + until(&v[a + 4..], &[')']);
        let (k, d) = v[a + 4..e].split_once(',').map_or((&v[a + 4..e], ""), |(k, d)| (k, d.trim()));
        let w = c.get(k.trim()).cloned().unwrap_or(d.into());
        if v.len() + w.len() > 10_000 { break }
        v.replace_range(a..(e + 1).min(v.len()), &w);
    }
    v.trim().into()
}
fn put(c: &mut Css, k: &str, v: &str) {
    let v = v.trim();
    match k {
        "marker" => for k in ["marker-start", "marker-mid", "marker-end"] { c.insert(k.into(), v.into()); },
        "font" => {
            let mut size = false;
            let mut fam = vec![];
            for w in v.split_whitespace() {
                if size { fam.push(w) } else if w.starts_with(|c: char| c.is_ascii_digit() || c == '.') && w.parse::<u16>().is_err() { c.insert("font-size".into(), w.split('/').next().unwrap_or(w).into()); size = true }
                else if matches!(w, "italic" | "oblique") { c.insert("font-style".into(), w.into()); }
                else if matches!(w, "bold" | "bolder") || w.parse::<u16>().is_ok() { c.insert("font-weight".into(), w.into()); }
            }
            if size && !fam.is_empty() { c.insert("font-family".into(), fam.join(" ")); }
        }
        _ => drop(c.insert(k.into(), v.into())),
    }
}
fn href<'a>(x: X<'a, '_>) -> Option<&'a str> {
    x.attribute("href").or_else(|| x.attribute(("http://www.w3.org/1999/xlink", "href")))
}
fn url(s: &str) -> Option<&str> {
    let a = s.find("url(")? + 4;
    let e = s[a..].find(')')? + a;
    Some(s[a..e].trim().trim_matches(['"', '\'']).trim().trim_start_matches('#'))
}
impl<'a, 'i> In<'a, 'i> {
    fn css(&self, x: X, parent: &Css) -> Css {
        let mut c: Css = parent.iter().filter(|(k, _)| INHERIT.contains(&k.as_str()) || k.starts_with("--")).map(|(k, v)| (k.clone(), v.clone())).collect();
        let mut own = Css::new();
        for a in x.attributes().filter(|a| a.namespace().is_none()) {
            if INHERIT.contains(&a.name()) || OWN.contains(&a.name()) { own.insert(a.name().into(), a.value().trim().into()); }
        }
        let style = no_comments(x.attribute("style").unwrap_or("").into());
        let (mut early, mut late): (Vec<Decl>, Vec<Decl>) = Default::default();
        for d in self.sheet.iter().filter(|r| r.sel.matches(&El(x))).flat_map(|r| &r.set).copied().chain(decls(&style)) { if d.2 { late.push(d) } else { early.push(d) } }
        early.extend(late);
        early.iter().filter(|d| d.0.starts_with("--")).for_each(|d| drop(c.insert(d.0.into(), d.1.into())));
        own.values_mut().filter(|v| v.contains('(')).for_each(|v| *v = settle(&vars(v, &c)));
        for (k, v, _) in early {
            let v = if v.contains('(') { settle(&vars(v, &c)) } else { v.to_string() };
            if !v.is_empty() && understood(k, &v) { put(&mut own, k, &v) }
        }
        own.retain(|k, v| {
            if v == "inherit" || v == "unset" { match parent.get(k) { Some(p) => *v = p.clone(), None => return false } }
            true
        });
        if own.get("color").is_some_and(|v| v.eq_ignore_ascii_case("currentcolor")) { own.remove("color"); }
        // il corpo del testo si eredita già calcolato
        if let Some(v) = own.get("font-size") {
            let up = em(parent);
            let z = match v.as_str() {
                "xx-small" => 9., "x-small" => 10., "small" => 13., "medium" => 16., "large" => 18., "x-large" => 24., "xx-large" => 32., "larger" => up * 1.2, "smaller" => up / 1.2,
                v => unit(v, up, up).filter(|v| *v >= 0.).unwrap_or(up),
            };
            own.insert("font-size".into(), z.to_string());
        }
        // ciò che non è un colore si ignora, come fanno i browser
        for (k, v) in [("fill", "black"), ("stroke", "none")] { if let Some(o) = own.get_mut(k).filter(|o| *o == "initial") { *o = v.into() } }
        own.retain(|k, v| understood(k, v));
        c.extend(own);
        c
    }
    /// Stile di un elemento che sta fuori dal disegno (ritaglio, freccia, motivo): eredita da dove è scritto.
    fn css_at(&self, x: X) -> Css {
        let mut up: Vec<X> = x.ancestors().filter(|a| a.is_element()).collect();
        up.reverse();
        up.into_iter().fold(Css::new(), |c, x| self.css(x, &c))
    }
    fn diag(&self) -> f64 { ((self.vp.0 * self.vp.0 + self.vp.1 * self.vp.1) / 2.).sqrt() }
    /// Attributo di misura: le percentuali vanno in larghezza, altezza o diagonale.
    fn size(&self, x: X, k: &str, c: &Css) -> Option<f64> {
        let base = match k { "x" | "cx" | "width" | "rx" | "x1" | "x2" | "dx" | "refX" | "fx" => self.vp.0, "y" | "cy" | "height" | "ry" | "y1" | "y2" | "dy" | "refY" | "fy" => self.vp.1, _ => self.diag() };
        unit(x.attribute(k)?, base, em(c))
    }
    fn paint(&mut self, v: &str, css: &Css, bb: Rect) -> Option<Paint> {
        let v = v.trim();
        if v == "none" || v.starts_with("context-") { return None }
        if v.eq_ignore_ascii_case("currentcolor") {
            return Some(Paint::Solid(css.get("color").and_then(|c| parse_css(c)).unwrap_or(Color::black())));
        }
        if let Some(id) = url(v) {
            let g = self.ids.get(id).copied().filter(|g| matches!(g.tag_name().name(), "pattern" | "linearGradient" | "radialGradient" | "conicGradient" | "meshgradient" | "hatch"));
            // riferimento mancante: vale il colore di riserva scritto dopo, se c'è
            let Some(g) = g else { let after = v[v.find(')')? + 1..].trim().to_string(); return if after.is_empty() { None } else { self.paint(&after, css, bb) } };
            let p = if g.tag_name().name() == "pattern" { self.pattern(g, bb) } else { self.gradient(g, bb) };
            let after = v[v.find(')')? + 1..].trim().to_string();
            return if p.is_none() && !after.is_empty() { self.paint(&after, css, bb) } else { p };
        }
        parse_css(v).map(Paint::Solid)
    }
    fn pattern(&mut self, g: X<'a, 'i>, bb: Rect) -> Option<Paint> {
        let mut chain = vec![g];
        while let Some(n) = href(*chain.last().unwrap()).and_then(|h| self.ids.get(h.trim_start_matches('#'))) {
            if chain.len() > 12 { break }
            chain.push(*n);
        }
        let at = |k: &str| chain.iter().find_map(|c| c.attribute(k));
        let user = at("patternUnits") == Some("userSpaceOnUse");
        let boxed = at("patternContentUnits") == Some("objectBoundingBox");
        let vb = at("viewBox").map(numbers).filter(|v| v.len() == 4 && v[2] > 0. && v[3] > 0.);
        let par = at("preserveAspectRatio").map(str::to_string);
        let key = (!user || boxed).then_some(bb);
        if let Some(s) = self.seen.iter().find(|s| s.0 == g.id() && s.1 == key) { return Some(s.2.clone()) }
        // un motivo che usa sé stesso
        if self.busy.contains(&g.id()) { return None }
        let vp = self.vp;
        let f = |k: &str, o: f64, s: f64| { let v = at(k).map(|v| len(v, if !user { 1. } else if matches!(k, "x" | "width") { vp.0 } else { vp.1 })).unwrap_or(0.); if user { v } else { o + v * s } };
        let (x, y, w, h) = (f("x", bb.x0, bb.width()), f("y", bb.y0, bb.height()), f("width", 0., bb.width()), f("height", 0., bb.height()));
        if !(w > 0. && h > 0.) { return None }
        let inner = match vb {
            Some(v) => fit(par.as_deref(), [v[0], v[1], v[2], v[3]], w, h).0,
            // il contenuto parte dall'angolo della mattonella
            None if boxed => Affine::scale_non_uniform(bb.width(), bb.height()),
            None => Affine::IDENTITY,
        };
        let holder = chain.iter().find(|c| c.children().any(|k| k.is_element())).copied()?;
        let css = self.css_at(holder);
        self.busy.push(g.id());
        let mut nodes: Vec<Arc<Node>> = holder.children().filter_map(|c| self.node(c, &css, 3)).map(|mut n| { n.xf = inner * n.xf; Arc::new(n) }).collect();
        self.busy.pop();
        let tile = Rect::new(0., 0., w, h);
        let d = Doc::new(w, h);
        // in SVG ciò che esce dalla mattonella è tagliato
        if at("style").is_none_or(|s| !s.contains("visible")) && nodes.iter().any(|n| { let r = n.xf.transform_rect_bbox(crate::scene::local_bounds(&d, n)); r.x0 < -1e-6 || r.y0 < -1e-6 || r.x1 > w * (1. + 1e-9) + 1e-6 || r.y1 > h * (1. + 1e-9) + 1e-6 }) {
            nodes.push(Arc::new(Node::new(tr("ui.pattern"), Kind::Rect { x: tile.x0, y: tile.y0, w, h, r: 0. }, vec![])));
            let mut n = Node::group(tr("ui.pattern"), nodes, false);
            if let Kind::Group { clip, .. } = &mut n.kind { *clip = true }
            nodes = vec![Arc::new(n)];
        }
        let id = new_id();
        let name = g.attribute("data-nome").or(g.attribute("id")).unwrap_or(tr("ui.pattern")).to_string();
        self.pats.push(Pattern { id, name, w, h, nodes });
        let p = Paint::Pattern { id, xf: sound(transform(at("patternTransform").unwrap_or(""))) * Affine::translate((x, y)), fixed: false };
        self.seen.push((g.id(), key, p.clone()));
        Some(p)
    }
    fn gradient(&mut self, g: X<'a, 'i>, bb: Rect) -> Option<Paint> {
        let kind = match g.tag_name().name() {
            "linearGradient" => GradKind::Linear,
            "radialGradient" => GradKind::Radial,
            t => {
                self.warn.push(trf("ui.fill_not_supported_replaced_with_gray", &[t.to_string()]));
                return Some(Paint::Solid(Color::rgb(0.6, 0.6, 0.6)));
            }
        };
        let mut chain = vec![g];
        while let Some(n) = href(*chain.last().unwrap()).and_then(|h| self.ids.get(h.trim_start_matches('#'))) {
            if chain.len() > 12 {
                break;
            }
            if !n.tag_name().name().ends_with("Gradient") { break }
            chain.push(*n);
        }
        // coordinate solo da gradienti dello stesso tipo
        let at = |k: &str| chain.iter().filter(|c| c.tag_name() == g.tag_name() || k.len() > 2).find_map(|c| c.attribute(k));
        let user = at("gradientUnits") == Some("userSpaceOnUse");
        let (vp, dg) = (self.vp, self.diag());
        let f = |k: &str, d: f64| at(k).map(|v| len(v, if !user { 1. } else { match k { "x1" | "x2" | "cx" | "fx" => vp.0, "y1" | "y2" | "cy" | "fy" => vp.1, _ => dg } })).unwrap_or(d);
        let mut m = sound(transform(at("gradientTransform").unwrap_or("")));
        // una linea dritta non ha un riquadro in cui stendere il gradiente
        if !user && (bb.width() <= 0. || bb.height() <= 0.) { return None }
        if !user {
            m = Affine::new([bb.width(), 0., 0., bb.height(), bb.x0, bb.y0]) * m;
        }
        let (p0, p1) = if kind == GradKind::Linear {
            (Point::new(f("x1", 0.), f("y1", 0.)), Point::new(f("x2", if user { vp.0 } else { 1. }), f("y2", 0.)))
        } else {
            let z = if user { (vp.0 / 2., vp.1 / 2., dg / 2.) } else { (0.5, 0.5, 0.5) };
            let c = Point::new(f("cx", z.0), f("cy", z.1));
            (c, c + Vec2::new(f("r", z.2).max(0.), 0.))
        };
        let holder = chain.iter().find(|c| c.children().any(|s| s.has_tag_name("stop")) || c.children().any(|s| s.tag_name().name() == "stop"))?;
        let mut stops: Vec<Stop> = vec![];
        for s in holder.children().filter(|s| s.tag_name().name() == "stop") {
            let c = self.css_at(s);
            let mut col = c.get("stop-color").and_then(|v| if v.eq_ignore_ascii_case("currentcolor") { c.get("color").and_then(|v| parse_css(v)) } else { parse_css(v) }).unwrap_or(Color::black());
            col.a *= c.get("stop-opacity").map(|v| len(v, 1.) as f32).unwrap_or(1.);
            let t = (len(s.attribute("offset").unwrap_or("0"), 1.) as f32).clamp(0., 1.).max(stops.last().map_or(0., |s| s.t));
            stops.push(Stop { t, color: col });
        }
        if stops.is_empty() { return None }
        if stops.len() == 1 || (p1 - p0).hypot() < 1e-12 {
            return stops.pop().map(|s| Paint::Solid(s.color));
        }
        let spread = match at("spreadMethod") { Some("repeat") => Spread::Repeat, Some("reflect") => Spread::Reflect, _ => Spread::Pad };
        // il fuoco, in raggi dal centro
        let focus = if kind == GradKind::Radial { inside((Point::new(f("fx", p0.x), f("fy", p0.y)) - p0) / (p1.x - p0.x)) } else { Vec2::ZERO };
        let mut p = Paint::Grad { kind, stops, p0, p1, ratio: 1., spread, focus };
        if kind == GradKind::Linear {
            // con scale non uniformi le isolinee restano perpendicolari nello spazio d'origine
            let d = p1 - p0;
            let (a, n) = (m * p0, (m * (p0 + Vec2::new(-d.y, d.x)) - m * p0));
            let e = m * p1;
            let n = if n.hypot() > 1e-9 { n.normalize() } else { Vec2::ZERO };
            let v = e - a;
            if let Paint::Grad { p0, p1, .. } = &mut p {
                (*p0, *p1) = (a, a + (v - n * v.dot(n)));
            }
        } else {
            p.transform(m);
        }
        Some(p)
    }
    fn style(&mut self, c: &Css, bb: Rect) -> Style {
        let mut o = vec![];
        let op = |k: &str| c.get(k).map(|v| len(v, 1.) as f32).unwrap_or(1.).clamp(0., 1.);
        let line = |s: &Self, k: &str, d: f64| c.get(k).and_then(|v| unit(v, s.diag(), em(c))).unwrap_or(d);
        if let Some(p) = self.paint(c.get("fill").map(|s| s.as_str()).unwrap_or("black"), c, bb) {
            let mut f = AppItem::fill(p);
            f.opacity = op("fill-opacity");
            if let Look::Fill { evenodd, .. } = &mut f.look {
                *evenodd = c.get("fill-rule").is_some_and(|v| v == "evenodd");
            }
            o.push(f);
        }
        if let Some(p) = c.get("stroke").cloned().and_then(|v| self.paint(&v, c, bb)) {
            let mut s = Stroke::new(Color::black(), line(self, "stroke-width", 1.));
            s.paint = p;
            s.cap = match c.get("stroke-linecap").map(|s| s.as_str()) { Some("round") => Cap::Round, Some("square") => Cap::Square, _ => Cap::Butt };
            s.join = match c.get("stroke-linejoin").map(|s| s.as_str()) { Some("round") => Join::Round, Some("bevel") => Join::Bevel, _ => Join::Miter };
            s.miter = line(self, "stroke-miterlimit", 4.);
            // sotto 1 il valore non è ammesso
            if s.miter < 1. { s.miter = 4. }
            let d: Vec<f64> = c.get("stroke-dasharray").map(|d| d.split([' ', ',', '\t', '\n']).filter(|v| !v.is_empty()).filter_map(|v| unit(v, self.diag(), em(c))).collect()).unwrap_or_default();
            if d.iter().all(|v| *v >= 0.) && d.iter().sum::<f64>() > 1e-9 { s.dash = d }
            if s.dash.len() % 2 == 1 {
                s.dash.extend(s.dash.clone());
            }
            s.dash_off = line(self, "stroke-dashoffset", 0.);
            if s.width > 0. {
                let mut a = AppItem::stroke(s);
                a.opacity = op("stroke-opacity");
                o.push(a);
            }
        }
        if o.len() == 2 && c.get("paint-order").and_then(|p| { let a = |k| p.find(k).unwrap_or(99); (a("stroke") < a("fill") && !p.starts_with("markers fill")).then_some(()) }).is_some() { o.swap(0, 1) }
        o
    }
    /// Punte e simboli lungo il tracciato, come oggetti veri.
    fn markers(&mut self, b: &BezPath, c: &Css, depth: u32) -> Vec<Arc<Node>> {
        if !["marker-start", "marker-mid", "marker-end"].iter().any(|k| c.get(*k).is_some_and(|v| url(v).is_some())) { return vec![] }
        // vertici con le direzioni di arrivo e di partenza
        let mut v: Vec<(Point, Option<Vec2>, Option<Vec2>)> = vec![];
        let dir = |s: &PathSeg, end: bool| {
            let s = s.to_cubic();
            let (a, d) = if end { (s.p3, [s.p2, s.p1, s.p0]) } else { (s.p0, [s.p1, s.p2, s.p3]) };
            d.iter().map(|q| if end { a - *q } else { *q - a }).find(|d| d.hypot() > 1e-9)
        };
        let mut start = Point::ZERO;
        let mut first = 0;
        for (i, e) in b.elements().iter().enumerate() {
            if let PathEl::MoveTo(p) = e { start = *p; first = v.len(); v.push((*p, None, None)); continue }
            let Some(s) = b.get_seg(i).or(matches!(e, PathEl::ClosePath).then(|| PathSeg::Line(kurbo::Line::new(v.last().map_or(start, |v| v.0), start)))) else { continue };
            let (o, a) = (dir(&s, false), dir(&s, true));
            if let Some(l) = v.last_mut() { l.2 = o }
            v.push((s.end(), a, None));
            if matches!(e, PathEl::ClosePath) { let n = v.len() - 1; let (out, inn) = (v[first].2, v[n].1); v[n].2 = out; v[first].1 = inn }
        }
        if v.is_empty() { return vec![] }
        let w = c.get("stroke-width").and_then(|v| unit(v, self.diag(), em(c))).unwrap_or(1.);
        let n = v.len();
        let mut out = vec![];
        let mut one = |s: &mut Self, k: &str, at: usize| {
            let Some(m) = c.get(k).and_then(|v| url(v)).and_then(|i| s.ids.get(i)).copied().filter(|m| m.tag_name().name() == "marker") else { return };
            if s.busy.contains(&m.id()) { return }
            let mc = s.css_at(m);
            let (mw, mh) = (s.size(m, "markerWidth", &mc).unwrap_or(3.), s.size(m, "markerHeight", &mc).unwrap_or(3.));
            if mw <= 0. || mh <= 0. { return }
            let (p, a, o) = v[at];
            let ang = match m.attribute("orient") {
                Some(t) if t.starts_with("auto") => {
                    let d = match (a, o) { (Some(a), Some(o)) => { let d = a.normalize() + o.normalize(); if d.hypot() < 1e-9 { a } else { d } } (a, o) => a.or(o).unwrap_or(Vec2::new(1., 0.)) };
                    d.angle() + if t == "auto-start-reverse" && k == "marker-start" { std::f64::consts::PI } else { 0. }
                }
                Some(t) => { let v = numbers(t).first().copied().unwrap_or(0.); if t.ends_with("rad") && !t.ends_with("grad") { v } else if t.ends_with("grad") { v * std::f64::consts::PI / 200. } else if t.ends_with("turn") { v * std::f64::consts::TAU } else { v.to_radians() } }
                None => 0.,
            };
            let unit_ = if m.attribute("markerUnits") == Some("userSpaceOnUse") { 1. } else { w };
            if unit_ <= 1e-9 { return }
            let vb = view_box(m);
            let f = vb.map_or(Affine::IDENTITY, |v| fit(m.attribute("preserveAspectRatio"), v, mw, mh).0);
            let r = f * Point::new(s.size(m, "refX", &mc).unwrap_or(0.), s.size(m, "refY", &mc).unwrap_or(0.));
            s.busy.push(m.id());
            let vp = std::mem::replace(&mut s.vp, vb.map_or((mw, mh), |v| (v[2], v[3])));
            let kids: Vec<Arc<Node>> = m.children().filter_map(|k| s.node(k, &mc, depth + 1)).map(Arc::new).collect();
            s.vp = vp;
            s.busy.pop();
            if kids.is_empty() { return }
            let mut g = Node::group(tr("ui.tip"), kids, false);
            g.xf = f;
            let mut g = if mc.get("overflow").is_some_and(|o| o == "visible" || o == "auto") { g } else { boxed(g, Rect::new(0., 0., mw, mh)) };
            g.xf = Affine::translate(p.to_vec2()) * Affine::rotate(ang) * Affine::scale(unit_) * Affine::translate(-r.to_vec2()) * g.xf;
            out.push(Arc::new(g));
        };
        one(self, "marker-start", 0);
        for i in 1..n.saturating_sub(1) { one(self, "marker-mid", i) }
        one(self, "marker-end", n - 1);
        out
    }
    /// Figli di un elemento con un proprio riquadro: <svg> annidato o <symbol>.
    fn viewport(&mut self, x: X<'a, 'i>, c: &Css, w: f64, h: f64, depth: u32) -> Option<Node> {
        if w <= 0. || h <= 0. { return None }
        let vb = view_box(x);
        let was = std::mem::replace(&mut self.vp, vb.map_or((w, h), |v| (v[2], v[3])));
        let kids: Vec<Arc<Node>> = x.children().filter_map(|k| self.node(k, c, depth + 1)).map(Arc::new).collect();
        self.vp = was;
        let mut g = Node::group("g", kids, false);
        if let Some(v) = vb { g.xf = fit(x.attribute("preserveAspectRatio"), v, w, h).0 }
        Some(if c.get("overflow").is_some_and(|o| o == "visible" || o == "auto") { g } else { boxed(g, Rect::new(0., 0., w, h)) })
    }
    /// Area coperta da un oggetto, per ritagli e maschere. `ink`: conta quanto è chiaro (maschere), altrimenti la sola forma.
    fn area(&self, n: &Node, a: Affine, ink: Option<&mut (geom::Poly, bool)>, out: &mut Vec<BezPath>) {
        if !n.visible { return }
        let m = a * n.xf;
        if let Some(c) = n.children() {
            if n.is_clip() && c.len() > 1 {
                let (mut x, mut y) = (vec![], vec![]);
                self.area(c.last().unwrap(), m, None, &mut y);
                let y = geom::to_poly(&y.into_iter().flatten().collect(), false);
                match ink {
                    Some(k) => { let mut one = (vec![], k.1); c[..c.len() - 1].iter().for_each(|n| self.area(n, m, Some(&mut one), &mut x)); k.0 = geom::boolean(&k.0, &geom::boolean(&one.0, &y, Op::Intersect), Op::Union); k.1 = one.1 }
                    None => { c[..c.len() - 1].iter().for_each(|n| self.area(n, m, None, &mut x)); out.push(geom::refit(&geom::boolean(&geom::to_poly(&x.into_iter().flatten().collect(), false), &y, Op::Intersect))) }
                }
            } else {
                let mut ink = ink;
                c.iter().for_each(|n| self.area(n, m, ink.as_deref_mut(), out));
            }
            return;
        }
        let d = Doc::new(1., 1.);
        let Some(b) = crate::scene::node_path(&d, n) else { return };
        let Some(k) = ink else { return out.push(m * b) };
        let mut lay = |p: geom::Poly, lum: f32, sure: bool| {
            if !sure { k.1 = false }
            k.0 = geom::boolean(&k.0, &p, if lum >= 0.5 { Op::Union } else { Op::Difference });
        };
        if matches!(n.kind, Kind::Image(_)) { return lay(geom::to_poly(&(m * b), false), 1., false) }
        for s in n.style.iter().filter(|s| s.visible) {
            // di una sfumatura conta il punto più chiaro
            let mut p = s.paint().clone();
            let solid = matches!(p, Paint::Solid(_));
            let c = if matches!(p, Paint::Pattern { .. }) { Color::white() } else { p.colors_mut().iter().flat_map(|c| [(**c).clone()]).max_by(|a, b| light(a).total_cmp(&light(b))).unwrap_or(Color::black()) };
            let v = crate::color::to_rgba(&c);
            let al = v[3] * s.opacity * n.opacity;
            let lum = if solid { 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2] } else { light(&c) };
            if al < 0.02 { continue }
            let sure = matches!(s.paint(), Paint::Solid(_)) && al > 0.95 && !(0.05..0.95).contains(&lum);
            match &s.look {
                Look::Fill { evenodd, .. } => lay(geom::to_poly(&(m * b.clone()), *evenodd), if solid { lum * al } else if lum * al > 0.05 { 1. } else { 0. }, sure),
                Look::Stroke(w) => lay(geom::to_poly(&(m * geom::stroke_outline(&b, w, 0.05)), false), if solid { lum * al } else if lum * al > 0.05 { 1. } else { 0. }, sure),
            }
        }
    }
    /// Sagoma di un <clipPath> nelle coordinate di chi lo usa. None: il ritaglio non è valido e l'oggetto non si vede.
    fn clip_shape(&mut self, cp: X<'a, 'i>, bb: Rect) -> Option<BezPath> {
        if self.busy.contains(&cp.id()) { self.looped = true; return None }
        let mut m = transform(cp.attribute("transform").unwrap_or(""));
        if cp.attribute("clipPathUnits") == Some("objectBoundingBox") {
            if bb.width() <= 0. || bb.height() <= 0. { return None }
            // prima si stende nel riquadro, poi si trasforma
            m = Affine::new([bb.width(), 0., 0., bb.height(), bb.x0, bb.y0]);
            m = transform(cp.attribute("transform").unwrap_or("")) * m;
        }
        self.busy.push(cp.id());
        let css = self.css_at(cp);
        let mut parts: Vec<BezPath> = vec![];
        for k in cp.children().filter(|k| k.is_element()) {
            // un <g> qui non è ammesso
            if !matches!(k.tag_name().name(), "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "text" | "use") { continue }
            let Some(n) = self.node(k, &css, 2) else { continue };
            let rule = |x: X, c: &Css| c.get("clip-rule").is_some_and(|v| v == "evenodd") && x.is_element();
            let own = self.css(k, &css);
            let odd = if k.tag_name().name() == "use" { href(k).and_then(|h| self.ids.get(h.trim_start_matches('#'))).is_some_and(|t| rule(*t, &self.css(*t, &own))) } else { rule(k, &own) };
            let mut v = vec![];
            self.area(&n, m, None, &mut v);
            let b: BezPath = v.into_iter().flatten().collect();
            if b.elements().is_empty() { continue }
            parts.push(if odd { geom::refit(&geom::to_poly(&b, true)) } else { b });
        }
        // un ritaglio può essere a sua volta ritagliato
        let more = css.get("clip-path").and_then(|v| url(v)).and_then(|i| self.ids.get(i)).copied().filter(|c| c.tag_name().name() == "clipPath").map(|c| self.clip_shape(c, bb));
        self.busy.pop();
        let o = join(parts)?;
        match more { Some(m) => Some(geom::bool_path(&o, &m?, Op::Intersect)), None => Some(o) }
    }
    /// Riquadro fuori dal quale una maschera nasconde tutto.
    fn mask_box(&self, k: X<'a, 'i>, bb: Rect, css: &Css) -> Option<Rect> {
        let obj = |a: &str, d: bool| k.attribute(a).map_or(d, |v| v == "objectBoundingBox");
        if (bb.width() <= 0. || bb.height() <= 0.) && obj("maskUnits", true) { return None }
        let g = |s: &Self, a: &str, d: f64| match (obj("maskUnits", true), a) {
            (true, "x") => bb.x0 + k.attribute(a).map_or(d, |v| len(v, 1.)) * bb.width(), (true, "y") => bb.y0 + k.attribute(a).map_or(d, |v| len(v, 1.)) * bb.height(),
            (true, "width") => k.attribute(a).map_or(d, |v| len(v, 1.)) * bb.width(), (true, _) => k.attribute(a).map_or(d, |v| len(v, 1.)) * bb.height(),
            _ => s.size(k, a, css).unwrap_or(if matches!(a, "x" | "width") { d * s.vp.0 } else { d * s.vp.1 }),
        };
        let (x, y, w, h) = (g(self, "x", -0.1), g(self, "y", -0.1), g(self, "width", 1.2), g(self, "height", 1.2));
        if w <= 0. || h <= 0. { return None }
        Some(Rect::new(x, y, x + w, y + h))
    }
    /// Una maschera di soli bianchi e neri è un ritaglio; con le sfumature lo diventa per approssimazione.
    fn mask_shape(&mut self, k: X<'a, 'i>, bb: Rect) -> Option<BezPath> {
        if self.busy.contains(&k.id()) { self.looped = true; return None }
        let css = self.css_at(k);
        let area = self.mask_box(k, bb, &css)?;
        let m = if k.attribute("maskContentUnits") == Some("objectBoundingBox") { Affine::new([bb.width(), 0., 0., bb.height(), bb.x0, bb.y0]) } else { Affine::IDENTITY };
        self.busy.push(k.id());
        let kids: Vec<Node> = k.children().filter_map(|c| self.node(c, &css, 2)).collect();
        self.busy.pop();
        let mut ink = (vec![], true);
        if css.get("mask-type").or(k.attribute("mask-type").map(str::to_string).as_ref()).is_some_and(|v| v == "alpha") {
            let mut v = vec![];
            kids.iter().for_each(|n| self.area(n, m, None, &mut v));
            ink.0 = geom::to_poly(&join(v)?, false);
        } else { kids.iter().for_each(|n| self.area(n, m, Some(&mut ink), &mut vec![])) }
        if !ink.1 { self.warn.push(tr("ui.mask_approximated").into()) }
        let p = geom::boolean(&ink.0, &geom::to_poly(&area.to_path(0.1), false), Op::Intersect);
        (!p.is_empty()).then(|| geom::refit(&p))
    }
    fn node(&mut self, x: X<'a, 'i>, parent: &Css, depth: u32) -> Option<Node> {
        if !x.is_element() || depth > DEEP || x.tag_name().namespace().is_some_and(|n| n != "http://www.w3.org/2000/svg") {
            return None;
        }
        if self.left == 0 { self.warn.push(tr("ui.too_many_objects").into()); return None }
        self.left -= 1;
        let tag = x.tag_name().name();
        if matches!(tag, "defs" | "symbol" | "clipPath" | "mask" | "marker" | "pattern" | "linearGradient" | "radialGradient" | "filter" | "style" | "metadata" | "title" | "desc" | "script" | "namedview" | "solidColor" | "set" | "animate" | "animateTransform" | "animateMotion" | "animateColor" | "cursor" | "view" | "font" | "font-face" | "hatch" | "meshgradient") {
            return None;
        }
        let c = self.css(x, parent);
        let get = |s: &Self, k: &str| s.size(x, k, &c);
        let at = { let (vp, dg, em) = (self.vp, self.diag(), em(&c)); move |k: &str| x.attribute(k).and_then(|v| unit(v, match k { "x" | "cx" | "width" | "rx" | "x1" | "x2" => vp.0, "y" | "cy" | "height" | "ry" | "y1" | "y2" => vp.1, _ => dg }, em)).unwrap_or(0.) };
        let kind = match tag {
            "svg" => {
                let (w, h) = (get(self, "width").unwrap_or(self.vp.0), get(self, "height").unwrap_or(self.vp.1));
                let mut n = self.viewport(x, &c, w, h, depth)?;
                n.xf = Affine::translate((at("x"), at("y"))) * n.xf;
                return self.finish(n, x, &c);
            }
            "switch" => {
                // il primo figlio adatto a questa lingua
                let here = crate::i18n::current();
                let ok = |k: &X| k.is_element() && !k.has_attribute("requiredExtensions") && k.attribute("systemLanguage").is_none_or(|l| l.split(',').any(|l| { let l = l.trim(); l == here || l == "en" || l.starts_with(&format!("{here}-")) || l.starts_with("en-") }));
                let k = x.children().find(|k| ok(k) && !matches!(k.tag_name().name(), "foreignObject" | "title" | "desc"))?;
                Kind::Group { children: vec![Arc::new(self.node(k, &c, depth + 1)?)], layer: false, clip: false, layout: None }
            }
            "g" | "a" => {
                let ch: Vec<Arc<Node>> = x.children().filter_map(|k| self.node(k, &c, depth + 1)).map(Arc::new).collect();
                Kind::Group { children: ch, layer: x.attributes().any(|a| a.name() == "groupmode" && a.value() == "layer"), clip: false, layout: None }
            }
            "use" => {
                let t = *self.ids.get(href(x)?.trim().trim_start_matches('#'))?;
                // un riferimento che torna su sé stesso non finirebbe mai
                if self.busy.contains(&t.id()) || x.ancestors().any(|a| a.id() == t.id()) { return None }
                self.busy.push(t.id());
                let n = if matches!(t.tag_name().name(), "svg" | "symbol") {
                    let tc = self.css(t, &c);
                    let (w, h) = (get(self, "width").or(self.size(t, "width", &tc)).unwrap_or(self.vp.0), get(self, "height").or(self.size(t, "height", &tc)).unwrap_or(self.vp.1));
                    let at = |k: &str| self.size(t, k, &tc).unwrap_or(0.);
                    let by = Affine::translate((at("x"), at("y")));
                    self.viewport(t, &tc, w, h, depth + 1).and_then(|mut n| { n.xf = by * n.xf; self.finish(n, t, &tc) })
                } else { self.node(t, &c, depth + 1) };
                self.busy.pop();
                let mut n = n?;
                n.xf = Affine::translate((at("x"), at("y"))) * n.xf;
                Kind::Group { children: vec![Arc::new(n)], layer: false, clip: false, layout: None }
            }
            "path" => Kind::Path(bez_to_subs(&parse_path(x.attribute("d")?))),
            "rect" => {
                let (w, h) = (at("width"), at("height"));
                if w <= 0. || h <= 0. {
                    return None;
                }
                let (rx, ry) = (get(self, "rx").filter(|v| *v >= 0.), get(self, "ry").filter(|v| *v >= 0.));
                let (rx, ry) = (rx.or(ry).unwrap_or(0.).min(w / 2.), ry.or(rx).unwrap_or(0.).min(h / 2.));
                if (rx - ry).abs() < 1e-9 * w.max(h) || rx == 0. || ry == 0. { Kind::Rect { x: at("x"), y: at("y"), w, h, r: if rx == 0. || ry == 0. { 0. } else { rx } } } else {
                    // angoli ellittici: un rettangolo coi raggi uguali, poi schiacciato
                    let b = round_rect(Rect::new(0., 0., w / rx, h / ry), 1., 1e-4);
                    Kind::Path(bez_to_subs(&(Affine::translate((at("x"), at("y"))) * Affine::scale_non_uniform(rx, ry) * b)))
                }
            }
            "circle" => { if at("r") <= 0. { return None } Kind::Ellipse { cx: at("cx"), cy: at("cy"), rx: at("r"), ry: at("r"), arc: None } }
            "ellipse" => {
                let (rx, ry) = (get(self, "rx").filter(|v| *v >= 0.), get(self, "ry").filter(|v| *v >= 0.));
                let (rx, ry) = (rx.or(ry)?, ry.or(rx)?);
                if rx <= 0. || ry <= 0. { return None }
                Kind::Ellipse { cx: at("cx"), cy: at("cy"), rx, ry, arc: None }
            }
            "line" => Kind::Path(vec![SubPath { nodes: vec![PNode::corner(Point::new(at("x1"), at("y1"))), PNode::corner(Point::new(at("x2"), at("y2")))], closed: false }]),
            "polyline" | "polygon" => {
                let p = numbers(x.attribute("points")?);
                if p.len() < 4 { return None }
                Kind::Path(vec![SubPath { nodes: p.chunks_exact(2).map(|p| PNode::corner(Point::new(p[0], p[1]))).collect(), closed: tag == "polygon" }])
            }
            "image" => return self.image(x, &c, depth),
            "text" => return self.text(x, &c),
            _ => {
                self.warn.push(trf("ui.element_not_supported", &[tag.to_string()]));
                return None;
            }
        };
        let mut n = Node::new(tag, kind, vec![]);
        if !matches!(n.kind, Kind::Group { .. }) {
            let b = n.base_path()?;
            if b.elements().is_empty() {
                return None;
            }
            if b.elements().len() < 2 && c.get("stroke-linecap").is_none_or(|v| v == "butt") { return None }
            n.style = self.style(&c, path_bbox(&b));
            // `pathLength`: i tratti sono misurati su una lunghezza dichiarata, non su quella vera
            if let Some(z) = x.attribute("pathLength").and_then(|v| unit(v, 0., 16.)).filter(|v| *v > 0.) {
                let k = b.segments().map(|s| kurbo::ParamCurveArclen::arclen(&s, 1e-3)).sum::<f64>() / z;
                for s in &mut n.style { if let Look::Stroke(s) = &mut s.look { s.dash.iter_mut().for_each(|d| *d *= k); s.dash_off *= k } }
            }
            // la visibilità si eredita ma un figlio può tornare visibile: si applica solo a chi si disegna
            n.visible = c.get("visibility").is_none_or(|v| v == "visible");
            let tips = if matches!(tag, "path" | "line" | "polyline" | "polygon") && n.visible { self.markers(&b, &c, depth) } else { vec![] };
            crate::ops::seal(&mut n, true);
            if !tips.is_empty() {
                n.name = tr("ui.path").into();
                n = Node::new(tag, Kind::Group { children: std::iter::once(Arc::new(n)).chain(tips).collect(), layer: false, clip: false, layout: None }, vec![]);
            }
        }
        self.finish(n, x, &c)
    }
    /// Maschera di un solo oggetto uniforme o sfumato (riflessi, dissolvenze): la trasparenza passa nei colori di chi la usa.
    /// None: non è questo il caso. Some(Some(sagoma)): serve anche il ritaglio, perché la maschera non copre tutto.
    fn fade(&mut self, k: X<'a, 'i>, bb: Rect, t: Affine, n: &mut Node) -> Option<Option<BezPath>> {
        fn flat(n: &Node) -> bool { match &n.kind { Kind::Group { children, .. } => children.iter().all(|c| flat(c)), Kind::Image(_) | Kind::Net(_) | Kind::Blend { .. } => false, _ => n.styles().iter().flat_map(|s| s.iter()).all(|s| matches!(s.paint(), Paint::Solid(_))) } }
        if self.busy.contains(&k.id()) || bb.width() <= 0. || bb.height() <= 0. { return None }
        let css = self.css_at(k);
        if css.contains_key("mask") || css.contains_key("clip-path") { return None }
        let alpha = css.get("mask-type").map(|s| s.as_str()).or(k.attribute("mask-type")) == Some("alpha");
        let m = if k.attribute("maskContentUnits") == Some("objectBoundingBox") { Affine::new([bb.width(), 0., 0., bb.height(), bb.x0, bb.y0]) } else { Affine::IDENTITY };
        let (left, was) = (self.warn.len(), self.looped);
        self.busy.push(k.id());
        let kids: Vec<Node> = k.children().filter_map(|c| self.node(c, &css, 2)).collect();
        self.busy.pop();
        self.warn.truncate(left);
        if self.looped != was { return None }
        let [one] = &kids[..] else { return None };
        let mut one = one.clone();
        while let Kind::Group { children, clip: false, .. } = &one.kind { if children.len() != 1 { return None } let mut c = (*children[0]).clone(); c.xf = one.xf * c.xf; c.opacity *= one.opacity; one = c }
        let ([item], Some(b), true) = (&one.style[..], one.base_path(), one.visible) else { return None };
        let Look::Fill { .. } = &item.look else { return None };
        let weight = |c: &Color| if alpha { crate::color::to_rgba(c)[3] } else { light(c) };
        let how = item.opacity * one.opacity;
        let mut p = item.paint().clone();
        match &mut p {
            Paint::Solid(c) => { let w = weight(c) * how; if w > 0.98 || w < 0.02 { return None } n.opacity *= w; }
            Paint::Grad { .. } if !flat(n) => return None,
            Paint::Grad { stops, .. } => {
                // luminosità per trasparenza non varia in linea retta: servono tappe intermedie
                let mut v: Vec<Stop> = vec![];
                for w in stops.windows(2) { for i in 0..8 { let f = i as f32 / 8.; v.push(Stop { t: w[0].t + (w[1].t - w[0].t) * f, color: w[0].color.lerp(&w[1].color, f) }) } }
                v.extend(stops.last().cloned());
                v.iter_mut().for_each(|s| { let a = weight(&s.color) * how; s.color = Color::white(); s.color.a = a });
                *stops = v;
            }
            _ => return None,
        }
        let grad = matches!(p, Paint::Grad { .. });
        p.transform(t * m * one.xf);
        fn apply(n: &mut Node, a: Affine, p: &Paint) {
            let a = a * n.xf;
            if a.determinant().abs() < 1e-12 { return }
            if let Some(c) = n.children_mut() { return c.iter_mut().for_each(|c| apply(Arc::make_mut(c), a, p)) }
            for s in n.styles_mut().into_iter().flatten() {
                let Paint::Solid(c) = s.paint().clone() else { continue };
                let mut q = p.clone();
                q.transform(a.inverse());
                if let Paint::Grad { stops, .. } = &mut q { stops.iter_mut().for_each(|s| s.color = Color { a: s.color.a * c.a, ..c.clone() }) }
                *s.paint_mut() = q;
            }
        }
        if grad { apply(n, Affine::IDENTITY, &p) }
        let cover = m * one.xf * b;
        let e = bb.width().max(bb.height()) * 0.02;
        let all = bb.inflate(-e, -e).to_path(0.1).elements().iter().filter_map(|e| e.end_point()).all(|p| cover.winding(p) != 0) && !k.has_attribute("x") && !k.has_attribute("width");
        if all { return Some(None) }
        // il riquadro della maschera taglia anche il suo contenuto
        self.mask_box(k, bb, &css).map(|r| Some(geom::bool_path(&cover, &r.to_path(0.1), Op::Intersect)))
    }
    fn image(&mut self, x: X<'a, 'i>, c: &Css, depth: u32) -> Option<Node> {
        let h = href(x)?.trim();
        let b = if let Some(d) = h.strip_prefix("data:") {
            let (head, body) = d.split_once(',')?;
            if head.contains("base64") { STANDARD.decode(percent(body).iter().filter(|c| !c.is_ascii_whitespace()).copied().collect::<Vec<u8>>()).ok() } else { Some(percent(body)) }
        } else {
            // un file accanto al documento; mai un indirizzo di rete
            let p = String::from_utf8_lossy(&percent(h.trim_start_matches("file://"))).to_string();
            (!h.starts_with("http")).then(|| self.dir.as_ref().and_then(|d| std::fs::read(d.join(p)).ok())).flatten()
        };
        let Some(b) = b else {
            self.warn.push(tr("ui.image_linked_to_an_external_file_not").into());
            return None;
        };
        let par = x.attribute("preserveAspectRatio");
        let (pw, ph) = (self.size(x, "width", c).filter(|v| *v > 0.), self.size(x, "height", c).filter(|v| *v > 0.));
        let place = |iw: f64, ih: f64| {
            let (w, h) = match (pw, ph) { (Some(w), Some(h)) => (w, h), (Some(w), None) => (w, w * ih / iw), (None, Some(h)) => (h * iw / ih, h), _ => (iw, ih) };
            let (f, over) = fit(par, [0., 0., iw, ih], w, h);
            (f, over, Rect::new(0., 0., w, h))
        };
        let (mut n, f, over, r) = if let Ok(n) = image_node(b.clone()) {
            let Kind::Image(i) = &n.kind else { return None };
            let (f, over, r) = place(i.w as f64, i.h as f64);
            (n, f, over, r)
        } else {
            // un SVG dentro l'altro
            if depth > 8 || self.busy.len() > 40 { return None }
            let s = decode(&unzip(b));
            let Ok((d, w)) = import_in(&s, self.dir.as_deref(), depth + 1) else { self.warn.push(tr("ui.image_linked_to_an_external_file_not").into()); return None };
            self.warn.extend(w);
            self.pats.extend(d.patterns.iter().cloned());
            let z = d.boards[0].rect;
            let (f, _, r) = place(z.width(), z.height());
            (Node::group(tr("ui.image"), d.layers.iter().map(|l| { let mut l = (**l).clone(); if let Kind::Group { layer, .. } = &mut l.kind { *layer = false } Arc::new(l) }).collect(), false), f, true, r)
        };
        n.xf = f * n.xf;
        n.visible = c.get("visibility").is_none_or(|v| v == "visible");
        if over { n = boxed(n, r) }
        n.xf = Affine::translate((self.size(x, "x", c).unwrap_or(0.), self.size(x, "y", c).unwrap_or(0.))) * n.xf;
        self.finish(n, x, c)
    }
    /// Raccoglie i caratteri di un <text> con lo stile e la posizione di ognuno.
    fn letters(&mut self, x: X<'a, 'i>, c: &Css, up: &str, keep: bool, pos: &mut Vec<(usize, Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>)>, st: &mut Vec<Css>, out: &mut Vec<Letter>) {
        let list = |s: &Self, k: &str| x.attribute(k).map(|v| v.split([' ', ',', '\n', '\t']).filter(|v| !v.is_empty()).filter_map(|v| unit(v, if k.ends_with('x') { s.vp.0 } else { s.vp.1 }, em(c))).collect::<Vec<_>>()).unwrap_or_default();
        pos.push((0, list(self, "x"), list(self, "y"), list(self, "dx"), list(self, "dy"), x.attribute("rotate").map(numbers).unwrap_or_default()));
        let me = pos.len() - 1;
        let sty = st.len();
        // la sottolineatura di un elemento copre anche i suoi figli
        let mut c = c.clone();
        let line = format!("{} {}", up, c.get("text-decoration").map(|s| s.as_str()).unwrap_or(""));
        if !line.trim().is_empty() && !line.trim().ends_with("none") { c.insert("--line".into(), line.clone()); }
        let c = &c;
        st.push(c.clone());
        let keep = match x.attribute(("http://www.w3.org/XML/1998/namespace", "space")) { Some("preserve") => true, Some(_) => false, None => keep };
        for k in x.children() {
            if k.is_text() {
                for ch in k.text().unwrap_or("").chars() {
                    let ch = match ch { '\n' | '\r' if !keep => { if ch == '\r' { continue } ' ' } '\n' | '\t' | '\r' => ' ', c => c };
                    if ch == ' ' && !keep && out.last().is_none_or(|l| l.c == ' ') { continue }
                    let mut l = Letter { c: ch, st: sty, x: None, y: None, dx: 0., dy: 0., rot: None, path: None };
                    // vale l'elenco più interno che arriva fin qui
                    for p in pos.iter().rev() {
                        let i = p.0;
                        l.x = l.x.or(p.1.get(i).copied());
                        l.y = l.y.or(p.2.get(i).copied());
                        if l.dx == 0. { l.dx = p.3.get(i).copied().unwrap_or(0.) }
                        if l.dy == 0. { l.dy = p.4.get(i).copied().unwrap_or(0.) }
                        l.rot = l.rot.or(p.5.get(i).or(p.5.last()).copied());
                    }
                    pos.iter_mut().for_each(|p| p.0 += 1);
                    out.push(l);
                }
            } else if matches!(k.tag_name().name(), "tspan" | "textPath" | "a" | "tref") {
                let kc = self.css(k, c);
                if kc.get("display").is_some_and(|v| v == "none") { continue }
                let from = out.len();
                self.letters(k, &kc, &line, keep, pos, st, out);
                if k.tag_name().name() == "textPath" { let id = k.id(); out[from..].iter_mut().for_each(|l| l.path = Some(id)); }
            }
        }
        pos.truncate(me);
    }
    fn text(&mut self, x: X<'a, 'i>, c: &Css) -> Option<Node> {
        let (mut st, mut l) = (vec![], vec![]);
        self.letters(x, c, "", false, &mut vec![], &mut st, &mut l);
        while l.last().is_some_and(|l| l.c == ' ') { l.pop(); }
        if l.is_empty() { return None }
        // la direzione è quella dell'intero <text>
        let dir = match c.get("writing-mode").map(|s| s.as_str()) { Some("tb" | "tb-rl" | "vertical-rl" | "sideways-rl") => Dir::Rl, Some("vertical-lr") => Dir::Lr, _ => Dir::Horizontal };
        let turn = |c: &Css| match (c.get("writing-mode").map(|s| s.as_str()), c.get("text-orientation").map(|s| s.as_str()), c.get("glyph-orientation-vertical").map(|s| s.trim_end_matches("deg"))) {
            (Some("sideways-rl"), ..) | (_, Some("sideways" | "sideways-right"), _) | (_, None, Some("90")) => Orient::Sideways,
            (_, Some("upright"), _) | (_, None, Some("0")) => Orient::Upright,
            _ => Orient::Auto,
        };
        let vert = dir != Dir::Horizontal;
        // pezzi: da un salto di posizione al successivo
        let mut cuts: Vec<usize> = (0..l.len()).filter(|i| *i == 0 || l[*i].x.is_some() || l[*i].y.is_some() || l[*i].dx != 0. || l[*i].dy != 0. || l[*i].rot.is_some_and(|r| r != 0.) || l[i - 1].rot.is_some_and(|r| r != 0.) || l[*i].path != l[i - 1].path).collect();
        cuts.push(l.len());
        struct Piece { n: Node, w: f64, gap: f64, x: Option<f64>, y: Option<f64>, lift: f64, rot: f64, anchor: u8, path: Option<roxmltree::NodeId>, line: Option<String> }
        let mut pieces: Vec<Piece> = vec![];
        for w in cuts.windows(2) {
            let part = &l[w[0]..w[1]];
            let first = &st[part[0].st];
            let mut s = String::new();
            let mut runs: Vec<Run> = vec![];
            let look = |c: &Css| {
                let fam = family(c.get("font-family").map(|s| s.as_str()).unwrap_or(""));
                let w = match c.get("font-weight").map(|s| s.as_str()) { Some("bold" | "bolder") => 700, Some("lighter") => 300, Some(v) => v.parse().unwrap_or(400), None => 400 };
                (fam, w, c.get("font-style").is_some_and(|s| s == "italic" || s.starts_with("oblique")), em(c), c.get("letter-spacing").and_then(|v| unit(v, em(c), em(c))).unwrap_or(0.))
            };
            let base = look(first);
            let mut at = 0;
            while at < part.len() {
                let end = part[at..].iter().position(|p| p.st != part[at].st).map_or(part.len(), |k| at + k);
                let t: String = part[at..end].iter().map(|p| p.c).collect();
                let c = &st[part[at].st];
                let mut f = Fmt::default();
                let k = look(c);
                if k.0 != base.0 { f.family = Some(k.0) }
                if k.1 != base.1 { f.weight = Some(k.1) }
                if k.2 != base.2 { f.italic = Some(k.2) }
                if k.3 != base.3 { f.size = Some(k.3) }
                if k.4 != base.4 { f.spacing = Some(k.4) }
                let up = match c.get("baseline-shift").map(|s| s.as_str()) { Some("super") => 0.4, Some("sub") => -0.2, Some(v) => unit(v, k.3, k.3).unwrap_or(0.) / base.3.max(0.01), None => 0. };
                if up != 0. { f.shift = Some(up) }
                runs.push(Run { n: t.len(), f });
                s.push_str(&t);
                at = end;
            }
            let anchor = match first.get("text-anchor").map(|s| s.as_str()) { Some("middle") => 1, Some("end") => 2, _ => 0 };
            let t = Text { s, family: base.0, size: base.3, weight: base.1, italic: base.2, box_w: None, align: 0, line_h: 1.25, spacing: base.4, dir: if part[0].path.is_some() { Dir::Horizontal } else { dir }, orient: turn(first), on_path: None, runs: vec![] };
            let bb = path_bbox(&crate::text::outline(&t, None));
            let styles: Vec<Style> = { let mut v = vec![]; let mut at = 0; for r in &runs { let c = st[part[at].st].clone(); v.push(self.style(&c, bb)); let mut b = 0; while b < r.n { b += part[at].c.len_utf8(); at += 1 } } v };
            for (r, s) in runs.iter_mut().zip(&styles) { if *s != styles[0] { r.f.style = Some(s.clone()) } }
            let mut t = t;
            if runs.iter().any(|r| r.f != Fmt::default()) { t.runs = runs }
            let w = crate::text::advance(&t);
            let low = match first.get("dominant-baseline").map(|s| s.as_str()) { Some("middle" | "central") => 0.33, Some("hanging" | "text-before-edge" | "text-top") => 0.75, _ => 0. } * if vert { 0. } else { em(first) };
            let mut n = Node::new("text", Kind::Text(t), styles.into_iter().next().unwrap_or_default());
            n.visible = first.get("visibility").is_none_or(|v| v == "visible");
            let p = &part[0];
            pieces.push(Piece { n, w, gap: if vert { p.dy } else { p.dx }, x: p.x, y: p.y, lift: if vert { p.dx } else { p.dy }, rot: p.rot.unwrap_or(0.), anchor, path: p.path, line: first.get("--line").cloned() });
            pieces.last_mut().unwrap().n.xf = Affine::translate((0., low));
        }
        // tratti che partono da una posizione assoluta: l'allineamento vale per tutto il tratto
        let mut out: Vec<Arc<Node>> = vec![];
        let (mut px, mut py) = (0., 0.);
        let mut i = 0;
        while i < pieces.len() {
            let end = (i + 1..pieces.len()).find(|k| pieces[*k].x.is_some() || pieces[*k].y.is_some() || pieces[*k].path != pieces[i].path).unwrap_or(pieces.len());
            // SVG 2: conta l'ingombro vero del gruppo, anche se una lettera torna indietro
            let (mut z, mut a, mut b) = (0f64, f64::MAX, f64::MIN);
            for p in &pieces[i..end] { z += p.gap; a = a.min(z).min(z + p.w); b = b.max(z).max(z + p.w); z += p.w }
            let back = a - pieces[i].gap + (b - a) * [0., 0.5, 1.][pieces[i].anchor as usize];
            let k = [0., 0.5, 1.][pieces[i].anchor as usize];
            let single = end == i + 1;
            if let Some(id) = pieces[i].path {
                let side = pieces[i].anchor;
                if let Some(v) = self.on_path(x.document().get_node(id).unwrap(), &mut pieces[i].n, side) { out.push(Arc::new(v)); out.push(Arc::new(pieces[i].n.clone())); }
                i = end;
                continue;
            }
            // `run` corre lungo la riga, `side` di traverso: nelle colonne sono y e x
            px = pieces[i].x.unwrap_or(px);
            py = pieces[i].y.unwrap_or(py);
            let (mut run, mut side) = if vert { (py, px) } else { (px, py) };
            run -= back;
            for p in &mut pieces[i..end] {
                run += p.gap;
                side += p.lift;
                let at = if single { run + p.w * k } else { run };
                if let (true, Kind::Text(t)) = (single, &mut p.n.kind) { t.align = p.anchor }
                p.n.xf = Affine::translate(if vert { (side, at) } else { (at, side) }) * if p.rot != 0. { Affine::rotate(p.rot.to_radians()) } else { Affine::IDENTITY } * p.n.xf;
                run += p.w;
                if let Kind::Text(t) = &p.n.kind { if t.s.trim().is_empty() { continue } }
                out.push(Arc::new(p.n.clone()));
                if let (Some(d), Kind::Text(t)) = (&p.line, &p.n.kind) {
                    for (k, y) in [("underline", 0.11), ("line-through", -0.27), ("overline", -0.76)] {
                        if !d.contains(k) { continue }
                        let a = -p.w * [0., 0.5, 1.][t.align as usize];
                        let h = 0.05 * t.size;
                        let kind = if vert { Kind::Rect { x: (-0.35 - y) * t.size - h, y: a, w: h, h: p.w, r: 0. } } else { Kind::Rect { x: a, y: y * t.size, w: p.w, h, r: 0. } };
                        let mut l = Node::new(tr("ui.line"), kind, p.n.style.clone());
                        (l.xf, l.visible) = (p.n.xf, p.n.visible);
                        out.push(Arc::new(l));
                    }
                }
            }
            (px, py) = if vert { (side, run) } else { (run, side) };
            i = end;
        }
        let n = match out.len() { 0 => return None, 1 => Arc::unwrap_or_clone(out.pop().unwrap()), _ => Node::new("text", Kind::Group { children: out, layer: false, clip: false, layout: None }, vec![]) };
        self.finish(n, x, c)
    }
    /// Testo lungo un tracciato: la guida diventa un oggetto senza aspetto.
    fn on_path(&mut self, tp: X<'a, 'i>, n: &mut Node, anchor: u8) -> Option<Node> {
        let g = self.ids.get(href(tp)?.trim_start_matches('#')).copied().filter(|g| matches!(g.tag_name().name(), "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon"))?;
        let c = Css::from([("fill".to_string(), "none".to_string())]);
        let mut v = vec![];
        let shape = self.node(g, &c, 3)?;
        self.area(&shape, Affine::IDENTITY, None, &mut v);
        let mut b: BezPath = v.into_iter().flatten().collect();
        let all: f64 = b.segments().map(|s| kurbo::ParamCurveArclen::arclen(&s, 1e-3)).sum();
        let off = tp.attribute("startOffset").and_then(|v| unit(v, all, 16.)).unwrap_or(0.).clamp(0., all);
        // qui il testo si allinea al tracciato intero: se comincia più avanti, si accorcia la guida
        let (from, to) = match anchor { 0 => (off, all), 2 => (0., off), _ => { let h = off.min(all - off); (off - h, off + h) } };
        if to - from < 1e-9 { return None }
        if from > 1e-9 || to < all - 1e-9 {
            let mut o = BezPath::new();
            let mut l = 0.;
            for s in b.segments() {
                let z = kurbo::ParamCurveArclen::arclen(&s, 1e-3);
                let (a, e) = ((from - l).max(0.), (to - l).min(z));
                if e > a {
                    let p = |v: f64| if v <= 0. { 0. } else if v >= z { 1. } else { kurbo::ParamCurveArclen::inv_arclen(&s, v, 1e-3) };
                    let q = s.subsegment(p(a)..p(e));
                    if o.elements().is_empty() { o.move_to(q.start()) }
                    o.push(q.as_path_el());
                }
                l += z;
            }
            b = o;
        }
        let guide = Node::new(tr("ui.text_guide"), Kind::Path(bez_to_subs(&b)), vec![]);
        if let Kind::Text(t) = &mut n.kind { (t.on_path, t.align) = (Some(guide.id), anchor) }
        Some(guide)
    }
    /// Sagoma piena di un oggetto, contorni compresi.
    fn body(n: &Node, m: Affine, out: &mut Vec<BezPath>) {
        let m = m * n.xf;
        if !n.visible { return }
        if let Some(c) = n.children() {
            if matches!(n.kind, Kind::Group { clip: true, .. }) {
                let mut v = vec![];
                c[..c.len().saturating_sub(1)].iter().for_each(|k| Self::body(k, m, &mut v));
                let cut = c.last().and_then(|k| crate::scene::node_path(&Doc::new(1., 1.), k).map(|b| m * k.xf * b));
                if let (Some(v), Some(k)) = (join(v), cut) { out.push(geom::refit(&geom::boolean(&geom::to_poly(&v, false), &geom::to_poly(&k, false), Op::Intersect))) }
            } else { c.iter().for_each(|k| Self::body(k, m, out)) }
            return;
        }
        let Some(b) = crate::scene::node_path(&Doc::new(1., 1.), n) else { return };
        if matches!(n.kind, Kind::Image(_)) { return out.push(m * b) }
        for s in n.style.iter().filter(|s| s.visible) {
            match &s.look {
                Look::Fill { evenodd: true, .. } => out.push(m * geom::refit(&geom::to_poly(&b, true))),
                Look::Fill { .. } => out.push(m * b.clone()),
                Look::Stroke(w) => out.push(m * geom::stroke_outline(&b, w, 0.05)),
            }
        }
    }
    /// Traduce i filtri in sfocature, ombre e colori modificabili. `t` è la trasformazione dell'elemento, `bb` il suo riquadro prima di `t`.
    fn filter(&mut self, mut n: Node, list: &str, t: Affine, bb: Rect, c: &Css) -> Node {
        let mut v = svg_fx::source();
        let mut rest = list.trim();
        let mut miss = vec![];
        while let Some(a) = rest.find('(') {
            let mut deep = 0;
            let Some(e) = rest[a..].char_indices().find(|(_, ch)| { if *ch == '(' { deep += 1 } if *ch == ')' { deep -= 1 } deep == 0 }).map(|(i, _)| a + i) else { return n };
            let (name, arg) = (rest[..a].trim(), rest[a + 1..e].trim());
            if name == "url" {
                let Some(f) = url(&rest[..=e]).and_then(|f| self.ids.get(f)).copied().filter(|f| f.tag_name().name() == "filter") else { return n };
                // un filtro può prendere i passi da un altro
                let mut from = f;
                for _ in 0..8 {
                    if from.children().any(|k| k.is_element()) { break }
                    let Some(g) = href(from).and_then(|h| self.ids.get(h.trim_start_matches('#'))).copied() else { break };
                    from = g;
                }
                let css = |x: X, k: &str| {
                    let v = self.css_at(x);
                    let w = v.get(k)?;
                    if w.eq_ignore_ascii_case("currentcolor") { v.get("color").and_then(|w| parse_css(w)) } else { parse_css(w) }
                };
                let unit = if f.attribute("primitiveUnits") == Some("objectBoundingBox") { (bb.width(), bb.height()) } else { (1., 1.) };
                let mut q = svg_fx::Ask { num: &numbers, unit, color: &|x, k| css(x, k).or_else(|| x.attribute(k).and_then(parse_css)), miss: vec![] };
                v = svg_fx::run(from, v, &mut q);
                miss.append(&mut q.miss);
            } else {
                let now = c.get("color").and_then(|w| parse_css(w));
                let Some(w) = svg_fx::css(name, arg, v, &|s| unit(s, f64::NAN, em(c)).filter(|v| v.is_finite()), &|s| if s.eq_ignore_ascii_case("currentcolor") { now.clone() } else { parse_css(s) }) else { return n };
                v = w;
            }
            rest = rest[e + 1..].trim_start();
        }
        if v.iter().any(|l| l.what == What::Flood) { miss.push("feFlood".into()); v.retain(|l| l.what != What::Flood) }
        // gli aloni molto trasparenti non si vedono
        v.retain(|l| l.alpha > 0.002);
        for m in miss { self.warn.push(trf("ui.filter_not_supported_ignored", &[m])) }
        let Some(me) = v.iter().rposition(|l| l.what == What::Shape && l.flat.is_none()).or_else(|| v.iter().rposition(|l| l.what == What::Shape)) else { return n };
        let dye = |n: &mut Node, l: &Lay| n.paints_mut(&mut |p| p.colors_mut().into_iter().for_each(|c| *c = l.paint(c)));
        let back = t.inverse();
        let own = v[me].clone();
        let bare = n.clone();
        dye(&mut n, &own);
        n.blur = own.blur;
        n.xf = t * Affine::translate(own.d) * back * n.xf;
        // la prima ombra sotto è quella dell'oggetto; le altre diventano copie
        let low = v[..me].iter().rposition(|l| l.what == What::Shape && l.flat.is_some());
        if let Some(l) = low.map(|i| &v[i]) {
            let c = l.flat.unwrap();
            let d = (l.d.0 - own.d.0, l.d.1 - own.d.1);
            n.shadow = Some(Shadow { dx: d.0, dy: d.1, blur: (l.blur * l.blur - own.blur * own.blur).max(0.).sqrt(), color: Color { a: l.alpha as f32, ..Color::rgb(c[0] as f32, c[1] as f32, c[2] as f32) }, spread: l.spread, soft: d == (0., 0.) });
        }
        let more: Vec<usize> = (0..v.len()).filter(|i| *i != me && Some(*i) != low && !(v[*i].what == What::Hole && *i < me)).collect();
        if more.is_empty() { n.opacity *= own.alpha as f32; return n }
        let (op, mode, on) = (std::mem::replace(&mut n.opacity, 1.), std::mem::take(&mut n.mode), std::mem::replace(&mut n.visible, true));
        let name = n.name.clone();
        n.opacity = own.alpha as f32;
        n.xf = back * n.xf;
        let mut out: Vec<Arc<Node>> = vec![];
        let mut sil: Option<Option<BezPath>> = None;
        for (i, l) in v.iter().enumerate() {
            if i == me { out.push(Arc::new(n.clone())); continue }
            if !more.contains(&i) { continue }
            let mut g = if l.what == What::Shape {
                let mut g = bare.clone();
                reid(&mut g);
                (g.opacity, g.mode, g.visible) = (1., BlendMode::Normal, true);
                g.xf = back * g.xf;
                dye(&mut g, l);
                g
            } else {
                // ombra interna: tutto ciò che sta fuori dalla sagoma, sfocato e spostato, visto attraverso l'oggetto
                let shape = sil.get_or_insert_with(|| { let mut b = vec![]; let mut w = bare.clone(); w.visible = true; Self::body(&w, back, &mut b); join(b) }).clone();
                let Some(shape) = shape else { continue };
                let far = 4. * l.blur + l.d.0.abs().max(l.d.1.abs()) + 1.;
                let ring = geom::boolean(&geom::to_poly(&shape.bounding_box().inflate(far, far).to_path(0.1), false), &geom::to_poly(&shape, false), Op::Difference);
                Node::new(tr("ui.inner_shadow"), Kind::Path(bez_to_subs(&geom::refit(&ring))), vec![AppItem::fill(Paint::Solid(l.paint(&Color::black())))])
            };
            g.name = tr(if l.what == What::Shape { "ui.shadow" } else { "ui.inner_shadow" }).into();
            g.xf = Affine::translate(l.d) * g.xf;
            g.blur = l.blur;
            g.opacity = l.alpha as f32;
            if l.what == What::Hole {
                let Some(Some(shape)) = &sil else { continue };
                let cut = Node::new(tr("ui.clip"), Kind::Path(bez_to_subs(shape)), vec![]);
                let name = g.name.clone();
                g = Node::new(&name, Kind::Group { children: vec![Arc::new(g), Arc::new(cut)], layer: false, clip: true, layout: None }, vec![]);
            }
            out.push(Arc::new(g));
        }
        let mut g = Node::new(&name, Kind::Group { children: out, layer: false, clip: false, layout: None }, vec![]);
        (g.opacity, g.mode, g.visible, g.xf) = (op, mode, on, t);
        g
    }
    fn finish(&mut self, mut n: Node, x: X<'a, 'i>, c: &Css) -> Option<Node> {
        let mut t = transform(c.get("transform").map(|s| s.as_str()).or(x.attribute("transform")).unwrap_or(""));
        if let (Some(o), true) = (c.get("transform-origin"), t != Affine::IDENTITY) {
            let v: Vec<&str> = o.split_whitespace().collect();
            let g = |s: &str, w: f64| match s { "left" | "top" => 0., "center" => w / 2., "right" | "bottom" => w, s => unit(s, w, em(c)).unwrap_or(0.) };
            let (a, b) = match v[..] { [a] if matches!(a, "top" | "bottom") => ("center", a), [a] => (a, "center"), [a, b, ..] if matches!(a, "top" | "bottom") || matches!(b, "left" | "right") => (b, a), [a, b, ..] => (a, b), _ => ("0", "0") };
            let p = Vec2::new(g(a, self.vp.0), g(b, self.vp.1));
            t = Affine::translate(p) * t * Affine::translate(-p);
        }
        // schiacciato a zero: non si vede, e non si potrebbe più riprendere
        if t.determinant().abs() < 1e-12 || !t.as_coeffs().iter().all(|v| v.is_finite()) { return None }
        let doc = Doc::new(1., 1.);
        // riquadro nelle coordinate dell'elemento, prima della sua trasformazione
        let ask = ["clip-path", "mask", "filter"].iter().any(|k| c.contains_key(*k));
        let bb = if ask { n.xf.transform_rect_bbox(crate::scene::local_bounds(&doc, &n)) } else { Rect::ZERO };
        n.xf = t * n.xf;
        if let Some(l) = x.attributes().find(|a| a.name() == "label" || a.name() == "data-nome").map(|a| a.value()).or(x.attribute("id")) {
            n.name = l.into();
        } else {
            n.name = match n.name.as_str() { "g" => tr("ui.object_group"), "path" => tr("ui.path"), "rect" => tr("ui.rectangle"), "circle" | "ellipse" => tr("ui.ellipse"), "line" => tr("ui.line"), "text" => tr("ui.text"), o => o }.into();
        }
        n.opacity = c.get("opacity").map(|v| len(v, 1.) as f32).unwrap_or(1.).clamp(0., 1.);
        n.visible &= c.get("display").is_none_or(|d| d != "none");
        if let Some(m) = c.get("mix-blend-mode") {
            n.mode = BlendMode::ALL.iter().find(|b| b.2 == m).map(|b| b.0).unwrap_or_default();
        }
        if let Some(f) = c.get("filter").filter(|f| *f != "none") { n = self.filter(n, f, t, bb, c) }
        for (k, want) in [("mask", "mask"), ("clip-path", "clipPath")] {
            let Some(m) = c.get(k).and_then(|f| url(f)).and_then(|f| self.ids.get(f)).copied().filter(|m| m.tag_name().name() == want) else { continue };
            let outer = std::mem::take(&mut self.looped);
            let soft = if k == "mask" { self.fade(m, bb, t, &mut n) } else { None };
            if matches!(soft, Some(None)) { self.looped |= outer; continue }
            let shape = if let Some(s) = soft { s } else if k == "mask" { self.mask_shape(m, bb) } else { self.clip_shape(m, bb) };
            if std::mem::replace(&mut self.looped, outer) { if self.busy.iter().any(|b| *b == m.id()) { self.looped = true } continue }
            // ritaglio vuoto o non valido: non resta nulla da vedere
            let shape = shape?;
            let clip = Node::new(tr("ui.clip"), Kind::Path(bez_to_subs(&(t * shape))), vec![]);
            let name = n.name.clone();
            let (op, mode, on) = (std::mem::replace(&mut n.opacity, 1.), std::mem::take(&mut n.mode), std::mem::replace(&mut n.visible, true));
            n = Node::new(&name, Kind::Group { children: vec![Arc::new(n), Arc::new(clip)], layer: false, clip: true, layout: None }, vec![]);
            (n.opacity, n.mode, n.visible) = (op, mode, on);
        }
        Some(tidy(n, x.has_attribute("id")))
    }
}
/// Una trasformazione che schiaccia tutto a zero non è valida: come se non ci fosse.
fn sound(m: Affine) -> Affine { if m.determinant().abs() < 1e-12 || !m.is_finite() { Affine::IDENTITY } else { m } }
fn no_comments(mut t: String) -> String {
    while let Some(a) = t.find("/*") { let b = t[a + 2..].find("*/").map_or(t.len(), |b| a + 2 + b + 2); t.replace_range(a..b, " ") }
    t
}
/// Quanto lascia vedere un colore usato in una maschera.
fn light(c: &Color) -> f32 { let v = crate::color::to_rgba(c); (0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]) * v[3] }
struct Letter { c: char, st: usize, x: Option<f64>, y: Option<f64>, dx: f64, dy: f64, rot: Option<f64>, path: Option<roxmltree::NodeId> }
/// Ritaglia un gruppo al suo riquadro, ma solo se qualcosa sporge davvero.
fn boxed(g: Node, r: Rect) -> Node {
    let b = g.xf.transform_rect_bbox(crate::scene::local_bounds(&Doc::new(1., 1.), &g));
    let e = r.width().max(r.height()) * 1e-3;
    if b.x0 >= r.x0 - e && b.y0 >= r.y0 - e && b.x1 <= r.x1 + e && b.y1 <= r.y1 + e { return g }
    let k = Node::new(tr("ui.clip"), Kind::Rect { x: r.x0, y: r.y0, w: r.width(), h: r.height(), r: 0. }, vec![]);
    Node::new("g", Kind::Group { children: vec![Arc::new(g), Arc::new(k)], layer: false, clip: true, layout: None }, vec![])
}
/// Un gruppo che contiene un solo oggetto e non aggiunge nulla è solo un livello in più da aprire.
fn tidy(mut n: Node, named: bool) -> Node {
    let plain = matches!(&n.kind, Kind::Group { children, layer: false, clip: false, layout: None } if children.len() == 1) && n.blur == 0. && n.shadow.is_none() && n.mode == BlendMode::Normal;
    if !plain { return n }
    let (xf, op, on, name) = (n.xf, n.opacity, n.visible, std::mem::take(&mut n.name));
    let Kind::Group { children, .. } = n.kind else { return n };
    let mut k = Arc::unwrap_or_clone(children.into_iter().next().unwrap());
    k.xf = xf * k.xf;
    k.opacity *= op;
    k.visible &= on;
    if named { k.name = name }
    k
}
/// Unisce più sagome: se non si toccano basta metterle insieme, altrimenti si fondono.
fn join(v: Vec<BezPath>) -> Option<BezPath> {
    let mut v: Vec<BezPath> = v.into_iter().filter(|b| b.segments().next().is_some()).collect();
    if v.len() < 2 { return v.pop() }
    let r: Vec<Rect> = v.iter().map(|b| b.bounding_box()).collect();
    let apart = v.len() < 400 && (0..v.len()).all(|i| (0..i).all(|k| { let o = r[i].intersect(r[k]); o.width() <= 0. || o.height() <= 0. }));
    if apart { return Some(v.into_iter().flatten().collect()) }
    let p = v.iter().fold(vec![], |a, b| geom::boolean(&a, &geom::to_poly(b, false), Op::Union));
    Some(geom::refit(&p))
}
/// Il primo carattere dell'elenco che c'è su questo computer.
fn family(list: &str) -> String {
    let have = crate::text::families();
    for f in list.split(',').map(|f| f.trim().trim_matches(['"', '\'']).trim()) {
        if let Some(n) = have.iter().find(|n| n.eq_ignore_ascii_case(f)) { return n.clone() }
        let like: &[&str] = match f.to_ascii_lowercase().as_str() {
            "serif" | "times" | "times new roman" | "georgia" => &["Times New Roman", "Liberation Serif", "Tinos", "Noto Serif", "DejaVu Serif", "Georgia"],
            "monospace" | "courier" | "courier new" => &["Courier New", "Liberation Mono", "Cousine", "DejaVu Sans Mono", "Noto Sans Mono", "Hack"],
            "sans-serif" | "helvetica" | "arial" | "sans" => &["Arial", "Helvetica", "Liberation Sans", "Arimo", "DejaVu Sans", "Noto Sans"],
            _ => &[],
        };
        if let Some(n) = like.iter().find_map(|l| have.iter().find(|n| n.eq_ignore_ascii_case(l))) { return n.clone() }
    }
    // resta il nome chiesto: sul computer giusto tornerà
    let f = list.split(',').next().unwrap_or("").trim().trim_matches(['"', '\'']).to_string();
    if f.is_empty() || f.ends_with("serif") || f == "monospace" { crate::text::default_family() } else { f }
}
/// Gli SVGZ sono SVG compressi.
pub fn unzip(b: Vec<u8>) -> Vec<u8> {
    if !b.starts_with(&[0x1f, 0x8b]) { return b }
    let mut o = vec![];
    // limite di sicurezza contro file malevoli
    let _ = std::io::Read::read_to_end(&mut std::io::Read::take(flate2::read::GzDecoder::new(&b[..]), 1 << 30), &mut o);
    o
}
fn percent(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let (mut o, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        match (b[i], b.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok())) { (b'%', Some(v)) => { o.push(v); i += 3 } _ => { o.push(b[i]); i += 1 } }
    }
    o
}
/// Testo di un file XML, qualunque sia la sua codifica.
pub fn decode(b: &[u8]) -> String {
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match b { [0xff, 0xfe, r @ ..] => return wide(r, u16::from_le_bytes), [0xfe, 0xff, r @ ..] => return wide(r, u16::from_be_bytes), _ => {} }
    if let Ok(s) = std::str::from_utf8(b) { return s.trim_start_matches('\u{feff}').to_string() }
    let head = String::from_utf8_lossy(&b[..b.len().min(200)]).to_ascii_lowercase();
    if head.contains("8859-1") || head.contains("windows-1252") || head.contains("latin") { return b.iter().map(|c| *c as char).collect() }
    String::from_utf8_lossy(b).to_string()
}
pub fn image_node(b: Vec<u8>) -> Result<Node, String> {
    let r = image::ImageReader::new(std::io::Cursor::new(&b)).with_guessed_format().map_err(|e| e.to_string())?;
    let (w, h) = r.into_dimensions().map_err(|e| trf("ui.unreadable_image", &[e.to_string()]))?;
    Ok(Node::new(tr("ui.image"), Kind::Image(ImageData { bytes: Arc::new(b), w, h, video: None }), vec![]))
}
pub fn parse_path(s: &str) -> BezPath {
    // in caso di errore si conserva la parte valida, come prescrive la specifica SVG
    if let Ok(b) = BezPath::from_svg(s) {
        return b;
    }
    let cuts: Vec<usize> = s.char_indices().filter(|(_, c)| c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E')).map(|c| c.0).collect();
    cuts.iter().rev().take(200).find_map(|i| BezPath::from_svg(&s[..*i]).ok()).unwrap_or_default()
}
/// (documento, avvisi)
pub fn import(s: &str) -> Result<(Doc, Vec<String>), String> { import_from(s, None) }
/// Come `import`; `dir`: cartella in cui cercare le immagini collegate.
/// Lavora in un thread con molto spazio: un file con centinaia di gruppi annidati esaurirebbe quello della finestra.
pub fn import_from(s: &str, dir: Option<&Path>) -> Result<(Doc, Vec<String>), String> {
    roomy(|| import_in(s, dir, 0))
}
pub fn roomy<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    std::thread::scope(|sc| match std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(sc, f).unwrap().join() { Ok(r) => r, Err(e) => std::panic::resume_unwind(e) })
}
fn import_in(s: &str, dir: Option<&Path>, depth: u32) -> Result<(Doc, Vec<String>), String> {
    let opt = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let x = Document::parse_with_options(s, opt).map_err(|e| trf("ui.invalid_svg", &[e.to_string()]))?;
    let root = x.root_element();
    if root.tag_name().name() != "svg" {
        return Err(tr("ui.the_file_is_not_an_svg").into());
    }
    let css: Vec<String> = x.descendants().filter(|n| n.tag_name().name() == "style" && n.attribute("type").is_none_or(|t| t.is_empty() || t.eq_ignore_ascii_case("text/css"))).map(|n| no_comments(n.children().filter(|c| c.is_text()).filter_map(|c| c.text()).collect())).collect();
    let mut sheet = vec![];
    css.iter().for_each(|t| rules(t, &mut sheet));
    sheet.sort_by_key(|r| r.sel.specificity());
    let vb = view_box(root);
    let mut ids = HashMap::new();
    // con due id uguali vale il primo
    x.descendants().for_each(|n| if let Some(a) = n.attribute("id") { ids.entry(a).or_insert(n); });
    let mut i = In { ids, sheet, warn: vec![], pats: vec![], seen: vec![], busy: vec![], vp: vb.map_or((300., 150.), |v| (v[2], v[3])), left: MANY, looped: false, dir: dir.map(|d| d.into()) };
    let c = i.css(root, &Css::new());
    let dim = |k: &str| root.attribute(k).filter(|v| !v.trim().ends_with('%')).and_then(|v| unit(v, 0., em(&c))).filter(|v| *v > 0.).unwrap_or(0.);
    let (vw, vh) = vb.map(|v| (v[2], v[3])).unwrap_or((300., 150.));
    let (gw, gh) = (dim("width"), dim("height"));
    let (w, h) = match (gw > 0., gh > 0.) {
        (true, true) => (gw, gh),
        (true, false) => (gw, gw * vh / vw),
        (false, true) => (gh * vw / vh, gh),
        _ => (vw, vh),
    };
    if vb.is_none() { i.vp = (w, h) }
    let bare = vb.is_none() && gw <= 0. && gh <= 0.;
    let mut d = Doc::new(w, h);
    let mut m = vb.map_or(Affine::IDENTITY, |v| fit(root.attribute("preserveAspectRatio"), v, w, h).0);
    let mut layers: Vec<Arc<Node>> = vec![];
    let mut loose: Vec<Arc<Node>> = vec![];
    let flush = |l: &mut Vec<Arc<Node>>, layers: &mut Vec<Arc<Node>>| {
        if !l.is_empty() {
            let k = layers.len() + 1;
            layers.push(Arc::new(Node::group(&trf("ui.layer_n", &[k.to_string()]), std::mem::take(l), true)));
        }
    };
    for k in root.children() {
        if let Some(n) = i.node(k, &c, depth + 1) {
            if n.is_layer() {
                flush(&mut loose, &mut layers);
                layers.push(Arc::new(n));
            } else {
                loose.push(Arc::new(n));
            }
        }
    }
    flush(&mut loose, &mut layers);
    // anche l'elemento principale può essere trasparente, spostato o ritagliato
    if ["opacity", "clip-path", "mask", "filter", "transform"].iter().any(|k| c.contains_key(*k)) || root.has_attribute("transform") {
        let g = Node::group("g", layers.drain(..).map(|l| { let mut l = Arc::unwrap_or_clone(l); if let Kind::Group { layer, .. } = &mut l.kind { *layer = false } Arc::new(l) }).collect(), false);
        if let Some(n) = i.finish(g, root, &c) { layers.push(Arc::new(Node::group(&trf("ui.layer_n", &["1".into()]), vec![Arc::new(n)], true))) }
    }
    if bare {
        // nessuna misura dichiarata: la pagina è grande quanto il disegno
        let r = layers.iter().map(|l| l.xf.transform_rect_bbox(crate::scene::local_bounds(&d, l))).filter(|r| r.area() > 0.).reduce(|a, b| a.union(b));
        if let Some(r) = r.filter(|r| r.x1.is_finite() && r.width() < 1e6) { d = Doc::new(r.x1.max(1.), r.y1.max(1.)); m = Affine::IDENTITY }
    }
    if m != Affine::IDENTITY {
        layers.iter_mut().for_each(|l| {
            let l = Arc::make_mut(l);
            l.xf = m * l.xf;
        });
    }
    if !layers.is_empty() {
        d.layers = layers;
    }
    d.patterns = std::mem::take(&mut i.pats);
    i.warn.sort();
    i.warn.dedup();
    Ok((d, i.warn))
}
