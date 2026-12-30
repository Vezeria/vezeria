//! PDF per la stampa: CMYK nativo, tinte piatte (Separation), sovrastampa, profilo ICC,
//! abbondanza, crocini e livelli. Lo stesso file con estensione .ai si apre in Illustrator.
use crate::color::{self, icc_info, to_cmyk, to_rgba, Proof};
use crate::model::*;
use crate::raster;
use crate::scene::{self, Cmd, Draw, Layer, Scene, Tex};
use flate2::{write::ZlibEncoder, Compression};
use kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;

#[derive(Clone, Debug)]
pub struct Opts {
    /// converte tutto in CMYK (le tinte piatte restano separate)
    pub cmyk: bool,
    pub marks: bool,
    pub bleed: f64,
}
struct W {
    objs: Vec<Vec<u8>>,
    o: Opts,
    x: Vec<(String, usize)>,
    gs: BTreeMap<String, usize>,
    cs: BTreeMap<String, usize>,
    sh: Vec<(String, usize)>,
    ocg: Vec<usize>,
    fonts: (),
}
fn n(v: f64) -> String {
    let s = format!("{:.4}", if v.is_finite() { v } else { 0. });
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".into() } else { s.into() }
}
fn nums(v: &[f64]) -> String {
    v.iter().map(|v| n(*v)).collect::<Vec<_>>().join(" ")
}
fn zip(d: &[u8]) -> Vec<u8> {
    let mut z = ZlibEncoder::new(vec![], Compression::default());
    let _ = z.write_all(d);
    z.finish().unwrap_or_default()
}
fn name(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("#{b:02X}") }).collect()
}
fn utf16(s: &str) -> String {
    let mut o = String::from("<FEFF");
    s.encode_utf16().for_each(|u| drop(write!(o, "{u:04X}")));
    o + ">"
}
fn path_ops(b: &BezPath) -> String {
    let mut s = String::new();
    let mut cur = Point::ZERO;
    for e in b.elements() {
        let _ = match *e {
            PathEl::MoveTo(p) => { cur = p; writeln!(s, "{} {} m", n(p.x), n(p.y)) }
            PathEl::LineTo(p) => { cur = p; writeln!(s, "{} {} l", n(p.x), n(p.y)) }
            PathEl::QuadTo(c, p) => {
                let (a, b) = (cur.lerp(c, 2. / 3.), p.lerp(c, 2. / 3.));
                cur = p;
                writeln!(s, "{} c", nums(&[a.x, a.y, b.x, b.y, p.x, p.y]))
            }
            PathEl::CurveTo(a, b, p) => { cur = p; writeln!(s, "{} c", nums(&[a.x, a.y, b.x, b.y, p.x, p.y])) }
            PathEl::ClosePath => writeln!(s, "h"),
        };
    }
    s
}
impl W {
    fn add(&mut self, v: impl Into<Vec<u8>>) -> usize {
        self.objs.push(v.into());
        self.objs.len()
    }
    fn stream(&mut self, dict: &str, data: &[u8]) -> usize {
        let z = zip(data);
        let mut o = format!("<<{dict}/Filter/FlateDecode/Length {}>>stream\n", z.len()).into_bytes();
        o.extend(z);
        o.extend(b"\nendstream");
        self.add(o)
    }
    fn gstate(&mut self, d: String) -> String {
        if !self.gs.contains_key(&d) {
            let i = self.add(format!("<</Type/ExtGState{d}>>"));
            self.gs.insert(d.clone(), i);
        }
        format!("/G{} gs\n", self.gs[&d])
    }
    fn cmyk_of(&self, c: &Color) -> bool {
        self.o.cmyk || matches!(c.space, Space::Cmyk(_))
    }
    fn color(&mut self, c: &Color, stroke: bool) -> String {
        let k = |a: &'static str, b: &'static str| if stroke { a } else { b };
        if let Space::Spot(nm, alt, t) = &c.space {
            if !self.cs.contains_key(nm) {
                let a: Vec<f64> = alt.iter().map(|v| *v as f64).collect();
                let i = self.add(format!(
                    "[/Separation/{}/DeviceCMYK<</FunctionType 2/Domain[0 1]/C0[0 0 0 0]/C1[{}]/N 1>>]", name(nm), nums(&a)
                ));
                self.cs.insert(nm.clone(), i);
            }
            return format!("/S{} {} {} {}\n", self.cs[nm], k("CS", "cs"), n(*t as f64), k("SCN", "scn"));
        }
        if self.cmyk_of(c) {
            format!("{} {}\n", nums(&to_cmyk(c).map(|v| v as f64)), k("K", "k"))
        } else {
            let r = to_rgba(c);
            format!("{} {}\n", nums(&[r[0] as f64, r[1] as f64, r[2] as f64]), k("RG", "rg"))
        }
    }
    fn image(&mut self, t: &Tex) -> usize {
        let a: Vec<u8> = t.px.chunks_exact(4).map(|p| p[3]).collect();
        let head = format!("/Type/XObject/Subtype/Image/Width {}/Height {}/BitsPerComponent 8", t.w, t.h);
        let mask = if a.iter().any(|a| *a < 255) {
            format!("/SMask {} 0 R", self.stream(&format!("{head}/ColorSpace/DeviceGray"), &a))
        } else {
            String::new()
        };
        let mut memo = std::collections::HashMap::new();
        let cmyk = self.o.cmyk;
        let px: Vec<u8> = t.px.chunks_exact(4).flat_map(|p| {
            let k = [p[0], p[1], p[2]];
            if cmyk {
                memo.entry(k).or_insert_with(|| color::rgb_to_cmyk(k.map(|v| v as f32 / 255.)).map(color::b8).to_vec()).clone()
            } else {
                k.to_vec()
            }
        }).collect();
        let i = self.stream(&format!("{head}/ColorSpace/Device{}{mask}", if cmyk { "CMYK" } else { "RGB" }), &px);
        self.x.push((format!("X{i}"), i));
        i
    }
    fn place(&mut self, t: &Tex, r: Rect, xf: Affine) -> String {
        let i = self.image(t);
        let m = (xf * Affine::new([r.width(), 0., 0., -r.height(), r.x0, r.y1])).as_coeffs();
        format!("q {} cm /X{i} Do Q\n", nums(&m))
    }
    fn shading(&mut self, p: &Paint) -> Option<(usize, Affine)> {
        let Paint::Grad { kind, stops, p0, p1, ratio, spread, focus } = p else { return None };
        if *kind == GradKind::Conic || *spread != Spread::Pad || stops.len() < 2 || stops.iter().any(|s| s.color.a < 1.) {
            return None;
        }
        // tinta piatta sfumata in se stessa: resta su una sola lastra
        let spot = match &stops[0].color.space {
            Space::Spot(a, ..) if stops.iter().all(|s| matches!(&s.color.space, Space::Spot(b, ..) if a == b)) => Some(a.clone()),
            _ => None,
        };
        let cmyk = self.o.cmyk || stops.iter().all(|s| matches!(s.color.space, Space::Cmyk(_)));
        let cs = match &spot {
            Some(s) => {
                self.color(&stops[0].color, false);
                format!("{} 0 R", self.cs[s])
            }
            None => if cmyk { "/DeviceCMYK".into() } else { "/DeviceRGB".into() },
        };
        let comp = |c: &Color| -> Vec<f64> {
            match (&spot, &c.space) {
                (Some(_), Space::Spot(_, _, t)) => vec![*t as f64],
                _ if cmyk => to_cmyk(c).iter().map(|v| *v as f64).collect(),
                _ => to_rgba(c)[..3].iter().map(|v| *v as f64).collect(),
            }
        };
        let mut st = stops.clone();
        st[0].t = 0.;
        st.last_mut().unwrap().t = 1.;
        let f: Vec<String> = st.windows(2).map(|w| format!("<</FunctionType 2/Domain[0 1]/C0[{}]/C1[{}]/N 1>>", nums(&comp(&w[0].color)), nums(&comp(&w[1].color)))).collect();
        let b: Vec<f64> = st[1..st.len() - 1].iter().map(|s| s.t as f64).collect();
        let func = format!("<</FunctionType 3/Domain[0 1]/Functions[{}]/Bounds[{}]/Encode[{}]>>", f.join(""), nums(&b), "0 1 ".repeat(f.len()));
        let d = *p1 - *p0;
        let m = if *kind == GradKind::Radial {
            Affine::new([d.x, d.y, -d.y * ratio, d.x * ratio, p0.x, p0.y])
        } else {
            Affine::IDENTITY
        };
        let (ty, co) = if *kind == GradKind::Radial { { let f = inside(*focus); (3, format!("{} 0 0 0 1", nums(&[f.x, f.y]))) } } else { (2, nums(&[p0.x, p0.y, p1.x, p1.y])) };
        let i = self.add(format!("<</ShadingType {ty}/ColorSpace {cs}/Coords[{co}]/Function {func}/Extend[true true]>>"));
        self.sh.push((format!("H{i}"), i));
        Some((i, m))
    }
    fn draw(&mut self, d: &Draw) -> String {
        let mut s = String::from("q\n");
        let solid = matches!(d.paint, Paint::Solid(_)) && d.tex.is_none();
        let a = d.alpha * if solid { d.paint.main_color().a } else { 1. };
        let mut g = String::new();
        if a < 1. {
            let _ = write!(g, "/ca {0}/CA {0}", n(a as f64));
        }
        if d.overprint {
            g += "/OP true/op true/OPM 1";
        }
        if !g.is_empty() {
            s += &self.gstate(g);
        }
        let _ = writeln!(s, "{} cm", nums(&d.xf.as_coeffs()));
        let (fill, clip) = if d.evenodd { ("f*", "W* n") } else { ("f", "W n") };
        if solid {
            let c = d.paint.main_color();
            if let Some((p, k)) = &d.src {
                // contorno vero, modificabile nel programma di destinazione
                s += &self.color(&c, true);
                let cap = k.cap as u8;
                let join = match k.join { Join::Miter => 0, Join::Round => 1, Join::Bevel => 2 };
                let _ = write!(s, "{} w {cap} J {join} j {} M ", n(k.width), n(k.miter));
                if k.dash.iter().sum::<f64>() > 0.01 {
                    let _ = write!(s, "[{}] {} d ", nums(&k.dash), n(k.dash_off));
                }
                return s + &path_ops(p) + "S\nQ\n";
            }
            s += &self.color(&c, false);
            return s + &path_ops(&d.path) + fill + "\nQ\n";
        }
        s += &path_ops(&d.path);
        s += clip;
        s += "\n";
        if let Some((t, r)) = &d.tex {
            s += &self.place(t, *r, Affine::IDENTITY);
        } else if let Some((i, m)) = self.shading(&d.paint) {
            let _ = writeln!(s, "{} cm /H{i} sh", nums(&m.as_coeffs()));
        } else if let Some((t, r)) = scene::paint_tex(&d.paint, d.bb, &Proof::Off, 4. * d.xf.determinant().abs().sqrt()) {
            s += &self.place(&t, r, Affine::IDENTITY);
        }
        s + "Q\n"
    }
    /// Rasterizza una porzione (sfocature, ombre) a 300 punti per pollice circa.
    fn raster(&mut self, pm: &tiny_skia::Pixmap, r: Rect) -> String {
        let px = pm.pixels().iter().flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        }).collect();
        self.place(&Tex { w: pm.width(), h: pm.height(), px }, r, Affine::IDENTITY)
    }
    fn layer(&mut self, l: &Layer, body: &[Cmd]) -> String {
        let r = {
            let mut c = vec![Cmd::Push(l.clone())];
            c.extend_from_slice(body);
            scene::cmds_bounds(&c)
        };
        if r.area() <= 0. {
            return String::new();
        }
        let scale = (300. / 96f64).min(4000. / r.width().max(r.height()));
        let mut inner = String::new();
        if let Some(s) = &l.shadow {
            if let Some(pm) = raster::render(body, r, scale, None, &Proof::Off) {
                inner += &self.raster(&raster::shadow_of(&pm, s, Affine::scale(scale), &Proof::Off), r);
            }
        }
        if l.blur > 0. {
            let mut c = vec![Cmd::Push(Layer { opacity: 1., blur: l.blur, ..Default::default() })];
            c.extend_from_slice(body);
            c.push(Cmd::Pop);
            if let Some(pm) = raster::render(&c, r, scale, None, &Proof::Off) {
                inner += &self.raster(&pm, r);
            }
        } else {
            inner += &self.cmds(body);
        }
        let mut s = String::from("q\n");
        if let Some((p, _, xf)) = &l.clip {
            s += &path_ops(&(*xf * (**p).clone()));
            s += "W n\n";
        }
        if l.opacity >= 1. && l.mode == BlendMode::Normal {
            return s + &inner + "Q\n";
        }
        s += &self.gstate(format!("/ca {0}/CA {0}/BM/{1}", n(l.opacity as f64), l.mode.info().2));
        let i = self.stream(
            &format!("/Type/XObject/Subtype/Form/BBox[{}]/Resources 3 0 R/Group<</S/Transparency/I true/CS/Device{}>>", nums(&[r.x0 - 2., r.y0 - 2., r.x1 + 2., r.y1 + 2.]), if self.o.cmyk { "CMYK" } else { "RGB" }),
            inner.as_bytes(),
        );
        self.x.push((format!("X{i}"), i));
        s + &format!("/X{i} Do Q\n")
    }
    fn cmds(&mut self, c: &[Cmd]) -> String {
        let mut s = String::new();
        let mut i = 0;
        while i < c.len() {
            match &c[i] {
                Cmd::Draw(d) => s += &self.draw(d),
                Cmd::Push(l) => {
                    let e = scene::matching(c, i);
                    s += &self.layer(l, &c[i + 1..e.min(c.len())]);
                    i = e;
                }
                Cmd::Pop => {}
            }
            i += 1;
        }
        s
    }
}
/// 1 unità documento = 1 px CSS = 0,75 punti.
const PT: f64 = 0.75;

pub fn export(doc: &Doc, sc: &Scene, o: Opts) -> Vec<u8> {
    // oggetti riservati: 1 catalogo, 2 pagine, 3 risorse
    let mut w = W { objs: vec![vec![]; 3], o: o.clone(), x: vec![], gs: Default::default(), cs: Default::default(), sh: vec![], ocg: vec![], fonts: () };
    let mut body = String::new();
    for (nm, r) in &sc.layers {
        let g = w.add(format!("<</Type/OCG/Name{}>>", utf16(nm)));
        w.ocg.push(g);
        let c = w.cmds(&sc.cmds[r.clone()]);
        let _ = write!(body, "/OC/L{g} BDC\n{c}EMC\n");
    }
    let mut pages = vec![];
    let marg = if o.marks { 24. } else { 0. };
    for b in &doc.boards {
        let (r, bl) = (b.rect, o.bleed);
        let (tw, th) = (r.width() * PT, r.height() * PT);
        let e = marg + bl * PT;
        let (mw, mh) = (tw + 2. * e, th + 2. * e);
        let clip = r.inflate(bl, bl);
        let mut s = format!("q {} cm\nq\n{}W n\n{body}Q\n", nums(&[PT, 0., 0., -PT, e - r.x0 * PT, e + r.y1 * PT]), path_ops(&clip.to_path(0.1)));
        s += "Q\n";
        if o.marks {
            // crocini di taglio nel nero di registro
            if !w.cs.contains_key("All") {
                let i = w.add("[/Separation/All/DeviceCMYK<</FunctionType 2/Domain[0 1]/C0[0 0 0 0]/C1[1 1 1 1]/N 1>>]");
                w.cs.insert("All".into(), i);
            }
            let _ = write!(s, "q 0.25 w /S{} CS 1 SCN\n", w.cs["All"]);
            for (x, sx) in [(e, -1.), (e + tw, 1.)] {
                for (y, sy) in [(e, -1.), (e + th, 1.)] {
                    let g = bl * PT + 3.;
                    let _ = writeln!(s, "{} m {} l S {} m {} l S", nums(&[x + sx * g, y]), nums(&[x + sx * (g + 16.), y]), nums(&[x, y + sy * g]), nums(&[x, y + sy * (g + 16.)]));
                }
            }
            s += "Q\n";
        }
        let c = w.stream("", s.as_bytes());
        let bx = |k: f64| nums(&[k, k, mw - k, mh - k]);
        pages.push(w.add(format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 {} {}]/BleedBox[{}]/TrimBox[{}]/Resources 3 0 R/Contents {c} 0 R/Group<</S/Transparency/I true/CS/Device{}>>>>",
            n(mw), n(mh), bx(marg), bx(e), if o.cmyk { "CMYK" } else { "RGB" }
        )));
    }
    let list = |v: &[(String, usize)]| v.iter().map(|(k, i)| format!("/{k} {i} 0 R")).collect::<String>();
    let vals = |p: &str, v: &BTreeMap<String, usize>| v.values().map(|i| format!("/{p}{i} {i} 0 R")).collect::<String>();
    let ocg: String = w.ocg.iter().map(|i| format!("{i} 0 R ")).collect();
    w.objs[2] = format!(
        "<</XObject<<{}>>/Shading<<{}>>/ExtGState<<{}>>/ColorSpace<<{}>>/Properties<<{}>>>>",
        list(&w.x), list(&w.sh), vals("G", &w.gs), vals("S", &w.cs), w.ocg.iter().map(|i| format!("/L{i} {i} 0 R")).collect::<String>()
    ).into_bytes();
    w.objs[1] = format!("<</Type/Pages/Count {}/Kids[{}]>>", pages.len(), pages.iter().map(|p| format!("{p} 0 R ")).collect::<String>()).into_bytes();
    let intent = match icc_info().filter(|_| o.cmyk) {
        Some((nm, b)) => {
            let i = w.stream("/N 4/Alternate/DeviceCMYK", &b);
            let id: String = nm.chars().filter(|c| c.is_ascii_alphanumeric() || " .-_".contains(*c)).collect();
            format!("/OutputIntents[<</Type/OutputIntent/S/GTS_PDFX/OutputConditionIdentifier({id})/Info({id})/DestOutputProfile {i} 0 R>>]")
        }
        None => String::new(),
    };
    w.objs[0] = format!("<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[{ocg}]/D<</Order[{ocg}]/ON[{ocg}]>>>>{intent}>>").into_bytes();
    let info = w.add(format!("<</Producer(Vezeria)/Creator(Vezeria)/Title{}>>", utf16(&doc.boards.first().map(|b| b.name.clone()).unwrap_or_default())));
    let mut out = b"%PDF-1.6\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut off = vec![];
    for (i, b) in w.objs.iter().enumerate() {
        off.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.extend(b);
        out.extend(b"\nendobj\n");
    }
    let x = out.len();
    let mut t = format!("xref\n0 {}\n0000000000 65535 f \n", off.len() + 1);
    off.iter().for_each(|o| drop(write!(t, "{o:010} 00000 n \n")));
    let _ = write!(t, "trailer\n<</Size {}/Root 1 0 R/Info {info} 0 R>>\nstartxref\n{x}\n%%EOF\n", off.len() + 1);
    out.extend(t.bytes());
    out
}
