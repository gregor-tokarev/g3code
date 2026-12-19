use super::*;
use anyhow::{Result, ensure};
use resvg::{tiny_skia, usvg};
use std::{fmt::Write as _, sync::Arc};

#[derive(Copy, Clone, Default, PartialEq)]
pub(super) enum Tool {
    #[default]
    Draw,
    Arrow,
    Text,
    Erase,
}

pub(super) const COLORS: [u32; 6] = [0x346bf1, 0xef4444, 0xf59e0b, 0x22c55e, 0xffffff, 0x000000];

#[derive(Clone)]
pub(super) struct Mark {
    tool: Tool,
    points: Vec<Point<f32>>,
    text: String,
    width: f32,
    color: u32,
}

impl Mark {
    fn path(&self) -> Vec<Point<f32>> {
        let start = self.points[0];
        if self.points.len() == 1 {
            return vec![start, point(start.x + 0.01, start.y)];
        }
        if self.tool != Tool::Arrow {
            return self.points.clone();
        }
        let end = self.points[1];
        let dx = end.x - start.x;
        let dy = end.y - start.y;
        let angle = dy.atan2(dx);
        let length = (self.width * 4.5).min(dx.hypot(dy) * 0.65);
        let wing = |a: f32| point(end.x - length * a.cos(), end.y - length * a.sin());
        let spread = std::f32::consts::PI / 7.;
        vec![start, end, wing(angle - spread), end, wing(angle + spread)]
    }
    fn hit(&self, p: Point<f32>) -> bool {
        if self.tool == Tool::Text {
            let origin = self.points[0];
            return (origin.x..=origin.x + self.text.chars().count() as f32 * self.width * 0.62)
                .contains(&p.x)
                && (origin.y..=origin.y + self.width).contains(&p.y);
        }
        self.path().windows(2).any(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy).max(0.001))
                .clamp(0., 1.);
            (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy) < self.width * 2.
        })
    }

    fn svg(&self, out: &mut String) {
        let color = self.color;
        let width = self.width;
        let pos = self.points[0];
        if self.tool == Tool::Text {
            let escaped = self
                .text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            let (outline, opacity) = if [COLORS[0], 0].contains(&color) {
                ("white", 0.85)
            } else {
                ("black", 0.6)
            };
            let _ = write!(
                out,
                r##"<text x="{}" y="{}" fill="#{color:06x}" stroke="{outline}" stroke-opacity="{opacity}" stroke-width="{}" paint-order="stroke" font-family="Inter" font-size="{width}" font-weight="600">{escaped}</text>"##,
                pos.x,
                pos.y + width * 0.8,
                width / 7.
            );
        } else {
            let _ = write!(
                out,
                r##"<polyline fill="none" stroke="#{color:06x}" stroke-linecap="round" stroke-linejoin="round" stroke-width="{width}" points=""##
            );
            for p in self.path() {
                let _ = write!(out, "{},{} ", p.x, p.y);
            }
            out.push_str("\"/>");
        }
    }
}

// Geometry lives in source pixels so a resize between two strokes never shifts a mark.
#[derive(Default)]
pub(super) struct Ink {
    pub tool: Tool,
    pub swatch: usize,
    pub typing: Option<(Point<f32>, Entity<InputState>)>,
    pub marks: Vec<Arc<Mark>>,
    pub saving: bool,
    dragging: bool,
    erase_recorded: bool,
    history: Vec<Vec<Arc<Mark>>>,
}

impl Ink {
    pub fn set_color(&mut self, index: usize) {
        self.swatch = index;
        if self.tool == Tool::Erase {
            self.tool = Tool::Draw;
        }
    }
    pub fn undo(&mut self) {
        if self.typing.take().is_none()
            && let Some(marks) = self.history.pop()
        {
            self.marks = marks;
        }
        self.dragging = false;
        self.erase_recorded = false;
    }
    pub fn can_undo(&self) -> bool {
        self.typing.is_some() || !self.history.is_empty()
    }
    fn remember(&mut self) {
        if self.history.len() >= 100 {
            self.history.remove(0);
        }
        self.history.push(self.marks.clone());
    }
    fn label(&self, scale: f32, size: Point<f32>, cx: &App) -> Option<Mark> {
        let (p, input) = self.typing.as_ref()?;
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return None;
        }
        let chars = text.chars().count() as f32 * 0.62;
        let width = (20. / scale).min(size.x / chars).min(size.y);
        let at = point(
            p.x.min(size.x - width * chars).max(0.),
            p.y.min(size.y - width).max(0.),
        );
        Some(Mark {
            tool: Tool::Text,
            points: vec![at],
            text,
            width,
            color: COLORS[self.swatch],
        })
    }
    pub fn finish(&mut self, scale: f32, size: Point<f32>, cx: &App) {
        self.dragging = false;
        self.erase_recorded = false;
        if let Some(text) = self.label(scale, size, cx) {
            self.remember();
            self.marks.push(Arc::new(text));
        }
        self.typing = None;
    }
    pub fn start(
        &mut self,
        p: Point<f32>,
        scale: f32,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        if self.saving {
            return;
        }
        if self.tool == Tool::Text {
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |s, cx| s.focus(window, cx));
            cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify())
                .detach();
            self.typing = Some((p, input));
            return;
        }
        self.dragging = true;
        self.erase_recorded = false;
        if self.tool == Tool::Erase {
            self.drag(p);
        } else {
            self.remember();
            self.marks.push(Arc::new(Mark {
                tool: self.tool,
                points: vec![p],
                text: String::new(),
                width: 4. / scale,
                color: COLORS[self.swatch],
            }));
        }
    }
    pub fn drag(&mut self, p: Point<f32>) -> bool {
        if !self.dragging {
            return false;
        }
        if self.tool == Tool::Erase {
            if let Some(i) = self.marks.iter().rposition(|m| m.hit(p)) {
                if !self.erase_recorded {
                    self.remember();
                    self.erase_recorded = true;
                }
                self.marks.remove(i);
                return true;
            }
            return false;
        } else if let Some(last) = self.marks.last_mut() {
            let mark = Arc::make_mut(last);
            if mark.tool == Tool::Arrow {
                mark.points.truncate(1);
            }
            if mark.points.last() != Some(&p) {
                mark.points.push(p);
            }
        }
        true
    }
    pub fn stop(&mut self) {
        self.dragging = false;
        self.erase_recorded = false;
    }
    pub fn paint(&self, scale: f32, size: Point<f32>, cx: &App) -> Div {
        let mut layer = div().absolute().inset_0().overflow_hidden();
        let pending = self.label(scale, size, cx);
        for m in self.marks.iter().map(Arc::as_ref).chain(pending.iter()) {
            if m.tool == Tool::Text {
                let p = m.points[0];
                let color = if [COLORS[0], 0].contains(&m.color) {
                    0xffffff
                } else {
                    0
                };
                // Match the outline radius and text baseline of the exported SVG.
                let r = m.width * scale / 14.;
                let diagonal = r * std::f32::consts::FRAC_1_SQRT_2;
                for (x, y) in [
                    (-r, 0.),
                    (r, 0.),
                    (0., -r),
                    (0., r),
                    (-diagonal, -diagonal),
                    (diagonal, -diagonal),
                    (diagonal, diagonal),
                    (-diagonal, diagonal),
                    (0., 0.),
                ] {
                    layer = layer.child(
                        div()
                            .absolute()
                            .left(px(p.x * scale + x))
                            .top(px((p.y - 0.085 * m.width) * scale + y))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(m.width * scale))
                            .line_height(px(m.width * scale))
                            .whitespace_nowrap()
                            .text_color(if x == 0. && y == 0. {
                                rgb(m.color)
                            } else {
                                rgb(color).opacity(if color == 0 { 0.6 } else { 0.85 })
                            })
                            .child(m.text.clone()),
                    );
                }
            } else {
                let points = m.path();
                let width = m.width * scale;
                let color = rgb(m.color);
                layer = layer.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let mut stroke = PathBuilder::stroke(px(width)).with_style(
                                PathStyle::Stroke(StrokeOptions {
                                    line_width: width,
                                    line_cap: LineCap::Round,
                                    line_join: LineJoin::Round,
                                    ..Default::default()
                                }),
                            );
                            for (i, p) in points.iter().enumerate() {
                                let pos = bounds.origin + point(px(p.x * scale), px(p.y * scale));
                                if i == 0 {
                                    stroke.move_to(pos);
                                } else {
                                    stroke.line_to(pos);
                                }
                            }
                            if let Ok(path) = stroke.build() {
                                window.paint_path(path, color);
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                );
            }
        }
        layer
    }
}

// Composite in the background at the original resolution. Keep the original file intact.
pub(super) fn flatten(
    path: &Path,
    size: (u32, u32),
    marks: Vec<Arc<Mark>>,
    root: &Path,
) -> Result<PathBuf> {
    let (w, h) = size;
    ensure!(
        u64::from(w) * u64::from(h) <= 32_000_000,
        "This image is too large to annotate"
    );
    let mut reader = image::ImageReader::open(path)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(w);
    limits.max_image_height = Some(h);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut pixels = reader.decode()?.into_rgba8();
    ensure!(
        pixels.dimensions() == size,
        "The image changed during editing"
    );
    let mut svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}">"#);
    for mark in marks {
        mark.svg(&mut svg);
    }
    svg.push_str("</svg>");
    let mut opts = usvg::Options::default();
    opts.fontdb_mut()
        .load_font_data(include_bytes!("../../../../assets/Inter-600.ttf").to_vec());
    // The bundled static face advertises a different family on each platform.
    opts.font_resolver.select_font = Box::new(|_, db| db.faces().next().map(|face| face.id));
    let tree = usvg::Tree::from_str(&svg, &opts)?;
    let mut layer = tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| anyhow::anyhow!("Cannot allocate annotation layer"))?;
    resvg::render(&tree, tiny_skia::Transform::default(), &mut layer.as_mut());
    let overlay = image::RgbaImage::from_raw(w, h, layer.take_demultiplied()).unwrap();
    image::imageops::overlay(&mut pixels, &overlay, 0, 0);
    drop(overlay);
    let mut out = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut out, image::ImageFormat::Png)?;
    composer::save_image(root, &Image::from_bytes(ImageFormat::Png, out.into_inner()))
}
