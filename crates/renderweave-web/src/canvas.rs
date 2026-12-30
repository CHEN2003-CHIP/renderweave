//! Minimal Canvas 2D surface backed by `tiny-skia` and displayed as a Blitz custom widget.
//!
//! The bitmap is owned once. Blitz asks the widget for a retained draw scene, which refers
//! to an immutable snapshot of that bitmap; Vello CPU samples it into the page display list.

use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyrender::{PaintScene, RenderContext, Scene};
use blitz_dom::Widget;
use blitz_dom::node::ComputedStyles;
use kurbo::Affine;
use peniko::{Blob, ImageAlphaType, ImageBrush, ImageData, ImageFormat};
use tiny_skia::{
    BlendMode, FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap,
    PremultipliedColorU8, Rect, Stroke, Transform,
};

#[derive(Clone, Debug)]
struct DrawState {
    fill: [u8; 4],
    stroke: [u8; 4],
    line_width: f32,
    global_alpha: f32,
    blend: BlendMode,
    transform: Transform,
    clip: Option<Mask>,
    line_cap: LineCap,
    line_join: LineJoin,
    miter_limit: f32,
}

impl Default for DrawState {
    fn default() -> Self {
        Self {
            fill: [0, 0, 0, 255],
            stroke: [0, 0, 0, 255],
            line_width: 1.0,
            global_alpha: 1.0,
            blend: BlendMode::SourceOver,
            transform: Transform::identity(),
            clip: None,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: 10.0,
        }
    }
}

#[derive(Clone, Debug)]
enum PathCommand {
    MoveTo(f32, f32),
    LineTo(f32, f32),
    QuadTo(f32, f32, f32, f32),
    CubicTo(f32, f32, f32, f32, f32, f32),
    Rect(f32, f32, f32, f32),
    Close,
}

struct CanvasInner {
    width: u32,
    height: u32,
    pixmap: Pixmap,
    state: DrawState,
    saved: Vec<DrawState>,
    path: Vec<PathCommand>,
    fill_style: String,
    stroke_style: String,
    composite: String,
    font: String,
    text_align: String,
    text_baseline: String,
    image_smoothing: bool,
    revision: u64,
    snapshot: Option<(u64, Arc<PixelBuffer>)>,
}

struct PixelBuffer(Vec<u8>);

impl AsRef<[u8]> for PixelBuffer {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

pub(crate) struct CanvasSurface {
    inner: Mutex<CanvasInner>,
}

impl CanvasSurface {
    pub(crate) fn new(width: u32, height: u32) -> Option<Self> {
        let (width, height) = clamp_dimensions(width, height)?;
        Some(Self {
            inner: Mutex::new(CanvasInner::new(width, height)?),
        })
    }

    fn lock(&self) -> MutexGuard<'_, CanvasInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn resize(&self, width: u32, height: u32) -> bool {
        let Some((width, height)) = clamp_dimensions(width, height) else {
            return false;
        };
        let Some(pixmap) = Pixmap::new(width, height) else {
            return false;
        };
        let mut inner = self.lock();
        inner.width = width;
        inner.height = height;
        inner.pixmap = pixmap;
        inner.state = DrawState::default();
        inner.saved.clear();
        inner.path.clear();
        "#000000".clone_into(&mut inner.fill_style);
        "#000000".clone_into(&mut inner.stroke_style);
        "source-over".clone_into(&mut inner.composite);
        inner.touch();
        true
    }

    pub(crate) fn set_fill_style(&self, value: &str) -> bool {
        let Some(color) = parse_color(value) else {
            return false;
        };
        let mut inner = self.lock();
        inner.state.fill = color;
        value.clone_into(&mut inner.fill_style);
        true
    }

    pub(crate) fn fill_style(&self) -> String {
        self.lock().fill_style.clone()
    }

    pub(crate) fn set_stroke_style(&self, value: &str) -> bool {
        let Some(color) = parse_color(value) else {
            return false;
        };
        let mut inner = self.lock();
        inner.state.stroke = color;
        value.clone_into(&mut inner.stroke_style);
        true
    }

    pub(crate) fn stroke_style(&self) -> String {
        self.lock().stroke_style.clone()
    }

    pub(crate) fn set_line_width(&self, value: f32) -> bool {
        if !value.is_finite() || value <= 0.0 {
            return false;
        }
        self.lock().state.line_width = value;
        true
    }

    pub(crate) fn line_width(&self) -> f32 {
        self.lock().state.line_width
    }

    pub(crate) fn set_global_alpha(&self, value: f32) -> bool {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return false;
        }
        self.lock().state.global_alpha = value;
        true
    }

    pub(crate) fn global_alpha(&self) -> f32 {
        self.lock().state.global_alpha
    }

    pub(crate) fn set_composite(&self, value: &str) -> bool {
        let Some(blend) = blend_mode(value) else {
            return false;
        };
        let mut inner = self.lock();
        inner.state.blend = blend;
        value.clone_into(&mut inner.composite);
        true
    }

    pub(crate) fn composite(&self) -> String {
        self.lock().composite.clone()
    }

    pub(crate) fn set_line_cap(&self, value: &str) -> bool {
        let Some(cap) = line_cap(value) else {
            return false;
        };
        self.lock().state.line_cap = cap;
        true
    }

    pub(crate) fn set_line_join(&self, value: &str) -> bool {
        let Some(join) = line_join(value) else {
            return false;
        };
        let mut inner = self.lock();
        inner.state.line_join = join;
        inner.state.miter_limit = inner.state.miter_limit.max(1.0);
        true
    }

    pub(crate) fn set_miter_limit(&self, value: f32) -> bool {
        if !value.is_finite() || value < 1.0 {
            return false;
        }
        self.lock().state.miter_limit = value;
        true
    }

    pub(crate) fn set_font(&self, value: &str) -> bool {
        value.clone_into(&mut self.lock().font);
        true
    }

    pub(crate) fn font(&self) -> String {
        self.lock().font.clone()
    }

    pub(crate) fn set_text_align(&self, value: &str) -> bool {
        value.clone_into(&mut self.lock().text_align);
        true
    }

    pub(crate) fn text_align(&self) -> String {
        self.lock().text_align.clone()
    }

    pub(crate) fn set_text_baseline(&self, value: &str) -> bool {
        value.clone_into(&mut self.lock().text_baseline);
        true
    }

    pub(crate) fn text_baseline(&self) -> String {
        self.lock().text_baseline.clone()
    }

    pub(crate) fn set_image_smoothing(&self, value: bool) {
        self.lock().image_smoothing = value;
    }

    pub(crate) fn image_smoothing(&self) -> bool {
        self.lock().image_smoothing
    }

    fn snapshot(&self) -> (u32, u32, Arc<PixelBuffer>) {
        let mut inner = self.lock();
        let data = if let Some((revision, data)) = &inner.snapshot
            && *revision == inner.revision
        {
            Arc::clone(data)
        } else {
            let data = Arc::new(PixelBuffer(inner.pixmap.data().to_vec()));
            inner.snapshot = Some((inner.revision, Arc::clone(&data)));
            data
        };
        (inner.width, inner.height, data)
    }
}

impl CanvasInner {
    fn new(width: u32, height: u32) -> Option<Self> {
        Some(Self {
            width,
            height,
            pixmap: Pixmap::new(width, height)?,
            state: DrawState::default(),
            saved: Vec::new(),
            path: Vec::new(),
            fill_style: "#000000".to_owned(),
            stroke_style: "#000000".to_owned(),
            composite: "source-over".to_owned(),
            font: "10px sans-serif".to_owned(),
            text_align: "start".to_owned(),
            text_baseline: "alphabetic".to_owned(),
            image_smoothing: true,
            revision: 0,
            snapshot: None,
        })
    }

    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.snapshot = None;
    }

    fn paint(&self, color: [u8; 4]) -> Paint<'static> {
        let mut paint = Paint::default();
        let alpha = channel_from_unit(f32::from(color[3]) * self.state.global_alpha / 255.0);
        paint.set_color_rgba8(color[0], color[1], color[2], alpha);
        paint.blend_mode = self.state.blend;
        paint.anti_alias = true;
        paint
    }

    fn build_path(&self) -> Option<Path> {
        if self.path.is_empty() {
            return None;
        }
        let mut builder = PathBuilder::new();
        for command in &self.path {
            match *command {
                PathCommand::MoveTo(x, y) => builder.move_to(x, y),
                PathCommand::LineTo(x, y) => builder.line_to(x, y),
                PathCommand::QuadTo(x1, y1, x, y) => builder.quad_to(x1, y1, x, y),
                PathCommand::CubicTo(x1, y1, x2, y2, x, y) => {
                    builder.cubic_to(x1, y1, x2, y2, x, y);
                }
                PathCommand::Rect(x, y, width, height) => {
                    if let Some(rect) = Rect::from_xywh(x, y, width, height) {
                        builder.push_rect(rect);
                    }
                }
                PathCommand::Close => builder.close(),
            }
        }
        builder.finish()
    }

    fn stroke_style(&self) -> Stroke {
        Stroke {
            width: self.state.line_width,
            miter_limit: self.state.miter_limit,
            line_cap: self.state.line_cap,
            line_join: self.state.line_join,
            dash: None,
        }
    }
}

struct CanvasWidget {
    surface: Arc<CanvasSurface>,
}

impl Widget for CanvasWidget {
    fn paint(
        &mut self,
        _render_ctx: &mut dyn RenderContext,
        _styles: &ComputedStyles,
        width: u32,
        height: u32,
        _scale: f64,
    ) -> Scene {
        let mut scene = Scene::new();
        let (source_width, source_height, pixels) = self.surface.snapshot();
        if source_width == 0 || source_height == 0 || width == 0 || height == 0 {
            return scene;
        }
        let erased: Arc<dyn AsRef<[u8]> + Send + Sync> = pixels;
        let image = ImageData {
            data: Blob::new(erased),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::AlphaPremultiplied,
            width: source_width,
            height: source_height,
        };
        let brush = ImageBrush::new(image);
        let transform = Affine::scale_non_uniform(
            f64::from(width) / f64::from(source_width),
            f64::from(height) / f64::from(source_height),
        );
        scene.draw_image(brush.as_ref(), transform);
        scene
    }
}

pub(crate) fn widget(surface: Arc<CanvasSurface>) -> Box<dyn Widget> {
    Box::new(CanvasWidget { surface })
}

// Drawing implementation is kept in a second `impl` to keep host bindings grouped by operation.
impl CanvasSurface {
    fn with_inner<R>(&self, operation: impl FnOnce(&mut CanvasInner) -> R) -> R {
        let mut inner = self.lock();
        operation(&mut inner)
    }

    pub(crate) fn save(&self) {
        self.with_inner(|inner| {
            inner.saved.push(inner.state.clone());
        });
    }

    pub(crate) fn restore(&self) {
        self.with_inner(|inner| {
            if let Some(state) = inner.saved.pop() {
                inner.state = state;
            }
        });
    }

    pub(crate) fn reset_transform(&self) {
        self.with_inner(|inner| inner.state.transform = Transform::identity());
    }

    pub(crate) fn set_transform(&self, values: [f32; 6]) {
        self.with_inner(|inner| {
            inner.state.transform = Transform::from_row(
                values[0], values[1], values[2], values[3], values[4], values[5],
            );
        });
    }

    pub(crate) fn transform(&self, values: [f32; 6]) {
        self.with_inner(|inner| {
            let matrix = Transform::from_row(
                values[0], values[1], values[2], values[3], values[4], values[5],
            );
            inner.state.transform = inner.state.transform.pre_concat(matrix);
        });
    }

    pub(crate) fn translate(&self, x: f32, y: f32) {
        self.with_inner(|inner| {
            inner.state.transform = inner.state.transform.pre_translate(x, y);
        });
    }

    pub(crate) fn scale(&self, x: f32, y: f32) {
        self.with_inner(|inner| {
            inner.state.transform = inner.state.transform.pre_scale(x, y);
        });
    }

    pub(crate) fn rotate(&self, radians: f32) {
        self.with_inner(|inner| {
            inner.state.transform = inner
                .state
                .transform
                .pre_concat(Transform::from_rotate(radians.to_degrees()));
        });
    }

    pub(crate) fn fill_rect(&self, x: f32, y: f32, width: f32, height: f32) {
        self.with_inner(|inner| {
            let (x, y, width, height) = normalize_rect(x, y, width, height);
            let Some(rect) = Rect::from_xywh(x, y, width, height) else {
                return;
            };
            let paint = inner.paint(inner.state.fill);
            let transform = inner.state.transform;
            let clip = inner.state.clip.clone();
            inner
                .pixmap
                .fill_rect(rect, &paint, transform, clip.as_ref());
            inner.touch();
        });
    }

    pub(crate) fn clear_rect(&self, x: f32, y: f32, width: f32, height: f32) {
        self.with_inner(|inner| {
            let (x, y, width, height) = normalize_rect(x, y, width, height);
            let Some(rect) = Rect::from_xywh(x, y, width, height) else {
                return;
            };
            let paint = Paint {
                blend_mode: BlendMode::Clear,
                ..Paint::default()
            };
            let transform = inner.state.transform;
            let clip = inner.state.clip.clone();
            inner
                .pixmap
                .fill_rect(rect, &paint, transform, clip.as_ref());
            inner.touch();
        });
    }

    pub(crate) fn stroke_rect(&self, x: f32, y: f32, width: f32, height: f32) {
        self.with_inner(|inner| {
            let (x, y, width, height) = normalize_rect(x, y, width, height);
            let Some(rect) = Rect::from_xywh(x, y, width, height) else {
                return;
            };
            let mut builder = PathBuilder::new();
            builder.push_rect(rect);
            let Some(path) = builder.finish() else {
                return;
            };
            let paint = inner.paint(inner.state.stroke);
            let stroke = inner.stroke_style();
            let transform = inner.state.transform;
            let clip = inner.state.clip.clone();
            inner
                .pixmap
                .stroke_path(&path, &paint, &stroke, transform, clip.as_ref());
            inner.touch();
        });
    }

    pub(crate) fn begin_path(&self) {
        self.with_inner(|inner| inner.path.clear());
    }

    pub(crate) fn move_to(&self, x: f32, y: f32) {
        self.with_inner(|inner| inner.path.push(PathCommand::MoveTo(x, y)));
    }

    pub(crate) fn line_to(&self, x: f32, y: f32) {
        self.with_inner(|inner| inner.path.push(PathCommand::LineTo(x, y)));
    }

    pub(crate) fn quad_to(&self, cx: f32, cy: f32, x: f32, y: f32) {
        self.with_inner(|inner| inner.path.push(PathCommand::QuadTo(cx, cy, x, y)));
    }

    pub(crate) fn bezier_curve_to(&self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.with_inner(|inner| inner.path.push(PathCommand::CubicTo(x1, y1, x2, y2, x, y)));
    }

    pub(crate) fn rect(&self, x: f32, y: f32, width: f32, height: f32) {
        self.with_inner(|inner| inner.path.push(PathCommand::Rect(x, y, width, height)));
    }

    pub(crate) fn close_path(&self) {
        self.with_inner(|inner| inner.path.push(PathCommand::Close));
    }

    pub(crate) fn arc(
        &self,
        x: f32,
        y: f32,
        radius: f32,
        start: f32,
        end: f32,
        anticlockwise: bool,
    ) {
        self.ellipse(x, y, radius, radius, 0.0, start, end, anticlockwise);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ellipse(
        &self,
        x: f32,
        y: f32,
        radius_x: f32,
        radius_y: f32,
        rotation: f32,
        start: f32,
        end: f32,
        anticlockwise: bool,
    ) {
        if radius_x < 0.0 || radius_y < 0.0 || !start.is_finite() || !end.is_finite() {
            return;
        }
        self.with_inner(|inner| {
            if radius_x == 0.0 || radius_y == 0.0 {
                let command = if inner.path.is_empty() {
                    PathCommand::MoveTo(x, y)
                } else {
                    PathCommand::LineTo(x, y)
                };
                inner.path.push(command);
                return;
            }
            append_ellipse(
                &mut inner.path,
                x,
                y,
                radius_x,
                radius_y,
                rotation,
                start,
                end,
                anticlockwise,
            );
        });
    }

    pub(crate) fn fill(&self, even_odd: bool) {
        self.with_inner(|inner| {
            let Some(path) = inner.build_path() else {
                return;
            };
            let fill_rule = if even_odd {
                FillRule::EvenOdd
            } else {
                FillRule::Winding
            };
            let paint = inner.paint(inner.state.fill);
            let transform = inner.state.transform;
            let clip = inner.state.clip.clone();
            inner
                .pixmap
                .fill_path(&path, &paint, fill_rule, transform, clip.as_ref());
            inner.touch();
        });
    }

    pub(crate) fn stroke(&self) {
        self.with_inner(|inner| {
            let Some(path) = inner.build_path() else {
                return;
            };
            let paint = inner.paint(inner.state.stroke);
            let stroke = inner.stroke_style();
            let transform = inner.state.transform;
            let clip = inner.state.clip.clone();
            inner
                .pixmap
                .stroke_path(&path, &paint, &stroke, transform, clip.as_ref());
            inner.touch();
        });
    }

    pub(crate) fn clip(&self, even_odd: bool) {
        self.with_inner(|inner| {
            let Some(path) = inner.build_path() else {
                return;
            };
            let fill_rule = if even_odd {
                FillRule::EvenOdd
            } else {
                FillRule::Winding
            };
            let transform = inner.state.transform;
            if let Some(mut mask) = inner.state.clip.clone() {
                mask.intersect_path(&path, fill_rule, true, transform);
                inner.state.clip = Some(mask);
            } else if let Some(mut mask) = Mask::new(inner.width, inner.height) {
                mask.fill_path(&path, fill_rule, true, transform);
                inner.state.clip = Some(mask);
            }
        });
    }

    /// Backing-store readback for `getImageData`; coordinates ignore transform and clip.
    pub(crate) fn get_image_data(&self, sx: i32, sy: i32, width: i32, height: i32) -> Vec<u8> {
        if width <= 0 || height <= 0 {
            return Vec::new();
        }
        let Ok(width) = usize::try_from(width) else {
            return Vec::new();
        };
        let Ok(height) = usize::try_from(height) else {
            return Vec::new();
        };
        let inner = self.lock();
        let mut output = vec![0_u8; width * height * 4];
        let canvas_width = i32::try_from(inner.width).unwrap_or(i32::MAX);
        let canvas_height = i32::try_from(inner.height).unwrap_or(i32::MAX);
        for row in 0..height {
            let y = sy + i32::try_from(row).unwrap_or(i32::MAX);
            if !(0..canvas_height).contains(&y) {
                continue;
            }
            for column in 0..width {
                let x = sx + i32::try_from(column).unwrap_or(i32::MAX);
                if !(0..canvas_width).contains(&x) {
                    continue;
                }
                let Some(pixel) = inner.pixmap.pixel(x.cast_unsigned(), y.cast_unsigned()) else {
                    continue;
                };
                let alpha = pixel.alpha();
                let unpremultiply = |channel: u8| -> u8 {
                    if alpha == 0 {
                        0
                    } else {
                        u8::try_from(
                            ((u16::from(channel) * 255 + u16::from(alpha) / 2) / u16::from(alpha))
                                .min(255),
                        )
                        .unwrap_or(255)
                    }
                };
                let offset = (row * width + column) * 4;
                output[offset] = unpremultiply(pixel.red());
                output[offset + 1] = unpremultiply(pixel.green());
                output[offset + 2] = unpremultiply(pixel.blue());
                output[offset + 3] = alpha;
            }
        }
        output
    }

    /// Device-pixel writeback for `putImageData`; ignores transform, clip and compositing.
    pub(crate) fn put_image_data(
        &self,
        dx: i32,
        dy: i32,
        width: i32,
        height: i32,
        rgba: &[u8],
    ) -> bool {
        if width <= 0 || height <= 0 {
            return false;
        }
        let Ok(width) = usize::try_from(width) else {
            return false;
        };
        let Ok(height) = usize::try_from(height) else {
            return false;
        };
        if rgba.len() < width * height * 4 {
            return false;
        }
        let mut inner = self.lock();
        let canvas_width = i32::try_from(inner.width).unwrap_or(i32::MAX);
        let canvas_height = i32::try_from(inner.height).unwrap_or(i32::MAX);
        let canvas_stride = usize::try_from(inner.width).unwrap_or(0);
        for row in 0..height {
            let y = dy + i32::try_from(row).unwrap_or(i32::MAX);
            if !(0..canvas_height).contains(&y) {
                continue;
            }
            for column in 0..width {
                let x = dx + i32::try_from(column).unwrap_or(i32::MAX);
                if !(0..canvas_width).contains(&x) {
                    continue;
                }
                let source = (row * width + column) * 4;
                let (red, green, blue, alpha) = (
                    rgba[source],
                    rgba[source + 1],
                    rgba[source + 2],
                    rgba[source + 3],
                );
                let premultiply = |channel: u8| -> u8 {
                    u8::try_from((u16::from(channel) * u16::from(alpha) + 127) / 255).unwrap_or(0)
                };
                let Some(pixel) = PremultipliedColorU8::from_rgba(
                    premultiply(red).min(alpha),
                    premultiply(green).min(alpha),
                    premultiply(blue).min(alpha),
                    alpha,
                ) else {
                    continue;
                };
                let x_index = usize::try_from(x).unwrap_or(0);
                let y_index = usize::try_from(y).unwrap_or(0);
                inner.pixmap.pixels_mut()[y_index * canvas_stride + x_index] = pixel;
            }
        }
        inner.touch();
        true
    }
}

fn clamp_dimensions(width: u32, height: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    Some((width.min(16_384), height.min(16_384)))
}

fn normalize_rect(x: f32, y: f32, width: f32, height: f32) -> (f32, f32, f32, f32) {
    let (x, width) = if width < 0.0 {
        (x + width, -width)
    } else {
        (x, width)
    };
    let (y, height) = if height < 0.0 {
        (y + height, -height)
    } else {
        (y, height)
    };
    (x, y, width, height)
}

fn parse_color(value: &str) -> Option<[u8; 4]> {
    let color = csscolorparser::parse(value.trim()).ok()?;
    Some([
        channel_from_unit(color.r),
        channel_from_unit(color.g),
        channel_from_unit(color.b),
        channel_from_unit(color.a),
    ])
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn channel_from_unit(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn blend_mode(value: &str) -> Option<BlendMode> {
    Some(match value {
        "source-over" => BlendMode::SourceOver,
        "source-in" => BlendMode::SourceIn,
        "source-out" => BlendMode::SourceOut,
        "source-atop" => BlendMode::SourceAtop,
        "destination-over" => BlendMode::DestinationOver,
        "destination-in" => BlendMode::DestinationIn,
        "destination-out" => BlendMode::DestinationOut,
        "destination-atop" => BlendMode::DestinationAtop,
        "lighter" => BlendMode::Plus,
        "copy" => BlendMode::Source,
        "xor" => BlendMode::Xor,
        "multiply" => BlendMode::Multiply,
        "screen" => BlendMode::Screen,
        "overlay" => BlendMode::Overlay,
        "darken" => BlendMode::Darken,
        "lighten" => BlendMode::Lighten,
        "color-dodge" => BlendMode::ColorDodge,
        "color-burn" => BlendMode::ColorBurn,
        "hard-light" => BlendMode::HardLight,
        "soft-light" => BlendMode::SoftLight,
        "difference" => BlendMode::Difference,
        "exclusion" => BlendMode::Exclusion,
        "hue" => BlendMode::Hue,
        "saturation" => BlendMode::Saturation,
        "color" => BlendMode::Color,
        "luminosity" => BlendMode::Luminosity,
        _ => return None,
    })
}

fn line_cap(value: &str) -> Option<LineCap> {
    Some(match value {
        "butt" => LineCap::Butt,
        "round" => LineCap::Round,
        "square" => LineCap::Square,
        _ => return None,
    })
}

fn line_join(value: &str) -> Option<LineJoin> {
    Some(match value {
        "miter" => LineJoin::Miter,
        "round" => LineJoin::Round,
        "bevel" => LineJoin::Bevel,
        _ => return None,
    })
}

#[allow(clippy::too_many_arguments, clippy::many_single_char_names)]
fn append_ellipse(
    path: &mut Vec<PathCommand>,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    rotation: f32,
    start: f32,
    end: f32,
    anticlockwise: bool,
) {
    let mut sweep = end - start;
    if anticlockwise {
        if sweep >= 0.0 {
            sweep = sweep.rem_euclid(TAU) - TAU;
        }
    } else if sweep <= 0.0 {
        sweep = TAU + sweep.rem_euclid(TAU);
    }
    if sweep.abs() > TAU {
        sweep = sweep.signum() * TAU;
    }
    let magnitude = sweep.abs();
    let segments: u8 = if magnitude <= PI / 2.0 {
        1
    } else if magnitude <= PI {
        2
    } else if magnitude <= 3.0 * PI / 2.0 {
        3
    } else {
        4
    };
    let delta = sweep / f32::from(segments);
    let cos_phi = rotation.cos();
    let sin_phi = rotation.sin();
    let point = |angle: f32| {
        let px = rx * angle.cos();
        let py = ry * angle.sin();
        (
            cx + px * cos_phi - py * sin_phi,
            cy + px * sin_phi + py * cos_phi,
        )
    };
    let tangent = |angle: f32| {
        let dx = -rx * angle.sin();
        let dy = ry * angle.cos();
        (dx * cos_phi - dy * sin_phi, dx * sin_phi + dy * cos_phi)
    };

    let (start_x, start_y) = point(start);
    let command = if path.is_empty() {
        PathCommand::MoveTo(start_x, start_y)
    } else {
        PathCommand::LineTo(start_x, start_y)
    };
    path.push(command);
    let factor = 4.0 / 3.0 * (delta / 4.0).tan();
    for index in 0..segments {
        let a0 = start + delta * f32::from(index);
        let a1 = a0 + delta;
        let (p0x, p0y) = point(a0);
        let (p3x, p3y) = point(a1);
        let (d0x, d0y) = tangent(a0);
        let (d1x, d1y) = tangent(a1);
        path.push(PathCommand::CubicTo(
            p0x + factor * d0x,
            p0y + factor * d0y,
            p3x - factor * d1x,
            p3y - factor * d1y,
            p3x,
            p3y,
        ));
    }
}
