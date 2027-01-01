//! Icone originali disegnate come tracciati su griglia 24x24.
use egui::{Color32, Painter, Pos2, Rect, Stroke};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select, Node, Pen, Pencil, Brush, Line, Rect, Ellipse, Star, Spiral, Text, Gradient, Bucket, Width, Crop, Build, Knife,
    Eraser, Blend, Decorate, Weave, Persp, Picker, SameColor, Measure, Board, Hand, Zoom, Tidy,
}
pub struct Info {
    pub t: Tool,
    pub name: &'static str,
    pub key: &'static str,
    pub hint: &'static str,
    d: &'static str,
}
const fn i(t: Tool, name: &'static str, key: &'static str, hint: &'static str, d: &'static str) -> Info {
    Info { t, name, key, hint, d }
}
use Tool::*;
pub static TOOLS: &[Info] = &[
    i(Select, "tool.select", "V", "tool.select.hint", "M6 3L6 19L10 15L13 21L15.500 20L12.500 14L18 14Z"),
    i(Node, "tool.node", "A", "tool.node.hint", "M5 5L5 15L8 12.500L10 17L11.500 16.300L9.500 12L13 12ZM15 15H21V21H15Z"),
    i(Pen, "tool.pen", "P", "tool.pen.hint", "M12 3L17 13L14 18H10L7 13ZM12 3V12M9 21H15"),
    i(Pencil, "tool.pencil", "N", "tool.pencil.hint", "M4 20L5 15L16 4L20 8L9 19ZM14 6L18 10"),
    i(Brush, "tool.brush", "B", "tool.brush.hint", "M20 3C14 6 10 11 9 14L11 16C14 14 18 9 20 3ZM8 15C5 15 6 19 3 20C7 22 11 20 10 17"),
    i(Line, "tool.line", "L", "tool.line.hint", "M4 20L20 4"),
    i(Rect, "tool.rect", "M", "tool.rect.hint", "M4 6H20V18H4Z"),
    i(Ellipse, "tool.ellipse", "E", "tool.ellipse.hint", "M4 12C4 7.500 7.500 5 12 5C16.500 5 20 7.500 20 12C20 16.500 16.500 19 12 19C7.500 19 4 16.500 4 12Z"),
    i(Star, "tool.star", "S", "tool.star.hint", "M12 3L14.500 9.200L21 9.700L16 14L17.600 20.500L12 17L6.400 20.500L8 14L3 9.700L9.500 9.200Z"),
    i(Spiral, "tool.spiral", "", "tool.spiral.hint", "M12 12C12 10 15 10 15 13C15 16 9 17 8 12C7 7 14 4 18 8C22 13 18 21 10 20"),
    i(Text, "tool.text", "T", "tool.text.hint", "M5 5H19V8M5 5V8M12 5V19M9 19H15"),
    i(Gradient, "tool.gradient", "G", "tool.gradient.hint", "M4 6H20V18H4ZM8 6V18M11 6V18M13.500 6V18M15.500 6V18M17 6V18M18.500 6V18"),
    i(Bucket, "tool.bucket", "F", "tool.bucket.hint", "M4 12L11 5L18.500 12.500L11.500 19.500C10.500 20.500 9.500 20.500 8.500 19.500L4 15C3 14 3 13 4 12ZM4 12.500H18M8.500 7.500L6 3M20 15C21.500 17 22 18 22 19C22 21.500 18.500 21.500 18.500 19C18.500 18 19 17 20 15Z"),
    i(Width, "tool.width", "W", "tool.width.hint", "M3 12C8 4 12 4 21 12C12 20 8 20 3 12ZM10 6V18"),
    i(Crop, "tool.crop", "C", "tool.crop.hint", "M7 2V17H22M2 7H17V22"),
    i(Build, "tool.build", "J", "tool.build.hint", "M4 9C4 6 6 4 9 4C12 4 14 6 14 9C14 12 12 14 9 14C6 14 4 12 4 9ZM10 15C10 12 12 10 15 10C18 10 20 12 20 15C20 18 18 20 15 20C12 20 10 18 10 15Z"),
    i(Knife, "tool.knife", "K", "tool.knife.hint", "M4 20L9 15M8 13C12 6 16 3 21 3C20 9 16 14 11 16Z"),
    i(Eraser, "tool.eraser", "", "tool.eraser.hint", "M4 15L13 5L20 11L12 20H8ZM9 10L16 16"),
    i(Blend, "tool.blend", "O", "tool.blend.hint", "M3 4H9V10H3ZM8 8H14V14H8ZM14 17C14 15 15.500 14 17.500 14C19.500 14 21 15.500 21 17.500C21 19.500 19.500 21 17.500 21C15.500 21 14 19.500 14 17Z"),
    i(Decorate, "tool.decorate", "", "tool.decorate.hint", "M12 6L20 20H4ZM12 1.500V6M10 4H14M9.500 16A1 1 0 1 0 9.500 15.900M13.500 17.500A1 1 0 1 0 13.500 17.400M12 12.500A0.800 0.800 0 1 0 12 12.400"),
    i(Weave, "tool.weave", "X", "tool.weave.hint", "M3 8H9M13 8H21M3 16H21M8 3V13M8 19V21M16 11V21M16 3V5"),
    i(Persp, "tool.persp", "", "tool.persp.hint", "M12 4V20M12 4L3 9V15L12 20M12 4L21 9V15L12 20M3 12H21"),
    i(Picker, "tool.picker", "I", "tool.picker.hint", "M4 20L5 16L13 8L16 11L8 19ZM12 7L17 12M14 9L18 4L20 6L15 10"),
    i(SameColor, "tool.same_color", "Y", "tool.same_color.hint", "M12 5C9.500 8.500 8 10.500 8 13C8 15.500 9.800 17 12 17C14.200 17 16 15.500 16 13C16 10.500 14.500 8.500 12 5ZM3 7V3H7M17 3H21V7M21 17V21H17M7 21H3V17"),
    i(Measure, "tool.measure", "U", "tool.measure.hint", "M3 16L16 3L21 8L8 21ZM7 12L9 14M10 9L12 11M13 6L15 8"),
    i(Board, "tool.board", "", "tool.board.hint", "M6 3V21M18 3V21M3 6H21M3 18H21"),
    i(Hand, "tool.hand", "H", "tool.hand.hint", "M7 12V7C7 5.500 9 5.500 9 7V11V5C9 3.500 11.300 3.500 11.300 5V11V4.500C11.300 3 13.600 3 13.600 4.500V11V6C13.600 4.700 15.800 4.700 15.800 6V14L17.500 12C18.600 11 20 12 19 13.500L15.500 19C14.500 20.500 13 21 11.500 21C8.500 21 7 19 7 16Z"),
    i(Zoom, "tool.zoom", "Z", "tool.zoom.hint", "M4 10.500C4 7 7 4 10.500 4C14 4 17 7 17 10.500C17 14 14 17 10.500 17C7 17 4 14 4 10.500ZM15.500 15.500L21 21M7.500 10.500H13.500M10.500 7.500V13.500"),
    i(Tidy, "tool.tidy", "R", "tool.tidy.hint", "M4 20L13 11M15 3V7M13 5H17M20 8V12M18 10H22M8 4V6M7 5H9M18 16V18M17 17H19M11.500 9.500L14.500 12.500"),
];
pub fn icon(i: &Info) -> &'static str {
    i.d
}
pub fn info(t: Tool) -> &'static Info {
    &TOOLS[t as usize]
}
pub const ALIGN: [&str; 6] = [
    "M4 3V21M7 6H19V10H7ZM7 14H14V18H7Z", "M12 3V21M6 6H18V10H6ZM8 14H16V18H8Z", "M20 3V21M5 6H17V10H5ZM10 14H17V18H10Z",
    "M3 4H21M6 7H10V19H6ZM14 7H18V14H14Z", "M3 12H21M6 6H10V18H6ZM14 8H18V16H14Z", "M3 20H21M6 5H10V17H6ZM14 10H18V17H14Z",
];
pub const EYE: &str = "M2 12C6 5.500 18 5.500 22 12C18 18.500 6 18.500 2 12ZM9 12C9 8 15 8 15 12C15 16 9 16 9 12Z";
pub const LOCK: &str = "M5 11H19V20H5ZM8 11V8C8 3 16 3 16 8V11";
pub const TRASH: &str = "M5 7H19M9 7V4H15V7M7 7L8 20H16L17 7M10.500 10V17M13.500 10V17";
/// Lettera con una croce: toglie gli stili, non il testo.
pub const PLAIN: &str = "M4 8V5H17V8M10.500 5V19M8 19H13M16 14L21 19M21 14L16 19";
pub const RESET: &str = "M5 4V9.500H10.500M5 9.500C8 4.500 15 4 18 8C21.500 13 17 19.500 11 19.500C9 19.500 7.500 19 6 18";
pub const LAYERS: &str = "M12 3L22 8.500L12 14L2 8.500ZM2 12.500L12 18L22 12.500M2 16.500L12 22L22 16.500";
pub const SLIDERS: &str = "M4 7H13M17 7H20M13 5H17V9H13ZM4 17H7M11 17H20M7 15H11V19H7Z";
/// Mezzo cerchio tratteggiato: riempimento e contorno.
pub const LOOK: &str = "M12 3C17 3 21 7 21 12C21 17 17 21 12 21C7 21 3 17 3 12C3 7 7 3 12 3ZM12 3V21M12 7.500H19.500M12 12H21M12 16.500H19.500";
pub const SPARKLE: &str = "M10 4L12 10L18 12L12 14L10 20L8 14L2 12L8 10ZM19 3V8M16.500 5.500H21.500";
pub const LINK: &str = "M10 8H6C2 8 2 16 6 16H10M14 8H18C22 8 22 16 18 16H14M8 12H16";
pub const WATCH: &str = "M12 6C16.500 6 20 9.500 20 14C20 18.500 16.500 22 12 22C7.500 22 4 18.500 4 14C4 9.500 7.500 6 12 6ZM9.500 2H14.500M12 2V6M12 14V9.500M18.500 5.500L20.500 7.500";
pub const CARD: &str = "M5 7L9 3H19V21H5ZM9.500 6.500V10.500M12.500 6.500V10.500M15.500 6.500V10.500";
pub const PAGE_PLUS: &str = "M5 3H14L19 8V21H5ZM14 3V8H19M12 11V18M8.500 14.500H15.500";
pub const DIAGRAM: &str = "M3 9H9V15H3ZM15 3H21V9H15ZM15 15H21V21H15ZM9 12H12M15 6H12V18H15";
pub const CORNER_OUT: &str = "M12 3V21M12 3L3 8V16L12 21M12 3L21 8V16L12 21";
pub const CORNER_IN: &str = "M12 8V16M12 8L3 3V21L12 16M12 8L21 3V21L12 16";
pub const MAGNET: &str = "M5 4V12C5 21.500 19 21.500 19 12V4H14.500V12C14.500 15.500 9.500 15.500 9.500 12V4ZM5 8H9.500M14.500 8H19";
pub const MARQUEE: &str = "M4 8V4H8M11 4H13M16 4H20V8M20 11V13M20 16V20H16M13 20H11M8 20H4V16M4 13V11";
pub const LASSO: &str = "M12 4C6 4 3 6.500 3 9.500C3 12.500 7 15 12 15C17 15 21 12.500 21 9.500C21 6.500 18 4 12 4ZM7 14C4.500 15 5 18 7 17.500C9 17 8 14.500 7 14M7 17.500C7 19.500 6 20.500 4.500 21";
pub const DICE: &str = "M4 4H20V20H4ZM8 8H9V9H8ZM15 8H16V9H15ZM11.500 11.500H12.500V12.500H11.500ZM8 15H9V16H8ZM15 15H16V16H15Z";
pub const COPY: &str = "M9 9H20V20H9ZM15 9V4H4V15H9";
pub const CLOSE: &str = "M6 6L18 18M18 6L6 18";
pub const SWAP: &str = "M4 8H19M15 4L19 8L15 12M20 16H5M9 12L5 16L9 20";
pub const PLUS: &str = "M12 5V19M5 12H19";
pub const FOLDER: &str = "M3 6H10L12 8H21V19H3Z";
pub const UP: &str = "M6 14L12 8L18 14";
pub const DOWN: &str = "M6 10L12 16L18 10";
pub const LEFT: &str = "M14 6L8 12L14 18";
pub const PLAY: &str = "M8 5L19 12L8 19Z";
pub const PAUSE: &str = "M8 5H10V19H8ZM14 5H16V19H14Z";
pub const RIGHT: &str = "M10 6L16 12L10 18";

pub fn draw(p: &Painter, r: Rect, d: &str, c: Color32) {
    let b = kurbo::BezPath::from_svg(d).unwrap_or_default();
    let s = r.width().min(r.height()) / 24.;
    for (l, closed) in crate::geom::flatten(&b, 0.1) {
        let pts: Vec<Pos2> = l.iter().map(|q| r.min + egui::vec2(q.x as f32, q.y as f32) * s).collect();
        let st = Stroke::new((1.5 * s).max(1.1), c);
        if closed { p.add(egui::Shape::closed_line(pts, st)) } else { p.add(egui::Shape::line(pts, st)) };
    }
}
pub fn button(ui: &mut egui::Ui, d: &str, size: f32, on: bool, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    if on || resp.hovered() {
        ui.painter().rect_filled(r, 4., if on { Color32::from_rgb(28, 88, 168) } else { Color32::from_gray(78) });
    }
    let c = if !ui.is_enabled() { Color32::from_gray(100) } else if on || resp.hovered() { Color32::WHITE } else { Color32::from_gray(205) };
    draw(ui.painter(), r.shrink(size * 0.16), d, c);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
    resp.on_hover_text(tip)
}
