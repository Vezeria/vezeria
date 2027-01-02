//! Metamorfosi fra decine di forme diverse: la fusione dal vivo e le sue forme separate devono essere la stessa cosa,
//! e il passaggio deve essere graduale.
//! VEZERIA_ZOO=cartella cargo test --release every_pair -- --nocapture   salva ogni prova come SVG e come immagine di confronto.
use crate::model::*;
use crate::nodes::{GNode, GOp, Graph};
use crate::{color::Proof, geom, morph::Between, ops, raster, scene, svg_out};
use kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};
use rayon::prelude::*;

const C: Point = Point::new(120., 120.);
fn rgb(r: f32, g: f32, b: f32) -> Color { Color::rgb(r, g, b) }
fn round(x: f64, y: f64, r: f64) -> BezPath { ellipse_path(Point::new(x, y), r, r) }
fn sq(x: f64, y: f64, w: f64, h: f64) -> BezPath { Rect::new(x, y, x + w, y + h).to_path(0.1) }
fn star(n: usize, r1: f64, r2: f64) -> BezPath {
    let mut b = BezPath::new();
    for i in 0..n * 2 { let p = C + Vec2::from_angle(i as f64 * std::f64::consts::PI / n as f64 - 1.57) * if i % 2 == 0 { r1 } else { r2 }; if i == 0 { b.move_to(p) } else { b.line_to(p) } }
    b.close_path();
    b
}
fn all(v: &[BezPath]) -> BezPath { v.iter().flat_map(|b| b.elements().iter().copied()).collect() }
fn svg(s: &str) -> BezPath { BezPath::from_svg(s).unwrap() }
fn path(b: BezPath) -> Kind { Kind::Path(bez_to_subs(&b)) }
fn stops(v: &[(f32, Color)]) -> Vec<Stop> { v.iter().map(|s| Stop { t: s.0, color: s.1.clone() }).collect() }
fn grad(kind: GradKind, v: &[(f32, Color)], p0: (f64, f64), p1: (f64, f64), ratio: f64, spread: Spread, focus: Vec2) -> Paint { Paint::Grad { kind, stops: stops(v), p0: p0.into(), p1: p1.into(), ratio, spread, focus } }
fn see(mut c: Color, a: f32) -> Color { c.a = a; c }
/// Riempimenti, nelle coordinate di una forma larga 200 centrata in 120,120.
fn paints() -> Vec<(&'static str, Paint)> {
    let (r, g, b, y, w) = (rgb(0.95, 0.15, 0.2), rgb(0.1, 0.8, 0.35), rgb(0.2, 0.25, 0.95), rgb(1., 0.85, 0.1), rgb(1., 1., 1.));
    let z = Vec2::ZERO;
    let line = |x0: f64, y0: f64, x1: f64, y1: f64, l: &Color, r: &Color| DiffCurve { path: SubPath { nodes: vec![PNode::corner(Point::new(x0, y0)), PNode::corner(Point::new(x1, y1))], closed: false }, left: l.clone(), right: r.clone() };
    vec![
        ("tinta", Paint::Solid(g.clone())),
        ("lineare", grad(GradKind::Linear, &[(0., r.clone()), (1., b.clone())], (40., 40.), (200., 180.), 1., Spread::Pad, z)),
        ("radiale", grad(GradKind::Radial, &[(0., y.clone()), (0.5, r.clone()), (1., b.clone())], (110., 100.), (200., 120.), 0.7, Spread::Pad, z)),
        ("liberi", Paint::Freeform(vec![(Point::new(70., 70.), g.clone()), (Point::new(170., 70.), r.clone()), (Point::new(70., 170.), y.clone()), (Point::new(170., 170.), b.clone())])),
        ("conico", grad(GradKind::Conic, &[(0., r.clone()), (0.33, y.clone()), (0.66, b.clone()), (1., r.clone())], (120., 120.), (200., 120.), 1., Spread::Pad, z)),
        ("diffusione", Paint::Diffusion(vec![line(120., 20., 120., 220., &r, &b), line(30., 180., 210., 150., &y, &g)])),
        ("trasparente", grad(GradKind::Linear, &[(0., see(b.clone(), 0.1)), (1., b.clone())], (20., 120.), (220., 120.), 1., Spread::Pad, z)),
        ("riflesso", grad(GradKind::Linear, &[(0., w.clone()), (1., r.clone())], (100., 100.), (140., 120.), 1., Spread::Reflect, z)),
        ("ripetuto", grad(GradKind::Radial, &[(0., y.clone()), (1., g.clone())], (120., 120.), (160., 120.), 1., Spread::Repeat, z)),
        ("fuoco", grad(GradKind::Radial, &[(0., w), (1., b.clone())], (120., 120.), (220., 120.), 1., Spread::Pad, Vec2::new(0.5, -0.3))),
        ("velo", Paint::Solid(see(r, 0.4))),
        ("un_punto", Paint::Freeform(vec![(Point::new(100., 90.), b)])),
    ]
}
fn net(v: &[(BezPath, Option<Paint>)]) -> Kind { Kind::Net(geom::build_network(v)) }
/// Forme: nome, contorno, e aspetto proprio se non prende quello della prova.
fn shapes() -> Vec<(&'static str, Kind)> {
    let f = |r: f32, g: f32, b: f32| Some(Paint::Solid(rgb(r, g, b)));
    let p = paints();
    let hole = |b: BezPath| b.reverse_subpaths();
    let mut v: Vec<(&'static str, Kind)> = vec![
        ("quadrato", Kind::Rect { x: 30., y: 30., w: 180., h: 180., r: 0. }),
        ("arrotondato", Kind::Rect { x: 20., y: 50., w: 200., h: 140., r: 40. }),
        ("cerchio", Kind::Ellipse { cx: 120., cy: 120., rx: 95., ry: 95., arc: None }),
        ("stella", Kind::Star { cx: 120., cy: 120., n: 5, r1: 100., r2: 42., rot: 0., poly: false }),
        ("esagono", Kind::Star { cx: 120., cy: 120., n: 6, r1: 95., r2: 95., rot: 0., poly: true }),
        ("cuore", path(svg("M120 210C20 140 10 30 75 30C105 30 120 60 120 75C120 60 135 30 165 30C230 30 220 140 120 210Z"))),
        ("buco1", path(all(&[star(6, 100., 60.), hole(round(120., 120., 35.))]))),
        ("buco2", path(all(&[sq(25., 45., 190., 150.), hole(round(75., 120., 30.)), hole(sq(135., 90., 55., 60.))]))),
        ("buco3", path(all(&[round(120., 120., 100.), hole(round(80., 90., 22.)), hole(round(160., 90., 22.)), hole(svg("M70 145C90 195 150 195 170 145C150 165 90 165 70 145Z"))]))),
        ("buco5", path(all(&[sq(20., 20., 200., 200.), hole(round(60., 60., 22.)), hole(round(180., 60., 22.)), hole(round(60., 180., 22.)), hole(round(180., 180., 22.)), hole(star(4, 35., 15.))]))),
        ("due_pezzi", path(all(&[round(65., 120., 50.), sq(135., 70., 80., 100.)]))),
        ("tre_anelli", path(all(&[round(55., 80., 38.), hole(round(55., 80., 20.)), round(180., 80., 38.), hole(round(180., 80., 20.)), round(120., 175., 38.), hole(round(120., 175., 20.))]))),
        ("bersaglio", path(all(&[round(120., 120., 100.), hole(round(120., 120., 75.)), round(120., 120., 50.), hole(round(120., 120., 25.))]))),
        ("due_sovrapposti", path(all(&[round(90., 120., 65.), round(150., 120., 65.)]))),
        ("sottile", path(svg("M20 118L220 112L221 120L20 124Z"))),
        ("minuscolo", path(round(120., 120., 1.5))),
        ("aperto", path(svg("M30 190C60 20 180 20 210 190"))),
        ("spirale", Kind::Spiral { cx: 120., cy: 120., r: 90., turns: 3. }),
        ("rete2", net(&[(star(5, 100., 45.), f(0., 1., 0.33)), (sq(0., 0., 120., 240.), f(1., 0., 0.9))])),
        ("rete_griglia", net(&(0..9).map(|i| (sq(30. + (i % 3) as f64 * 60., 30. + (i / 3) as f64 * 60., 60., 60.), f(i as f32 / 8., 0.3, 1. - i as f32 / 8.))).collect::<Vec<_>>())),
        ("rete_curva", net(&[(round(85., 100., 65.), f(0.9, 0.2, 0.2)), (round(155., 100., 65.), f(0.2, 0.8, 0.3)), (round(120., 155., 65.), f(0.2, 0.3, 0.9))])),
        ("rete_buco1", net(&[(round(120., 120., 100.), f(1., 0.6, 0.)), (svg("M20 120L220 120L220 230L20 230Z"), f(0., 0.5, 0.6)), (round(120., 110., 40.), None)])),
        ("rete_buchi3", net(&[(sq(25., 25., 190., 190.), f(0.6, 0.1, 0.8)), (svg("M25 25L215 25L25 215Z"), f(1., 0.8, 0.)), (round(75., 75., 22.), None), (round(165., 165., 22.), None), (sq(100., 100., 40., 40.), None)])),
        ("rete_pezzi", net(&[(sq(25., 60., 80., 120.), f(0.9, 0.1, 0.1)), (sq(65., 60., 40., 120.), f(0.1, 0.1, 0.9)), (round(175., 120., 45.), f(0.1, 0.7, 0.2)), (sq(175., 60., 60., 120.), None)])),
        ("rete_vuota", net(&[(sq(30., 30., 90., 180.), None), (sq(120., 30., 90., 180.), None)])),
        ("rete_gradienti", net(&[(sq(30., 30., 90., 180.), Some(p[1].1.clone())), (sq(120., 30., 90., 180.), Some(p[2].1.clone())), (round(120., 120., 40.), Some(p[3].1.clone()))])),
        ("rete_isola", net(&[(round(120., 120., 100.), f(0.2, 0.2, 0.2)), (round(120., 120., 70.), None), (round(120., 120., 40.), f(1., 0.3, 0.)), (sq(120., 0., 120., 240.), f(0., 0.6, 1.)), (all(&[round(120., 120., 70.), hole(round(120., 120., 40.))]), None)])),
        ("testo", crate::demo::text("B8", 30., 40., 150., 700, rgb(0., 0., 0.)).kind),
    ];
    let mut g = Graph::starter();
    let shift = |g: Graph| Kind::Graph(g);
    g.nodes[1].vals = vec![8., 65.];
    v.push(("grafo_corona", shift(g.clone())));
    let mut e = GNode::new(GOp::Ellipse, [0., 0.]);
    e.vals = vec![70., 70.];
    let mut r = GNode::new(GOp::RepeatRadial, [0., 0.]);
    (r.vals, r.geo_in[0]) = (vec![6., 50.], Some(e.id));
    let mut c = GNode::new(GOp::Colorize, [0., 0.]);
    c.geo_in[0] = Some(r.id);
    let mut o = GNode::new(GOp::Output, [0., 0.]);
    o.geo_in[0] = Some(c.id);
    v.push(("grafo_petali", shift(Graph { nodes: vec![e.clone(), r.clone(), c, o.clone()] })));
    o.geo_in[0] = Some(r.id);
    v.push(("grafo_senza_colori", shift(Graph { nodes: vec![e, r, o] })));
    v
}
fn is_net(k: &Kind) -> bool { matches!(k, Kind::Net(_)) }
fn make(i: usize, paint: usize, look: usize) -> Node {
    let s = shapes();
    let (name, k) = s[i % s.len()].clone();
    let p = paints()[paint % paints().len()].1.clone();
    let line = |w: f64, c: Color| AppItem::stroke(Stroke::new(c, w));
    let dark = rgb(0.1, 0.1, 0.15);
    let mut n = Node::new(name, k, vec![]);
    n.style = match (is_net(&n.kind), look % 6) {
        (true, 1 | 2) => vec![line(4., dark)],
        (true, _) => vec![],
        (_, 1) => vec![AppItem::fill(p), line(6., dark)],
        (_, 2) => vec![line(8., rgb(0.8, 0.1, 0.4))],
        (_, 3) => vec![AppItem::fill(p.clone()), AppItem { opacity: 0.5, ..AppItem::fill(paints()[1].1.clone()) }],
        (_, 4) => vec![AppItem { opacity: 0.6, ..AppItem::fill(p) }],
        _ => vec![AppItem::fill(p)],
    };
    if name == "rete_vuota" { n.style = vec![line(4., rgb(0.1, 0.1, 0.15))] }
    if name == "testo" { n.xf = Affine::translate((0., 130.)) }
    if matches!(n.kind, Kind::Graph(_)) { n.xf = Affine::translate((120., 120.)) }
    n
}
fn pose(n: &mut Node, k: usize) {
    let c = C.to_vec2();
    let m = match k % 5 { 1 => Affine::rotate(0.4), 2 => Affine::scale_non_uniform(0.6, 0.9), 3 => Affine::FLIP_X, 4 => Affine::skew(0.3, 0.) * Affine::scale(0.8), _ => return };
    n.xf = Affine::translate(c) * m * Affine::translate(-c) * n.xf;
}
fn doc(v: Vec<Node>, w: f64) -> Doc {
    let mut d = Doc::new(w, 240.);
    if let Kind::Group { children, .. } = &mut std::sync::Arc::make_mut(&mut d.layers[0]).kind { children.extend(v.into_iter().map(Into::into)) }
    d
}
fn image(d: &Doc, z: f64) -> tiny_skia::Pixmap { let s = scene::build(d, z, Proof::Off); raster::render(&s.cmds, d.bounds(), z, Some(Color::white()), &s.proof).unwrap() }
/// Percentuale di pixel diversi, senza contare i bordi spostati di un pixel.
fn differ(a: &tiny_skia::Pixmap, b: &tiny_skia::Pixmap) -> f64 {
    let (w, h) = (a.width() as usize, a.height() as usize);
    let px = |m: &tiny_skia::Pixmap, x: usize, y: usize| { let i = (y * w + x) * 4; let d = m.data(); [d[i], d[i + 1], d[i + 2]] };
    let far = |p: [u8; 3], q: [u8; 3]| (0..3).any(|i| p[i].abs_diff(q[i]) > 24);
    let bad = (1..h - 1).flat_map(|y| (1..w - 1).map(move |x| (x, y))).filter(|&(x, y)| far(px(a, x, y), px(b, x, y)) && (0..9).all(|k| far(px(a, x, y), px(b, x + k % 3 - 1, y + k / 3 - 1)))).count();
    bad as f64 * 100. / (w * h) as f64
}
fn area(d: &Doc, n: &Node) -> f64 {
    // di una rete contano le zone piene, anche se nessuna ha un colore
    if let Kind::Group { children, .. } = &n.kind { return area(d, &children[0]) }
    if let Kind::Net(m) = &n.kind { let blank = m.faces.iter().all(|f| f.paint.is_none()); return m.faces.iter().filter(|f| blank || f.paint.is_some()).map(|f| geom::poly_area(&geom::to_poly(&m.face_path(f), true)).abs()).sum::<f64>() * n.xf.determinant().abs() }
    geom::poly_area(&geom::to_poly(&crate::morph::outline(d, n).unwrap_or_default(), false)).abs() * n.xf.determinant().abs()
}
#[test]
fn every_pair() {
    let (ns, np) = (shapes().len(), paints().len());
    // ogni forma con molte altre, ogni gradiente con ogni altro
    let mut todo: Vec<(Node, Node, String)> = vec![];
    let mut add = |i: usize, j: usize, pi: usize, pj: usize, l: usize, k: usize| {
        let (mut a, mut b) = (make(i, pi, l), make(j, pj, l / 6 + l));
        pose(&mut a, k);
        pose(&mut b, k / 5);
        let name = format!("{}-{}__{}-{}", a.name, b.name, paints()[pi % np].0, paints()[pj % np].0);
        todo.push((a, b, name));
    };
    for i in 0..ns { for s in [1, 3, 7, 11, 18, 20, 23] { let j = (i + s) % ns; add(i, j, i + s, i * 5 + s, if s == 7 { 1 + i % 4 } else { 0 }, if s == 11 { i } else { 0 }) } }
    for p in 0..np { for q in 0..np { if p != q { add(3, 1, p, q, 0, 0) } } }
    for p in 0..np { for (k, i) in (18..28).enumerate() { if (p + k) % 3 == 0 { add(i, k, 0, p, 0, 0); add(k + 4, i, p, 0, 0, 0) } } }
    let dir = std::env::var("VEZERIA_ZOO").ok();
    // di solito una prova su sei: tutte insieme durano minuti
    let every = if dir.is_some() { 1 } else { 6 };
    let bad: Vec<String> = todo.into_iter().enumerate().step_by(every).collect::<Vec<_>>().into_par_iter().filter_map(|(i, (a, mut b, name))| {
        let tag = format!("{i:03}_{name}");
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut e = vec![];
            b.xf = Affine::translate((960., 0.)) * b.xf;
            let mut d = doc(vec![a.clone(), b.clone()], 1200.);
            let empty = Doc::new(1., 1.);
            
            let Some(k) = ops::blend(&mut d, a.id, b.id, 3) else { return vec!["rifiutata".to_string()] };
            let live = d.clone();
            match ops::break_apart(&mut d, &[k]) { Ok(v) if v.len() == 5 => {} Ok(v) => e.push(format!("{} forme invece di 5", v.len())), Err(x) => e.push(x) }
            let (x, y) = (image(&live, 1.), image(&d, 1.));
            let q = differ(&x, &y);
            if q > 0.05 { e.push(format!("divisa è diversa dal vivo: {q:.2}%")) }
            // il passaggio è graduale e la forma non si svuota
            if let Some(m) = Between::new(&empty, &a, &b) { let t0 = std::time::Instant::now();
                let at: Vec<f64> = (0..=50).map(|t| area(&empty, &m.node(t as f64 / 50.))).collect();
                let ms = t0.elapsed().as_secs_f64() * 1000. / 51.;
                if ms > 60. { println!("lenta {tag}: {ms:.0} ms a passaggio") }
                let top = at.iter().copied().fold(1., f64::max);
                if let Some(t) = (0..50).find(|t| (at[*t] - at[t + 1]).abs() > top * 0.08) { e.push(format!("salto a {:.2}: {:.0} -> {:.0}", t as f64 / 50., at[t], at[t + 1])) }
                // di soli contorni non si misura l'area
                let filled = [&a, &b].iter().all(|n| is_net(&n.kind) || n.style.iter().any(|s| matches!(s.look, Look::Fill { .. })));
                let (s, z) = if filled { (area(&empty, &a), area(&empty, &b)) } else { (at[0], at[50]) };
                if (at[0] - s).abs() > s.max(20.) * 0.04 { e.push(format!("parte da un'area di {:.0} invece di {s:.0}", at[0])) }
                if (at[50] - z).abs() > z.max(20.) * 0.04 { e.push(format!("arriva a un'area di {:.0} invece di {z:.0}", at[50])) }
                let low = at.iter().copied().fold(f64::MAX, f64::min);
                if low < s.min(z) * 0.5 { e.push(format!("si svuota: {low:.0} fra {s:.0} e {z:.0}")) }
            }
            if let Some(p) = &dir {
                let f = |s: &str| format!("{p}/{tag}.{s}");
                std::fs::write(f("svg"), svg_out::export(&d, None, None)).unwrap();
                std::fs::write(f("vivo.svg"), svg_out::export(&live, None, None)).unwrap();
                image(&d, 1.).save_png(f("png")).unwrap();
            }
            e
        }));
        let e = run.unwrap_or_else(|_| vec!["CHIUSURA".into()]);
        (!e.is_empty()).then(|| format!("{tag}: {}", e.join("; ")))
    }).collect();
    println!("{} passaggi incerti", crate::netmorph::UNSURE.load(std::sync::atomic::Ordering::Relaxed));
    println!("{} problemi", bad.len());
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// Forme e gruppi di prova per la forma intermedia: tinte, gradienti di tipo diverso, buchi, linee, reti.
#[cfg(test)]
mod between {
    use crate::{color::Proof, model::*, ops, raster, scene};
    use kurbo::{Affine, BezPath, Point, Rect, Shape, Vec2};
    fn star(c: Point, r: f64, n: usize) -> BezPath { let mut b = BezPath::new(); for i in 0..n * 2 { let p = c + Vec2::from_angle(i as f64 / n as f64 * std::f64::consts::PI - 1.57) * if i % 2 == 0 { r } else { r * 0.42 }; if i == 0 { b.move_to(p) } else { b.line_to(p) } } b.close_path(); b }
    fn solid(r: f32, g: f32, b: f32) -> AppItem { AppItem::fill(Paint::Solid(Color::rgb(r, g, b))) }
    fn grad(kind: GradKind, p0: Point, p1: Point) -> AppItem { AppItem::fill(Paint::Grad { kind, stops: vec![Stop { t: 0., color: Color::rgb(1., 0.8, 0.) }, Stop { t: 1., color: Color::rgb(0.8, 0., 0.4) }], p0, p1, ratio: 1., spread: Spread::Pad, focus: Vec2::ZERO }) }
    fn path(b: &BezPath, s: Style) -> Node { Node::new("p", Kind::Path(bez_to_subs(b)), s) }
    fn line(w: f64) -> AppItem { AppItem::stroke(Stroke::new(Color::rgb(0.1, 0.1, 0.4), w)) }
    fn group(v: Vec<Node>) -> Node { Node::group("g", v.into_iter().map(Into::into).collect(), false) }
    /// Ogni oggetto sta attorno a `c`.
    fn cast(c: Point) -> Vec<(&'static str, Node)> {
        let at = |x: f64, y: f64| c + Vec2::new(x, y);
        let ring = |c: Point, r: f64| { let mut b = ellipse_path(c, r, r); b.extend(ellipse_path(c, r * 0.5, r * 0.5).reverse_subpaths().elements().iter().copied()); b };
        let two = || vec![path(&star(at(-45., -10.), 40., 5), vec![solid(1., 0.5, 0.)]), path(&star(at(45., 15.), 35., 6), vec![solid(0., 0.5, 1.)])];
        let face = || vec![path(&ellipse_path(c, 60., 50.), vec![solid(1., 0.85, 0.2), line(5.)]), path(&ellipse_path(at(-20., -10.), 8., 10.), vec![solid(0.1, 0.1, 0.1)]), path(&ellipse_path(at(20., -10.), 8., 10.), vec![solid(0.1, 0.1, 0.1)])];
        let mut turned = group(two());
        turned.xf = Affine::translate((30., -12.)) * Affine::rotate_about(0.6, c) * Affine::scale_about(0.8, c);
        let mut inner = group(two());
        inner.opacity = 0.5;
        let mut v = vec![
            ("quadrato", path(&Rect::from_center_size(c, (90., 70.)).to_path(0.1), vec![solid(0., 0.7, 0.3)])),
            ("stella", path(&star(c, 55., 5), vec![solid(1., 0., 0.), line(4.)])),
            ("lineare", path(&star(c, 60., 7), vec![grad(GradKind::Linear, at(-60., 0.), at(60., 0.))])),
            ("radiale", path(&ellipse_path(c, 50., 65.), vec![grad(GradKind::Radial, c, at(50., 0.))])),
            ("conico", path(&ellipse_path(c, 60., 40.), vec![grad(GradKind::Conic, c, at(50., 0.))])),
            ("anello", path(&ring(c, 50.), vec![solid(0.5, 0., 0.8)])),
            ("solo linea", path(&star(c, 50., 5), vec![line(6.)])),
            ("due stelle", group(two())),
            ("gruppo girato", turned),
            ("faccia", group(face())),
            ("gruppi dentro gruppi", group(vec![inner, path(&ellipse_path(at(0., 70.), 20., 12.), vec![grad(GradKind::Radial, at(0., 70.), at(20., 70.))])])),
            ("linee", group(vec![path(&star(at(-40., 0.), 35., 5), vec![line(4.)]), path(&star(at(40., 0.), 35., 5), vec![line(4.)])])),
            ("stesso colore", group(vec![path(&star(at(-15., 0.), 45., 5), vec![solid(0.9, 0.2, 0.2), line(3.)]), path(&star(at(15., 0.), 45., 5), vec![solid(0.9, 0.2, 0.2), line(3.)])])),
            ("uno solo", group(vec![path(&star(c, 50., 8), vec![solid(0.2, 0.6, 0.6)])])),
        ];
        let (mut d, l) = doc();
        let ids: Vec<Id> = two().into_iter().chain([path(&ellipse_path(at(-45., 20.), 30., 20.), vec![solid(0., 0.8, 0.2)])]).map(|n| ops::add(&mut d, l, n)).collect();
        let n = ops::network(&mut d, &ids).unwrap();
        v.push(("rete", d.node(n).unwrap().clone()));
        v
    }
    fn doc() -> (Doc, Id) { let d = Doc::new(900., 400.); let l = d.layers[0].id; (d, l) }
    fn outline(d: &Doc, v: &[Id]) -> Rect { v.iter().map(|i| path_bbox(&(d.world(*i) * crate::morph::outline(d, d.node(*i).unwrap()).unwrap()))).reduce(|a, b| a.union(b)).unwrap() }
    fn shot(d: &Doc, c: Point) -> Vec<u8> { raster::render(&scene::build(d, 1., Proof::Off).cmds, Rect::from_center_size(c, (200., 200.)), 1., Some(Color::white()), &Proof::Off).unwrap().data().to_vec() }

    #[test]
    fn the_shape_stays_where_it_is() {
        let (ca, cb) = (Point::new(150., 200.), Point::new(700., 180.));
        let (va, vb) = (cast(ca), cast(cb));
        let mut slow = (std::time::Duration::ZERO, String::new());
        for (ka, a) in &va { for (kb, b) in &vb {
            let (mut d, l) = doc();
            let (ia, ib) = (ops::add(&mut d, l, a.clone()), ops::add(&mut d, l, b.clone()));
            let mut first: Option<Point> = None;
            for i in 0..=20 {
                let mut e = d.clone();
                let t0 = std::time::Instant::now();
                let r = ops::halfway(&mut e, &[ia, ib], i as f64 / 20.).unwrap_or_else(|x| panic!("{ka} -> {kb}: {x}"));
                if t0.elapsed() > slow.0 { slow = (t0.elapsed(), format!("{ka} -> {kb}")) }
                let c = outline(&e, &r).center();
                let f = *first.get_or_insert(c);
                assert!((c - f).hypot() < 0.01, "{ka} -> {kb} a {i}: {c:?} invece di {f:?}");
            }
        } }
        println!("il più lento: {slow:?}");
    }
    #[test]
    fn the_ends_look_like_the_two_objects() {
        let (ca, cb) = (Point::new(150., 200.), Point::new(700., 180.));
        let (va, vb) = (cast(ca), cast(cb));
        for (ka, a) in &va { for (kb, b) in &vb {
            if a.children().is_none() && b.children().is_none() { continue }
            for (t, n, c) in [(0., a, ca), (1., b, cb)] {
                let (mut d, l) = doc();
                let (ia, ib) = (ops::add(&mut d, l, a.clone()), ops::add(&mut d, l, b.clone()));
                let r = ops::halfway(&mut d, &[ia, ib], t).unwrap();
                let (mut e, l) = doc();
                let o = ops::add(&mut e, l, n.clone());
                let (x, y) = (outline(&d, &r).center(), outline(&e, &[o]).center());
                ops::transform(&mut d, &r, Affine::translate(y - x));
                let (p, q) = (shot(&d, c), shot(&e, c));
                let off = p.chunks(4).zip(q.chunks(4)).filter(|(p, q)| p.iter().zip(*q).any(|(a, b)| a.abs_diff(*b) > 60)).count();
                let ink = q.chunks(4).filter(|p| p[..3] != [255; 3]).count();
                // le reti smussano un poco le punte dei contorni: conta che zone, colori e spessori siano quelli
                if off * 100 >= ink * 6 { println!("DIVERSO {ka} -> {kb} a {t}: {off} su {ink}") }
                assert!(off * 100 < ink * 24, "{ka} -> {kb} a {t}: {off} su {ink}");
            }
        } }
    }
    #[test]
    fn groups_morph_in_steps_too() {
        let (mut d, l) = doc();
        let v = cast(Point::new(150., 200.));
        let a = ops::add(&mut d, l, v.iter().find(|x| x.0 == "due stelle").unwrap().1.clone());
        let b = ops::add(&mut d, l, cast(Point::new(700., 180.)).remove(0).1);
        let k = ops::blend(&mut d, a, b, 4).unwrap();
        let Kind::Blend { a, .. } = &d.node(k).unwrap().kind else { panic!() };
        // il gruppo è diventato una rete con le due stelle e i loro colori
        assert!(matches!(&a.kind, Kind::Net(n) if n.faces.len() == 2 && n.faces.iter().all(|f| f.paint.is_some())));
        assert!(scene::local_bounds(&d, d.node(k).unwrap()).width() > 500.);
        // un'immagine non ha un contorno da trasformare: lo si dice
        let (mut d, l) = doc();
        let p = Node::new("i", Kind::Image(ImageData { bytes: Default::default(), w: 10, h: 10, video: None }), vec![]);
        let g = ops::add(&mut d, l, group(vec![p, path(&star(Point::new(100., 100.), 40., 5), vec![solid(1., 0., 0.)])]));
        let b = ops::add(&mut d, l, cast(Point::new(700., 180.)).remove(0).1);
        assert_eq!(ops::halfway(&mut d, &[g, b], 0.5).unwrap_err(), crate::i18n::tr("ui.morph_group"));
    }
}
