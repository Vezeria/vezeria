//! Rendering su CPU (esportazione PNG, test, effetti rasterizzati nei PDF) e centro ottico.
use crate::color::{proofed, Proof};
use crate::model::*;
use crate::scene::{self, Cmd, Draw, Layer};
use kurbo::{Affine, BezPath, PathEl, Point, Rect, Vec2};
use tiny_skia as sk;

pub fn sk_path(b: &BezPath) -> Option<sk::Path> {
    let mut p = sk::PathBuilder::new();
    let f = |p: Point| (p.x as f32, p.y as f32);
    for e in b.elements() {
        match *e {
            PathEl::MoveTo(a) => p.move_to(f(a).0, f(a).1),
            PathEl::LineTo(a) => p.line_to(f(a).0, f(a).1),
            PathEl::QuadTo(a, b) => p.quad_to(f(a).0, f(a).1, f(b).0, f(b).1),
            PathEl::CurveTo(a, b, c) => p.cubic_to(f(a).0, f(a).1, f(b).0, f(b).1, f(c).0, f(c).1),
            PathEl::ClosePath => p.close(),
        }
    }
    p.finish()
}
fn sk_mode(m: BlendMode) -> sk::BlendMode {
    use BlendMode as M;
    match m {
        M::Normal => sk::BlendMode::SourceOver, M::Multiply => sk::BlendMode::Multiply, M::Screen => sk::BlendMode::Screen,
        M::Overlay => sk::BlendMode::Overlay, M::Darken => sk::BlendMode::Darken, M::Lighten => sk::BlendMode::Lighten,
        M::ColorDodge => sk::BlendMode::ColorDodge, M::ColorBurn => sk::BlendMode::ColorBurn, M::HardLight => sk::BlendMode::HardLight,
        M::SoftLight => sk::BlendMode::SoftLight, M::Difference => sk::BlendMode::Difference, M::Exclusion => sk::BlendMode::Exclusion,
        M::Hue => sk::BlendMode::Hue, M::Saturation => sk::BlendMode::Saturation, M::Color => sk::BlendMode::Color,
        M::Luminosity => sk::BlendMode::Luminosity,
    }
}
fn col(c: [f32; 4], a: f32) -> sk::Color {
    let k = |v: f32| v.clamp(0., 1.);
    sk::Color::from_rgba(k(c[0]), k(c[1]), k(c[2]), k(c[3] * a)).unwrap()
}
fn draw(pm: &mut sk::Pixmap, d: &Draw, view: Affine, proof: &Proof) {
    let a = view * d.xf;
    let Some(path) = sk_path(&(a * (*d.path).clone())) else { return };
    let rule = if d.evenodd { sk::FillRule::EvenOdd } else { sk::FillRule::Winding };
    let mut paint = sk::Paint { anti_alias: true, ..Default::default() };
    let conic;
    let tex = match (&d.tex, &d.paint) {
        (Some(t), _) => Some(t),
        (None, Paint::Grad { kind, ratio, .. }) if *kind == GradKind::Conic || (*kind == GradKind::Radial && (ratio - 1.).abs() > 1e-6) => {
            conic = scene::paint_tex(&d.paint, d.bb, proof, 0.);
            conic.as_ref()
        }
        _ => None,
    };
    if let Some((t, r)) = tex {
        let mut pre = sk::Pixmap::new(t.w, t.h).unwrap();
        for (o, i) in pre.data_mut().chunks_exact_mut(4).zip(t.px.chunks_exact(4)) {
            let c = sk::ColorU8::from_rgba(i[0], i[1], i[2], i[3]).premultiply();
            o.copy_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
        let m = a * Affine::translate(r.origin().to_vec2()) * Affine::scale_non_uniform(r.width() / t.w as f64, r.height() / t.h as f64);
        let c = m.as_coeffs().map(|v| v as f32);
        paint.shader = sk::Pattern::new(pre.as_ref(), sk::SpreadMode::Pad, sk::FilterQuality::Bilinear, d.alpha, sk::Transform::from_row(c[0], c[1], c[2], c[3], c[4], c[5]));
        pm.fill_path(&path, &paint, rule, sk::Transform::identity(), None);
        return;
    }
    match &d.paint {
        Paint::Grad { kind, stops, p0, p1, spread, focus, .. } => {
            let st: Vec<sk::GradientStop> = stops.iter().map(|s| sk::GradientStop::new(s.t, col(proofed(&s.color, proof), d.alpha))).collect();
            let sp = match spread { Spread::Pad => sk::SpreadMode::Pad, Spread::Repeat => sk::SpreadMode::Repeat, Spread::Reflect => sk::SpreadMode::Reflect };
            let c = a.as_coeffs().map(|v| v as f32);
            let t = sk::Transform::from_row(c[0], c[1], c[2], c[3], c[4], c[5]);
            let f = |p: &Point| sk::Point::from_xy(p.x as f32, p.y as f32);
            let (v, k) = (*p1 - *p0, inside(*focus));
            let from = *p0 + v * k.x + Vec2::new(-v.y, v.x) * k.y;
            let s = if *kind == GradKind::Linear {
                sk::LinearGradient::new(f(p0), f(p1), st, sp, t)
            } else {
                sk::RadialGradient::new(f(&from), f(p0), (*p1 - *p0).hypot() as f32, st, sp, t)
            };
            match s {
                Some(s) => paint.shader = s,
                None => paint.set_color(col(proofed(&d.paint.main_color(), proof), d.alpha)),
            }
        }
        p => paint.set_color(col(proofed(&p.main_color(), proof), d.alpha)),
    }
    pm.fill_path(&path, &paint, rule, sk::Transform::identity(), None);
}
fn blur(pm: &mut sk::Pixmap, sigma: f64) {
    if sigma < 0.2 {
        return;
    }
    // tre medie mobili di larghezza diversa: insieme hanno proprio la varianza richiesta
    let ideal = (sigma * sigma * 4. + 1.).sqrt();
    let lo = ((ideal - 1.) / 2.).floor().max(0.);
    let (a, b) = ((2. * lo + 1.).powi(2) - 1., (2. * lo + 3.).powi(2) - 1.);
    let small = ((3. * b - 12. * sigma * sigma) / (b - a)).round().clamp(0., 3.) as usize;
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let d = pm.data_mut();
    let mut line = vec![0u32; w.max(h) * 4];
    for pass in 0..3 {
        let r = lo as i64 + (pass >= small) as i64;
        if r == 0 { continue }
        for (n, m, sn, sm) in [(w, h, 4, w * 4), (h, w, w * 4, 4)] {
            for j in 0..m {
                let base = j * sm;
                for i in 0..n {
                    (0..4).for_each(|c| line[i * 4 + c] = d[base + i * sn + c] as u32);
                }
                let mut s = [0u32; 4];
                let k = (2 * r + 1) as u32;
                for i in 0..=r.min(n as i64 - 1) {
                    (0..4).for_each(|c| s[c] += line[i as usize * 4 + c]);
                }
                for i in 0..n as i64 {
                    (0..4).for_each(|c| d[base + i as usize * sn + c] = ((s[c] + k / 2) / k) as u8);
                    let (a, b) = (i + r + 1, i - r);
                    if a < n as i64 {
                        (0..4).for_each(|c| s[c] += line[a as usize * 4 + c]);
                    }
                    if b >= 0 {
                        (0..4).for_each(|c| s[c] -= line[b as usize * 4 + c]);
                    }
                }
            }
        }
    }
}
pub fn shadow_of(src: &sk::Pixmap, s: &Shadow, view: Affine, proof: &Proof) -> sk::Pixmap {
    let k = view.determinant().abs().sqrt();
    let c = proofed(&s.color, proof);
    let mut o = sk::Pixmap::new(src.width(), src.height()).unwrap();
    let off = (s.dx * k, s.dy * k);
    o.draw_pixmap(0, 0, src.as_ref(), &sk::PixmapPaint { quality: sk::FilterQuality::Bilinear, ..Default::default() }, sk::Transform::from_translate(off.0 as f32, off.1 as f32), None);
    for p in o.data_mut().chunks_exact_mut(4) {
        let a = p[3] as f32 / 255. * c[3];
        p.copy_from_slice(&[c[0] * a, c[1] * a, c[2] * a, a].map(crate::color::b8));
    }
    blur(&mut o, s.blur * k);
    // colore premoltiplicato: si riscala tutto finché la trasparenza non raggiunge il colore pieno
    let (g, top) = (s.gain() as f32, c[3]);
    if g > 1.001 && top > 0. {
        for p in o.data_mut().chunks_exact_mut(4) {
            let a = (p[3] as f32 / 255. / top * g).min(1.) * top;
            p.copy_from_slice(&[c[0] * a, c[1] * a, c[2] * a, a].map(crate::color::b8));
        }
    }
    o
}
pub fn run(pm: &mut sk::Pixmap, cmds: &[Cmd], view: Affine, proof: &Proof) {
    let mut st: Vec<(sk::Pixmap, &Layer)> = vec![];
    for c in cmds {
        match c {
            Cmd::Draw(d) => draw(st.last_mut().map(|s| &mut s.0).unwrap_or(pm), d, view, proof),
            Cmd::Push(l) => st.push((sk::Pixmap::new(pm.width(), pm.height()).unwrap(), l)),
            Cmd::Pop => {
                let Some((mut top, l)) = st.pop() else { continue };
                blur(&mut top, l.blur * view.determinant().abs().sqrt());
                let mask = l.clip.as_ref().map(|(p, _, xf)| {
                    let mut m = sk::Mask::new(pm.width(), pm.height()).unwrap();
                    if let Some(p) = sk_path(&(view * *xf * (**p).clone())) {
                        m.fill_path(&p, sk::FillRule::Winding, true, sk::Transform::identity());
                    }
                    m
                });
                if let Some(s) = &l.shadow {
                    let mut sh = shadow_of(&top, s, view, proof);
                    sh.draw_pixmap(0, 0, top.as_ref(), &Default::default(), sk::Transform::identity(), None);
                    top = sh;
                }
                let dst = st.last_mut().map(|s| &mut s.0).unwrap_or(pm);
                let pp = sk::PixmapPaint { opacity: l.opacity, blend_mode: sk_mode(l.mode), quality: sk::FilterQuality::Nearest };
                dst.draw_pixmap(0, 0, top.as_ref(), &pp, sk::Transform::identity(), mask.as_ref());
            }
        }
    }
}
pub fn view_for(r: Rect, scale: f64) -> Affine {
    Affine::scale(scale) * Affine::translate(-r.origin().to_vec2())
}
/// Rasterizza una regione del documento.
pub fn render(cmds: &[Cmd], r: Rect, scale: f64, bg: Option<Color>, proof: &Proof) -> Option<sk::Pixmap> {
    let (w, h) = ((r.width() * scale).round().max(1.), (r.height() * scale).round().max(1.));
    if w * h > 250e6 {
        return None;
    }
    let mut pm = sk::Pixmap::new(w as u32, h as u32)?;
    if let Some(b) = bg {
        pm.fill(col(proofed(&b, proof), 1.));
    }
    run(&mut pm, cmds, view_for(r, scale), proof);
    Some(pm)
}
/// Centro ottico: baricentro della massa visiva (area × contrasto col fondo chiaro),
/// mediato con il centro geometrico. Gli elementi "ignorabili" non contano.
pub fn optical_center(doc: &Doc, id: Id) -> Option<Point> {
    let (n, parent) = doc.find(id)?;
    let mut n = n.clone();
    fn hide(n: &mut std::sync::Arc<Node>) {
        let m = std::sync::Arc::make_mut(n);
        if m.optical_ignore {
            m.visible = false;
        }
        if let Some(c) = m.children_mut() {
            c.iter_mut().for_each(hide);
        }
    }
    let whole = n.optical_ignore;
    if !whole {
        hide(&mut n);
    }
    let cache = scene::Cache::default();
    let cx = scene::Ctx::new(doc, 1., Proof::Off, &cache);
    let mut c = vec![];
    cx.emit(&n, parent, &mut c, 0);
    let r = scene::cmds_bounds(&c);
    if r.area() <= 0. {
        return None;
    }
    let s = 200. / r.width().max(r.height());
    let pm = render(&c, r, s, None, &Proof::Off)?;
    let (mut m, mut v) = (0f64, Vec2::ZERO);
    for (i, p) in pm.data().chunks_exact(4).enumerate() {
        let a = p[3] as f64 / 255.;
        if a > 0.01 {
            let l = (0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64) / 255. / a;
            let w = a * (0.3 + 0.7 * (1. - l));
            m += w;
            v += Vec2::new((i as u32 % pm.width()) as f64 + 0.5, (i as u32 / pm.width()) as f64 + 0.5) * w;
        }
    }
    (m > 0.).then(|| (r.origin() + v / m / s).lerp(r.center(), 0.2))
}
