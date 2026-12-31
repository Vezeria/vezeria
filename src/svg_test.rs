//! Banco di prova dell'esportazione SVG: una scena per ogni situazione difficile.
//! `cargo test svg_cases` scrive SVG e immagini di riferimento in $VEZERIA_PROVE; `prove/confronta.py` li apre nei browser.
use crate::model::*;
use crate::{demo, geom, ops, raster, scene, svg_out};
use kurbo::{Affine, BezPath, Point, Rect, Shape};
use std::sync::Arc;

fn c(r: u8, g: u8, b: u8) -> Color { Color::rgb8(r, g, b) }
fn ca(r: u8, g: u8, b: u8, a: f32) -> Color { Color { a, ..c(r, g, b) } }
fn sol(k: Color) -> AppItem { AppItem::fill(Paint::Solid(k)) }
fn rect(x: f64, y: f64, w: f64, h: f64, st: Style) -> Node { Node::new("r", Kind::Rect { x, y, w, h, r: 0. }, st) }
fn ell(x: f64, y: f64, rx: f64, ry: f64, st: Style) -> Node { Node::new("e", Kind::Ellipse { cx: x, cy: y, rx, ry, arc: None }, st) }
fn svg(d: &str, st: Style) -> Node { Node::new("p", Kind::Path(bez_to_subs(&BezPath::from_svg(d).unwrap())), st) }
fn star(x: f64, y: f64, r: f64, st: Style) -> Node { Node::new("s", Kind::Star { cx: x, cy: y, n: 5, r1: r, r2: r * 0.45, rot: 0., poly: false }, st) }
fn line(k: Color, w: f64) -> Stroke { Stroke::new(k, w) }
fn strk(s: Stroke) -> AppItem { AppItem::stroke(s) }
fn grad(kind: GradKind, st: &[(f32, Color)], p0: (f64, f64), p1: (f64, f64)) -> Paint {
    Paint::Grad { kind, stops: st.iter().map(|s| Stop { t: s.0, color: s.1.clone() }).collect(), p0: p0.into(), p1: p1.into(), ratio: 1., spread: Spread::Pad, focus: kurbo::Vec2::ZERO }
}
fn free(x: f64, y: f64, s: f64) -> Paint { Paint::Freeform(vec![(Point::new(x - s, y - s), c(255, 60, 250)), (Point::new(x + s, y - s), c(255, 205, 60)), (Point::new(x, y + s), c(60, 200, 90))]) }
fn diff(x: f64, y: f64, s: f64) -> Paint { Paint::Diffusion(vec![DiffCurve { path: SubPath { nodes: vec![PNode::corner(Point::new(x - s, y - s)), PNode::corner(Point::new(x + s, y + s))], closed: false }, left: c(255, 90, 40), right: c(40, 60, 200) }]) }
fn grp(v: Vec<Node>) -> Node { Node::group("g", v.into_iter().map(Arc::new).collect(), false) }
fn clip(v: Vec<Node>) -> Node { let mut g = grp(v); if let Kind::Group { clip, .. } = &mut g.kind { *clip = true } g }
fn with(mut n: Node, f: impl FnOnce(&mut Node)) -> Node { f(&mut n); n }
fn shadow(dx: f64, dy: f64, b: f64) -> Option<Shadow> { Some(Shadow { dx, dy, blur: b, color: ca(0, 0, 0, 0.6), spread: 0., soft: false }) }
fn doc(v: Vec<Node>) -> Doc { doc_of(200., 200., v) }
fn doc_of(w: f64, h: f64, v: Vec<Node>) -> Doc {
    let mut d = Doc::new(w, h);
    let l = d.layers[0].id;
    v.into_iter().for_each(|n| drop(ops::add(&mut d, l, n)));
    d
}
fn photo(w: u32, h: u32, fmt: image::ImageFormat, alpha: bool) -> Node {
    let im = image::RgbaImage::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        let r = ((u - 0.5).hypot(v - 0.5) * 2.2).min(1.);
        image::Rgba([(u * 255.) as u8, (v * 255.) as u8, if ((u * 12.) as i32 + (v * 12.) as i32) % 2 == 0 { 200 } else { 60 }, if alpha { ((1. - r) * 255.) as u8 } else { 255 }])
    });
    let mut b = std::io::Cursor::new(vec![]);
    let im = image::DynamicImage::ImageRgba8(im);
    let im = if fmt == image::ImageFormat::Jpeg { image::DynamicImage::ImageRgb8(im.to_rgb8()) } else { im };
    im.write_to(&mut b, fmt).unwrap();
    Node::new("foto", Kind::Image(ImageData { bytes: Arc::new(b.into_inner()), w, h, video: None }), vec![])
}
pub fn cases() -> Vec<(&'static str, Doc)> {
    use GradKind::*;
    let mut v: Vec<(&'static str, Doc)> = vec![];
    let (blu, red, ink, gold) = (c(58, 134, 255), c(220, 40, 40), c(25, 30, 45), c(245, 158, 11));
    let spot = |t: f32| Color { space: Space::Spot("Oro & <Co> \"1\"".into(), [0.1, 0.3, 0.9, 0.1], t), a: 1. };
    v.push(("01_rgb_in_cmyk", { let mut d = doc(vec![rect(20., 20., 160., 160., vec![sol(blu.clone())])]); d.cmyk = true; d }));
    v.push(("02_tinta_piatta", doc(vec![rect(20., 20., 75., 160., vec![sol(spot(1.))]), rect(105., 20., 75., 160., vec![sol(spot(0.35))])])));
    v.push(("03_neri", doc(vec![rect(20., 20., 80., 160., vec![sol(Color::cmyk(0., 0., 0., 1.))]), rect(100., 20., 80., 160., vec![sol(Color::cmyk(0.6, 0.4, 0.4, 1.))])])));
    v.push(("04_sovrastampa", doc(vec![ell(80., 100., 60., 60., vec![sol(Color::cmyk(1., 0., 0., 0.))]), ell(120., 100., 60., 60., vec![AppItem { overprint: true, ..sol(Color::cmyk(0., 0., 1., 0.)) }])])));
    v.push(("06_gradiente_rosso_verde", doc(vec![rect(10., 10., 180., 85., vec![AppItem::fill(grad(Linear, &[(0., c(255, 0, 0)), (1., c(0, 255, 0))], (10., 0.), (190., 0.)))]), rect(10., 105., 180., 85., vec![AppItem::fill(grad(Radial, &[(0., c(0, 0, 255)), (1., c(255, 255, 0))], (100., 147.), (190., 147.)))])])));
    v.push(("07_gradiente_trasparente", doc(vec![
        rect(10., 10., 180., 55., vec![AppItem::fill(grad(Linear, &[(0., c(255, 0, 0)), (1., ca(0, 0, 0, 0.))], (10., 0.), (190., 0.)))]),
        rect(10., 72., 180., 55., vec![AppItem::fill(grad(Linear, &[(0., c(255, 0, 0)), (1., ca(255, 0, 0, 0.))], (10., 0.), (190., 0.)))]),
        rect(10., 134., 180., 55., vec![AppItem::fill(grad(Conic, &[(0., c(255, 0, 0)), (1., ca(255, 255, 255, 0.))], (100., 160.), (190., 160.)))])])));
    v.push(("08_alfa_minima", doc(vec![rect(10., 10., 85., 180., vec![sol(ca(255, 0, 0, 0.004))]), rect(105., 10., 85., 180., vec![AppItem { opacity: 0., ..sol(red.clone()) }]), with(rect(60., 60., 80., 80., vec![sol(blu.clone())]), |n| n.opacity = 0.)])));
    let con = |x: f64, y: f64| grad(Conic, &[(0., c(255, 230, 0)), (0.5, c(230, 0, 90)), (1., c(20, 30, 120))], (x, y), (x + 50., y + 20.));
    v.push(("09_conico", doc(vec![ell(100., 100., 90., 90., vec![AppItem::fill(con(100., 100.))])])));
    v.push(("10_conico_forme", doc(vec![star(60., 60., 55., vec![AppItem::fill(con(60., 60.))]), rect(5., 125., 190., 12., vec![AppItem::fill(con(100., 131.))]), with(demo::text("S", 0., 0., 90., 700, ink.clone()), |n| { n.xf = Affine::translate((125., 90.)) * Affine::rotate(0.5); n.style = vec![AppItem::fill(con(30., -30.))] }), rect(20., 150., 160., 30., vec![strk(Stroke { paint: con(100., 165.), ..line(ink.clone(), 10.) })])])));
    v.push(("11_punti_liberi", doc(vec![star(100., 100., 95., vec![AppItem::fill(free(100., 100., 50.))])])));
    v.push(("12_diffusione", doc(vec![Node::new("d", Kind::Rect { x: 20., y: 20., w: 160., h: 160., r: 40. }, vec![AppItem::fill(diff(100., 100., 60.))])])));
    v.push(("13_diffusione_fuori_tavola", doc(vec![with(rect(-60., -60., 120., 120., vec![AppItem::fill(diff(0., 0., 45.))]), |n| n.xf = Affine::translate((150., 60.)) * Affine::rotate(37f64.to_radians())), with(star(0., 0., 60., vec![AppItem::fill(free(0., 0., 30.))]), |n| n.xf = Affine::translate((40., 160.)) * Affine::rotate(37f64.to_radians()))])));
    v.push(("14_dieci_diffusioni", doc((0..10).map(|i| { let (x, y) = (30. + (i % 4) as f64 * 45., 35. + (i / 4) as f64 * 60.); ell(x, y, 20., 26., vec![AppItem::fill(diff(x, y, 14.))]) }).collect())));
    v.push(("15_immagine_webp", doc(vec![with(photo(160, 160, image::ImageFormat::WebP, true), |n| n.xf = Affine::translate((20., 20.)))])));
    let modes: Vec<BlendMode> = BlendMode::ALL.iter().map(|m| m.0).collect();
    v.push(("16_metodi_di_fusione", { let mut w = vec![rect(0., 0., 200., 100., vec![AppItem::fill(grad(Linear, &[(0., c(240, 80, 40)), (1., c(40, 160, 220))], (0., 0.), (200., 0.)))]), rect(0., 100., 200., 100., vec![sol(c(120, 180, 90))])];
        for (i, m) in modes.iter().enumerate() { let (x, y) = (5. + (i % 4) as f64 * 49., 5. + (i / 4) as f64 * 49.); w.push(with(rect(x, y, 43., 43., vec![AppItem::fill(grad(Linear, &[(0., c(250, 210, 30)), (1., c(110, 20, 160))], (x, y), (x, y + 43.)))]), |n| n.mode = *m)) } doc(w) }));
    v.push(("17_fusione_in_gruppo", doc(vec![rect(0., 0., 200., 200., vec![sol(c(250, 200, 80))]), with(grp(vec![with(ell(55., 100., 45., 45., vec![sol(blu.clone())]), |n| n.mode = BlendMode::Multiply)]), |n| n.opacity = 0.7),
        grp(vec![with(ell(145., 55., 45., 45., vec![sol(blu.clone())]), |n| n.mode = BlendMode::Multiply)]), clip(vec![with(rect(100., 110., 90., 80., vec![sol(blu.clone())]), |n| n.mode = BlendMode::Multiply), ell(145., 150., 42., 38., vec![sol(ink.clone())])])])));
    v.push(("18_opacita_bordo", doc(vec![with(rect(30., 30., 140., 140., vec![sol(blu.clone()), strk(line(red.clone(), 24.))]), |n| n.opacity = 0.5)])));
    v.push(("19_ombra_grande", doc_of(400., 400., vec![with(rect(100., 100., 100., 100., vec![sol(blu.clone())]), |n| n.shadow = shadow(40., 40., 60.))])));
    v.push(("20_sfocatura_su_linea", doc(vec![with(svg("M20 40H180", vec![strk(line(red.clone(), 6.))]), |n| n.blur = 4.), with(svg("M100 60V190", vec![strk(line(blu.clone(), 6.))]), |n| n.shadow = shadow(12., 0., 3.))])));
    v.push(("21_opacita_ombra_ritaglio", doc(vec![with(rect(40., 40., 140., 140., vec![sol(blu.clone())]), |n| { n.opacity = 0.5; n.shadow = shadow(10., 10., 5.); n.crop = Some(Rect::new(40., 40., 120., 140.)) }), with(clip(vec![rect(20., 120., 100., 70., vec![sol(gold.clone())]), ell(60., 155., 30., 30., vec![sol(ink.clone())])]), |n| { n.opacity = 0.6; n.shadow = shadow(8., 4., 3.) })])));
    v.push(("22_ombra_di_gruppo", doc(vec![with(grp(vec![ell(75., 90., 50., 50., vec![sol(gold.clone())]), rect(80., 60., 90., 80., vec![sol(blu.clone())])]), |n| n.shadow = shadow(12., 12., 6.))])));
    v.push(("22b_ombra_diffusa", doc(vec![with(rect(50., 40., 60., 50., vec![sol(blu.clone())]), |n| n.shadow = Some(Shadow::soft())), with(star(135., 140., 30., vec![sol(gold.clone())]), |n| n.shadow = Some(Shadow { spread: 0.8, color: ca(220, 0, 90, 0.9), blur: 8., ..Shadow::soft() }))])));
    v.push(("23_effetti_scalati", doc(vec![with(rect(2., 2., 6., 6., vec![sol(blu.clone())]), |n| { n.xf = Affine::scale(10.); n.shadow = shadow(1., 1., 0.5) }), with(rect(1200., 200., 600., 600., vec![sol(gold.clone())]), |n| { n.xf = Affine::scale(0.1); n.blur = 40. }), with(grp(vec![with(rect(2., 12., 6., 6., vec![sol(red.clone())]), |n| n.shadow = shadow(1., 1., 0.4))]), |n| n.xf = Affine::scale(10.)),
        with(grp(vec![with(rect(40., 24., 25., 12., vec![sol(ink.clone())]), |n| { n.blur = 1.5; n.shadow = shadow(5., 5., 1.) })]), |n| n.xf = Affine::scale_non_uniform(2.5, 5.))])));
    let al = |a, w| Stroke { align: a, ..line(red.clone(), w) };
    v.push(("25_contorno_interno_esterno", doc(vec![with(star(55., 60., 50., vec![sol(blu.clone()), strk(al(Align::Inside, 8.))]), |n| n.opacity = 0.6), star(145., 60., 42., vec![sol(blu.clone()), strk(al(Align::Outside, 8.))]), svg("M20 130L100 190L180 130", vec![strk(al(Align::Inside, 10.))])])));
    v.push(("26_interno_con_foro", doc(vec![with(svg("M20 20H180V180H20ZM70 70V130H130V70Z", vec![sol(blu.clone()), strk(al(Align::Inside, 10.))]), |_| ()), with(demo::text("8", 78., 118., 60., 700, blu.clone()), |n| n.style.push(strk(al(Align::Inside, 2.))))])));
    v.push(("27_angoli_acuti", doc(vec![svg("M20 20L180 24L20 28", vec![strk(line(ink.clone(), 6.))]), svg("M20 60L150 90L20 120", vec![strk(line(ink.clone(), 8.))]), svg("M20 140L110 170L20 190Z", vec![strk(line(red.clone(), 8.))]), svg("M130 190L160 135L190 190", vec![strk(Stroke { join: Join::Bevel, ..line(blu.clone(), 10.) })])])));
    let da = |d: &[f64], o: f64, cap| Stroke { dash: d.to_vec(), dash_off: o, cap, ..line(ink.clone(), 8.) };
    v.push(("28_tratteggio_dispari", doc(vec![svg("M10 40H190", vec![strk(da(&[10., 5., 2.], 0., Cap::Butt))]), svg("M10 100C60 20 140 180 190 100", vec![strk(da(&[14., 6., 3.], 0., Cap::Butt))]), svg("M10 170H190", vec![strk(da(&[12.], 0., Cap::Butt))])])));
    v.push(("29_puntini", doc(vec![svg("M15 40H185", vec![strk(da(&[0., 12.], 0., Cap::Round))]), svg("M15 90H185", vec![strk(da(&[0., 14.], 0., Cap::Square))]), with(svg("M5 45H60", vec![strk(Stroke { width: 3., ..da(&[0., 5.], 0., Cap::Round) })]), |n| n.xf = Affine::scale(3.)), ell(100., 172., 80., 20., vec![strk(da(&[0., 11.], 0., Cap::Round))])])));
    v.push(("30_inizio_tratteggio", doc(vec![rect(15., 15., 80., 80., vec![strk(da(&[20., 9.], -7.5, Cap::Butt))]), ell(150., 55., 38., 38., vec![strk(da(&[20., 9.], 4.25, Cap::Butt))]), Node::new("r", Kind::Rect { x: 15., y: 115., w: 80., h: 70., r: 20. }, vec![strk(da(&[20., 9.], 0., Cap::Butt))]), star(150., 150., 40., vec![strk(da(&[13., 5.], 3., Cap::Butt))])])));
    v.push(("31_scala_non_uniforme", doc(vec![with(ell(30., 60., 22., 50., vec![sol(gold.clone()), strk(line(ink.clone(), 8.))]), |n| n.xf = Affine::scale_non_uniform(3., 0.5)), with(rect(10., 160., 45., 200., vec![strk(da(&[10., 6.], 0., Cap::Round))]), |n| n.xf = Affine::scale_non_uniform(3., 0.5))])));
    let tip = |s, e, st: Stroke| Stroke { start: Some(s), end: Some(e), ..st };
    v.push(("32_quattro_contorni_frecce", doc(vec![svg("M35 150C60 20 130 190 170 50", vec![strk(line(ink.clone(), 34.)), strk(line(red.clone(), 26.)), strk(line(gold.clone(), 18.)), strk(tip(Tip::Dot, Tip::Triangle, line(blu.clone(), 8.)))])])));
    v.push(("33_frecce_grosse", doc(vec![svg("M30 40H170", vec![strk(tip(Tip::Bar, Tip::Stealth, line(ink.clone(), 12.)))]), svg("M30 100C80 60 120 140 170 100", vec![strk(Stroke { tip_size: 0.8, ..tip(Tip::Open, Tip::Open, line(red.clone(), 10.)) })]), svg("M40 165H165", vec![strk(Stroke { profile: vec![(0., 0.3, 0.3), (1., 1.5, 1.5)], ..tip(Tip::Diamond, Tip::Triangle, line(blu.clone(), 9.)) })])])));
    v.push(("34_frecce_colorate", doc(vec![svg("M20 50H180", vec![AppItem { opacity: 0.5, ..strk(tip(Tip::Triangle, Tip::Triangle, line(red.clone(), 9.))) }]), svg("M20 110H180", vec![strk(tip(Tip::Dot, Tip::Diamond, line(spot(1.), 9.)))]), with(svg("M20 160H180", vec![strk(tip(Tip::Bar, Tip::Open, line(blu.clone(), 9.)))]), |n| n.opacity = 0.4)])));
    v.push(("35_pennelli", doc(BrushKind::ALL.iter().enumerate().map(|(i, b)| { let y = 20. + i as f64 * 26.; svg(&format!("M15 {y}C70 {} 130 {} 185 {y}", y - 18., y + 18.), vec![strk(Stroke { brush: Some(b.0), ..line(ink.clone(), 13.) })]) }).collect())));
    v.push(("36_larghezza_zero", doc(vec![svg("M20 60C80 0 120 120 180 60", vec![strk(Stroke { profile: vec![(0., 1., 1.), (0.5, 0., 0.), (1., 1., 1.)], ..line(ink.clone(), 20.) })]), svg("M20 140C80 80 120 200 180 140", vec![strk(Stroke { profile: vec![(0., 0., 0.), (0.5, 1., 1.), (1., 0., 0.)], ..line(red.clone(), 20.) })])])));
    let net = |bg: Option<Color>| { let q = |x: f64, y: f64, k| rect(x, y, 80., 80., vec![sol(k)]); let mut w: Vec<Node> = bg.into_iter().map(|b| rect(0., 0., 200., 200., vec![sol(b)])).collect(); let n0 = w.len(); w.extend([q(20.3, 20.3, c(231, 111, 81)), q(100.3, 20.3, c(42, 157, 143)), svg("M20.3 100.3H100.3L90 185L25 170Z", vec![sol(c(233, 196, 106))]), svg("M100.3 100.3H180.3L170 180L90 185Z", vec![sol(c(38, 70, 83))])]); let mut d = doc(w); let ids: Vec<Id> = d.layers[0].children().unwrap()[n0..].iter().map(|n| n.id).collect(); ops::network(&mut d, &ids).unwrap(); d };
    v.push(("37_bordi_condivisi_bianco", net(None)));
    v.push(("37b_bordi_condivisi_nero", net(Some(Color::black()))));
    let weave = |a: f32| { let ring = |x: f64, y: f64, k: Color| ell(x, y, 45., 45., vec![AppItem { opacity: a, ..strk(line(k, 12.)) }]); let mut d = doc(vec![ring(70., 80., blu.clone()), ring(130., 80., red.clone()), ring(100., 130., gold.clone())]);
        let i: Vec<Id> = d.layers[0].children().unwrap().iter().map(|n| n.id).collect(); d.weaves = vec![Weave { upper: i[1], lower: i[0], at: Point::new(100., 46.) }, Weave { upper: i[2], lower: i[1], at: Point::new(141., 122.) }, Weave { upper: i[2], lower: i[0], at: Point::new(56., 122.) }]; d };
    v.push(("38_intreccio", weave(1.)));
    v.push(("39_intreccio_semitrasparente", weave(0.5)));
    v.push(("40_morph", { let mut d = doc_of(600., 420., vec![]); let l = d.layers[0].id; let rows: Vec<(Node, Node)> = vec![
        (rect(20., 20., 80., 60., vec![sol(blu.clone())]), with(star(540., 50., 45., vec![AppItem::fill(free(540., 50., 25.))]), |n| n.corners.r = 4.)),
        (ell(60., 130., 38., 38., vec![AppItem::fill(free(60., 130., 20.))]), star(540., 130., 42., vec![AppItem::fill(free(540., 130., 20.))])),
        (rect(20., 180., 80., 60., vec![AppItem::fill(grad(Linear, &[(0., c(255, 80, 0)), (1., c(255, 230, 0))], (20., 0.), (100., 0.)))]), ell(540., 210., 38., 38., vec![AppItem::fill(grad(Radial, &[(0., Color::white()), (1., c(120, 0, 200))], (540., 210.), (578., 210.)))])),
        (star(60., 290., 40., vec![AppItem::fill(grad(Linear, &[(0., c(0, 120, 255)), (1., c(0, 255, 160))], (20., 290.), (100., 290.)))]), star(540., 290., 40., vec![AppItem::fill(grad(Linear, &[(0., c(255, 0, 100)), (1., c(255, 220, 0))], (540., 250.), (540., 330.)))])),
        (ell(60., 370., 38., 38., vec![sol(blu.clone())]), rect(500., 340., 80., 60., vec![AppItem::fill(diff(540., 370., 26.))]))];
        for (a, b) in rows { let (a, b) = (ops::add(&mut d, l, a), ops::add(&mut d, l, b)); ops::blend(&mut d, a, b, 5).unwrap(); } d }));
    v.push(("41_estrusione_piega", doc(vec![with(star(65., 70., 40., vec![sol(gold.clone())]), |n| n.extrude = Some(Extrude { depth: 40., rx: 22., ry: -30., rz: 0., persp: 800. })), with(rect(110., 110., 75., 75., vec![sol(blu.clone())]), |n| n.fold = Some(Fold { pos: 0.7, angle: -45., back: Color::rgb8(240, 232, 215), shade: 0.35 }))])));
    v.push(("42_cloni", { let mut d = doc(vec![with(star(50., 50., 40., vec![sol(gold.clone()), strk(line(ink.clone(), 4.))]), |n| n.shadow = shadow(5., 5., 2.))]); let (l, o) = (d.layers[0].id, d.layers[0].children().unwrap()[0].id);
        for (x, y, a, op) in [(100., 0., 0., 1.), (30., 110., 0.6, 0.5), (190., 90., 2.4, 1.)] { ops::add(&mut d, l, with(Node::new("clone", Kind::Clone(o), vec![]), |n| { n.xf = Affine::translate((x, y)) * Affine::rotate(a); n.opacity = op })); } d }));
    v.push(("43_regole_di_riempimento", { let p = "M100 10L155 185L12 75H188L45 185Z"; let half = |x: f64, eo| with(svg(p, vec![AppItem { look: Look::Fill { paint: Paint::Solid(blu.clone()), evenodd: eo }, ..sol(ink.clone()) }]), |n| n.xf = Affine::translate((x, 50.)) * Affine::scale(0.5)); doc(vec![half(0., false), half(100., true)]) }));
    v.push(("44_raggio_angoli", doc([(Which::All, 0., 12.), (Which::Convex, 100., 12.), (Which::Concave, 0., 40.), (Which::Convex, 100., 60.)].iter().enumerate().map(|(i, (w, x, r))| { let y = (i / 2) as f64 * 100.; with(svg(&format!("M{} {}h80v35h-45v45h-35z", x + 10., y + 10.), vec![sol(blu.clone())]), |n| n.corners = Corners { r: *r, which: *w }) }).collect())));
    v.push(("45_archi", doc([(ArcMode::Pie, 200., 30.), (ArcMode::Chord, 300., 200.), (ArcMode::Open, 10., 350.)].iter().enumerate().map(|(i, (m, a0, a1))| with(Node::new("a", Kind::Ellipse { cx: 0., cy: 0., rx: 90., ry: 24., arc: Some(EArc { a0: *a0, a1: *a1, mode: *m }) }, vec![sol(gold.clone()), strk(line(ink.clone(), 3.))]), |n| n.xf = Affine::translate((100., 40. + i as f64 * 60.)) * Affine::rotate(0.2) * Affine::scale_non_uniform(0.9, 1.2))).collect())));
    v.push(("46_testo_piccolo", doc((0..12).map(|i| demo::text("Quando il testo è piccolo, 0123456789 AaBb", 8., 14. + i as f64 * 16., 7. + i as f64 * 0.27, 400, ink.clone())).collect())));
    let fam = |f: &str, s: &str, y: f64, z: f64, w: u16| with(demo::text(s, 8., y, z, w, ink.clone()), |n| if let Kind::Text(t) = &mut n.kind { t.family = f.into() });
    v.push(("47_font_variabili", doc(vec![fam("Inter Variable", "AEKMW", 60., 48., 600), fam("Inter", "AEKMW &8", 120., 40., 800), fam("Roboto", "AEKMWt", 180., 48., 700)])));
    v.push(("48_legature", doc(vec![demo::text("fi fl ffi affine", 8., 50., 24., 400, ink.clone()), demo::text("àèÈüçñ É Ÿ", 8., 100., 28., 400, ink.clone()), demo::text("AV To We LT", 8., 150., 28., 400, ink.clone())])));
    v.push(("49_pesi_corsivo", doc([(300, false), (400, true), (700, false), (900, true)].iter().enumerate().map(|(i, (w, it))| with(demo::text("Peso Hamburg", 8., 45. + i as f64 * 42., 26., *w, ink.clone()), |n| if let Kind::Text(t) = &mut n.kind { t.italic = *it })).collect())));
    v.push(("50_testo_su_tracciato", { let mut d = doc(vec![with(ell(100., 100., 60., 60., vec![]), |_| ()), with(svg("M10 190Q100 150 190 190", vec![strk(line(ca(0, 0, 0, 0.), 1.))]), |_| ())]); let (l, i): (Id, Vec<Id>) = (d.layers[0].id, d.layers[0].children().unwrap().iter().map(|n| n.id).collect());
        for (k, s) in i.iter().zip(["testo in cerchio chiuso", "lungo un arco aperto"]) { ops::add(&mut d, l, with(demo::text(s, 0., 0., 18., 400, red.clone()), |n| { n.xf = Affine::IDENTITY; if let Kind::Text(t) = &mut n.kind { t.on_path = Some(*k) } })); } d }));
    v.push(("51_riquadro_di_testo", doc(vec![with(demo::text("Il veloce cane marrone salta sopra la volpe pigra, poi torna indietro e ricomincia.\n\nSecondo paragrafo.", 15., 15., 16., 400, ink.clone()), |n| if let Kind::Text(t) = &mut n.kind { t.box_w = Some(170.) })])));
    v.push(("52_caratteri_speciali", doc(vec![demo::text("a   b\tc\n\n✓ ® ™ € — “q”", 10., 50., 26., 400, ink.clone())])));
    v.push(("53_tre_effetti", doc(vec![with(rect(50., 60., 100., 60., vec![sol(blu.clone())]), |n| n.effects = vec![Effect::Offset(8.), Effect::Roughen { size: 3., detail: 8., seed: 4 }, Effect::Arc(90.)])])));
    v.push(("54_ripeti_e_specchio", doc(vec![with(star(100., 100., 25., vec![AppItem::fill(grad(Linear, &[(0., red.clone()), (1., gold.clone())], (75., 75.), (125., 125.)))]), |n| { n.effects = vec![Effect::RepeatRadial { n: 7, radius: 55. }]; n.shadow = shadow(6., 6., 3.) })])));
    v.push(("55_prospettiva", doc(vec![with(rect(30., 30., 140., 60., vec![AppItem::fill(grad(Linear, &[(0., red.clone()), (1., blu.clone())], (30., 0.), (170., 0.)))]), |n| n.effects = vec![Effect::Perspective([Point::new(30., 20.), Point::new(180., 40.), Point::new(180., 70.), Point::new(30., 95.)])]), with(demo::text("Prosp", 25., 170., 50., 700, ink.clone()), |n| n.effects = vec![Effect::Perspective([Point::new(0., -40.), Point::new(150., -30.), Point::new(150., -5.), Point::new(0., 12.)])])])));
    v.push(("56_scala_negativa", doc(vec![with(demo::text("Rifl", 0., 0., 50., 700, blu.clone()), |n| { n.xf = Affine::translate((150., 70.)) * Affine::scale_non_uniform(-1., 1.); n.shadow = shadow(8., 8., 2.) }), with(svg("M0 0H120V60", vec![strk(da(&[16., 7.], 0., Cap::Butt))]), |n| { n.xf = Affine::translate((160., 110.)) * Affine::scale_non_uniform(-1., 1.); n.shadow = shadow(8., 8., 2.) }),
        with(grp(vec![with(rect(0., 0., 30., 30., vec![sol(red.clone())]), |n| n.shadow = shadow(10., 4., 2.))]), |n| n.xf = Affine::translate((60., 130.)) * Affine::rotate(2.)), with(grp(vec![with(rect(0., 0., 25., 25., vec![sol(gold.clone())]), |n| { n.shadow = shadow(10., 4., 2.); n.opacity = 0.9 })]), |n| n.xf = Affine::translate((150., 130.)) * Affine::scale_non_uniform(-1., 1.))])));
    v.push(("57_gomma_coltello", { let mut d = doc(vec![ell(100., 100., 80., 80., vec![sol(gold.clone()), strk(line(ink.clone(), 5.))])]); let i = d.layers[0].children().unwrap()[0].id;
        let k = geom::stroke_outline(&BezPath::from_svg("M0 60L200 140").unwrap(), &Stroke::new(Color::black(), 0.01), 0.01); let _ = k;
        let s = ops::cut(&mut d, &[i], &BezPath::from_svg("M0 60L200 140").unwrap(), Some((Point::new(0., 60.), Point::new(200., 140.)))); ops::cut(&mut d, &s, &kurbo::Circle::new((130., 60.), 25.).to_path(0.1), None); d }));
    v.push(("58_grafo", { let mut d = doc(vec![]); let l = d.layers[0].id; let g = crate::nodes::Graph::starter(); ops::add(&mut d, l, with(Node::new("grafo", Kind::Graph(g), vec![sol(blu.clone())]), |n| n.xf = Affine::translate((100., 100.)) * Affine::scale(0.4))); d }));
    v.push(("60_ritaglio_immagine", doc(vec![with(photo(160, 160, image::ImageFormat::Png, true), |n| { n.crop = Some(Rect::new(30., 20., 130., 120.)); n.xf = Affine::translate((40., 0.)) * Affine::rotate(23f64.to_radians()) })])));
    v.push(("61_ritagli_annidati", doc(vec![with(clip(vec![clip(vec![rect(0., 0., 200., 200., vec![AppItem::fill(grad(Linear, &[(0., red.clone()), (1., blu.clone())], (0., 0.), (200., 200.)))]), ell(100., 100., 80., 80., vec![sol(ink.clone())])]), star(100., 100., 95., vec![sol(ink.clone())])]), |n| n.crop = Some(Rect::new(20., 20., 200., 130.)))])));
    v.push(("62_maschera_vuota", doc(vec![with(clip(vec![rect(10., 10., 50., 50., vec![sol(red.clone())]), rect(120., 120., 50., 50., vec![sol(ink.clone())])]), |n| n.shadow = shadow(5., 5., 3.)), with(grp(vec![]), |n| { n.shadow = shadow(5., 5., 3.); n.opacity = 0.5 }), rect(80., 80., 0., 40., vec![sol(red.clone())]), ell(100., 100., 5., 5., vec![sol(blu.clone())])])));
    v.push(("63_foto_grande", doc(vec![with(photo(2000, 1500, image::ImageFormat::Jpeg, false), |n| n.xf = Affine::translate((20., 40.)) * Affine::scale(0.08))])));
    v.push(("64_ricalco", { let Kind::Image(i) = photo(200, 200, image::ImageFormat::Png, false).kind else { panic!() }; doc(vec![rect(0., 0., 200., 200., vec![sol(Color::black())]), ops::trace(&i, 5, 4).unwrap()]) }));
    v.push(("65_millimetri", { let k = 96. / 25.4; doc_of(210. * k, 297. * k, vec![rect(10. * k, 10. * k, 190. * k, 277. * k, vec![strk(line(red.clone(), k))]), ell(105. * k, 148.5 * k, 50. * k, 50. * k, vec![sol(blu.clone())])]) }));
    v.push(("66_fuori_tavola", { let mut d = doc(vec![rect(120., 120., 200., 200., vec![sol(blu.clone())]), ell(0., 0., 60., 60., vec![sol(gold.clone())])]); d.bleed = 11.; d }));
    v.push(("67_tre_tavole", { let mut d = doc_of(150., 150., vec![with(rect(110., 40., 40., 40., vec![sol(blu.clone())]), |n| n.shadow = shadow(20., 0., 8.)), ell(275., 75., 50., 50., vec![sol(gold.clone())]), star(75., 260., 50., vec![sol(red.clone())])]); d.boards.push(Artboard { name: "due".into(), rect: Rect::new(200., 0., 350., 150.) }); d.boards.push(Artboard { name: "tre".into(), rect: Rect::new(0., 200., 150., 320.) }); d }));
    v.push(("68_coordinate_negative", { let mut d = doc(vec![with(ell(-120., -30., 50., 50., vec![AppItem::fill(grad(Radial, &[(0., gold.clone()), (1., red.clone())], (-120., -30.), (-70., -30.)))]), |n| n.shadow = shadow(8., 8., 4.)), clip(vec![rect(-80., 0., 120., 80., vec![AppItem::fill(con(-20., 40.))]), star(-20., 40., 40., vec![sol(ink.clone())])]), star(20., -50., 40., vec![AppItem::fill(free(20., -50., 20.))])]); d.boards[0].rect = Rect::new(-200., -100., 80., 100.); d.guides = vec![(true, 0.), (false, 0.)]; d.persp.on = true; d }));
    v.push(("72_valori_degeneri", doc(vec![rect(20., 20., 60., 60., vec![sol(blu.clone())]), with(rect(100., 20., 60., 60., vec![sol(red.clone())]), |n| n.xf = Affine::scale_non_uniform(0., 1.)), svg("M50 150L50 150", vec![strk(Stroke { cap: Cap::Round, ..line(ink.clone(), 20.) })]), with(rect(100., 120., 40., 40., vec![sol(gold.clone())]), |n| { n.xf = Affine::new([f64::NAN, 0., 0., 1., 0., 0.]); n.blur = 2. }), with(ell(150., 150., 30., 30., vec![AppItem::fill(grad(Linear, &[(0., red.clone()), (1., blu.clone())], (150., 150.), (150., 150.)))]), |_| ())])));
    v.push(("73_nomi_difficili", { let mut d = doc(vec![with(rect(20., 20., 160., 160., vec![sol(spot(0.7))]), |n| n.name = "A & B <100%> \"Test\" 'Ok' --> ]]> \u{1}\u{b}\u{fffe}\u{0} é 🎨".into())]); let l = d.layers[0].id; d.edit(l, |n| n.name = "A & B <1>".into()); d }));
    v.push(("75_icona_16", doc_of(16., 16., vec![svg("M8 1.2C10.3 3.9 14.9 5.1 14.7 8.3C14.5 11.6 11.2 14.8 8 14.6C4.7 14.5 1.3 11.4 1.4 8.1C1.5 4.9 5.8 4 8 1.2Z", vec![sol(blu.clone()), strk(line(ink.clone(), 0.35))]), with(svg("M0.004 0.0055C0.0061 0.0042 0.0088 0.0043 0.0103 0.0058C0.0117 0.0079 0.0085 0.0104 0.0073 0.0118Z", vec![sol(gold.clone())]), |n| n.xf = Affine::scale(1000.))])));
    // ---- motivi
    let pat = |id: Id, x: Affine| AppItem::fill(Paint::Pattern { id, xf: x, fixed: false });
    let set = |d: &mut Doc, k: usize, col: &Color| { let mut p = crate::pattern::preset(k, col); p.id = 1000 + d.patterns.len() as u64; let id = p.id; d.patterns.push(p); id };
    v.push(("76_motivi", { let mut d = doc(vec![]); let l = d.layers[0].id; for k in 0..6 { let id = set(&mut d, k, &[&blu, &red, &gold, &ink][k % 4]); ops::add(&mut d, l, rect(8. + 64. * (k % 3) as f64, 20. + 90. * (k / 3) as f64, 58., 80., vec![sol(c(245, 245, 235)), pat(id, Affine::translate((3.3, 1.7)) * Affine::rotate(k as f64 * 0.3) * Affine::scale(0.7))])); } d }));
    v.push(("77_motivo_pieno_senza_fessure", { let mut d = doc(vec![rect(0., 0., 200., 200., vec![sol(ink.clone())])]); let l = d.layers[0].id; d.patterns.push(crate::model::Pattern { id: 1000, name: "à & <b> \"x\"".into(), w: 13.37, h: 9.11, nodes: vec![Arc::new(rect(0., 0., 13.37, 9.11, vec![sol(gold.clone())]))] }); ops::add(&mut d, l, ell(100., 100., 85., 85., vec![pat(1000, Affine::translate((-31.3, -7.7)) * Affine::rotate(37f64.to_radians()))])); d }));
    v.push(("78_motivo_contorno", { let mut d = doc(vec![]); let l = d.layers[0].id; let id = set(&mut d, 1, &red); let k = |a: Align| AppItem::stroke(Stroke { paint: Paint::Pattern { id, xf: Affine::rotate(0.7) * Affine::scale(0.4), fixed: false }, align: a, ..Stroke::new(ink.clone(), 16.) }); for (i, a) in [Align::Inside, Align::Center, Align::Outside].into_iter().enumerate() { ops::add(&mut d, l, star(38. + 62. * i as f64, 100., 28., vec![sol(c(230, 235, 250)), k(a)])); } d }));
    v.push(("79_motivo_effetti", { let mut d = doc(vec![]); let l = d.layers[0].id; let mut a = vec![with(ell(12., 12., 8., 8., vec![sol(gold.clone())]), |n| n.shadow = shadow(3., 3., 2.)), rect(24., 2., 14., 14., vec![AppItem::fill(free(31., 9., 7.))]), rect(2., 24., 14., 14., vec![AppItem::fill(grad(GradKind::Conic, &[(0., red.clone()), (1., blu.clone())], (9., 31.), (16., 31.)))])]; a.push(with(demo::text("Ab", 21., 36., 13., 700, ink.clone()), |_| ())); d.patterns.push(crate::model::Pattern { id: 1000, name: "misto".into(), w: 40., h: 40., nodes: a.into_iter().map(Arc::new).collect() });
        ops::add(&mut d, l, with(rect(10., 10., 85., 85., vec![pat(1000, Affine::IDENTITY)]), |n| n.fold = Some(Fold { pos: 0.7, angle: -45., back: c(240, 232, 215), shade: 0.35 })));
        ops::add(&mut d, l, with(rect(115., 25., 60., 60., vec![pat(1000, Affine::scale(0.8))]), |n| n.extrude = Some(Extrude { depth: 30., rx: 22., ry: -30., rz: 0., persp: 800. })));
        ops::add(&mut d, l, with(ell(100., 150., 80., 35., vec![pat(1000, Affine::IDENTITY)]), |n| { n.opacity = 0.7; n.shadow = Some(Shadow::soft()) })); d }));
    v.push(("80_motivo_fusione_e_annidato", { let mut d = doc(vec![]); let l = d.layers[0].id; let a = set(&mut d, 0, &red); let b = set(&mut d, 1, &blu); d.patterns.push(crate::model::Pattern { id: 1009, name: "n".into(), w: 50., h: 50., nodes: vec![Arc::new(rect(4., 4., 42., 42., vec![pat(a, Affine::scale(0.4)), strk(line(ink.clone(), 1.))]))] });
        ops::add(&mut d, l, Node::new("f", Kind::Blend { a: Arc::new(rect(10., 15., 40., 60., vec![pat(a, Affine::IDENTITY)])), b: Arc::new(ell(165., 45., 25., 30., vec![pat(b, Affine::IDENTITY)])), steps: 3, ease: 1. }, vec![]));
        ops::add(&mut d, l, rect(10., 100., 180., 90., vec![pat(1009, Affine::translate((10., 100.)))])); d }));
    v.push(("81_motivo_fitto_nativo", { let mut d = doc(vec![]); let l = d.layers[0].id; let id = set(&mut d, 0, &blu); ops::add(&mut d, l, rect(10., 10., 180., 180., vec![sol(c(250, 245, 230)), pat(id, Affine::rotate(0.4) * Affine::scale(0.12))])); d }));
    // ---- testo con stili misti
    let rich = |s: &str, x: f64, y: f64, z: f64, f: &[(&str, &dyn Fn(&mut Fmt))]| with(demo::text(s, x, y, z, 400, ink.clone()), |n| { let t = n.text_mut().unwrap(); for (w, f) in f { let i = t.s.find(w).unwrap(); t.format(i..i + w.len(), f) } });
    let co = |k: Color| move |f: &mut Fmt| f.style = Some(vec![sol(k.clone())]);
    let big = |f: &mut Fmt| f.size = Some(34.);
    let bold = |f: &mut Fmt| f.weight = Some(700);
    v.push(("82_testo_misto", { let mut d = doc(vec![]); let l = d.layers[0].id; let id = set(&mut d, 0, &red); let (r, b) = (co(red.clone()), co(blu.clone()));
        let g = |f: &mut Fmt| f.style = Some(vec![AppItem::fill(grad(GradKind::Linear, &[(0., red.clone()), (1., blu.clone())], (0., 0.), (60., 0.)))]);
        let out = |f: &mut Fmt| f.style = Some(vec![strk(line(blu.clone(), 0.8))]);
        let half = |f: &mut Fmt| f.style = Some(vec![AppItem { opacity: 0.4, ..sol(ink.clone()) }]);
        let dots = |f: &mut Fmt| { f.style = Some(vec![pat(id, Affine::scale(0.25))]); f.weight = Some(700); f.size = Some(34.) };
        ops::add(&mut d, l, rich("piccolo GRANDE poi", 8., 40., 12., &[("GRANDE", &big), ("piccolo", &bold), ("poi", &r)]));
        ops::add(&mut d, l, rich("fi fl AV To ✓Ω È", 8., 70., 17., &[("i f", &b), ("V", &r), ("Ω", &b)]));
        ops::add(&mut d, l, rich("pieno vuoto sfuma tenue", 8., 98., 15., &[("vuoto", &out), ("sfuma", &g), ("tenue", &half)]));
        ops::add(&mut d, l, rich("a POIS b", 8., 140., 16., &[("POIS", &dots)]));
        ops::add(&mut d, l, with(rich("riquadro con parole di MISURE diverse che va a capo da solo", 8., 150., 9., &[("MISURE", &|f| f.size = Some(16.)), ("a capo", &r)]), |n| n.text_mut().unwrap().box_w = Some(120.))); d }));
    v.push(("83_testo_misto_effetti", { let mut d = doc(vec![svg("M15 190C60 120 130 120 185 190", vec![strk(line(c(200, 200, 200), 0.5))])]); let l = d.layers[0].id; let p = d.layers[0].children().unwrap()[0].id; let (r, b) = (co(red.clone()), co(blu.clone()));
        ops::add(&mut d, l, with(rich("Lungo la curva", 0., 0., 10., &[("curva", &|f| { f.size = Some(28.); r(f) })]), |n| { n.xf = Affine::IDENTITY; n.text_mut().unwrap().on_path = Some(p) }));
        ops::add(&mut d, l, with(rich("Ombra Piega", 14., 45., 26., &[("Piega", &b)]), |n| { n.style.push(AppItem::stroke(Stroke { align: Align::Outside, ..line(gold.clone(), 2.) })); n.shadow = Some(Shadow::soft()); n.fold = Some(Fold { pos: 0.75, angle: 20., back: c(240, 232, 215), shade: 0.35 }) }));
        ops::add(&mut d, l, with(rich("arco TWIST", 40., 100., 22., &[("TWIST", &r)]), |n| n.effects.push(Effect::Arc(50.)))); d }));
    // ---- grafici
    let table = |d: &mut Doc, v: &[&[&str]]| for (r, l) in v.iter().enumerate() { for (i, s) in l.iter().enumerate() { if !s.is_empty() { d.sheet.cells.insert(crate::sheet::cell_name(i, r), s.to_string()); } } };
    let ch = |k: crate::chart::ChartKind, range: &str, x: f64, y: f64, w: f64, h: f64| { let mut g = crate::chart::Chart::new(k, range.into()); (g.x, g.y, g.w, g.h, g.comma, g.title.s) = (x, y, w, h, true, "Vendite 2026".into()); g.title.size = 12.; let i = g.title.s.len() - 4; let k = blu.clone(); g.title.format(i..i + 4, |f| { f.weight = Some(900); f.style = Some(vec![sol(k.clone())]) }); g };
    let node = |g: crate::chart::Chart| Node::new("g", Kind::Chart(g), vec![sol(ink.clone())]);
    use crate::chart::{ChartKind::*, Key};
    v.push(("84_grafici", { let mut d = doc_of(400., 300., vec![]); table(&mut d, &[&["", "Nord", "Sud"], &["gen", "12,5", "-4"], &["feb", "-8", "9"], &["mar", "n/d", "14"], &["apr", "=B2*1.5", "6"]]); let id = set(&mut d, 3, &ink); let l = d.layers[0].id;
        let mut b = ch(Bars, "A1:C5", 10., 10., 185., 135.); b.set_style(Key { s: 1, i: None }, vec![sol(c(230, 230, 230)), pat(id, Affine::scale(0.5))]);
        let mut p = ch(Pie, "A1:C5", 10., 155., 185., 140.); p.values = true;
        for g in [b, ch(Lines, "A1:C5", 205., 10., 185., 135.), p, { let mut g = ch(Bars, "A2:B2", 205., 155., 185., 140.); g.values = true; g }] { ops::add(&mut d, l, node(g)); }
        crate::chart::feed(&mut d); d }));
    v.push(("85_torta_intera_e_trasformata", { let mut d = doc_of(300., 200., vec![]); table(&mut d, &[&["tutto", "7"], &["a", "75"], &["b", "24,95"], &["c", "0,05"]]); let l = d.layers[0].id; ops::add(&mut d, l, node(ch(Pie, "A1:B1", 10., 10., 120., 150.))); let mut g = ch(Pie, "A2:B4", 150., 30., 130., 130.); g.values = true; ops::add(&mut d, l, with(node(g), |n| { n.xf = Affine::rotate_about(0.2, (215., 95.)) * Affine::new([1., 0., 0.15, 1., -12., 0.]); n.shadow = Some(Shadow::soft()) })); crate::chart::feed(&mut d); d }));
    // ---- penna
    v.push(("87_incroci", { let mut d = doc(vec![]); let l = d.layers[0].id;
        let pts: Vec<Point> = (0..=60).map(|k| Point::new(4. + k as f64 * 0.5, 12. + 7. * (k as f64 / 8.).sin())).collect();
        let pen: Vec<crate::pen::Touch> = (0..=60).map(|k| crate::pen::Touch { force: (k as f64 / 19.).sin().abs(), dir: 1., flat: 0.4 }).collect();
        let (w, nib) = crate::pen::profile(&pts, &pen, 0.1);
        let hand = |x: &[Point], s: Stroke| Node::new("t", Kind::Path(bez_to_subs(&geom::fit_curve(x, 0.3, false))), vec![AppItem::stroke(s)]);
        // una pennellata a pressione come mattonella
        d.patterns.push(crate::model::Pattern { id: 1000, name: "mano".into(), w: 38., h: 24., nodes: vec![Arc::new(hand(&pts, Stroke { profile: w.clone(), nib: nib.clone(), cap: Cap::Round, ..line(blu.clone(), 6.) }))] });
        let a = set(&mut d, 1, &red); let b = set(&mut d, 0, &ink);
        ops::add(&mut d, l, rect(8., 8., 88., 60., vec![sol(c(240, 244, 255)), pat(1000, Affine::IDENTITY)]));
        // motivi dentro bordi condivisi
        let k: Vec<Id> = [rect(104., 8., 60., 40., vec![sol(gold.clone())]), rect(134., 28., 58., 40., vec![sol(c(120, 200, 180))])].into_iter().map(|n| ops::add(&mut d, l, n)).collect();
        if let Ok(n) = ops::network(&mut d, &k) { let mut i = 0; d.edit(n, |n| if let Kind::Net(n) = &mut n.kind { for f in &mut n.faces { if f.paint.is_some() { f.paint = Some(Paint::Pattern { id: [a, b, 1000][i % 3], xf: Affine::scale(0.5), fixed: false }); i += 1 } } }); }
        // e nell'intreccio
        let ring = |x: f64, id: Id| with(ell(x, 110., 34., 34., vec![AppItem::stroke(Stroke { paint: Paint::Pattern { id, xf: Affine::scale(0.4), fixed: false }, ..line(ink.clone(), 13.) }), strk(line(c(90, 90, 90), 0.6))]), |_| ());
        let (lo, up) = (ops::add(&mut d, l, ring(60., a)), ops::add(&mut d, l, ring(100., b)));
        d.weaves.push(Weave { upper: up, lower: lo, at: Point::new(80., 82.5) });
        // testo misto lungo una linea disegnata a mano con la penna
        let q: Vec<Point> = (0..=80).map(|k| Point::new(15. + 2.1 * k as f64, 178. + 9. * (k as f64 / 13.).sin())).collect();
        let g = ops::add(&mut d, l, hand(&q, Stroke { profile: w, nib, ..line(c(210, 210, 220), 10.) }));
        ops::add(&mut d, l, with(rich("testo a mano libera", 0., 0., 15., &[("mano", &co(red.clone())), ("libera", &bold)]), |n| { n.xf = Affine::IDENTITY; n.text_mut().unwrap().on_path = Some(g) })); d }));
    v.push(("86_penna", { let mut d = doc(vec![]); let l = d.layers[0].id; for (i, b) in BrushKind::ALL.iter().map(|b| Some(b.0)).chain([None]).enumerate() {
        let p: Vec<Point> = (0..=200).map(|k| { let t = k as f64 / 200. * std::f64::consts::TAU; Point::new(52. + 96. * (i % 2) as f64 + 38. * t.sin(), 28. + 48. * (i / 2) as f64 + 13. * (2. * t).sin()) }).collect();
        let pen: Vec<crate::pen::Touch> = (0..=200).map(|k| crate::pen::Touch { force: 1. - (k as f64 / 100. - 1.).abs(), dir: k as f64 / 60., flat: 0.6 }).collect();
        let (w, nib) = crate::pen::profile(&p, &pen, 0.05);
        ops::add(&mut d, l, with(Node::new("t", Kind::Path(bez_to_subs(&geom::fit_curve(&p, 0.5, false))), vec![AppItem::stroke(Stroke { profile: w, nib, brush: b, cap: Cap::Round, ..line(ink.clone(), 9.) })]), |n| if i == 7 { n.xf = Affine::translate((296., 0.)) * Affine::scale_non_uniform(-1., 1.) })); } d }));
    v
}
/// Le sedici situazioni peggiori in un solo documento.
fn killer() -> Doc {
    let want = ["26_", "47_", "37b", "20_", "19_", "17_", "06_", "12_", "39_", "73_", "56_", "10_", "25_", "61_", "32_", "16_"];
    let all = cases();
    let mut d = doc_of(860., 860., vec![rect(0., 0., 860., 860., vec![sol(c(250, 248, 243))])]);
    d.layers = vec![d.layers[0].clone()];
    let l = d.layers[0].id;
    for (i, w) in want.iter().enumerate() {
        let (_, k) = all.iter().find(|c| c.0.starts_with(w)).unwrap();
        let (x, y, z) = (15. + (i % 4) as f64 * 210., 15. + (i / 4) as f64 * 210., 200. / k.boards[0].rect.width());
        let mut g = Node::group(&k.layers[0].name, k.layers[0].children().unwrap().clone(), false);
        g.xf = Affine::translate((x, y)) * Affine::scale(z);
        d.weaves.extend(k.weaves.clone());
        ops::add(&mut d, l, g);
    }
    d
}
fn drawing(s: &str) -> String {
    let (a, b) = (s.find("<metadata").unwrap(), s.find("</metadata>").unwrap());
    format!("{}{}", &s[..a], &s[b..])
}
/// Regole che ogni SVG esportato deve rispettare, per qualunque disegno.
#[test]
fn svg_rules() {
    let mut seen = std::collections::HashSet::new();
    for (name, d) in cases() {
        let s = svg_out::export(&d, Some(&Default::default()), None);
        assert_eq!(s, svg_out::export(&d, Some(&Default::default()), None), "{name}: due esportazioni diverse");
        let x = drawing(&s);
        let t = roxmltree::Document::parse(&s).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(t.root_element().tag_name().namespace(), Some("http://www.w3.org/2000/svg"));
        let mut ids = std::collections::HashSet::new();
        for e in t.descendants().filter(|e| e.is_element()) {
            if let Some(i) = e.attribute("id") {
                assert!(ids.insert(i.to_string()), "{name}: id {i} ripetuto");
                assert!(i.starts_with(|c: char| c.is_ascii_alphabetic()) && i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'), "{name}: id {i}");
                // i riferimenti di due disegni nella stessa pagina non devono confondersi
                if i.starts_with('v') && i != "vezeria-dati" { assert!(seen.insert(i.to_string()), "{name}: {i} in due file") }
            }
            for a in e.attributes() {
                if matches!(a.name(), "d" | "transform" | "gradientTransform" | "x" | "y" | "width" | "height" | "stroke-width" | "opacity" | "stdDeviation" | "viewBox" | "stroke-dasharray") {
                    assert!(!a.value().contains("NaN") && !a.value().contains("inf") && !a.value().contains(',') && !a.value().contains("-0 "), "{name}: {}={}", a.name(), a.value());
                }
            }
            if e.tag_name().name() == "filter" { assert_eq!(e.attribute("filterUnits"), Some("userSpaceOnUse")) }
        }
        for u in x.split("url(#").skip(1) { let i = u.split(')').next().unwrap(); assert!(ids.contains(i), "{name}: manca {i}") }
        assert!(svg_out::restore(&s).unwrap().unwrap().doc.boards == d.boards);
    }
    // immagini sempre fuori dai <pattern>, che non tutti i programmi ripetono e ridimensionano allo stesso modo
    let s = drawing(&svg_out::export(&killer(), Some(&Default::default()), None));
    assert!(!s.split("<pattern").skip(1).any(|p| p.split("</pattern>").next().unwrap().contains("<image")));
}
/// Le ombre scritte per esteso tornano ombre quando il file passa da un altro programma.
#[test]
fn shadow_survives_import() {
    let d = doc(vec![with(rect(20., 20., 50., 50., vec![sol(c(1, 2, 3))]), |n| { n.shadow = shadow(5., -6., 7.); n.blur = 2. })]);
    let (q, w) = crate::svg_in::import(&svg_out::export(&d, None, None)).unwrap();
    assert!(w.is_empty(), "{w:?}");
    let n = q.walk().into_iter().find(|n| n.0.shadow.is_some()).unwrap().0;
    let s = n.shadow.clone().unwrap();
    assert!((n.blur, s.dx, s.dy, s.blur) == (2., 5., -6., 7.) && (s.color.a - 0.6).abs() < 1e-6);
}
/// Dati nativi oltre i 10 MB: nessun testo XML deve superare il limite di libxml2.
#[test]
fn huge_metadata() {
    let mut x = 1u32;
    let name: String = (0..9_000_000).map(|_| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); char::from(b'!' + ((x >> 24) % 90) as u8) }).collect();
    let mut d = doc(vec![]);
    d.boards[0].name = name;
    let s = svg_out::export(&d, Some(&Default::default()), None);
    let t = roxmltree::Document::parse(&s).unwrap();
    assert!(t.descendants().filter(|n| n.is_text()).all(|n| n.text().unwrap().len() < 9_000_000) && s.len() > 9_000_000);
    assert!(svg_out::restore(&s).unwrap().unwrap().doc == d);
    if let Ok(dir) = std::env::var("VEZERIA_PROVE") { std::fs::create_dir_all(&dir).unwrap(); std::fs::write(format!("{dir}/enorme.xml"), s).unwrap() }
}
#[test]
fn svg_cases() {
    let Ok(dir) = std::env::var("VEZERIA_PROVE") else { return };
    std::fs::create_dir_all(&dir).unwrap();
    let mut all = cases();
    all.push(("90_killer", killer()));
    let zoom: f64 = std::env::var("VEZERIA_SCALA").ok().and_then(|z| z.parse().ok()).unwrap_or(2.);
    for (n, d) in all {
        eprintln!("{n}");
        // VEZERIA_COMPATTO=1 prova la versione "Compatto" di Esporta come
        let small = svg_out::SvgOpts { compact: true, ..Default::default() };
        let s = if std::env::var("VEZERIA_COMPATTO").is_ok() { svg_out::export_with(&d, small) } else { svg_out::export(&d, Some(&Default::default()), None) };
        std::fs::write(format!("{dir}/{n}.svg"), &s).unwrap();
        let sc = scene::build(&d, 4., Default::default());
        // le icone minuscole si confrontano ingrandite
        let z = if d.bounds().width() < 50. { 20. } else { zoom };
        raster::render(&sc.cmds, d.bounds(), z, None, &sc.proof).unwrap().save_png(format!("{dir}/{n}.rif.png")).unwrap();
    }
}

/// Documento da stampa con tutto insieme: testo metà nero metà tinta piatta, motivo, torta e pennellata in tinta piatta.
pub fn print_doc() -> Doc {
    let spot = Color { space: Space::Spot("Arancio vivo".into(), [0., 0.65, 1., 0.], 1.), a: 1. };
    let k = Color::cmyk(0., 0., 0., 1.);
    let mut d = doc_of(400., 300., vec![rect(0., 0., 400., 300., vec![sol(Color::cmyk(0.3, 0., 0., 0.))])]);
    d.cmyk = true;
    let l = d.layers[0].id;
    let o = spot.clone();
    ops::add(&mut d, l, with(demo::text("Meta nero Meta spot", 15., 30., 12., 400, k.clone()), |n| n.text_mut().unwrap().format(10..19, |f| f.style = Some(vec![sol(o.clone())]))));
    let mut p = crate::pattern::preset(1, &spot);
    p.id = 77;
    let mut q = crate::pattern::preset(0, &k);
    q.id = 78;
    d.patterns.extend([p, q]);
    let pat = |id| AppItem::fill(Paint::Pattern { id, xf: Affine::IDENTITY, fixed: false });
    ops::add(&mut d, l, rect(16., 48., 80., 64., vec![pat(77)]));
    ops::add(&mut d, l, rect(112., 48., 80., 64., vec![pat(78)]));
    for (r, (a, b)) in [("Uno", "30"), ("Due", "70")].iter().enumerate() { d.sheet.cells.insert(format!("A{}", r + 1), a.to_string()); d.sheet.cells.insert(format!("B{}", r + 1), b.to_string()); }
    let mut g = crate::chart::Chart::new(crate::chart::ChartKind::Pie, "A1:B2".into());
    (g.x, g.y, g.w, g.h, g.values) = (210., 20., 180., 180., true);
    g.title.size = 14.;
    g.set_style(crate::chart::Key { s: 0, i: Some(1) }, vec![sol(spot.clone())]);
    g.set_style(crate::chart::Key { s: 0, i: Some(0) }, vec![sol(k.clone())]);
    ops::add(&mut d, l, Node::new("g", Kind::Chart(g), vec![sol(k.clone())]));
    let pts: Vec<Point> = (0..=100).map(|i| Point::new(20. + 1.6 * i as f64, 220. + 25. * (i as f64 / 16.).sin())).collect();
    let pen: Vec<crate::pen::Touch> = (0..=100).map(|i| crate::pen::Touch { force: (i as f64 / 32.).sin().abs(), dir: 0.5, flat: 0.5 }).collect();
    let (w, nib) = crate::pen::profile(&pts, &pen, 0.05);
    ops::add(&mut d, l, Node::new("t", Kind::Path(bez_to_subs(&geom::fit_curve(&pts, 0.5, false))), vec![AppItem::stroke(Stroke { profile: w, nib, ..Stroke::new(spot, 16.) })]));
    crate::chart::feed(&mut d);
    d
}
/// Salvato, riaperto, modificato in tutte e quattro le funzioni nuove, salvato ancora: nulla si perde.
#[test]
fn four_functions_round_trip() {
    let d = print_doc();
    let again = |d: &Doc| svg_out::restore(&svg_out::export(d, Some(&Default::default()), None)).unwrap().unwrap().doc;
    let mut e = again(&d);
    assert_eq!(d, e);
    let ids: Vec<Id> = e.layers[0].children().unwrap().iter().map(|n| n.id).collect();
    e.edit(ids[1], |n| n.text_mut().unwrap().set_str("Meta nero META spot", Some(14), None));
    assert_eq!(e.node(ids[1]).unwrap().text().unwrap().runs.len(), 2);
    let nib = |d: &Doc| if let Look::Stroke(k) = &d.node(ids[5]).unwrap().style[0].look { (k.nib.clone(), k.profile.clone()) } else { panic!() };
    let was = nib(&e);
    e.edit(ids[5], |n| if let Kind::Path(s) = &mut n.kind { s[0].nodes[1].shift((5., 5.).into()) });
    assert_eq!(was, nib(&e));
    Arc::make_mut(&mut e.patterns[0].nodes[0]).style = vec![sol(c(1, 2, 3))];
    e.sheet.cells.insert("B1".into(), "=SOMMA(B2;5)".into());
    ops::settle(&mut e, &[]);
    let f = again(&e);
    assert_eq!(e, f);
    assert!(matches!(&f.node(ids[4]).unwrap().kind, Kind::Chart(c) if c.series[0].v == [Some(75.), Some(70.)] && c.parts.len() == 2));
    roxmltree::Document::parse(&svg_out::export(&f, None, None)).unwrap();
    // un file salvato prima di queste funzioni si apre ancora
    let mut old = serde_json::to_value(demo::doc()).unwrap();
    old.as_object_mut().unwrap().remove("patterns");
    assert!(serde_json::from_value::<Doc>(old).is_ok());
    if let Ok(dir) = std::env::var("VEZERIA_PROVE") {
        let pdf = crate::pdf::export(&d, &scene::build(&d, 4., Default::default()), crate::pdf::Opts { cmyk: true, marks: false, bleed: 0. });
        std::fs::write(format!("{dir}/lastre.pdf"), pdf).unwrap();
    }
}
#[test]
fn linked_text_and_charts() {
    let mut d = print_doc();
    let ids: Vec<Id> = d.layers[0].children().unwrap().iter().map(|n| n.id).collect();
    // un testo con stili guidato dal foglio, anche quando si accorcia o si svuota
    d.sheet.binds.push(crate::sheet::Bind { node: ids[1], prop: crate::sheet::Prop::TextStr, expr: "D1".into() });
    for s in ["Meta nero è 12", "Me", "", "Tutto nuovo e molto più lungo ✓"] {
        d.sheet.cells.insert("D1".into(), s.into());
        ops::settle(&mut d, &[]);
        let t = d.node(ids[1]).unwrap().text().unwrap().clone();
        assert!(t.s == s && (t.runs.is_empty() || t.runs.iter().map(|r| r.n).sum::<usize>() == s.len()));
        scene::build(&d, 1., Default::default());
    }
    // grafico spostato, ruotato, ridimensionato: i dati continuano ad arrivare
    ops::transform(&mut d, &[ids[4]], Affine::rotate(0.3) * Affine::scale_non_uniform(1.4, 0.5));
    d.edit(ids[4], |n| assert!(n.bake(Affine::scale_non_uniform(2., 0.7))));
    d.sheet.cells.insert("B2".into(), "5".into());
    ops::settle(&mut d, &[]);
    assert!(matches!(&d.node(ids[4]).unwrap().kind, Kind::Chart(c) if c.series[0].v[1] == Some(5.) && c.w == 360.));
    // dentro un layout automatico
    ops::group(&mut d, &[ids[3], ids[4]], false).map(|g| d.edit(g, |n| if let Kind::Group { layout, .. } = &mut n.kind { *layout = Some(AutoLayout { vertical: false, gap: 10., pad: 4., align: 1 }) }));
    ops::settle(&mut d, &[]);
    // scomporre tutto lascia tracciati semplici, e il PDF si scrive ancora
    let r = ops::expand(&mut d, &ids);
    assert!(!r.is_empty());
    assert!(!crate::pdf::export(&d, &scene::build(&d, 2., Default::default()), crate::pdf::Opts { cmyk: true, marks: false, bleed: 0. }).is_empty());
}
/// Due persone cambiano lo stesso testo: una le parole, l'altra lo stile.
#[test]
fn merge_text_and_styles() {
    let mut base = doc(vec![demo::text("ciao mondo bello", 0., 0., 20., 400, c(0, 0, 0))]);
    let id = base.layers[0].children().unwrap()[0].id;
    base.edit(id, |n| n.name = "t".into());
    let (mut a, mut b) = (base.clone(), base.clone());
    a.edit(id, |n| n.text_mut().unwrap().set_str("ciao a tutto il mondo bello", None, None));
    b.edit(id, |n| n.text_mut().unwrap().format(5..10, |f| f.weight = Some(700)));
    for (x, y) in [(&a, &b), (&b, &a)] {
        let (m, cf) = crate::vcs::merge3(&base, x, y, false).unwrap();
        assert!(cf.is_empty(), "{cf:?}");
        let t = m.node(id).unwrap().text().unwrap().clone();
        assert_eq!(t.s, "ciao a tutto il mondo bello");
        assert_eq!(&t.s[t.spans().iter().find(|s| s.1.weight == Some(700)).unwrap().0.clone()], "mondo");
    }
    // dati diversi nel foglio: il grafico mostra quelli della versione scelta
    let d = print_doc();
    let g = d.layers[0].children().unwrap()[4].id;
    let mut e = d.clone();
    e.sheet.cells.insert("B2".into(), "10".into());
    ops::settle(&mut e, &[]);
    let v = |d: &Doc| if let Kind::Chart(c) = &d.node(g).unwrap().kind { c.series[0].v[1] } else { None };
    assert_eq!((v(&d), v(&e)), (Some(70.), Some(10.)));
    let (mut m, cf) = crate::vcs::merge3(&d, &e, &d, false).unwrap();
    ops::settle(&mut m, &[]);
    assert!(cf.is_empty() && v(&m) == Some(10.));
}
