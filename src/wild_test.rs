//! Prova su SVG scritti da altri: si aprono, si salvano e si modificano senza rompersi?
//! VEZERIA_SVG=cartella VEZERIA_ESITO=esito.tsv cargo test --release wild -- --nocapture
//! Accanto a ogni file.svg può esserci file.png, disegnato da un altro programma, con cui confrontare.
use crate::model::*;
use crate::{color::Proof, decorate, geom, ops, raster, scene, svg_in, svg_out};
use kurbo::{Affine, Point, Shape, Vec2};
use rayon::prelude::*;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn draw(d: &Doc, w: u32, h: u32) -> Option<image::RgbImage> {
    let b = d.boards[0].rect;
    let k = (w as f64 / b.width()).min(h as f64 / b.height());
    let s = scene::build(d, k, Proof::Off);
    let p = raster::render(&s.cmds, b, k, Some(Color::white()), &s.proof)?;
    let i = image::RgbImage::from_raw(p.width(), p.height(), p.data().chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect())?;
    Some(if i.dimensions() == (w, h) { i } else { image::imageops::resize(&i, w, h, image::imageops::FilterType::Triangle) })
}
/// Percentuale di pixel chiaramente diversi; i bordi spostati di un pixel non contano.
fn differ(a: &image::RgbImage, b: &image::RgbImage) -> f64 {
    let (w, h) = a.dimensions();
    if (w, h) != b.dimensions() { return 100. }
    let far = |p: &image::Rgb<u8>, q: &image::Rgb<u8>| (0..3).any(|i| p.0[i].abs_diff(q.0[i]) > 40);
    let bad = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|(x, y)| {
        let near = |s: &image::RgbImage, t: &image::RgbImage| {
            let p = s.get_pixel(*x, *y);
            (y.saturating_sub(1)..(y + 2).min(h)).all(|v| (x.saturating_sub(1)..(x + 2).min(w)).all(|u| far(p, t.get_pixel(u, v))))
        };
        far(a.get_pixel(*x, *y), b.get_pixel(*x, *y)) && (near(a, b) || near(b, a))
    }).count();
    bad as f64 * 100. / (w * h) as f64
}
fn leaves(d: &Doc) -> Vec<Id> { d.walk_editable().iter().filter(|n| n.0.children().is_none()).map(|n| n.0.id).collect() }
fn sane(d: &Doc) -> Result<(), String> {
    for (n, w) in d.walk() {
        if w.as_coeffs().iter().any(|v| !v.is_finite()) { return Err(format!("posizione non valida: {}", n.name)) }
        if let Some(b) = n.base_path() { if b.segments().any(|s| !s.is_finite()) { return Err(format!("nodi non validi: {}", n.name)) } }
    }
    Ok(())
}
/// Le modifiche che farebbe una persona. Restituisce la prima che non ha avuto effetto o ha rovinato il documento.
fn edit(d0: &Doc) -> Result<(), String> {
    let all = leaves(d0);
    if all.is_empty() { return Ok(()) }
    let some: Vec<Id> = all.iter().step_by((all.len() / 12).max(1)).copied().collect();
    let r = d0.boards[0].rect;
    let by = Vec2::new(r.width() * 0.05, r.height() * 0.03);
    let run = |name: &str, f: &dyn Fn(&mut Doc) -> Result<(), String>| -> Result<(), String> {
        let mut d = d0.clone();
        catch_unwind(AssertUnwindSafe(|| f(&mut d))).map_err(|_| format!("{name}: CHIUSURA"))?.map_err(|e| format!("{name}: {e}"))?;
        sane(&d).map_err(|e| format!("{name}: {e}"))?;
        catch_unwind(AssertUnwindSafe(|| drop(scene::build(&d, 1., Proof::Off)))).map_err(|_| format!("{name}: CHIUSURA nel disegno"))
    };
    run("sposta", &|d| {
        let was: Vec<_> = some.iter().map(|i| ops::world_bounds(d, *i)).collect();
        ops::transform(d, &some, Affine::translate(by));
        for (i, a) in some.iter().zip(was) { if let (Some(a), Some(b)) = (a, ops::world_bounds(d, *i)) { if ((b.origin() - a.origin()) - by).hypot() > 0.01 * by.hypot() + 1e-6 { return Err(format!("{:?} invece di {by:?}", b.origin() - a.origin())) } } }
        Ok(())
    })?;
    run("scala e ruota", &|d| { ops::transform(d, &some, Affine::rotate_about(0.4, r.center()) * Affine::scale_about(0.5, r.center())); Ok(()) })?;
    run("colore", &|d| {
        for i in &some { d.edit(*i, |n| n.paints_mut(&mut |p| *p = Paint::Solid(Color::rgb8(255, 0, 128)))); }
        Ok(())
    })?;
    run("converti in tracciato", &|d| { ops::to_paths(d, &some); Ok(()) })?;
    run("nodi", &|d| {
        ops::to_paths(d, &some);
        for i in &some { d.edit(*i, |n| if let Kind::Path(s) = &mut n.kind { for s in s { if let Some(p) = s.nodes.first_mut() { p.p += by; p.hin += by; p.hout += by } geom::auto_smooth(s, None); } }); }
        Ok(())
    })?;
    run("angoli", &|d| { for i in &some { d.edit(*i, |n| n.corners.r = r.width() * 0.01); } Ok(()) })?;
    run("effetto", &|d| { for i in &some { d.edit(*i, |n| n.effects.push(Effect::Wave { size: r.width() * 0.005, period: r.width() * 0.05 })); } Ok(()) })?;
    run("unione", &|d| { let _ = ops::boolean(d, &some[..some.len().min(4)], geom::Op::Union); Ok(()) })?;
    run("sottrazione", &|d| { let _ = ops::boolean(d, &some[..some.len().min(3)], geom::Op::Difference); Ok(()) })?;
    run("dividi", &|d| { let _ = ops::break_apart(d, &some[..1]); Ok(()) })?;
    run("espandi", &|d| { ops::expand(d, &some[..some.len().min(4)]); Ok(()) })?;
    run("raggruppa e duplica", &|d| { if let Some(g) = ops::group(d, &some, false) { ops::duplicate(d, &[g], by); ops::ungroup(d, &[g]); } Ok(()) })?;
    run("decora", &|d| {
        let big = *all.iter().max_by(|a, b| { let s = |i: &Id| ops::world_bounds(d0, *i).map_or(0., |r| r.area()); s(a).total_cmp(&s(b)) }).unwrap();
        let l = d.layers.last().unwrap().id;
        let z = r.width().min(r.height()) * 0.03;
        let b = ops::add(d, l, Node::new("b", Kind::Ellipse { cx: r.x0, cy: r.y0, rx: z, ry: z, arc: None }, vec![AppItem::fill(Paint::Solid(Color::black()))]));
        decorate::decorate(d, &[big], &[b], &decorate::Opts { color: 50., turn: 50., ..Default::default() });
        Ok(())
    })?;
    run("disponi lungo la linea", &|d| {
        let l = d.layers.last().unwrap().id;
        let p = SubPath { nodes: vec![PNode::corner(r.origin()), PNode::corner(Point::new(r.x1, r.y1))], closed: false };
        let g = ops::add(d, l, Node::new("l", Kind::Path(vec![p]), vec![AppItem::stroke(Stroke::new(Color::black(), 1.))]));
        let closed: Vec<Id> = some.iter().copied().filter(|i| d.node(*i).and_then(|n| n.base_path()).is_some_and(|b| b.area().abs() > 0.)).take(6).chain([g]).collect();
        let _ = ops::along_line(d, &closed, true);
        Ok(())
    })?;
    run("aggiusta forme", &|d| { for i in &some { let _ = crate::tidy::tidy(d, *i, &Default::default()); } Ok(()) })?;
    run("standardizza", &|d| { let o = crate::tidy::Opts { standard: true, ..Default::default() }; for i in &some { let _ = crate::tidy::tidy_at(d, *i, &some, &o); } Ok(()) })?;
    run("incroci", &|d| { ops::crossing(d, r.center()); Ok(()) })
}
fn one(p: &Path) -> (String, [f64; 5], String) {
    let name = p.to_string_lossy().to_string();
    let Ok(bytes) = std::fs::read(p) else { return (name, [0.; 5], "lettura".into()) };
    let s = svg_in::decode(&bytes);
    let t = Instant::now();
    let (d, warn) = match catch_unwind(|| svg_in::import_from(&s, p.parent())) { Err(_) => return (name, [100., 100., 0., 0., 0.], "CHIUSURA apertura".into()), Ok(Err(e)) => return (name, [100., 100., 0., 0., 0.], format!("rifiutato: {e}")), Ok(Ok(v)) => v };
    let open = t.elapsed().as_secs_f64();
    let n = d.walk().len() as f64;
    let mut note = vec![];
    if !warn.is_empty() { note.push(format!("avvisi: {}", warn.join(" / "))) }
    if let Err(e) = sane(&d) { note.push(format!("ROTTO {e}")) }
    let refer = image::open(p.with_extension("png")).ok().map(|i| {
        let i = i.to_rgba8();
        image::RgbImage::from_fn(i.width(), i.height(), |x, y| { let c = i.get_pixel(x, y).0; image::Rgb([0, 1, 2].map(|k| ((c[k] as u32 * c[3] as u32 + 255 * (255 - c[3] as u32)) / 255) as u8)) })
    });
    let r = d.boards[0].rect;
    let z = 400. / r.width().max(r.height());
    let (w, h) = refer.as_ref().map(|i| i.dimensions()).unwrap_or((((r.width() * z) as u32).max(1), ((r.height() * z) as u32).max(1)));
    let mine = match catch_unwind(AssertUnwindSafe(|| draw(&d, w, h))) { Ok(Some(i)) => i, Ok(None) => return (name, [100., 100., open, 0., n], "non disegnato".into()), Err(_) => return (name, [100., 100., open, 0., n], "CHIUSURA disegno".into()) };
    if let Some(o) = std::env::var_os("VEZERIA_IMMAGINI") {
        let f = name.trim_start_matches('/').replace(['/', ' '], "_");
        let _ = mine.save(PathBuf::from(o).join(f).with_extension("png"));
    }
    let far = refer.map_or(0., |i| differ(&mine, &i));
    // salva e riapri, con e senza i dati di Vezeria
    let mut back = 0.;
    match catch_unwind(AssertUnwindSafe(|| (svg_out::export(&d, Some(&Default::default()), None), svg_out::export(&d, None, None)))) {
        Err(_) => note.push("CHIUSURA salvataggio".into()),
        Ok((full, plain)) => {
            match svg_out::restore(&full) { Ok(Some(q)) if q.doc == d => {} Ok(Some(_)) => note.push("RIAPERTO DIVERSO".into()), Ok(None) => note.push("DATI PERSI".into()), Err(e) => note.push(format!("NON RIAPERTO {e}")) }
            match svg_in::import(&plain) { Ok((q, _)) => back = draw(&q, w, h).map_or(100., |i| differ(&mine, &i)), Err(e) => { back = 100.; note.push(format!("SVG non valido: {e}")) } }
        }
    }
    let t = Instant::now();
    if let Err(e) = edit(&d) { note.push(format!("MODIFICA {e}")) }
    (name, [far, back, open, t.elapsed().as_secs_f64(), n], note.join(" | "))
}
fn open(body: &str) -> Doc {
    svg_in::import(&format!("<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' viewBox='0 0 200 200'>{body}</svg>")).unwrap().0
}
fn at(d: &Doc, x: u32, y: u32) -> [u8; 3] { draw(d, 200, 200).unwrap().get_pixel(x, y).0 }
/// File veri che chiudevano o bloccavano il programma.
#[test]
fn hostile() {
    // ritagli, maschere, copie e testi che richiamano sé stessi
    for b in [
        "<clipPath id='a'><rect width='9' height='9' clip-path='url(#a)'/></clipPath><rect width='90' height='90' clip-path='url(#a)'/>",
        "<mask id='a' mask='url(#a)'><rect width='99' height='99' fill='#fff' mask='url(#a)'/></mask><rect width='90' height='90' mask='url(#a)'/>",
        "<g id='a'><use xlink:href='#a'/><use xlink:href='#a'/><use xlink:href='#a'/></g>",
        "<text id='a'><textPath xlink:href='#a'>ciao</textPath></text>",
        "<pattern id='a' width='9' height='9' patternUnits='userSpaceOnUse'><rect width='9' height='9' fill='url(#a)'/></pattern><rect width='90' height='90' fill='url(#a)'/>",
    ] { let d = open(b); sane(&d).unwrap(); draw(&d, 200, 200); }
    // motivi dentro motivi: dieci pezzi a livello, otto livelli
    let mut b = String::new();
    for k in 0..8 { b += &format!("<pattern id='p{k}' width='20' height='20' patternUnits='userSpaceOnUse' patternTransform='scale(.5)'>{}</pattern>", format!("<rect width='20' height='20' fill='url(#p{})' stroke='red'/>", k + 1).repeat(10)) }
    let t = Instant::now();
    draw(&open(&(b + "<rect width='200' height='200' fill='url(#p0)'/>")), 200, 200);
    assert!(t.elapsed().as_secs() < 60);
    // stemma vero: il contorno di questa curva non finiva mai
    let d = open("<path fill='none' stroke='#000' stroke-width='.57' d='M74.92 97.2c10.52 0 13.29-4.27 13.29-4.27s0 0 0 0c-.25-3.25.27-7.97.4-9.47.15-1.87.87-3.96.87-4.98 0-1.04-1.16-4.95-14.15-4.95-13 0-15.07 4.02-15.07 4.95.18 1.84.37 3.5.53 4.98.6 5.68 1.1 8.79 1.45 10.58 0 0 2.16 3.16 12.68 3.16z'/>");
    draw(&d, 200, 200);
    edit(&d).unwrap();
    // gruppi molto annidati: il file salvato deve riaprirsi
    let d = open(&format!("{}<rect width='9' height='9'/>{}", "<g opacity='.9'>".repeat(150), "</g>".repeat(150)));
    assert!(svg_out::restore(&svg_out::export(&d, Some(&Default::default()), None)).unwrap().is_some_and(|q| q.doc == d));
}
/// I file salvati quando il programma si chiamava Vettoria o Vezier conservano tutto.
#[test]
fn former_name() {
    let d = open("<rect width='90' height='90' fill='red'/>");
    let s = svg_out::export(&d, Some(&Default::default()), None);
    assert!(s.contains("vezeria-dati"));
    for old in ["vettoria-dati", "vezier-dati"] { assert!(svg_out::restore(&s.replace("vezeria-dati", old)).unwrap().is_some_and(|q| q.doc == d)); }
}
/// Ombre e colori scritti come filtri diventano proprietà modificabili.
#[test]
fn filters() {
    let f = |steps: &str| open(&format!("<filter id='f' color-interpolation-filters='sRGB'>{steps}</filter><rect id='r' x='50' y='50' width='100' height='100' fill='#fff' filter='url(#f)'/>"));
    let find = |d: &Doc| d.walk().iter().find(|n| n.0.name == "r").unwrap().0.clone();
    let d = f("<feGaussianBlur in='SourceAlpha' stdDeviation='3' result='b'/><feOffset in='b' dx='5' dy='6' result='o'/><feMerge><feMergeNode in='o'/><feMergeNode in='SourceGraphic'/></feMerge>");
    let s = find(&d).shadow.clone().unwrap();
    assert_eq!((s.dx, s.dy, s.blur, find(&d).blur), (5., 6., 3., 0.));
    // ombra interna di Inkscape: scura al bordo, bianca al centro, niente fuori
    let d = f("<feFlood flood-color='#000' result='c'/><feGaussianBlur in='SourceGraphic' stdDeviation='4' result='b'/><feOffset in='b' dx='6' dy='6' result='o'/><feComposite in='c' in2='o' operator='out' result='h'/><feComposite in='h' in2='SourceGraphic' operator='atop'/>");
    assert!(at(&d, 53, 100)[0] < 120 && at(&d, 100, 100)[0] > 245 && at(&d, 40, 100)[0] > 245);
    let d = f("<feColorMatrix values='0 0 0 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 1 0'/>");
    assert_eq!(at(&d, 100, 100), [255, 0, 0]);
    let d = open("<rect id='r' width='100' height='100' fill='#fff' style='filter:invert(1) blur(2px) drop-shadow(3px 4px 5px rgba(255, 0, 0, .5))'/>");
    let n = find(&d);
    assert!(n.blur == 2. && n.shadow.as_ref().is_some_and(|s| (s.dx, s.dy) == (3., 4.)) && at(&d, 50, 50) == [0, 0, 0]);
}
#[test]
fn css() {
    let d = open("<style>.a{fill:red}<!-- nota -->/* nota */ g > .a{fill:hsl(120,100%,25%) !important} .a{fill:blue}</style><g><rect class='a' width='200' height='200'/></g>");
    assert_eq!(at(&d, 100, 100), [0, 128, 0]);
    // una dichiarazione rotta non porta via quelle dopo; variabili; @media
    let d = open("<style>@import 'x.css'; @media print { rect { fill: red } } rect { --a: blue; -x-y: Alpha(Opacity=5) ??; fill: var(--b, red) } @media (prefers-color-scheme: dark) { rect { fill: red } }</style><rect style='filter: progid:X.Y(a=1); font: ; /* fill: red; */ --b: rgb(0 128 0)' width='200' height='200'/>");
    assert_eq!(at(&d, 100, 100), [0, 128, 0]);
    // sfumatura che svanisce in una maschera
    let d = open("<linearGradient id='g'><stop stop-color='#fff'/><stop offset='1'/></linearGradient><mask id='m' maskUnits='userSpaceOnUse' x='0' y='0' width='200' height='200'><rect width='200' height='200' fill='url(#g)'/></mask><rect width='200' height='200' mask='url(#m)'/>");
    assert!(at(&d, 5, 100)[0] < 40 && at(&d, 195, 100)[0] > 215);
}
/// Un colore che non si capisce non cancella quello scritto prima; quelli di CSS 4 si leggono.
#[test]
fn modern_colors() {
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2);
    let on = |attr: &str| at(&open(&format!("<g style='--d: light-dark(rgb(0, 128, 0), var(--x, #fff))'><rect width='200' height='200' {attr}/></g>")), 100, 100);
    let green = [0, 128, 0];
    for a in [
        "style='fill: light-dark(green, #fff)'", "style='fill: green; fill: light-dark(var(--no, rgb(0, 128, 0)), var(--k, #121212))'", "style='fill: var(--d)'",
        "style='fill: green; fill: color(prophoto-rgb 1 0 0)'", "style='fill: green; fill: color-mix(in lab, red, blue)'", "fill='green' style='fill: boh(1, 2)'",
        "fill='env(--c, green)'", "fill='light-dark(green, red)'", "style='fill: hwb(120 0% 49.8%)'", "style='fill: color(srgb 0 0.50196 0 / 100%)'",
        "style='fill: oklab(51.975% -0.1403 0.10768)'", "style='fill: oklch(51.975% 0.17686 142.495)'", "style='fill: lab(46.2775% -47.5521 48.5837)'", "style='fill: lch(46.2775% 67.9892 134.3912)'",
    ] { assert!(near(on(a), green), "{a}: {:?}", on(a)) }
    // arancione di un logo vero, scritto due volte
    assert!(near(on("style='fill:#000;fill:color(display-p3 0.9059 0.2824 0.1059)'"), [251, 53, 0]), "{:?}", on("style='fill:#000;fill:color(display-p3 0.9059 0.2824 0.1059)'"));
    assert_eq!(at(&open("<linearGradient id='g'><stop stop-color='red' style='stop-color:green;stop-color:boh()'/><stop offset='1' stop-color='green'/></linearGradient><rect width='200' height='200' fill='url(#g)'/>"), 5, 100), green);
    assert_eq!(on("style='fill: none; fill: boh()'"), [255; 3]);
}
/// Il punto luce resta al suo posto dopo una trasformazione qualsiasi, salvando, riaprendo e in ogni modo di disegnare.
#[test]
fn gradient_focus() {
    let body = |t: &str| format!("<radialGradient id='g' gradientUnits='userSpaceOnUse' cx='100' cy='100' r='80' fx='130' fy='60' gradientTransform='{t}'><stop stop-color='#fff'/><stop offset='1'/></radialGradient><rect width='200' height='200' fill='url(#g)'/>");
    for t in ["", "translate(40 30) scale(.6 .8)", "matrix(.7 .3 -.5 .6 60 5)", "matrix(-.8 .1 .4 .7 140 10)", "rotate(35 100 100) scale(1 .5) translate(0 100)"] {
        let d = open(&body(t));
        let m = svg_in::transform(t);
        // la luce è dove cade il fuoco, il nero dove cade il cerchio
        let f = m * Point::new(130., 60.);
        assert!(at(&d, f.x as u32, f.y as u32)[0] > 235, "{t}: {:?}", at(&d, f.x as u32, f.y as u32));
        let mut seen = 0;
        for k in 0..24 {
            let e = Point::new(100., 100.) + Vec2::from_angle(k as f64 * std::f64::consts::TAU / 24.) * 80.;
            // a metà strada tra fuoco e bordo il grigio è a metà
            let q = m * Point::new(130., 60.).lerp(e, 0.5);
            if q.x < 1. || q.y < 1. || q.x > 198. || q.y > 198. { continue }
            let c = at(&d, q.x as u32, q.y as u32)[0];
            assert!(c.abs_diff(128) < 14, "{t} {k}: {c}");
            seen += 1;
        }
        assert!(seen > 8);
        let a = draw(&d, 200, 200).unwrap();
        let (q, _) = svg_in::import(&svg_out::export(&d, None, None)).unwrap();
        assert!(differ(&a, &draw(&q, 200, 200).unwrap()) < 0.1, "{t}");
        assert!(svg_out::restore(&svg_out::export(&d, Some(&Default::default()), None)).unwrap().is_some_and(|q| q.doc == d));
    }
    // un fuoco fuori dal cerchio si ferma appena dentro; senza fuoco resta tutto al centro
    draw(&open(&body("").replace("fx='130'", "fx='900'")), 200, 200).unwrap();
    assert!(at(&open(&body("").replace("fx='130' fy='60'", "")), 100, 100)[0] > 250);
}
/// I trattini di un rettangolo arrotondato partono dal lato alto, dopo l'angolo.
#[test]
fn dashed_rounded_rect() {
    for r in ["rx='20'", "rx='20' ry='30'", "rx='50' ry='50'"] {
        let d = open(&format!("<rect x='50' y='50' width='100' height='100' {r} fill='none' stroke='#000' stroke-width='6' stroke-dasharray='12 400'/>"));
        let x = if r.contains("rx='50'") { 100 } else { 70 };
        assert!(at(&d, x + 5, 50)[0] < 60, "{r}");
        for (x, y) in [(50, 100), (x - 6, 51), (x + 20, 50), (100, 150)] { assert!(at(&d, x, y)[0] > 200, "{r} {x} {y}") }
    }
}
#[test]
fn wild() {
    let Some(root) = std::env::var_os("VEZERIA_SVG").map(PathBuf::from) else { return };
    fn find(p: &Path, o: &mut Vec<PathBuf>) {
        if p.is_file() { return o.push(p.into()) }
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() { let p = e.path(); if p.is_dir() { find(&p, o) } else if p.extension().is_some_and(|e| e == "svg" || e == "SVG") { o.push(p) } }
    }
    let mut v = vec![];
    find(&root, &mut v);
    v.sort();
    let out = std::sync::Mutex::new(std::io::BufWriter::new(std::fs::File::create(std::env::var("VEZERIA_ESITO").unwrap_or("esito.tsv".into())).unwrap()));
    // un crollo del processo non lascia tracce: il nome si scrive prima di cominciare
    let trace = std::env::var_os("VEZERIA_TRACCIA").is_some();
    v.par_iter().for_each(|p| {
        if trace { eprintln!("> {}", p.display()) }
        let (n, k, note) = one(p);
        use std::io::Write;
        let mut o = out.lock().unwrap();
        if trace { eprintln!("< {}", p.display()) }
        writeln!(o, "{}\t{:.3}\t{:.3}\t{:.3}\t{:.2}\t{}\t{}", n, k[0], k[1], k[2], k[3], k[4], note.replace(['\n', '\t'], " ")).unwrap();
        o.flush().unwrap();
    });
}
