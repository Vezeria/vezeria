//! Penna grafica: pressione, inclinazione e gomma sul retro.
//! Su Windows i dati arrivano dai messaggi WM_POINTER; altrove si usa la forza del tocco, se il sistema la comunica.
use kurbo::Point;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// in pixel fisici della finestra
    pub px: (f64, f64),
    pub force: f64,
    /// gradi da verticale, verso destra e verso il basso
    pub tilt: (f64, f64),
    pub eraser: bool,
}
/// Stato della penna in un punto del tratto: pressione 0..1, direzione dell'inclinazione, quanto è inclinata 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch { pub force: f64, pub dir: f64, pub flat: f64 }
impl Default for Touch { fn default() -> Self { Touch { force: 1., dir: 0., flat: 0. } } }
impl From<Sample> for Touch {
    fn from(s: Sample) -> Touch {
        let t = |v: f64| if v.is_finite() { v.clamp(-89., 89.) } else { 0. };
        let (x, y) = (t(s.tilt.0).to_radians().tan(), t(s.tilt.1).to_radians().tan());
        // oltre 60° dalla verticale la mano non arriva: è già il massimo
        Touch { force: force(s.force), dir: y.atan2(x), flat: (x.hypot(y).atan().to_degrees() / 60.).clamp(0., 1.) }
    }
}
/// Mai negativa, mai oltre 1; un valore illeggibile vale come una mano ferma.
pub fn force(v: f64) -> f64 { if v.is_nan() { 1. } else { v.clamp(0., 1.) } }

static QUEUE: Mutex<Vec<Sample>> = Mutex::new(vec![]);
#[cfg_attr(not(windows), allow(dead_code))]
fn push(s: Sample) {
    if let Ok(mut q) = QUEUE.lock() {
        // con la finestra ferma nessuno svuota la coda
        if q.len() > 4000 { q.clear() }
        q.push(s);
    }
}
/// Posizioni della penna dall'ultimo fotogramma, tutte: a 240 Hz sono diverse per ogni ridisegno.
pub fn read(ctx: &egui::Context) -> Vec<Sample> {
    let v = QUEUE.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
    if !v.is_empty() { return v }
    let k = ctx.pixels_per_point() as f64;
    ctx.input(|i| i.events.iter().filter_map(|e| match e {
        egui::Event::Touch { pos, force: Some(f), phase, .. } if *phase != egui::TouchPhase::Cancel => Some(Sample { px: (pos.x as f64 * k, pos.y as f64 * k), force: *f as f64, tilt: (0., 0.), eraser: false }),
        _ => None,
    }).collect())
}
/// Toglie i punti che non si noterebbero: resta un profilo di pochi nodi, comodo da ritoccare con lo strumento Larghezza.
fn thin(v: &[(f64, f64)], err: f64, at: &dyn Fn(&[(f64, f64)], f64) -> f64) -> Vec<(f64, f64)> {
    let (Some(a), Some(b)) = (v.first(), v.last()) else { return vec![] };
    let mut k = vec![*a, *b];
    while k.len() < 60 {
        let worst = v.iter().map(|p| ((at(&k, p.0) - p.1).abs(), *p)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        if worst.0 < err { break }
        let i = k.partition_point(|p| p.0 < worst.1 .0);
        if k.get(i).is_some_and(|p| p.0 - worst.1 .0 < 1e-9) { break }
        k.insert(i, worst.1);
    }
    k
}
type Marks = Vec<(f64, f64, f64)>;
/// Da campioni della penna a profilo di larghezza e a inclinazione lungo il tratto. Vuoti se non cambiano nulla.
pub fn profile(pts: &[Point], pen: &[Touch], min: f64) -> (Marks, Marks) {
    let n = pts.len().min(pen.len());
    if n < 2 { return (vec![], vec![]) }
    let mut d = vec![0.; n];
    for i in 1..n { d[i] = d[i - 1] + (pts[i] - pts[i - 1]).hypot() }
    let len = d[n - 1].max(1e-9);
    let t = |i: usize| d[i] / len;
    let w: Vec<(f64, f64)> = (0..n).map(|i| {
        // media con i vicini: il tremolio del sensore non deve diventare forma, ma gli estremi restano quelli
        let f = |i: usize| force(pen[i].force);
        let m = if i == 0 || i == n - 1 { f(i) } else { (f(i - 1) + 2. * f(i) + f(i + 1)) / 4. };
        (t(i), min + (1. - min) * m)
    }).collect();
    let width = if w.iter().all(|w| w.1 > 0.999) { vec![] } else {
        let ease = |k: &[(f64, f64)], t: f64| crate::geom::profile_at(&k.iter().map(|k| (k.0, k.1, k.1)).collect::<Vec<_>>(), t).0;
        thin(&w, 0.025, &ease).into_iter().map(|p| (p.0, p.1, p.1)).collect()
    };
    let nib = if pen[..n].iter().all(|p| p.flat < 0.08) { vec![] } else {
        // un pennino girato di mezzo giro è uguale: si va sempre per la via più corta, anche fra 359° e 1°
        let half = std::f64::consts::PI;
        let (mut a, mut dirs, mut set) = (0., vec![], false);
        for i in 0..n {
            // quasi verticale la direzione non significa nulla: resta l'ultima buona
            if pen[i].flat > 0.05 && pen[i].dir.is_finite() {
                let k = pen[i].dir - a;
                a = if set { a + k - (k / half).round() * half } else { pen[i].dir };
                set = true;
            }
            dirs.push((t(i), a));
        }
        let line = |k: &[(f64, f64)], t: f64| lerp_at(k, t);
        let flat: Vec<(f64, f64)> = (0..n).map(|i| (t(i), pen[i].flat)).collect();
        let (x, y) = (thin(&dirs, 0.06, &line), thin(&flat, 0.05, &line));
        let mut ts: Vec<f64> = x.iter().chain(&y).map(|p| p.0).collect();
        ts.sort_by(f64::total_cmp);
        ts.dedup();
        ts.into_iter().map(|t| (t, lerp_at(&x, t), lerp_at(&y, t))).collect()
    };
    (width, nib)
}
fn lerp_at(k: &[(f64, f64)], t: f64) -> f64 {
    let i = k.partition_point(|p| p.0 < t);
    if i == 0 { return k.first().map_or(0., |p| p.1) }
    let Some(b) = k.get(i) else { return k[k.len() - 1].1 };
    let a = k[i - 1];
    a.1 + (b.1 - a.1) * (t - a.0) / (b.0 - a.0).max(1e-12)
}

#[cfg(windows)]
mod os {
    use super::{push, Sample};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::Input::Pointer::{GetPointerPenInfoHistory, GetPointerType, POINTER_PEN_INFO};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{PEN_FLAG_ERASER, PEN_FLAG_INVERTED, PEN_MASK_PRESSURE, PEN_MASK_TILT_X, PEN_MASK_TILT_Y, PT_PEN, WM_NCDESTROY, WM_POINTERDOWN, WM_POINTERUPDATE};
    const ID: usize = 0x5645_5454;
    unsafe extern "system" fn hook(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
        if msg == WM_POINTERDOWN || msg == WM_POINTERUPDATE {
            let id = (wp & 0xffff) as u32;
            let mut kind = 0;
            if GetPointerType(id, &mut kind) != 0 && kind == PT_PEN {
                let mut n = 0u32;
                if GetPointerPenInfoHistory(id, &mut n, std::ptr::null_mut()) != 0 && n > 0 {
                    let mut v: Vec<POINTER_PEN_INFO> = vec![std::mem::zeroed(); n.min(1000) as usize];
                    n = v.len() as u32;
                    if GetPointerPenInfoHistory(id, &mut n, v.as_mut_ptr()) != 0 {
                        // la storia va dal più recente al più vecchio
                        for p in v[..(n as usize).min(v.len())].iter().rev() {
                            let mut q: POINT = p.pointerInfo.ptPixelLocation;
                            ScreenToClient(w, &mut q);
                            let has = |m: u32| p.penMask & m != 0;
                            push(Sample {
                                px: (q.x as f64, q.y as f64),
                                force: if has(PEN_MASK_PRESSURE) { p.pressure as f64 / 1024. } else { 1. },
                                tilt: (if has(PEN_MASK_TILT_X) { p.tiltX as f64 } else { 0. }, if has(PEN_MASK_TILT_Y) { p.tiltY as f64 } else { 0. }),
                                eraser: p.penFlags & (PEN_FLAG_ERASER | PEN_FLAG_INVERTED) != 0,
                            });
                        }
                    }
                }
            }
        }
        if msg == WM_NCDESTROY { RemoveWindowSubclass(w, Some(hook), ID); }
        DefSubclassProc(w, msg, wp, lp)
    }
    pub fn attach(w: isize) { unsafe { SetWindowSubclass(w as HWND, Some(hook), ID, 0); } }
}
/// Da chiamare una volta, dal thread della finestra.
pub fn attach(cc: &eframe::CreationContext) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(h) = cc.window_handle() { if let RawWindowHandle::Win32(h) = h.as_raw() { os::attach(h.hwnd.get()) } }
    }
    let _ = cc;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom;
    use crate::model::*;
    use kurbo::{BezPath, Shape};
    fn run(n: usize, f: impl Fn(f64) -> (f64, f64, f64)) -> (Vec<Point>, Vec<Touch>) {
        (0..=n).map(|i| { let t = i as f64 / n as f64; let (p, dir, flat) = f(t); (Point::new(t * 300., 40. * (t * 6.).sin()), Touch { force: p, dir, flat }) }).unzip()
    }
    fn stroke(p: &[Point], pen: &[Touch], brush: Option<BrushKind>) -> (BezPath, Stroke) {
        let (w, nib) = profile(p, pen, 0.);
        let s = Stroke { profile: w, nib, brush, cap: Cap::Round, join: Join::Round, ..Stroke::new(Color::black(), 20.) };
        (geom::stroke_outline(&geom::fit_curve(p, 1., false), &s, 0.05), s)
    }
    fn wide(b: &BezPath, x: f64) -> f64 { (-4000..4000).filter(|y| b.winding(Point::new(x, *y as f64 / 40.)) != 0).count() as f64 / 40. }
    #[test]
    fn pressure_ramp() {
        let (p, pen) = run(400, |t| (1. - (2. * t - 1.).abs(), 0., 0.));
        let (b, s) = stroke(&p, &pen, None);
        assert!((3..=20).contains(&s.profile.len()) && s.nib.is_empty(), "{}", s.profile.len());
        assert!(wide(&b, 3.) < 1.5 && wide(&b, 297.) < 1.5 && wide(&b, 150.) > 17.);
        // stacco a metà e valori impossibili
        let (p, mut pen) = run(300, |t| (if (0.45..0.55).contains(&t) { 0. } else { 0.8 }, 0., 0.));
        (pen[10].force, pen[20].force, pen[30].force) = (f64::NAN, 7., -3.);
        let (b, s) = stroke(&p, &pen, None);
        assert!(s.profile.iter().all(|w| (0. ..=1.).contains(&w.1)));
        assert!(b.bounding_box().is_finite() && wide(&b, 150.) < 1. && b.bounding_box().height() < 110.);
        // mouse: larghezza piena, nessun profilo
        let (p, pen) = run(50, |_| (1., 0., 0.));
        assert_eq!(profile(&p, &pen, 0.), (vec![], vec![]));
        assert_eq!(profile(&p[..1], &pen, 0.), (vec![], vec![]));
    }
    #[test]
    fn tilt_never_jumps() {
        let k = |g: f64| g.to_radians();
        // un giro intero, e avanti e indietro attorno a 0°
        for f in [Box::new(|t: f64| k(t * 360.).sin().atan2(k(t * 360.).cos())) as Box<dyn Fn(f64) -> f64>, Box::new(|t: f64| if (t * 100.) as i32 % 2 == 0 { k(359.) } else { k(1.) })] {
            let (p, pen) = run(360, |t| (1., f(t), 1.));
            let (_, nib) = profile(&p, &pen, 0.);
            let a: Vec<f64> = (0..=1000).map(|i| geom::nib_at(&nib, i as f64 / 1000.).0).collect();
            assert!(a.windows(2).all(|w| (w[1] - w[0]).abs() < 0.1), "scatto");
        }
        let s = Sample { px: (0., 0.), force: f64::NAN, tilt: (60., f64::INFINITY), eraser: false };
        let t = Touch::from(s);
        assert!(t.force == 1. && (t.flat - 1.).abs() < 1e-9 && t.dir.abs() < 1e-9);
        assert!((Touch::from(Sample { tilt: (0., 30.), ..s }).dir - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        // inclinata, la penna calligrafica cambia tratto
        let (p, pen) = run(100, |_| (1., 0., 1.));
        let (q, up) = run(100, |_| (1., std::f64::consts::FRAC_PI_2, 1.));
        let c = Some(BrushKind::Calligraphic);
        assert!((stroke(&p, &pen, c).0.area() / stroke(&q, &up, c).0.area() - 1.).abs() > 0.3);
    }
    #[test]
    fn brushes_and_loops() {
        // un otto stretto premuto forte: al centro non si apre un buco
        let p: Vec<Point> = (0..=300).map(|i| { let t = i as f64 / 300. * std::f64::consts::TAU; Point::new(60. * t.sin(), 25. * (2. * t).sin()) }).collect();
        let pen: Vec<Touch> = (0..=300).map(|i| Touch { force: 0.7 + 0.3 * (i as f64 / 20.).sin(), dir: i as f64 / 30., flat: 0.7 }).collect();
        for k in BrushKind::ALL.iter().map(|b| Some(b.0)).chain([None]) {
            let (b, _) = stroke(&p, &pen, k);
            assert!(!b.elements().is_empty() && b.bounding_box().is_finite(), "{k:?}");
            if matches!(k, None | Some(BrushKind::Calligraphic)) {
                let eo = geom::to_poly(&b, true);
                assert!((geom::poly_area(&eo).abs() - geom::poly_area(&geom::to_poly(&b, false)).abs()).abs() < 1., "{k:?}: le due regole di riempimento danno lo stesso disegno");
            }
            if k.is_none() { assert!(b.winding(Point::ZERO) != 0) }
            if matches!(k, None | Some(BrushKind::Calligraphic | BrushKind::Ink | BrushKind::Taper)) {
                // nessun forellino dentro il tratto: i soli vuoti sono i due occhielli dell'otto
                let holes = geom::to_poly(&b, false).iter().filter(|c| c.len() > 2).count();
                assert!(holes <= 3, "{k:?}: {holes} contorni");
            }
            assert!(b.elements().len() < 9000, "{k:?} {}", b.elements().len());
        }
    }
    #[test]
    fn fast_and_reopened() {
        // spirale a 240 Hz per 3 secondi
        let p: Vec<Point> = (0..720).map(|i| { let t = i as f64 / 720.; Point::new(200. * t * (t * 60.).cos(), 200. * t * (t * 60.).sin()) }).collect();
        let pen: Vec<Touch> = (0..720).map(|i| Touch { force: 0.5 + 0.5 * (i as f64 / 40.).sin(), ..Default::default() }).collect();
        let t = std::time::Instant::now();
        let (w, _) = profile(&p, &pen, 0.);
        assert!(t.elapsed().as_millis() < 300);
        let real = |i: usize| pen[i].force;
        let mut d = vec![0.; 720];
        for i in 1..720 { d[i] = d[i - 1] + (p[i] - p[i - 1]).hypot() }
        assert!((0..720).all(|i| (geom::profile_at(&w, d[i] / d[719]).0 - real(i)).abs() < 0.06));
        // salvato e riaperto: profilo e inclinazione tornano identici
        let (b, s) = stroke(&p, &pen.iter().map(|t| Touch { dir: 1., flat: 0.5, ..*t }).collect::<Vec<_>>(), Some(BrushKind::Calligraphic));
        assert!(!b.elements().is_empty());
        let mut doc = Doc::new(500., 500.);
        let l = doc.layers[0].id;
        let id = crate::ops::add(&mut doc, l, Node::new("t", Kind::Path(bez_to_subs(&geom::fit_curve(&p, 1., false))), vec![AppItem::stroke(s.clone())]));
        let r = crate::svg_out::restore(&crate::svg_out::export(&doc, Some(&Default::default()), None)).unwrap().unwrap().doc;
        assert!(matches!(&r.node(id).unwrap().style[0].look, Look::Stroke(k) if *k == s && k.nib.len() > 1));
    }
}
