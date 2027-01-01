//! Calamita per un punto: la punta della Penna, l'inizio di una linea, l'angolo di un rettangolo.
//! Se più bersagli sono vicini vince sempre chi sta più in alto: punti e centri, guide, lati e curve, allineamenti, griglia.
use crate::geom;
use crate::model::PerspGrid;
use crate::persp::Side;
use kurbo::{BezPath, Line, ParamCurve, ParamCurveNearest, PathSeg, Point, Rect, Shape, Vec2};

pub const POINT: &str = "ui.snap_point";
pub const CENTER: &str = "ui.snap_center";
pub const MIDDLE: &str = "ui.snap_middle";
pub const CROSS: &str = "ui.snap_cross";
pub const EDGE: &str = "ui.snap_edge";
pub const GUIDE: &str = "ui.snap_guides";
pub const GRID: &str = "ui.snap_grid";
/// Distanze in pixel.
const NEAR: f64 = 9.;
const SIDE: f64 = 7.;
const ALIGN: f64 = 6.;

/// Dove si atterra, e perché.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Aim {
    pub p: Point,
    pub what: Option<&'static str>,
    /// righe da mostrare: verticale e orizzontale
    pub lines: (Option<f64>, Option<f64>),
    /// nodi del tracciato in corso con cui si è allineati
    pub from: Vec<Point>,
}
/// Tutto ciò che attira. Le liste vuote sono voci spente nel menu della calamita.
#[derive(Default)]
pub struct Field<'a> {
    pub zoom: f64,
    pub points: &'a [(Point, &'static str)],
    pub paths: &'a [(Rect, BezPath)],
    /// bordi e centri dei riquadri: verticali e orizzontali
    pub bounds: (&'a [f64], &'a [f64]),
    pub guides: (Vec<f64>, Vec<f64>),
    /// nodi del tracciato che si sta disegnando: valgono come punti e come allineamenti
    pub own: Vec<Point>,
    /// l'ultimo nodo messo: ci si allinea, ma non ci si torna sopra
    pub last: Option<Point>,
    pub own_path: BezPath,
    pub align: bool,
    /// la voce «Punti e centri» vale anche per i nodi in corso
    pub own_points: bool,
    pub grid: Option<f64>,
    /// la griglia attira solo sugli incroci
    pub crossings: bool,
    /// Allineamenti della penna, indipendenti dallo scatto al passo della griglia.
    pub pen_grid: Option<&'a PerspGrid>,
    pub persp: Option<(&'a PerspGrid, f64)>,
}
type Hit = Option<(f64, f64, Option<Point>)>;
impl Field<'_> {
    /// Tratti vicini, del disegno e del tracciato in corso.
    fn segs(&self, q: Point, tol: f64) -> Vec<PathSeg> {
        let has = |s: &PathSeg| s.bounding_box().inflate(tol, tol).contains(q);
        let mut o: Vec<PathSeg> = self.paths.iter().filter(|p| p.0.inflate(tol, tol).contains(q)).flat_map(|p| p.1.segments().filter(has)).take(60).collect();
        o.extend(self.own_path.segments().filter(has));
        o
    }
    fn near(v: f64, list: &[f64], tol: f64) -> Option<f64> { list.iter().copied().filter(|t| (t - v).abs() < tol).min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())) }
    /// Allineamento più vicino su un asse: distanza, valore e nodo da cui viene.
    fn level(&self, v: f64, y: bool, tol: f64) -> Hit {
        let list = if y { self.bounds.1 } else { self.bounds.0 };
        let mut b: Hit = Self::near(v, list, tol).map(|t| ((t - v).abs(), t, None));
        if self.align && self.pen_grid.is_none() {
            for p in self.own.iter().chain(&self.last) {
                let t = if y { p.y } else { p.x };
                // a pari distanza si mostra il nodo: dice da dove viene l'allineamento
                if (t - v).abs() < tol && b.is_none_or(|b| (t - v).abs() <= b.0) { b = Some(((t - v).abs(), t, Some(*p))) }
            }
        }
        b
    }
    fn rung(&self, v: f64) -> Option<f64> { let g = self.grid?; let t = (v / g).round() * g; ((t - v).abs() < (ALIGN / self.zoom).min(g * 0.3)).then_some(t) }
    /// Punto d'incontro più vicino a `q` fra i tratti e una retta verticale o orizzontale.
    fn meet(s: &[PathSeg], q: Point, x: Option<f64>, y: Option<f64>, tol: f64) -> Option<Point> {
        let l = match (x, y) { (Some(x), _) => Line::new((x, q.y - 2. * tol), (x, q.y + 2. * tol)), (_, Some(y)) => Line::new((q.x - 2. * tol, y), (q.x + 2. * tol, y)), _ => return None };
        let p = s.iter().flat_map(|s| s.intersect_line(l)).map(|h| l.eval(h.line_t)).filter(|p| (*p - q).hypot() < tol).min_by(|a, b| (*a - q).hypot().total_cmp(&(*b - q).hypot()))?;
        Some(Point::new(x.unwrap_or(p.x), y.unwrap_or(p.y)))
    }
    /// `None`: niente attira.
    pub fn snap(&self, q: Point) -> Option<Aim> {
        let z = self.zoom;
        let aim = |p, what| Some(Aim { p, what: Some(what), ..Default::default() });
        // 1. punti e centri
        let own = self.own.iter().filter(|_| self.own_points).map(|p| (*p, POINT));
        let mid = self.own_path.segments().filter(|_| self.own_points).filter_map(|s| if let PathSeg::Line(l) = s { Some((l.eval(0.5), MIDDLE)) } else { None });
        let pts = self.points.iter().copied().chain(own).chain(mid).map(|t| ((t.0 - q).hypot(), t)).filter(|t| t.0 < NEAR / z).min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, (p, k))) = pts { return aim(p, k) }
        let s = self.segs(q, NEAR / z);
        // 2. guide: l'incrocio fra due, poi una guida con ciò che la attraversa
        let g = (Self::near(q.x, &self.guides.0, SIDE / z), Self::near(q.y, &self.guides.1, SIDE / z));
        match g {
            (Some(x), Some(y)) => return Some(Aim { p: Point::new(x, y), what: Some(CROSS), lines: g, from: vec![] }),
            (None, None) => {}
            (x, y) => {
                if let Some(p) = Self::meet(&s, q, x, y, NEAR / z) { return Some(Aim { p, what: Some(CROSS), lines: g, from: vec![] }) }
                let other = self.level(if x.is_some() { q.y } else { q.x }, x.is_some(), ALIGN / z);
                let free = other.map(|h| h.1).or(self.rung(if x.is_some() { q.y } else { q.x }));
                let p = Point::new(x.or(free).unwrap_or(q.x), y.or(free).unwrap_or(q.y));
                let t = other.map(|h| h.1);
                return Some(Aim { p, what: Some(GUIDE), lines: (x.or(t), y.or(t)), from: other.and_then(|h| h.2).into_iter().collect() });
            }
        }
        // 3. lati e curve: l'incrocio fra due tracciati, poi il punto più vicino, meglio se anche allineato
        let mut best: Option<(f64, Point)> = None;
        for i in 0..s.len() { for j in 0..i {
            let (a, b) = (geom::cubic(s[i]), geom::cubic(s[j]));
            for (t, u) in geom::cross(&a, &b, 1e-3 / z) {
                // due tratti dello stesso tracciato si toccano nel nodo: quello è un punto, non un incrocio
                let end = |t: f64| !(1e-4..=0.9999).contains(&t);
                if end(t) && end(u) { continue }
                let p = a.eval(t);
                let d = (p - q).hypot();
                if d < best.map_or(NEAR / z, |b| b.0) { best = Some((d, p)) }
            }
        } }
        if let Some((_, p)) = best { return aim(p, CROSS) }
        let e = s.iter().map(|s| { let n = s.nearest(q, 1e-6); (n.distance_sq.sqrt(), s.eval(n.t)) }).filter(|e| e.0 < SIDE / z).min_by(|a, b| a.0.total_cmp(&b.0));
        let (lx, ly) = (self.level(q.x, false, ALIGN / z), self.level(q.y, true, ALIGN / z));
        if let Some((_, p)) = e {
            let c = [(lx, false), (ly, true)].into_iter().filter_map(|(h, y)| { let h = h?; let p = Self::meet(&s, q, (!y).then_some(h.1), y.then_some(h.1), SIDE / z)?; Some(((p - q).hypot(), p, h, y)) }).min_by(|a, b| a.0.total_cmp(&b.0));
            return Some(match c {
                Some((_, p, h, y)) => Aim { p, what: Some(EDGE), lines: if y { (None, Some(h.1)) } else { (Some(h.1), None) }, from: h.2.into_iter().collect() },
                None => Aim { p, what: Some(EDGE), ..Default::default() },
            });
        }
        if let Some(hit) = self.projected(q, None) { return Some(hit) }
        // 4. allineamenti; l'asse libero può seguire la griglia
        if lx.is_some() || ly.is_some() {
            let p = Point::new(lx.map(|h| h.1).or(self.rung(q.x)).unwrap_or(q.x), ly.map(|h| h.1).or(self.rung(q.y)).unwrap_or(q.y));
            return Some(Aim { p, what: None, lines: (lx.map(|h| h.1), ly.map(|h| h.1)), from: [lx, ly].into_iter().flatten().filter_map(|h| h.2).collect() });
        }
        // 5. griglia
        if let Some(p) = self.wall(q) { return aim(p, GRID) }
        match (self.rung(q.x), self.rung(q.y)) {
            (Some(x), Some(y)) => aim(Point::new(x, y), GRID),
            (x, y) if !self.crossings && (x.is_some() || y.is_some()) => aim(Point::new(x.unwrap_or(q.x), y.unwrap_or(q.y)), GRID),
            _ => None,
        }
    }
    /// Sul pavimento entrambe le direzioni convergono, sulle pareti una resta verticale.
    fn projected(&self, q: Point, ray: Option<Vec2>) -> Option<Aim> {
        let g = self.pen_grid?;
        if !self.align { return None }
        let (side, _) = Self::surface(g, q)?;
        let vp = if (side == Side::Left) != g.inside { g.left } else { g.right };
        let axes = if side == Side::Floor { [Some(g.left), Some(g.right)] } else { [Some(vp), None] };
        let tol = ALIGN / self.zoom;
        let mut hits = [None, None];
        // Anche gli spigoli delle figure già disegnate danno la quota della nuova parete.
        // Escludiamo centri e punti medi, che creerebbero allineamenti aggiuntivi.
        let vertices = self.points.iter().filter(|(_, kind)| *kind == POINT).map(|(p, _)| p);
        for a in vertices.chain(&self.own).chain(&self.last).copied() {
            for (hit, target) in hits.iter_mut().zip(axes) {
                let dir = target.map_or(Vec2::new(0., 1.), |v| v - a);
                if dir.hypot() < 1e-8 { continue }
                let u = dir.normalize();
                let p = if let Some(r) = ray {
                    let k = r.cross(u);
                    if k.abs() < 1e-8 { continue }
                    q + r * ((a - q).cross(u) / k)
                } else { a + u * (q - a).dot(u) };
                let d = (p - q).hypot();
                if d < tol && (Some(a) == self.last || hit.is_none_or(|(best, _, _, _)| d <= best)) {
                    *hit = Some((d, a, u, p));
                }
            }
        }
        if let [Some((_, a, u, _)), Some((_, b, v, _))] = hits {
            let k = u.cross(v);
            if ray.is_none() && a != b && k.abs() > 1e-8 {
                let p = a + u * ((b - a).cross(v) / k);
                if (p - q).hypot() < NEAR / self.zoom {
                    return Some(Aim { p, from: vec![a, b], ..Default::default() })
                }
            }
        }
        let (_, a, _, p) = hits.into_iter().flatten().min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some(Aim { p, from: vec![a], ..Default::default() })
    }
    fn surface(g: &PerspGrid, q: Point) -> Option<(Side, (f64, f64))> {
        let side = if q.x < g.origin.x { Side::Left } else { Side::Right };
        g.find(side, q, 0.).filter(|c| c.1 >= 0.).map(|c| (side, c)).or_else(|| Some((Side::Floor, g.find(Side::Floor, q, 0.)?)))
    }
    /// Griglia prospettica: l'incrocio più vicino, o almeno una riga, sul piano che si vede lì.
    fn wall(&self, q: Point) -> Option<Point> {
        let (g, k) = self.persp?;
        let (s, (x, y)) = Self::surface(g, q)?;
        let (a, b) = ((x / k).round() * k, (y / k).round() * k);
        let d = |p: Point| (p - q).hypot() * self.zoom;
        let p = g.on(s, a, b, 0.);
        if d(p) < NEAR { return Some(p) }
        [g.on(s, a, y, 0.), g.on(s, x, b, 0.)].into_iter().filter(|p| d(*p) < ALIGN).min_by(|a, b| d(*a).total_cmp(&d(*b)))
    }
    /// Come `snap`, ma senza lasciare la semiretta da `a` in direzione `u`: ci si ferma dove incontra qualcosa.
    pub fn along(&self, a: Point, u: Vec2, q: Point) -> Aim {
        let z = self.zoom;
        let u = u.normalize();
        let s0 = (q - a).dot(u).max(0.);
        let base = a + u * s0;
        let mut c: Vec<(u8, f64, Aim)> = vec![];
        let mut add = |rank: u8, tol: f64, s: f64, m: Aim| if s > 1e-6 && (s - s0).abs() < tol / z { c.push((rank, (s - s0).abs(), m)) };
        // dove la semiretta ha quella x o quella y
        let at = |v: f64, y: bool| { let (o, k) = if y { (a.y, u.y) } else { (a.x, u.x) }; (k.abs() > 1e-6).then(|| { let s = (v - o) / k; let p = a + u * s; (s, if y { Point::new(p.x, v) } else { Point::new(v, p.y) }) }) };
        for (p, k) in self.points.iter().copied().chain(self.own.iter().filter(|_| self.own_points).map(|p| (*p, POINT))) {
            if (p - a).cross(u).abs() < 0.5 / z { add(1, NEAR, (p - a).dot(u), Aim { p, what: Some(k), ..Default::default() }) }
        }
        for (v, y) in self.guides.0.iter().map(|v| (*v, false)).chain(self.guides.1.iter().map(|v| (*v, true))) {
            if let Some((s, p)) = at(v, y) { add(2, SIDE, s, Aim { p, what: Some(GUIDE), lines: if y { (None, Some(v)) } else { (Some(v), None) }, from: vec![] }) }
        }
        let l = Line::new(a + u * (s0 - 2. * NEAR / z).max(0.), a + u * (s0 + 2. * NEAR / z));
        for h in self.segs(base, NEAR / z).iter().flat_map(|s| s.intersect_line(l)) { let p = l.eval(h.line_t); add(3, SIDE, (p - a).dot(u), Aim { p, what: Some(EDGE), ..Default::default() }) }
        if let Some(hit) = self.projected(base, Some(u)) {
            add(4, ALIGN, (hit.p - a).dot(u), hit);
        }
        let own = |y: bool| self.own.iter().filter(move |_| self.align && self.pen_grid.is_none()).map(move |p| (if y { p.y } else { p.x }, y, Some(*p)));
        let all = self.bounds.0.iter().map(|v| (*v, false, None)).chain(self.bounds.1.iter().map(|v| (*v, true, None))).chain(own(false)).chain(own(true));
        for (v, y, from) in all {
            if let Some((s, p)) = at(v, y) { add(4, ALIGN, s, Aim { p, what: None, lines: if y { (None, Some(v)) } else { (Some(v), None) }, from: from.into_iter().collect() }) }
        }
        if let Some(g) = self.grid {
            for (v, y) in [(base.x, false), (base.y, true)] { if let Some((s, p)) = at((v / g).round() * g, y) { add(5, ALIGN.min(g * z * 0.3), s, Aim { p, what: Some(GRID), ..Default::default() }) } }
        }
        c.into_iter().min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.from.is_empty().cmp(&b.2.from.is_empty()))).map_or(Aim { p: base, ..Default::default() }, |c| c.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Circle;
    fn p(x: f64, y: f64) -> Point { Point::new(x, y) }
    fn path(s: &str) -> (Rect, BezPath) { let b = BezPath::from_svg(s).unwrap(); (b.bounding_box(), b) }
    fn close(a: Point, b: Point) -> bool { (a - b).hypot() < 1e-3 }
    /// Cinque bersagli nello stesso posto: vince chi viene prima, e spento lui tocca al successivo.
    #[test]
    fn who_wins() {
        let pts = [(p(105., 104.), POINT)];
        let paths = [path("M0 98H300")];
        let (bx, by) = ([101.], [103.]);
        let mut f = Field { zoom: 1., points: &pts, paths: &paths, bounds: (&bx, &by), guides: (vec![97.], vec![]), align: true, grid: Some(20.), crossings: true, ..Default::default() };
        let q = p(100., 100.);
        let see = |f: &Field| { let a = f.snap(q).unwrap(); (a.p, a.what) };
        assert_eq!(see(&f), (p(105., 104.), Some(POINT)));
        f.points = &[];
        // sulla guida, e dove il lato la attraversa
        assert_eq!(see(&f), (p(97., 98.), Some(CROSS)));
        f.guides.1 = vec![104.];
        assert_eq!(see(&f), (p(97., 104.), Some(CROSS)));
        f.guides = Default::default();
        // sul lato, alla x dell'allineamento
        assert_eq!(see(&f), (p(101., 98.), Some(EDGE)));
        f.paths = &[];
        assert_eq!(see(&f), (p(101., 103.), None));
        f.bounds = Default::default();
        assert_eq!(see(&f), (p(100., 100.), Some(GRID)));
        f.grid = None;
        assert!(f.snap(q).is_none());
        // lontano da tutto, e con lo zoom che allontana i bersagli
        let f = Field { zoom: 10., points: &pts, ..Default::default() };
        assert!(f.snap(q).is_none() && f.snap(p(104.5, 104.)).is_some());
    }
    #[test]
    fn curves_crossings_and_grids() {
        let c = Circle::new((100., 100.), 50.).to_path(1e-4);
        let paths = [(c.bounding_box(), c), path("M100 0V300")];
        let f = Field { zoom: 1., paths: &paths, ..Default::default() };
        // in mezzo a una curva; dove due tracciati si incrociano
        let a = f.snap(p(138., 138.)).unwrap();
        assert!(((a.p - p(100., 100.)).hypot() - 50.).abs() < 0.01 && a.what == Some(EDGE));
        let a = f.snap(p(104., 153.)).unwrap();
        assert!(close(a.p, p(100., 150.)) && a.what == Some(CROSS), "{a:?}");
        // la griglia attira sugli incroci, e per gli altri strumenti anche sulle righe
        let mut f = Field { zoom: 1., grid: Some(50.), crossings: true, ..Default::default() };
        assert_eq!(f.snap(p(103., 47.)).unwrap().p, p(100., 50.));
        assert!(f.snap(p(103., 25.)).is_none());
        f.crossings = false;
        assert_eq!(f.snap(p(103., 25.)).unwrap().p, p(100., 25.));
        // griglia prospettica: l'incrocio sulla parete
        for inside in [false, true] {
            let g = PerspGrid { on: true, left: p(-300., 200.), right: p(1100., 200.), origin: p(400., 500.), inside };
            let f = Field { zoom: 1., persp: Some((&g, 50.)), ..Default::default() };
            for (s, x, y) in [(Side::Left, 100., 150.), (Side::Right, 150., 50.)] { let t = g.on(s, x, y, 0.); assert!(close(f.snap(t + Vec2::new(3., -3.)).unwrap().p, t)) }
        }
    }
    #[test]
    fn pen_wall_alignment() {
        for inside in [false, true] {
            let g = PerspGrid { on: true, left: p(-300., 200.), right: p(1100., 200.), origin: p(400., 500.), inside };
            for side in [Side::Left, Side::Right] {
                let a = g.on(side, 50., 100., 0.);
                let b = g.on(side, 200., 100., 0.);
                let mut f = Field { zoom: 1., align: true, last: Some(a), pen_grid: Some(&g), ..Default::default() };
                let normal = Vec2::new(a.y - b.y, b.x - a.x).normalize();
                let hit = f.snap(b + normal * 3.).unwrap();
                assert!(close(hit.p, b));
                assert_eq!(hit.from, [a]);
                assert_eq!(hit.lines, (None, None));
                assert!(f.snap(p(b.x, a.y)).is_none());
                assert!(close(f.snap(p(a.x + 2., a.y - 60.)).unwrap().p, p(a.x, a.y - 60.)));
                f.pen_grid = None;
                assert_eq!(f.snap(p(b.x, a.y)).unwrap().lines.1, Some(a.y));
            }
        }
    }
    #[test]
    fn pen_completes_wall_from_existing_corner() {
        let g = PerspGrid { on: true, left: p(-300., 200.), right: p(1100., 200.), origin: p(400., 500.), inside: false };
        let old = g.on(Side::Left, 50., 40., 0.);
        let top = g.on(Side::Left, 300., 200., 0.);
        let corner = g.on(Side::Left, 300., 40., 0.);
        let points = [(old, POINT), (corner + Vec2::new(1., -40.), POINT)];
        let f = Field { zoom: 1., align: true, points: &points, last: Some(top), pen_grid: Some(&g), ..Default::default() };
        let q = corner + Vec2::new(2., 3.);
        let hit = f.snap(q).unwrap();
        assert!(close(hit.p, corner));
        assert_eq!(hit.from, [old, top]);
        assert!(close(f.along(top, Vec2::new(0., 1.), q).p, corner));
        let mid = [(old, MIDDLE)];
        let f = Field { points: &mid, ..f };
        assert_eq!(f.snap(q).unwrap().from, [top]);
    }
    #[test]
    fn pen_floor_alignment() {
        let g = PerspGrid { on: true, left: p(-300., 200.), right: p(1100., 200.), origin: p(400., 500.), inside: false };
        let a = g.show(-100., 0., 0.);
        let b = g.show(0., -100., 0.);
        let target = g.show(-100., -100., 0.);
        let mut f = Field { zoom: 2., align: true, own: vec![a], last: Some(b), pen_grid: Some(&g), ..Default::default() };
        let hit = f.snap(target + Vec2::new(1., 1.)).unwrap();
        assert_eq!(hit.from.len(), 2);
        assert!(close(hit.p, target));
        assert!(f.snap(target + Vec2::new(0., 10.)).is_none());
        let ray = Vec2::new(0., 1.);
        assert!(close(f.along(target - ray * 100., ray, target + ray).p, target));
        f.align = false;
        assert!(f.snap(target).is_none());
    }
    /// Il tracciato che si sta disegnando: chiudere, allinearsi, proseguire dritti.
    #[test]
    fn the_path_being_drawn() {
        let own = vec![p(0., 0.), p(100., 10.)];
        let b = BezPath::from_svg("M0 0L100 10L120 90").unwrap();
        let f = Field { zoom: 1., own, last: Some(p(120., 90.)), own_path: b, align: true, own_points: true, ..Default::default() };
        assert_eq!(f.snap(p(4., 3.)).map(|a| (a.p, a.what)), Some((p(0., 0.), Some(POINT))));
        // quarto punto: alla x del primo e alla y dell'ultimo
        let a = f.snap(p(3., 87.)).unwrap();
        assert_eq!((a.p, a.lines, a.from), (p(0., 90.), (Some(0.), Some(90.)), vec![p(0., 0.), p(120., 90.)]));
        // lungo una direzione: si resta sulla semiretta e ci si ferma all'altezza di un nodo
        let a = f.along(p(120., 90.), Vec2::new(-1., -1.), p(45., 8.));
        assert!(close(a.p, p(40., 10.)) && a.from == [p(100., 10.)], "{a:?}");
        let a = f.along(p(120., 90.), Vec2::new(1., 0.), p(200., 130.));
        assert!(close(a.p, p(200., 90.)) && a.what.is_none() && a.lines == (None, None));
        // mai all'indietro
        assert!(close(f.along(p(120., 90.), Vec2::new(1., 0.), p(50., 90.)).p, p(120., 90.)));
        // un lato che la attraversa ferma la semiretta, una guida ancora di più
        let paths = [path("M300 0V200")];
        let mut g = Field { zoom: 1., paths: &paths, ..Default::default() };
        assert!(close(g.along(p(120., 90.), Vec2::new(1., 0.), p(296., 97.)).p, p(300., 90.)));
        g.guides.0 = vec![294.];
        assert!(close(g.along(p(120., 90.), Vec2::new(1., 0.), p(296., 97.)).p, p(294., 90.)));
    }
}
