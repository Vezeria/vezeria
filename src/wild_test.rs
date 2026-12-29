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
