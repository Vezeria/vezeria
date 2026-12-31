//! Documento dimostrativo: una prova per ognuna delle funzioni principali, con scritto sotto che cosa provare a fare.
use crate::i18n::tr;
use crate::model::*;
use kurbo::{Affine, BezPath, Point, Rect, Shape};
use std::sync::Arc;

pub fn text(s: &str, x: f64, y: f64, size: f64, weight: u16, c: Color) -> Node {
    let t = Text { s: s.into(), family: crate::text::default_family(), size, weight, italic: false, box_w: None, align: 0, line_h: 1.25, spacing: 0., dir: Dir::Horizontal, orient: Orient::Auto, on_path: None, runs: vec![] };
    let mut n = Node::new(s.lines().next().unwrap_or(tr("ui.text")), Kind::Text(t), vec![AppItem::fill(Paint::Solid(c))]);
    n.xf = Affine::translate((x, y));
    n
}
fn curve(p: &[(f64, f64)]) -> SubPath {
    let mut s = SubPath { nodes: p.iter().map(|p| PNode::corner((*p).into())).collect(), closed: false };
    crate::geom::auto_smooth(&mut s, None);
    s
}
pub fn doc() -> Doc {
    const COLS: usize = 5;
    let mut d = Doc::new(1465., 1140.);
    d.boards[0].name = tr("ui.demo").into();
    let ink = Color::rgb8(28, 32, 48);
    let fill = |c: Color| AppItem::fill(Paint::Solid(c));
    let hex = |c: u32| Color::rgb8((c >> 16) as u8, (c >> 8) as u8, c as u8);
    // fondo e didascalie in un livello bloccato: non si prendono per sbaglio
    let mut notes = vec![Node::new(tr("ui.background"), Kind::Rect { x: 0., y: 0., w: 1465., h: 1140., r: 0. }, vec![fill(Color::rgb8(247, 245, 240))])];
    let mut v: Vec<Node> = vec![];
    let cell = |i: usize| (40. + (i % COLS) as f64 * 287., 40. + (i / COLS) as f64 * 275.);
    let names = [
        ("ui.inside_centered_outside_stroke", "ui.demo_try_stroke"), ("ui.appearance_stacked_strokes", "ui.demo_try_stack"), ("ui.diffusion_curves", "ui.demo_try_diffusion"),
        ("ui.freeform_gradient", "ui.demo_try_freeform"), ("ui.conic_gradient_text_on_path", "ui.demo_try_conic"),
        ("ui.live_blend", "ui.demo_try_blend"), ("ui.brushes_and_variable_width", "ui.demo_try_brush"), ("ui.local_weave", "ui.demo_try_weave"),
        ("ui.3d_extrusion", "ui.demo_try_3d"), ("ui.demo_patterns", "ui.demo_try_patterns"),
        ("ui.procedural_graph", "ui.demo_try_graph"), ("ui.shared_edges", "ui.demo_try_net"), ("ui.fold_with_back_side", "ui.demo_try_fold"),
        ("ui.demo_chart", "ui.demo_try_chart"), ("ui.demo_styles", "ui.demo_try_styles"),
        ("ui.demo_decorate", "ui.demo_try_decorate"), ("ui.demo_along", "ui.demo_try_along"), ("ui.demo_corners", "ui.demo_try_corners"),
        ("ui.demo_effects", "ui.demo_try_effects"), ("ui.demo_boolean", "ui.demo_try_boolean"),
    ];
    for (i, (n, h)) in names.iter().enumerate() {
        let (x, y) = cell(i);
        notes.push(text(tr(n), x, y + 230., 14., 700, ink.clone()));
        notes.push(text(tr(h), x, y + 248., 12.5, 400, Color::rgb8(88, 91, 106)));
    }
    // 1 allineamento del contorno
    for (i, a) in [Align::Inside, Align::Center, Align::Outside].into_iter().enumerate() {
        let (x, y) = cell(0);
        // distanze uguali fra i bordi visibili, non fra le forme
        let left = x + [0., 75., 164.][i];
        let r = Rect::new(left, y + 72., left + 60., y + 132.);
        let mut s = Stroke::new(Color::rgb8(231, 111, 81), 14.);
        s.align = a;
        let hair = Stroke::new(ink.clone(), 1.);
        v.push(Node::new(tr("ui.stroke"), Kind::Rect { x: r.x0, y: r.y0, w: 60., h: 60., r: 0. }, vec![AppItem::stroke(s), AppItem::stroke(hair)]));
    }
    // 2 aspetto
    let (x, y) = cell(1);
    let st = |c: Color, w: f64| AppItem::stroke(Stroke { join: Join::Round, ..Stroke::new(c, w) });
    v.push(Node::new(tr("ui.star"), Kind::Star { cx: x + 120., cy: y + 105., n: 5, r1: 68., r2: 32., rot: 0., poly: false },
        vec![st(Color::rgb8(38, 70, 83), 38.), st(Color::rgb8(42, 157, 143), 25.), st(Color::rgb8(233, 196, 106), 12.), fill(Color::rgb8(231, 111, 81))]));
    // 3 diffusion curves
    let (x, y) = cell(2);
    let dc = |p: &[(f64, f64)], l, r| DiffCurve { path: curve(&p.iter().map(|q| (x + q.0, y + q.1)).collect::<Vec<_>>()), left: l, right: r };
    v.push(Node::new(tr("ui.diffusion"), Kind::Rect { x, y, w: 240., h: 205., r: 14. }, vec![AppItem::fill(Paint::Diffusion(vec![
        dc(&[(0., 140.), (60., 95.), (130., 135.), (240., 80.)], Color::rgb8(255, 196, 120), Color::rgb8(52, 62, 120)),
        dc(&[(0., 30.), (110., 45.), (240., 15.)], Color::rgb8(70, 90, 190), Color::rgb8(250, 130, 130)),
        dc(&[(30., 185.), (120., 165.), (210., 190.)], Color::rgb8(60, 160, 170), Color::rgb8(15, 25, 60)),
    ]))]));
    // 4 punti liberi
    let (x, y) = cell(3);
    let f = [(30., 30., 0xff5d8fu32), (210., 40., 0xffd166), (120., 110., 0x7b5cff), (40., 180., 0x06d6a0), (215., 175., 0x118ab2)];
    v.push(Node::new(tr("ui.freeform"), Kind::Ellipse { cx: x + 120., cy: y + 102., rx: 118., ry: 100., arc: None }, vec![AppItem::fill(Paint::Freeform(
        f.iter().map(|p| (Point::new(x + p.0, y + p.1), hex(p.2))).collect(),
    ))]));
    // 5 fusione: forma e gradiente cambiano insieme
    let grad = |kind, a: u32, b: u32, p0: (f64, f64), p1: (f64, f64)| AppItem::fill(Paint::Grad { kind, stops: vec![Stop { t: 0., color: hex(a) }, Stop { t: 1., color: hex(b) }], p0: p0.into(), p1: p1.into(), ratio: 1., spread: Spread::Pad, focus: kurbo::Vec2::ZERO });
    let (x, y) = cell(5);
    let a = Node::new("A", Kind::Star { cx: x + 38., cy: y + 45., n: 5, r1: 36., r2: 16., rot: 0., poly: false }, vec![grad(GradKind::Linear, 0xffd166, 0xef476f, (x + 10., y + 10.), (x + 66., y + 80.)), st(Color::white(), 2.)]);
    let b = Node::new("B", Kind::Ellipse { cx: x + 195., cy: y + 155., rx: 42., ry: 42., arc: None }, vec![grad(GradKind::Radial, 0xffafcc, 0x5a189a, (x + 183., y + 143.), (x + 230., y + 180.)), st(Color::white(), 2.)]);
    v.push(Node::new(tr("ui.blend"), Kind::Blend { a: a.into(), b: b.into(), steps: 7, ease: 1. }, vec![]));
    // 6 pennelli
    let (x, y) = cell(6);
    for (i, (b, _)) in BrushKind::ALL.iter().enumerate() {
        let yy = y + 14. + i as f64 * 27.;
        let mut s = Stroke::new(ink.clone(), if i > 3 { 11. } else { 13. });
        s.brush = Some(*b);
        v.push(Node::new(tr("ui.brush"), Kind::Path(vec![curve(&[(x, yy + 12.), (x + 70., yy - 6.), (x + 150., yy + 14.), (x + 235., yy - 4.)])]), vec![AppItem::stroke(s)]));
    }
    let mut s = Stroke::new(Color::rgb8(231, 111, 81), 22.);
    s.profile = vec![(0., 0.1, 0.1), (0.3, 1., 1.), (0.55, 0.25, 0.25), (0.8, 1.1, 1.1), (1., 0., 0.)];
    v.push(Node::new(tr("ui.width"), Kind::Path(vec![curve(&[(x, y + 205.), (x + 120., y + 197.), (x + 235., y + 205.)])]), vec![AppItem::stroke(s)]));
    // 7 anelli intrecciati
    let (x, y) = cell(7);
    let mut ids = vec![];
    for (i, c) in [0x277da1u32, 0xf9c74f, 0xe63946].iter().enumerate() {
        let c = hex(*c);
        let mut s = vec![st(ink.clone(), 17.), st(c, 12.)];
        s[0].opacity = 1.;
        let n = Node::new(tr("ui.ring"), Kind::Ellipse { cx: x + 60. + i as f64 * 62., cy: y + 82. + (i % 2) as f64 * 42., rx: 50., ry: 50., arc: None }, s);
        ids.push(n.id);
        v.push(n);
    }
    d.weaves.push(Weave { upper: ids[1], lower: ids[0], at: Point::new(x + 109., y + 74.) });
    d.weaves.push(Weave { upper: ids[2], lower: ids[1], at: Point::new(x + 134., y + 74.) });
    // 8 estrusione
    let (x, y) = cell(8);
    let mut e = text("SVG", x + 38., y + 130., 82., 700, Color::rgb8(67, 97, 238));
    e.extrude = Some(Extrude { depth: 46., rx: 24., ry: -32., rz: 0., persp: 700. });
    v.push(e);
    // 9 grafo
    let (x, y) = cell(10);
    let mut g = crate::nodes::Graph::starter();
    g.nodes[0].vals = vec![5., 21., 9.];
    g.nodes[1].vals = vec![12., 74.];
    let mut n = Node::new(tr("ui.graph"), Kind::Graph(g), vec![fill(Color::black())]);
    n.xf = Affine::translate((x + 118., y + 105.));
    v.push(n);
    // 10 mappa a bordi condivisi
    let (x, y) = cell(11);
    let sh = |p: BezPath, c: u32| (p, Some(Paint::Solid(hex(c))));
    let mut net = crate::geom::build_network(&[
        sh(Rect::new(x, y + 5., x + 110., y + 100.).to_path(0.1), 0x90be6d), sh(Rect::new(x + 110., y + 5., x + 235., y + 100.).to_path(0.1), 0xf9c74f),
        sh(Rect::new(x, y + 100., x + 110., y + 200.).to_path(0.1), 0x43aa8b), sh(Rect::new(x + 110., y + 100., x + 235., y + 200.).to_path(0.1), 0xf3722c),
        sh(kurbo::Circle::new((x + 110., y + 100.), 42.).to_path(0.01), 0x577590),
    ]);
    for (i, p) in net.verts.clone().iter().enumerate() {
        let on_edge = (p.x - x).abs() < 1. || (p.x - x - 235.).abs() < 1. || (p.y - y - 5.).abs() < 1. || (p.y - y - 200.).abs() < 1.;
        if !on_edge {
            net.move_vert(i, kurbo::Vec2::new(((p.y - y) * 0.11).sin() * 16., ((p.x - x) * 0.07).cos() * 13.));
        }
    }
    v.push(Node::new(tr("ui.map"), Kind::Net(net), vec![st(Color::white(), 3.)]));
    // 11 piega
    let (x, y) = cell(12);
    let mut n = Node::new(tr("ui.sheet"), Kind::Rect { x: x + 40., y: y + 12., w: 150., h: 185., r: 8. }, vec![fill(Color::rgb8(76, 201, 240))]);
    n.fold = Some(Fold { pos: 0.66, angle: -52., back: Color::rgb8(255, 240, 214), shade: 0.35 });
    n.shadow = Some(Shadow { dx: 0., dy: 5., blur: 6., color: Color { a: 0.3, ..Color::black() }, spread: 0., soft: false });
    v.push(n);
    // 12 conico + testo su tracciato
    let (x, y) = cell(4);
    let hues = [0xf72585u32, 0x7209b7, 0x4361ee, 0x4cc9f0, 0xf9c74f, 0xf72585];
    let stops = hues.iter().enumerate().map(|(i, c)| Stop { t: i as f32 / 5., color: hex(*c) }).collect();
    let conic = Node::new(tr("ui.conic"), Kind::Ellipse { cx: x + 118., cy: y + 118., rx: 66., ry: 66., arc: None }, vec![AppItem::fill(Paint::Grad {
        kind: GradKind::Conic, stops, p0: Point::new(x + 118., y + 118.), p1: Point::new(x + 184., y + 118.), ratio: 1., spread: Spread::Pad, focus: kurbo::Vec2::ZERO,
    })]);
    let guide = Node::new(tr("ui.text_guide"), Kind::Path(vec![curve(&[(x + 34., y + 122.), (x + 58., y + 58.), (x + 118., y + 32.), (x + 178., y + 58.), (x + 202., y + 122.)])]), vec![]);
    let mut t = text(tr("ui.demo_text_on_curve"), 0., 0., 22., 700, ink.clone());
    if let Kind::Text(t) = &mut t.kind {
        t.on_path = Some(guide.id);
        t.align = 1;
    }
    // insieme, così spostando il cerchio la scritta lo segue
    v.push(Node::group(tr("ui.object_group"), [conic, guide, t].map(Arc::new).to_vec(), false));
    // motivi
    let (x, y) = cell(9);
    let pats: Vec<Pattern> = [(0, 0xe63946u32), (4, 0x277da1), (5, 0x2a9d8f)].iter().map(|(i, c)| crate::pattern::preset(*i, &hex(*c))).collect();
    let pat = |k: usize, z: f64, x: f64, y: f64| AppItem::fill(Paint::Pattern { id: pats[k].id, xf: Affine::translate((x, y)) * Affine::scale(z), fixed: false });
    v.push(Node::new(tr("ui.star"), Kind::Star { cx: x + 62., cy: y + 70., n: 5, r1: 66., r2: 34., rot: 0., poly: false }, vec![fill(hex(0xffd8d2)), pat(0, 0.8, x, y), st(hex(0xe63946), 3.)]));
    v.push(Node::new(tr("ui.demo_wave"), Kind::Ellipse { cx: x + 180., cy: y + 62., rx: 56., ry: 56., arc: None }, vec![fill(hex(0xd7ecf7)), pat(1, 0.8, x + 120., y), st(hex(0x277da1), 3.)]));
    let mut n = text("ABC", x + 8., y + 200., 88., 800, ink.clone());
    n.style = vec![fill(hex(0xd5efe9)), pat(2, 0.7, 0., 0.), st(hex(0x2a9d8f), 2.5)];
    v.push(n);
    // grafico: i numeri stanno nel foglio di calcolo del documento
    let (x, y) = cell(13);
    for (c, t) in [("B1", "2025"), ("C1", "2026"), ("A2", tr("ui.demo_apples")), ("B2", "30"), ("C2", "48"), ("A3", tr("ui.demo_pears")), ("B3", "42"), ("C3", "39"), ("A4", tr("ui.demo_plums")), ("B4", "18"), ("C4", "=C2-10")] {
        d.sheet.cells.insert(c.into(), t.into());
    }
    let mut c = crate::chart::Chart::new(crate::chart::ChartKind::Bars, "A1:C4".into());
    (c.x, c.y, c.w, c.h) = (x, y + 2., 238., 204.);
    c.title.s = tr("ui.demo_harvest").into();
    c.title.size = 17.;
    v.push(Node::new(tr("ui.chart"), Kind::Chart(c), vec![fill(ink.clone())]));
    // stili misti
    let (x, y) = cell(14);
    let words = tr("ui.demo_words");
    let mut n = text(words, x, y + 46., 40., 400, ink.clone());
    if let Kind::Text(t) = &mut n.kind {
        t.line_h = 1.2;
        let mut at = 0;
        for (i, w) in words.split([' ', '\n']).enumerate() {
            let r = at..at + w.len();
            at += w.len() + 1;
            t.format(r, |f| match i % 6 {
                0 => { f.weight = Some(800); f.style = Some(vec![fill(hex(0xe63946))]) }
                1 => { f.italic = Some(true); f.style = Some(vec![fill(hex(0x277da1))]) }
                2 => { f.weight = Some(800); f.style = Some(vec![AppItem::stroke(Stroke::new(ink.clone(), 1.4))]) }
                3 => { f.size = Some(52.); f.weight = Some(700); f.style = Some(vec![grad(GradKind::Linear, 0xf72585, 0x4361ee, (0., 0.), (200., 0.))]) }
                4 => { f.weight = Some(300); f.spacing = Some(4.) }
                _ => { f.weight = Some(700); f.style = Some(vec![fill(hex(0x2a9d8f))]) }
            });
        }
    }
    v.push(n);
    // decora: un albero fatto e uno da fare
    let (x, y) = cell(15);
    let svg = |s: &str, x: f64, y: f64, k: f64, name: &str, st: Style| {
        let mut b = BezPath::from_svg(s).unwrap();
        b.apply_affine(Affine::translate((x, y)) * Affine::scale(k));
        Node::new(name, Kind::Path(bez_to_subs(&b)), st)
    };
    const TREE: &str = "M75 0L118 62H100L136 122H112L150 190H0L38 122H14L50 62H32Z";
    let tree = svg(TREE, x, y + 8., 1., tr("ui.demo_tree"), vec![fill(hex(0x1f8a4c))]);
    v.push(svg(TREE, x + 156., y + 66., 0.695, tr("ui.demo_tree"), vec![fill(hex(0x2aa35c))]));
    let ball = Node::new(tr("ui.demo_ball"), Kind::Ellipse { cx: x + 184., cy: y + 26., rx: 6., ry: 6., arc: None }, vec![fill(hex(0xe63946))]);
    let star = Node::new(tr("ui.star"), Kind::Star { cx: x + 212., cy: y + 26., n: 5, r1: 8., r2: 3.6, rot: 0., poly: false }, vec![fill(hex(0xffc832))]);
    let deco = (tree.id, ball.id, star.id);
    v.extend([tree, ball, star]);
    // oggetti lungo una linea
    let (x, y) = cell(16);
    let line = Node::new(tr("ui.path"), Kind::Path(vec![curve(&[(x + 6., y + 150.), (x + 60., y + 60.), (x + 125., y + 105.), (x + 180., y + 165.), (x + 232., y + 70.)])]), vec![st(hex(0xb9bcc8), 2.)]);
    let mut along = vec![line.id];
    v.push(line);
    for (i, c) in [0xe63946u32, 0xf3722c, 0xf9c74f, 0x43aa8b, 0x277da1, 0x7209b7, 0xf72585].iter().enumerate() {
        let n = svg("M0 0H14L22 9L14 18H0L7 9Z", x + i as f64 * 34., y + 100., 1.15, tr("ui.demo_arrow"), vec![fill(hex(*c))]);
        along.push(n.id);
        v.push(n);
    }
    // raggio degli angoli
    let (x, y) = cell(17);
    for (i, (w, c)) in [(Which::All, 0xe76f51u32), (Which::Convex, 0x2a9d8f), (Which::Concave, 0x4361ee)].into_iter().enumerate() {
        let mut n = svg("M22 0H48V22H70V48H48V70H22V48H0V22H22Z", x + i as f64 * 82., y + 68., 1.02, tr("ui.demo_cross"), vec![fill(hex(c))]);
        n.corners = Corners { r: 10., which: w };
        v.push(n);
    }
    // effetti dal vivo
    let (x, y) = cell(18);
    let fx = |mut n: Node, e: Vec<Effect>| { n.effects = e; n };
    v.push(fx(Node::new(tr("ui.demo_sun"), Kind::Ellipse { cx: x + 55., cy: y + 55., rx: 42., ry: 42., arc: None }, vec![fill(hex(0xf9c74f))]), vec![Effect::ZigZag { size: 7., period: 14., smooth: false }]));
    v.push(fx(Node::new(tr("ui.rectangle"), Kind::Rect { x: x + 140., y: y + 15., w: 80., h: 80., r: 0. }, vec![fill(hex(0xf72585))]), vec![Effect::Twist(75.)]));
    v.push(fx(Node::new(tr("ui.demo_petal"), Kind::Ellipse { cx: x + 55., cy: y + 128., rx: 9., ry: 20., arc: None }, vec![fill(hex(0x7209b7))]), vec![Effect::RepeatRadial { n: 9, radius: 26. }]));
    v.push(fx(Node::new(tr("ui.rectangle"), Kind::Rect { x: x + 130., y: y + 138., w: 102., h: 42., r: 6. }, vec![fill(hex(0x4cc9f0))]), vec![Effect::Wave { size: 7., period: 34. }]));
    // forme sovrapposte, per il menu del tasto destro
    let (x, y) = cell(19);
    v.push(Node::new(tr("ui.demo_circle"), Kind::Ellipse { cx: x + 85., cy: y + 82., rx: 72., ry: 72., arc: None }, vec![fill(hex(0xf3722c))]));
    v.push(Node::new(tr("ui.star"), Kind::Star { cx: x + 148., cy: y + 118., n: 6, r1: 82., r2: 46., rot: 0.2, poly: false }, vec![fill(hex(0x277da1))]));

    d.patterns = pats;
    d.edit(d.layers[0].id, |n| *n.children_mut().unwrap() = v.into_iter().map(Arc::new).collect());
    let mut l = Node::group(tr("ui.demo_notes"), notes.into_iter().map(Arc::new).collect(), true);
    l.locked = true;
    d.layers.insert(0, l.into());
    // questi due passano dagli strumenti veri
    let _ = crate::ops::along_line(&mut d, &along, true);
    let (g, _) = crate::decorate::decorate(&mut d, &[deco.0], &[deco.1, deco.2], &crate::decorate::Opts { density: 56., color: 35., turn: 25., seed: 4, natural: false });
    crate::ops::group(&mut d, &[&[deco.0][..], &g].concat(), false);
    crate::ops::settle(&mut d, &[]);
    d
}
