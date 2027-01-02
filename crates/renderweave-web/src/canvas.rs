//! Minimal Canvas 2D surface backed by `tiny-skia` and displayed as a Blitz custom widget.
//!
//! The bitmap is owned once. Blitz asks the widget for a retained draw scene, which refers
//! to an immutable snapshot of that bitmap; Vello CPU samples it into the page display list.

use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use crate::WebGlAdapterDiagnostics;
use anyrender::{PaintScene, RenderContext, Scene};
use base64::Engine as _;
use blitz_dom::node::ComputedStyles;
use blitz_dom::{CopyStyleGetters as _, IntrinsicSizes, Widget};
use image::{
    ExtendedColorType, ImageEncoder,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    imageops::{FilterType, resize},
};
use kurbo::{Affine, BezPath};
use peniko::{Blob, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat, ImageQuality};
use renderweave_glsl::{
    FragmentExecutor, Program as GlslProgram, Shader as GlslShader, ShaderError as GlslShaderError,
    ShaderStage, Texture2D, UniformValue,
    gpu::{
        GpuBlendFactor, GpuBlendMode, GpuBlendOperation, GpuBlendState, GpuCompareFunction,
        GpuCompositeSession, GpuCompositor, GpuDepthState, GpuFrontFace, GpuStencilFaceState,
        GpuStencilOperation, GpuStencilState, gpu_stencil_supported,
    },
};
use style::{
    properties::generated::longhands::object_fit::computed_value::T as ObjectFit,
    values::computed::CSSPixelLength,
};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, IntSize, LineCap, LineJoin,
    LinearGradient, Mask, Paint, Path, PathBuilder, Pattern as SkiaPattern, Pixmap, PixmapPaint,
    Point, PremultipliedColorU8, RadialGradient, Rect, Shader, SpreadMode, Stroke, StrokeDash,
    Transform,
};
use ttf_parser::OutlineBuilder;

// Skia and DirectWrite darken grayscale glyph stems relative to a raw area coverage
// mask. A 1/100 em round contour follows the scaled glyph size and brings solid text
// coverage close to Chrome without applying the adjustment to gradient or pattern paint.
const CANVAS_TEXT_STEM_DARKENING_EM: f32 = 0.01;

#[derive(Clone, Copy, Debug)]
enum PaintStyle {
    Solid([u8; 4]),
    Gradient(u32),
    Pattern(u32),
}

impl Default for PaintStyle {
    fn default() -> Self {
        Self::Solid([0, 0, 0, 255])
    }
}

#[derive(Clone, Debug)]
struct CanvasGradient {
    kind: GradientKind,
    stops: Vec<(f32, [u8; 4])>,
}

#[derive(Clone, Debug)]
struct CanvasPattern {
    source: Pixmap,
    tile: Option<Pixmap>,
    transform: Transform,
    repetition: CanvasPatternRepetition,
    prepared_for: Option<(u32, u32, Transform)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CanvasPatternRepetition {
    Repeat,
    RepeatX,
    RepeatY,
    NoRepeat,
}

impl CanvasPattern {
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    fn prepare(&mut self, canvas_transform: Transform, canvas_width: u32, canvas_height: u32) {
        if self.repetition == CanvasPatternRepetition::Repeat
            || self.prepared_for == Some((canvas_width, canvas_height, canvas_transform))
        {
            return;
        }
        self.prepared_for = Some((canvas_width, canvas_height, canvas_transform));
        let (Some(canvas_inverse), Some(pattern_inverse)) =
            (canvas_transform.invert(), self.transform.invert())
        else {
            self.tile = None;
            return;
        };
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for (x, y) in [
            (0.0, 0.0),
            (canvas_width as f32, 0.0),
            (0.0, canvas_height as f32),
            (canvas_width as f32, canvas_height as f32),
        ] {
            let mut point = Point::from_xy(x, y);
            canvas_inverse.map_point(&mut point);
            pattern_inverse.map_point(&mut point);
            min_x = min_x.min(point.x);
            max_x = max_x.max(point.x);
            min_y = min_y.min(point.y);
            max_y = max_y.max(point.y);
        }
        let required = |maximum: f32, minimum: f32, extent: u32| -> Option<u32> {
            let value = maximum
                .max(extent as f32 - minimum)
                .max(extent as f32)
                .ceil()
                + 2.0;
            let value = u32::try_from(value.max(1.0) as i64).ok()?;
            (value <= 65_536).then_some(value)
        };
        let (Some(required_width), Some(required_height)) = (
            required(max_x, min_x, self.source.width()),
            required(max_y, min_y, self.source.height()),
        ) else {
            self.tile = None;
            return;
        };
        let (width, height) = match self.repetition {
            CanvasPatternRepetition::Repeat => unreachable!(),
            CanvasPatternRepetition::RepeatX => (self.source.width(), required_height),
            CanvasPatternRepetition::RepeatY => (required_width, self.source.height()),
            CanvasPatternRepetition::NoRepeat => (required_width, required_height),
        };
        if u64::from(width)
            .checked_mul(u64::from(height))
            .is_none_or(|pixels| pixels > 64 * 1024 * 1024)
        {
            self.tile = None;
            return;
        }
        let Some(mut tile) = Pixmap::new(width, height) else {
            self.tile = None;
            return;
        };
        let source_width = self.source.width();
        let row_bytes = source_width as usize * 4;
        for row in 0..self.source.height() as usize {
            let source_start = row * row_bytes;
            let target_start = row * width as usize * 4;
            tile.data_mut()[target_start..target_start + row_bytes]
                .copy_from_slice(&self.source.data()[source_start..source_start + row_bytes]);
        }
        self.tile = Some(tile);
    }

    fn pixmap(&self) -> Option<&Pixmap> {
        if self.repetition == CanvasPatternRepetition::Repeat {
            Some(&self.source)
        } else {
            self.tile.as_ref()
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum GradientKind {
    Linear {
        start: (f32, f32),
        end: (f32, f32),
    },
    // A zero-radius focal gradient and a concentric non-zero inner radius map to
    // tiny-skia's radial shader. General off-center two-circle conics remain unsupported.
    Radial {
        start: (f32, f32),
        start_radius: f32,
        end: (f32, f32),
        end_radius: f32,
    },
    Conic {
        start_angle: f32,
        center: (f32, f32),
    },
}

impl CanvasGradient {
    fn needs_isolation(&self) -> bool {
        match self.kind {
            GradientKind::Conic { .. } => true,
            GradientKind::Radial {
                start,
                start_radius,
                end,
                ..
            } => start_radius > 0.0 && start != end,
            GradientKind::Linear { .. } => false,
        }
    }

    fn shader(&self, global_alpha: f32) -> Option<Shader<'static>> {
        if self.stops.is_empty() {
            return None;
        }
        let inner_fraction = match self.kind {
            GradientKind::Radial {
                start,
                start_radius,
                end,
                end_radius,
            } if start_radius > 0.0 => {
                let dx = end.0 - start.0;
                let dy = end.1 - start.1;
                if dx.hypot(dy) > 1.0e-6 || end_radius <= start_radius {
                    return None;
                }
                Some(start_radius / end_radius)
            }
            _ => None,
        };
        let mut stops = self.stops.clone();
        stops.sort_by(|left, right| left.0.total_cmp(&right.0));
        let stops = stops
            .into_iter()
            .map(|(offset, color)| {
                let alpha = channel_from_unit(f32::from(color[3]) * global_alpha / 255.0);
                let position = inner_fraction.map_or(offset, |base| base + offset * (1.0 - base));
                GradientStop::new(
                    position,
                    Color::from_rgba8(color[0], color[1], color[2], alpha),
                )
            })
            .collect();
        match self.kind {
            GradientKind::Linear { start, end } => LinearGradient::new(
                Point::from_xy(start.0, start.1),
                Point::from_xy(end.0, end.1),
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            ),
            GradientKind::Radial {
                start,
                end,
                end_radius,
                ..
            } => RadialGradient::new(
                Point::from_xy(start.0, start.1),
                Point::from_xy(end.0, end.1),
                end_radius,
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            ),
            GradientKind::Conic { .. } => None,
        }
    }
}

#[derive(Clone, Debug)]
struct DrawState {
    fill: PaintStyle,
    stroke: PaintStyle,
    line_width: f32,
    global_alpha: f32,
    blend: BlendMode,
    transform: Transform,
    clip: Option<Mask>,
    line_cap: LineCap,
    line_join: LineJoin,
    miter_limit: f32,
    line_dash: Vec<f32>,
    line_dash_offset: f32,
    letter_spacing: f32,
    word_spacing: f32,
    shadow_color: [u8; 4],
    shadow_blur: f32,
    shadow_offset_x: f32,
    shadow_offset_y: f32,
    filter: String,
}

#[derive(Clone, Copy)]
enum CanvasEffectPaint {
    Fill,
    Stroke,
    Image,
}

#[allow(clippy::struct_excessive_bools)]
struct WebGlState {
    clear_color: [f32; 4],
    color_mask: [bool; 4],
    scissor: [i32; 4],
    scissor_enabled: bool,
    buffers: HashMap<u32, Vec<u8>>,
    next_buffer_id: u32,
    attributes: [WebGlAttribute; 16],
    textures: HashMap<u32, WebGlTexture>,
    next_texture_id: u32,
    texture_bindings: HashMap<(u32, u32), u32>,
    framebuffers: HashMap<u32, WebGlFramebuffer>,
    renderbuffers: HashMap<u32, WebGlRenderbuffer>,
    next_framebuffer_id: u32,
    next_renderbuffer_id: u32,
    bound_framebuffer: u32,
    bound_renderbuffer: u32,
    shaders: HashMap<u32, WebGlShaderObject>,
    next_shader_id: u32,
    programs: HashMap<u32, GlslProgram>,
    next_program_id: u32,
    uniforms: HashMap<i32, [f32; 4]>,
    matrices: HashMap<i32, [f32; 16]>,
    viewport: [i32; 4],
    blend_enabled: bool,
    blend: GpuBlendMode,
    blend_recipe: GpuBlendState,
    depth_enabled: bool,
    depth_func: u32,
    depth_mask: bool,
    depth_clear: f32,
    depth_buffer: Vec<f32>,
    cull_enabled: bool,
    cull_mode: u32,
    front_face: u32,
    stencil_enabled: bool,
    stencil_front_func: u32,
    stencil_back_func: u32,
    stencil_ref: i32,
    stencil_value_mask: u32,
    stencil_write_mask: u32,
    stencil_back_write_mask: u32,
    stencil_fail: u32,
    stencil_depth_fail: u32,
    stencil_pass: u32,
    stencil_back_fail: u32,
    stencil_back_depth_fail: u32,
    stencil_back_pass: u32,
    stencil_clear: i32,
    stencil_buffer: Vec<u8>,
}

#[derive(Clone, Debug)]
struct WebGlAttribute {
    enabled: bool,
    buffer: Option<u32>,
    size: u8,
    kind: u32,
    normalized: bool,
    stride: usize,
    offset: usize,
    constant: [f32; 4],
}

#[derive(Clone, Debug)]
struct WebGlTexture {
    min_filter: u32,
    mag_filter: u32,
    wrap_s: u32,
    wrap_t: u32,
    /// Uploaded levels indexed by face target (or `TEXTURE_2D`) and mip level.
    levels: HashMap<(u32, i32), WebGlTextureLevel>,
}

#[derive(Clone, Debug)]
struct WebGlTextureLevel {
    width: u32,
    height: u32,
    internal_format: u32,
    format: u32,
    kind: u32,
    pixels: Vec<u8>,
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exponent = (bits >> 10) & 0x1f;
    let fraction = f32::from(bits & 0x03ff);
    match exponent {
        0 if fraction == 0.0 => sign * 0.0,
        0 => sign * fraction * 2.0_f32.powi(-24),
        0x1f if fraction == 0.0 => sign * f32::INFINITY,
        0x1f => f32::NAN,
        _ => sign * (1.0 + fraction / 1024.0) * 2.0_f32.powi(i32::from(exponent) - 15),
    }
}

fn trace_glsl_draw_failure(message: &str) {
    if std::env::var_os("RW_GLSL_FAIL_TRACE").is_some() {
        eprintln!("GLSL draw failure: {message}");
    }
}

#[derive(Clone, Debug)]
struct WebGlFramebuffer {
    color: Option<WebGlFramebufferColor>,
    depth_renderbuffer: Option<u32>,
    stencil_renderbuffer: Option<u32>,
}

#[derive(Clone, Debug)]
struct WebGlFramebufferColor {
    texture: u32,
    level: i32,
}

#[derive(Clone, Debug)]
struct WebGlRenderbuffer {
    width: u32,
    height: u32,
    internal_format: u32,
    depth: Vec<f32>,
    stencil: Vec<u8>,
}

struct WebGlShaderObject {
    compiled: Option<GlslShader>,
}

#[derive(Clone)]
struct GlslVertex {
    clip_position: [f32; 4],
    screen: (f32, f32),
    ndc: [f32; 2],
    depth: f32,
    clip_w: f32,
    varyings: HashMap<String, Vec<f32>>,
}

#[derive(Clone, Copy)]
struct GlslFragment {
    x: u32,
    y: u32,
    color: [f32; 4],
    depth: f32,
    front: bool,
}

enum GlslRenderOutput {
    Fragments(Vec<GlslFragment>),
    FlushThenFragments(Vec<GlslFragment>),
    Gpu(renderweave_glsl::gpu::GpuFrame, bool),
    CompositedGpu(renderweave_glsl::gpu::GpuFrame),
    DeferredGpu,
}

struct OwnedNativeTexture {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    min_filter: u32,
    mag_filter: u32,
    wrap_s: u32,
    wrap_t: u32,
}

impl OwnedNativeTexture {
    fn capture(texture: Texture2D<'_>) -> Self {
        Self {
            width: texture.width,
            height: texture.height,
            pixels: texture.pixels.to_vec(),
            min_filter: texture.min_filter,
            mag_filter: texture.mag_filter,
            wrap_s: texture.wrap_s,
            wrap_t: texture.wrap_t,
        }
    }

    fn view(&self) -> Texture2D<'_> {
        Texture2D {
            width: self.width,
            height: self.height,
            pixels: &self.pixels,
            min_filter: self.min_filter,
            mag_filter: self.mag_filter,
            wrap_s: self.wrap_s,
            wrap_t: self.wrap_t,
        }
    }
}

struct QueuedNativeBlend {
    program: GlslProgram,
    vertices: Vec<GlslVertex>,
    textures: HashMap<u32, OwnedNativeTexture>,
    blend: GpuBlendMode,
    depth: GpuDepthState,
    stencil: GpuStencilState,
    color_mask: [bool; 4],
}

struct NativeBlendBatch {
    session: GpuCompositeSession,
    destination: Vec<u8>,
    depth_buffer: Vec<f32>,
    stencil_buffer: Option<Vec<u8>>,
    draws: Vec<QueuedNativeBlend>,
}

#[derive(Default)]
struct NativeGpuBlendState {
    compositor: Option<GpuCompositor>,
    batch: Option<NativeBlendBatch>,
}

impl Default for WebGlAttribute {
    fn default() -> Self {
        Self {
            enabled: false,
            buffer: None,
            size: 4,
            kind: 0x1406,
            normalized: false,
            stride: 0,
            offset: 0,
            constant: [0.0, 0.0, 0.0, 1.0],
        }
    }
}

impl WebGlState {
    fn new(width: u32, height: u32) -> Self {
        Self {
            clear_color: [0.0, 0.0, 0.0, 0.0],
            color_mask: [true; 4],
            scissor: [
                0,
                0,
                i32::try_from(width).unwrap_or(i32::MAX),
                i32::try_from(height).unwrap_or(i32::MAX),
            ],
            scissor_enabled: false,
            buffers: HashMap::new(),
            next_buffer_id: 1,
            attributes: std::array::from_fn(|_| WebGlAttribute::default()),
            textures: HashMap::new(),
            next_texture_id: 1,
            texture_bindings: HashMap::new(),
            framebuffers: HashMap::new(),
            renderbuffers: HashMap::new(),
            next_framebuffer_id: 1,
            next_renderbuffer_id: 1,
            bound_framebuffer: 0,
            bound_renderbuffer: 0,
            shaders: HashMap::new(),
            next_shader_id: 1,
            programs: HashMap::new(),
            next_program_id: 1,
            uniforms: HashMap::new(),
            matrices: HashMap::new(),
            viewport: [
                0,
                0,
                i32::try_from(width).unwrap_or(i32::MAX),
                i32::try_from(height).unwrap_or(i32::MAX),
            ],
            blend_enabled: false,
            blend: GpuBlendMode::SourceOver,
            blend_recipe: source_over_blend_recipe(),
            depth_enabled: false,
            depth_func: 0x0201,
            depth_mask: true,
            depth_clear: 1.0,
            depth_buffer: vec![1.0; width as usize * height as usize],
            cull_enabled: false,
            cull_mode: 0x0405,
            front_face: 0x0901,
            stencil_enabled: false,
            stencil_front_func: 0x0207,
            stencil_back_func: 0x0207,
            stencil_ref: 0,
            stencil_value_mask: 0xFFFF_FFFF,
            stencil_write_mask: 0xFFFF_FFFF,
            stencil_back_write_mask: 0xFFFF_FFFF,
            stencil_fail: 0x1E00,
            stencil_depth_fail: 0x1E00,
            stencil_pass: 0x1E00,
            stencil_back_fail: 0x1E00,
            stencil_back_depth_fail: 0x1E00,
            stencil_back_pass: 0x1E00,
            stencil_clear: 0,
            stencil_buffer: vec![0; width as usize * height as usize],
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        let pixels = width as usize * height as usize;
        self.depth_buffer = vec![1.0; pixels];
        self.stencil_buffer = vec![0; pixels];
        let width = i32::try_from(width).unwrap_or(i32::MAX);
        let height = i32::try_from(height).unwrap_or(i32::MAX);
        self.viewport = [0, 0, width, height];
        self.scissor = [0, 0, width, height];
    }
}

impl Default for DrawState {
    fn default() -> Self {
        Self {
            fill: PaintStyle::default(),
            stroke: PaintStyle::default(),
            line_width: 1.0,
            global_alpha: 1.0,
            blend: BlendMode::SourceOver,
            transform: Transform::identity(),
            clip: None,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: 10.0,
            line_dash: Vec::new(),
            line_dash_offset: 0.0,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            shadow_color: [0; 4],
            shadow_blur: 0.0,
            shadow_offset_x: 0.0,
            shadow_offset_y: 0.0,
            filter: "none".to_owned(),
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
    gradients: HashMap<u32, CanvasGradient>,
    next_gradient_id: u32,
    patterns: HashMap<u32, CanvasPattern>,
    next_pattern_id: u32,
    webgl: WebGlState,
    gpu_blend: NativeGpuBlendState,
    adapter_diagnostics: WebGlAdapterDiagnostics,
    text_paths: HashMap<CanvasTextPathKey, Path>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct CanvasTextPathKey {
    font: String,
    text: String,
    origin_x_bits: u32,
    origin_y_bits: u32,
    letter_spacing_bits: u32,
    word_spacing_bits: u32,
}

struct PixelBuffer(Vec<u8>);

impl AsRef<[u8]> for PixelBuffer {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

pub(crate) struct CanvasSurface {
    inner: Mutex<CanvasInner>,
    fonts: Arc<CanvasFontRegistry>,
    paint_suppressed: AtomicBool,
    paint_observed: AtomicBool,
}

impl CanvasSurface {
    pub(crate) fn new(width: u32, height: u32, fonts: Arc<CanvasFontRegistry>) -> Option<Self> {
        let (width, height) = clamp_dimensions(width, height)?;
        Some(Self {
            inner: Mutex::new(CanvasInner::new(width, height)?),
            fonts,
            paint_suppressed: AtomicBool::new(false),
            paint_observed: AtomicBool::new(false),
        })
    }

    pub(crate) fn set_paint_suppressed(&self, suppressed: bool) {
        self.paint_suppressed.store(suppressed, Ordering::Relaxed);
        if suppressed {
            self.paint_observed.store(false, Ordering::Relaxed);
        }
    }

    fn paint_is_suppressed(&self) -> bool {
        self.paint_suppressed.load(Ordering::Relaxed)
    }

    pub(crate) fn paint_was_observed(&self) -> bool {
        self.paint_observed.load(Ordering::Relaxed)
    }

    pub(crate) fn adapter_diagnostics(&self) -> WebGlAdapterDiagnostics {
        self.lock().adapter_diagnostics.clone()
    }

    fn note_paint_observation(&self) {
        if self.paint_is_suppressed() {
            self.paint_observed.store(true, Ordering::Relaxed);
        }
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
        inner.webgl.resize(width, height);
        inner.gpu_blend = NativeGpuBlendState::default();
        inner.state = DrawState::default();
        inner.saved.clear();
        inner.path.clear();
        "#000000".clone_into(&mut inner.fill_style);
        "#000000".clone_into(&mut inner.stroke_style);
        "source-over".clone_into(&mut inner.composite);
        inner.touch();
        true
    }

    pub(crate) fn clear_backing_store(&self) {
        let mut inner = self.lock();
        inner
            .pixmap
            .pixels_mut()
            .fill(PremultipliedColorU8::TRANSPARENT);
        inner.touch();
    }

    pub(crate) fn webgl_clear_color(&self, red: f32, green: f32, blue: f32, alpha: f32) -> bool {
        let normalize = |value: f32| {
            if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        self.lock().webgl.clear_color = [
            normalize(red),
            normalize(green),
            normalize(blue),
            normalize(alpha),
        ];
        true
    }

    pub(crate) fn webgl_color_mask(&self, mask: [bool; 4]) {
        self.lock().webgl.color_mask = mask;
    }

    pub(crate) fn webgl_scissor(&self, x: i32, y: i32, width: i32, height: i32) -> bool {
        if width < 0 || height < 0 {
            return false;
        }
        self.lock().webgl.scissor = [x, y, width, height];
        true
    }

    pub(crate) fn webgl_enable_scissor(&self, enabled: bool) {
        self.lock().webgl.scissor_enabled = enabled;
    }

    pub(crate) fn webgl_enable_blend(&self, enabled: bool) {
        self.lock().webgl.blend_enabled = enabled;
    }

    pub(crate) fn webgl_enable_depth(&self, enabled: bool) {
        self.lock().webgl.depth_enabled = enabled;
    }

    pub(crate) fn webgl_depth_func(&self, function: u32) -> bool {
        if !matches!(function, 0x0200..=0x0207) {
            return false;
        }
        self.lock().webgl.depth_func = function;
        true
    }

    pub(crate) fn webgl_depth_mask(&self, enabled: bool) {
        self.lock().webgl.depth_mask = enabled;
    }

    pub(crate) fn webgl_clear_depth(&self, depth: f32) -> bool {
        if !depth.is_finite() {
            return false;
        }
        self.lock().webgl.depth_clear = depth.clamp(0.0, 1.0);
        true
    }

    pub(crate) fn webgl_enable_cull(&self, enabled: bool) {
        self.lock().webgl.cull_enabled = enabled;
    }

    pub(crate) fn webgl_cull_face(&self, mode: u32) -> bool {
        if !matches!(mode, 0x0404 | 0x0405 | 0x0408) {
            return false;
        }
        self.lock().webgl.cull_mode = mode;
        true
    }

    pub(crate) fn webgl_front_face(&self, mode: u32) -> bool {
        if !matches!(mode, 0x0900 | 0x0901) {
            return false;
        }
        self.lock().webgl.front_face = mode;
        true
    }

    pub(crate) fn webgl_enable_stencil(&self, enabled: bool) {
        self.lock().webgl.stencil_enabled = enabled;
    }

    pub(crate) fn webgl_stencil_func(
        &self,
        face: u32,
        function: u32,
        reference: i32,
        mask: u32,
    ) -> bool {
        if !matches!(face, 0x0404 | 0x0405 | 0x0408) || !matches!(function, 0x0200..=0x0207) {
            return false;
        }
        let mut inner = self.lock();
        if matches!(face, 0x0404 | 0x0408) {
            inner.webgl.stencil_front_func = function;
        }
        if matches!(face, 0x0405 | 0x0408) {
            inner.webgl.stencil_back_func = function;
        }
        inner.webgl.stencil_ref = reference;
        inner.webgl.stencil_value_mask = mask;
        true
    }

    pub(crate) fn webgl_stencil_mask(&self, face: u32, mask: u32) -> bool {
        let mut inner = self.lock();
        match face {
            0x0404 => inner.webgl.stencil_write_mask = mask,
            0x0405 => inner.webgl.stencil_back_write_mask = mask,
            0x0408 => {
                inner.webgl.stencil_write_mask = mask;
                inner.webgl.stencil_back_write_mask = mask;
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn webgl_stencil_op(
        &self,
        face: u32,
        fail: u32,
        depth_fail: u32,
        pass: u32,
    ) -> bool {
        let valid = |op| matches!(op, 0x1E00..=0x1E03 | 0x150A | 0x8507 | 0x8508);
        if !valid(fail) || !valid(depth_fail) || !valid(pass) {
            return false;
        }
        let mut inner = self.lock();
        if matches!(face, 0x0404 | 0x0408) {
            inner.webgl.stencil_fail = fail;
            inner.webgl.stencil_depth_fail = depth_fail;
            inner.webgl.stencil_pass = pass;
        }
        if matches!(face, 0x0405 | 0x0408) {
            inner.webgl.stencil_back_fail = fail;
            inner.webgl.stencil_back_depth_fail = depth_fail;
            inner.webgl.stencil_back_pass = pass;
        }
        matches!(face, 0x0404 | 0x0405 | 0x0408)
    }

    pub(crate) fn webgl_clear_stencil(&self, value: i32) {
        self.lock().webgl.stencil_clear = value;
    }

    pub(crate) fn webgl_blend_func(&self, source: u32, destination: u32) -> bool {
        self.webgl_blend_func_separate(source, destination, source, destination)
    }

    pub(crate) fn webgl_blend_func_separate(
        &self,
        source_rgb: u32,
        destination_rgb: u32,
        source_alpha: u32,
        destination_alpha: u32,
    ) -> bool {
        let (
            Some(color_source),
            Some(color_destination),
            Some(alpha_source),
            Some(alpha_destination),
        ) = (
            webgl_blend_factor(source_rgb),
            webgl_blend_factor(destination_rgb),
            webgl_blend_factor(source_alpha),
            webgl_blend_factor(destination_alpha),
        )
        else {
            return false;
        };
        let mut inner = self.lock();
        let mut recipe = inner.webgl.blend_recipe;
        recipe.color_source = color_source;
        recipe.color_destination = color_destination;
        recipe.alpha_source = alpha_source;
        recipe.alpha_destination = alpha_destination;
        if !blend_constants_compatible(recipe) {
            return false;
        }
        inner.webgl.blend_recipe = recipe;
        apply_blend_recipe(&mut inner.webgl);
        true
    }

    pub(crate) fn webgl_blend_equation(&self, equation: u32) -> bool {
        self.webgl_blend_equation_separate(equation, equation)
    }

    pub(crate) fn webgl_blend_equation_separate(
        &self,
        color_equation: u32,
        alpha_equation: u32,
    ) -> bool {
        let (Some(color_operation), Some(alpha_operation)) = (
            webgl_blend_operation(color_equation),
            webgl_blend_operation(alpha_equation),
        ) else {
            return false;
        };
        let mut inner = self.lock();
        inner.webgl.blend_recipe.color_operation = color_operation;
        inner.webgl.blend_recipe.alpha_operation = alpha_operation;
        apply_blend_recipe(&mut inner.webgl);
        true
    }

    pub(crate) fn webgl_blend_color(&self, color: [f32; 4]) {
        let color = color.map(|channel| {
            if channel.is_finite() {
                channel_from_unit(channel.clamp(0.0, 1.0))
            } else {
                0
            }
        });
        let mut inner = self.lock();
        inner.webgl.blend_recipe.blend_constant = color;
        apply_blend_recipe(&mut inner.webgl);
    }

    pub(crate) fn webgl_viewport(&self, x: i32, y: i32, width: i32, height: i32) -> bool {
        if width < 0 || height < 0 {
            return false;
        }
        self.lock().webgl.viewport = [x, y, width, height];
        true
    }

    /// Clears the selected default draw-buffer attachments with color, depth and stencil masks.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn webgl_clear(&self, mask: u32) {
        const COLOR_BUFFER_BIT: u32 = 0x4000;
        const DEPTH_BUFFER_BIT: u32 = 0x0100;
        const STENCIL_BUFFER_BIT: u32 = 0x0400;
        if mask & (COLOR_BUFFER_BIT | DEPTH_BUFFER_BIT | STENCIL_BUFFER_BIT) == 0 {
            return;
        }
        let mut inner = self.lock();
        let _ = flush_native_blend_batch(&mut inner);
        if inner.webgl.bound_framebuffer != 0 {
            clear_webgl_framebuffer(&mut inner, mask);
            return;
        }
        let width = i32::try_from(inner.width).unwrap_or(i32::MAX);
        let height = i32::try_from(inner.height).unwrap_or(i32::MAX);
        let (left, right, bottom, top) = if inner.webgl.scissor_enabled {
            let [x, y, scissor_width, scissor_height] = inner.webgl.scissor;
            (
                x.max(0).min(width),
                x.saturating_add(scissor_width).max(0).min(width),
                y.max(0).min(height),
                y.saturating_add(scissor_height).max(0).min(height),
            )
        } else {
            (0, width, 0, height)
        };
        if left >= right || bottom >= top {
            return;
        }
        let top_row = usize::try_from(height - top).unwrap_or(0);
        let bottom_row = usize::try_from(height - bottom).unwrap_or(0);
        let left_column = usize::try_from(left).unwrap_or(0);
        let right_column = usize::try_from(right).unwrap_or(0);
        let stride = usize::try_from(inner.width).unwrap_or(0);
        if mask & STENCIL_BUFFER_BIT != 0 {
            let write_mask = inner.webgl.stencil_write_mask;
            let clear = inner.webgl.stencil_clear.cast_unsigned();
            for row in top_row..bottom_row {
                for column in left_column..right_column {
                    let index = row * stride + column;
                    let old = u32::from(inner.webgl.stencil_buffer[index]);
                    inner.webgl.stencil_buffer[index] =
                        u8::try_from(((old & !write_mask) | (clear & write_mask)) & 0xFF)
                            .unwrap_or_default();
                }
            }
        }
        if mask & DEPTH_BUFFER_BIT != 0 && inner.webgl.depth_mask {
            let depth = inner.webgl.depth_clear;
            for row in top_row..bottom_row {
                let start = row * stride + left_column;
                inner.webgl.depth_buffer[start..start + right_column - left_column].fill(depth);
            }
        }
        if mask & COLOR_BUFFER_BIT == 0 {
            return;
        }
        let clear = [
            channel_from_unit(inner.webgl.clear_color[0]),
            channel_from_unit(inner.webgl.clear_color[1]),
            channel_from_unit(inner.webgl.clear_color[2]),
            channel_from_unit(inner.webgl.clear_color[3]),
        ];
        let mask = inner.webgl.color_mask;
        for row in top_row..bottom_row {
            for column in left_column..right_column {
                let index = row * stride + column;
                let existing = inner.pixmap.pixels()[index];
                let alpha = if mask[3] { clear[3] } else { existing.alpha() };
                let existing_alpha = existing.alpha();
                let unpremultiply = |channel: u8| -> u8 {
                    if existing_alpha == 0 {
                        0
                    } else {
                        u8::try_from(
                            ((u16::from(channel) * 255 + u16::from(existing_alpha) / 2)
                                / u16::from(existing_alpha))
                            .min(255),
                        )
                        .unwrap_or(255)
                    }
                };
                let straight = [
                    if mask[0] {
                        clear[0]
                    } else {
                        unpremultiply(existing.red())
                    },
                    if mask[1] {
                        clear[1]
                    } else {
                        unpremultiply(existing.green())
                    },
                    if mask[2] {
                        clear[2]
                    } else {
                        unpremultiply(existing.blue())
                    },
                    alpha,
                ];
                let premultiply = |channel: u8| -> u8 {
                    u8::try_from((u16::from(channel) * u16::from(alpha) + 127) / 255).unwrap_or(0)
                };
                if let Some(pixel) = PremultipliedColorU8::from_rgba(
                    premultiply(straight[0]).min(alpha),
                    premultiply(straight[1]).min(alpha),
                    premultiply(straight[2]).min(alpha),
                    alpha,
                ) {
                    inner.pixmap.pixels_mut()[index] = pixel;
                }
            }
        }
        inner.touch();
    }

    pub(crate) fn webgl_create_texture(&self) -> u32 {
        let mut inner = self.lock();
        let id = inner.webgl.next_texture_id;
        inner.webgl.next_texture_id = inner.webgl.next_texture_id.wrapping_add(1).max(1);
        inner.webgl.textures.insert(
            id,
            WebGlTexture {
                min_filter: 0x2703, // LINEAR_MIPMAP_LINEAR
                mag_filter: 0x2601, // LINEAR
                wrap_s: 0x2901,     // REPEAT
                wrap_t: 0x2901,
                levels: HashMap::new(),
            },
        );
        id
    }

    pub(crate) fn webgl_delete_texture(&self, id: u32) -> bool {
        let mut inner = self.lock();
        if inner.webgl.textures.remove(&id).is_none() {
            return false;
        }
        for framebuffer in inner.webgl.framebuffers.values_mut() {
            if framebuffer
                .color
                .as_ref()
                .is_some_and(|color| color.texture == id)
            {
                framebuffer.color = None;
            }
        }
        true
    }

    pub(crate) fn webgl_bind_texture(&self, unit: u32, target: u32, id: u32) -> bool {
        if unit >= 8 || !matches!(target, 0x0DE1 | 0x8513) {
            return false;
        }
        let mut inner = self.lock();
        if id == 0 {
            inner.webgl.texture_bindings.remove(&(unit, target));
            return true;
        }
        if !inner.webgl.textures.contains_key(&id) {
            return false;
        }
        inner.webgl.texture_bindings.insert((unit, target), id);
        true
    }

    pub(crate) fn webgl_create_framebuffer(&self) -> u32 {
        let mut inner = self.lock();
        let id = inner.webgl.next_framebuffer_id;
        inner.webgl.next_framebuffer_id = inner.webgl.next_framebuffer_id.wrapping_add(1).max(1);
        inner.webgl.framebuffers.insert(
            id,
            WebGlFramebuffer {
                color: None,
                depth_renderbuffer: None,
                stencil_renderbuffer: None,
            },
        );
        id
    }

    pub(crate) fn webgl_delete_framebuffer(&self, id: u32) -> bool {
        let mut inner = self.lock();
        if inner.webgl.framebuffers.remove(&id).is_none() {
            return false;
        }
        if inner.webgl.bound_framebuffer == id {
            inner.webgl.bound_framebuffer = 0;
        }
        true
    }

    pub(crate) fn webgl_bind_framebuffer(&self, id: u32) -> bool {
        let mut inner = self.lock();
        if id != 0 && !inner.webgl.framebuffers.contains_key(&id) {
            return false;
        }
        let _ = flush_native_blend_batch(&mut inner);
        inner.webgl.bound_framebuffer = id;
        true
    }

    pub(crate) fn webgl_create_renderbuffer(&self) -> u32 {
        let mut inner = self.lock();
        let id = inner.webgl.next_renderbuffer_id;
        inner.webgl.next_renderbuffer_id = inner.webgl.next_renderbuffer_id.wrapping_add(1).max(1);
        inner.webgl.renderbuffers.insert(
            id,
            WebGlRenderbuffer {
                width: 0,
                height: 0,
                internal_format: 0,
                depth: Vec::new(),
                stencil: Vec::new(),
            },
        );
        id
    }

    pub(crate) fn webgl_delete_renderbuffer(&self, id: u32) -> bool {
        let mut inner = self.lock();
        if inner.webgl.renderbuffers.remove(&id).is_none() {
            return false;
        }
        if inner.webgl.bound_renderbuffer == id {
            inner.webgl.bound_renderbuffer = 0;
        }
        for framebuffer in inner.webgl.framebuffers.values_mut() {
            if framebuffer.depth_renderbuffer == Some(id) {
                framebuffer.depth_renderbuffer = None;
            }
            if framebuffer.stencil_renderbuffer == Some(id) {
                framebuffer.stencil_renderbuffer = None;
            }
        }
        true
    }

    pub(crate) fn webgl_bind_renderbuffer(&self, id: u32) -> bool {
        let mut inner = self.lock();
        if id != 0 && !inner.webgl.renderbuffers.contains_key(&id) {
            return false;
        }
        inner.webgl.bound_renderbuffer = id;
        true
    }

    pub(crate) fn webgl_renderbuffer_storage(
        &self,
        width: i32,
        height: i32,
        internal_format: u32,
    ) -> bool {
        const DEPTH_COMPONENT16: u32 = 0x81A5;
        const STENCIL_INDEX8: u32 = 0x8D48;
        const DEPTH_STENCIL: u32 = 0x84F9;
        const DEPTH24_STENCIL8: u32 = 0x88F0;
        let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) else {
            return false;
        };
        if !matches!(
            internal_format,
            DEPTH_COMPONENT16 | STENCIL_INDEX8 | DEPTH_STENCIL | DEPTH24_STENCIL8
        ) || width == 0
            || height == 0
            || width > 4096
            || height > 4096
        {
            return false;
        }
        let Some(pixels) = width
            .checked_mul(height)
            .and_then(|pixels| usize::try_from(pixels).ok())
        else {
            return false;
        };
        if pixels > 16 * 1024 * 1024 {
            return false;
        }
        let mut inner = self.lock();
        let renderbuffer_id = inner.webgl.bound_renderbuffer;
        let Some(renderbuffer) = inner.webgl.renderbuffers.get_mut(&renderbuffer_id) else {
            return false;
        };
        renderbuffer.width = width;
        renderbuffer.height = height;
        renderbuffer.internal_format = internal_format;
        renderbuffer.depth = matches!(
            internal_format,
            DEPTH_COMPONENT16 | DEPTH_STENCIL | DEPTH24_STENCIL8
        )
        .then(|| vec![1.0; pixels])
        .unwrap_or_default();
        renderbuffer.stencil = matches!(
            internal_format,
            STENCIL_INDEX8 | DEPTH_STENCIL | DEPTH24_STENCIL8
        )
        .then(|| vec![0; pixels])
        .unwrap_or_default();
        true
    }

    pub(crate) fn webgl_framebuffer_texture_2d(
        &self,
        attachment: u32,
        texture: u32,
        level: i32,
    ) -> bool {
        const COLOR_ATTACHMENT0: u32 = 0x8CE0;
        if attachment != COLOR_ATTACHMENT0 || level < 0 {
            return false;
        }
        let mut inner = self.lock();
        let framebuffer_id = inner.webgl.bound_framebuffer;
        if framebuffer_id == 0 {
            return false;
        }
        if texture != 0
            && !inner
                .webgl
                .textures
                .get(&texture)
                .is_some_and(|texture| texture.levels.contains_key(&(0x0DE1, level)))
        {
            return false;
        }
        let Some(framebuffer) = inner.webgl.framebuffers.get_mut(&framebuffer_id) else {
            return false;
        };
        framebuffer.color = (texture != 0).then_some(WebGlFramebufferColor { texture, level });
        true
    }

    pub(crate) fn webgl_framebuffer_renderbuffer(
        &self,
        attachment: u32,
        renderbuffer: u32,
    ) -> bool {
        const DEPTH_ATTACHMENT: u32 = 0x8D00;
        const STENCIL_ATTACHMENT: u32 = 0x8D20;
        const DEPTH_STENCIL_ATTACHMENT: u32 = 0x821A;
        if !matches!(
            attachment,
            DEPTH_ATTACHMENT | STENCIL_ATTACHMENT | DEPTH_STENCIL_ATTACHMENT
        ) {
            return false;
        }
        let mut inner = self.lock();
        let framebuffer_id = inner.webgl.bound_framebuffer;
        if framebuffer_id == 0 {
            return false;
        }
        if renderbuffer != 0 {
            let Some(source) = inner.webgl.renderbuffers.get(&renderbuffer) else {
                return false;
            };
            let compatible = match attachment {
                DEPTH_ATTACHMENT => !source.depth.is_empty(),
                STENCIL_ATTACHMENT => !source.stencil.is_empty(),
                DEPTH_STENCIL_ATTACHMENT => !source.depth.is_empty() && !source.stencil.is_empty(),
                _ => false,
            };
            if !compatible {
                return false;
            }
        }
        let _ = flush_native_blend_batch(&mut inner);
        let Some(framebuffer) = inner.webgl.framebuffers.get_mut(&framebuffer_id) else {
            return false;
        };
        let target = (renderbuffer != 0).then_some(renderbuffer);
        match attachment {
            DEPTH_ATTACHMENT => framebuffer.depth_renderbuffer = target,
            STENCIL_ATTACHMENT => framebuffer.stencil_renderbuffer = target,
            DEPTH_STENCIL_ATTACHMENT => {
                framebuffer.depth_renderbuffer = target;
                framebuffer.stencil_renderbuffer = target;
            }
            _ => unreachable!("validated framebuffer attachment"),
        }
        true
    }

    pub(crate) fn webgl_check_framebuffer_status(&self) -> u32 {
        const COMPLETE: u32 = 0x8CD5;
        const INCOMPLETE_ATTACHMENT: u32 = 0x8CD6;
        const MISSING_ATTACHMENT: u32 = 0x8CD7;
        const INCOMPLETE_DIMENSIONS: u32 = 0x8CD9;
        let inner = self.lock();
        if inner.webgl.bound_framebuffer == 0 {
            return COMPLETE;
        }
        let Some(framebuffer) = inner.webgl.framebuffers.get(&inner.webgl.bound_framebuffer) else {
            return MISSING_ATTACHMENT;
        };
        if framebuffer.color.is_none()
            && framebuffer.depth_renderbuffer.is_none()
            && framebuffer.stencil_renderbuffer.is_none()
        {
            return MISSING_ATTACHMENT;
        }
        let color_dimensions = if let Some(color) = &framebuffer.color {
            let Some(level) = inner
                .webgl
                .textures
                .get(&color.texture)
                .and_then(|texture| texture.levels.get(&(0x0DE1, color.level)))
            else {
                return INCOMPLETE_ATTACHMENT;
            };
            Some((level.width, level.height))
        } else {
            None
        };
        if let Some(depth_id) = framebuffer.depth_renderbuffer {
            let Some(depth) = inner.webgl.renderbuffers.get(&depth_id) else {
                return INCOMPLETE_ATTACHMENT;
            };
            if depth.width == 0 || depth.height == 0 {
                return INCOMPLETE_ATTACHMENT;
            }
            if let Some((width, height)) = color_dimensions
                && (width != depth.width || height != depth.height)
            {
                return INCOMPLETE_DIMENSIONS;
            }
        }
        if let Some(stencil_id) = framebuffer.stencil_renderbuffer {
            let Some(stencil) = inner.webgl.renderbuffers.get(&stencil_id) else {
                return INCOMPLETE_ATTACHMENT;
            };
            if stencil.width == 0 || stencil.height == 0 || stencil.stencil.is_empty() {
                return INCOMPLETE_ATTACHMENT;
            }
            if let Some((width, height)) = color_dimensions
                && (width != stencil.width || height != stencil.height)
            {
                return INCOMPLETE_DIMENSIONS;
            }
        }
        COMPLETE
    }

    pub(crate) fn webgl_tex_parameter(&self, id: u32, name: u32, value: i32) -> bool {
        const TEXTURE_MIN_FILTER: u32 = 0x2801;
        const TEXTURE_MAG_FILTER: u32 = 0x2800;
        const TEXTURE_WRAP_S: u32 = 0x2802;
        const TEXTURE_WRAP_T: u32 = 0x2803;
        let value = u32::try_from(value).unwrap_or(u32::MAX);
        let valid_filter = matches!(value, 0x2600 | 0x2601 | 0x2700 | 0x2701 | 0x2702 | 0x2703);
        let valid_wrap = matches!(value, 0x2901 | 0x812F | 0x8370);
        let mut inner = self.lock();
        let Some(texture) = inner.webgl.textures.get_mut(&id) else {
            return false;
        };
        match name {
            TEXTURE_MIN_FILTER | TEXTURE_MAG_FILTER if valid_filter => {
                if name == TEXTURE_MIN_FILTER {
                    texture.min_filter = value;
                } else {
                    texture.mag_filter = value;
                }
                true
            }
            TEXTURE_WRAP_S | TEXTURE_WRAP_T if valid_wrap => {
                if name == TEXTURE_WRAP_S {
                    texture.wrap_s = value;
                } else {
                    texture.wrap_t = value;
                }
                true
            }
            _ => false,
        }
    }

    /// Uploads one WebGL 1 `RGBA/UNSIGNED_BYTE` texture level into Rust-owned storage.
    /// Null pixel pointers arrive as an empty vector and produce a zero-filled allocation.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn webgl_tex_image_2d(
        &self,
        id: u32,
        target: u32,
        level: i32,
        internal_format: u32,
        width: i32,
        height: i32,
        border: i32,
        format: u32,
        kind: u32,
        pixels: Vec<u8>,
    ) -> bool {
        const TEXTURE_2D: u32 = 0x0DE1;
        const RGBA: u32 = 0x1908;
        const RGBA8: u32 = 0x8058;
        const RGBA16F: u32 = 0x881A;
        const RGBA32F: u32 = 0x8814;
        const UNSIGNED_BYTE: u32 = 0x1401;
        const HALF_FLOAT: u32 = 0x140B;
        const FLOAT: u32 = 0x1406;
        let cube_face = (0x8515..=0x851A).contains(&target);
        if target != TEXTURE_2D && !cube_face {
            return false;
        }
        let bytes_per_channel = match (internal_format, format, kind) {
            (RGBA | RGBA8, RGBA, UNSIGNED_BYTE) => 1,
            (RGBA16F, RGBA, HALF_FLOAT) => 2,
            (RGBA32F, RGBA, FLOAT) => 4,
            _ => return false,
        };
        if level < 0 || border != 0 {
            return false;
        }
        let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) else {
            return false;
        };
        // A single upload is bounded to 64 MiB. This is also the largest target supported by
        // the current software color surface.
        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return false;
        }
        let Some(pixel_count) = width
            .checked_mul(height)
            .and_then(|pixels| usize::try_from(pixels).ok())
        else {
            return false;
        };
        let Some(expected) = pixel_count.checked_mul(4) else {
            return false;
        };
        if expected > 64 * 1024 * 1024 {
            return false;
        }
        let encoded = if pixels.is_empty() {
            vec![0; expected]
        } else {
            let Some(input_bytes) = pixel_count
                .checked_mul(4)
                .and_then(|components| components.checked_mul(bytes_per_channel))
            else {
                return false;
            };
            if pixels.len() != input_bytes {
                return false;
            }
            if bytes_per_channel == 1 {
                pixels
            } else {
                let mut encoded = Vec::with_capacity(expected);
                for component in pixels.as_chunks::<4>().0 {
                    let value = if bytes_per_channel == 2 {
                        f16_to_f32(u16::from_le_bytes([component[0], component[1]]))
                    } else {
                        f32::from_le_bytes([component[0], component[1], component[2], component[3]])
                    };
                    // The clamp proves the rounded value is within 0..=255 before conversion.
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let byte = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
                    encoded.push(byte);
                }
                encoded
            }
        };
        let mut inner = self.lock();
        let Some(texture) = inner.webgl.textures.get_mut(&id) else {
            return false;
        };
        texture.levels.insert(
            (target, level),
            WebGlTextureLevel {
                width,
                height,
                internal_format,
                format,
                kind,
                pixels: encoded,
            },
        );
        true
    }

    /// Allocates immutable WebGL2 texture storage. The current software color
    /// surface stores target contents as RGBA8; higher-precision formats retain
    /// their declared metadata so render-target creation can proceed while the
    /// numeric precision gap remains observable.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn webgl_tex_storage_2d(
        &self,
        id: u32,
        target: u32,
        levels: i32,
        internal_format: u32,
        width: i32,
        height: i32,
    ) -> bool {
        const TEXTURE_2D: u32 = 0x0DE1;
        if target != TEXTURE_2D || levels <= 0 {
            return false;
        }
        let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) else {
            return false;
        };
        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return false;
        }
        let Some(bytes) = width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(4))
            .and_then(|bytes| usize::try_from(bytes).ok())
        else {
            return false;
        };
        if bytes > 64 * 1024 * 1024 {
            return false;
        }
        let mut inner = self.lock();
        let Some(texture) = inner.webgl.textures.get_mut(&id) else {
            return false;
        };
        texture.levels.insert(
            (TEXTURE_2D, 0),
            WebGlTextureLevel {
                width,
                height,
                internal_format,
                format: 0x1908,
                kind: 0x1401,
                pixels: vec![0; bytes],
            },
        );
        true
    }

    pub(crate) fn webgl_texture_level_info(
        &self,
        id: u32,
        target: u32,
        level: i32,
    ) -> Option<Vec<i64>> {
        let inner = self.lock();
        let texture = inner.webgl.textures.get(&id)?;
        let level = texture.levels.get(&(target, level))?;
        Some(vec![
            i64::from(level.width),
            i64::from(level.height),
            i64::from(level.internal_format),
            i64::from(level.format),
            i64::from(level.kind),
            i64::try_from(level.pixels.len()).ok()?,
        ])
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn webgl_tex_sub_image_2d(
        &self,
        id: u32,
        target: u32,
        level: i32,
        x_offset: i32,
        y_offset: i32,
        width: i32,
        height: i32,
        format: u32,
        kind: u32,
        pixels: &[u8],
    ) -> bool {
        let (Ok(x_offset), Ok(y_offset), Ok(width), Ok(height)) = (
            u32::try_from(x_offset),
            u32::try_from(y_offset),
            u32::try_from(width),
            u32::try_from(height),
        ) else {
            return false;
        };
        if format != 0x1908 || kind != 0x1401 || width == 0 || height == 0 {
            return false;
        }
        let Some(expected) = width
            .checked_mul(height)
            .and_then(|count| count.checked_mul(4))
            .and_then(|bytes| usize::try_from(bytes).ok())
        else {
            return false;
        };
        if pixels.len() != expected {
            return false;
        }
        let mut inner = self.lock();
        let Some(texture_level) = inner
            .webgl
            .textures
            .get_mut(&id)
            .and_then(|texture| texture.levels.get_mut(&(target, level)))
        else {
            return false;
        };
        let Some(right) = x_offset.checked_add(width) else {
            return false;
        };
        let Some(top) = y_offset.checked_add(height) else {
            return false;
        };
        if right > texture_level.width || top > texture_level.height {
            return false;
        }
        let source_stride = width as usize * 4;
        let destination_stride = texture_level.width as usize * 4;
        for row in 0..height as usize {
            let source = row * source_stride;
            let destination =
                (y_offset as usize + row) * destination_stride + x_offset as usize * 4;
            texture_level.pixels[destination..destination + source_stride]
                .copy_from_slice(&pixels[source..source + source_stride]);
        }
        true
    }

    pub(crate) fn webgl_texture_level_pixels(&self, id: u32, target: u32, level: i32) -> Vec<u8> {
        self.lock()
            .webgl
            .textures
            .get(&id)
            .and_then(|texture| texture.levels.get(&(target, level)))
            .map_or_else(Vec::new, |level| level.pixels.clone())
    }

    pub(crate) fn webgl_generate_mipmap(&self, id: u32, target: u32) -> bool {
        let faces: Vec<u32> = match target {
            0x0DE1 => vec![0x0DE1],
            0x8513 => (0x8515..=0x851A).collect(),
            _ => return false,
        };
        let mut inner = self.lock();
        let mut generated = Vec::new();
        {
            let Some(texture) = inner.webgl.textures.get(&id) else {
                return false;
            };
            for face in &faces {
                let Some(base) = texture.levels.get(&(*face, 0)).cloned() else {
                    return false;
                };
                if !base.width.is_power_of_two() || !base.height.is_power_of_two() {
                    return false;
                }
                let mut previous = base;
                let mut level = 1_i32;
                while previous.width > 1 || previous.height > 1 {
                    let next = downsample_mipmap(&previous);
                    generated.push((*face, level, next.clone()));
                    previous = next;
                    level = level.saturating_add(1);
                }
            }
        }
        let Some(texture) = inner.webgl.textures.get_mut(&id) else {
            return false;
        };
        for face in faces {
            texture.levels.retain(|(existing_face, existing_level), _| {
                *existing_face != face || *existing_level == 0
            });
        }
        for (face, level, data) in generated {
            texture.levels.insert((face, level), data);
        }
        true
    }

    pub(crate) fn webgl_glsl_compile(
        &self,
        existing_id: u32,
        shader_type: u32,
        source: &str,
    ) -> (u32, bool, String) {
        let Some(stage) = (match shader_type {
            0x8B31 => Some(ShaderStage::Vertex),
            0x8B30 => Some(ShaderStage::Fragment),
            _ => None,
        }) else {
            return (existing_id, false, "invalid shader type".to_owned());
        };
        let id = if existing_id == 0 {
            let mut inner = self.lock();
            let id = inner.webgl.next_shader_id;
            inner.webgl.next_shader_id = inner.webgl.next_shader_id.wrapping_add(1).max(1);
            id
        } else {
            existing_id
        };
        match GlslShader::compile(stage, source) {
            Ok(shader) => {
                self.lock().webgl.shaders.insert(
                    id,
                    WebGlShaderObject {
                        compiled: Some(shader),
                    },
                );
                (id, true, String::new())
            }
            Err(error) => {
                let log = error.to_string();
                if std::env::var_os("RW_GLSL_TRACE").is_some() {
                    eprintln!("GLSL compile failed for stage 0x{shader_type:04x}: {log}\n{source}");
                }
                self.lock()
                    .webgl
                    .shaders
                    .insert(id, WebGlShaderObject { compiled: None });
                (id, false, log)
            }
        }
    }

    pub(crate) fn webgl_glsl_delete_shader(&self, id: u32) -> bool {
        self.lock().webgl.shaders.remove(&id).is_some()
    }

    pub(crate) fn webgl_glsl_link(
        &self,
        vertex_id: u32,
        fragment_id: u32,
        names: &[String],
        locations: &[u32],
    ) -> (bool, u32, String, String) {
        let bindings = names
            .iter()
            .cloned()
            .zip(locations.iter().copied())
            .collect::<Vec<_>>();
        let linked = {
            let inner = self.lock();
            let vertex = inner
                .webgl
                .shaders
                .get(&vertex_id)
                .and_then(|shader| shader.compiled.as_ref());
            let fragment = inner
                .webgl
                .shaders
                .get(&fragment_id)
                .and_then(|shader| shader.compiled.as_ref());
            match (vertex, fragment) {
                (Some(vertex), Some(fragment)) => GlslProgram::link(vertex, fragment, &bindings),
                _ => Err(renderweave_glsl::ShaderError::Link(
                    "vertex and fragment shaders must both compile before link".to_owned(),
                )),
            }
        };
        let program = match linked {
            Ok(program) => program,
            Err(error) => return (false, 0, error.to_string(), String::new()),
        };
        let reflection = serde_json::json!({
            "attributes": program.attributes().iter().map(|attribute| serde_json::json!({
                "name": attribute.name,
                "location": attribute.location,
                "type": attribute.kind.code(),
            })).collect::<Vec<_>>(),
            "uniforms": program.uniforms().iter().map(|uniform| {
                let array_length = uniform.kind.array_length();
                serde_json::json!({
                    "name": if array_length.is_some() {
                        format!("{}[0]", uniform.name)
                    } else {
                        uniform.name.clone()
                    },
                    "type": uniform.kind.code(),
                    "size": array_length.unwrap_or(1),
                })
            }).collect::<Vec<_>>(),
        })
        .to_string();
        let mut inner = self.lock();
        let id = inner.webgl.next_program_id;
        inner.webgl.next_program_id = inner.webgl.next_program_id.wrapping_add(1).max(1);
        inner.webgl.programs.insert(id, program);
        (true, id, String::new(), reflection)
    }

    pub(crate) fn webgl_glsl_delete_program(&self, id: u32) -> bool {
        self.lock().webgl.programs.remove(&id).is_some()
    }

    pub(crate) fn webgl_glsl_uniform(
        &self,
        program_id: u32,
        location: i32,
        kind: u32,
        values: &[f32],
    ) -> bool {
        let Ok(location) = usize::try_from(location) else {
            return false;
        };
        let Some(value) = glsl_uniform_value(kind, values) else {
            return false;
        };
        let mut inner = self.lock();
        let Some(program) = inner.webgl.programs.get_mut(&program_id) else {
            return false;
        };
        program.set_uniform(location, value).is_ok()
    }

    /// Executes a linked Rust GLSL program and rasterizes `GL_TRIANGLES`, strips or fans.
    /// Arguments are `[mode, first, count, index_type, index_offset, index_buffer_id]`.
    #[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
    pub(crate) fn webgl_glsl_draw(&self, program_id: u32, arguments: &[i64]) -> bool {
        if arguments.len() != 6 {
            trace_glsl_draw_failure("invalid argument vector");
            return false;
        }
        let Ok(mode) = u32::try_from(arguments[0]) else {
            return false;
        };
        let Ok(first) = usize::try_from(arguments[1]) else {
            return false;
        };
        let Ok(count) = usize::try_from(arguments[2]) else {
            return false;
        };
        let Ok(index_type) = u32::try_from(arguments[3]) else {
            return false;
        };
        let Ok(index_offset) = usize::try_from(arguments[4]) else {
            return false;
        };
        let Ok(index_buffer_id) = u32::try_from(arguments[5]) else {
            trace_glsl_draw_failure("invalid index buffer identifier");
            return false;
        };
        let mut inner = self.lock();
        let (target_width, target_height) = if inner.webgl.bound_framebuffer == 0 {
            (inner.width, inner.height)
        } else {
            let Some(dimensions) = framebuffer_color_dimensions(&inner.webgl) else {
                trace_glsl_draw_failure("framebuffer has no color dimensions");
                return false;
            };
            dimensions
        };
        let vertex_indices = if index_type == 0 {
            match mode {
                0x0004 => (first..first.saturating_add(count)).collect::<Vec<_>>(),
                0x0005 if count >= 3 => (0..count - 2)
                    .flat_map(|step| [first + step, first + step + 1, first + step + 2])
                    .collect(),
                0x0006 if count >= 3 => (0..count - 2)
                    .flat_map(|step| [first, first + step + 1, first + step + 2])
                    .collect(),
                _ => return false,
            }
        } else {
            if mode != 0x0004 || count < 3 {
                trace_glsl_draw_failure("unsupported indexed primitive");
                return false;
            }
            let element_size = match index_type {
                0x1401 => 1,
                0x1403 => 2,
                _ => {
                    trace_glsl_draw_failure("unsupported index type");
                    return false;
                }
            };
            let Some(indices) = inner.webgl.buffers.get(&index_buffer_id) else {
                trace_glsl_draw_failure("index buffer does not exist");
                return false;
            };
            if count
                .checked_mul(element_size)
                .and_then(|bytes| index_offset.checked_add(bytes))
                .is_none_or(|end| end > indices.len())
            {
                trace_glsl_draw_failure("index range exceeds buffer");
                return false;
            }
            let mut result = Vec::with_capacity(count);
            for item in 0..count {
                let byte = index_offset + item * element_size;
                result.push(if element_size == 2 {
                    usize::from(u16::from_le_bytes([indices[byte], indices[byte + 1]]))
                } else {
                    usize::from(indices[byte])
                });
            }
            result
        };
        if vertex_indices.is_empty() {
            return true;
        }
        inner.adapter_diagnostics.attempted_glsl_draws = inner
            .adapter_diagnostics
            .attempted_glsl_draws
            .saturating_add(1);
        if inner.gpu_blend.batch.is_some()
            && !gpu_native_composite_state_admission(&inner.webgl, target_width, target_height)
        {
            let _ = flush_native_blend_batch(&mut inner);
        }
        let native_destination = if inner.gpu_blend.batch.is_some() {
            None
        } else {
            gpu_native_composite_destination(&inner)
        };
        let fragment_output = {
            let CanvasInner {
                webgl: state,
                gpu_blend,
                adapter_diagnostics: adapter,
                ..
            } = &mut *inner;
            let Some(program) = state.programs.get(&program_id) else {
                trace_glsl_draw_failure(&format!("program {program_id} does not exist"));
                return false;
            };
            let mut vertices = Vec::with_capacity(vertex_indices.len());
            for vertex in vertex_indices {
                let mut attributes = HashMap::new();
                for attribute in program.attributes() {
                    let Some(slot) = state.attributes.get(attribute.location as usize) else {
                        trace_glsl_draw_failure(&format!(
                            "attribute {} has invalid location {}",
                            attribute.name, attribute.location
                        ));
                        return false;
                    };
                    let expected = attribute.kind.component_count();
                    let Some(values) = read_webgl_attribute(slot, state, vertex, expected) else {
                        trace_glsl_draw_failure(&format!(
                            "attribute {} could not read vertex {} (location {})",
                            attribute.name, vertex, attribute.location
                        ));
                        return false;
                    };
                    attributes.insert(attribute.name.clone(), values);
                }
                let output = match program.execute_vertex_output(&attributes) {
                    Ok(output) => output,
                    Err(error) => {
                        trace_glsl_draw_failure(&format!("vertex execution failed: {error}"));
                        return false;
                    }
                };
                let clip = output.clip_position;
                if !clip.iter().all(|value| value.is_finite()) || clip[3].abs() < f32::EPSILON {
                    trace_glsl_draw_failure(&format!(
                        "vertex {vertex} produced invalid clip position {clip:?}"
                    ));
                    return false;
                }
                vertices.push(GlslVertex {
                    clip_position: clip,
                    screen: webgl_viewport_position(
                        state.viewport,
                        target_height,
                        clip[0] / clip[3],
                        clip[1] / clip[3],
                    ),
                    ndc: [clip[0] / clip[3], clip[1] / clip[3]],
                    depth: (clip[2] / clip[3] * 0.5 + 0.5).clamp(0.0, 1.0),
                    clip_w: clip[3],
                    varyings: output.varyings.into_iter().collect(),
                });
            }
            let textures = build_glsl_textures(state, program);
            match collect_glsl_fragments(
                state,
                program,
                &textures,
                &vertices,
                target_width,
                target_height,
                native_destination.as_deref(),
                gpu_blend,
                adapter,
            ) {
                Ok(writes) => writes,
                Err(error) => {
                    trace_glsl_draw_failure(&format!("fragment collection failed: {error}"));
                    return false;
                }
            }
        };
        if std::env::var_os("RW_GLSL_TRACE").is_some() {
            match &fragment_output {
                GlslRenderOutput::Fragments(writes) => {
                    eprintln!("GLSL fragment writes={}", writes.len());
                }
                GlslRenderOutput::FlushThenFragments(writes) => {
                    eprintln!("GLSL flush-before fragment writes={}", writes.len());
                }
                GlslRenderOutput::Gpu(frame, _) => {
                    eprintln!("GLSL GPU frame={}x{}", frame.width(), frame.height());
                }
                GlslRenderOutput::CompositedGpu(frame) => {
                    eprintln!(
                        "GLSL GPU composited frame={}x{}",
                        frame.width(),
                        frame.height()
                    );
                }
                GlslRenderOutput::DeferredGpu => {
                    eprintln!("GLSL GPU draw deferred to resident composite target");
                }
            }
        }
        match fragment_output {
            GlslRenderOutput::Fragments(fragment_writes) => {
                if inner.webgl.bound_framebuffer == 0 {
                    apply_glsl_fragment_writes(&mut inner, &fragment_writes);
                } else if !apply_framebuffer_fragment_writes(&mut inner, &fragment_writes) {
                    return false;
                }
            }
            GlslRenderOutput::FlushThenFragments(fragment_writes) => {
                if !flush_native_blend_batch(&mut inner) {
                    return false;
                }
                if inner.webgl.bound_framebuffer == 0 {
                    apply_glsl_fragment_writes(&mut inner, &fragment_writes);
                } else if !apply_framebuffer_fragment_writes(&mut inner, &fragment_writes) {
                    return false;
                }
            }
            GlslRenderOutput::Gpu(frame, front) => {
                if inner.webgl.bound_framebuffer == 0 {
                    apply_gpu_frame(&mut inner, &frame, front);
                } else if !apply_gpu_frame_to_framebuffer(&mut inner, &frame, front) {
                    return false;
                }
            }
            GlslRenderOutput::CompositedGpu(frame) => {
                if !apply_composited_gpu_frame(&mut inner, &frame) {
                    return false;
                }
                if !apply_composited_gpu_depth(&mut inner, &frame) {
                    return false;
                }
                if !frame.stencil().is_empty() && !apply_composited_gpu_stencil(&mut inner, &frame)
                {
                    return false;
                }
            }
            GlslRenderOutput::DeferredGpu => {}
        }
        true
    }

    pub(crate) fn webgl_create_buffer(&self) -> u32 {
        let mut inner = self.lock();
        let id = inner.webgl.next_buffer_id;
        inner.webgl.next_buffer_id = inner.webgl.next_buffer_id.wrapping_add(1).max(1);
        inner.webgl.buffers.insert(id, Vec::new());
        id
    }

    pub(crate) fn webgl_delete_buffer(&self, id: u32) -> bool {
        self.lock().webgl.buffers.remove(&id).is_some()
    }

    pub(crate) fn webgl_buffer_data(&self, id: u32, data: Vec<u8>) -> bool {
        if data.len() > 256 * 1024 * 1024 {
            return false;
        }
        let mut inner = self.lock();
        let Some(buffer) = inner.webgl.buffers.get_mut(&id) else {
            return false;
        };
        *buffer = data;
        true
    }

    pub(crate) fn webgl_buffer_sub_data(&self, id: u32, offset: usize, data: &[u8]) -> bool {
        let mut inner = self.lock();
        let Some(buffer) = inner.webgl.buffers.get_mut(&id) else {
            return false;
        };
        let Some(end) = offset.checked_add(data.len()) else {
            return false;
        };
        if end > buffer.len() {
            return false;
        }
        buffer[offset..end].copy_from_slice(data);
        true
    }

    pub(crate) fn webgl_buffer_size(&self, id: u32) -> Option<usize> {
        self.lock().webgl.buffers.get(&id).map(Vec::len)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn webgl_vertex_attrib_pointer(
        &self,
        index: i32,
        size: i32,
        kind: u32,
        normalized: bool,
        stride: i32,
        offset: i32,
        buffer: Option<u32>,
    ) -> bool {
        let Ok(index) = usize::try_from(index) else {
            return false;
        };
        let Ok(size) = u8::try_from(size) else {
            return false;
        };
        let (Ok(stride), Ok(offset)) = (usize::try_from(stride), usize::try_from(offset)) else {
            return false;
        };
        if index >= 16 || !(1..=4).contains(&size) || !matches!(kind, 0x1400..=0x1406) {
            return false;
        }
        let mut inner = self.lock();
        if buffer.is_some_and(|id| !inner.webgl.buffers.contains_key(&id)) {
            return false;
        }
        inner.webgl.attributes[index] = WebGlAttribute {
            enabled: inner.webgl.attributes[index].enabled,
            buffer,
            size,
            kind,
            normalized,
            stride,
            offset,
            constant: inner.webgl.attributes[index].constant,
        };
        true
    }

    pub(crate) fn webgl_enable_vertex_attrib(&self, index: i32, enabled: bool) -> bool {
        let Ok(index) = usize::try_from(index) else {
            return false;
        };
        let mut inner = self.lock();
        let Some(attribute) = inner.webgl.attributes.get_mut(index) else {
            return false;
        };
        attribute.enabled = enabled;
        true
    }

    pub(crate) fn webgl_vertex_attrib_constant(&self, index: i32, value: [f32; 4]) -> bool {
        let Ok(index) = usize::try_from(index) else {
            return false;
        };
        if value.iter().any(|component| !component.is_finite()) {
            return false;
        }
        let mut inner = self.lock();
        let Some(attribute) = inner.webgl.attributes.get_mut(index) else {
            return false;
        };
        attribute.constant = value;
        true
    }

    pub(crate) fn webgl_uniform4f(&self, location: i32, value: [f32; 4]) -> bool {
        if value.iter().any(|component| !component.is_finite()) {
            return false;
        }
        self.lock().webgl.uniforms.insert(location, value);
        true
    }

    pub(crate) fn webgl_uniform_matrix4fv(&self, location: i32, value: &[f32; 16]) -> bool {
        if value.iter().any(|component| !component.is_finite()) {
            return false;
        }
        self.lock().webgl.matrices.insert(location, *value);
        true
    }

    /// Minimal shader-pipeline slice: `GL_TRIANGLES`, float vec2 position attributes,
    /// optional vec2 uniform offset and a unary vec4 fragment color uniform.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        clippy::cast_precision_loss
    )]
    pub(crate) fn webgl_draw_simple_triangles(
        &self,
        position_attribute: i32,
        offset_uniform: i32,
        color_uniform: i32,
        literal_color: [f32; 4],
        matrix_uniform: i32,
        first: i32,
        count: i32,
    ) -> bool {
        let Ok(attribute_index) = usize::try_from(position_attribute) else {
            return false;
        };
        let (Ok(first), Ok(count)) = (usize::try_from(first), usize::try_from(count)) else {
            return false;
        };
        if count < 3 || first.checked_add(count).is_none() {
            return false;
        }
        let mut inner = self.lock();
        let attribute = inner.webgl.attributes.get(attribute_index).cloned();
        let Some(attribute) = attribute else {
            return false;
        };
        let Some(buffer_id) = attribute.buffer else {
            return false;
        };
        if !attribute.enabled || attribute.size < 2 {
            return false;
        }
        let Some(buffer) = inner.webgl.buffers.get(&buffer_id) else {
            return false;
        };
        let stride = if attribute.stride == 0 {
            webgl_component_size(attribute.kind) * usize::from(attribute.size)
        } else {
            attribute.stride
        };
        let offset = inner
            .webgl
            .uniforms
            .get(&offset_uniform)
            .copied()
            .unwrap_or([0.0, 0.0, 0.0, 0.0]);
        let color = inner
            .webgl
            .uniforms
            .get(&color_uniform)
            .copied()
            .unwrap_or(literal_color);
        let matrix = inner.webgl.matrices.get(&matrix_uniform).copied();
        if color.iter().any(|component| !component.is_finite()) {
            return false;
        }
        let mut vertices = Vec::with_capacity(count);
        for vertex in first..first + count {
            let start = vertex
                .checked_mul(stride)
                .and_then(|base| base.checked_add(attribute.offset));
            let Some(start) = start else {
                return false;
            };
            let component_size = webgl_component_size(attribute.kind);
            if start + component_size * 2 > buffer.len() {
                return false;
            }
            let Some(raw_x) =
                webgl_read_component(buffer, start, attribute.kind, attribute.normalized)
            else {
                return false;
            };
            let Some(raw_y) = webgl_read_component(
                buffer,
                start + component_size,
                attribute.kind,
                attribute.normalized,
            ) else {
                return false;
            };
            let x = raw_x + offset[0];
            let y = raw_y + offset[1];
            let Some((x, y)) = webgl_clip_position(matrix.as_ref(), x, y) else {
                return false;
            };
            vertices.push(webgl_viewport_position(
                inner.webgl.viewport,
                inner.height,
                x,
                y,
            ));
        }
        let mut paint = Paint::default();
        let alpha = channel_from_unit(color[3]);
        paint.set_color_rgba8(
            channel_from_unit(color[0]),
            channel_from_unit(color[1]),
            channel_from_unit(color[2]),
            alpha,
        );
        paint.blend_mode = if inner.webgl.blend_enabled {
            legacy_webgl_blend_mode(inner.webgl.blend)
        } else {
            BlendMode::Source
        };
        paint.anti_alias = true;
        let scissor = inner.webgl_scissor_mask();
        let original = (inner.webgl.color_mask != [true; 4]).then(|| inner.pixmap.clone());
        let mut changed = false;
        for triangle in vertices.as_chunks::<3>().0 {
            let mut builder = PathBuilder::new();
            builder.move_to(triangle[0].0, triangle[0].1);
            builder.line_to(triangle[1].0, triangle[1].1);
            builder.line_to(triangle[2].0, triangle[2].1);
            builder.close();
            let Some(path) = builder.finish() else {
                continue;
            };
            inner.pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                scissor.as_ref(),
            );
            changed = true;
        }
        if changed {
            if let Some(original) = original.as_ref() {
                inner.apply_webgl_color_mask(original);
            }
            inner.touch();
        }
        true
    }

    /// Minimal indexed companion to `webgl_draw_simple_triangles`.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        clippy::cast_precision_loss
    )]
    pub(crate) fn webgl_draw_simple_elements(
        &self,
        position_attribute: i32,
        offset_uniform: i32,
        color_uniform: i32,
        literal_color: [f32; 4],
        matrix_uniform: i32,
        index_kind: u32,
        count: i32,
        index_offset: i32,
        index_buffer: u32,
    ) -> bool {
        let Ok(attribute_index) = usize::try_from(position_attribute) else {
            return false;
        };
        let (Ok(count), Ok(index_offset)) = (usize::try_from(count), usize::try_from(index_offset))
        else {
            return false;
        };
        if count < 3 || !matches!(index_kind, 0x1401 | 0x1403) {
            return false;
        }
        let mut inner = self.lock();
        let Some(attribute) = inner.webgl.attributes.get(attribute_index).cloned() else {
            return false;
        };
        let Some(position_buffer_id) = attribute.buffer else {
            return false;
        };
        if !attribute.enabled || attribute.size < 2 {
            return false;
        }
        let Some(position_buffer) = inner.webgl.buffers.get(&position_buffer_id).cloned() else {
            return false;
        };
        let Some(indices) = inner.webgl.buffers.get(&index_buffer).cloned() else {
            return false;
        };
        let element_size = if index_kind == 0x1403 { 2 } else { 1 };
        let Some(index_bytes) = count.checked_mul(element_size) else {
            return false;
        };
        if index_offset
            .checked_add(index_bytes)
            .is_none_or(|end| end > indices.len())
        {
            return false;
        }
        let stride = if attribute.stride == 0 {
            webgl_component_size(attribute.kind) * usize::from(attribute.size)
        } else {
            attribute.stride
        };
        let offset = inner
            .webgl
            .uniforms
            .get(&offset_uniform)
            .copied()
            .unwrap_or([0.0; 4]);
        let color = inner
            .webgl
            .uniforms
            .get(&color_uniform)
            .copied()
            .unwrap_or(literal_color);
        let matrix = inner.webgl.matrices.get(&matrix_uniform).copied();
        let mut positions = Vec::with_capacity(count);
        for item in 0..count {
            let byte = index_offset + item * element_size;
            let vertex = if element_size == 2 {
                usize::from(u16::from_le_bytes([indices[byte], indices[byte + 1]]))
            } else {
                usize::from(indices[byte])
            };
            let Some(start) = vertex
                .checked_mul(stride)
                .and_then(|base| base.checked_add(attribute.offset))
            else {
                return false;
            };
            let component_size = webgl_component_size(attribute.kind);
            if start + component_size * 2 > position_buffer.len() {
                return false;
            }
            let Some(raw_x) = webgl_read_component(
                &position_buffer,
                start,
                attribute.kind,
                attribute.normalized,
            ) else {
                return false;
            };
            let Some(raw_y) = webgl_read_component(
                &position_buffer,
                start + component_size,
                attribute.kind,
                attribute.normalized,
            ) else {
                return false;
            };
            let x = raw_x + offset[0];
            let y = raw_y + offset[1];
            let Some((x, y)) = webgl_clip_position(matrix.as_ref(), x, y) else {
                return false;
            };
            positions.push(webgl_viewport_position(
                inner.webgl.viewport,
                inner.height,
                x,
                y,
            ));
        }
        let mut paint = Paint::default();
        paint.set_color_rgba8(
            channel_from_unit(color[0]),
            channel_from_unit(color[1]),
            channel_from_unit(color[2]),
            channel_from_unit(color[3]),
        );
        paint.blend_mode = if inner.webgl.blend_enabled {
            legacy_webgl_blend_mode(inner.webgl.blend)
        } else {
            BlendMode::Source
        };
        paint.anti_alias = true;
        let scissor = inner.webgl_scissor_mask();
        let original = (inner.webgl.color_mask != [true; 4]).then(|| inner.pixmap.clone());
        for triangle in positions.as_chunks::<3>().0 {
            let mut builder = PathBuilder::new();
            builder.move_to(triangle[0].0, triangle[0].1);
            builder.line_to(triangle[1].0, triangle[1].1);
            builder.line_to(triangle[2].0, triangle[2].1);
            builder.close();
            if let Some(path) = builder.finish() {
                inner.pixmap.fill_path(
                    &path,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    scissor.as_ref(),
                );
            }
        }
        if let Some(original) = original.as_ref() {
            inner.apply_webgl_color_mask(original);
        }
        inner.touch();
        true
    }

    /// WebGL `readPixels`: bottom-left coordinates, straight RGBA bytes.
    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn webgl_read_pixels(&self, x: i32, y: i32, width: i32, height: i32) -> Vec<u8> {
        if x < 0 || y < 0 || width <= 0 || height <= 0 {
            return Vec::new();
        }
        let Ok(width) = usize::try_from(width) else {
            return Vec::new();
        };
        let Ok(height) = usize::try_from(height) else {
            return Vec::new();
        };
        let Ok(x) = usize::try_from(x) else {
            return Vec::new();
        };
        let Ok(y) = usize::try_from(y) else {
            return Vec::new();
        };
        let mut inner = self.lock();
        let _ = flush_native_blend_batch(&mut inner);
        if inner.webgl.bound_framebuffer != 0 {
            return read_webgl_framebuffer_pixels(&inner, x, y, width, height);
        }
        let canvas_width = usize::try_from(inner.width).unwrap_or(0);
        let canvas_height = usize::try_from(inner.height).unwrap_or(0);
        if x.checked_add(width).is_none_or(|edge| edge > canvas_width)
            || y.checked_add(height)
                .is_none_or(|edge| edge > canvas_height)
        {
            return Vec::new();
        }
        let mut output = vec![0_u8; width * height * 4];
        for row in 0..height {
            let top_y = canvas_height - 1 - (y + row);
            for column in 0..width {
                let Some(pixel) = inner.pixmap.pixel((x + column) as u32, top_y as u32) else {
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

    pub(crate) fn set_fill_style(&self, value: &str) -> bool {
        let Some(color) = parse_color(value) else {
            return false;
        };
        let mut inner = self.lock();
        inner.state.fill = PaintStyle::Solid(color);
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
        inner.state.stroke = PaintStyle::Solid(color);
        value.clone_into(&mut inner.stroke_style);
        true
    }

    pub(crate) fn stroke_style(&self) -> String {
        self.lock().stroke_style.clone()
    }

    pub(crate) fn create_linear_gradient(
        &self,
        start_x: f32,
        start_y: f32,
        end_x: f32,
        end_y: f32,
    ) -> i64 {
        let mut inner = self.lock();
        let id = inner.next_gradient_id;
        inner.next_gradient_id = inner.next_gradient_id.wrapping_add(1).max(1);
        inner.gradients.insert(
            id,
            CanvasGradient {
                kind: GradientKind::Linear {
                    start: (start_x, start_y),
                    end: (end_x, end_y),
                },
                stops: Vec::new(),
            },
        );
        i64::from(id)
    }

    pub(crate) fn create_radial_gradient(
        &self,
        start_x: f32,
        start_y: f32,
        start_radius: f32,
        end_x: f32,
        end_y: f32,
        end_radius: f32,
    ) -> i64 {
        let mut inner = self.lock();
        let id = inner.next_gradient_id;
        inner.next_gradient_id = inner.next_gradient_id.wrapping_add(1).max(1);
        inner.gradients.insert(
            id,
            CanvasGradient {
                kind: GradientKind::Radial {
                    start: (start_x, start_y),
                    start_radius: start_radius.max(0.0),
                    end: (end_x, end_y),
                    end_radius: end_radius.max(0.0),
                },
                stops: Vec::new(),
            },
        );
        i64::from(id)
    }

    pub(crate) fn create_conic_gradient(&self, start_angle: f32, x: f32, y: f32) -> i64 {
        if !start_angle.is_finite() || !x.is_finite() || !y.is_finite() {
            return -1;
        }
        let mut inner = self.lock();
        let id = inner.next_gradient_id;
        inner.next_gradient_id = inner.next_gradient_id.wrapping_add(1).max(1);
        inner.gradients.insert(
            id,
            CanvasGradient {
                kind: GradientKind::Conic {
                    start_angle,
                    center: (x, y),
                },
                stops: Vec::new(),
            },
        );
        i64::from(id)
    }

    /// Returns 0 on success, 1 for an invalid stop offset, 2 for an invalid color.
    pub(crate) fn add_gradient_stop(&self, gradient: u32, offset: f32, color: &str) -> u8 {
        if !offset.is_finite() || !(0.0..=1.0).contains(&offset) {
            return 1;
        }
        let Some(color) = parse_color(color) else {
            return 2;
        };
        let mut inner = self.lock();
        let Some(target) = inner.gradients.get_mut(&gradient) else {
            return 3;
        };
        target.stops.push((offset, color));
        0
    }

    pub(crate) fn create_pattern_from_canvas(&self, source: &Self, repetition: &str) -> i64 {
        source.note_paint_observation();
        if !matches!(repetition, "repeat" | "repeat-x" | "repeat-y" | "no-repeat") {
            return -2;
        }
        let (width, height, pixels) = source.snapshot();
        self.create_pattern_from_premultiplied(width, height, pixels.0.clone(), repetition)
    }

    pub(crate) fn create_pattern_from_premultiplied(
        &self,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        repetition: &str,
    ) -> i64 {
        self.note_paint_observation();
        let repetition = match repetition {
            "repeat" => CanvasPatternRepetition::Repeat,
            "repeat-x" => CanvasPatternRepetition::RepeatX,
            "repeat-y" => CanvasPatternRepetition::RepeatY,
            "no-repeat" => CanvasPatternRepetition::NoRepeat,
            _ => return -2,
        };
        let Some(size) = IntSize::from_wh(width, height) else {
            return -1;
        };
        let Some(pixmap) = Pixmap::from_vec(pixels, size) else {
            return -1;
        };
        let mut inner = self.lock();
        let id = inner.next_pattern_id;
        inner.next_pattern_id = inner.next_pattern_id.wrapping_add(1).max(1);
        inner.patterns.insert(
            id,
            CanvasPattern {
                source: pixmap,
                tile: None,
                transform: Transform::identity(),
                repetition,
                prepared_for: None,
            },
        );
        i64::from(id)
    }

    pub(crate) fn set_pattern_transform(&self, pattern: u32, matrix: [f32; 6]) -> bool {
        if matrix.iter().any(|value| !value.is_finite()) {
            return false;
        }
        let mut inner = self.lock();
        let Some(target) = inner.patterns.get_mut(&pattern) else {
            return false;
        };
        target.transform = Transform::from_row(
            matrix[0], matrix[1], matrix[2], matrix[3], matrix[4], matrix[5],
        );
        target.prepared_for = None;
        true
    }

    pub(crate) fn set_fill_gradient(&self, gradient: u32) -> bool {
        let mut inner = self.lock();
        if !inner.gradients.contains_key(&gradient) {
            return false;
        }
        inner.state.fill = PaintStyle::Gradient(gradient);
        true
    }

    pub(crate) fn set_stroke_gradient(&self, gradient: u32) -> bool {
        let mut inner = self.lock();
        if !inner.gradients.contains_key(&gradient) {
            return false;
        }
        inner.state.stroke = PaintStyle::Gradient(gradient);
        true
    }

    pub(crate) fn set_fill_pattern(&self, pattern: u32) -> bool {
        let mut inner = self.lock();
        if !inner.patterns.contains_key(&pattern) {
            return false;
        }
        inner.state.fill = PaintStyle::Pattern(pattern);
        true
    }

    pub(crate) fn set_stroke_pattern(&self, pattern: u32) -> bool {
        let mut inner = self.lock();
        if !inner.patterns.contains_key(&pattern) {
            return false;
        }
        inner.state.stroke = PaintStyle::Pattern(pattern);
        true
    }

    pub(crate) fn fill_gradient_id(&self) -> i64 {
        match self.lock().state.fill {
            PaintStyle::Gradient(id) => i64::from(id),
            PaintStyle::Solid(_) | PaintStyle::Pattern(_) => -1,
        }
    }

    pub(crate) fn stroke_gradient_id(&self) -> i64 {
        match self.lock().state.stroke {
            PaintStyle::Gradient(id) => i64::from(id),
            PaintStyle::Solid(_) | PaintStyle::Pattern(_) => -1,
        }
    }

    pub(crate) fn fill_pattern_id(&self) -> i64 {
        match self.lock().state.fill {
            PaintStyle::Pattern(id) => i64::from(id),
            PaintStyle::Solid(_) | PaintStyle::Gradient(_) => -1,
        }
    }

    pub(crate) fn stroke_pattern_id(&self) -> i64 {
        match self.lock().state.stroke {
            PaintStyle::Pattern(id) => i64::from(id),
            PaintStyle::Solid(_) | PaintStyle::Gradient(_) => -1,
        }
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

    pub(crate) fn set_line_dash(&self, values: Vec<f32>) -> bool {
        if values
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0)
        {
            return false;
        }
        let mut normalized = values;
        if !normalized.len().is_multiple_of(2) {
            let copy = normalized.clone();
            normalized.extend(copy);
        }
        if normalized.iter().sum::<f32>() <= 0.0 {
            normalized.clear();
        }
        self.lock().state.line_dash = normalized;
        true
    }

    pub(crate) fn line_dashes(&self) -> Vec<f32> {
        self.lock().state.line_dash.clone()
    }

    pub(crate) fn set_line_dash_offset(&self, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        self.lock().state.line_dash_offset = value;
        true
    }

    pub(crate) fn line_dash_offset(&self) -> f32 {
        self.lock().state.line_dash_offset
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

    pub(crate) fn set_shadow_color(&self, value: &str) -> bool {
        let Some(color) = parse_color(value) else {
            return false;
        };
        self.lock().state.shadow_color = color;
        true
    }

    pub(crate) fn shadow_color(&self) -> String {
        let [red, green, blue, alpha] = self.lock().state.shadow_color;
        let alpha = if alpha == u8::MAX {
            "1".to_owned()
        } else if alpha == 0 {
            "0".to_owned()
        } else {
            let value = f32::from(alpha) / 255.0;
            format!("{value:.6}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
        };
        format!("rgba({red}, {green}, {blue}, {alpha})")
    }

    pub(crate) fn set_shadow_blur(&self, value: f32) -> bool {
        if !value.is_finite() || value < 0.0 {
            return false;
        }
        self.lock().state.shadow_blur = value;
        true
    }

    pub(crate) fn shadow_blur(&self) -> f32 {
        self.lock().state.shadow_blur
    }

    pub(crate) fn set_shadow_offset_x(&self, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        self.lock().state.shadow_offset_x = value;
        true
    }

    pub(crate) fn shadow_offset_x(&self) -> f32 {
        self.lock().state.shadow_offset_x
    }

    pub(crate) fn set_shadow_offset_y(&self, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        self.lock().state.shadow_offset_y = value;
        true
    }

    pub(crate) fn shadow_offset_y(&self) -> f32 {
        self.lock().state.shadow_offset_y
    }

    pub(crate) fn set_filter(&self, value: &str) -> bool {
        let value = value.trim();
        let Ok(operations) = parse_canvas_filter(value) else {
            return false;
        };
        self.lock().state.filter = if operations.is_empty() {
            "none".to_owned()
        } else {
            value.to_owned()
        };
        true
    }

    pub(crate) fn filter(&self) -> String {
        self.lock().state.filter.clone()
    }

    pub(crate) fn set_letter_spacing(&self, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        self.lock().state.letter_spacing = value;
        true
    }

    pub(crate) fn letter_spacing(&self) -> f32 {
        self.lock().state.letter_spacing
    }

    pub(crate) fn set_word_spacing(&self, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        self.lock().state.word_spacing = value;
        true
    }

    pub(crate) fn word_spacing(&self) -> f32 {
        self.lock().state.word_spacing
    }

    fn snapshot(&self) -> (u32, u32, Arc<PixelBuffer>) {
        let mut inner = self.lock();
        let _ = flush_native_blend_batch(&mut inner);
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

    fn snapshot_straight_rgba(&self) -> (u32, u32, Vec<u8>) {
        let (width, height, pixels) = self.snapshot();
        let mut straight = Vec::with_capacity(pixels.0.len());
        for pixel in pixels.0.as_chunks::<4>().0 {
            let alpha = pixel[3];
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
            straight.extend_from_slice(&[
                unpremultiply(pixel[0]),
                unpremultiply(pixel[1]),
                unpremultiply(pixel[2]),
                alpha,
            ]);
        }
        (width, height, straight)
    }

    pub(crate) fn encode_png(&self) -> Option<Vec<u8>> {
        self.note_paint_observation();
        let (width, height, straight) = self.snapshot_straight_rgba();
        let mut encoded = Vec::new();
        PngEncoder::new(&mut encoded)
            .write_image(&straight, width, height, ExtendedColorType::Rgba8)
            .ok()?;
        Some(encoded)
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn encode_jpeg(&self, quality: f32) -> Option<Vec<u8>> {
        self.note_paint_observation();
        let (width, height, pixels) = self.snapshot();
        let mut rgb = Vec::with_capacity(pixels.0.len() / 4 * 3);
        for pixel in pixels.0.as_chunks::<4>().0 {
            rgb.extend_from_slice(&pixel[..3]);
        }
        let quality = if quality.is_finite() {
            quality.clamp(0.0, 1.0)
        } else {
            0.92
        };
        let quality = (quality * 100.0).round().clamp(1.0, 100.0) as u8;
        let mut encoded = Vec::new();
        JpegEncoder::new_with_quality(&mut encoded, quality)
            .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
            .ok()?;
        Some(encoded)
    }

    pub(crate) fn encode_webp(&self, quality: f32) -> Option<Vec<u8>> {
        self.note_paint_observation();
        let (width, height, straight) = self.snapshot_straight_rgba();
        crate::encode_webp_rgba(width, height, &straight, quality)
    }

    pub(crate) fn encode_export(&self, mime: &str, quality: f32) -> Option<Vec<u8>> {
        match mime {
            "image/png" => self.encode_png(),
            "image/jpeg" => self.encode_jpeg(quality),
            "image/webp" => self.encode_webp(quality),
            _ => None,
        }
    }

    pub(crate) fn export_data_url(&self, mime: &str, quality: f32) -> String {
        self.encode_export(mime, quality).map_or_else(
            || "data:,".to_owned(),
            |encoded| {
                format!(
                    "data:{mime};base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(encoded)
                )
            },
        )
    }
}

#[derive(Default)]
pub(crate) struct CanvasFontRegistry {
    faces: Mutex<Vec<RegisteredCanvasFont>>,
}

struct RegisteredCanvasFont {
    families: Vec<String>,
    weight: u16,
    italic: bool,
    resolved: Arc<ResolvedCanvasFont>,
}

impl CanvasFontRegistry {
    pub(crate) fn register(
        &self,
        family: &str,
        weight: u16,
        italic: bool,
        bytes: Vec<u8>,
        face_index: u32,
    ) -> bool {
        if family.trim().is_empty() || ttf_parser::Face::parse(&bytes, face_index).is_err() {
            return false;
        }
        let mut faces = self.faces.lock().unwrap_or_else(PoisonError::into_inner);
        faces.retain(|face| {
            !(face.weight == weight
                && face.italic == italic
                && face
                    .families
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(family.trim())))
        });
        faces.push(RegisteredCanvasFont {
            families: vec![family.trim().to_ascii_lowercase()],
            weight,
            italic,
            resolved: Arc::new(ResolvedCanvasFont { bytes, face_index }),
        });
        true
    }

    fn resolve(&self, parsed: &ParsedCanvasFont) -> Option<Arc<ResolvedCanvasFont>> {
        let faces = self.faces.lock().unwrap_or_else(PoisonError::into_inner);
        for family in &parsed.families {
            let family = family.to_ascii_lowercase();
            let best = faces
                .iter()
                .filter(|face| face.families.iter().any(|candidate| candidate == &family))
                .min_by_key(|face| {
                    let style_penalty = u32::from(face.italic != parsed.italic) * 10_000;
                    let weight_delta = face.weight.abs_diff(parsed.weight);
                    style_penalty + u32::from(weight_delta)
                });
            if let Some(face) = best {
                return Some(Arc::clone(&face.resolved));
            }
        }
        None
    }
}

#[derive(Clone, Copy, Debug)]
enum CanvasFilterOp {
    Blur(f32),
    Brightness(f32),
    Contrast(f32),
    Grayscale(f32),
    Sepia(f32),
    Saturate(f32),
    HueRotate(f32),
    Invert(f32),
    Opacity(f32),
    DropShadow {
        offset_x: f32,
        offset_y: f32,
        blur: f32,
        color: [u8; 4],
    },
}

fn parse_filter_amount(value: &str, default: f32) -> Result<f32, ()> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(default);
    }
    let amount = if let Some(percent) = value.strip_suffix('%') {
        percent.parse::<f32>().map_err(|_| ())? / 100.0
    } else {
        value.parse::<f32>().map_err(|_| ())?
    };
    if !amount.is_finite() || amount < 0.0 {
        return Err(());
    }
    Ok(amount)
}

fn parse_filter_angle(value: &str) -> Result<f32, ()> {
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    let (number, factor) = if let Some(number) = lower.strip_suffix("deg") {
        (number, 1.0)
    } else if let Some(number) = lower.strip_suffix("grad") {
        (number, 0.9)
    } else if let Some(number) = lower.strip_suffix("rad") {
        (number, 180.0 / PI)
    } else if let Some(number) = lower.strip_suffix("turn") {
        (number, 360.0)
    } else {
        (lower.as_str(), 1.0)
    };
    let angle = number.parse::<f32>().map_err(|_| ())? * factor;
    if angle.is_finite() {
        Ok(angle)
    } else {
        Err(())
    }
}

fn split_filter_arguments(value: &str) -> Result<Vec<&str>, ()> {
    let bytes = value.as_bytes();
    let mut arguments = Vec::new();
    let mut depth = 0_u32;
    let mut start = None;
    for (index, byte) in bytes.iter().copied().enumerate() {
        if byte == b'(' {
            depth = depth.checked_add(1).ok_or(())?;
            start.get_or_insert(index);
        } else if byte == b')' {
            depth = depth.checked_sub(1).ok_or(())?;
        } else if byte.is_ascii_whitespace() && depth == 0 {
            if let Some(start) = start.take() {
                arguments.push(&value[start..index]);
            }
        } else {
            start.get_or_insert(index);
        }
    }
    if depth != 0 {
        return Err(());
    }
    if let Some(start) = start {
        arguments.push(&value[start..]);
    }
    Ok(arguments)
}

fn parse_filter_pixels(value: &str, allow_negative: bool) -> Result<f32, ()> {
    let number = value.strip_suffix("px").ok_or(())?;
    let number = number.parse::<f32>().map_err(|_| ())?;
    if !number.is_finite() || (!allow_negative && number < 0.0) {
        return Err(());
    }
    Ok(number)
}

fn parse_drop_shadow(argument: &str) -> Result<CanvasFilterOp, ()> {
    let arguments = split_filter_arguments(argument)?;
    if arguments.is_empty() {
        return Err(());
    }
    let mut lengths = Vec::new();
    let mut color = None;
    for argument in arguments {
        if let Ok(length) = parse_filter_pixels(argument, lengths.len() < 2) {
            lengths.push(length);
        } else if color.is_none()
            && let Some(parsed) = parse_color(argument)
        {
            color = Some(parsed);
        } else {
            return Err(());
        }
    }
    if !(2..=3).contains(&lengths.len()) {
        return Err(());
    }
    let blur = lengths.get(2).copied().unwrap_or(0.0);
    if blur < 0.0 {
        return Err(());
    }
    Ok(CanvasFilterOp::DropShadow {
        offset_x: lengths[0],
        offset_y: lengths[1],
        blur,
        color: color.unwrap_or([0, 0, 0, 255]),
    })
}

fn parse_canvas_filter(value: &str) -> Result<Vec<CanvasFilterOp>, ()> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("none") {
        return Ok(Vec::new());
    }
    if value.is_empty() {
        return Err(());
    }
    let bytes = value.as_bytes();
    let mut index = 0;
    let mut operations = Vec::new();
    while index < bytes.len() {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let name_start = index;
        while index < bytes.len() && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'-')
        {
            index += 1;
        }
        if name_start == index || bytes.get(index) != Some(&b'(') {
            return Err(());
        }
        let name = value[name_start..index].to_ascii_lowercase();
        index += 1;
        let argument_start = index;
        let mut nested = 0_u32;
        while index < bytes.len() {
            if bytes[index] == b'(' {
                nested = nested.checked_add(1).ok_or(())?;
            } else if bytes[index] == b')' {
                if nested == 0 {
                    break;
                }
                nested = nested.checked_sub(1).ok_or(())?;
            }
            index += 1;
        }
        if index >= bytes.len() || nested != 0 {
            return Err(());
        }
        let argument = value[argument_start..index].trim();
        index += 1;
        let operation = match name.as_str() {
            "blur" => {
                let length = argument.strip_suffix("px").ok_or(())?.trim();
                let sigma = length.parse::<f32>().map_err(|_| ())?;
                if !sigma.is_finite() || sigma < 0.0 {
                    return Err(());
                }
                CanvasFilterOp::Blur(sigma)
            }
            "brightness" => CanvasFilterOp::Brightness(parse_filter_amount(argument, 1.0)?),
            "contrast" => CanvasFilterOp::Contrast(parse_filter_amount(argument, 1.0)?),
            "grayscale" => {
                CanvasFilterOp::Grayscale(parse_filter_amount(argument, 1.0)?.clamp(0.0, 1.0))
            }
            "sepia" => CanvasFilterOp::Sepia(parse_filter_amount(argument, 1.0)?.clamp(0.0, 1.0)),
            "saturate" => CanvasFilterOp::Saturate(parse_filter_amount(argument, 1.0)?),
            "hue-rotate" => CanvasFilterOp::HueRotate(parse_filter_angle(argument)?),
            "invert" => CanvasFilterOp::Invert(parse_filter_amount(argument, 1.0)?.clamp(0.0, 1.0)),
            "opacity" => {
                CanvasFilterOp::Opacity(parse_filter_amount(argument, 1.0)?.clamp(0.0, 1.0))
            }
            "drop-shadow" => parse_drop_shadow(argument)?,
            _ => return Err(()),
        };
        operations.push(operation);
    }
    if operations.is_empty() {
        Err(())
    } else {
        Ok(operations)
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::too_many_lines
)]
fn blur_scalar(alpha: &[f32], width: usize, height: usize, sigma: f32) -> Vec<f32> {
    if width == 0 || height == 0 || alpha.len() != width.saturating_mul(height) {
        return alpha.to_vec();
    }
    if sigma <= 32.0 {
        let radius = (sigma * 3.0).ceil().max(1.0) as usize;
        let mut kernel = (-(radius as isize)..=radius as isize)
            .map(|offset| {
                let offset = offset as f32;
                (-(offset * offset) / (2.0 * sigma * sigma)).exp()
            })
            .collect::<Vec<_>>();
        let total = kernel.iter().sum::<f32>();
        if total > 0.0 {
            for weight in &mut kernel {
                *weight /= total;
            }
            let mut horizontal = vec![0.0; alpha.len()];
            for y in 0..height {
                for x in 0..width {
                    let mut value = 0.0;
                    for (kernel_index, weight) in kernel.iter().enumerate() {
                        let source_x = x as isize + kernel_index as isize - radius as isize;
                        if source_x >= 0 && source_x < width as isize {
                            value += alpha[y * width + source_x as usize] * weight;
                        }
                    }
                    horizontal[y * width + x] = value;
                }
            }
            let mut output = vec![0.0; alpha.len()];
            for y in 0..height {
                for x in 0..width {
                    let mut value = 0.0;
                    for (kernel_index, weight) in kernel.iter().enumerate() {
                        let source_y = y as isize + kernel_index as isize - radius as isize;
                        if source_y >= 0 && source_y < height as isize {
                            value += horizontal[source_y as usize * width + x] * weight;
                        }
                    }
                    output[y * width + x] = value;
                }
            }
            return output;
        }
    }
    let radius = (sigma.round() as usize).max(1);
    let window = (radius * 2 + 1) as f32;
    let mut values = alpha.to_vec();
    for _ in 0..3 {
        let mut horizontal = vec![0.0; values.len()];
        for y in 0..height {
            let row = &values[y * width..(y + 1) * width];
            let mut sum = row[..=radius.min(width - 1)].iter().sum::<f32>();
            for x in 0..width {
                horizontal[y * width + x] = sum / window;
                if x + radius + 1 < width {
                    sum += row[x + radius + 1];
                }
                if x >= radius {
                    sum -= row[x - radius];
                }
            }
        }
        let mut output = vec![0.0; values.len()];
        for x in 0..width {
            let mut sum = (0..=radius.min(height - 1))
                .map(|y| horizontal[y * width + x])
                .sum::<f32>();
            for y in 0..height {
                output[y * width + x] = sum / window;
                if y + radius + 1 < height {
                    sum += horizontal[(y + radius + 1) * width + x];
                }
                if y >= radius {
                    sum -= horizontal[(y - radius) * width + x];
                }
            }
        }
        values = output;
    }
    values
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn blur_filter_pixmap(pixmap: &mut Pixmap, sigma: f32) {
    if sigma <= 0.0 {
        return;
    }
    let width = pixmap.width() as usize;
    let height = pixmap.height() as usize;
    let pixels = pixmap.pixels();
    let mut planes = std::array::from_fn::<_, 4, _>(|channel| {
        pixels
            .iter()
            .map(|pixel| {
                let value = match channel {
                    0 => pixel.red(),
                    1 => pixel.green(),
                    2 => pixel.blue(),
                    _ => pixel.alpha(),
                };
                f32::from(value) / 255.0
            })
            .collect::<Vec<_>>()
    });
    for plane in &mut planes {
        *plane = blur_scalar(plane, width, height, sigma);
    }
    for (index, pixel) in pixmap.pixels_mut().iter_mut().enumerate() {
        let channel = |plane: usize| {
            u8::try_from((planes[plane][index].clamp(0.0, 1.0) * 255.0).round() as u16)
                .unwrap_or_default()
        };
        let alpha = channel(3);
        if let Some(color) = PremultipliedColorU8::from_rgba(
            channel(0).min(alpha),
            channel(1).min(alpha),
            channel(2).min(alpha),
            alpha,
        ) {
            *pixel = color;
        }
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::too_many_lines
)]
fn apply_drop_shadow_filter(
    pixmap: &mut Pixmap,
    offset_x: f32,
    offset_y: f32,
    blur: f32,
    color: [u8; 4],
) {
    let width = pixmap.width() as usize;
    let height = pixmap.height() as usize;
    let source = pixmap.clone();
    let mut alpha = source
        .pixels()
        .iter()
        .map(|pixel| f32::from(pixel.alpha()) / 255.0)
        .collect::<Vec<_>>();
    if blur > 0.0 {
        alpha = blur_scalar(&alpha, width, height, blur);
    }
    let sample = |x: f32, y: f32| {
        let x0 = x.floor() as isize;
        let y0 = y.floor() as isize;
        let fraction_x = x - x0 as f32;
        let fraction_y = y - y0 as f32;
        let mut value = 0.0;
        for (offset_y, weight_y) in [(0, 1.0 - fraction_y), (1, fraction_y)] {
            for (offset_x, weight_x) in [(0, 1.0 - fraction_x), (1, fraction_x)] {
                let source_x = x0 + offset_x;
                let source_y = y0 + offset_y;
                if source_x >= 0
                    && source_y >= 0
                    && source_x < width as isize
                    && source_y < height as isize
                {
                    value +=
                        alpha[source_y as usize * width + source_x as usize] * weight_x * weight_y;
                }
            }
        }
        value
    };
    let Some(mut shadow) = Pixmap::new(pixmap.width(), pixmap.height()) else {
        return;
    };
    let color_alpha = f32::from(color[3]) / 255.0;
    for y in 0..height {
        for x in 0..width {
            let coverage = (sample(x as f32 - offset_x, y as f32 - offset_y) * color_alpha * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8;
            let scale = |channel: u8| {
                u8::try_from((u16::from(channel) * u16::from(coverage) + 127) / 255)
                    .unwrap_or_default()
            };
            if coverage != 0
                && let Some(pixel) = PremultipliedColorU8::from_rgba(
                    scale(color[0]).min(coverage),
                    scale(color[1]).min(coverage),
                    scale(color[2]).min(coverage),
                    coverage,
                )
            {
                shadow.pixels_mut()[y * width + x] = pixel;
            }
        }
    }
    let Some(mut output) = Pixmap::new(pixmap.width(), pixmap.height()) else {
        return;
    };
    let paint = PixmapPaint {
        opacity: 1.0,
        blend_mode: BlendMode::SourceOver,
        quality: FilterQuality::Nearest,
    };
    output.draw_pixmap(0, 0, shadow.as_ref(), &paint, Transform::identity(), None);
    output.draw_pixmap(0, 0, source.as_ref(), &paint, Transform::identity(), None);
    *pixmap = output;
}

#[allow(clippy::many_single_char_names)]
fn apply_color_filter(
    operation: CanvasFilterOp,
    red: f32,
    green: f32,
    blue: f32,
    alpha: f32,
) -> (f32, f32, f32, f32) {
    let clamp = |value: f32| value.clamp(0.0, 1.0);
    match operation {
        CanvasFilterOp::Brightness(amount) => (
            clamp(red * amount),
            clamp(green * amount),
            clamp(blue * amount),
            alpha,
        ),
        CanvasFilterOp::Contrast(amount) => (
            clamp((red - 0.5) * amount + 0.5),
            clamp((green - 0.5) * amount + 0.5),
            clamp((blue - 0.5) * amount + 0.5),
            alpha,
        ),
        CanvasFilterOp::Grayscale(amount) => {
            let luminance = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
            (
                clamp(red + (luminance - red) * amount),
                clamp(green + (luminance - green) * amount),
                clamp(blue + (luminance - blue) * amount),
                alpha,
            )
        }
        CanvasFilterOp::Sepia(amount) => (
            clamp(red * (1.0 - 0.607 * amount) + green * 0.769 * amount + blue * 0.189 * amount),
            clamp(red * 0.349 * amount + green * (1.0 - 0.314 * amount) + blue * 0.168 * amount),
            clamp(red * 0.272 * amount + green * 0.534 * amount + blue * (1.0 - 0.869 * amount)),
            alpha,
        ),
        CanvasFilterOp::Saturate(amount) => (
            clamp(
                (0.213 + 0.787 * amount) * red
                    + (0.715 - 0.715 * amount) * green
                    + (0.072 - 0.072 * amount) * blue,
            ),
            clamp(
                (0.213 - 0.213 * amount) * red
                    + (0.715 + 0.285 * amount) * green
                    + (0.072 - 0.072 * amount) * blue,
            ),
            clamp(
                (0.213 - 0.213 * amount) * red
                    + (0.715 - 0.715 * amount) * green
                    + (0.072 + 0.928 * amount) * blue,
            ),
            alpha,
        ),
        CanvasFilterOp::HueRotate(degrees) => {
            let radians = degrees.to_radians();
            let cosine = radians.cos();
            let sine = radians.sin();
            (
                clamp(
                    (0.213 + 0.787 * cosine - 0.213 * sine) * red
                        + (0.715 - 0.715 * cosine - 0.715 * sine) * green
                        + (0.072 - 0.072 * cosine + 0.928 * sine) * blue,
                ),
                clamp(
                    (0.213 - 0.213 * cosine + 0.143 * sine) * red
                        + (0.715 + 0.285 * cosine + 0.140 * sine) * green
                        + (0.072 - 0.072 * cosine - 0.283 * sine) * blue,
                ),
                clamp(
                    (0.213 - 0.213 * cosine - 0.787 * sine) * red
                        + (0.715 - 0.715 * cosine + 0.715 * sine) * green
                        + (0.072 + 0.928 * cosine + 0.072 * sine) * blue,
                ),
                alpha,
            )
        }
        CanvasFilterOp::Invert(amount) => (
            clamp(red + (1.0 - 2.0 * red) * amount),
            clamp(green + (1.0 - 2.0 * green) * amount),
            clamp(blue + (1.0 - 2.0 * blue) * amount),
            alpha,
        ),
        CanvasFilterOp::Opacity(amount) => (red, green, blue, clamp(alpha * amount)),
        CanvasFilterOp::Blur(_) | CanvasFilterOp::DropShadow { .. } => (red, green, blue, alpha),
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn apply_canvas_filter(pixmap: &mut Pixmap, specification: &str) {
    let Ok(operations) = parse_canvas_filter(specification) else {
        return;
    };
    for operation in operations {
        match operation {
            CanvasFilterOp::Blur(sigma) => {
                blur_filter_pixmap(pixmap, sigma);
                continue;
            }
            CanvasFilterOp::DropShadow {
                offset_x,
                offset_y,
                blur,
                color,
            } => {
                apply_drop_shadow_filter(pixmap, offset_x, offset_y, blur, color);
                continue;
            }
            _ => {}
        }
        for pixel in pixmap.pixels_mut() {
            if pixel.alpha() == 0 {
                continue;
            }
            let straight = pixel.demultiply();
            let red = f32::from(straight.red()) / 255.0;
            let green = f32::from(straight.green()) / 255.0;
            let blue = f32::from(straight.blue()) / 255.0;
            let alpha = f32::from(straight.alpha()) / 255.0;
            let (red, green, blue, alpha) = apply_color_filter(operation, red, green, blue, alpha);
            let alpha = u8::try_from((alpha * 255.0).round() as u16).unwrap_or_default();
            let premultiply = |channel: f32| {
                u8::try_from((channel.clamp(0.0, 1.0) * f32::from(alpha)).round() as u16)
                    .unwrap_or_default()
            };
            if let Some(color) = PremultipliedColorU8::from_rgba(
                premultiply(red).min(alpha),
                premultiply(green).min(alpha),
                premultiply(blue).min(alpha),
                alpha,
            ) {
                *pixel = color;
            }
        }
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
fn apply_radial_isolation(pixmap: &mut Pixmap, gradient: &CanvasGradient, transform: Transform) {
    let GradientKind::Radial {
        start,
        start_radius,
        end,
        end_radius,
    } = gradient.kind
    else {
        return;
    };
    let Some(inverse) = transform.invert() else {
        return;
    };
    let mut stops = gradient.stops.clone();
    stops.sort_by(|left, right| left.0.total_cmp(&right.0));
    let width = pixmap.width() as usize;
    for y in 0..pixmap.height() as usize {
        for x in 0..width {
            let index = y * width + x;
            let coverage = f32::from(pixmap.pixels()[index].alpha()) / 255.0;
            if coverage == 0.0 {
                continue;
            }
            let mut point = Point::from_xy(x as f32 + 0.5, y as f32 + 0.5);
            inverse.map_point(&mut point);
            let parameter =
                radial_gradient_parameter(point.x, point.y, start, start_radius, end, end_radius);
            let Some(color) =
                parameter.and_then(|parameter| interpolate_gradient_stops(&stops, parameter))
            else {
                pixmap.pixels_mut()[index] = PremultipliedColorU8::TRANSPARENT;
                continue;
            };
            let alpha = channel_from_unit(coverage * f32::from(color[3]) / 255.0);
            let premultiply = |channel: u8| {
                u8::try_from((u16::from(channel) * u16::from(alpha) + 127) / 255)
                    .unwrap_or_default()
                    .min(alpha)
            };
            if let Some(pixel) = PremultipliedColorU8::from_rgba(
                premultiply(color[0]),
                premultiply(color[1]),
                premultiply(color[2]),
                alpha,
            ) {
                pixmap.pixels_mut()[index] = pixel;
            }
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::many_single_char_names)]
fn radial_gradient_parameter(
    x: f32,
    y: f32,
    start: (f32, f32),
    start_radius: f32,
    end: (f32, f32),
    end_radius: f32,
) -> Option<f32> {
    let dx = f64::from(end.0 - start.0);
    let dy = f64::from(end.1 - start.1);
    let dr = f64::from(end_radius - start_radius);
    let px = f64::from(x - start.0);
    let py = f64::from(y - start.1);
    let a = dx * dx + dy * dy - dr * dr;
    let b = -2.0 * (px * dx + py * dy + f64::from(start_radius) * dr);
    let c = px * px + py * py - f64::from(start_radius).powi(2);
    let parameter = if a.abs() <= 1.0e-9 {
        if b.abs() <= 1.0e-9 {
            return None;
        }
        -c / b
    } else {
        let discriminant = b * b - 4.0 * a * c;
        if discriminant < -1.0e-6 {
            return None;
        }
        (-b - discriminant.max(0.0).sqrt()) / (2.0 * a)
    };
    parameter.is_finite().then_some(parameter as f32)
}

#[allow(clippy::cast_precision_loss, clippy::cast_sign_loss)]
fn apply_conic_gradient(pixmap: &mut Pixmap, gradient: &CanvasGradient, transform: Transform) {
    let GradientKind::Conic {
        start_angle,
        center,
    } = gradient.kind
    else {
        return;
    };
    let Some(inverse) = transform.invert() else {
        return;
    };
    let mut stops = gradient.stops.clone();
    stops.sort_by(|left, right| left.0.total_cmp(&right.0));
    let width = pixmap.width() as usize;
    for y in 0..pixmap.height() as usize {
        for x in 0..width {
            let index = y * width + x;
            let coverage = f32::from(pixmap.pixels()[index].alpha()) / 255.0;
            if coverage == 0.0 {
                continue;
            }
            let Some(color) = conic_stop_color(&stops, start_angle, center, x, y, &inverse) else {
                pixmap.pixels_mut()[index] = PremultipliedColorU8::TRANSPARENT;
                continue;
            };
            let alpha = channel_from_unit(coverage * f32::from(color[3]) / 255.0);
            let premultiply = |channel: u8| {
                u8::try_from((u16::from(channel) * u16::from(alpha) + 127) / 255)
                    .unwrap_or_default()
                    .min(alpha)
            };
            if let Some(pixel) = PremultipliedColorU8::from_rgba(
                premultiply(color[0]),
                premultiply(color[1]),
                premultiply(color[2]),
                alpha,
            ) {
                pixmap.pixels_mut()[index] = pixel;
            }
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn conic_stop_color(
    stops: &[(f32, [u8; 4])],
    start_angle: f32,
    center: (f32, f32),
    x: usize,
    y: usize,
    inverse: &Transform,
) -> Option<[u8; 4]> {
    let mut point = Point::from_xy(x as f32 + 0.5, y as f32 + 0.5);
    inverse.map_point(&mut point);
    let angle = (point.y - center.1).atan2(point.x - center.0) - start_angle;
    let fraction = angle.rem_euclid(TAU) / TAU;
    interpolate_gradient_stops(stops, fraction)
}

fn interpolate_gradient_stops(stops: &[(f32, [u8; 4])], fraction: f32) -> Option<[u8; 4]> {
    let first = stops.first()?.1;
    let last = stops.last()?.1;
    let mut lower = stops[0];
    let mut upper = stops[0];
    for stop in stops {
        if stop.0 <= fraction {
            lower = *stop;
        }
        if stop.0 >= fraction {
            upper = *stop;
            break;
        }
    }
    if fraction <= stops[0].0 {
        return Some(first);
    }
    if fraction >= stops[stops.len() - 1].0 {
        return Some(last);
    }
    let span = upper.0 - lower.0;
    let weight = if span <= f32::EPSILON {
        1.0
    } else {
        (fraction - lower.0) / span
    };
    Some(std::array::from_fn(|channel| {
        channel_from_unit(
            (f32::from(lower.1[channel]) * (1.0 - weight) + f32::from(upper.1[channel]) * weight)
                / 255.0,
        )
    }))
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
            gradients: HashMap::new(),
            next_gradient_id: 1,
            patterns: HashMap::new(),
            next_pattern_id: 1,
            webgl: WebGlState::new(width, height),
            gpu_blend: NativeGpuBlendState::default(),
            adapter_diagnostics: WebGlAdapterDiagnostics::default(),
            text_paths: HashMap::new(),
        })
    }

    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.snapshot = None;
    }

    fn with_canvas_shadow<R>(
        &mut self,
        paint: CanvasEffectPaint,
        draw: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let shadow = self.state.shadow_color[3] != 0;
        let filtered = self.state.filter != "none";
        let conic_gradient = match paint {
            CanvasEffectPaint::Fill => match self.state.fill {
                PaintStyle::Gradient(id) => self.gradients.get(&id),
                _ => None,
            },
            CanvasEffectPaint::Stroke => match self.state.stroke {
                PaintStyle::Gradient(id) => self.gradients.get(&id),
                _ => None,
            },
            CanvasEffectPaint::Image => None,
        }
        .filter(|gradient| gradient.needs_isolation())
        .cloned();
        if !shadow && !filtered && conic_gradient.is_none() {
            return draw(self);
        }
        let Some(source) = Pixmap::new(self.width, self.height) else {
            return draw(self);
        };
        let destination = std::mem::replace(&mut self.pixmap, source);
        let blend = self.state.blend;
        let clip = self.state.clip.take();
        self.state.blend = BlendMode::SourceOver;
        let result = draw(self);
        self.state.blend = blend;
        self.state.clip = clip;
        let mut source = std::mem::replace(&mut self.pixmap, destination);
        if let Some(gradient) = &conic_gradient {
            match gradient.kind {
                GradientKind::Conic { .. } => {
                    apply_conic_gradient(&mut source, gradient, self.state.transform);
                }
                GradientKind::Radial { .. } => {
                    apply_radial_isolation(&mut source, gradient, self.state.transform);
                }
                GradientKind::Linear { .. } => {}
            }
        }
        if filtered {
            apply_canvas_filter(&mut source, &self.state.filter);
        }
        if shadow {
            self.composite_canvas_shadow(&source);
        } else {
            self.composite_canvas_source(&source);
        }
        result
    }

    fn composite_canvas_source(&mut self, source: &Pixmap) {
        let paint = PixmapPaint {
            opacity: 1.0,
            blend_mode: self.state.blend,
            quality: FilterQuality::Nearest,
        };
        let clip = self.state.clip.clone();
        self.pixmap.draw_pixmap(
            0,
            0,
            source.as_ref(),
            &paint,
            Transform::identity(),
            clip.as_ref(),
        );
        self.touch();
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    fn composite_canvas_shadow(&mut self, source: &Pixmap) {
        let width = self.width as usize;
        let height = self.height as usize;
        let mut alpha = source
            .pixels()
            .iter()
            .map(|pixel| f32::from(pixel.alpha()) / 255.0)
            .collect::<Vec<_>>();
        if alpha.iter().all(|value| *value == 0.0) {
            return;
        }
        let sigma = self.state.shadow_blur * 0.5;
        if sigma > 0.0 {
            alpha = blur_scalar(&alpha, width, height, sigma);
        }
        let offset_x = self.state.shadow_offset_x;
        let offset_y = self.state.shadow_offset_y;
        let Some(mut shadow) = Pixmap::new(self.width, self.height) else {
            return;
        };
        let shadow_alpha = f32::from(self.state.shadow_color[3]) / 255.0;
        for y in 0..height {
            for x in 0..width {
                let source_x = x as f32 - offset_x;
                let source_y = y as f32 - offset_y;
                let x0 = source_x.floor() as isize;
                let y0 = source_y.floor() as isize;
                let fraction_x = source_x - x0 as f32;
                let fraction_y = source_y - y0 as f32;
                let mut sample = 0.0;
                for (sample_y, weight_y) in [(0, 1.0 - fraction_y), (1, fraction_y)] {
                    for (sample_x, weight_x) in [(0, 1.0 - fraction_x), (1, fraction_x)] {
                        let source_x = x0 + sample_x;
                        let source_y = y0 + sample_y;
                        if source_x >= 0
                            && source_y >= 0
                            && source_x < width as isize
                            && source_y < height as isize
                        {
                            sample += alpha[source_y as usize * width + source_x as usize]
                                * weight_x
                                * weight_y;
                        }
                    }
                }
                let coverage = (sample * shadow_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
                if coverage == 0 {
                    continue;
                }
                let scale = |channel: u8| {
                    u8::try_from((u16::from(channel) * u16::from(coverage) + 127) / 255)
                        .unwrap_or_default()
                };
                if let Some(pixel) = PremultipliedColorU8::from_rgba(
                    scale(self.state.shadow_color[0]).min(coverage),
                    scale(self.state.shadow_color[1]).min(coverage),
                    scale(self.state.shadow_color[2]).min(coverage),
                    coverage,
                ) {
                    shadow.pixels_mut()[y * width + x] = pixel;
                }
            }
        }
        let paint = PixmapPaint {
            opacity: 1.0,
            blend_mode: self.state.blend,
            quality: FilterQuality::Nearest,
        };
        let clip = self.state.clip.clone();
        self.pixmap.draw_pixmap(
            0,
            0,
            shadow.as_ref(),
            &paint,
            Transform::identity(),
            clip.as_ref(),
        );
        self.pixmap.draw_pixmap(
            0,
            0,
            source.as_ref(),
            &paint,
            Transform::identity(),
            clip.as_ref(),
        );
        self.touch();
    }

    fn prepare_pattern_paints(&mut self) {
        let transform = self.state.transform;
        for pattern in self.patterns.values_mut() {
            pattern.prepare(transform, self.width, self.height);
        }
    }

    fn paint_for<'a>(
        state: &DrawState,
        gradients: &HashMap<u32, CanvasGradient>,
        patterns: &'a HashMap<u32, CanvasPattern>,
        image_smoothing: bool,
        style: PaintStyle,
    ) -> Paint<'a> {
        let mut paint = Paint::default();
        match style {
            PaintStyle::Solid(color) => {
                let alpha = channel_from_unit(f32::from(color[3]) * state.global_alpha / 255.0);
                paint.set_color_rgba8(color[0], color[1], color[2], alpha);
            }
            PaintStyle::Gradient(id) => match gradients.get(&id) {
                Some(gradient) if gradient.needs_isolation() => {
                    paint.set_color_rgba8(255, 255, 255, channel_from_unit(state.global_alpha));
                }
                Some(gradient) => {
                    if let Some(shader) = gradient.shader(state.global_alpha) {
                        paint.shader = shader;
                    } else {
                        paint.set_color_rgba8(0, 0, 0, 0);
                    }
                }
                None => paint.set_color_rgba8(0, 0, 0, 0),
            },
            PaintStyle::Pattern(id) => {
                if let Some(pattern) = patterns.get(&id)
                    && let Some(pixmap) = pattern.pixmap()
                {
                    paint.shader = SkiaPattern::new(
                        pixmap.as_ref(),
                        SpreadMode::Repeat,
                        if image_smoothing {
                            FilterQuality::Bilinear
                        } else {
                            FilterQuality::Nearest
                        },
                        state.global_alpha,
                        pattern.transform,
                    );
                } else {
                    paint.set_color_rgba8(0, 0, 0, 0);
                }
            }
        }
        paint.blend_mode = state.blend;
        paint.anti_alias = true;
        paint
    }

    fn build_path(&self) -> Option<Path> {
        build_path_commands(&self.path)
    }

    fn stroke_style(&self) -> Stroke {
        let dash = if self.state.line_dash.is_empty() {
            None
        } else {
            StrokeDash::new(self.state.line_dash.clone(), self.state.line_dash_offset)
        };
        Stroke {
            width: self.state.line_width,
            miter_limit: self.state.miter_limit,
            line_cap: self.state.line_cap,
            line_join: self.state.line_join,
            dash,
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn webgl_scissor_mask(&self) -> Option<Mask> {
        if !self.webgl.scissor_enabled {
            return None;
        }
        let [x, y, width, height] = self.webgl.scissor;
        if width <= 0 || height <= 0 {
            return Mask::new(self.width, self.height);
        }
        let canvas_height = i32::try_from(self.height).ok()?;
        let top = canvas_height.saturating_sub(y.saturating_add(height));
        #[allow(clippy::cast_possible_truncation)]
        let (left, top, width, height) = (x as f32, top as f32, width as f32, height as f32);
        let mut builder = PathBuilder::new();
        builder.push_rect(Rect::from_xywh(left, top, width, height)?);
        let path = builder.finish()?;
        let mut mask = Mask::new(self.width, self.height)?;
        mask.fill_path(&path, FillRule::Winding, false, Transform::identity());
        Some(mask)
    }

    fn apply_webgl_color_mask(&mut self, original: &Pixmap) {
        let mask = self.webgl.color_mask;
        if mask == [true; 4] {
            return;
        }
        let unpremultiply = |channel: u8, alpha: u8| -> u8 {
            if alpha == 0 {
                0
            } else {
                u8::try_from(
                    ((u16::from(channel) * 255 + u16::from(alpha) / 2) / u16::from(alpha)).min(255),
                )
                .unwrap_or(255)
            }
        };
        let current = self.pixmap.pixels().to_vec();
        for (index, (result, before)) in current.iter().zip(original.pixels()).enumerate() {
            let (result_alpha, before_alpha) = (result.alpha(), before.alpha());
            let straight = [
                if mask[0] {
                    unpremultiply(result.red(), result_alpha)
                } else {
                    unpremultiply(before.red(), before_alpha)
                },
                if mask[1] {
                    unpremultiply(result.green(), result_alpha)
                } else {
                    unpremultiply(before.green(), before_alpha)
                },
                if mask[2] {
                    unpremultiply(result.blue(), result_alpha)
                } else {
                    unpremultiply(before.blue(), before_alpha)
                },
                if mask[3] { result_alpha } else { before_alpha },
            ];
            let premultiply = |channel: u8| -> u8 {
                u8::try_from((u16::from(channel) * u16::from(straight[3]) + 127) / 255).unwrap_or(0)
            };
            if let Some(pixel) = PremultipliedColorU8::from_rgba(
                premultiply(straight[0]).min(straight[3]),
                premultiply(straight[1]).min(straight[3]),
                premultiply(straight[2]).min(straight[3]),
                straight[3],
            ) {
                self.pixmap.pixels_mut()[index] = pixel;
            }
        }
    }
}

struct CanvasWidget {
    surface: Arc<CanvasSurface>,
}

struct DecodedImageWidget {
    width: u32,
    height: u32,
    pixels: Arc<Vec<u8>>,
    prepared: Option<PreparedImage>,
}

struct PreparedImage {
    width: u32,
    height: u32,
    pixels: Arc<Vec<u8>>,
}

impl Widget for DecodedImageWidget {
    #[allow(clippy::cast_precision_loss)]
    fn intrinsic_sizes(&self) -> IntrinsicSizes {
        IntrinsicSizes {
            width: Some(self.width as f32),
            height: Some(self.height as f32),
            ratio: Some(self.width as f32 / self.height as f32),
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn paint(
        &mut self,
        _render_ctx: &mut dyn RenderContext,
        styles: &ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
        transform_scale: [f32; 2],
    ) -> Scene {
        let mut scene = Scene::new();
        if self.width == 0 || self.height == 0 || width == 0 || height == 0 {
            return scene;
        }
        let mut content = media_content_box(styles, width, height, scale);
        if content.width <= 0.0 || content.height <= 0.0 {
            return scene;
        }
        let [border_top, border_right, border_bottom, border_left] =
            media_border_widths_css(styles);
        let device_scale_x = f64::from(transform_scale[0]) * scale;
        let device_scale_y = f64::from(transform_scale[1]) * scale;
        if device_scale_x > 0.0 && device_scale_y > 0.0 {
            // Chromium samples a bordered video texture on the transformed
            // compositor quad rather than on the untransformed CSS content box.
            // Its pixel-center phase grows with the scale delta; without this
            // local correction a 0.7x/1.4x ancestor transform shifts the sampled
            // frame by several screen pixels even though the element rectangle
            // is identical.
            let border_x = (f64::midpoint(border_left, border_right) * scale - 1.0).max(0.0);
            let border_y = (f64::midpoint(border_top, border_bottom) * scale - 1.0).max(0.0);
            content.x = border_x * (1.0 - 1.0 / device_scale_x);
            content.y = border_y * (1.0 - 1.0 / device_scale_y);
        }
        let content_width = content.width.round().max(1.0) as u32;
        let content_height = content.height.round().max(1.0) as u32;
        let (image_width, image_height, pixels, fitted) =
            self.prepared_pixels(styles, content_width, content_height, transform_scale);
        let erased: Arc<dyn AsRef<[u8]> + Send + Sync> = pixels;
        let image = ImageData {
            data: Blob::new(erased),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::AlphaPremultiplied,
            width: image_width,
            height: image_height,
        };
        // CSS `image-rendering: auto` uses filtered bilinear magnification. Downscaled
        // media is prefiltered with Lanczos in `prepared_pixels`, so retaining the
        // browser-default bilinear sampler here avoids the softer bicubic minima produced
        // for close-to-native video and artwork without reintroducing aliasing.
        let brush = ImageBrush::new(image).with_quality(ImageQuality::Medium);
        let transform = media_object_transform(
            styles,
            content_width,
            content_height,
            image_width,
            image_height,
            fitted,
            scale,
            content.x,
            content.y,
        );
        let clip = media_clip_path(
            styles,
            content.width,
            content.height,
            f64::from(width),
            f64::from(height),
            scale,
        );
        scene.push_clip_layer(
            Fill::NonZero,
            Affine::translate((content.x, content.y)),
            &clip,
        );
        scene.draw_image(brush.as_ref(), transform);
        scene.pop_layer();
        scene
    }
}

#[derive(Clone, Copy, Debug)]
struct MediaContentBox {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn media_border_widths_css(styles: &ComputedStyles) -> [f64; 4] {
    let border = styles.get_border();
    [
        if border.border_top_style.none_or_hidden() {
            0.0
        } else {
            border.border_top_width.0.to_f64_px()
        },
        if border.border_right_style.none_or_hidden() {
            0.0
        } else {
            border.border_right_width.0.to_f64_px()
        },
        if border.border_bottom_style.none_or_hidden() {
            0.0
        } else {
            border.border_bottom_width.0.to_f64_px()
        },
        if border.border_left_style.none_or_hidden() {
            0.0
        } else {
            border.border_left_width.0.to_f64_px()
        },
    ]
}

#[allow(clippy::cast_precision_loss)]
fn media_content_box(
    styles: &ComputedStyles,
    width: u32,
    height: u32,
    scale: f64,
) -> MediaContentBox {
    let [top, right, bottom, left] = media_border_widths_css(styles);
    MediaContentBox {
        // Blitz translates a custom-widget scene to the element's content-box
        // origin before appending it. Keep the widget-local origin at zero; the
        // border still reduces the available content area below.
        x: 0.0,
        y: 0.0,
        width: (f64::from(width) - (left + right) * scale).max(0.0),
        height: (f64::from(height) - (top + bottom) * scale).max(0.0),
    }
}

#[derive(Clone, Copy, Default)]
struct MediaClipRadii {
    top_left: [f64; 2],
    top_right: [f64; 2],
    bottom_right: [f64; 2],
    bottom_left: [f64; 2],
}

impl MediaClipRadii {
    fn is_sharp(self) -> bool {
        [
            self.top_left,
            self.top_right,
            self.bottom_right,
            self.bottom_left,
        ]
        .iter()
        .all(|radius| radius[0] <= 0.0 || radius[1] <= 0.0)
    }

    fn scale(&mut self, factor: f64) {
        for radius in [
            &mut self.top_left,
            &mut self.top_right,
            &mut self.bottom_right,
            &mut self.bottom_left,
        ] {
            radius[0] *= factor;
            radius[1] *= factor;
        }
    }

    fn fit_to(self, width: f64, height: f64) -> Self {
        if self.is_sharp() {
            return self;
        }
        let factor = [
            width / (self.top_left[0] + self.top_right[0]),
            width / (self.bottom_left[0] + self.bottom_right[0]),
            height / (self.top_left[1] + self.bottom_left[1]),
            height / (self.top_right[1] + self.bottom_right[1]),
        ]
        .into_iter()
        .fold(1.0, f64::min);
        if factor >= 1.0 {
            self
        } else {
            let mut fitted = self;
            fitted.scale(factor);
            fitted
        }
    }
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::too_many_arguments
)]
fn media_clip_path(
    styles: &ComputedStyles,
    width: f64,
    height: f64,
    border_box_width: f64,
    border_box_height: f64,
    scale: f64,
) -> BezPath {
    let border = styles.get_border();
    let [border_top, border_right, border_bottom, border_left] = media_border_widths_css(styles);
    let reference_width = CSSPixelLength::new((border_box_width / scale) as f32);
    let reference_height = CSSPixelLength::new((border_box_height / scale) as f32);
    let resolve = |radius: &style::values::computed::BorderCornerRadius,
                   horizontal_border: f64,
                   vertical_border: f64| {
        [
            (f64::from(radius.0.width.0.resolve(reference_width).px()) - horizontal_border)
                .max(0.0)
                * scale,
            (f64::from(radius.0.height.0.resolve(reference_height).px()) - vertical_border)
                .max(0.0)
                * scale,
        ]
    };
    let radii = MediaClipRadii {
        top_left: resolve(&border.border_top_left_radius, border_left, border_top),
        top_right: resolve(&border.border_top_right_radius, border_right, border_top),
        bottom_right: resolve(
            &border.border_bottom_right_radius,
            border_right,
            border_bottom,
        ),
        bottom_left: resolve(
            &border.border_bottom_left_radius,
            border_left,
            border_bottom,
        ),
    }
    .fit_to(width, height);
    let mut path = BezPath::new();
    path.move_to((radii.top_left[0], 0.0));
    path.line_to((width - radii.top_right[0], 0.0));
    add_media_corner(
        &mut path,
        [width - radii.top_right[0], 0.0],
        [width, radii.top_right[1]],
        [width, 0.0],
        radii.top_right,
    );
    path.line_to((width, height - radii.bottom_right[1]));
    add_media_corner(
        &mut path,
        [width, height - radii.bottom_right[1]],
        [width - radii.bottom_right[0], height],
        [width, height],
        radii.bottom_right,
    );
    path.line_to((radii.bottom_left[0], height));
    add_media_corner(
        &mut path,
        [radii.bottom_left[0], height],
        [0.0, height - radii.bottom_left[1]],
        [0.0, height],
        radii.bottom_left,
    );
    path.line_to((0.0, radii.top_left[1]));
    add_media_corner(
        &mut path,
        [0.0, radii.top_left[1]],
        [radii.top_left[0], 0.0],
        [0.0, 0.0],
        radii.top_left,
    );
    path.close_path();
    path
}

fn add_media_corner(
    path: &mut BezPath,
    start: [f64; 2],
    end: [f64; 2],
    control: [f64; 2],
    radius: [f64; 2],
) {
    const CIRCLE_KAPPA: f64 = 0.552_284_749_830_793_6;
    if radius[0] <= 0.0 || radius[1] <= 0.0 {
        path.line_to((end[0], end[1]));
        return;
    }
    let on_horizontal = (start[1] - control[1]).abs() < f64::EPSILON;
    let first_control = if on_horizontal {
        [start[0] + (control[0] - start[0]) * CIRCLE_KAPPA, start[1]]
    } else {
        [
            control[0],
            start[1] + (control[1] - start[1]) * CIRCLE_KAPPA,
        ]
    };
    let second_control = if on_horizontal {
        [end[0], end[1] + (control[1] - end[1]) * CIRCLE_KAPPA]
    } else {
        [end[0] + (control[0] - end[0]) * CIRCLE_KAPPA, end[1]]
    };
    path.curve_to(
        (first_control[0], first_control[1]),
        (second_control[0], second_control[1]),
        (end[0], end[1]),
    );
}

impl DecodedImageWidget {
    /// Prepare media once at its CSS display size. Downscaling uses a separable Lanczos
    /// filter to avoid aliasing; magnification uses the triangular filter corresponding to
    /// the browser's filtered bilinear sampling. Scene sampling then operates close to 1:1
    /// instead of repeating a multi-tap kernel for every output pixel.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn prepared_pixels(
        &mut self,
        styles: &ComputedStyles,
        container_width: u32,
        container_height: u32,
        transform_scale: [f32; 2],
    ) -> (u32, u32, Arc<Vec<u8>>, [f32; 2]) {
        let original = [self.width as f32, self.height as f32];
        let fitted = media_object_size(
            styles,
            [container_width as f32, container_height as f32],
            original,
        );
        let target_width = (fitted[0] * transform_scale[0]).round().max(1.0) as u32;
        let target_height = (fitted[1] * transform_scale[1]).round().max(1.0) as u32;
        let prepared_size = target_width > 0
            && target_height > 0
            && (target_width != self.width || target_height != self.height);
        if !prepared_size {
            return (self.width, self.height, Arc::clone(&self.pixels), fitted);
        }
        if self.prepared.as_ref().is_some_and(|prepared| {
            prepared.width == target_width && prepared.height == target_height
        }) {
            let prepared = self.prepared.as_ref().expect("checked above");
            return (
                prepared.width,
                prepared.height,
                Arc::clone(&prepared.pixels),
                fitted,
            );
        }
        let Some(rgba) =
            image::RgbaImage::from_raw(self.width, self.height, self.pixels.as_ref().clone())
        else {
            return (self.width, self.height, Arc::clone(&self.pixels), fitted);
        };
        let filter = if target_width < self.width || target_height < self.height {
            FilterType::Lanczos3
        } else {
            FilterType::Triangle
        };
        let resized = resize(&rgba, target_width, target_height, filter);
        let pixels = Arc::new(resized.into_raw());
        self.prepared = Some(PreparedImage {
            width: target_width,
            height: target_height,
            pixels: Arc::clone(&pixels),
        });
        (target_width, target_height, pixels, fitted)
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::too_many_arguments
)]
fn media_object_transform(
    styles: &ComputedStyles,
    container_width: u32,
    container_height: u32,
    object_width: u32,
    object_height: u32,
    fitted: [f32; 2],
    scale: f64,
    origin_x: f64,
    origin_y: f64,
) -> Affine {
    let container = [container_width as f32, container_height as f32];
    let object = [object_width as f32, object_height as f32];
    let position = styles.get_object_position();
    let available_x = (container[0] - fitted[0]) / scale as f32;
    let available_y = (container[1] - fitted[1]) / scale as f32;
    let offset_x = (position
        .horizontal
        .resolve(CSSPixelLength::new(available_x))
        * scale as f32)
        .px();
    let offset_y =
        (position.vertical.resolve(CSSPixelLength::new(available_y)) * scale as f32).px();
    Affine::new([
        f64::from(fitted[0] / object[0]),
        0.0,
        0.0,
        f64::from(fitted[1] / object[1]),
        f64::from(offset_x) + origin_x,
        f64::from(offset_y) + origin_y,
    ])
}

fn media_object_size(styles: &ComputedStyles, container: [f32; 2], object: [f32; 2]) -> [f32; 2] {
    match styles.clone_object_fit() {
        ObjectFit::Fill => container,
        ObjectFit::None => object,
        ObjectFit::Cover => {
            let factor = (container[0] / object[0]).max(container[1] / object[1]);
            [object[0] * factor, object[1] * factor]
        }
        ObjectFit::Contain => {
            let factor = (container[0] / object[0]).min(container[1] / object[1]);
            [object[0] * factor, object[1] * factor]
        }
        ObjectFit::ScaleDown => {
            if object[0] <= container[0] && object[1] <= container[1] {
                object
            } else {
                let factor = (container[0] / object[0]).min(container[1] / object[1]);
                [object[0] * factor, object[1] * factor]
            }
        }
    }
}

impl Widget for CanvasWidget {
    fn paint(
        &mut self,
        _render_ctx: &mut dyn RenderContext,
        _styles: &ComputedStyles,
        width: u32,
        height: u32,
        _scale: f64,
        _transform_scale: [f32; 2],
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

pub(crate) fn decoded_image_widget(
    width: u32,
    height: u32,
    pixels: Arc<Vec<u8>>,
) -> Box<dyn Widget> {
    Box::new(DecodedImageWidget {
        width,
        height,
        pixels,
        prepared: None,
    })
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

    pub(crate) fn reset(&self) {
        self.with_inner(|inner| {
            inner.state = DrawState::default();
            inner.saved.clear();
            inner.path.clear();
            "#000000".clone_into(&mut inner.fill_style);
            "#000000".clone_into(&mut inner.stroke_style);
            "source-over".clone_into(&mut inner.composite);
            "10px sans-serif".clone_into(&mut inner.font);
            "start".clone_into(&mut inner.text_align);
            "alphabetic".clone_into(&mut inner.text_baseline);
            inner.image_smoothing = true;
            inner.pixmap.fill(Color::TRANSPARENT);
            inner.touch();
        });
    }

    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn is_point_in_path(&self, x: f32, y: f32, even_odd: bool) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let inner = self.lock();
        let (Ok(x), Ok(y)) = (
            u32::try_from(x.floor() as i64),
            u32::try_from(y.floor() as i64),
        ) else {
            return false;
        };
        if x >= inner.width || y >= inner.height {
            return false;
        }
        let Some(path) = inner.build_path() else {
            return false;
        };
        let Some(mut mask) = Mask::new(inner.width, inner.height) else {
            return false;
        };
        mask.fill_path(
            &path,
            if even_odd {
                FillRule::EvenOdd
            } else {
                FillRule::Winding
            },
            true,
            inner.state.transform,
        );
        mask.data()[y as usize * inner.width as usize + x as usize] != 0
    }

    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn is_point_in_stroke(&self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let inner = self.lock();
        let (Ok(x), Ok(y)) = (
            u32::try_from(x.floor() as i64),
            u32::try_from(y.floor() as i64),
        ) else {
            return false;
        };
        if x >= inner.width || y >= inner.height {
            return false;
        }
        let Some(path) = inner.build_path() else {
            return false;
        };
        let Some(mut coverage) = Pixmap::new(inner.width, inner.height) else {
            return false;
        };
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        coverage.stroke_path(
            &path,
            &paint,
            &inner.stroke_style(),
            inner.state.transform,
            None,
        );
        coverage.pixel(x, y).is_some_and(|pixel| pixel.alpha() != 0)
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

    pub(crate) fn transform_values(&self) -> [f32; 6] {
        let transform = self.lock().state.transform;
        [
            transform.sx,
            transform.kx,
            transform.ky,
            transform.sy,
            transform.tx,
            transform.ty,
        ]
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
        if self.paint_is_suppressed() {
            return;
        }
        self.with_inner(|inner| {
            inner.with_canvas_shadow(CanvasEffectPaint::Fill, |inner| {
                let (x, y, width, height) = normalize_rect(x, y, width, height);
                let Some(rect) = Rect::from_xywh(x, y, width, height) else {
                    return;
                };
                inner.prepare_pattern_paints();
                let paint = CanvasInner::paint_for(
                    &inner.state,
                    &inner.gradients,
                    &inner.patterns,
                    inner.image_smoothing,
                    inner.state.fill,
                );
                let transform = inner.state.transform;
                let clip = inner.state.clip.clone();
                inner
                    .pixmap
                    .fill_rect(rect, &paint, transform, clip.as_ref());
                inner.touch();
            });
        });
    }

    pub(crate) fn clear_rect(&self, x: f32, y: f32, width: f32, height: f32) {
        if self.paint_is_suppressed() {
            return;
        }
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
        if self.paint_is_suppressed() {
            return;
        }
        self.with_inner(|inner| {
            inner.with_canvas_shadow(CanvasEffectPaint::Stroke, |inner| {
                let (x, y, width, height) = normalize_rect(x, y, width, height);
                let Some(rect) = Rect::from_xywh(x, y, width, height) else {
                    return;
                };
                let mut builder = PathBuilder::new();
                builder.push_rect(rect);
                let Some(path) = builder.finish() else {
                    return;
                };
                inner.prepare_pattern_paints();
                let paint = CanvasInner::paint_for(
                    &inner.state,
                    &inner.gradients,
                    &inner.patterns,
                    inner.image_smoothing,
                    inner.state.stroke,
                );
                let stroke = inner.stroke_style();
                let transform = inner.state.transform;
                let clip = inner.state.clip.clone();
                inner
                    .pixmap
                    .stroke_path(&path, &paint, &stroke, transform, clip.as_ref());
                inner.touch();
            });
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

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn round_rect(&self, x: f32, y: f32, width: f32, height: f32, radii: [f32; 4]) {
        if ![x, y, width, height].into_iter().all(f32::is_finite)
            || radii
                .iter()
                .any(|radius| !radius.is_finite() || *radius < 0.0)
        {
            return;
        }
        self.with_inner(|inner| append_round_rect(&mut inner.path, x, y, width, height, radii));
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

    pub(crate) fn arc_to(&self, x1: f32, y1: f32, x2: f32, y2: f32, radius: f32) {
        if ![x1, y1, x2, y2, radius].into_iter().all(f32::is_finite) || radius < 0.0 {
            return;
        }
        self.with_inner(|inner| {
            append_arc_to(&mut inner.path, x1, y1, x2, y2, radius);
        });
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
        if self.paint_is_suppressed() {
            return;
        }
        self.with_inner(|inner| {
            inner.with_canvas_shadow(CanvasEffectPaint::Fill, |inner| {
                let Some(path) = inner.build_path() else {
                    return;
                };
                let fill_rule = if even_odd {
                    FillRule::EvenOdd
                } else {
                    FillRule::Winding
                };
                inner.prepare_pattern_paints();
                let paint = CanvasInner::paint_for(
                    &inner.state,
                    &inner.gradients,
                    &inner.patterns,
                    inner.image_smoothing,
                    inner.state.fill,
                );
                let transform = inner.state.transform;
                let clip = inner.state.clip.clone();
                inner
                    .pixmap
                    .fill_path(&path, &paint, fill_rule, transform, clip.as_ref());
                inner.touch();
            });
        });
    }

    pub(crate) fn stroke(&self) {
        if self.paint_is_suppressed() {
            return;
        }
        self.with_inner(|inner| {
            inner.with_canvas_shadow(CanvasEffectPaint::Stroke, |inner| {
                let Some(path) = inner.build_path() else {
                    return;
                };
                inner.prepare_pattern_paints();
                let paint = CanvasInner::paint_for(
                    &inner.state,
                    &inner.gradients,
                    &inner.patterns,
                    inner.image_smoothing,
                    inner.state.stroke,
                );
                let stroke = inner.stroke_style();
                let transform = inner.state.transform;
                let clip = inner.state.clip.clone();
                inner
                    .pixmap
                    .stroke_path(&path, &paint, &stroke, transform, clip.as_ref());
                inner.touch();
            });
        });
    }

    pub(crate) fn clip(&self, even_odd: bool) {
        if self.paint_is_suppressed() {
            return;
        }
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

    pub(crate) fn fill_encoded_path(&self, encoded: &[f32], even_odd: bool) -> bool {
        let Some(commands) = decode_path_commands(encoded) else {
            return false;
        };
        let Some(path) = build_path_commands(&commands) else {
            return false;
        };
        if self.paint_is_suppressed() {
            return true;
        }
        let mut inner = self.lock();
        inner.prepare_pattern_paints();
        inner.with_canvas_shadow(CanvasEffectPaint::Fill, |inner| {
            let CanvasInner {
                pixmap,
                state,
                gradients,
                patterns,
                image_smoothing,
                ..
            } = &mut *inner;
            let paint =
                CanvasInner::paint_for(state, gradients, patterns, *image_smoothing, state.fill);
            pixmap.fill_path(
                &path,
                &paint,
                if even_odd {
                    FillRule::EvenOdd
                } else {
                    FillRule::Winding
                },
                state.transform,
                state.clip.as_ref(),
            );
        });
        inner.touch();
        true
    }

    pub(crate) fn stroke_encoded_path(&self, encoded: &[f32]) -> bool {
        let Some(commands) = decode_path_commands(encoded) else {
            return false;
        };
        let Some(path) = build_path_commands(&commands) else {
            return false;
        };
        if self.paint_is_suppressed() {
            return true;
        }
        let mut inner = self.lock();
        inner.prepare_pattern_paints();
        inner.with_canvas_shadow(CanvasEffectPaint::Stroke, |inner| {
            let CanvasInner {
                pixmap,
                state,
                gradients,
                patterns,
                image_smoothing,
                ..
            } = &mut *inner;
            let paint =
                CanvasInner::paint_for(state, gradients, patterns, *image_smoothing, state.stroke);
            let stroke = Stroke {
                width: state.line_width,
                miter_limit: state.miter_limit,
                line_cap: state.line_cap,
                line_join: state.line_join,
                dash: if state.line_dash.is_empty() {
                    None
                } else {
                    StrokeDash::new(state.line_dash.clone(), state.line_dash_offset)
                },
            };
            pixmap.stroke_path(&path, &paint, &stroke, state.transform, state.clip.as_ref());
        });
        inner.touch();
        true
    }

    pub(crate) fn clip_encoded_path(&self, encoded: &[f32], even_odd: bool) -> bool {
        let Some(commands) = decode_path_commands(encoded) else {
            return false;
        };
        let Some(path) = build_path_commands(&commands) else {
            return false;
        };
        let mut inner = self.lock();
        let rule = if even_odd {
            FillRule::EvenOdd
        } else {
            FillRule::Winding
        };
        if let Some(mut mask) = inner.state.clip.clone() {
            mask.intersect_path(&path, rule, true, inner.state.transform);
            inner.state.clip = Some(mask);
        } else if let Some(mut mask) = Mask::new(inner.width, inner.height) {
            mask.fill_path(&path, rule, true, inner.state.transform);
            inner.state.clip = Some(mask);
        }
        true
    }

    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn point_in_encoded_path(
        &self,
        encoded: &[f32],
        x: f32,
        y: f32,
        even_odd: bool,
    ) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let Some(commands) = decode_path_commands(encoded) else {
            return false;
        };
        let Some(path) = build_path_commands(&commands) else {
            return false;
        };
        let inner = self.lock();
        let (Ok(px), Ok(py)) = (
            u32::try_from(x.floor() as i64),
            u32::try_from(y.floor() as i64),
        ) else {
            return false;
        };
        if px >= inner.width || py >= inner.height {
            return false;
        }
        let Some(mut mask) = Mask::new(inner.width, inner.height) else {
            return false;
        };
        mask.fill_path(
            &path,
            if even_odd {
                FillRule::EvenOdd
            } else {
                FillRule::Winding
            },
            true,
            inner.state.transform,
        );
        mask.data()[py as usize * inner.width as usize + px as usize] != 0
    }

    #[allow(clippy::cast_possible_truncation, clippy::too_many_lines)]
    pub(crate) fn point_in_encoded_stroke(&self, encoded: &[f32], x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let Some(commands) = decode_path_commands(encoded) else {
            return false;
        };
        let Some(path) = build_path_commands(&commands) else {
            return false;
        };
        let inner = self.lock();
        let (Ok(px), Ok(py)) = (
            u32::try_from(x.floor() as i64),
            u32::try_from(y.floor() as i64),
        ) else {
            return false;
        };
        if px >= inner.width || py >= inner.height {
            return false;
        }
        let Some(mut coverage) = Pixmap::new(inner.width, inner.height) else {
            return false;
        };
        let mut paint = Paint::default();
        paint.set_color_rgba8(255, 255, 255, 255);
        let stroke = Stroke {
            width: inner.state.line_width,
            miter_limit: inner.state.miter_limit,
            line_cap: inner.state.line_cap,
            line_join: inner.state.line_join,
            dash: if inner.state.line_dash.is_empty() {
                None
            } else {
                StrokeDash::new(inner.state.line_dash.clone(), inner.state.line_dash_offset)
            },
        };
        coverage.stroke_path(&path, &paint, &stroke, inner.state.transform, None);
        coverage
            .pixel(px, py)
            .is_some_and(|pixel| pixel.alpha() != 0)
    }

    /// Fills one line of system-font text. Solid paint uses the cached Fontdue coverage
    /// bitmap; gradient paint fills the vector outline through the normal `TinySkia` paint path.
    /// Returns 0 on success, 1 for an invalid or unavailable font, or 3 for invalid size.
    #[allow(
        clippy::cast_precision_loss,
        clippy::too_many_lines,
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss
    )]
    pub(crate) fn fill_text(&self, text: &str, x: f32, y: f32) -> u8 {
        if text.is_empty() {
            return 0;
        }
        if !x.is_finite() || !y.is_finite() {
            return 3;
        }
        let font_spec = self.lock().font.clone();
        let Ok(parsed) = parse_canvas_font(&font_spec) else {
            return 1;
        };
        let Some(resolved) = resolve_system_font(&parsed, &self.fonts) else {
            return 1;
        };
        let Ok(face) = ttf_parser::Face::parse(&resolved.bytes, resolved.face_index) else {
            return 1;
        };
        if self.paint_is_suppressed() {
            return 0;
        }
        let (ascent, descent) = canvas_font_line_metrics(&face, parsed.px);
        let (letter_spacing, word_spacing) = {
            let inner = self.lock();
            (inner.state.letter_spacing, inner.state.word_spacing)
        };
        let glyphs = position_glyphs(&resolved, text, parsed.px, letter_spacing, word_spacing);
        let total_width = glyphs.last().map_or(0.0, |glyph| glyph.end_x);

        let mut inner = self.lock();
        let origin_x = x + match inner.text_align.as_str() {
            "center" => -total_width / 2.0,
            "right" | "end" => -total_width,
            _ => 0.0,
        };
        let baseline_y = y + match inner.text_baseline.as_str() {
            "top" | "hanging" => parsed.px + descent,
            "middle" => f32::midpoint(ascent, descent),
            "bottom" | "ideographic" => descent,
            _ => 0.0,
        };
        let key = CanvasTextPathKey {
            font: font_spec,
            text: text.to_owned(),
            origin_x_bits: origin_x.to_bits(),
            origin_y_bits: baseline_y.to_bits(),
            letter_spacing_bits: letter_spacing.to_bits(),
            word_spacing_bits: word_spacing.to_bits(),
        };
        let path = if let Some(path) = inner.text_paths.get(&key) {
            path.clone()
        } else {
            let Some(path) = build_glyph_outline(&face, &glyphs, parsed.px, origin_x, baseline_y)
            else {
                return 0;
            };
            if inner.text_paths.len() >= 256 {
                inner.text_paths.clear();
            }
            inner.text_paths.insert(key, path.clone());
            path
        };
        inner.prepare_pattern_paints();
        inner.with_canvas_shadow(CanvasEffectPaint::Fill, |inner| {
            let CanvasInner {
                pixmap,
                state,
                gradients,
                patterns,
                image_smoothing,
                ..
            } = &mut *inner;
            let paint =
                CanvasInner::paint_for(state, gradients, patterns, *image_smoothing, state.fill);
            pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                state.transform,
                state.clip.as_ref(),
            );
            if matches!(state.fill, PaintStyle::Solid(_)) {
                let width = parsed.px * CANVAS_TEXT_STEM_DARKENING_EM;
                let stroke = Stroke {
                    width,
                    miter_limit: state.miter_limit,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    dash: None,
                };
                pixmap.stroke_path(&path, &paint, &stroke, state.transform, state.clip.as_ref());
            }
        });
        inner.touch();
        0
    }

    /// Strokes one line of system-font text using the font's vector outlines and the
    /// current stroke paint, width, joins, caps, dash and transform.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss
    )]
    pub(crate) fn stroke_text(&self, text: &str, x: f32, y: f32) -> u8 {
        if text.is_empty() {
            return 0;
        }
        if !x.is_finite() || !y.is_finite() {
            return 3;
        }
        let font_spec = self.lock().font.clone();
        let Ok(parsed) = parse_canvas_font(&font_spec) else {
            return 1;
        };
        let Some(resolved) = resolve_system_font(&parsed, &self.fonts) else {
            return 1;
        };
        let Ok(face) = ttf_parser::Face::parse(&resolved.bytes, resolved.face_index) else {
            return 1;
        };
        if self.paint_is_suppressed() {
            return 0;
        }
        let (ascent, descent) = canvas_font_line_metrics(&face, parsed.px);
        let (letter_spacing, word_spacing) = {
            let inner = self.lock();
            (inner.state.letter_spacing, inner.state.word_spacing)
        };
        let glyphs = position_glyphs(&resolved, text, parsed.px, letter_spacing, word_spacing);
        let total_width = glyphs.last().map_or(0.0, |glyph| glyph.end_x);

        let mut inner = self.lock();
        let origin_x = x + match inner.text_align.as_str() {
            "center" => -total_width / 2.0,
            "right" | "end" => -total_width,
            _ => 0.0,
        };
        let baseline_y = y + match inner.text_baseline.as_str() {
            "top" | "hanging" => parsed.px + descent,
            "middle" => f32::midpoint(ascent, descent),
            "bottom" | "ideographic" => descent,
            _ => 0.0,
        };
        let Some(path) = build_glyph_outline(&face, &glyphs, parsed.px, origin_x, baseline_y)
        else {
            return 0;
        };
        inner.prepare_pattern_paints();
        inner.with_canvas_shadow(CanvasEffectPaint::Stroke, |inner| {
            let CanvasInner {
                pixmap,
                state,
                gradients,
                patterns,
                image_smoothing,
                ..
            } = &mut *inner;
            let paint =
                CanvasInner::paint_for(state, gradients, patterns, *image_smoothing, state.stroke);
            let stroke = Stroke {
                width: state.line_width,
                miter_limit: state.miter_limit,
                line_cap: state.line_cap,
                line_join: state.line_join,
                dash: if state.line_dash.is_empty() {
                    None
                } else {
                    StrokeDash::new(state.line_dash.clone(), state.line_dash_offset)
                },
            };
            pixmap.stroke_path(&path, &paint, &stroke, state.transform, state.clip.as_ref());
        });
        inner.touch();
        0
    }

    /// Returns `[advanceWidth, ascent, descent]` for `measureText`.
    pub(crate) fn measure_text(&self, text: &str) -> Vec<f32> {
        let (font_spec, letter_spacing, word_spacing) = {
            let inner = self.lock();
            (
                inner.font.clone(),
                inner.state.letter_spacing,
                inner.state.word_spacing,
            )
        };
        let Ok(parsed) = parse_canvas_font(&font_spec) else {
            return Vec::new();
        };
        let Some(font) = resolve_system_font(&parsed, &self.fonts) else {
            return Vec::new();
        };
        let glyphs = position_glyphs(&font, text, parsed.px, letter_spacing, word_spacing);
        let width = glyphs.last().map_or(0.0, |glyph| glyph.end_x);
        let Ok(face) = ttf_parser::Face::parse(&font.bytes, font.face_index) else {
            return Vec::new();
        };
        let (ascent, descent) = canvas_font_line_metrics(&face, parsed.px);
        vec![width, ascent, -descent]
    }

    /// Draws another canvas's backing store. `args` is `[dx, dy]`,
    /// `[dx, dy, dw, dh]`, or `[sx, sy, sw, sh, dx, dy, dw, dh]`.
    pub(crate) fn draw_canvas_from(&self, source: &Self, args: &[f32]) -> u8 {
        source.note_paint_observation();
        self.note_paint_observation();
        let (source_width, source_height, pixels) = source.snapshot();
        self.draw_premultiplied_from(source_width, source_height, pixels.0.clone(), args)
    }

    /// Draws decoded premultiplied RGBA pixels using the same geometry and compositing as
    /// `drawImage(canvas, ...)`.
    pub(crate) fn draw_premultiplied_from(
        &self,
        source_width: u32,
        source_height: u32,
        pixels: Vec<u8>,
        args: &[f32],
    ) -> u8 {
        self.note_paint_observation();
        if !matches!(args.len(), 2 | 4 | 8) || args.iter().any(|value| !value.is_finite()) {
            return 2;
        }
        let Some(size) = IntSize::from_wh(source_width, source_height) else {
            return 1;
        };
        let Some(source_pixmap) = Pixmap::from_vec(pixels, size) else {
            return 1;
        };
        #[allow(clippy::cast_precision_loss)]
        let dimensions = (source_width as f32, source_height as f32);
        let (
            source_x,
            source_y,
            source_rect_width,
            source_rect_height,
            destination_x,
            destination_y,
            destination_width,
            destination_height,
        ) = match args {
            [sx, sy, sw, sh, dx, dy, dw, dh] => (*sx, *sy, *sw, *sh, *dx, *dy, *dw, *dh),
            [dx, dy, dw, dh] => (0.0, 0.0, dimensions.0, dimensions.1, *dx, *dy, *dw, *dh),
            [dx, dy] => (
                0.0,
                0.0,
                dimensions.0,
                dimensions.1,
                *dx,
                *dy,
                dimensions.0,
                dimensions.1,
            ),
            _ => return 2,
        };
        if source_rect_width <= 0.0
            || source_rect_height <= 0.0
            || destination_width == 0.0
            || destination_height == 0.0
        {
            return 0;
        }

        let mut inner = self.lock();
        let scale_x = destination_width / source_rect_width;
        let scale_y = destination_height / source_rect_height;
        let image_transform = Transform::from_row(
            scale_x,
            0.0,
            0.0,
            scale_y,
            destination_x - source_x * scale_x,
            destination_y - source_y * scale_y,
        );
        let transform = inner.state.transform.pre_concat(image_transform);
        let paint = PixmapPaint {
            opacity: inner.state.global_alpha,
            blend_mode: inner.state.blend,
            quality: if inner.image_smoothing {
                FilterQuality::Bilinear
            } else {
                FilterQuality::Nearest
            },
        };
        let clip = inner.state.clip.clone();
        inner.with_canvas_shadow(CanvasEffectPaint::Image, |inner| {
            inner.pixmap.draw_pixmap(
                0,
                0,
                source_pixmap.as_ref(),
                &paint,
                transform,
                clip.as_ref(),
            );
        });
        inner.touch();
        0
    }

    /// Backing-store readback for `getImageData`; coordinates ignore transform and clip.
    pub(crate) fn get_image_data(&self, sx: i32, sy: i32, width: i32, height: i32) -> Vec<u8> {
        self.note_paint_observation();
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
        if self.paint_is_suppressed() {
            return true;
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

fn webgl_clip_position(matrix: Option<&[f32; 16]>, x: f32, y: f32) -> Option<(f32, f32)> {
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let Some(m) = matrix else {
        return Some((x, y));
    };
    let clip_x = m[0] * x + m[4] * y + m[12];
    let clip_y = m[1] * x + m[5] * y + m[13];
    let w = m[3] * x + m[7] * y + m[15];
    if !w.is_finite() || w.abs() < f32::EPSILON {
        return None;
    }
    let result = (clip_x / w, clip_y / w);
    (result.0.is_finite() && result.1.is_finite()).then_some(result)
}

#[allow(clippy::cast_precision_loss)]
fn webgl_viewport_position(
    viewport: [i32; 4],
    canvas_height: u32,
    ndc_x: f32,
    ndc_y: f32,
) -> (f32, f32) {
    let [x, y, width, height] = viewport.map(|value| value as f32);
    (
        x + f32::midpoint(ndc_x, 1.0) * width,
        canvas_height as f32 - (y + f32::midpoint(ndc_y, 1.0) * height),
    )
}

const fn webgl_component_size(kind: u32) -> usize {
    match kind {
        0x1400 | 0x1401 => 1,
        0x1402 | 0x1403 => 2,
        _ => 4,
    }
}

#[allow(clippy::cast_possible_truncation)]
fn glsl_uniform_value(kind: u32, values: &[f32]) -> Option<UniformValue> {
    let vector = |length: usize| (values.len() >= length).then(|| values[..length].to_vec());
    if kind >= 0x100 {
        let length = usize::try_from(kind >> 8).ok()?;
        let base = kind & 0xFF;
        if matches!(base, 16..=18) {
            let components = match base {
                16 => 4,
                17 => 9,
                _ => 16,
            };
            return Some(UniformValue::FloatVector(vector(
                length.checked_mul(components)?,
            )?));
        }
        let components = match base {
            0..=3 => base + 1,
            4..=15 => base % 4 + 1,
            _ => return None,
        };
        let count = length.checked_mul(usize::try_from(components).ok()?)?;
        let selected = vector(count)?;
        return Some(if base <= 3 {
            UniformValue::FloatVector(selected)
        } else {
            UniformValue::IntVector(selected.into_iter().map(|value| value as i32).collect())
        });
    }
    Some(match kind {
        0 => UniformValue::Float(values.first().copied()?),
        1..=3 => {
            let length = usize::try_from(kind + 1).ok()?;
            UniformValue::FloatVector(vector(length)?)
        }
        4 | 8 | 12 | 19 => UniformValue::Int(values.first().copied()? as i32),
        5..=7 => {
            let length = usize::try_from(kind - 3).ok()?;
            UniformValue::IntVector(
                vector(length)?
                    .into_iter()
                    .map(|value| value as i32)
                    .collect(),
            )
        }
        9..=11 => {
            let length = usize::try_from(kind - 7).ok()?;
            UniformValue::IntVector(
                vector(length)?
                    .into_iter()
                    .map(|value| value as i32)
                    .collect(),
            )
        }
        13..=15 => {
            let length = usize::try_from(kind - 11).ok()?;
            UniformValue::IntVector(
                vector(length)?
                    .into_iter()
                    .map(|value| value as i32)
                    .collect(),
            )
        }
        16..=18 => {
            let side = usize::try_from(kind - 14).ok()?;
            UniformValue::Matrix {
                columns: side,
                rows: side,
                values: vector(side * side)?,
            }
        }
        _ => return None,
    })
}

fn read_webgl_attribute(
    attribute: &WebGlAttribute,
    state: &WebGlState,
    vertex: usize,
    expected: usize,
) -> Option<Vec<f32>> {
    if !attribute.enabled {
        return Some(
            (0..expected)
                .map(|component| {
                    attribute
                        .constant
                        .get(component)
                        .copied()
                        .unwrap_or(if component == 3 { 1.0 } else { 0.0 })
                })
                .collect(),
        );
    }
    let buffer = state.buffers.get(&attribute.buffer?)?;
    let component_size = webgl_component_size(attribute.kind);
    let stride = if attribute.stride == 0 {
        component_size * usize::from(attribute.size)
    } else {
        attribute.stride
    };
    let base = vertex.checked_mul(stride)?.checked_add(attribute.offset)?;
    let mut result = Vec::with_capacity(expected);
    for component in 0..expected {
        if component < usize::from(attribute.size) {
            let offset = base.checked_add(component.checked_mul(component_size)?)?;
            result.push(webgl_read_component(
                buffer,
                offset,
                attribute.kind,
                attribute.normalized,
            )?);
        } else {
            result.push(if component == 3 { 1.0 } else { 0.0 });
        }
    }
    Some(result)
}

fn downsample_mipmap(source: &WebGlTextureLevel) -> WebGlTextureLevel {
    let width = (source.width / 2).max(1);
    let height = (source.height / 2).max(1);
    let mut pixels = vec![0_u8; width as usize * height as usize * 4];
    for y in 0..height {
        for x in 0..width {
            let mut totals = [0_u32; 4];
            for offset_y in 0..2 {
                for offset_x in 0..2 {
                    let source_x = (x * 2 + offset_x).min(source.width - 1);
                    let source_y = (y * 2 + offset_y).min(source.height - 1);
                    let offset =
                        (source_y as usize * source.width as usize + source_x as usize) * 4;
                    for (total, channel) in
                        totals.iter_mut().zip(&source.pixels[offset..offset + 4])
                    {
                        *total += u32::from(*channel);
                    }
                }
            }
            let target = (y as usize * width as usize + x as usize) * 4;
            for (pixel, total) in pixels[target..target + 4].iter_mut().zip(totals) {
                *pixel = u8::try_from((total + 2) / 4).unwrap_or(255);
            }
        }
    }
    WebGlTextureLevel {
        width,
        height,
        internal_format: source.internal_format,
        format: source.format,
        kind: source.kind,
        pixels,
    }
}

fn triangle_is_front(state: &WebGlState, a: &GlslVertex, b: &GlslVertex, c: &GlslVertex) -> bool {
    let area = (b.ndc[0] - a.ndc[0]) * (c.ndc[1] - a.ndc[1])
        - (b.ndc[1] - a.ndc[1]) * (c.ndc[0] - a.ndc[0]);
    let counter_clockwise = area > 0.0;
    if state.front_face == 0x0901 {
        counter_clockwise
    } else {
        !counter_clockwise
    }
}

fn triangle_is_culled(state: &WebGlState, front: bool) -> bool {
    if !state.cull_enabled {
        return false;
    }
    match state.cull_mode {
        0x0404 => front,
        0x0405 => !front,
        0x0408 => true,
        _ => false,
    }
}

#[allow(clippy::float_cmp)]
fn depth_passes(function: u32, incoming: f32, stored: f32) -> bool {
    match function {
        0x0201 => incoming < stored,
        0x0202 => incoming == stored,
        0x0203 => incoming <= stored,
        0x0204 => incoming > stored,
        0x0205 => incoming != stored,
        0x0206 => incoming >= stored,
        0x0207 => true,
        _ => false,
    }
}

#[allow(clippy::float_cmp)]
fn gpu_depth_passes(function: GpuCompareFunction, incoming: f32, stored: f32) -> bool {
    match function {
        GpuCompareFunction::Never => false,
        GpuCompareFunction::Less => incoming < stored,
        GpuCompareFunction::Equal => incoming == stored,
        GpuCompareFunction::LessEqual => incoming <= stored,
        GpuCompareFunction::Greater => incoming > stored,
        GpuCompareFunction::NotEqual => incoming != stored,
        GpuCompareFunction::GreaterEqual => incoming >= stored,
        GpuCompareFunction::Always => true,
    }
}

fn blend_factor_value(
    factor: GpuBlendFactor,
    source: [u8; 4],
    destination: [u8; 4],
    constant: [u8; 4],
    channel: usize,
) -> u8 {
    let one_minus = |value: u8| u8::MAX - value;
    match factor {
        GpuBlendFactor::Zero => 0,
        GpuBlendFactor::One => u8::MAX,
        GpuBlendFactor::Src => source[channel],
        GpuBlendFactor::OneMinusSrc => one_minus(source[channel]),
        GpuBlendFactor::SrcAlpha => source[3],
        GpuBlendFactor::OneMinusSrcAlpha => one_minus(source[3]),
        GpuBlendFactor::Dst => destination[channel],
        GpuBlendFactor::OneMinusDst => one_minus(destination[channel]),
        GpuBlendFactor::DstAlpha => destination[3],
        GpuBlendFactor::OneMinusDstAlpha => one_minus(destination[3]),
        GpuBlendFactor::SrcAlphaSaturated => {
            if channel == 3 {
                u8::MAX
            } else {
                source[3].min(one_minus(destination[3]))
            }
        }
        GpuBlendFactor::ConstantColor => constant[channel],
        GpuBlendFactor::OneMinusConstantColor => one_minus(constant[channel]),
        GpuBlendFactor::ConstantAlpha => constant[3],
        GpuBlendFactor::OneMinusConstantAlpha => one_minus(constant[3]),
    }
}

fn scale_u8(value: u8, factor: u8) -> u8 {
    u8::try_from((u16::from(value) * u16::from(factor) + 127) / 255).unwrap_or_default()
}

fn blend_rgba(mode: GpuBlendMode, source: [u8; 4], destination: [u8; 4]) -> [u8; 4] {
    let (color_source, color_destination, alpha_source, alpha_destination) = mode.factors();
    let (color_operation, alpha_operation) = mode.operations();
    let constant = mode.constant();
    std::array::from_fn(|channel| {
        let (source_factor, destination_factor) = if channel == 3 {
            (alpha_source, alpha_destination)
        } else {
            (color_source, color_destination)
        };
        let blended_source = scale_u8(
            source[channel],
            blend_factor_value(source_factor, source, destination, constant, channel),
        );
        let blended_destination = scale_u8(
            destination[channel],
            blend_factor_value(destination_factor, source, destination, constant, channel),
        );
        match if channel == 3 {
            alpha_operation
        } else {
            color_operation
        } {
            GpuBlendOperation::Add => blended_source.saturating_add(blended_destination),
            GpuBlendOperation::Subtract => blended_source.saturating_sub(blended_destination),
            GpuBlendOperation::ReverseSubtract => {
                blended_destination.saturating_sub(blended_source)
            }
            GpuBlendOperation::Min => blended_source.min(blended_destination),
            GpuBlendOperation::Max => blended_source.max(blended_destination),
        }
    })
}

const fn comparison_passes_u32(function: u32, incoming: u32, stored: u32) -> bool {
    match function {
        0x0201 => incoming < stored,
        0x0202 => incoming == stored,
        0x0203 => incoming <= stored,
        0x0204 => incoming > stored,
        0x0205 => incoming != stored,
        0x0206 => incoming >= stored,
        0x0207 => true,
        _ => false,
    }
}

const fn apply_stencil_op(operation: u32, stored: u32, reference: u32, mask: u32) -> u32 {
    let replacement = match operation {
        0x1E01 => reference,
        0x1E02 => {
            if stored == 0xFF {
                0xFF
            } else {
                stored + 1
            }
        }
        0x1E03 => stored.saturating_sub(1),
        0x150A => !stored & 0xFF,
        0x8507 => stored.wrapping_add(1) & 0xFF,
        0x8508 => stored.wrapping_sub(1) & 0xFF,
        _ => stored,
    };
    (stored & !mask) | (replacement & mask)
}

fn build_glsl_textures<'a>(
    state: &'a WebGlState,
    program: &GlslProgram,
) -> HashMap<u32, Texture2D<'a>> {
    let mut textures = HashMap::new();
    for (_, unit) in program.sampler_units() {
        let Some(id) = state.texture_bindings.get(&(unit, 0x0DE1)) else {
            continue;
        };
        let Some(texture) = state.textures.get(id) else {
            continue;
        };
        let Some(level) = texture.levels.get(&(0x0DE1, 0)) else {
            continue;
        };
        textures.insert(
            unit,
            Texture2D {
                width: level.width,
                height: level.height,
                pixels: &level.pixels,
                min_filter: texture.min_filter,
                mag_filter: texture.mag_filter,
                wrap_s: texture.wrap_s,
                wrap_t: texture.wrap_t,
            },
        );
    }
    textures
}

#[allow(clippy::similar_names)]
fn varying_weight_derivatives(
    weights: [f32; 3],
    inverse_perspective: f32,
    clip_w: [f32; 3],
    barycentric_dx: [f32; 3],
    barycentric_dy: [f32; 3],
) -> ([f32; 3], [f32; 3]) {
    let derivative = |barycentric: [f32; 3], weights: [f32; 3]| {
        let perspective = [
            barycentric[0] / clip_w[0],
            barycentric[1] / clip_w[1],
            barycentric[2] / clip_w[2],
        ];
        let perspective_derivative = perspective[0] + perspective[1] + perspective[2];
        [
            (perspective[0] - weights[0] * perspective_derivative) * inverse_perspective,
            (perspective[1] - weights[1] * perspective_derivative) * inverse_perspective,
            (perspective[2] - weights[2] * perspective_derivative) * inverse_perspective,
        ]
    };
    (
        derivative(barycentric_dx, weights),
        derivative(barycentric_dy, weights),
    )
}

#[allow(clippy::similar_names)]
fn interpolate_varying_derivatives(
    a: &GlslVertex,
    b: &GlslVertex,
    c: &GlslVertex,
    weight_derivatives: ([f32; 3], [f32; 3]),
    input_dx: &mut HashMap<String, Vec<f32>>,
    input_dy: &mut HashMap<String, Vec<f32>>,
) -> Result<(), GlslShaderError> {
    let (weights_dx, weights_dy) = weight_derivatives;
    for (name, first) in &a.varyings {
        let second = b.varyings.get(name);
        let third = c.varyings.get(name);
        let dx = input_dx.get_mut(name).ok_or_else(|| {
            GlslShaderError::Runtime(format!("varying derivative '{name}' was not initialized"))
        })?;
        let dy = input_dy.get_mut(name).ok_or_else(|| {
            GlslShaderError::Runtime(format!("varying derivative '{name}' was not initialized"))
        })?;
        for (component, first) in first.iter().enumerate() {
            let second = second
                .and_then(|values| values.get(component))
                .copied()
                .unwrap_or(0.0);
            let third = third
                .and_then(|values| values.get(component))
                .copied()
                .unwrap_or(0.0);
            dx[component] = first * weights_dx[0] + second * weights_dx[1] + third * weights_dx[2];
            dy[component] = first * weights_dy[0] + second * weights_dy[1] + third * weights_dy[2];
        }
    }
    Ok(())
}

fn gpu_stencil_compare(compare: GpuCompareFunction, reference: u8, stored: u8, mask: u8) -> bool {
    let reference = reference & mask;
    let stored = stored & mask;
    match compare {
        GpuCompareFunction::Never => false,
        GpuCompareFunction::Less => reference < stored,
        GpuCompareFunction::Equal => reference == stored,
        GpuCompareFunction::LessEqual => reference <= stored,
        GpuCompareFunction::Greater => reference > stored,
        GpuCompareFunction::NotEqual => reference != stored,
        GpuCompareFunction::GreaterEqual => reference >= stored,
        GpuCompareFunction::Always => true,
    }
}

fn apply_gpu_stencil_operation(
    operation: GpuStencilOperation,
    stored: u8,
    reference: u8,
    mask: u8,
) -> u8 {
    let updated = match operation {
        GpuStencilOperation::Keep => stored,
        GpuStencilOperation::Zero => 0,
        GpuStencilOperation::Replace => reference,
        GpuStencilOperation::IncrementClamp => stored.saturating_add(1),
        GpuStencilOperation::DecrementClamp => stored.saturating_sub(1),
        GpuStencilOperation::Invert => !stored,
        GpuStencilOperation::IncrementWrap => stored.wrapping_add(1),
        GpuStencilOperation::DecrementWrap => stored.wrapping_sub(1),
    };
    (stored & !mask) | (updated & mask)
}

fn framebuffer_attachment_buffers(
    renderbuffers: &mut HashMap<u32, WebGlRenderbuffer>,
    depth_attachment: Option<u32>,
    stencil_attachment: Option<u32>,
    width: u32,
    height: u32,
) -> (Option<&mut [f32]>, Option<&mut [u8]>) {
    let pixels = width
        .checked_mul(height)
        .and_then(|count| usize::try_from(count).ok());
    let mut depth = None;
    let mut stencil = None;
    for (id, renderbuffer) in renderbuffers.iter_mut() {
        if Some(*id) == depth_attachment
            && renderbuffer.width == width
            && renderbuffer.height == height
            && Some(renderbuffer.depth.len()) == pixels
        {
            depth = Some(renderbuffer.depth.as_mut_slice());
        }
        if Some(*id) == stencil_attachment
            && renderbuffer.width == width
            && renderbuffer.height == height
            && Some(renderbuffer.stencil.len()) == pixels
        {
            stencil = Some(renderbuffer.stencil.as_mut_slice());
        }
    }
    (depth, stencil)
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::similar_names
)]
fn collect_glsl_fragments(
    state: &WebGlState,
    program: &GlslProgram,
    textures: &HashMap<u32, Texture2D<'_>>,
    vertices: &[GlslVertex],
    canvas_width: u32,
    canvas_height: u32,
    native_destination: Option<&[u8]>,
    gpu_blend: &mut NativeGpuBlendState,
    adapter: &mut WebGlAdapterDiagnostics,
) -> Result<GlslRenderOutput, GlslShaderError> {
    let width = canvas_width as usize;
    let height = canvas_height as usize;
    let (left, right, top_row, bottom_row) = if state.scissor_enabled {
        let [x, y, scissor_width, scissor_height] = state.scissor;
        let left = x.max(0) as usize;
        let right =
            (i64::from(x) + i64::from(scissor_width)).clamp(0, i64::from(canvas_width)) as usize;
        let bottom = y.max(0) as usize;
        let top =
            (i64::from(y) + i64::from(scissor_height)).clamp(0, i64::from(canvas_height)) as usize;
        (
            left.min(width),
            right.min(width),
            height.saturating_sub(top),
            height.saturating_sub(bottom),
        )
    } else {
        (0, width, 0, height)
    };
    let batch_active = gpu_blend.batch.as_ref().is_some_and(|batch| {
        batch.session.width() == canvas_width && batch.session.height() == canvas_height
    });
    let gpu_requested = std::env::var_os("RW_GPU_FRAGMENTS").is_some_and(|value| value != "0");
    let defer_requested =
        batch_active || std::env::var_os("RW_GPU_DEFER_BLEND").is_some_and(|value| value != "0");
    let native_blend = (native_destination.is_some() || batch_active)
        && gpu_native_composite_admission(state, canvas_width, canvas_height, vertices)
        && (state.blend_enabled || state.stencil_enabled);
    let gpu_admitted =
        native_blend || gpu_fragment_admission(state, canvas_width, canvas_height, vertices);
    let cpu_fallback_reason = if !gpu_requested {
        "gpu_path_opt_in_disabled"
    } else if !gpu_admitted {
        "gpu_admission_state_unsupported"
    } else if native_blend {
        "gpu_compositor_unavailable"
    } else {
        "gpu_renderer_unavailable"
    };
    if std::env::var_os("RW_GPU_TRACE").is_some() {
        eprintln!(
            "gpu fragment admission={gpu_admitted} native_blend={native_blend} viewport={:?} depth={} depth_func=0x{:04x} depth_clear={} depth_mask={} stencil={} blend={} scissor={} cull={} mask={:?}",
            state.viewport,
            state.depth_enabled,
            state.depth_func,
            state.depth_clear,
            state.depth_mask,
            state.stencil_enabled,
            state.blend_enabled,
            state.scissor_enabled,
            state.cull_enabled,
            state.color_mask,
        );
    }
    let mut flush_before_fragments = false;
    if gpu_admitted {
        let selected = select_gpu_vertices(state, vertices);
        let hardware_vertices = gpu_vertices(&selected);
        if native_blend {
            let native_depth = gpu_native_depth_state(state)
                .ok_or_else(|| GlslShaderError::Runtime("invalid native depth state".to_owned()))?;
            let native_depth_seed = gpu_native_depth_seed(state, canvas_width, canvas_height)
                .ok_or_else(|| GlslShaderError::Runtime("invalid native depth seed".to_owned()))?;
            let native_stencil = gpu_native_stencil_state(state).ok_or_else(|| {
                GlslShaderError::Runtime("invalid native stencil state".to_owned())
            })?;
            let native_stencil_seed = gpu_native_stencil_seed(state, canvas_width, canvas_height);
            let blend = if state.blend_enabled {
                state.blend
            } else {
                GpuBlendMode::PremultipliedReplace
            };
            let scissor = gpu_composite_scissor(state, canvas_width, canvas_height)
                .ok_or_else(|| GlslShaderError::Runtime("invalid native scissor".to_owned()))?;
            let scissor = match scissor {
                GpuScissor::Disabled => None,
                GpuScissor::Rect(rectangle) => Some(rectangle),
            };
            let color_mask_bits = state
                .color_mask
                .iter()
                .enumerate()
                .fold(0_u8, |bits, (channel, enabled)| {
                    bits | (u8::from(*enabled) << channel)
                });
            let defer = defer_requested;
            if defer {
                if gpu_blend.batch.is_none()
                    && let Some(destination) = native_destination
                    && let Some(session) = GpuCompositeSession::new_with_depth_stencil(
                        canvas_width,
                        canvas_height,
                        destination,
                        Some(&native_depth_seed),
                        native_stencil_seed.as_deref(),
                    )
                {
                    gpu_blend.batch = Some(NativeBlendBatch {
                        session,
                        destination: destination.to_vec(),
                        depth_buffer: native_depth_seed,
                        stencil_buffer: native_stencil_seed,
                        draws: Vec::new(),
                    });
                }
                let pushed = gpu_blend.batch.as_mut().is_some_and(|batch| {
                    batch.session.push_with_render_state(
                        program,
                        &hardware_vertices,
                        textures,
                        blend,
                        scissor,
                        native_depth,
                        native_stencil,
                        color_mask_bits,
                    )
                });
                if pushed {
                    let batch = gpu_blend.batch.as_mut().expect("created batch");
                    batch.draws.push(QueuedNativeBlend {
                        program: program.replay_snapshot(),
                        vertices: selected,
                        textures: textures
                            .iter()
                            .map(|(unit, texture)| (*unit, OwnedNativeTexture::capture(*texture)))
                            .collect(),
                        blend,
                        depth: native_depth,
                        stencil: native_stencil,
                        color_mask: state.color_mask,
                    });
                    adapter.record_gpu_path(true);
                    return Ok(GlslRenderOutput::DeferredGpu);
                }
                let had_prior_draws = gpu_blend
                    .batch
                    .as_ref()
                    .is_some_and(|batch| !batch.draws.is_empty());
                if had_prior_draws {
                    flush_before_fragments = true;
                } else {
                    gpu_blend.batch = None;
                }
            } else {
                let destination = native_destination.ok_or_else(|| {
                    GlslShaderError::Runtime("native blend destination disappeared".to_owned())
                })?;
                if gpu_blend.compositor.as_ref().is_none_or(|compositor| {
                    compositor.width() != canvas_width || compositor.height() != canvas_height
                }) {
                    gpu_blend.compositor = GpuCompositor::new(canvas_width, canvas_height);
                }
                let frame = gpu_blend.compositor.as_mut().and_then(|compositor| {
                    compositor.render_with_state(
                        program,
                        &hardware_vertices,
                        textures,
                        renderweave_glsl::gpu::GpuCompositorState {
                            composition: renderweave_glsl::gpu::GpuComposition {
                                destination,
                                blend,
                                scissor,
                                color_mask: color_mask_bits,
                            },
                            depth: Some(&native_depth_seed),
                            stencil: native_stencil_seed.as_deref(),
                            depth_state: native_depth,
                            stencil_state: native_stencil,
                        },
                    )
                });
                if std::env::var_os("RW_GPU_TRACE").is_some() {
                    eprintln!("gpu render_gpu_composited_success={}", frame.is_some());
                }
                if let Some(mut frame) = frame {
                    if !state.depth_enabled && !state.stencil_enabled {
                        reconcile_native_blend_edges(
                            program,
                            textures,
                            &selected,
                            destination,
                            &mut frame,
                            blend,
                            state.color_mask,
                        )?;
                    }
                    adapter.record_gpu_path(false);
                    return Ok(GlslRenderOutput::CompositedGpu(frame));
                }
            }
        } else {
            let frame = if selected.len() > 3 && state.depth_enabled {
                program.render_gpu_depth_tested(
                    &hardware_vertices,
                    textures,
                    canvas_width,
                    canvas_height,
                )
            } else {
                program.render_gpu(&hardware_vertices, textures, canvas_width, canvas_height)
            };
            if std::env::var_os("RW_GPU_TRACE").is_some() {
                eprintln!("gpu render_gpu_success={}", frame.is_some());
            }
            if let Some(mut frame) = frame {
                if std::env::var_os("RW_GPU_RECONCILE").is_some_and(|value| value != "0") {
                    reconcile_gpu_coverage(program, textures, &selected, &mut frame)?;
                }
                let front = selected.len() == 3
                    && triangle_is_front(state, &selected[0], &selected[1], &selected[2]);
                adapter.record_gpu_path(false);
                return Ok(GlslRenderOutput::Gpu(frame, front));
            }
        }
    }
    let mut writes = Vec::new();
    let mut fragments = program.fragment_executor(textures)?;
    let uses_derivatives = fragments.uses_derivatives();
    let mut inputs: HashMap<String, Vec<f32>> = vertices
        .first()
        .map(|vertex| {
            vertex
                .varyings
                .iter()
                .map(|(name, values)| (name.clone(), vec![0.0; values.len()]))
                .collect()
        })
        .unwrap_or_default();
    let mut input_dx = if uses_derivatives {
        inputs
            .iter()
            .map(|(name, values)| (name.clone(), vec![0.0; values.len()]))
            .collect::<HashMap<_, _>>()
    } else {
        HashMap::new()
    };
    let mut input_dy = input_dx.clone();
    let left_i32 = i32::try_from(left).unwrap_or(i32::MAX);
    let top_i32 = i32::try_from(top_row).unwrap_or(i32::MAX);
    for triangle in vertices.as_chunks::<3>().0 {
        let (a, b, c) = (&triangle[0], &triangle[1], &triangle[2]);
        let front = triangle_is_front(state, a, b, c);
        if triangle_is_culled(state, front) {
            continue;
        }
        let (ax, ay) = a.screen;
        let (bx, by) = b.screen;
        let (cx, cy) = c.screen;
        let denominator = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
        if denominator.abs() < 1.0e-8 {
            continue;
        }
        let inverse_denominator = 1.0 / denominator;
        let dl0_dx = (by - cy) * inverse_denominator;
        let dl0_dy = (cx - bx) * inverse_denominator;
        let dl1_dx = (cy - ay) * inverse_denominator;
        let dl1_dy = (ax - cx) * inverse_denominator;
        let (dl2_dx, dl2_dy) = (-dl0_dx - dl1_dx, -dl0_dy - dl1_dy);
        let min_x = ax.min(bx).min(cx).floor() as i32;
        let max_x = ax.max(bx).max(cx).ceil() as i32;
        let min_y = ay.min(by).min(cy).floor() as i32;
        let max_y = ay.max(by).max(cy).ceil() as i32;
        let start_x = usize::try_from(min_x.max(left_i32))
            .unwrap_or(left)
            .max(left);
        let end_x = usize::try_from(max_x.max(0)).unwrap_or(right).min(right);
        let start_y = usize::try_from(min_y.max(top_i32))
            .unwrap_or(top_row)
            .max(top_row);
        let end_y = usize::try_from(max_y.max(0))
            .unwrap_or(bottom_row)
            .min(bottom_row);
        for y in start_y..end_y {
            for x in start_x..end_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let l0 = ((by - cy) * (px - cx) + (cx - bx) * (py - cy)) / denominator;
                if l0 < -1.0e-6 {
                    continue;
                }
                let l1 = ((cy - ay) * (px - cx) + (ax - cx) * (py - cy)) / denominator;
                if l1 < -1.0e-6 {
                    continue;
                }
                let l2 = 1.0 - l0 - l1;
                if l2 < -1.0e-6 {
                    continue;
                }
                let p0 = l0 / a.clip_w;
                let p1 = l1 / b.clip_w;
                let p2 = l2 / c.clip_w;
                let perspective = p0 + p1 + p2;
                if perspective.abs() < f32::EPSILON {
                    continue;
                }
                let weights = [p0 / perspective, p1 / perspective, p2 / perspective];
                let inverse_perspective = 1.0 / perspective;
                let (weights_dx, weights_dy) = varying_weight_derivatives(
                    weights,
                    inverse_perspective,
                    [a.clip_w, b.clip_w, c.clip_w],
                    [dl0_dx, dl1_dx, dl2_dx],
                    [dl0_dy, dl1_dy, dl2_dy],
                );
                let depth = l0 * a.depth + l1 * b.depth + l2 * c.depth;
                for (name, first) in &a.varyings {
                    let second = b.varyings.get(name);
                    let third = c.varyings.get(name);
                    let Some(values) = inputs.get_mut(name) else {
                        return Err(GlslShaderError::Runtime(format!(
                            "interpolated varying '{name}' was not initialized"
                        )));
                    };
                    for (component, first) in first.iter().enumerate() {
                        values[component] = first * weights[0]
                            + second
                                .and_then(|values| values.get(component))
                                .copied()
                                .unwrap_or(0.0)
                                * weights[1]
                            + third
                                .and_then(|values| values.get(component))
                                .copied()
                                .unwrap_or(0.0)
                                * weights[2];
                    }
                }
                if uses_derivatives {
                    interpolate_varying_derivatives(
                        a,
                        b,
                        c,
                        (weights_dx, weights_dy),
                        &mut input_dx,
                        &mut input_dy,
                    )?;
                }
                let rendered = if uses_derivatives {
                    fragments.execute_with_derivatives(
                        &inputs,
                        &input_dx,
                        &input_dy,
                        [px, py, 0.0, 1.0],
                    )?
                } else {
                    fragments.execute(&inputs, [px, py, 0.0, 1.0])?
                };
                if let Some(mut color) = rendered {
                    for channel in &mut color {
                        *channel = channel.clamp(0.0, 1.0);
                    }
                    writes.push(GlslFragment {
                        x: x as u32,
                        y: y as u32,
                        color,
                        depth,
                        front,
                    });
                }
            }
        }
    }
    adapter.record_cpu_fallback(cpu_fallback_reason);
    Ok(if flush_before_fragments {
        GlslRenderOutput::FlushThenFragments(writes)
    } else {
        GlslRenderOutput::Fragments(writes)
    })
}

fn gpu_native_composite_destination(inner: &CanvasInner) -> Option<Vec<u8>> {
    if std::env::var_os("RW_GPU_FRAGMENTS").is_none_or(|value| value == "0")
        || std::env::var_os("RW_GPU_RECONCILE").is_some_and(|value| value != "0")
    {
        return None;
    }
    if inner.webgl.bound_framebuffer == 0 {
        let width = inner.width;
        let height = inner.height;
        if !gpu_native_composite_state_admission(&inner.webgl, width, height) {
            return None;
        }
        let data = inner.pixmap.data();
        let expected = usize::try_from(width.checked_mul(height)?.checked_mul(4)?).ok()?;
        return (data.len() == expected
            && data
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == u8::MAX))
        .then(|| data.to_vec());
    }
    let (width, height) = framebuffer_color_dimensions(&inner.webgl)?;
    if !gpu_native_composite_state_admission(&inner.webgl, width, height) {
        return None;
    }
    let framebuffer = inner
        .webgl
        .framebuffers
        .get(&inner.webgl.bound_framebuffer)?;
    let color = framebuffer.color.as_ref()?;
    let source = inner
        .webgl
        .textures
        .get(&color.texture)?
        .levels
        .get(&(0x0DE1, color.level))?
        .pixels
        .as_slice();
    let expected = usize::try_from(width.checked_mul(height)?.checked_mul(4)?).ok()?;
    if source.len() != expected {
        return None;
    }
    let row_bytes = usize::try_from(width.checked_mul(4)?).ok()?;
    let height = usize::try_from(height).ok()?;
    let mut top_down = vec![0_u8; expected];
    for row in 0..height {
        let source_offset = (height - 1 - row).checked_mul(row_bytes)?;
        let target_offset = row.checked_mul(row_bytes)?;
        top_down[target_offset..target_offset + row_bytes]
            .copy_from_slice(&source[source_offset..source_offset + row_bytes]);
    }
    Some(top_down)
}

fn gpu_native_composite_admission(
    state: &WebGlState,
    width: u32,
    height: u32,
    vertices: &[GlslVertex],
) -> bool {
    gpu_native_composite_state_admission(state, width, height)
        && !vertices.is_empty()
        && vertices.len().is_multiple_of(3)
}

fn gpu_native_composite_state_admission(state: &WebGlState, width: u32, height: u32) -> bool {
    (state.blend_enabled || (state.bound_framebuffer == 0 && state.color_mask == [true; 4]))
        && (!state.depth_enabled
            || (GpuCompareFunction::from_webgl(state.depth_func).is_some()
                && gpu_native_depth_target_supported(state, width, height)))
        && gpu_native_stencil_state(state).is_some()
        && gpu_native_stencil_target_supported(state, width, height)
        && state.viewport
            == [
                0,
                0,
                i32::try_from(width).unwrap_or(i32::MAX),
                i32::try_from(height).unwrap_or(i32::MAX),
            ]
        && gpu_composite_scissor(state, width, height).is_some()
}

const fn webgl_blend_factor(code: u32) -> Option<GpuBlendFactor> {
    Some(match code {
        0x0000 => GpuBlendFactor::Zero,
        0x0001 => GpuBlendFactor::One,
        0x0300 => GpuBlendFactor::Src,
        0x0301 => GpuBlendFactor::OneMinusSrc,
        0x0302 => GpuBlendFactor::SrcAlpha,
        0x0303 => GpuBlendFactor::OneMinusSrcAlpha,
        0x0304 => GpuBlendFactor::DstAlpha,
        0x0305 => GpuBlendFactor::OneMinusDstAlpha,
        0x0306 => GpuBlendFactor::Dst,
        0x0307 => GpuBlendFactor::OneMinusDst,
        0x0308 => GpuBlendFactor::SrcAlphaSaturated,
        0x8001 => GpuBlendFactor::ConstantColor,
        0x8002 => GpuBlendFactor::OneMinusConstantColor,
        0x8003 => GpuBlendFactor::ConstantAlpha,
        0x8004 => GpuBlendFactor::OneMinusConstantAlpha,
        _ => return None,
    })
}

const fn webgl_blend_operation(code: u32) -> Option<GpuBlendOperation> {
    Some(match code {
        0x8006 => GpuBlendOperation::Add,
        0x8007 => GpuBlendOperation::Min,
        0x8008 => GpuBlendOperation::Max,
        0x800A => GpuBlendOperation::Subtract,
        0x800B => GpuBlendOperation::ReverseSubtract,
        _ => return None,
    })
}

const fn is_constant_color_factor(factor: GpuBlendFactor) -> bool {
    matches!(
        factor,
        GpuBlendFactor::ConstantColor | GpuBlendFactor::OneMinusConstantColor
    )
}

const fn is_constant_alpha_factor(factor: GpuBlendFactor) -> bool {
    matches!(
        factor,
        GpuBlendFactor::ConstantAlpha | GpuBlendFactor::OneMinusConstantAlpha
    )
}

const fn blend_constants_compatible(recipe: GpuBlendState) -> bool {
    let has_color = is_constant_color_factor(recipe.color_source)
        || is_constant_color_factor(recipe.color_destination);
    let has_alpha = is_constant_alpha_factor(recipe.color_source)
        || is_constant_alpha_factor(recipe.color_destination);
    !(has_color && has_alpha)
}

const fn source_over_blend_recipe() -> GpuBlendState {
    GpuBlendState {
        color_source: GpuBlendFactor::SrcAlpha,
        color_destination: GpuBlendFactor::OneMinusSrcAlpha,
        alpha_source: GpuBlendFactor::One,
        alpha_destination: GpuBlendFactor::OneMinusSrcAlpha,
        color_operation: GpuBlendOperation::Add,
        alpha_operation: GpuBlendOperation::Add,
        blend_constant: [0; 4],
    }
}

const fn named_webgl_blend_mode(recipe: GpuBlendState) -> Option<GpuBlendMode> {
    if !matches!(recipe.color_operation, GpuBlendOperation::Add)
        || !matches!(recipe.alpha_operation, GpuBlendOperation::Add)
    {
        return None;
    }
    let mode = match (
        recipe.color_source,
        recipe.color_destination,
        recipe.alpha_source,
        recipe.alpha_destination,
    ) {
        (
            GpuBlendFactor::SrcAlpha,
            GpuBlendFactor::OneMinusSrcAlpha,
            GpuBlendFactor::One,
            GpuBlendFactor::OneMinusSrcAlpha,
        ) => GpuBlendMode::SourceOver,
        (
            GpuBlendFactor::SrcAlpha,
            GpuBlendFactor::One,
            GpuBlendFactor::One,
            GpuBlendFactor::One,
        ) => GpuBlendMode::Additive,
        (
            GpuBlendFactor::One,
            GpuBlendFactor::OneMinusSrcAlpha,
            GpuBlendFactor::One,
            GpuBlendFactor::OneMinusSrcAlpha,
        ) => GpuBlendMode::PremultipliedSourceOver,
        (GpuBlendFactor::One, GpuBlendFactor::One, GpuBlendFactor::One, GpuBlendFactor::One) => {
            GpuBlendMode::PremultipliedAdditive
        }
        (GpuBlendFactor::Zero, GpuBlendFactor::Src, GpuBlendFactor::Zero, GpuBlendFactor::Src) => {
            GpuBlendMode::Multiply
        }
        (
            GpuBlendFactor::Zero,
            GpuBlendFactor::Src,
            GpuBlendFactor::Zero,
            GpuBlendFactor::SrcAlpha,
        ) => GpuBlendMode::PremultipliedMultiply,
        (
            GpuBlendFactor::One,
            GpuBlendFactor::OneMinusSrc,
            GpuBlendFactor::One,
            GpuBlendFactor::OneMinusSrcAlpha,
        ) => GpuBlendMode::Screen,
        (
            GpuBlendFactor::Zero,
            GpuBlendFactor::OneMinusSrc,
            GpuBlendFactor::Zero,
            GpuBlendFactor::One,
        ) => GpuBlendMode::Subtractive,
        _ => return None,
    };
    Some(mode)
}

fn apply_blend_recipe(state: &mut WebGlState) {
    state.blend = named_webgl_blend_mode(state.blend_recipe)
        .unwrap_or(GpuBlendMode::Custom(state.blend_recipe));
}

const fn legacy_webgl_blend_mode(blend: GpuBlendMode) -> BlendMode {
    match blend {
        GpuBlendMode::Additive | GpuBlendMode::PremultipliedAdditive => BlendMode::Plus,
        GpuBlendMode::Custom(state)
            if matches!(state.color_operation, GpuBlendOperation::Add)
                && matches!(state.alpha_operation, GpuBlendOperation::Add)
                && matches!(
                    state.color_source,
                    GpuBlendFactor::SrcAlpha | GpuBlendFactor::One
                )
                && matches!(state.color_destination, GpuBlendFactor::One) =>
        {
            BlendMode::Plus
        }
        _ => BlendMode::SourceOver,
    }
}

fn gpu_native_depth_state(state: &WebGlState) -> Option<GpuDepthState> {
    let framebuffer_has_depth = state.bound_framebuffer == 0
        || state
            .framebuffers
            .get(&state.bound_framebuffer)
            .is_some_and(|framebuffer| framebuffer.depth_renderbuffer.is_some());
    if !state.depth_enabled || !framebuffer_has_depth {
        return Some(GpuDepthState::default());
    }
    Some(GpuDepthState {
        compare: GpuCompareFunction::from_webgl(state.depth_func)?,
        write: state.depth_mask,
    })
}

fn gpu_native_stencil_seed(state: &WebGlState, width: u32, height: u32) -> Option<Vec<u8>> {
    if !gpu_stencil_supported() {
        return None;
    }
    let width_usize = usize::try_from(width).ok()?;
    let height_usize = usize::try_from(height).ok()?;
    let pixels = width
        .checked_mul(height)
        .and_then(|count| usize::try_from(count).ok())?;
    if state.bound_framebuffer == 0 {
        return (state.stencil_buffer.len() == pixels).then(|| state.stencil_buffer.clone());
    }
    let stencil_id = state
        .framebuffers
        .get(&state.bound_framebuffer)?
        .stencil_renderbuffer?;
    let renderbuffer = state.renderbuffers.get(&stencil_id)?;
    if renderbuffer.width != width
        || renderbuffer.height != height
        || renderbuffer.stencil.len() != pixels
    {
        return None;
    }
    let mut top_down = vec![0; pixels];
    for row in 0..height_usize {
        let storage_row = height_usize.checked_sub(row + 1)?;
        let source = storage_row.checked_mul(width_usize)?;
        let target = row.checked_mul(width_usize)?;
        top_down[target..target + width_usize]
            .copy_from_slice(&renderbuffer.stencil[source..source + width_usize]);
    }
    Some(top_down)
}

fn gpu_native_stencil_target_supported(state: &WebGlState, width: u32, height: u32) -> bool {
    let Some(pixels) = width
        .checked_mul(height)
        .and_then(|count| usize::try_from(count).ok())
    else {
        return false;
    };
    if state.bound_framebuffer == 0 {
        return state.stencil_buffer.len() == pixels;
    }
    let Some(framebuffer) = state.framebuffers.get(&state.bound_framebuffer) else {
        return false;
    };
    let Some(stencil_id) = framebuffer.stencil_renderbuffer else {
        return true;
    };
    state
        .renderbuffers
        .get(&stencil_id)
        .is_some_and(|renderbuffer| {
            renderbuffer.width == width
                && renderbuffer.height == height
                && renderbuffer.stencil.len() == pixels
        })
}

fn gpu_native_stencil_state(state: &WebGlState) -> Option<GpuStencilState> {
    if !state.stencil_enabled {
        return Some(GpuStencilState::default());
    }
    if !gpu_stencil_supported() {
        return None;
    }
    if state.bound_framebuffer != 0 {
        let framebuffer = state.framebuffers.get(&state.bound_framebuffer)?;
        let Some(stencil_id) = framebuffer.stencil_renderbuffer else {
            return Some(GpuStencilState::default());
        };
        let renderbuffer = state.renderbuffers.get(&stencil_id)?;
        let pixels = usize::try_from(renderbuffer.width.checked_mul(renderbuffer.height)?).ok()?;
        if renderbuffer.stencil.len() != pixels {
            return None;
        }
    }
    webgl_stencil_state(state)
}

fn webgl_stencil_state(state: &WebGlState) -> Option<GpuStencilState> {
    let face = |compare, fail, depth_fail, pass| {
        Some(GpuStencilFaceState {
            compare: GpuCompareFunction::from_webgl(compare)?,
            fail_operation: GpuStencilOperation::from_webgl(fail)?,
            depth_fail_operation: GpuStencilOperation::from_webgl(depth_fail)?,
            pass_operation: GpuStencilOperation::from_webgl(pass)?,
        })
    };
    let low_byte = |value: u32| u8::try_from(value & 0xFF).ok();
    Some(GpuStencilState {
        enabled: true,
        front_face: if state.front_face == 0x0901 {
            GpuFrontFace::CounterClockwise
        } else {
            GpuFrontFace::Clockwise
        },
        front: face(
            state.stencil_front_func,
            state.stencil_fail,
            state.stencil_depth_fail,
            state.stencil_pass,
        )?,
        back: face(
            state.stencil_back_func,
            state.stencil_back_fail,
            state.stencil_back_depth_fail,
            state.stencil_back_pass,
        )?,
        read_mask: low_byte(state.stencil_value_mask)?,
        front_write_mask: low_byte(state.stencil_write_mask)?,
        back_write_mask: low_byte(state.stencil_back_write_mask)?,
        reference: low_byte(state.stencil_ref.cast_unsigned())?,
    })
}

fn gpu_native_depth_target_supported(state: &WebGlState, width: u32, height: u32) -> bool {
    let Some(pixels) = width
        .checked_mul(height)
        .and_then(|count| usize::try_from(count).ok())
    else {
        return false;
    };
    if state.bound_framebuffer == 0 {
        return state.depth_buffer.len() == pixels;
    }
    let Some(framebuffer) = state.framebuffers.get(&state.bound_framebuffer) else {
        return false;
    };
    let Some(depth_id) = framebuffer.depth_renderbuffer else {
        return true;
    };
    state
        .renderbuffers
        .get(&depth_id)
        .is_some_and(|renderbuffer| {
            renderbuffer.width == width
                && renderbuffer.height == height
                && renderbuffer.depth.len() == pixels
        })
}

fn gpu_native_depth_seed(state: &WebGlState, width: u32, height: u32) -> Option<Vec<f32>> {
    let width_usize = usize::try_from(width).ok()?;
    let height_usize = usize::try_from(height).ok()?;
    let pixels = width_usize.checked_mul(height_usize)?;
    if !gpu_native_depth_target_supported(state, width, height) {
        return None;
    }
    if state.bound_framebuffer == 0 {
        return Some(state.depth_buffer.clone());
    }
    let Some(depth_id) = state
        .framebuffers
        .get(&state.bound_framebuffer)
        .and_then(|framebuffer| framebuffer.depth_renderbuffer)
    else {
        return Some(vec![1.0; pixels]);
    };
    let storage = &state.renderbuffers.get(&depth_id)?.depth;
    let mut top_down = vec![0.0; pixels];
    for row in 0..height_usize {
        let storage_row = height_usize.checked_sub(row + 1)?;
        let source = storage_row.checked_mul(width_usize)?;
        let target = row.checked_mul(width_usize)?;
        top_down[target..target + width_usize]
            .copy_from_slice(&storage[source..source + width_usize]);
    }
    Some(top_down)
}

enum GpuScissor {
    Disabled,
    Rect([u32; 4]),
}

fn gpu_composite_scissor(state: &WebGlState, width: u32, height: u32) -> Option<GpuScissor> {
    if !state.scissor_enabled {
        return Some(GpuScissor::Disabled);
    }
    let target_width = i64::from(width);
    let target_height = i64::from(height);
    let [x, y, scissor_width, scissor_height] = state.scissor.map(i64::from);
    let left = x.clamp(0, target_width);
    let right = x.saturating_add(scissor_width).clamp(0, target_width);
    let bottom = y.clamp(0, target_height);
    let top = y.saturating_add(scissor_height).clamp(0, target_height);
    if left >= right || bottom >= top {
        return None;
    }
    Some(GpuScissor::Rect([
        u32::try_from(left).ok()?,
        u32::try_from(target_height - top).ok()?,
        u32::try_from(right - left).ok()?,
        u32::try_from(top - bottom).ok()?,
    ]))
}

fn gpu_fragment_admission(
    state: &WebGlState,
    width: u32,
    height: u32,
    vertices: &[GlslVertex],
) -> bool {
    if std::env::var_os("RW_GPU_FRAGMENTS").is_none_or(|value| value == "0")
        || vertices.is_empty()
        || !vertices.len().is_multiple_of(3)
        || state.viewport
            != [
                0,
                0,
                i32::try_from(width).unwrap_or(i32::MAX),
                i32::try_from(height).unwrap_or(i32::MAX),
            ]
    {
        return false;
    }
    let reconcile = std::env::var_os("RW_GPU_RECONCILE").is_some_and(|value| value != "0");
    if vertices.len() > 3 {
        return reconcile
            && !state.stencil_enabled
            && !state.blend_enabled
            && (!state.depth_enabled || state.depth_func == 0x0203);
    }
    let clear_depth_passes = (state.depth_func == 0x0201
        || state.depth_func == 0x0203
        || state.depth_func == 0x0205
        || state.depth_func == 0x0207)
        && state.depth_clear.to_bits() == 1.0_f32.to_bits();
    let clear_bits = state.depth_clear.to_bits();
    let depth_is_clear = !state.depth_enabled
        || (clear_depth_passes
            && !state.depth_buffer.is_empty()
            && state
                .depth_buffer
                .iter()
                .all(|depth| depth.to_bits() == clear_bits));
    let cull_passes = if state.cull_enabled {
        let front = triangle_is_front(state, &vertices[0], &vertices[1], &vertices[2]);
        !triangle_is_culled(state, front)
    } else {
        true
    };
    (depth_is_clear || reconcile)
        && cull_passes
        && (!state.stencil_enabled || reconcile)
        && (reconcile
            || (!state.scissor_enabled && !state.blend_enabled && state.color_mask == [true; 4]))
}

fn select_gpu_vertices(state: &WebGlState, vertices: &[GlslVertex]) -> Vec<GlslVertex> {
    let mut selected = Vec::with_capacity(vertices.len());
    for triangle in vertices.as_chunks::<3>().0 {
        let front = triangle_is_front(state, &triangle[0], &triangle[1], &triangle[2]);
        if triangle_is_culled(state, front) {
            continue;
        }
        selected.extend(triangle.iter().cloned());
    }
    selected
}

fn gpu_vertices(vertices: &[GlslVertex]) -> Vec<renderweave_glsl::VertexOutput> {
    vertices
        .iter()
        .map(|vertex| renderweave_glsl::VertexOutput {
            clip_position: vertex.clip_position,
            varyings: vertex
                .varyings
                .iter()
                .map(|(name, values)| (name.clone(), values.clone()))
                .collect(),
        })
        .collect()
}

#[allow(
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::similar_names
)]
fn reconcile_gpu_coverage(
    program: &GlslProgram,
    textures: &HashMap<u32, Texture2D<'_>>,
    vertices: &[GlslVertex],
    frame: &mut renderweave_glsl::gpu::GpuFrame,
) -> Result<(), GlslShaderError> {
    if vertices.is_empty() || !vertices.len().is_multiple_of(3) {
        return Ok(());
    }
    let width = frame.width() as usize;
    let height = frame.height() as usize;
    let mut covered = vec![usize::MAX; width * height];
    for (triangle_index, triangle) in vertices.as_chunks::<3>().0.iter().enumerate() {
        let (a, b, c) = (&triangle[0], &triangle[1], &triangle[2]);
        let (ax, ay) = a.screen;
        let (bx, by) = b.screen;
        let (cx, cy) = c.screen;
        let denominator = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
        if denominator.abs() < 1.0e-8 {
            continue;
        }
        let start_x = ax.min(bx).min(cx).floor().max(0.0) as usize;
        let end_x = ax.max(bx).max(cx).ceil().min(width as f32) as usize;
        let start_y = ay.min(by).min(cy).floor().max(0.0) as usize;
        let end_y = ay.max(by).max(cy).ceil().min(height as f32) as usize;
        for y in start_y..end_y {
            for x in start_x..end_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let l0 = ((by - cy) * (px - cx) + (cx - bx) * (py - cy)) / denominator;
                let l1 = ((cy - ay) * (px - cx) + (ax - cx) * (py - cy)) / denominator;
                let l2 = 1.0 - l0 - l1;
                if l0 >= -1.0e-6 && l1 >= -1.0e-6 && l2 >= -1.0e-6 {
                    covered[y * width + x] = triangle_index;
                }
            }
        }
    }
    let mut missing = Vec::new();
    for (index, expected) in covered.iter().copied().enumerate() {
        let start = index * 4;
        let gpu_covered = !frame.pixels()[start..start + 4]
            .iter()
            .all(|channel| channel.is_nan());
        if expected != usize::MAX && !gpu_covered {
            missing.push((index, expected));
        } else if expected == usize::MAX && gpu_covered {
            frame.pixels_mut()[start..start + 4].fill(f32::NAN);
            frame.depths_mut()[index] = 1.0;
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    let mut executor = program.fragment_executor(textures)?;
    let mut inputs: HashMap<String, Vec<f32>> = vertices[0]
        .varyings
        .iter()
        .map(|(name, values)| (name.clone(), vec![0.0; values.len()]))
        .collect();
    let uses_derivatives = executor.uses_derivatives();
    let mut input_dx = if uses_derivatives {
        inputs
            .iter()
            .map(|(name, values)| (name.clone(), vec![0.0; values.len()]))
            .collect::<HashMap<_, _>>()
    } else {
        HashMap::new()
    };
    let mut input_dy = input_dx.clone();
    for (index, triangle_index) in missing {
        let triangle = &vertices[triangle_index * 3..triangle_index * 3 + 3];
        let (a, b, c) = (&triangle[0], &triangle[1], &triangle[2]);
        let (ax, ay) = a.screen;
        let (bx, by) = b.screen;
        let (cx, cy) = c.screen;
        let denominator = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
        let x = index % width;
        let y = index / width;
        let px = x as f32 + 0.5;
        let py = y as f32 + 0.5;
        let l0 = ((by - cy) * (px - cx) + (cx - bx) * (py - cy)) / denominator;
        let l1 = ((cy - ay) * (px - cx) + (ax - cx) * (py - cy)) / denominator;
        let l2 = 1.0 - l0 - l1;
        let p0 = l0 / a.clip_w;
        let p1 = l1 / b.clip_w;
        let p2 = l2 / c.clip_w;
        let perspective = p0 + p1 + p2;
        if perspective.abs() < f32::EPSILON {
            continue;
        }
        let weights = [p0 / perspective, p1 / perspective, p2 / perspective];
        let derivative_weights = uses_derivatives.then(|| {
            varying_weight_derivatives(
                weights,
                1.0 / perspective,
                [a.clip_w, b.clip_w, c.clip_w],
                [
                    (by - cy) / denominator,
                    (cy - ay) / denominator,
                    (ay - by) / denominator,
                ],
                [
                    (cx - bx) / denominator,
                    (ax - cx) / denominator,
                    (bx - ax) / denominator,
                ],
            )
        });
        for (name, first) in &a.varyings {
            let second = b.varyings.get(name);
            let third = c.varyings.get(name);
            let values = inputs.get_mut(name).expect("initialized varying");
            for (component, first) in first.iter().enumerate() {
                values[component] = first * weights[0]
                    + second
                        .and_then(|values| values.get(component))
                        .copied()
                        .unwrap_or(0.0)
                        * weights[1]
                    + third
                        .and_then(|values| values.get(component))
                        .copied()
                        .unwrap_or(0.0)
                        * weights[2];
            }
        }
        if let Some(weight_derivatives) = derivative_weights {
            interpolate_varying_derivatives(
                a,
                b,
                c,
                weight_derivatives,
                &mut input_dx,
                &mut input_dy,
            )?;
        }
        let start = index * 4;
        let rendered = if uses_derivatives {
            executor.execute_with_derivatives(&inputs, &input_dx, &input_dy, [px, py, 0.0, 1.0])?
        } else {
            executor.execute(&inputs, [px, py, 0.0, 1.0])?
        };
        if let Some(color) = rendered {
            for (target, value) in frame.pixels_mut()[start..start + 4].iter_mut().zip(color) {
                *target = value.clamp(0.0, 1.0);
            }
            frame.depths_mut()[index] = l0 * a.depth + l1 * b.depth + l2 * c.depth;
        } else {
            frame.pixels_mut()[start..start + 4].fill(f32::NAN);
            frame.depths_mut()[index] = 1.0;
        }
    }
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::similar_names
)]
fn reconcile_native_blend_edges(
    program: &GlslProgram,
    textures: &HashMap<u32, Texture2D<'_>>,
    vertices: &[GlslVertex],
    destination: &[u8],
    frame: &mut renderweave_glsl::gpu::GpuFrame,
    blend: GpuBlendMode,
    color_mask: [bool; 4],
) -> Result<(), GlslShaderError> {
    const EDGE_BAND_PIXELS: f32 = 0.05;
    let width = frame.width() as usize;
    let height = frame.height() as usize;
    let pixel_count = width.saturating_mul(height);
    if !vertices.len().is_multiple_of(3) || destination.len() != pixel_count.saturating_mul(4) {
        return Err(GlslShaderError::Runtime(
            "native blend reconciliation dimensions are inconsistent".to_owned(),
        ));
    }
    let mut candidates = vec![false; pixel_count];
    for triangle in vertices.as_chunks::<3>().0 {
        let (a, b, c) = (&triangle[0], &triangle[1], &triangle[2]);
        let (ax, ay) = a.screen;
        let (bx, by) = b.screen;
        let (cx, cy) = c.screen;
        let area = ((by - cy) * (ax - cx) + (cx - bx) * (ay - cy)).abs();
        if area < 1.0e-8 {
            continue;
        }
        let altitude_a = area / (by - cy).hypot(bx - cx);
        let altitude_b = area / (cy - ay).hypot(cx - ax);
        let altitude_c = area / (ay - by).hypot(ax - bx);
        let start_x = ax.min(bx).min(cx).floor().max(0.0) as usize;
        let end_x = ax.max(bx).max(cx).ceil().min(width as f32) as usize;
        let start_y = ay.min(by).min(cy).floor().max(0.0) as usize;
        let end_y = ay.max(by).max(cy).ceil().min(height as f32) as usize;
        for y in start_y..end_y {
            for x in start_x..end_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let l0 = ((by - cy) * (px - cx) + (cx - bx) * (py - cy))
                    / ((by - cy) * (ax - cx) + (cx - bx) * (ay - cy));
                let l1 = ((cy - ay) * (px - cx) + (ax - cx) * (py - cy))
                    / ((by - cy) * (ax - cx) + (cx - bx) * (ay - cy));
                let l2 = 1.0 - l0 - l1;
                if (l0.abs() * altitude_a)
                    .min(l1.abs() * altitude_b)
                    .min(l2.abs() * altitude_c)
                    <= EDGE_BAND_PIXELS
                {
                    candidates[y * width + x] = true;
                }
            }
        }
    }
    let uncertain = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| candidate.then_some(index))
        .collect::<Vec<_>>();
    if uncertain.is_empty() {
        return Ok(());
    }

    let mut executor = program.fragment_executor(textures)?;
    let uses_derivatives = executor.uses_derivatives();
    let mut inputs: HashMap<String, Vec<f32>> = vertices[0]
        .varyings
        .iter()
        .map(|(name, values)| (name.clone(), vec![0.0; values.len()]))
        .collect();
    let mut input_dx = if uses_derivatives {
        inputs
            .iter()
            .map(|(name, values)| (name.clone(), vec![0.0; values.len()]))
            .collect::<HashMap<_, _>>()
    } else {
        HashMap::new()
    };
    let mut input_dy = input_dx.clone();
    for index in uncertain {
        let x = index % width;
        let y = index / width;
        let px = x as f32 + 0.5;
        let py = y as f32 + 0.5;
        let destination_offset = index * 4;
        let mut result = [
            destination[destination_offset],
            destination[destination_offset + 1],
            destination[destination_offset + 2],
            destination[destination_offset + 3],
        ];
        for triangle in vertices.as_chunks::<3>().0 {
            let (a, b, c) = (&triangle[0], &triangle[1], &triangle[2]);
            let (ax, ay) = a.screen;
            let (bx, by) = b.screen;
            let (cx, cy) = c.screen;
            let denominator = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
            if denominator.abs() < 1.0e-8 {
                continue;
            }
            let l0 = ((by - cy) * (px - cx) + (cx - bx) * (py - cy)) / denominator;
            let l1 = ((cy - ay) * (px - cx) + (ax - cx) * (py - cy)) / denominator;
            let l2 = 1.0 - l0 - l1;
            if l0 < -1.0e-6 || l1 < -1.0e-6 || l2 < -1.0e-6 {
                continue;
            }
            let p0 = l0 / a.clip_w;
            let p1 = l1 / b.clip_w;
            let p2 = l2 / c.clip_w;
            let perspective = p0 + p1 + p2;
            if perspective.abs() < f32::EPSILON {
                continue;
            }
            let weights = [p0 / perspective, p1 / perspective, p2 / perspective];
            for (name, first) in &a.varyings {
                let second = b.varyings.get(name);
                let third = c.varyings.get(name);
                let values = inputs.get_mut(name).expect("initialized varying");
                for (component, first) in first.iter().enumerate() {
                    values[component] = first * weights[0]
                        + second
                            .and_then(|values| values.get(component))
                            .copied()
                            .unwrap_or(0.0)
                            * weights[1]
                        + third
                            .and_then(|values| values.get(component))
                            .copied()
                            .unwrap_or(0.0)
                            * weights[2];
                }
            }
            if uses_derivatives {
                let weight_derivatives = varying_weight_derivatives(
                    weights,
                    1.0 / perspective,
                    [a.clip_w, b.clip_w, c.clip_w],
                    [
                        (by - cy) / denominator,
                        (cy - ay) / denominator,
                        (ay - by) / denominator,
                    ],
                    [
                        (cx - bx) / denominator,
                        (ax - cx) / denominator,
                        (bx - ax) / denominator,
                    ],
                );
                interpolate_varying_derivatives(
                    a,
                    b,
                    c,
                    weight_derivatives,
                    &mut input_dx,
                    &mut input_dy,
                )?;
            }
            let rendered = if uses_derivatives {
                executor.execute_with_derivatives(
                    &inputs,
                    &input_dx,
                    &input_dy,
                    [px, py, 0.0, 1.0],
                )?
            } else {
                executor.execute(&inputs, [px, py, 0.0, 1.0])?
            };
            let Some(color) = rendered else {
                continue;
            };
            let source = [
                channel_from_unit(color[0].clamp(0.0, 1.0)),
                channel_from_unit(color[1].clamp(0.0, 1.0)),
                channel_from_unit(color[2].clamp(0.0, 1.0)),
                channel_from_unit(color[3].clamp(0.0, 1.0)),
            ];
            let previous = result;
            let mut blended = blend_rgba(blend, source, previous);
            for (channel, value) in blended.iter_mut().enumerate() {
                if !color_mask[channel] {
                    *value = previous[channel];
                }
            }
            result = blended;
            let alpha = result[3];
            for channel in &mut result[..3] {
                *channel = (*channel).min(alpha);
            }
        }
        let frame_offset = index * 4;
        for (target, channel) in frame.pixels_mut()[frame_offset..frame_offset + 4]
            .iter_mut()
            .zip(result)
        {
            *target = f32::from(channel) / 255.0;
        }
    }
    Ok(())
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn native_blend_edge_candidates(
    vertices: &[GlslVertex],
    width: usize,
    height: usize,
) -> Vec<usize> {
    const EDGE_BAND_PIXELS: f32 = 0.05;
    let mut candidates = vec![false; width.saturating_mul(height)];
    for triangle in vertices.as_chunks::<3>().0 {
        let (a, b, c) = (&triangle[0], &triangle[1], &triangle[2]);
        let (ax, ay) = a.screen;
        let (bx, by) = b.screen;
        let (cx, cy) = c.screen;
        let denominator = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
        let area = denominator.abs();
        if area < 1.0e-8 {
            continue;
        }
        let altitude_a = area / (by - cy).hypot(bx - cx);
        let altitude_b = area / (cy - ay).hypot(cx - ax);
        let altitude_c = area / (ay - by).hypot(ax - bx);
        let start_x = ax.min(bx).min(cx).floor().max(0.0) as usize;
        let end_x = ax.max(bx).max(cx).ceil().min(width as f32) as usize;
        let start_y = ay.min(by).min(cy).floor().max(0.0) as usize;
        let end_y = ay.max(by).max(cy).ceil().min(height as f32) as usize;
        for y in start_y..end_y {
            for x in start_x..end_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let l0 = ((by - cy) * (px - cx) + (cx - bx) * (py - cy)) / denominator;
                let l1 = ((cy - ay) * (px - cx) + (ax - cx) * (py - cy)) / denominator;
                let l2 = 1.0 - l0 - l1;
                if (l0.abs() * altitude_a)
                    .min(l1.abs() * altitude_b)
                    .min(l2.abs() * altitude_c)
                    <= EDGE_BAND_PIXELS
                {
                    candidates[y * width + x] = true;
                }
            }
        }
    }
    candidates
        .into_iter()
        .enumerate()
        .filter_map(|(index, candidate)| candidate.then_some(index))
        .collect()
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::similar_names
)]
fn replay_native_blend_pixel(
    draw: &QueuedNativeBlend,
    executor: &mut FragmentExecutor<'_>,
    inputs: &mut HashMap<String, Vec<f32>>,
    input_dx: &mut HashMap<String, Vec<f32>>,
    input_dy: &mut HashMap<String, Vec<f32>>,
    width: usize,
    index: usize,
    depth: &mut f32,
    mut stencil: Option<&mut u8>,
    result: &mut [u8; 4],
) -> Result<(), GlslShaderError> {
    let x = index % width;
    let y = index / width;
    let px = x as f32 + 0.5;
    let py = y as f32 + 0.5;
    let uses_derivatives = executor.uses_derivatives();
    for triangle in draw.vertices.as_chunks::<3>().0 {
        let (a, b, c) = (&triangle[0], &triangle[1], &triangle[2]);
        let (ax, ay) = a.screen;
        let (bx, by) = b.screen;
        let (cx, cy) = c.screen;
        let denominator = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
        if denominator.abs() < 1.0e-8 {
            continue;
        }
        let l0 = ((by - cy) * (px - cx) + (cx - bx) * (py - cy)) / denominator;
        let l1 = ((cy - ay) * (px - cx) + (ax - cx) * (py - cy)) / denominator;
        let l2 = 1.0 - l0 - l1;
        if l0 < -1.0e-6 || l1 < -1.0e-6 || l2 < -1.0e-6 {
            continue;
        }
        let incoming_depth = l0 * a.depth + l1 * b.depth + l2 * c.depth;
        let depth_pass = gpu_depth_passes(draw.depth.compare, incoming_depth, *depth);
        let stencil_update = if draw.stencil.enabled {
            let stored = stencil.as_deref().copied().unwrap_or(0);
            let area = (b.ndc[0] - a.ndc[0]) * (c.ndc[1] - a.ndc[1])
                - (b.ndc[1] - a.ndc[1]) * (c.ndc[0] - a.ndc[0]);
            let face = if draw.stencil.front_face.is_front(area) {
                draw.stencil.front
            } else {
                draw.stencil.back
            };
            let passes = gpu_stencil_compare(
                face.compare,
                draw.stencil.reference,
                stored,
                draw.stencil.read_mask,
            );
            let operation = if !passes {
                face.fail_operation
            } else if !depth_pass {
                face.depth_fail_operation
            } else {
                face.pass_operation
            };
            let write_mask = if draw.stencil.front_face.is_front(area) {
                draw.stencil.front_write_mask
            } else {
                draw.stencil.back_write_mask
            };
            Some((
                passes,
                apply_gpu_stencil_operation(operation, stored, draw.stencil.reference, write_mask),
            ))
        } else {
            None
        };
        if !depth_pass || stencil_update.is_some_and(|(passes, _)| !passes) {
            continue;
        }
        let p0 = l0 / a.clip_w;
        let p1 = l1 / b.clip_w;
        let p2 = l2 / c.clip_w;
        let perspective = p0 + p1 + p2;
        if perspective.abs() < f32::EPSILON {
            continue;
        }
        let weights = [p0 / perspective, p1 / perspective, p2 / perspective];
        for (name, first) in &a.varyings {
            let second = b.varyings.get(name);
            let third = c.varyings.get(name);
            let values = inputs.get_mut(name).expect("initialized varying");
            for (component, first) in first.iter().enumerate() {
                values[component] = first * weights[0]
                    + second
                        .and_then(|values| values.get(component))
                        .copied()
                        .unwrap_or(0.0)
                        * weights[1]
                    + third
                        .and_then(|values| values.get(component))
                        .copied()
                        .unwrap_or(0.0)
                        * weights[2];
            }
        }
        if uses_derivatives {
            let weight_derivatives = varying_weight_derivatives(
                weights,
                1.0 / perspective,
                [a.clip_w, b.clip_w, c.clip_w],
                [
                    (by - cy) / denominator,
                    (cy - ay) / denominator,
                    (ay - by) / denominator,
                ],
                [
                    (cx - bx) / denominator,
                    (ax - cx) / denominator,
                    (bx - ax) / denominator,
                ],
            );
            interpolate_varying_derivatives(a, b, c, weight_derivatives, input_dx, input_dy)?;
        }
        let rendered = if uses_derivatives {
            executor.execute_with_derivatives(inputs, input_dx, input_dy, [px, py, 0.0, 1.0])?
        } else {
            executor.execute(inputs, [px, py, 0.0, 1.0])?
        };
        let Some(color) = rendered else {
            continue;
        };
        if let (Some(stored), Some((_, updated))) = (stencil.as_deref_mut(), stencil_update) {
            *stored = updated;
        }
        if draw.depth.write {
            *depth = incoming_depth;
        }
        let source = [
            channel_from_unit(color[0].clamp(0.0, 1.0)),
            channel_from_unit(color[1].clamp(0.0, 1.0)),
            channel_from_unit(color[2].clamp(0.0, 1.0)),
            channel_from_unit(color[3].clamp(0.0, 1.0)),
        ];
        let previous = *result;
        let mut blended = blend_rgba(draw.blend, source, previous);
        for (channel, value) in blended.iter_mut().enumerate() {
            if !draw.color_mask[channel] {
                *value = previous[channel];
            }
        }
        *result = blended;
        let alpha = result[3];
        for channel in &mut result[..3] {
            *channel = (*channel).min(alpha);
        }
    }
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::cast_precision_loss
)]
fn reconcile_deferred_native_blends(
    destination: &[u8],
    initial_depth: &[f32],
    initial_stencil: Option<&[u8]>,
    draws: &[QueuedNativeBlend],
    frame: &mut renderweave_glsl::gpu::GpuFrame,
) -> Result<(), GlslShaderError> {
    let width = frame.width() as usize;
    let height = frame.height() as usize;
    let pixels = width.saturating_mul(height);
    if destination.len() != pixels.saturating_mul(4) {
        return Err(GlslShaderError::Runtime(
            "deferred blend destination dimensions are inconsistent".to_owned(),
        ));
    }
    if initial_depth.len() != pixels {
        return Err(GlslShaderError::Runtime(
            "deferred blend depth dimensions are inconsistent".to_owned(),
        ));
    }
    if initial_stencil
        .is_some_and(|values| values.len() != pixels || frame.stencil().len() != pixels)
    {
        return Err(GlslShaderError::Runtime(
            "deferred blend stencil dimensions are inconsistent".to_owned(),
        ));
    }
    let texture_maps = draws
        .iter()
        .map(|draw| {
            draw.textures
                .iter()
                .map(|(unit, texture)| (*unit, texture.view()))
                .collect::<HashMap<_, _>>()
        })
        .collect::<Vec<_>>();
    let mut executors = draws
        .iter()
        .zip(&texture_maps)
        .map(|(draw, textures)| draw.program.fragment_executor(textures))
        .collect::<Result<Vec<_>, _>>()?;
    let mut inputs = draws
        .iter()
        .map(|draw| {
            draw.vertices[0]
                .varyings
                .iter()
                .map(|(name, values)| (name.clone(), vec![0.0; values.len()]))
                .collect::<HashMap<_, _>>()
        })
        .collect::<Vec<_>>();
    let mut input_dx = executors
        .iter()
        .zip(&inputs)
        .map(|(executor, inputs)| {
            if executor.uses_derivatives() {
                inputs
                    .iter()
                    .map(|(name, values)| (name.clone(), vec![0.0; values.len()]))
                    .collect()
            } else {
                HashMap::new()
            }
        })
        .collect::<Vec<HashMap<_, _>>>();
    let mut input_dy = input_dx.clone();
    let mut shadow = destination.to_vec();
    let mut touched = vec![false; pixels];
    for draw in draws {
        for index in native_blend_edge_candidates(&draw.vertices, width, height) {
            if touched[index] {
                continue;
            }
            touched[index] = true;
            let mut result = [0_u8; 4];
            result.copy_from_slice(&shadow[index * 4..index * 4 + 4]);
            let mut depth = initial_depth[index];
            let mut stencil = initial_stencil.map(|values| values[index]);
            for replay in 0..draws.len() {
                replay_native_blend_pixel(
                    &draws[replay],
                    &mut executors[replay],
                    &mut inputs[replay],
                    &mut input_dx[replay],
                    &mut input_dy[replay],
                    width,
                    index,
                    &mut depth,
                    stencil.as_mut(),
                    &mut result,
                )?;
            }
            shadow[index * 4..index * 4 + 4].copy_from_slice(&result);
            if let Some(stencil) = stencil {
                frame.stencil_mut()[index] = stencil;
            }
        }
    }
    if std::env::var_os("RW_GPU_TRACE").is_some() {
        eprintln!(
            "gpu deferred contour replay draws={} touched={}",
            draws.len(),
            touched.iter().filter(|touched| **touched).count()
        );
        if let Ok(coordinate) = std::env::var("RW_GPU_TRACE_PIXEL")
            && let Some((x, y)) = coordinate.split_once(',')
            && let (Ok(x), Ok(y)) = (x.parse::<usize>(), y.parse::<usize>())
            && x < width
            && y < height
        {
            let index = y * width + x;
            eprintln!(
                "gpu deferred trace pixel=({x},{y}) touched={} shadow={:?} gpu={:?}",
                touched[index],
                &shadow[index * 4..index * 4 + 4],
                &frame.pixels()[index * 4..index * 4 + 4]
            );
        }
    }
    for (index, touched) in touched.into_iter().enumerate() {
        if touched {
            for channel in 0..4 {
                frame.pixels_mut()[index * 4 + channel] =
                    f32::from(shadow[index * 4 + channel]) / 255.0;
            }
        }
    }
    Ok(())
}

fn framebuffer_color_dimensions(state: &WebGlState) -> Option<(u32, u32)> {
    let framebuffer = state.framebuffers.get(&state.bound_framebuffer)?;
    let color = framebuffer.color.as_ref()?;
    let level = state
        .textures
        .get(&color.texture)?
        .levels
        .get(&(0x0DE1, color.level))?;
    Some((level.width, level.height))
}

fn read_webgl_framebuffer_pixels(
    inner: &CanvasInner,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
) -> Vec<u8> {
    let Some((target_width, target_height)) = framebuffer_color_dimensions(&inner.webgl) else {
        return Vec::new();
    };
    let Ok(target_width) = usize::try_from(target_width) else {
        return Vec::new();
    };
    let Ok(target_height) = usize::try_from(target_height) else {
        return Vec::new();
    };
    if x.checked_add(width).is_none_or(|edge| edge > target_width)
        || y.checked_add(height)
            .is_none_or(|edge| edge > target_height)
    {
        return Vec::new();
    }
    let Some(framebuffer) = inner.webgl.framebuffers.get(&inner.webgl.bound_framebuffer) else {
        return Vec::new();
    };
    let Some(color) = framebuffer.color.as_ref() else {
        return Vec::new();
    };
    let Some(level) = inner
        .webgl
        .textures
        .get(&color.texture)
        .and_then(|texture| texture.levels.get(&(0x0DE1, color.level)))
    else {
        return Vec::new();
    };
    let Some(output_length) = width
        .checked_mul(height)
        .and_then(|count| count.checked_mul(4))
    else {
        return Vec::new();
    };
    let mut output = vec![0_u8; output_length];
    let row_bytes = width * 4;
    let stride = target_width * 4;
    for row in 0..height {
        let source = (y + row) * stride + x * 4;
        let destination = row * row_bytes;
        output[destination..destination + row_bytes]
            .copy_from_slice(&level.pixels[source..source + row_bytes]);
    }
    output
}

#[allow(clippy::too_many_lines)]
fn clear_webgl_framebuffer(inner: &mut CanvasInner, mask: u32) {
    const COLOR_BUFFER_BIT: u32 = 0x4000;
    const DEPTH_BUFFER_BIT: u32 = 0x0100;
    const STENCIL_BUFFER_BIT: u32 = 0x0400;
    let framebuffer_id = inner.webgl.bound_framebuffer;
    let Some(framebuffer) = inner.webgl.framebuffers.get(&framebuffer_id) else {
        return;
    };
    let color_attachment = framebuffer.color.clone();
    let depth_attachment = framebuffer.depth_renderbuffer;
    let stencil_attachment = framebuffer.stencil_renderbuffer;
    let target_dimensions = color_attachment
        .as_ref()
        .and_then(|color| {
            inner
                .webgl
                .textures
                .get(&color.texture)
                .and_then(|texture| texture.levels.get(&(0x0DE1, color.level)))
        })
        .map(|level| (level.width, level.height))
        .or_else(|| {
            depth_attachment
                .and_then(|id| inner.webgl.renderbuffers.get(&id))
                .map(|depth| (depth.width, depth.height))
        })
        .or_else(|| {
            stencil_attachment
                .and_then(|id| inner.webgl.renderbuffers.get(&id))
                .map(|stencil| (stencil.width, stencil.height))
        });
    let Some((width, height)) = target_dimensions else {
        return;
    };
    let (Ok(target_width), Ok(target_height)) = (i32::try_from(width), i32::try_from(height))
    else {
        return;
    };
    let (left, right, bottom, top) = if inner.webgl.scissor_enabled {
        let [x, y, scissor_width, scissor_height] = inner.webgl.scissor;
        (
            x.max(0).min(target_width),
            x.saturating_add(scissor_width).max(0).min(target_width),
            y.max(0).min(target_height),
            y.saturating_add(scissor_height).max(0).min(target_height),
        )
    } else {
        (0, target_width, 0, target_height)
    };
    if left >= right || bottom >= top {
        return;
    }
    let stride = width as usize;
    let (Ok(left), Ok(right), Ok(bottom), Ok(top)) = (
        usize::try_from(left),
        usize::try_from(right),
        usize::try_from(bottom),
        usize::try_from(top),
    ) else {
        return;
    };
    if mask & COLOR_BUFFER_BIT != 0
        && let Some(color) = color_attachment
        && let Some(level) = inner
            .webgl
            .textures
            .get_mut(&color.texture)
            .and_then(|texture| texture.levels.get_mut(&(0x0DE1, color.level)))
    {
        let clear = [
            channel_from_unit(inner.webgl.clear_color[0]),
            channel_from_unit(inner.webgl.clear_color[1]),
            channel_from_unit(inner.webgl.clear_color[2]),
            channel_from_unit(inner.webgl.clear_color[3]),
        ];
        let color_mask = inner.webgl.color_mask;
        for row in bottom..top {
            for column in left..right {
                let offset = (row * stride + column) * 4;
                for channel in 0..4 {
                    if color_mask[channel] {
                        level.pixels[offset + channel] = clear[channel];
                    }
                }
            }
        }
    }
    if mask & DEPTH_BUFFER_BIT != 0
        && inner.webgl.depth_mask
        && let Some(depth_id) = depth_attachment
        && let Some(renderbuffer) = inner.webgl.renderbuffers.get_mut(&depth_id)
        && renderbuffer.width == width
        && renderbuffer.height == height
    {
        let clear = inner.webgl.depth_clear;
        for row in bottom..top {
            let start = row * stride + left;
            renderbuffer.depth[start..start + right - left].fill(clear);
        }
    }
    if mask & STENCIL_BUFFER_BIT != 0
        && let Some(stencil_id) = stencil_attachment
        && let Some(renderbuffer) = inner.webgl.renderbuffers.get_mut(&stencil_id)
        && renderbuffer.width == width
        && renderbuffer.height == height
    {
        let write_mask = inner.webgl.stencil_write_mask;
        let clear = inner.webgl.stencil_clear.cast_unsigned();
        for row in bottom..top {
            let start = row * stride + left;
            for value in &mut renderbuffer.stencil[start..start + right - left] {
                let old = u32::from(*value);
                *value = u8::try_from(((old & !write_mask) | (clear & write_mask)) & 0xFF)
                    .unwrap_or_default();
            }
        }
    }
}

#[allow(
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    clippy::similar_names
)]
fn apply_framebuffer_fragment_writes(inner: &mut CanvasInner, writes: &[GlslFragment]) -> bool {
    let Some((width, height)) = framebuffer_color_dimensions(&inner.webgl) else {
        return false;
    };
    let framebuffer_id = inner.webgl.bound_framebuffer;
    let Some(framebuffer) = inner.webgl.framebuffers.get(&framebuffer_id) else {
        return false;
    };
    let Some(color) = framebuffer.color.clone() else {
        return false;
    };
    let depth_attachment = framebuffer.depth_renderbuffer;
    let stencil_attachment = framebuffer.stencil_renderbuffer;
    let color_mask = inner.webgl.color_mask;
    let blend_enabled = inner.webgl.blend_enabled;
    let blend = inner.webgl.blend;
    let depth_enabled = inner.webgl.depth_enabled;
    let depth_writes = inner.webgl.depth_mask;
    let depth_func = inner.webgl.depth_func;
    let stencil_state = if inner.webgl.stencil_enabled && stencil_attachment.is_some() {
        webgl_stencil_state(&inner.webgl).unwrap_or_default()
    } else {
        GpuStencilState::default()
    };
    let Some(texture) = inner.webgl.textures.get_mut(&color.texture) else {
        return false;
    };
    let Some(level) = texture.levels.get_mut(&(0x0DE1, color.level)) else {
        return false;
    };
    let (mut depth, mut stencil) = framebuffer_attachment_buffers(
        &mut inner.webgl.renderbuffers,
        depth_attachment,
        stencil_attachment,
        width,
        height,
    );
    let stride = width as usize;
    let height = height as usize;
    for fragment in writes {
        let Ok(x) = usize::try_from(fragment.x) else {
            return false;
        };
        let Ok(top_down_y) = usize::try_from(fragment.y) else {
            return false;
        };
        if x >= stride || top_down_y >= height {
            return false;
        }
        let storage_y = height - 1 - top_down_y;
        let pixel_index = storage_y * stride + x;
        let depth_pass = !depth_enabled
            || depth
                .as_ref()
                .is_none_or(|buffer| depth_passes(depth_func, fragment.depth, buffer[pixel_index]));
        let stencil_update = if stencil_state.enabled {
            let stored = stencil.as_deref().map_or(0, |buffer| buffer[pixel_index]);
            let face = if fragment.front {
                stencil_state.front
            } else {
                stencil_state.back
            };
            let passes = gpu_stencil_compare(
                face.compare,
                stencil_state.reference,
                stored,
                stencil_state.read_mask,
            );
            let operation = if !passes {
                face.fail_operation
            } else if !depth_pass {
                face.depth_fail_operation
            } else {
                face.pass_operation
            };
            let write_mask = if fragment.front {
                stencil_state.front_write_mask
            } else {
                stencil_state.back_write_mask
            };
            Some((
                passes,
                apply_gpu_stencil_operation(operation, stored, stencil_state.reference, write_mask),
            ))
        } else {
            None
        };
        if !depth_pass || stencil_update.is_some_and(|(passes, _)| !passes) {
            continue;
        }
        if let (Some(buffer), Some((_, updated))) = (stencil.as_deref_mut(), stencil_update) {
            buffer[pixel_index] = updated;
        }
        if depth_enabled
            && depth_writes
            && let Some(buffer) = depth.as_deref_mut()
        {
            buffer[pixel_index] = fragment.depth;
        }
        let offset = pixel_index * 4;
        let destination = [
            level.pixels[offset],
            level.pixels[offset + 1],
            level.pixels[offset + 2],
            level.pixels[offset + 3],
        ];
        let source = [
            channel_from_unit(fragment.color[0]),
            channel_from_unit(fragment.color[1]),
            channel_from_unit(fragment.color[2]),
            channel_from_unit(fragment.color[3]),
        ];
        let result = if blend_enabled {
            blend_rgba(blend, source, destination)
        } else {
            source
        };
        for channel in 0..4 {
            if color_mask[channel] {
                level.pixels[offset + channel] = result[channel];
            }
        }
    }
    true
}

fn apply_gpu_frame_to_framebuffer(
    inner: &mut CanvasInner,
    frame: &renderweave_glsl::gpu::GpuFrame,
    front: bool,
) -> bool {
    let Some(dimensions) = framebuffer_color_dimensions(&inner.webgl) else {
        return false;
    };
    if dimensions != (frame.width(), frame.height()) {
        return false;
    }
    let width = frame.width() as usize;
    let mut writes = Vec::new();
    for (index, pixel) in frame.pixels().as_chunks::<4>().0.iter().enumerate() {
        if pixel.iter().all(|channel| channel.is_nan()) {
            continue;
        }
        let Ok(x) = u32::try_from(index % width) else {
            return false;
        };
        let Ok(y) = u32::try_from(index / width) else {
            return false;
        };
        writes.push(GlslFragment {
            x,
            y,
            color: [pixel[0], pixel[1], pixel[2], pixel[3]],
            depth: frame.depths()[index],
            front,
        });
    }
    apply_framebuffer_fragment_writes(inner, &writes)
}

#[allow(clippy::cast_precision_loss)]
fn apply_composited_gpu_frame(
    inner: &mut CanvasInner,
    frame: &renderweave_glsl::gpu::GpuFrame,
) -> bool {
    if inner.webgl.bound_framebuffer != 0 {
        return apply_composited_gpu_frame_to_framebuffer(inner, frame);
    }
    if frame.width() != inner.width || frame.height() != inner.height {
        return false;
    }
    let Some(pixels) = inner
        .width
        .checked_mul(inner.height)
        .and_then(|count| usize::try_from(count).ok())
    else {
        return false;
    };
    if frame.pixels().len() != pixels * 4
        || !frame.pixels().iter().all(|channel| channel.is_finite())
    {
        return false;
    }
    for (target, pixel) in inner
        .pixmap
        .pixels_mut()
        .iter_mut()
        .zip(frame.pixels().as_chunks::<4>().0.iter())
    {
        let red = channel_from_unit(pixel[0].clamp(0.0, 1.0));
        let green = channel_from_unit(pixel[1].clamp(0.0, 1.0));
        let blue = channel_from_unit(pixel[2].clamp(0.0, 1.0));
        let alpha = channel_from_unit(pixel[3].clamp(0.0, 1.0));
        let Some(color) = PremultipliedColorU8::from_rgba(
            red.min(alpha),
            green.min(alpha),
            blue.min(alpha),
            alpha,
        ) else {
            return false;
        };
        *target = color;
    }
    inner.touch();
    true
}

fn apply_composited_gpu_frame_to_framebuffer(
    inner: &mut CanvasInner,
    frame: &renderweave_glsl::gpu::GpuFrame,
) -> bool {
    let Some(dimensions) = framebuffer_color_dimensions(&inner.webgl) else {
        return false;
    };
    if dimensions != (frame.width(), frame.height()) {
        return false;
    }
    let Some(pixels) = frame
        .width()
        .checked_mul(frame.height())
        .and_then(|count| usize::try_from(count).ok())
    else {
        return false;
    };
    if frame.pixels().len() != pixels * 4
        || !frame.pixels().iter().all(|channel| channel.is_finite())
    {
        return false;
    }
    let framebuffer_id = inner.webgl.bound_framebuffer;
    let Some(color) = inner
        .webgl
        .framebuffers
        .get(&framebuffer_id)
        .and_then(|framebuffer| framebuffer.color.clone())
    else {
        return false;
    };
    let Some(level) = inner
        .webgl
        .textures
        .get_mut(&color.texture)
        .and_then(|texture| texture.levels.get_mut(&(0x0DE1, color.level)))
    else {
        return false;
    };
    let width = frame.width() as usize;
    let height = frame.height() as usize;
    if level.pixels.len() != pixels * 4 {
        return false;
    }
    for (top_down_index, pixel) in frame.pixels().as_chunks::<4>().0.iter().enumerate() {
        let x = top_down_index % width;
        let y = top_down_index / width;
        let storage_y = height - 1 - y;
        let destination = (storage_y * width + x) * 4;
        for (channel, value) in pixel.iter().enumerate() {
            level.pixels[destination + channel] = channel_from_unit(value.clamp(0.0, 1.0));
        }
    }
    true
}

fn flush_native_blend_batch(inner: &mut CanvasInner) -> bool {
    let Some(batch) = inner.gpu_blend.batch.take() else {
        return true;
    };
    let NativeBlendBatch {
        session,
        destination,
        depth_buffer,
        stencil_buffer,
        draws,
    } = batch;
    let Some(mut frame) = session.finish() else {
        return false;
    };
    if reconcile_deferred_native_blends(
        &destination,
        &depth_buffer,
        stencil_buffer.as_deref(),
        &draws,
        &mut frame,
    )
    .is_err()
    {
        return false;
    }
    if !apply_composited_gpu_frame(inner, &frame) {
        return false;
    }
    if !apply_composited_gpu_depth(inner, &frame) {
        return false;
    }
    stencil_buffer.is_none() || apply_composited_gpu_stencil(inner, &frame)
}

fn apply_composited_gpu_depth(
    inner: &mut CanvasInner,
    frame: &renderweave_glsl::gpu::GpuFrame,
) -> bool {
    if !frame.depths().iter().all(|depth| depth.is_finite()) {
        return false;
    }
    let width = frame.width() as usize;
    let height = frame.height() as usize;
    let Some(pixels) = width.checked_mul(height) else {
        return false;
    };
    if frame.depths().len() != pixels {
        return false;
    }
    if inner.webgl.bound_framebuffer == 0 {
        if inner.webgl.depth_buffer.len() != pixels {
            return false;
        }
        inner.webgl.depth_buffer.copy_from_slice(frame.depths());
        return true;
    }
    let Some(depth_id) = inner
        .webgl
        .framebuffers
        .get(&inner.webgl.bound_framebuffer)
        .and_then(|framebuffer| framebuffer.depth_renderbuffer)
    else {
        return true;
    };
    let Some(renderbuffer) = inner.webgl.renderbuffers.get_mut(&depth_id) else {
        return false;
    };
    if renderbuffer.width as usize != width
        || renderbuffer.height as usize != height
        || renderbuffer.depth.len() != pixels
    {
        return false;
    }
    for row in 0..height {
        let storage_row = height - 1 - row;
        let source = row * width;
        let target = storage_row * width;
        renderbuffer.depth[target..target + width]
            .copy_from_slice(&frame.depths()[source..source + width]);
    }
    true
}

fn apply_composited_gpu_stencil(
    inner: &mut CanvasInner,
    frame: &renderweave_glsl::gpu::GpuFrame,
) -> bool {
    let width = frame.width() as usize;
    let height = frame.height() as usize;
    let pixels = width * height;
    if frame.stencil().len() != pixels {
        return false;
    }
    if inner.webgl.bound_framebuffer == 0 {
        if inner.webgl.stencil_buffer.len() != pixels {
            return false;
        }
        inner.webgl.stencil_buffer.copy_from_slice(frame.stencil());
        return true;
    }
    let Some(stencil_id) = inner
        .webgl
        .framebuffers
        .get(&inner.webgl.bound_framebuffer)
        .and_then(|framebuffer| framebuffer.stencil_renderbuffer)
    else {
        return true;
    };
    let Some(renderbuffer) = inner.webgl.renderbuffers.get_mut(&stencil_id) else {
        return false;
    };
    if renderbuffer.width as usize != width
        || renderbuffer.height as usize != height
        || renderbuffer.stencil.len() != pixels
    {
        return false;
    }
    for row in 0..height {
        let storage_row = height - 1 - row;
        let source = row * width;
        let target = storage_row * width;
        renderbuffer.stencil[target..target + width]
            .copy_from_slice(&frame.stencil()[source..source + width]);
    }
    true
}

#[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
fn apply_gpu_frame(inner: &mut CanvasInner, frame: &renderweave_glsl::gpu::GpuFrame, front: bool) {
    if frame.width() != inner.width || frame.height() != inner.height {
        return;
    }
    let (left, right, top_row, bottom_row) = if inner.webgl.scissor_enabled {
        let width = i32::try_from(inner.width).unwrap_or(i32::MAX);
        let height = i32::try_from(inner.height).unwrap_or(i32::MAX);
        let [x, y, scissor_width, scissor_height] = inner.webgl.scissor;
        let left = x.max(0).min(width);
        let right = x.saturating_add(scissor_width).max(0).min(width);
        let bottom = y.max(0).min(height);
        let top = y.saturating_add(scissor_height).max(0).min(height);
        (
            left.cast_unsigned(),
            right.cast_unsigned(),
            (height - top).cast_unsigned(),
            (height - bottom).cast_unsigned(),
        )
    } else {
        (0, inner.width, 0, inner.height)
    };
    let depth_enabled = inner.webgl.depth_enabled;
    let depth_writes = inner.webgl.depth_mask;
    let depth_func = inner.webgl.depth_func;
    let mask = inner.webgl.color_mask;
    let blend_enabled = inner.webgl.blend_enabled;
    let blend = inner.webgl.blend;
    let mut touched = false;
    for y in top_row..bottom_row {
        for x in left..right {
            let index = (y as usize * frame.width() as usize + x as usize) * 4;
            let pixel = &frame.pixels()[index..index + 4];
            if pixel.iter().all(|channel| channel.is_nan()) {
                continue;
            }
            let pixel_index = y as usize * inner.width as usize + x as usize;
            let depth = frame.depths()[pixel_index];
            let depth_pass = !depth_enabled
                || depth_passes(depth_func, depth, inner.webgl.depth_buffer[pixel_index]);
            let stencil_pass = if inner.webgl.stencil_enabled {
                let (function, fail, depth_fail, pass, write_mask) = if front {
                    (
                        inner.webgl.stencil_front_func,
                        inner.webgl.stencil_fail,
                        inner.webgl.stencil_depth_fail,
                        inner.webgl.stencil_pass,
                        inner.webgl.stencil_write_mask,
                    )
                } else {
                    (
                        inner.webgl.stencil_back_func,
                        inner.webgl.stencil_back_fail,
                        inner.webgl.stencil_back_depth_fail,
                        inner.webgl.stencil_back_pass,
                        inner.webgl.stencil_back_write_mask,
                    )
                };
                let stored = u32::from(inner.webgl.stencil_buffer[pixel_index]);
                let value_mask = inner.webgl.stencil_value_mask;
                let reference = inner.webgl.stencil_ref.cast_unsigned() & value_mask;
                let passes = comparison_passes_u32(function, reference, stored & value_mask);
                let operation = if !passes {
                    fail
                } else if !depth_pass {
                    depth_fail
                } else {
                    pass
                };
                let updated = apply_stencil_op(
                    operation,
                    stored,
                    inner.webgl.stencil_ref.cast_unsigned(),
                    write_mask,
                );
                inner.webgl.stencil_buffer[pixel_index] =
                    u8::try_from(updated & 0xFF).unwrap_or_default();
                passes
            } else {
                true
            };
            if !depth_pass || !stencil_pass {
                continue;
            }
            if depth_enabled && depth_writes {
                inner.webgl.depth_buffer[pixel_index] = depth;
            }
            let straight_result = [
                channel_from_unit(pixel[0].clamp(0.0, 1.0)),
                channel_from_unit(pixel[1].clamp(0.0, 1.0)),
                channel_from_unit(pixel[2].clamp(0.0, 1.0)),
            ];
            let source_alpha = channel_from_unit(pixel[3].clamp(0.0, 1.0));
            let existing = inner.pixmap.pixels()[pixel_index];
            let premultiply = |channel: u8, alpha: u8| -> u8 {
                u8::try_from((u16::from(channel) * u16::from(alpha) + 127) / 255).unwrap_or(0)
            };
            let (red, green, blue, alpha) = if blend_enabled {
                let source = [
                    straight_result[0],
                    straight_result[1],
                    straight_result[2],
                    source_alpha,
                ];
                let destination = [
                    existing.red(),
                    existing.green(),
                    existing.blue(),
                    existing.alpha(),
                ];
                let blended = blend_rgba(blend, source, destination);
                let alpha = if mask[3] { blended[3] } else { destination[3] };
                let channel = |index| {
                    let value: u8 = if mask[index] {
                        blended[index]
                    } else {
                        destination[index]
                    };
                    value.min(alpha)
                };
                (channel(0), channel(1), channel(2), alpha)
            } else {
                let existing_alpha = existing.alpha();
                let unpremultiply = |channel: u8| -> u8 {
                    if existing_alpha == 0 {
                        0
                    } else {
                        u8::try_from(
                            ((u16::from(channel) * 255 + u16::from(existing_alpha) / 2)
                                / u16::from(existing_alpha))
                            .min(255),
                        )
                        .unwrap_or(255)
                    }
                };
                let alpha = if mask[3] {
                    source_alpha
                } else {
                    existing_alpha
                };
                let red = if mask[0] {
                    straight_result[0]
                } else {
                    unpremultiply(existing.red())
                };
                let green = if mask[1] {
                    straight_result[1]
                } else {
                    unpremultiply(existing.green())
                };
                let blue = if mask[2] {
                    straight_result[2]
                } else {
                    unpremultiply(existing.blue())
                };
                (
                    premultiply(red, alpha).min(alpha),
                    premultiply(green, alpha).min(alpha),
                    premultiply(blue, alpha).min(alpha),
                    alpha,
                )
            };
            if let Some(color) = PremultipliedColorU8::from_rgba(red, green, blue, alpha) {
                inner.pixmap.pixels_mut()[pixel_index] = color;
                touched = true;
            }
        }
    }
    if touched {
        inner.touch();
    }
}

#[allow(clippy::cast_precision_loss)]
#[allow(clippy::too_many_lines)]
fn apply_glsl_fragment_writes(inner: &mut CanvasInner, writes: &[GlslFragment]) {
    if writes.is_empty() {
        return;
    }
    let stride = inner.width as usize;
    let mask = inner.webgl.color_mask;
    let blend_enabled = inner.webgl.blend_enabled;
    let blend = inner.webgl.blend;
    let depth_enabled = inner.webgl.depth_enabled;
    let depth_writes = inner.webgl.depth_mask;
    let depth_func = inner.webgl.depth_func;
    for fragment in writes {
        let (x, y, color, depth) = (fragment.x, fragment.y, fragment.color, fragment.depth);
        let index = y as usize * stride + x as usize;
        let depth_pass =
            !depth_enabled || depth_passes(depth_func, depth, inner.webgl.depth_buffer[index]);
        let stencil_pass = if inner.webgl.stencil_enabled {
            let (function, fail, depth_fail, pass, write_mask) = if fragment.front {
                (
                    inner.webgl.stencil_front_func,
                    inner.webgl.stencil_fail,
                    inner.webgl.stencil_depth_fail,
                    inner.webgl.stencil_pass,
                    inner.webgl.stencil_write_mask,
                )
            } else {
                (
                    inner.webgl.stencil_back_func,
                    inner.webgl.stencil_back_fail,
                    inner.webgl.stencil_back_depth_fail,
                    inner.webgl.stencil_back_pass,
                    inner.webgl.stencil_back_write_mask,
                )
            };
            let stored = u32::from(inner.webgl.stencil_buffer[index]);
            let mask = inner.webgl.stencil_value_mask;
            let reference = inner.webgl.stencil_ref.cast_unsigned() & mask;
            let passes = comparison_passes_u32(function, reference, stored & mask);
            let operation = if !passes {
                fail
            } else if !depth_pass {
                depth_fail
            } else {
                pass
            };
            let updated = apply_stencil_op(
                operation,
                stored,
                inner.webgl.stencil_ref.cast_unsigned(),
                write_mask,
            );
            inner.webgl.stencil_buffer[index] = u8::try_from(updated & 0xFF).unwrap_or_default();
            passes
        } else {
            true
        };
        if !stencil_pass || !depth_pass {
            continue;
        }
        if depth_enabled && depth_writes {
            inner.webgl.depth_buffer[index] = depth;
        }
        let existing = inner.pixmap.pixels()[index];
        let straight = [
            channel_from_unit(color[0]),
            channel_from_unit(color[1]),
            channel_from_unit(color[2]),
        ];
        let source_alpha = channel_from_unit(color[3]);
        let premultiply = |channel: u8, alpha: u8| -> u8 {
            u8::try_from((u16::from(channel) * u16::from(alpha) + 127) / 255).unwrap_or(0)
        };
        let (red, green, blue, alpha) = if blend_enabled {
            let source = [straight[0], straight[1], straight[2], source_alpha];
            let destination = [
                existing.red(),
                existing.green(),
                existing.blue(),
                existing.alpha(),
            ];
            let blended = blend_rgba(blend, source, destination);
            let alpha = if mask[3] { blended[3] } else { destination[3] };
            let channel = |index| {
                let value: u8 = if mask[index] {
                    blended[index]
                } else {
                    destination[index]
                };
                value.min(alpha)
            };
            (channel(0), channel(1), channel(2), alpha)
        } else {
            let existing_alpha = existing.alpha();
            let unpremultiply = |channel: u8| -> u8 {
                if existing_alpha == 0 {
                    0
                } else {
                    u8::try_from(
                        ((u16::from(channel) * 255 + u16::from(existing_alpha) / 2)
                            / u16::from(existing_alpha))
                        .min(255),
                    )
                    .unwrap_or(255)
                }
            };
            let alpha = if mask[3] {
                source_alpha
            } else {
                existing_alpha
            };
            let red = if mask[0] {
                straight[0]
            } else {
                unpremultiply(existing.red())
            };
            let green = if mask[1] {
                straight[1]
            } else {
                unpremultiply(existing.green())
            };
            let blue = if mask[2] {
                straight[2]
            } else {
                unpremultiply(existing.blue())
            };
            (
                premultiply(red, alpha).min(alpha),
                premultiply(green, alpha).min(alpha),
                premultiply(blue, alpha).min(alpha),
                alpha,
            )
        };
        if let Some(pixel) = PremultipliedColorU8::from_rgba(red, green, blue, alpha) {
            inner.pixmap.pixels_mut()[index] = pixel;
        }
    }
    inner.touch();
}

#[allow(clippy::cast_precision_loss)]
fn webgl_read_component(bytes: &[u8], offset: usize, kind: u32, normalized: bool) -> Option<f32> {
    let size = webgl_component_size(kind);
    let data = bytes.get(offset..offset.checked_add(size)?)?;
    Some(match kind {
        0x1400 => {
            let value = f32::from(i8::from_le_bytes([data[0]]));
            if normalized {
                (value / 127.0).max(-1.0)
            } else {
                value
            }
        }
        0x1401 => {
            let value = f32::from(data[0]);
            if normalized { value / 255.0 } else { value }
        }
        0x1402 => {
            let value = f32::from(i16::from_le_bytes([data[0], data[1]]));
            if normalized {
                (value / 32767.0).max(-1.0)
            } else {
                value
            }
        }
        0x1403 => {
            let value = f32::from(u16::from_le_bytes([data[0], data[1]]));
            if normalized { value / 65535.0 } else { value }
        }
        0x1404 => i32::from_le_bytes(data.try_into().ok()?) as f32,
        0x1405 => u32::from_le_bytes(data.try_into().ok()?) as f32,
        0x1406 => f32::from_le_bytes(data.try_into().ok()?),
        _ => return None,
    })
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

#[derive(Clone, Debug)]
struct ParsedCanvasFont {
    px: f32,
    weight: u16,
    italic: bool,
    families: Vec<String>,
}

struct PositionedGlyph {
    start_x: f32,
    end_x: f32,
    y_offset: f32,
    glyph_id: u16,
}

struct CanvasGlyphOutline<'a> {
    builder: &'a mut PathBuilder,
    scale: f32,
    origin_x: f32,
    baseline_y: f32,
}

impl CanvasGlyphOutline<'_> {
    fn x(&self, value: f32) -> f32 {
        self.origin_x + value * self.scale
    }

    fn y(&self, value: f32) -> f32 {
        self.baseline_y - value * self.scale
    }
}

impl OutlineBuilder for CanvasGlyphOutline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.builder.move_to(self.x(x), self.y(y));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.builder.line_to(self.x(x), self.y(y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.builder
            .quad_to(self.x(x1), self.y(y1), self.x(x), self.y(y));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.builder.cubic_to(
            self.x(x1),
            self.y(y1),
            self.x(x2),
            self.y(y2),
            self.x(x),
            self.y(y),
        );
    }

    fn close(&mut self) {
        self.builder.close();
    }
}

#[allow(clippy::cast_precision_loss)]
fn build_glyph_outline(
    face: &ttf_parser::Face<'_>,
    glyphs: &[PositionedGlyph],
    px: f32,
    origin_x: f32,
    baseline_y: f32,
) -> Option<Path> {
    let scale = px / f32::from(face.units_per_em());
    let mut builder = PathBuilder::new();
    for glyph in glyphs {
        let glyph_id = ttf_parser::GlyphId(glyph.glyph_id);
        let mut outline = CanvasGlyphOutline {
            builder: &mut builder,
            scale,
            origin_x: origin_x + glyph.start_x,
            baseline_y: baseline_y + glyph.y_offset,
        };
        let _ = face.outline_glyph(glyph_id, &mut outline);
    }
    builder.finish()
}

#[allow(clippy::cast_precision_loss)]
fn position_glyphs(
    resolved: &ResolvedCanvasFont,
    text: &str,
    px: f32,
    letter_spacing: f32,
    word_spacing: f32,
) -> Vec<PositionedGlyph> {
    let Some(face) = rustybuzz::Face::from_slice(&resolved.bytes, resolved.face_index) else {
        return Vec::new();
    };
    let scale = px / face.units_per_em() as f32;
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    let shaped = rustybuzz::shape(&face, &[], buffer);
    let mut glyphs = Vec::new();
    let mut pen = 0.0_f32;
    for (info, position) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        let glyph_id = u16::try_from(info.glyph_id).unwrap_or_default();
        let start_x = pen + position.x_offset as f32 * scale;
        let advance = position.x_advance as f32 * scale;
        pen += advance;
        if text.as_bytes().get(info.cluster as usize) == Some(&b' ') {
            pen += word_spacing;
        }
        pen += letter_spacing;
        glyphs.push(PositionedGlyph {
            start_x,
            end_x: pen,
            y_offset: -(position.y_offset as f32 * scale),
            glyph_id,
        });
    }
    glyphs
}

fn parse_canvas_font(source: &str) -> Result<ParsedCanvasFont, ()> {
    let lower = source.to_ascii_lowercase();
    let px_index = lower.find("px").ok_or(())?;
    let prefix = source[..px_index].trim();
    let size = prefix.split_whitespace().last().ok_or(())?;
    let px: f32 = size.parse().map_err(|_| ())?;
    if !px.is_finite() || px <= 0.0 {
        return Err(());
    }
    let style_prefix = prefix[..prefix.len() - size.len()].to_ascii_lowercase();
    let weight = style_prefix
        .split_whitespace()
        .find_map(|token| token.parse::<u16>().ok())
        .filter(|weight| (100..=900).contains(weight))
        .unwrap_or_else(|| {
            if style_prefix.contains("bold") {
                700
            } else {
                400
            }
        });
    let italic = style_prefix.contains("italic") || style_prefix.contains("oblique");
    let mut families_source = source[px_index + 2..].trim_start();
    if let Some(line_height) = families_source.strip_prefix('/') {
        families_source = line_height
            .trim_start_matches(|character: char| {
                character.is_ascii_alphanumeric() || character == '.'
            })
            .trim_start();
    }
    let families: Vec<String> = families_source
        .split(',')
        .map(|family| family.trim().trim_matches(['\'', '"']).trim().to_owned())
        .filter(|family| !family.is_empty())
        .collect();
    if families.is_empty() {
        return Err(());
    }
    Ok(ParsedCanvasFont {
        px,
        weight,
        italic,
        families,
    })
}

struct ResolvedCanvasFont {
    bytes: Vec<u8>,
    face_index: u32,
}

fn resolve_system_font(
    parsed: &ParsedCanvasFont,
    custom: &CanvasFontRegistry,
) -> Option<Arc<ResolvedCanvasFont>> {
    static DATABASE: OnceLock<fontdb::Database> = OnceLock::new();
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<ResolvedCanvasFont>>>> = OnceLock::new();
    if let Some(font) = custom.resolve(parsed) {
        return Some(font);
    }
    let key = format!(
        "{}:{}:{}",
        parsed.weight,
        parsed.italic,
        parsed.families.join(",")
    );
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(font) = cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
        .cloned()
    {
        return Some(font);
    }

    let database = DATABASE.get_or_init(|| {
        let mut database = fontdb::Database::new();
        database.load_system_fonts();
        database
    });
    let family_values: Vec<fontdb::Family<'_>> = parsed
        .families
        .iter()
        .map(|family| match family.to_ascii_lowercase().as_str() {
            "serif" => fontdb::Family::Serif,
            "sans-serif" => fontdb::Family::SansSerif,
            "monospace" => fontdb::Family::Monospace,
            "cursive" => fontdb::Family::Cursive,
            "fantasy" => fontdb::Family::Fantasy,
            _ => fontdb::Family::Name(family),
        })
        .collect();
    let style = if parsed.italic {
        fontdb::Style::Italic
    } else {
        fontdb::Style::Normal
    };
    let query = fontdb::Query {
        families: &family_values,
        weight: fontdb::Weight(parsed.weight),
        style,
        ..fontdb::Query::default()
    };
    let sans_serif_query = fontdb::Query {
        families: &[fontdb::Family::SansSerif],
        weight: fontdb::Weight(parsed.weight),
        style,
        ..fontdb::Query::default()
    };
    let face = database.query(&query).or_else(|| {
        ["DejaVu Sans", "Noto Sans", "Liberation Sans"]
            .into_iter()
            .find_map(|family| {
                database.query(&fontdb::Query {
                    families: &[fontdb::Family::Name(family)],
                    weight: fontdb::Weight(parsed.weight),
                    style,
                    ..fontdb::Query::default()
                })
            })
            .or_else(|| database.query(&sans_serif_query))
            .or_else(|| database.faces().next().map(|installed| installed.id))
    })?;
    let (bytes, face_index) =
        database.with_face_data(face, |data, face_index| (data.to_vec(), face_index))?;
    let font = Arc::new(ResolvedCanvasFont { bytes, face_index });
    cache
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, Arc::clone(&font));
    Some(font)
}

fn canvas_font_line_metrics(face: &ttf_parser::Face<'_>, px: f32) -> (f32, f32) {
    let scale = px / f32::from(face.units_per_em());
    (
        f32::from(face.ascender()) * scale,
        f32::from(face.descender()) * scale,
    )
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

#[allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines
)]
fn append_round_rect(
    path: &mut Vec<PathCommand>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radii: [f32; 4],
) {
    let mut x = x;
    let mut y = y;
    let mut width = width;
    let mut height = height;
    let [
        mut top_left,
        mut top_right,
        mut bottom_right,
        mut bottom_left,
    ] = radii;
    if width < 0.0 {
        x += width;
        width = -width;
        std::mem::swap(&mut top_left, &mut top_right);
        std::mem::swap(&mut bottom_left, &mut bottom_right);
    }
    if height < 0.0 {
        y += height;
        height = -height;
        std::mem::swap(&mut top_left, &mut bottom_left);
        std::mem::swap(&mut top_right, &mut bottom_right);
    }
    if width == 0.0 || height == 0.0 {
        return;
    }
    let scale = [
        width / (top_left + top_right).max(f32::EPSILON),
        width / (bottom_left + bottom_right).max(f32::EPSILON),
        height / (top_left + bottom_left).max(f32::EPSILON),
        height / (top_right + bottom_right).max(f32::EPSILON),
    ]
    .into_iter()
    .fold(1.0_f32, f32::min);
    top_left *= scale;
    top_right *= scale;
    bottom_right *= scale;
    bottom_left *= scale;
    if [top_left, top_right, bottom_right, bottom_left]
        .into_iter()
        .all(|radius| radius == 0.0)
    {
        path.push(PathCommand::Rect(x, y, width, height));
        return;
    }
    path.push(PathCommand::MoveTo(x + top_left, y));
    if top_right > 0.0 {
        append_ellipse(
            path,
            x + width - top_right,
            y + top_right,
            top_right,
            top_right,
            0.0,
            -PI / 2.0,
            0.0,
            false,
        );
    } else {
        path.push(PathCommand::LineTo(x + width, y));
    }
    if bottom_right > 0.0 {
        append_ellipse(
            path,
            x + width - bottom_right,
            y + height - bottom_right,
            bottom_right,
            bottom_right,
            0.0,
            0.0,
            PI / 2.0,
            false,
        );
    } else {
        path.push(PathCommand::LineTo(x + width, y + height));
    }
    if bottom_left > 0.0 {
        append_ellipse(
            path,
            x + bottom_left,
            y + height - bottom_left,
            bottom_left,
            bottom_left,
            0.0,
            PI / 2.0,
            PI,
            false,
        );
    } else {
        path.push(PathCommand::LineTo(x, y + height));
    }
    if top_left > 0.0 {
        append_ellipse(
            path,
            x + top_left,
            y + top_left,
            top_left,
            top_left,
            0.0,
            PI,
            3.0 * PI / 2.0,
            false,
        );
    } else {
        path.push(PathCommand::LineTo(x, y));
    }
    path.push(PathCommand::Close);
}

fn build_path_commands(commands: &[PathCommand]) -> Option<Path> {
    if commands.is_empty() {
        return None;
    }
    let mut builder = PathBuilder::new();
    for command in commands {
        match *command {
            PathCommand::MoveTo(x, y) => builder.move_to(x, y),
            PathCommand::LineTo(x, y) => builder.line_to(x, y),
            PathCommand::QuadTo(x1, y1, x, y) => builder.quad_to(x1, y1, x, y),
            PathCommand::CubicTo(x1, y1, x2, y2, x, y) => builder.cubic_to(x1, y1, x2, y2, x, y),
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

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn decode_path_commands(encoded: &[f32]) -> Option<Vec<PathCommand>> {
    if encoded.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let mut commands = Vec::new();
    let mut index = 0;
    let take = |index: &mut usize, count: usize| -> Option<&[f32]> {
        let end = index.checked_add(count)?;
        let values = encoded.get(*index..end)?;
        *index = end;
        Some(values)
    };
    while index < encoded.len() {
        let tag = encoded[index] as u32;
        index += 1;
        match tag {
            0 => {
                let v = take(&mut index, 2)?;
                commands.push(PathCommand::MoveTo(v[0], v[1]));
            }
            1 => {
                let v = take(&mut index, 2)?;
                commands.push(PathCommand::LineTo(v[0], v[1]));
            }
            2 => {
                let v = take(&mut index, 4)?;
                commands.push(PathCommand::QuadTo(v[0], v[1], v[2], v[3]));
            }
            3 => {
                let v = take(&mut index, 6)?;
                commands.push(PathCommand::CubicTo(v[0], v[1], v[2], v[3], v[4], v[5]));
            }
            4 => commands.push(PathCommand::Close),
            5 => {
                let v = take(&mut index, 4)?;
                commands.push(PathCommand::Rect(v[0], v[1], v[2], v[3]));
            }
            6 => {
                let v = take(&mut index, 8)?;
                append_ellipse(
                    &mut commands,
                    v[0],
                    v[1],
                    v[2],
                    v[3],
                    v[4],
                    v[5],
                    v[6],
                    v[7] != 0.0,
                );
            }
            7 => {
                let v = take(&mut index, 8)?;
                append_round_rect(
                    &mut commands,
                    v[0],
                    v[1],
                    v[2],
                    v[3],
                    [v[4], v[5], v[6], v[7]],
                );
            }
            8 => {
                let v = take(&mut index, 7)?;
                let count = v[6] as usize;
                let nested = take(&mut index, count)?;
                commands.extend(transform_path_commands(
                    &decode_path_commands(nested)?,
                    [v[0], v[1], v[2], v[3], v[4], v[5]],
                ));
            }
            9 => {
                let v = take(&mut index, 5)?;
                append_arc_to(&mut commands, v[0], v[1], v[2], v[3], v[4]);
            }
            _ => return None,
        }
    }
    Some(commands)
}

#[allow(clippy::cast_possible_truncation)]
fn transform_path_commands(commands: &[PathCommand], matrix: [f32; 6]) -> Vec<PathCommand> {
    let point = |x: f32, y: f32| {
        (
            matrix[0] * x + matrix[2] * y + matrix[4],
            matrix[1] * x + matrix[3] * y + matrix[5],
        )
    };
    let mut output = Vec::with_capacity(commands.len() + 4);
    for command in commands {
        match *command {
            PathCommand::MoveTo(x, y) => {
                let (x, y) = point(x, y);
                output.push(PathCommand::MoveTo(x, y));
            }
            PathCommand::LineTo(x, y) => {
                let (x, y) = point(x, y);
                output.push(PathCommand::LineTo(x, y));
            }
            PathCommand::QuadTo(x1, y1, x, y) => {
                let (x1, y1) = point(x1, y1);
                let (x, y) = point(x, y);
                output.push(PathCommand::QuadTo(x1, y1, x, y));
            }
            PathCommand::CubicTo(x1, y1, x2, y2, x, y) => {
                let (x1, y1) = point(x1, y1);
                let (x2, y2) = point(x2, y2);
                let (x, y) = point(x, y);
                output.push(PathCommand::CubicTo(x1, y1, x2, y2, x, y));
            }
            PathCommand::Rect(x, y, width, height) => {
                let (x0, y0) = point(x, y);
                let (x1, y1) = point(x + width, y);
                let (x2, y2) = point(x + width, y + height);
                let (x3, y3) = point(x, y + height);
                output.extend([
                    PathCommand::MoveTo(x0, y0),
                    PathCommand::LineTo(x1, y1),
                    PathCommand::LineTo(x2, y2),
                    PathCommand::LineTo(x3, y3),
                    PathCommand::Close,
                ]);
            }
            PathCommand::Close => output.push(PathCommand::Close),
        }
    }
    output
}

fn current_path_point(path: &[PathCommand]) -> Option<(f32, f32)> {
    let mut current = None;
    let mut subpath_start = None;
    for command in path {
        match *command {
            PathCommand::LineTo(x, y)
            | PathCommand::QuadTo(_, _, x, y)
            | PathCommand::CubicTo(_, _, _, _, x, y) => current = Some((x, y)),
            PathCommand::MoveTo(x, y) | PathCommand::Rect(x, y, _, _) => {
                current = Some((x, y));
                subpath_start = Some((x, y));
            }
            PathCommand::Close => current = subpath_start,
        }
    }
    current
}

#[allow(clippy::many_single_char_names, clippy::similar_names)]
fn append_arc_to(path: &mut Vec<PathCommand>, x1: f32, y1: f32, x2: f32, y2: f32, radius: f32) {
    let Some((x0, y0)) = current_path_point(path) else {
        path.push(PathCommand::MoveTo(x1, y1));
        return;
    };
    let first = (x0 - x1, y0 - y1);
    let second = (x2 - x1, y2 - y1);
    let first_length = first.0.hypot(first.1);
    let second_length = second.0.hypot(second.1);
    if radius == 0.0 || first_length <= f32::EPSILON || second_length <= f32::EPSILON {
        path.push(PathCommand::LineTo(x1, y1));
        return;
    }
    let u1 = (first.0 / first_length, first.1 / first_length);
    let u2 = (second.0 / second_length, second.1 / second_length);
    let cross = u1.0 * u2.1 - u1.1 * u2.0;
    let cosine = (u1.0 * u2.0 + u1.1 * u2.1).clamp(-1.0, 1.0);
    let theta = cosine.acos();
    let half_tangent = (theta * 0.5).tan();
    if cross.abs() <= 1.0e-6 || half_tangent.abs() <= 1.0e-6 {
        path.push(PathCommand::LineTo(x1, y1));
        return;
    }
    let tangent_distance = radius / half_tangent;
    let tangent1 = (x1 + u1.0 * tangent_distance, y1 + u1.1 * tangent_distance);
    let bisector = (u1.0 + u2.0, u1.1 + u2.1);
    let bisector_length = bisector.0.hypot(bisector.1);
    if !tangent_distance.is_finite() || bisector_length <= f32::EPSILON {
        path.push(PathCommand::LineTo(x1, y1));
        return;
    }
    let center_distance = radius / (theta * 0.5).sin();
    let center = (
        x1 + bisector.0 / bisector_length * center_distance,
        y1 + bisector.1 / bisector_length * center_distance,
    );
    let start_angle = (tangent1.1 - center.1).atan2(tangent1.0 - center.0);
    let sweep = (PI - theta) * -cross.signum();
    append_ellipse(
        path,
        center.0,
        center.1,
        radius,
        radius,
        0.0,
        start_angle,
        start_angle + sweep,
        sweep < 0.0,
    );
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

#[cfg(test)]
mod tests {
    use super::{CanvasFontRegistry, CanvasSurface};
    use std::sync::Arc;

    #[test]
    fn suppressed_paints_do_not_modify_pixels_and_can_resume() {
        let surface = CanvasSurface::new(4, 4, Arc::new(CanvasFontRegistry::default())).unwrap();
        surface.set_paint_suppressed(true);
        surface.fill_rect(0.0, 0.0, 4.0, 4.0);
        assert!(
            surface
                .get_image_data(0, 0, 4, 4)
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 0)
        );

        surface.set_paint_suppressed(false);
        surface.fill_rect(0.0, 0.0, 4.0, 4.0);
        assert!(
            surface
                .get_image_data(0, 0, 4, 4)
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
    }
}
