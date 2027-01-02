//! Hardware fragment execution over the validated Naga fragment module.
//!
//! The WebGL-compatible vertex stage is still evaluated by the deterministic Rust path.
//! This backend consumes its clip-space triangles and interpolated varyings, compiles the
//! linked fragment IR for `wgpu`, renders to an offscreen RGBA8 target and reads it back.
//! Unsupported bindings or render states return `None`, so callers retain the CPU path.

#![allow(clippy::too_many_lines)]

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, mpsc};

use half::f16;
use naga::{
    AddressSpace, Binding, Handle, Interpolation, Sampling, Scalar, ScalarKind, TypeInner,
    VectorSize,
};
use sha2::{Digest, Sha256};
use wgpu::{
    AddressMode, Backends, BindGroup, BindGroupEntry, BindGroupLayout, BindGroupLayoutEntry,
    BindingResource, BindingType, BlendComponent, BlendFactor, BlendOperation, BlendState, Buffer,
    BufferAsyncError, BufferBindingType, BufferDescriptor, BufferUsages, ColorTargetState,
    ColorWrites, CommandEncoderDescriptor, CompareFunction, Device, DeviceDescriptor, Extent3d,
    Face, FilterMode, FragmentState, FrontFace, Instance, MapMode, MultisampleState,
    PipelineLayoutDescriptor, PollType, PowerPreference, PrimitiveState, RenderPipeline,
    RenderPipelineDescriptor, RequestAdapterOptions, Sampler, SamplerBindingType,
    SamplerDescriptor, ShaderModule, ShaderModuleDescriptor, ShaderSource, ShaderStages,
    StencilFaceState, StencilOperation, StencilState, TexelCopyBufferInfo, TexelCopyBufferLayout,
    TexelCopyTextureInfo, Texture, TextureDescriptor, TextureDimension, TextureFormat,
    TextureSampleType, TextureUsages, TextureViewDescriptor, TextureViewDimension, VertexAttribute,
    VertexBufferLayout, VertexFormat, VertexState, VertexStepMode,
};

use crate::program::{Program, UniformType, VertexOutput};
use crate::value::{Texture2D, UniformValue};

const TARGET_FORMAT: TextureFormat = TextureFormat::Rgba16Float;
const COMPOSITE_TARGET_FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// Adapter selected for the optional hardware fragment backend.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GpuAdapterInfo {
    /// Human-readable adapter name.
    pub name: String,
    /// Selected graphics backend.
    pub backend: String,
    /// Discrete, integrated, virtual or software adapter classification.
    pub device_type: String,
}

/// Floating-point RGBA fragment output read back from the hardware backend.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuFrame {
    width: u32,
    height: u32,
    pixels: Vec<f32>,
    depths: Vec<f32>,
    stencil: Vec<u8>,
}

/// Fixed-function WebGL blend equation.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GpuBlendOperation {
    /// Source plus destination.
    Add,
    /// Source minus destination.
    Subtract,
    /// Destination minus source.
    ReverseSubtract,
    /// Per-channel minimum.
    Min,
    /// Per-channel maximum.
    Max,
}

impl GpuBlendOperation {
    const fn wgpu(self) -> BlendOperation {
        match self {
            Self::Add => BlendOperation::Add,
            Self::Subtract => BlendOperation::Subtract,
            Self::ReverseSubtract => BlendOperation::ReverseSubtract,
            Self::Min => BlendOperation::Min,
            Self::Max => BlendOperation::Max,
        }
    }
}

/// Blend equation admitted by the native compositing path.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GpuBlendMode {
    /// Premultiplied WebGL `SRC_ALPHA, ONE_MINUS_SRC_ALPHA` source-over blending.
    SourceOver,
    /// Premultiplied `SRC_ALPHA, ONE` additive blending, saturated on 8-bit readback.
    Additive,
    /// Premultiplied-input `ONE, ONE_MINUS_SRC_ALPHA` source-over blending.
    PremultipliedSourceOver,
    /// Premultiplied-input `ONE, ONE` additive blending.
    PremultipliedAdditive,
    /// Replaces the target with premultiplied straight-alpha source output.
    ///
    /// This internal fixed-function state implements WebGL drawing with blending disabled:
    /// RGB uses `SRC_ALPHA, ZERO` and alpha uses `SRC_ALPHA_SATURATE, ZERO`.
    PremultipliedReplace,
    /// Straight-alpha `ZERO, SRC_COLOR` multiplicative blending.
    Multiply,
    /// Premultiplied-input `ZERO, SRC_COLOR` color and `ZERO, SRC_ALPHA` alpha.
    PremultipliedMultiply,
    /// `ONE, ONE_MINUS_SRC_COLOR` color and `ONE, ONE_MINUS_SRC_ALPHA` alpha.
    Screen,
    /// `ZERO, ONE_MINUS_SRC_COLOR` color and `ZERO, ONE` alpha.
    Subtractive,
    /// Arbitrary constant-free factors and per-channel operations.
    Custom(GpuBlendState),
}

impl GpuBlendMode {
    /// RGB and alpha `(source, destination)` factors for this WebGL blend mode.
    pub const fn factors(
        self,
    ) -> (
        GpuBlendFactor,
        GpuBlendFactor,
        GpuBlendFactor,
        GpuBlendFactor,
    ) {
        use GpuBlendFactor::{
            One, OneMinusSrc, OneMinusSrcAlpha, Src, SrcAlpha, SrcAlphaSaturated, Zero,
        };
        match self {
            Self::SourceOver => (SrcAlpha, OneMinusSrcAlpha, One, OneMinusSrcAlpha),
            Self::Additive => (SrcAlpha, One, One, One),
            Self::PremultipliedSourceOver => (One, OneMinusSrcAlpha, One, OneMinusSrcAlpha),
            Self::PremultipliedAdditive => (One, One, One, One),
            Self::PremultipliedReplace => (SrcAlpha, Zero, SrcAlphaSaturated, Zero),
            Self::Multiply => (Zero, Src, Zero, Src),
            Self::PremultipliedMultiply => (Zero, Src, Zero, SrcAlpha),
            Self::Screen => (One, OneMinusSrc, One, OneMinusSrcAlpha),
            Self::Subtractive => (Zero, OneMinusSrc, Zero, One),
            Self::Custom(state) => (
                state.color_source,
                state.color_destination,
                state.alpha_source,
                state.alpha_destination,
            ),
        }
    }

    /// RGB and alpha blend operations.
    pub const fn operations(self) -> (GpuBlendOperation, GpuBlendOperation) {
        match self {
            Self::Custom(state) => (state.color_operation, state.alpha_operation),
            _ => (GpuBlendOperation::Add, GpuBlendOperation::Add),
        }
    }

    /// WebGL blend color as normalized 8-bit RGBA.
    pub const fn constant(self) -> [u8; 4] {
        match self {
            Self::Custom(state) => state.blend_constant,
            _ => [0; 4],
        }
    }

    /// Pipeline factor/operation identity independent of the dynamic blend color value.
    #[must_use]
    pub const fn pipeline_identity(self) -> Self {
        match self {
            Self::Custom(state) => Self::Custom(GpuBlendState {
                blend_constant: [0; 4],
                ..state
            }),
            named => named,
        }
    }
}

/// Complete fixed-function blend recipe.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct GpuBlendState {
    /// RGB source factor.
    pub color_source: GpuBlendFactor,
    /// RGB destination factor.
    pub color_destination: GpuBlendFactor,
    /// Alpha source factor.
    pub alpha_source: GpuBlendFactor,
    /// Alpha destination factor.
    pub alpha_destination: GpuBlendFactor,
    /// RGB equation.
    pub color_operation: GpuBlendOperation,
    /// Alpha equation.
    pub alpha_operation: GpuBlendOperation,
    /// Constant blend color as normalized 8-bit RGBA.
    pub blend_constant: [u8; 4],
}

/// Fixed-function factor used by a [`GpuBlendMode`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GpuBlendFactor {
    /// Zero.
    Zero,
    /// One.
    One,
    /// The source component, or source alpha in the alpha equation.
    Src,
    /// One minus the source component.
    OneMinusSrc,
    /// Source alpha.
    SrcAlpha,
    /// One minus source alpha.
    OneMinusSrcAlpha,
    /// The destination component, or destination alpha in the alpha equation.
    Dst,
    /// One minus the destination component.
    OneMinusDst,
    /// Destination alpha.
    DstAlpha,
    /// One minus destination alpha.
    OneMinusDstAlpha,
    /// `min(source alpha, one minus destination alpha)` for color and one for alpha.
    SrcAlphaSaturated,
    /// Constant color component, or constant alpha in the alpha equation.
    ConstantColor,
    /// One minus constant color component.
    OneMinusConstantColor,
    /// Constant alpha used for every selected color component.
    ConstantAlpha,
    /// One minus constant alpha.
    OneMinusConstantAlpha,
}

impl GpuBlendFactor {
    const fn wgpu(self) -> BlendFactor {
        match self {
            Self::Zero => BlendFactor::Zero,
            Self::One => BlendFactor::One,
            Self::Src => BlendFactor::Src,
            Self::OneMinusSrc => BlendFactor::OneMinusSrc,
            Self::SrcAlpha => BlendFactor::SrcAlpha,
            Self::OneMinusSrcAlpha => BlendFactor::OneMinusSrcAlpha,
            Self::Dst => BlendFactor::Dst,
            Self::OneMinusDst => BlendFactor::OneMinusDst,
            Self::DstAlpha => BlendFactor::DstAlpha,
            Self::OneMinusDstAlpha => BlendFactor::OneMinusDstAlpha,
            Self::SrcAlphaSaturated => BlendFactor::SrcAlphaSaturated,
            Self::ConstantColor | Self::ConstantAlpha => BlendFactor::Constant,
            Self::OneMinusConstantColor | Self::OneMinusConstantAlpha => {
                BlendFactor::OneMinusConstant
            }
        }
    }
}

/// Depth comparison used by a native composite draw.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GpuCompareFunction {
    /// No fragment passes.
    Never,
    /// A fragment passes when its depth is lower than the stored depth.
    Less,
    /// A fragment passes when its depth equals the stored depth.
    Equal,
    /// A fragment passes when its depth is lower than or equal to the stored depth.
    LessEqual,
    /// A fragment passes when its depth is higher than the stored depth.
    Greater,
    /// A fragment passes when its depth differs from the stored depth.
    NotEqual,
    /// A fragment passes when its depth is higher than or equal to the stored depth.
    GreaterEqual,
    /// Every fragment passes.
    Always,
}

impl GpuCompareFunction {
    /// Converts a WebGL `depthFunc` enum to the native comparison.
    pub const fn from_webgl(value: u32) -> Option<Self> {
        Some(match value {
            0x0200 => Self::Never,
            0x0201 => Self::Less,
            0x0202 => Self::Equal,
            0x0203 => Self::LessEqual,
            0x0204 => Self::Greater,
            0x0205 => Self::NotEqual,
            0x0206 => Self::GreaterEqual,
            0x0207 => Self::Always,
            _ => return None,
        })
    }

    const fn wgpu(self) -> CompareFunction {
        match self {
            Self::Never => CompareFunction::Never,
            Self::Less => CompareFunction::Less,
            Self::Equal => CompareFunction::Equal,
            Self::LessEqual => CompareFunction::LessEqual,
            Self::Greater => CompareFunction::Greater,
            Self::NotEqual => CompareFunction::NotEqual,
            Self::GreaterEqual => CompareFunction::GreaterEqual,
            Self::Always => CompareFunction::Always,
        }
    }
}

/// Persistent depth state for one draw in a [`GpuCompositeSession`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GpuDepthState {
    /// Comparison against the session's retained depth attachment.
    pub compare: GpuCompareFunction,
    /// Whether passing fragments replace the stored depth.
    pub write: bool,
}

impl Default for GpuDepthState {
    fn default() -> Self {
        Self {
            compare: GpuCompareFunction::Always,
            write: false,
        }
    }
}

/// Winding used to classify front-facing primitives for stencil state.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GpuFrontFace {
    /// Counter-clockwise clip-space triangles are front-facing (WebGL `CCW`).
    CounterClockwise,
    /// Clockwise clip-space triangles are front-facing (WebGL `CW`).
    Clockwise,
}

impl GpuFrontFace {
    const fn wgpu(self) -> FrontFace {
        match self {
            Self::CounterClockwise => FrontFace::Ccw,
            Self::Clockwise => FrontFace::Cw,
        }
    }

    /// Whether a signed clip-space triangle area classifies as front-facing.
    pub fn is_front(self, signed_area: f32) -> bool {
        match self {
            Self::CounterClockwise => signed_area > 0.0,
            Self::Clockwise => signed_area < 0.0,
        }
    }
}

/// Fixed-function stencil update performed by a native draw.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum GpuStencilOperation {
    /// Preserve the stored value.
    Keep,
    /// Replace the value with zero.
    Zero,
    /// Replace the value with the masked reference.
    Replace,
    /// Increment, saturating at 255.
    IncrementClamp,
    /// Decrement, saturating at zero.
    DecrementClamp,
    /// Bitwise invert the stored value.
    Invert,
    /// Increment modulo 256.
    IncrementWrap,
    /// Decrement modulo 256.
    DecrementWrap,
}

impl GpuStencilOperation {
    /// Converts a WebGL stencil operation enum to the native operation.
    pub const fn from_webgl(value: u32) -> Option<Self> {
        Some(match value {
            0x1E00 => Self::Keep,
            0x0000 => Self::Zero,
            0x1E01 => Self::Replace,
            0x1E02 => Self::IncrementClamp,
            0x1E03 => Self::DecrementClamp,
            0x150A => Self::Invert,
            0x8507 => Self::IncrementWrap,
            0x8508 => Self::DecrementWrap,
            _ => return None,
        })
    }

    const fn wgpu(self) -> StencilOperation {
        match self {
            Self::Keep => StencilOperation::Keep,
            Self::Zero => StencilOperation::Zero,
            Self::Replace => StencilOperation::Replace,
            Self::IncrementClamp => StencilOperation::IncrementClamp,
            Self::DecrementClamp => StencilOperation::DecrementClamp,
            Self::Invert => StencilOperation::Invert,
            Self::IncrementWrap => StencilOperation::IncrementWrap,
            Self::DecrementWrap => StencilOperation::DecrementWrap,
        }
    }
}

/// Stencil comparison and update state for one primitive face.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct GpuStencilFaceState {
    /// Comparison applied to the masked reference and stored value.
    pub compare: GpuCompareFunction,
    /// Update when the stencil comparison fails.
    pub fail_operation: GpuStencilOperation,
    /// Update when stencil passes but depth fails.
    pub depth_fail_operation: GpuStencilOperation,
    /// Update when both stencil and depth pass.
    pub pass_operation: GpuStencilOperation,
}

impl Default for GpuStencilFaceState {
    fn default() -> Self {
        Self {
            compare: GpuCompareFunction::Always,
            fail_operation: GpuStencilOperation::Keep,
            depth_fail_operation: GpuStencilOperation::Keep,
            pass_operation: GpuStencilOperation::Keep,
        }
    }
}

/// Persistent stencil state for one draw in a [`GpuCompositeSession`].
///
/// The reference is dynamic render-pass state and is excluded from compiled pipeline identity.
/// Separate front and back write masks are supported by an ordered multi-pipeline draw.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct GpuStencilState {
    /// Whether stencil comparison and update are active.
    pub enabled: bool,
    /// Winding used to classify front-facing primitives.
    pub front_face: GpuFrontFace,
    /// Front-face comparison and operations.
    pub front: GpuStencilFaceState,
    /// Back-face comparison and operations.
    pub back: GpuStencilFaceState,
    /// Shared stencil comparison and reference mask.
    pub read_mask: u8,
    /// Front-face stencil update mask.
    pub front_write_mask: u8,
    /// Back-face stencil update mask.
    pub back_write_mask: u8,
    /// Unsigned comparison and replacement reference.
    pub reference: u8,
}

impl Default for GpuStencilState {
    fn default() -> Self {
        Self {
            enabled: false,
            front_face: GpuFrontFace::CounterClockwise,
            front: GpuStencilFaceState::default(),
            back: GpuStencilFaceState::default(),
            read_mask: u8::MAX,
            front_write_mask: u8::MAX,
            back_write_mask: u8::MAX,
            reference: 0,
        }
    }
}

impl GpuStencilState {
    /// Pipeline identity with dynamic reference state removed.
    #[must_use]
    pub const fn pipeline_identity(self) -> Self {
        if !self.enabled {
            return Self {
                enabled: false,
                front_face: GpuFrontFace::CounterClockwise,
                front: GpuStencilFaceState {
                    compare: GpuCompareFunction::Always,
                    fail_operation: GpuStencilOperation::Keep,
                    depth_fail_operation: GpuStencilOperation::Keep,
                    pass_operation: GpuStencilOperation::Keep,
                },
                back: GpuStencilFaceState {
                    compare: GpuCompareFunction::Always,
                    fail_operation: GpuStencilOperation::Keep,
                    depth_fail_operation: GpuStencilOperation::Keep,
                    pass_operation: GpuStencilOperation::Keep,
                },
                read_mask: u8::MAX,
                front_write_mask: u8::MAX,
                back_write_mask: u8::MAX,
                reference: 0,
            };
        }
        Self {
            reference: 0,
            ..self
        }
    }
}

/// Inputs for one native composite draw over an existing normalized RGBA8 destination.
#[derive(Clone, Copy)]
pub struct GpuComposition<'a> {
    /// Tight top-row-first premultiplied RGBA8 destination pixels.
    pub destination: &'a [u8],
    /// WebGL blend equation applied to straight-alpha fragment output.
    pub blend: GpuBlendMode,
    /// Optional top-left-origin `[x, y, width, height]` hardware scissor rectangle.
    pub scissor: Option<[u32; 4]>,
    /// RGBA color write bits, low bit red through bit three alpha.
    pub color_mask: u8,
}

/// One stateless per-draw composite with caller-supplied depth and stencil state.
///
/// The caller retains the authoritative CPU/WebGL state between calls. This value seeds the
/// resident GPU attachments from that state and lets the returned [`GpuFrame`] carry the
/// updated depth and stencil values back across the boundary.
#[derive(Clone, Copy)]
pub struct GpuCompositorState<'a> {
    /// Color destination, blend, scissor and color mask for this draw.
    pub composition: GpuComposition<'a>,
    /// Optional top-row-first depth seed matching the composition dimensions.
    pub depth: Option<&'a [f32]>,
    /// Optional top-row-first eight-bit stencil seed matching the composition dimensions.
    pub stencil: Option<&'a [u8]>,
    /// Persistent depth comparison and write state for this draw.
    pub depth_state: GpuDepthState,
    /// Persistent stencil comparison, reference and update state for this draw.
    pub stencil_state: GpuStencilState,
}

impl GpuFrame {
    /// Frame width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Frame height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Tight row-major RGBA `f32` pixels. Uncovered pixels are all-`NaN`; covered
    /// fragments that legitimately output NaN are an unresolved edge case of this prototype.
    pub fn pixels(&self) -> &[f32] {
        &self.pixels
    }

    /// Tight row-major depth values matching [`Self::pixels`].
    pub fn depths(&self) -> &[f32] {
        &self.depths
    }

    /// Tight row-major stencil values matching [`Self::pixels`].
    ///
    /// Empty when the selected adapter does not support a combined depth-stencil target.
    pub fn stencil(&self) -> &[u8] {
        &self.stencil
    }

    /// Mutable RGBA storage used by the Web rasterizer's coverage coordinator.
    #[doc(hidden)]
    pub fn pixels_mut(&mut self) -> &mut [f32] {
        &mut self.pixels
    }

    /// Mutable depth storage used by the Web rasterizer's coverage coordinator.
    #[doc(hidden)]
    pub fn depths_mut(&mut self) -> &mut [f32] {
        &mut self.depths
    }

    /// Mutable stencil storage used by the Web rasterizer's coverage coordinator.
    #[doc(hidden)]
    pub fn stencil_mut(&mut self) -> &mut [u8] {
        &mut self.stencil
    }
}

struct GpuRuntime {
    device: Device,
    queue: wgpu::Queue,
    info: GpuAdapterInfo,
    depth_format: TextureFormat,
}

static RUNTIME: OnceLock<Option<GpuRuntime>> = OnceLock::new();

impl GpuRuntime {
    fn get() -> Option<&'static Self> {
        RUNTIME
            .get_or_init(|| {
                let instance = Instance::new(wgpu::InstanceDescriptor {
                    backends: Backends::DX12 | Backends::VULKAN | Backends::METAL | Backends::GL,
                    ..wgpu::InstanceDescriptor::new_without_display_handle()
                });
                let adapter =
                    pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
                        power_preference: PowerPreference::HighPerformance,
                        force_fallback_adapter: false,
                        compatible_surface: None,
                        apply_limit_buckets: false,
                    }))
                    .ok()?;
                let info = adapter.get_info();
                if std::env::var_os("RW_GPU_TRACE").is_some() {
                    eprintln!(
                        "gpu adapter name={:?} backend={:?} device_type={:?} depth32float_stencil8={}",
                        info.name,
                        info.backend,
                        info.device_type,
                        adapter
                            .features()
                            .contains(wgpu::Features::DEPTH32FLOAT_STENCIL8)
                    );
                }
                let supports_stencil = adapter
                    .features()
                    .contains(wgpu::Features::DEPTH32FLOAT_STENCIL8);
                let (device, queue) =
                    pollster::block_on(adapter.request_device(&DeviceDescriptor {
                        label: Some("RenderWeave GPU fragment runtime"),
                        required_features: if supports_stencil {
                            wgpu::Features::DEPTH32FLOAT_STENCIL8
                        } else {
                            wgpu::Features::empty()
                        },
                        required_limits: adapter.limits(),
                        ..Default::default()
                    }))
                    .ok()?;
                Some(Self {
                    device,
                    queue,
                    info: GpuAdapterInfo {
                        name: info.name,
                        backend: format!("{:?}", info.backend),
                        device_type: format!("{:?}", info.device_type),
                    },
                    depth_format: if supports_stencil {
                        TextureFormat::Depth32FloatStencil8
                    } else {
                        TextureFormat::Depth32Float
                    },
                })
            })
            .as_ref()
    }
}

/// Returns the selected GPU adapter when the optional backend can initialize.
pub fn gpu_adapter() -> Option<GpuAdapterInfo> {
    GpuRuntime::get().map(|runtime| runtime.info.clone())
}

/// Whether the selected native adapter can retain eight-bit stencil state.
pub fn gpu_stencil_supported() -> bool {
    GpuRuntime::get()
        .is_some_and(|runtime| runtime.depth_format == TextureFormat::Depth32FloatStencil8)
}

const PIPELINE_CACHE_CAPACITY: usize = 64;

#[derive(Default)]
struct PipelineCache {
    entries: HashMap<[u8; 32], Arc<GpuPipeline>>,
    order: VecDeque<[u8; 32]>,
    hits: u64,
    misses: u64,
    evictions: u64,
}

static PIPELINE_CACHE: OnceLock<Mutex<PipelineCache>> = OnceLock::new();

/// Process-local compiled GPU pipeline cache counters used by integration tests.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GpuPipelineCacheStats {
    /// Number of compiled pipelines currently retained.
    pub entries: usize,
    /// Program lookups served by an existing shared pipeline.
    pub hits: u64,
    /// Program lookups that required creating a pipeline.
    pub misses: u64,
    /// Oldest entries removed after the bounded cache reached capacity.
    pub evictions: u64,
}

/// Returns process-local compiled pipeline cache counters without exposing resources.
#[doc(hidden)]
pub fn gpu_pipeline_cache_stats() -> GpuPipelineCacheStats {
    let cache = PIPELINE_CACHE
        .get_or_init(|| Mutex::new(PipelineCache::default()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    GpuPipelineCacheStats {
        entries: cache.entries.len(),
        hits: cache.hits,
        misses: cache.misses,
        evictions: cache.evictions,
    }
}

/// Returns the shared compiled-pipeline address for an initialized Program.
#[doc(hidden)]
pub fn gpu_pipeline_identity(program: &Program) -> Option<usize> {
    GpuPipeline::get(program).map(|pipeline| Arc::as_ptr(&pipeline).addr())
}

pub(crate) struct GpuPipeline {
    pipeline: RenderPipeline,
    depth_tested_pipeline: RenderPipeline,
    blend_pipelines: OnceLock<Mutex<HashMap<BlendPipelineKey, Option<Arc<RenderPipeline>>>>>,
    layout: BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    vertex_module: ShaderModule,
    fragment_module: ShaderModule,
    attributes: Vec<VertexAttribute>,
    entry_name: String,
    bindings: Vec<GpuBinding>,
    arguments: Vec<GpuArgument>,
    stride: u64,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct BlendPipelineKey {
    blend: GpuBlendMode,
    compare: GpuCompareFunction,
    depth_write: bool,
    color_mask: u8,
    stencil: GpuStencilState,
    stencil_face: StencilPipelineFace,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum StencilPipelineFace {
    Unified,
    FrontOnly,
    BackOnly,
}

enum SelectedGpuPipeline<'a> {
    Static(&'a RenderPipeline),
    Unified(Arc<RenderPipeline>),
    Split {
        front: Arc<RenderPipeline>,
        back: Arc<RenderPipeline>,
    },
}

struct GpuArgument {
    name: String,
    components: u32,
}

struct GpuUniformLeaf {
    name: String,
    kind: UniformType,
    offset: u32,
    size: u64,
}

enum GpuBinding {
    Uniform {
        binding: u32,
        leaves: Vec<GpuUniformLeaf>,
        size: u64,
    },
    Texture {
        binding: u32,
        unit: u32,
    },
    Sampler {
        binding: u32,
        unit: u32,
    },
}

impl GpuBinding {
    const fn binding(&self) -> u32 {
        match self {
            Self::Uniform { binding, .. }
            | Self::Texture { binding, .. }
            | Self::Sampler { binding, .. } => *binding,
        }
    }
}

fn pipeline_cache_key(module: &naga::Module) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"renderweave-gpu-pipeline-v1\0");
    hasher.update(format!("{module:?}").as_bytes());
    hasher.finalize().into()
}

impl GpuPipeline {
    fn get(program: &Program) -> Option<Arc<Self>> {
        program
            .gpu_pipeline
            .get_or_init(|| {
                let runtime = GpuRuntime::get()?;
                Self::get_or_create(runtime, program)
            })
            .clone()
    }

    fn get_or_create(runtime: &GpuRuntime, program: &Program) -> Option<Arc<Self>> {
        let mut module = program.fragment.module.clone();
        replace_non_host_shareable_uniforms(&mut module);
        normalize_uniform_layouts(&mut module)?;
        let key = pipeline_cache_key(&module);
        let cache = PIPELINE_CACHE.get_or_init(|| Mutex::new(PipelineCache::default()));
        {
            let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(pipeline) = cache.entries.get(&key).cloned() {
                cache.hits = cache.hits.wrapping_add(1);
                return Some(pipeline);
            }
            cache.misses = cache.misses.wrapping_add(1);
        }
        let pipeline = Arc::new(Self::create(runtime, program, module)?);
        let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(existing) = cache.entries.get(&key).cloned() {
            cache.hits = cache.hits.wrapping_add(1);
            return Some(existing);
        }
        if cache.entries.len() >= PIPELINE_CACHE_CAPACITY
            && let Some(oldest) = cache.order.pop_front()
        {
            cache.entries.remove(&oldest);
            cache.evictions = cache.evictions.wrapping_add(1);
        }
        cache.entries.insert(key, Arc::clone(&pipeline));
        cache.order.push_back(key);
        Some(pipeline)
    }

    fn create(runtime: &GpuRuntime, program: &Program, mut module: naga::Module) -> Option<Self> {
        let entry = module.entry_points.first_mut()?;
        if std::env::var_os("RW_GPU_TRACE").is_some() {
            for argument in &entry.function.arguments {
                let inner = &module.types[argument.ty].inner;
                eprintln!(
                    "gpu fragment argument name={:?} binding={:?} type={inner:?}",
                    argument.name, argument.binding
                );
            }
        }
        let mut next_location = 0_u32;
        for argument in &mut entry.function.arguments {
            if let Some(Binding::Location {
                location,
                interpolation,
                sampling,
                ..
            }) = &mut argument.binding
            {
                *location = next_location;
                next_location = next_location.checked_add(1)?;
                if sampling.is_none() && !matches!(interpolation, Some(Interpolation::Flat)) {
                    *sampling = Some(Sampling::Center);
                }
            }
        }
        let entry_name = entry.name.clone();
        let mut arguments = Vec::new();
        let mut attributes = vec![VertexAttribute {
            format: VertexFormat::Float32x4,
            offset: 0,
            shader_location: 0,
        }];
        let mut vertex_wgsl =
            String::from("struct RwVertexOutput {\n    @builtin(position) position: vec4<f32>,\n");
        let mut vertex_inputs = String::from("@location(0) rw_position: vec4<f32>");
        let mut vertex_assignments = String::from(
            "    output.position = vec4<f32>(rw_position.x, rw_position.y, (rw_position.z + rw_position.w) * 0.5, rw_position.w);\n",
        );
        for argument in &entry.function.arguments {
            let name = argument.name.clone()?;
            let Some(Binding::Location { location, .. }) = argument.binding else {
                // Fragment builtins such as gl_FrontFacing and gl_FragCoord are supplied by
                // the hardware fragment stage and are not vertex-transfer varyings.
                continue;
            };
            let transfer_index = u32::try_from(arguments.len()).ok()?;
            let components = float_components(&module.types[argument.ty].inner)?;
            let ty = wgsl_float_type(components);
            let _ = writeln!(
                vertex_wgsl,
                "    @location({location}) rw_v{transfer_index}: {ty},"
            );
            let input_location = transfer_index.checked_add(1)?;
            let _ = write!(
                vertex_inputs,
                ",\n    @location({input_location}) rw_in{transfer_index}: {ty}"
            );
            let _ = writeln!(
                vertex_assignments,
                "    output.rw_v{transfer_index} = rw_in{transfer_index};"
            );
            let offset = 16_u64.checked_mul(u64::from(input_location))?;
            attributes.push(VertexAttribute {
                format: vertex_format(components)?,
                offset,
                shader_location: input_location,
            });
            arguments.push(GpuArgument { name, components });
        }
        vertex_wgsl.push_str("}\n\n@vertex\nfn rw_main(");
        vertex_wgsl.push_str(&vertex_inputs);
        vertex_wgsl.push_str(") -> RwVertexOutput {\n    var output: RwVertexOutput;\n");
        vertex_wgsl.push_str(&vertex_assignments);
        vertex_wgsl.push_str("    return output;\n}\n");
        if std::env::var_os("RW_GPU_TRACE").is_some() {
            eprintln!("{vertex_wgsl}");
        }

        let mut bindings = Vec::new();
        let mut layout_entries = Vec::new();
        for (_, global) in module.global_variables.iter() {
            if std::env::var_os("RW_GPU_TRACE").is_some() {
                let inner = &module.types[global.ty].inner;
                eprintln!(
                    "gpu fragment global name={:?} binding={:?} space={:?} type={inner:?}",
                    global.name, global.binding, global.space
                );
            }
            let Some(resource) = global.binding else {
                continue;
            };
            if resource.group != 0 {
                return None;
            }
            let name = global.name.clone()?;
            match global.space {
                AddressSpace::Uniform => {
                    let bytes = uniform_bytes(&module, global.ty)?;
                    let size = u64::from(align_up(bytes, 16));
                    let mut leaves = Vec::new();
                    collect_gpu_uniform_leaves(&module, global.ty, &name, 0, &mut leaves)?;
                    if leaves.is_empty() {
                        return None;
                    }
                    bindings.push(GpuBinding::Uniform {
                        binding: resource.binding,
                        leaves,
                        size,
                    });
                    layout_entries.push(BindGroupLayoutEntry {
                        binding: resource.binding,
                        visibility: ShaderStages::FRAGMENT,
                        ty: BindingType::Buffer {
                            ty: BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(size),
                        },
                        count: None,
                    });
                }
                AddressSpace::Handle => match &module.types[global.ty].inner {
                    TypeInner::Image { .. } => {
                        let unit = program_unit(program, &name)?;
                        bindings.push(GpuBinding::Texture {
                            binding: resource.binding,
                            unit,
                        });
                        layout_entries.push(BindGroupLayoutEntry {
                            binding: resource.binding,
                            visibility: ShaderStages::FRAGMENT,
                            ty: BindingType::Texture {
                                sample_type: TextureSampleType::Float { filterable: true },
                                view_dimension: TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        });
                    }
                    TypeInner::Sampler { .. } => {
                        let sampler_name = name.strip_suffix("__rw_sampler")?;
                        let unit = program_unit(program, sampler_name)?;
                        bindings.push(GpuBinding::Sampler {
                            binding: resource.binding,
                            unit,
                        });
                        layout_entries.push(BindGroupLayoutEntry {
                            binding: resource.binding,
                            visibility: ShaderStages::FRAGMENT,
                            ty: BindingType::Sampler(SamplerBindingType::Filtering),
                            count: None,
                        });
                    }
                    _ => return None,
                },
                _ => return None,
            }
        }
        bindings.sort_by_key(GpuBinding::binding);
        let layout = runtime
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("RenderWeave fragment bindings"),
                entries: &layout_entries,
            });
        let pipeline_layout = runtime
            .device
            .create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some("RenderWeave fragment pipeline layout"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
        let vertex_module = runtime.device.create_shader_module(ShaderModuleDescriptor {
            label: Some("RenderWeave GPU vertex transfer"),
            source: ShaderSource::Wgsl(Cow::Owned(vertex_wgsl)),
        });
        let error_scope = runtime
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let fragment_module = runtime.device.create_shader_module(ShaderModuleDescriptor {
            label: Some("RenderWeave Naga fragment module"),
            source: ShaderSource::Naga(Cow::Owned(module)),
        });
        if std::env::var_os("RW_GPU_TRACE").is_some() {
            let info = pollster::block_on(fragment_module.get_compilation_info());
            for message in info.messages {
                eprintln!("gpu fragment shader: {message:?}");
            }
        }
        let targets = [Some(ColorTargetState {
            format: TARGET_FORMAT,
            blend: None,
            write_mask: ColorWrites::ALL,
        })];
        let pipeline = runtime
            .device
            .create_render_pipeline(&RenderPipelineDescriptor {
                label: Some("RenderWeave hardware fragment pipeline"),
                layout: Some(&pipeline_layout),
                vertex: VertexState {
                    module: &vertex_module,
                    entry_point: Some("rw_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(VertexBufferLayout {
                        array_stride: 16 * u64::try_from(arguments.len() + 1).ok()?,
                        step_mode: VertexStepMode::Vertex,
                        attributes: &attributes,
                    })],
                },
                primitive: PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: runtime.depth_format,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: MultisampleState::default(),
                fragment: Some(FragmentState {
                    module: &fragment_module,
                    entry_point: Some(entry_name.as_str()),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            });
        let depth_tested_pipeline =
            runtime
                .device
                .create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some("RenderWeave depth-tested fragment pipeline"),
                    layout: Some(&pipeline_layout),
                    vertex: VertexState {
                        module: &vertex_module,
                        entry_point: Some("rw_main"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[Some(VertexBufferLayout {
                            array_stride: 16 * u64::try_from(arguments.len() + 1).ok()?,
                            step_mode: VertexStepMode::Vertex,
                            attributes: &attributes,
                        })],
                    },
                    primitive: PrimitiveState::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: runtime.depth_format,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: MultisampleState::default(),
                    fragment: Some(FragmentState {
                        module: &fragment_module,
                        entry_point: Some(entry_name.as_str()),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &targets,
                    }),
                    multiview_mask: None,
                    cache: None,
                });
        let validation_error = pollster::block_on(error_scope.pop());
        if let Some(error) = validation_error {
            if std::env::var_os("RW_GPU_TRACE").is_some() {
                eprintln!("gpu pipeline validation failed: {error}");
            }
            return None;
        }
        let stride = 16 * u64::try_from(arguments.len() + 1).ok()?;
        Some(Self {
            pipeline,
            depth_tested_pipeline,
            blend_pipelines: OnceLock::new(),
            layout,
            pipeline_layout,
            vertex_module,
            fragment_module,
            attributes,
            entry_name,
            bindings,
            arguments,
            stride,
        })
    }

    fn composite_pipeline(
        &self,
        runtime: &GpuRuntime,
        blend: GpuBlendMode,
        depth: GpuDepthState,
        stencil: GpuStencilState,
        color_mask: u8,
        stencil_face: StencilPipelineFace,
    ) -> Option<Arc<RenderPipeline>> {
        if stencil.enabled
            && (runtime.depth_format != TextureFormat::Depth32FloatStencil8
                || (stencil_face == StencilPipelineFace::Unified
                    && stencil.front_write_mask != stencil.back_write_mask))
        {
            return None;
        }
        let key = BlendPipelineKey {
            blend: blend.pipeline_identity(),
            compare: depth.compare,
            depth_write: depth.write,
            color_mask,
            stencil: stencil.pipeline_identity(),
            stencil_face,
        };
        let pipelines = self
            .blend_pipelines
            .get_or_init(|| Mutex::new(HashMap::new()));
        let mut pipelines = pipelines.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(pipeline) = pipelines.get(&key) {
            return pipeline.clone();
        }
        let label = match (depth.write, depth.compare, stencil.enabled) {
            (_, _, true) => "RenderWeave blended stencil pipeline",
            (true, _, false) => "RenderWeave blended depth write pipeline",
            (false, GpuCompareFunction::Always, false) => "RenderWeave blended fragment pipeline",
            (false, _, false) => "RenderWeave blended depth test pipeline",
        };
        let primitive = PrimitiveState {
            front_face: stencil.front_face.wgpu(),
            cull_mode: match stencil_face {
                StencilPipelineFace::Unified => None,
                StencilPipelineFace::FrontOnly => Some(Face::Back),
                StencilPipelineFace::BackOnly => Some(Face::Front),
            },
            ..PrimitiveState::default()
        };
        let stencil_write_mask = match stencil_face {
            StencilPipelineFace::BackOnly => stencil.back_write_mask,
            StencilPipelineFace::FrontOnly | StencilPipelineFace::Unified => {
                stencil.front_write_mask
            }
        };
        let error_scope = runtime
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = Arc::new(
            runtime
                .device
                .create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&self.pipeline_layout),
                    vertex: VertexState {
                        module: &self.vertex_module,
                        entry_point: Some("rw_main"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[Some(VertexBufferLayout {
                            array_stride: self.stride,
                            step_mode: VertexStepMode::Vertex,
                            attributes: &self.attributes,
                        })],
                    },
                    primitive,
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: runtime.depth_format,
                        depth_write_enabled: Some(depth.write),
                        depth_compare: Some(depth.compare.wgpu()),
                        stencil: wgpu_stencil_state(stencil, stencil_write_mask),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: MultisampleState::default(),
                    fragment: Some(FragmentState {
                        module: &self.fragment_module,
                        entry_point: Some(self.entry_name.as_str()),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &[Some(ColorTargetState {
                            format: COMPOSITE_TARGET_FORMAT,
                            blend: Some(blend_state(blend)),
                            write_mask: ColorWrites::from_bits_truncate(u32::from(color_mask)),
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                }),
        );
        if let Some(error) = pollster::block_on(error_scope.pop()) {
            if std::env::var_os("RW_GPU_TRACE").is_some() {
                eprintln!("gpu blend pipeline validation failed: {error}");
            }
            pipelines.insert(key, None);
            return None;
        }
        // Blend and depth variants compile on first use, so opaque programs and depth-free
        // transparency retain their original startup cost.
        pipelines.insert(key, Some(Arc::clone(&pipeline)));
        Some(pipeline)
    }
}

fn wgpu_stencil_state(stencil: GpuStencilState, write_mask: u8) -> StencilState {
    if !stencil.enabled {
        return StencilState::default();
    }
    let zero_masks = stencil.read_mask == 0 && write_mask == 0;
    let face = |state: GpuStencilFaceState| StencilFaceState {
        compare: if zero_masks {
            match state.compare {
                GpuCompareFunction::Equal
                | GpuCompareFunction::LessEqual
                | GpuCompareFunction::GreaterEqual
                | GpuCompareFunction::Always => CompareFunction::Always,
                GpuCompareFunction::Never
                | GpuCompareFunction::Less
                | GpuCompareFunction::Greater
                | GpuCompareFunction::NotEqual => CompareFunction::Never,
            }
        } else {
            state.compare.wgpu()
        },
        fail_op: state.fail_operation.wgpu(),
        depth_fail_op: state.depth_fail_operation.wgpu(),
        pass_op: state.pass_operation.wgpu(),
    };
    StencilState {
        front: face(stencil.front),
        back: face(stencil.back),
        read_mask: if zero_masks {
            u32::from(u8::MAX)
        } else {
            u32::from(stencil.read_mask)
        },
        write_mask: u32::from(write_mask),
    }
}

const fn blend_state(mode: GpuBlendMode) -> BlendState {
    let (color_source, color_destination, alpha_source, alpha_destination) = mode.factors();
    let (color_operation, alpha_operation) = mode.operations();
    BlendState {
        color: BlendComponent {
            src_factor: color_source.wgpu(),
            dst_factor: color_destination.wgpu(),
            operation: color_operation.wgpu(),
        },
        alpha: BlendComponent {
            src_factor: alpha_source.wgpu(),
            dst_factor: alpha_destination.wgpu(),
            operation: alpha_operation.wgpu(),
        },
    }
}

fn wgpu_blend_color(mode: GpuBlendMode) -> wgpu::Color {
    let constant = mode.constant();
    let (color_source, color_destination, _, _) = mode.factors();
    let uses_constant_alpha = matches!(
        color_source,
        GpuBlendFactor::ConstantAlpha | GpuBlendFactor::OneMinusConstantAlpha
    ) || matches!(
        color_destination,
        GpuBlendFactor::ConstantAlpha | GpuBlendFactor::OneMinusConstantAlpha
    );
    let (red, green, blue) = if uses_constant_alpha {
        (constant[3], constant[3], constant[3])
    } else {
        (constant[0], constant[1], constant[2])
    };
    wgpu::Color {
        r: f64::from(red) / 255.0,
        g: f64::from(green) / 255.0,
        b: f64::from(blue) / 255.0,
        a: f64::from(constant[3]) / 255.0,
    }
}

struct GpuResources {
    bind_group: BindGroup,
    _buffers: Vec<Buffer>,
    _textures: Vec<Texture>,
    _samples: Vec<Sampler>,
}

struct PendingGpuFrame {
    readback: Buffer,
    width: u32,
    height: u32,
    color_format: TextureFormat,
    padded: u32,
    depth_offset: u32,
    depth_padded: u32,
    stencil_offset: u32,
    stencil_padded: u32,
}

#[derive(Clone, Copy)]
enum GpuCommandMode {
    Replace,
    DepthTested,
    Composite {
        blend: GpuBlendMode,
        scissor: Option<[u32; 4]>,
        color_mask: u8,
        depth: GpuDepthState,
        stencil: GpuStencilState,
    },
}

#[derive(Clone, Copy)]
struct GpuDraw<'a> {
    mode: GpuCommandMode,
    destination: Option<&'a [u8]>,
    depth: Option<&'a [f32]>,
    stencil: Option<&'a [u8]>,
}

#[derive(Clone, Copy)]
struct GpuSessionDraw<'a> {
    vertices: &'a [VertexOutput],
    textures: &'a HashMap<u32, Texture2D<'a>>,
    blend: GpuBlendMode,
    scissor: Option<[u32; 4]>,
    depth: GpuDepthState,
    stencil: GpuStencilState,
    color_mask: u8,
}

struct GpuBatchTarget {
    width: u32,
    height: u32,
    color_format: TextureFormat,
    depth_format: TextureFormat,
    color: Texture,
    color_view: wgpu::TextureView,
    depth: Texture,
    depth_view: wgpu::TextureView,
}

impl PendingGpuFrame {
    fn decode(&self) -> Option<GpuFrame> {
        let slice = self.readback.slice(..);
        let mapped = slice.get_mapped_range().ok()?;
        let mut pixels = Vec::with_capacity(
            usize::try_from(self.width.checked_mul(self.height)?.checked_mul(4)?).ok()?,
        );
        for row in 0..self.height as usize {
            let start = row.checked_mul(self.padded as usize)?;
            if self.color_format == COMPOSITE_TARGET_FORMAT {
                let end = start.checked_add(self.width as usize * 4)?;
                for value in mapped.get(start..end)?.as_chunks::<4>().0 {
                    pixels.extend(value.iter().map(|channel| f32::from(*channel) / 255.0));
                }
            } else {
                let end = start.checked_add(self.width as usize * 8)?;
                for components in mapped.get(start..end)?.as_chunks::<2>().0 {
                    pixels.push(
                        f16::from_bits(u16::from_ne_bytes([components[0], components[1]])).to_f32(),
                    );
                }
            }
        }
        let mut depths =
            Vec::with_capacity(usize::try_from(self.width.checked_mul(self.height)?).ok()?);
        for row in 0..self.height as usize {
            let start = self.depth_offset as usize + row.checked_mul(self.depth_padded as usize)?;
            let end = start.checked_add(self.width as usize * 4)?;
            for value in mapped.get(start..end)?.as_chunks::<4>().0 {
                depths.push(f32::from_ne_bytes([value[0], value[1], value[2], value[3]]));
            }
        }
        let mut stencil = if self.stencil_padded == 0 {
            Vec::new()
        } else {
            Vec::with_capacity(usize::try_from(self.width.checked_mul(self.height)?).ok()?)
        };
        if self.stencil_padded != 0 {
            for row in 0..self.height as usize {
                let start =
                    self.stencil_offset as usize + row.checked_mul(self.stencil_padded as usize)?;
                let end = start.checked_add(self.width as usize)?;
                stencil.extend_from_slice(mapped.get(start..end)?);
            }
        }
        drop(mapped);
        self.readback.unmap();
        Some(GpuFrame {
            width: self.width,
            height: self.height,
            pixels,
            depths,
            stencil,
        })
    }
}

/// A sequence of independent hardware fragment renders submitted and read back together.
///
/// Each draw clears, copies and returns an independent [`GpuFrame`]; same-size color and
/// depth attachments are reused sequentially in the command encoder. Batching coalesces
/// command submission and device synchronization. A failed [`Self::push`] does not append
/// a command, so callers can finish the earlier draws and retry that draw on the
/// single-draw or CPU path.
pub struct GpuBatch {
    runtime: &'static GpuRuntime,
    encoder: wgpu::CommandEncoder,
    pending: Vec<PendingGpuFrame>,
    targets: Vec<GpuBatchTarget>,
}

impl GpuBatch {
    /// Creates an empty batch when the optional hardware adapter is available.
    pub fn new() -> Option<Self> {
        let runtime = GpuRuntime::get()?;
        let encoder = runtime
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("RenderWeave GPU fragment batch encoder"),
            });
        Some(Self {
            runtime,
            encoder,
            pending: Vec::new(),
            targets: Vec::new(),
        })
    }

    /// Whether no draw has been accepted yet.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Records one draw into the batch. Returns `false` without changing accepted draws
    /// when the program interface or resources cannot be represented by the GPU backend.
    pub fn push(
        &mut self,
        program: &Program,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        width: u32,
        height: u32,
    ) -> bool {
        self.push_with_draw(
            program,
            vertices,
            textures,
            width,
            height,
            GpuDraw {
                mode: GpuCommandMode::Replace,
                destination: None,
                depth: None,
                stencil: None,
            },
        )
    }

    fn push_with_draw(
        &mut self,
        program: &Program,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        width: u32,
        height: u32,
        draw: GpuDraw<'_>,
    ) -> bool {
        if width == 0 || height == 0 || vertices.is_empty() || !vertices.len().is_multiple_of(3) {
            return false;
        }
        let runtime = self.runtime;
        let color_format = match draw.mode {
            GpuCommandMode::Composite { .. } => COMPOSITE_TARGET_FORMAT,
            GpuCommandMode::Replace | GpuCommandMode::DepthTested => TARGET_FORMAT,
        };
        let target_index = if let Some(index) = self.targets.iter().position(|target| {
            target.width == width && target.height == height && target.color_format == color_format
        }) {
            index
        } else {
            self.targets
                .push(Self::create_target(runtime, width, height, color_format));
            self.targets.len() - 1
        };
        let target = &self.targets[target_index];
        let Some(pending) = program.encode_gpu_command(
            runtime,
            &mut self.encoder,
            target,
            vertices,
            textures,
            draw,
        ) else {
            return false;
        };
        self.pending.push(pending);
        true
    }

    fn create_target(
        runtime: &GpuRuntime,
        width: u32,
        height: u32,
        color_format: TextureFormat,
    ) -> GpuBatchTarget {
        let extent = Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let color = runtime.device.create_texture(&TextureDescriptor {
            label: Some("RenderWeave GPU batch color target"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: color_format,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::COPY_SRC
                | TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let color_view = color.create_view(&TextureViewDescriptor::default());
        let depth = runtime.device.create_texture(&TextureDescriptor {
            label: Some("RenderWeave GPU batch depth target"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: runtime.depth_format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let depth_view = depth.create_view(&TextureViewDescriptor::default());
        GpuBatchTarget {
            width,
            height,
            color_format,
            depth_format: runtime.depth_format,
            color,
            color_view,
            depth,
            depth_view,
        }
    }

    /// Submits every accepted draw, waits once for completion, and decodes frames in push
    /// order. Returns an empty vector for an empty batch.
    pub fn finish(mut self) -> Option<Vec<GpuFrame>> {
        self.finish_reused()
    }

    /// Finishes the current submission while retaining allocated render targets for the
    /// next submission into this batch. Pending readback buffers still belong to the
    /// completed submission and are released after decoding.
    pub fn finish_reused(&mut self) -> Option<Vec<GpuFrame>> {
        if self.pending.is_empty() {
            return Some(Vec::new());
        }
        let runtime = self.runtime;
        let encoder = std::mem::replace(
            &mut self.encoder,
            runtime
                .device
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("RenderWeave GPU fragment batch encoder"),
                }),
        );
        let pending = std::mem::take(&mut self.pending);
        runtime.queue.submit(Some(encoder.finish()));
        let mut receivers = Vec::with_capacity(pending.len());
        for frame in &pending {
            let (sender, receiver) = mpsc::channel::<Result<(), BufferAsyncError>>();
            frame
                .readback
                .slice(..)
                .map_async(MapMode::Read, move |result| {
                    let _ = sender.send(result);
                });
            receivers.push(receiver);
        }
        runtime.device.poll(PollType::wait_indefinitely()).ok()?;
        let mut frames = Vec::with_capacity(pending.len());
        for (frame, receiver) in pending.iter().zip(receivers) {
            receiver.recv().ok()?.ok()?;
            frames.push(frame.decode()?);
        }
        Some(frames)
    }
}

/// Reusable RGBA8 compositing surface for sequential native WebGL blend draws.
///
/// Unlike [`Program::render_gpu_composited`], repeated renders through this type retain
/// the color/depth target allocation created by the underlying [`GpuBatch`]. Every call
/// still seeds the existing premultiplied destination, submits synchronously and returns
/// a complete decoded frame; resource reuse does not defer CPU boundary coordination.
pub struct GpuCompositor {
    batch: GpuBatch,
    width: u32,
    height: u32,
}

const DEPTH_SEED_WGSL: &str = r"
struct RwDepthSeed {
    @location(0) rect: vec4<f32>,
    @location(1) depth: f32,
}

@vertex
fn rw_depth_seed(input: RwDepthSeed, @builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[index];
    let x = select(input.rect.x, input.rect.z, corner.x > 0.5);
    let y = select(input.rect.y, input.rect.w, corner.y > 0.5);
    return vec4<f32>(x, y, input.depth, 1.0);
}
";

static DEPTH_SEED_PIPELINE: OnceLock<Option<RenderPipeline>> = OnceLock::new();

fn depth_seed_pipeline(runtime: &GpuRuntime) -> Option<&'static RenderPipeline> {
    DEPTH_SEED_PIPELINE
        .get_or_init(|| {
            let error_scope = runtime
                .device
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let module = runtime.device.create_shader_module(ShaderModuleDescriptor {
                label: Some("RenderWeave depth seed shader"),
                source: ShaderSource::Wgsl(Cow::Borrowed(DEPTH_SEED_WGSL)),
            });
            let layout = runtime
                .device
                .create_pipeline_layout(&PipelineLayoutDescriptor {
                    label: Some("RenderWeave depth seed pipeline layout"),
                    bind_group_layouts: &[],
                    immediate_size: 0,
                });
            let pipeline = runtime
                .device
                .create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some("RenderWeave depth seed pipeline"),
                    layout: Some(&layout),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some("rw_depth_seed"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[Some(VertexBufferLayout {
                            array_stride: 20,
                            step_mode: VertexStepMode::Instance,
                            attributes: &[
                                VertexAttribute {
                                    format: VertexFormat::Float32x4,
                                    offset: 0,
                                    shader_location: 0,
                                },
                                VertexAttribute {
                                    format: VertexFormat::Float32,
                                    offset: 16,
                                    shader_location: 1,
                                },
                            ],
                        })],
                    },
                    primitive: PrimitiveState::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: runtime.depth_format,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(CompareFunction::Always),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: MultisampleState::default(),
                    fragment: None,
                    multiview_mask: None,
                    cache: None,
                });
            if let Some(error) = pollster::block_on(error_scope.pop()) {
                if std::env::var_os("RW_GPU_TRACE").is_some() {
                    eprintln!("gpu depth seed pipeline validation failed: {error}");
                }
                return None;
            }
            Some(pipeline)
        })
        .as_ref()
}

fn seed_depth_target(
    runtime: &GpuRuntime,
    encoder: &mut wgpu::CommandEncoder,
    target: &GpuBatchTarget,
    width: u32,
    height: u32,
    depths: &[f32],
) -> Option<()> {
    let pipeline = depth_seed_pipeline(runtime)?;
    let pixels = usize::try_from(width.checked_mul(height)?).ok()?;
    if depths.len() != pixels {
        return None;
    }
    let mut upload = Vec::with_capacity(pixels.checked_mul(20)?);
    for y in 0..height {
        for x in 0..width {
            let left = x as f32 * 2.0 / width as f32 - 1.0;
            let right = (x + 1) as f32 * 2.0 / width as f32 - 1.0;
            let bottom = 1.0 - (y + 1) as f32 * 2.0 / height as f32;
            let top = 1.0 - y as f32 * 2.0 / height as f32;
            for value in [
                left,
                bottom,
                right,
                top,
                depths[y as usize * width as usize + x as usize],
            ] {
                upload.extend_from_slice(&value.to_ne_bytes());
            }
        }
    }
    let buffer = runtime.device.create_buffer(&BufferDescriptor {
        label: Some("RenderWeave depth seed instances"),
        size: u64::try_from(upload.len()).ok()?,
        usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    runtime.queue.write_buffer(&buffer, 0, &upload);
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("RenderWeave depth seed pass"),
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &target.depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: (target.depth_format == TextureFormat::Depth32FloatStencil8).then_some(
                wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0),
                    store: wgpu::StoreOp::Store,
                },
            ),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_vertex_buffer(0, buffer.slice(..));
    pass.draw(0..6, 0..u32::try_from(pixels).ok()?);
    Some(())
}

fn clear_depth_target(encoder: &mut wgpu::CommandEncoder, target: &GpuBatchTarget) {
    let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("RenderWeave depth clear pass"),
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &target.depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: (target.depth_format == TextureFormat::Depth32FloatStencil8).then_some(
                wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0),
                    store: wgpu::StoreOp::Store,
                },
            ),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
}

static STENCIL_SEED_PIPELINE: OnceLock<Option<RenderPipeline>> = OnceLock::new();

fn stencil_seed_pipeline(runtime: &GpuRuntime) -> Option<&'static RenderPipeline> {
    STENCIL_SEED_PIPELINE
        .get_or_init(|| {
            if runtime.depth_format != TextureFormat::Depth32FloatStencil8 {
                return None;
            }
            let error_scope = runtime
                .device
                .push_error_scope(wgpu::ErrorFilter::Validation);
            let module = runtime.device.create_shader_module(ShaderModuleDescriptor {
                label: Some("RenderWeave stencil seed shader"),
                source: ShaderSource::Wgsl(Cow::Borrowed(DEPTH_SEED_WGSL)),
            });
            let layout = runtime
                .device
                .create_pipeline_layout(&PipelineLayoutDescriptor {
                    label: Some("RenderWeave stencil seed pipeline layout"),
                    bind_group_layouts: &[],
                    immediate_size: 0,
                });
            let replace = StencilFaceState {
                compare: CompareFunction::Always,
                fail_op: StencilOperation::Keep,
                depth_fail_op: StencilOperation::Keep,
                pass_op: StencilOperation::Replace,
            };
            let pipeline = runtime
                .device
                .create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some("RenderWeave stencil seed pipeline"),
                    layout: Some(&layout),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some("rw_depth_seed"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[Some(VertexBufferLayout {
                            array_stride: 20,
                            step_mode: VertexStepMode::Instance,
                            attributes: &[
                                VertexAttribute {
                                    format: VertexFormat::Float32x4,
                                    offset: 0,
                                    shader_location: 0,
                                },
                                VertexAttribute {
                                    format: VertexFormat::Float32,
                                    offset: 16,
                                    shader_location: 1,
                                },
                            ],
                        })],
                    },
                    primitive: PrimitiveState::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: runtime.depth_format,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(CompareFunction::Always),
                        stencil: StencilState {
                            front: replace,
                            back: replace,
                            read_mask: u32::from(u8::MAX),
                            write_mask: u32::from(u8::MAX),
                        },
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: MultisampleState::default(),
                    fragment: None,
                    multiview_mask: None,
                    cache: None,
                });
            if let Some(error) = pollster::block_on(error_scope.pop()) {
                if std::env::var_os("RW_GPU_TRACE").is_some() {
                    eprintln!("gpu stencil seed pipeline validation failed: {error}");
                }
                return None;
            }
            Some(pipeline)
        })
        .as_ref()
}

fn seed_stencil_target(
    runtime: &GpuRuntime,
    encoder: &mut wgpu::CommandEncoder,
    target: &GpuBatchTarget,
    width: u32,
    height: u32,
    values: &[u8],
) -> Option<()> {
    let pixels = usize::try_from(width.checked_mul(height)?).ok()?;
    if values.len() != pixels {
        return None;
    }
    if target.depth_format != TextureFormat::Depth32FloatStencil8 {
        return values.iter().all(|value| *value == 0).then_some(());
    }
    let pipeline = stencil_seed_pipeline(runtime)?;
    let mut grouped = values
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, value)| *value != 0)
        .collect::<Vec<_>>();
    grouped.sort_unstable_by_key(|(_, value)| *value);
    let mut upload = Vec::with_capacity(grouped.len().checked_mul(20)?);
    for &(index, _) in &grouped {
        let x = u32::try_from(index).ok()? % width;
        let y = u32::try_from(index).ok()? / width;
        let left = x as f32 * 2.0 / width as f32 - 1.0;
        let right = (x + 1) as f32 * 2.0 / width as f32 - 1.0;
        let bottom = 1.0 - (y + 1) as f32 * 2.0 / height as f32;
        let top = 1.0 - y as f32 * 2.0 / height as f32;
        for value in [left, bottom, right, top, 0.5] {
            upload.extend_from_slice(&value.to_ne_bytes());
        }
    }
    let buffer = (!upload.is_empty()).then(|| {
        let buffer = runtime.device.create_buffer(&BufferDescriptor {
            label: Some("RenderWeave stencil seed instances"),
            size: u64::try_from(upload.len()).expect("validated stencil upload size"),
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        runtime.queue.write_buffer(&buffer, 0, &upload);
        buffer
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("RenderWeave stencil seed pass"),
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &target.depth_view,
            depth_ops: None,
            stencil_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(0),
                store: wgpu::StoreOp::Store,
            }),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    if let Some(buffer) = buffer {
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, buffer.slice(..));
        let mut start = 0_u32;
        while start < grouped.len() as u32 {
            let value = grouped[start as usize].1;
            let mut end = start + 1;
            while end < grouped.len() as u32 && grouped[end as usize].1 == value {
                end += 1;
            }
            pass.set_stencil_reference(u32::from(value));
            pass.draw(0..6, start..end);
            start = end;
        }
    }
    Some(())
}

impl GpuCompositor {
    /// Creates reusable target capacity for the specified nonzero dimensions.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        Some(Self {
            batch: GpuBatch::new()?,
            width,
            height,
        })
    }

    /// Renders one composite draw using this compositor's retained target allocation.
    pub fn render(
        &mut self,
        program: &Program,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        composition: GpuComposition<'_>,
    ) -> Option<GpuFrame> {
        self.render_with_state(
            program,
            vertices,
            textures,
            GpuCompositorState {
                composition,
                depth: None,
                stencil: None,
                depth_state: GpuDepthState::default(),
                stencil_state: GpuStencilState::default(),
            },
        )
    }

    /// Renders one stateless per-draw composite with caller-retained depth and stencil.
    ///
    /// The target allocation is reused, while the caller remains authoritative for the
    /// depth and stencil values seeded into each synchronous draw. Updated values are
    /// returned in the complete frame for writeback to browser state.
    pub fn render_with_state(
        &mut self,
        program: &Program,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        state: GpuCompositorState<'_>,
    ) -> Option<GpuFrame> {
        let GpuCompositorState {
            composition,
            depth,
            stencil,
            depth_state,
            stencil_state,
        } = state;
        let pixels = usize::try_from(self.width.checked_mul(self.height)?).ok()?;
        if composition.destination.len() != pixels.checked_mul(4)? {
            return None;
        }
        if depth.is_some_and(|values| {
            values.len() != pixels || !values.iter().all(|value| value.is_finite())
        }) || stencil.is_some_and(|values| values.len() != pixels)
        {
            return None;
        }
        if !self.batch.push_with_draw(
            program,
            vertices,
            textures,
            self.width,
            self.height,
            GpuDraw {
                mode: GpuCommandMode::Composite {
                    blend: composition.blend,
                    scissor: composition.scissor,
                    color_mask: composition.color_mask & 0x0F,
                    depth: depth_state,
                    stencil: stencil_state,
                },
                destination: Some(composition.destination),
                depth,
                stencil,
            },
        ) {
            return None;
        }
        self.batch.finish_reused()?.into_iter().next()
    }

    /// Target width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Target height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }
}

/// Defers readback across an ordered sequence of native blend draws.
///
/// The session uploads the initial premultiplied RGBA8 destination once, encodes each
/// accepted draw immediately using the Program's current uniforms and textures, and
/// performs one submission/readback in [`Self::finish`]. It does not own CPU boundary
/// reconciliation; callers must preserve their conformance strategy before exposing the
/// returned frame.
pub struct GpuCompositeSession {
    runtime: &'static GpuRuntime,
    target: GpuBatchTarget,
    encoder: wgpu::CommandEncoder,
    draws: usize,
    read_stencil: bool,
}

impl GpuCompositeSession {
    /// Creates a session seeded with top-row-first premultiplied RGBA8 pixels.
    pub fn new(width: u32, height: u32, destination: &[u8]) -> Option<Self> {
        Self::new_with_depth(width, height, destination, None)
    }

    /// Creates a session with optional top-row-first initial depth values.
    ///
    /// Passing a depth slice enables persistent [`GpuDepthState`] comparisons across all
    /// draws in the session. Omitting it seeds depth to `1.0`, matching a cleared WebGL
    /// depth buffer.
    pub fn new_with_depth(
        width: u32,
        height: u32,
        destination: &[u8],
        depth: Option<&[f32]>,
    ) -> Option<Self> {
        Self::new_with_depth_stencil(width, height, destination, depth, None)
    }

    /// Creates a session with optional top-row-first depth and stencil seed values.
    ///
    /// Stencil seeding is available only when the adapter exposes
    /// `Depth32FloatStencil8`. The returned frame then includes all eight-bit stencil values.
    /// Omitting stencil clears the retained stencil aspect to zero on combined targets.
    pub fn new_with_depth_stencil(
        width: u32,
        height: u32,
        destination: &[u8],
        depth: Option<&[f32]>,
        stencil: Option<&[u8]>,
    ) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let pixels = usize::try_from(width.checked_mul(height)?).ok()?;
        if destination.len() != pixels.checked_mul(4)? {
            return None;
        }
        if depth.is_some_and(|values| {
            values.len() != pixels || !values.iter().all(|value| value.is_finite())
        }) {
            return None;
        }
        let runtime = GpuRuntime::get()?;
        if stencil.is_some() && runtime.depth_format != TextureFormat::Depth32FloatStencil8 {
            return None;
        }
        if stencil.is_some_and(|values| values.len() != pixels) {
            return None;
        }
        let target = GpuBatch::create_target(runtime, width, height, COMPOSITE_TARGET_FORMAT);
        let row_bytes = width.checked_mul(4)?;
        let padded = align_up(row_bytes, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let mut upload = vec![0_u8; usize::try_from(padded.checked_mul(height)?).ok()?];
        for row in 0..height as usize {
            let source = row * width as usize * 4;
            let target_offset = row * padded as usize;
            upload[target_offset..target_offset + row_bytes as usize]
                .copy_from_slice(&destination[source..source + row_bytes as usize]);
        }
        runtime.queue.write_texture(
            TexelCopyTextureInfo {
                texture: &target.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &upload,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let mut encoder = runtime
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("RenderWeave GPU composite session"),
            });
        if let Some(values) = depth.filter(|values| {
            values
                .iter()
                .any(|value| value.to_bits() != 1.0_f32.to_bits())
        }) {
            seed_depth_target(runtime, &mut encoder, &target, width, height, values)?;
        } else {
            clear_depth_target(&mut encoder, &target);
        }
        if let Some(values) = stencil {
            seed_stencil_target(runtime, &mut encoder, &target, width, height, values)?;
        }
        Some(Self {
            runtime,
            target,
            encoder,
            draws: 0,
            read_stencil: stencil.is_some(),
        })
    }

    /// Width in pixels of the resident target.
    pub const fn width(&self) -> u32 {
        self.target.width
    }

    /// Height in pixels of the resident target.
    pub const fn height(&self) -> u32 {
        self.target.height
    }

    /// Number of draws accepted into the current encoder.
    pub const fn draw_count(&self) -> usize {
        self.draws
    }

    /// Encodes one ordered native blend draw without submitting or reading back yet.
    pub fn push(
        &mut self,
        program: &Program,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        blend: GpuBlendMode,
        scissor: Option<[u32; 4]>,
    ) -> bool {
        self.push_with_depth(
            program,
            vertices,
            textures,
            blend,
            scissor,
            GpuDepthState::default(),
        )
    }

    /// Encodes one ordered native blend draw with persistent depth testing or writes.
    pub fn push_with_depth(
        &mut self,
        program: &Program,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        blend: GpuBlendMode,
        scissor: Option<[u32; 4]>,
        depth: GpuDepthState,
    ) -> bool {
        self.push_with_state(program, vertices, textures, blend, scissor, depth, 0x0F)
    }

    /// Encodes one ordered draw with explicit depth and RGBA color-write mask bits.
    #[allow(clippy::too_many_arguments)]
    pub fn push_with_state(
        &mut self,
        program: &Program,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        blend: GpuBlendMode,
        scissor: Option<[u32; 4]>,
        depth: GpuDepthState,
        color_mask: u8,
    ) -> bool {
        self.push_with_render_state(
            program,
            vertices,
            textures,
            blend,
            scissor,
            depth,
            GpuStencilState::default(),
            color_mask,
        )
    }

    /// Encodes one ordered draw with persistent depth, stencil and RGBA write masks.
    #[allow(clippy::too_many_arguments)]
    pub fn push_with_render_state(
        &mut self,
        program: &Program,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        blend: GpuBlendMode,
        scissor: Option<[u32; 4]>,
        depth: GpuDepthState,
        stencil: GpuStencilState,
        color_mask: u8,
    ) -> bool {
        if program
            .encode_composite_session_draw(
                self.runtime,
                &mut self.encoder,
                &self.target,
                GpuSessionDraw {
                    vertices,
                    textures,
                    blend,
                    scissor,
                    depth,
                    stencil,
                    color_mask: color_mask & 0x0F,
                },
            )
            .is_none()
        {
            return false;
        }
        self.draws = self.draws.saturating_add(1);
        true
    }

    /// Submits the ordered draws once and returns the complete decoded RGBA frame.
    pub fn finish(self) -> Option<GpuFrame> {
        let width = self.target.width;
        let height = self.target.height;
        let mut encoder = self.encoder;
        let unpadded = width.checked_mul(4)?;
        let padded = align_up(unpadded, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback_size = padded.checked_mul(height)?;
        let depth_unpadded = width.checked_mul(4)?;
        let depth_padded = align_up(depth_unpadded, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let depth_readback_size = depth_padded.checked_mul(height)?;
        let stencil_offset = readback_size.checked_add(depth_readback_size)?;
        let combined =
            self.read_stencil && self.target.depth_format == TextureFormat::Depth32FloatStencil8;
        let stencil_padded = if combined {
            align_up(width, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        } else {
            0
        };
        let stencil_readback_size = stencil_padded.checked_mul(height)?;
        let total_readback = stencil_offset.checked_add(stencil_readback_size)?;
        let readback = self.runtime.device.create_buffer(&BufferDescriptor {
            label: Some("RenderWeave GPU composite session readback"),
            size: u64::from(total_readback),
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: &self.target.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            TexelCopyBufferInfo {
                buffer: &readback,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        if combined {
            encoder.copy_texture_to_buffer(
                TexelCopyTextureInfo {
                    texture: &self.target.depth,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::StencilOnly,
                },
                TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: TexelCopyBufferLayout {
                        offset: u64::from(stencil_offset),
                        bytes_per_row: Some(stencil_padded),
                        rows_per_image: Some(height),
                    },
                },
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: &self.target.depth,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::DepthOnly,
            },
            TexelCopyBufferInfo {
                buffer: &readback,
                layout: TexelCopyBufferLayout {
                    offset: u64::from(readback_size),
                    bytes_per_row: Some(depth_padded),
                    rows_per_image: Some(height),
                },
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.runtime.queue.submit(Some(encoder.finish()));
        let (sender, receiver) = mpsc::channel::<Result<(), BufferAsyncError>>();
        readback.slice(..).map_async(MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.runtime
            .device
            .poll(PollType::wait_indefinitely())
            .ok()?;
        receiver.recv().ok()?.ok()?;
        PendingGpuFrame {
            readback,
            width,
            height,
            color_format: COMPOSITE_TARGET_FORMAT,
            padded,
            depth_offset: readback_size,
            depth_padded,
            stencil_offset,
            stencil_padded,
        }
        .decode()
    }
}

impl Program {
    /// Renders clip-space triangles with the hardware fragment backend.
    ///
    /// Returns `None` when no adapter exists, the fragment module uses an unsupported
    /// resource/interface, or texture filtering cannot be represented equivalently. The
    /// caller is responsible for admitting only render states that its CPU compositor can
    /// reproduce, and must fall back to [`Self::fragment_executor`] on `None`.
    pub fn render_gpu(
        &self,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        width: u32,
        height: u32,
    ) -> Option<GpuFrame> {
        let mut batch = GpuBatch::new()?;
        if !batch.push(self, vertices, textures, width, height) {
            return None;
        }
        batch.finish()?.into_iter().next()
    }

    /// Renders multiple triangles with hardware depth selection before CPU composition.
    ///
    /// The regular hardware fragment path preserves submission order for independent
    /// single-triangle draws. This variant uses `LessEqual` depth so overlapping triangles
    /// within one mesh resolve to the nearest fragment before reconciliation.
    pub fn render_gpu_depth_tested(
        &self,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        width: u32,
        height: u32,
    ) -> Option<GpuFrame> {
        let mut batch = GpuBatch::new()?;
        if !batch.push_with_draw(
            self,
            vertices,
            textures,
            width,
            height,
            GpuDraw {
                mode: GpuCommandMode::DepthTested,
                destination: None,
                depth: None,
                stencil: None,
            },
        ) {
            return None;
        }
        batch.finish()?.into_iter().next()
    }

    /// Renders into a hardware copy of an existing tightly packed RGBA8 destination.
    ///
    /// Destination bytes are treated as premultiplied RGBA and loaded into a normalized
    /// RGBA8 hardware attachment, so every blended write uses browser-width color storage.
    /// The fragment output remains straight-alpha WebGL color; the selected native blend
    /// state converts it to the premultiplied destination form. Returned [`GpuFrame`]
    /// channels are normalized `f32` values decoded from those 8-bit attachment pixels.
    /// Uncovered pixels retain their destination value, so the result is a complete frame
    /// rather than a sparse fragment result. `scissor` is top-left-origin
    /// `[x, y, width, height]` in destination pixels.
    pub fn render_gpu_composited(
        &self,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        width: u32,
        height: u32,
        composition: GpuComposition<'_>,
    ) -> Option<GpuFrame> {
        let pixels = usize::try_from(width.checked_mul(height)?).ok()?;
        if composition.destination.len() != pixels.checked_mul(4)? {
            return None;
        }
        let mut batch = GpuBatch::new()?;
        if !batch.push_with_draw(
            self,
            vertices,
            textures,
            width,
            height,
            GpuDraw {
                mode: GpuCommandMode::Composite {
                    blend: composition.blend,
                    scissor: composition.scissor,
                    color_mask: composition.color_mask & 0x0F,
                    depth: GpuDepthState::default(),
                    stencil: GpuStencilState::default(),
                },
                destination: Some(composition.destination),
                depth: None,
                stencil: None,
            },
        ) {
            return None;
        }
        batch.finish()?.into_iter().next()
    }

    fn encode_composite_session_draw(
        &self,
        runtime: &GpuRuntime,
        encoder: &mut wgpu::CommandEncoder,
        target: &GpuBatchTarget,
        draw: GpuSessionDraw<'_>,
    ) -> Option<()> {
        let GpuSessionDraw {
            vertices,
            textures,
            blend,
            scissor,
            depth,
            stencil,
            color_mask,
        } = draw;
        if target.width == 0
            || target.height == 0
            || vertices.is_empty()
            || !vertices.len().is_multiple_of(3)
        {
            return None;
        }
        let pipeline = GpuPipeline::get(self)?;
        let resources = pipeline.bind(runtime, self, textures)?;
        let mut vertex_data = Vec::<u8>::with_capacity(
            vertices
                .len()
                .checked_mul(usize::try_from(pipeline.stride).ok()?)?,
        );
        for vertex in vertices {
            for value in vertex.clip_position {
                vertex_data.extend_from_slice(&value.to_ne_bytes());
            }
            for argument in &pipeline.arguments {
                let values = vertex
                    .varyings
                    .iter()
                    .find(|(name, _)| name == &argument.name)
                    .map_or(&[][..], |(_, values)| values.as_slice());
                for component in 0..argument.components {
                    let value = values.get(component as usize).copied().unwrap_or(0.0);
                    vertex_data.extend_from_slice(&value.to_ne_bytes());
                }
                for _ in argument.components..4 {
                    vertex_data.extend_from_slice(&0.0_f32.to_ne_bytes());
                }
            }
        }
        let vertex_buffer = runtime.device.create_buffer(&BufferDescriptor {
            label: Some("RenderWeave GPU session vertex buffer"),
            size: u64::try_from(vertex_data.len()).ok()?,
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        runtime.queue.write_buffer(&vertex_buffer, 0, &vertex_data);
        if let Some([x, y, width, height]) = scissor
            && (x.checked_add(width).is_none_or(|edge| edge > target.width)
                || y.checked_add(height)
                    .is_none_or(|edge| edge > target.height))
        {
            return None;
        }
        let split_stencil = stencil.enabled && stencil.front_write_mask != stencil.back_write_mask;
        let selected_pipeline = if split_stencil {
            None
        } else {
            Some(pipeline.composite_pipeline(
                runtime,
                blend,
                depth,
                stencil,
                color_mask,
                StencilPipelineFace::Unified,
            )?)
        };
        let split_pipelines = if split_stencil {
            Some((
                pipeline.composite_pipeline(
                    runtime,
                    blend,
                    depth,
                    stencil,
                    color_mask,
                    StencilPipelineFace::FrontOnly,
                )?,
                pipeline.composite_pipeline(
                    runtime,
                    blend,
                    depth,
                    stencil,
                    color_mask,
                    StencilPipelineFace::BackOnly,
                )?,
            ))
        } else {
            None
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("RenderWeave GPU session draw"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: (target.depth_format == TextureFormat::Depth32FloatStencil8)
                    .then_some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_blend_constant(wgpu_blend_color(blend));
        if let Some([x, y, width, height]) = scissor {
            pass.set_scissor_rect(x, y, width, height);
        }
        pass.set_bind_group(0, &resources.bind_group, &[]);
        pass.set_vertex_buffer(0, vertex_buffer.slice(..));
        if stencil.enabled {
            pass.set_stencil_reference(u32::from(stencil.reference));
        }
        if let Some(selected_pipeline) = selected_pipeline {
            pass.set_pipeline(selected_pipeline.as_ref());
            pass.draw(0..u32::try_from(vertices.len()).ok()?, 0..1);
        } else {
            let (front_pipeline, back_pipeline) = split_pipelines?;
            let mut start = 0_usize;
            let mut draw_front = None;
            for (triangle, vertices) in vertices.as_chunks::<3>().0.iter().enumerate() {
                let [a, b, c] = [&vertices[0], &vertices[1], &vertices[2]];
                let area = (b.clip_position[0] - a.clip_position[0])
                    * (c.clip_position[1] - a.clip_position[1])
                    - (b.clip_position[1] - a.clip_position[1])
                        * (c.clip_position[0] - a.clip_position[0]);
                let front = stencil.front_face.is_front(area);
                if draw_front.is_some_and(|draw_front| draw_front != front) {
                    let range = u32::try_from(start * 3).ok()?..u32::try_from(triangle * 3).ok()?;
                    pass.set_pipeline(if draw_front.unwrap_or(front) {
                        front_pipeline.as_ref()
                    } else {
                        back_pipeline.as_ref()
                    });
                    pass.draw(range, 0..1);
                    start = triangle;
                }
                draw_front = Some(front);
            }
            let range = u32::try_from(start * 3).ok()?..u32::try_from(vertices.len()).ok()?;
            pass.set_pipeline(if draw_front.unwrap_or(false) {
                front_pipeline.as_ref()
            } else {
                back_pipeline.as_ref()
            });
            pass.draw(range, 0..1);
        }
        Some(())
    }

    fn encode_gpu_command(
        &self,
        runtime: &GpuRuntime,
        encoder: &mut wgpu::CommandEncoder,
        target: &GpuBatchTarget,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
        draw: GpuDraw<'_>,
    ) -> Option<PendingGpuFrame> {
        let GpuDraw {
            mode,
            destination,
            depth: depth_seed,
            stencil: stencil_seed,
        } = draw;
        let width = target.width;
        let height = target.height;
        if width == 0 || height == 0 || vertices.is_empty() || !vertices.len().is_multiple_of(3) {
            return None;
        }
        let pipeline = GpuPipeline::get(self)?;
        let resources = pipeline.bind(runtime, self, textures)?;
        let mut vertex_data = Vec::<u8>::with_capacity(
            vertices
                .len()
                .checked_mul(usize::try_from(pipeline.stride).ok()?)?,
        );
        for vertex in vertices {
            for value in vertex.clip_position {
                vertex_data.extend_from_slice(&value.to_ne_bytes());
            }
            for argument in &pipeline.arguments {
                let values = vertex
                    .varyings
                    .iter()
                    .find(|(name, _)| name == &argument.name)
                    .map_or(&[][..], |(_, values)| values.as_slice());
                for component in 0..argument.components {
                    let value = values.get(component as usize).copied().unwrap_or(0.0);
                    vertex_data.extend_from_slice(&value.to_ne_bytes());
                }
                for _ in argument.components..4 {
                    vertex_data.extend_from_slice(&0.0_f32.to_ne_bytes());
                }
            }
        }
        let vertex_buffer = runtime.device.create_buffer(&BufferDescriptor {
            label: Some("RenderWeave GPU vertex buffer"),
            size: u64::try_from(vertex_data.len()).ok()?,
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        runtime.queue.write_buffer(&vertex_buffer, 0, &vertex_data);

        let (selected_pipeline, composite, scissor) = match mode {
            GpuCommandMode::Replace => {
                (SelectedGpuPipeline::Static(&pipeline.pipeline), false, None)
            }
            GpuCommandMode::DepthTested => (
                SelectedGpuPipeline::Static(&pipeline.depth_tested_pipeline),
                false,
                None,
            ),
            GpuCommandMode::Composite {
                blend,
                scissor,
                color_mask,
                depth,
                stencil,
            } => {
                let destination = destination?;
                let pixel_count = usize::try_from(width.checked_mul(height)?).ok()?;
                if destination.len() != pixel_count.checked_mul(4)? {
                    return None;
                }
                let row_bytes = width.checked_mul(4)?;
                let padded = align_up(row_bytes, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
                let mut upload = vec![0_u8; usize::try_from(padded.checked_mul(height)?).ok()?];
                for row in 0..height as usize {
                    let source = row * width as usize * 4;
                    let target_offset = row * padded as usize;
                    upload[target_offset..target_offset + row_bytes as usize]
                        .copy_from_slice(&destination[source..source + row_bytes as usize]);
                }
                runtime.queue.write_texture(
                    TexelCopyTextureInfo {
                        texture: &target.color,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &upload,
                    TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded),
                        rows_per_image: Some(height),
                    },
                    Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
                if let Some([x, y, width, height]) = scissor
                    && (x.checked_add(width).is_none_or(|edge| edge > target.width)
                        || y.checked_add(height)
                            .is_none_or(|edge| edge > target.height))
                {
                    return None;
                }
                if let Some(values) = depth_seed {
                    if values.len() != pixel_count || !values.iter().all(|value| value.is_finite())
                    {
                        return None;
                    }
                    if values
                        .iter()
                        .any(|value| value.to_bits() != 1.0_f32.to_bits())
                    {
                        seed_depth_target(runtime, encoder, target, width, height, values)?;
                    } else {
                        clear_depth_target(encoder, target);
                    }
                } else {
                    clear_depth_target(encoder, target);
                }
                if let Some(values) = stencil_seed {
                    seed_stencil_target(runtime, encoder, target, width, height, values)?;
                }
                let selected =
                    if stencil.enabled && stencil.front_write_mask != stencil.back_write_mask {
                        SelectedGpuPipeline::Split {
                            front: pipeline.composite_pipeline(
                                runtime,
                                blend,
                                depth,
                                stencil,
                                color_mask,
                                StencilPipelineFace::FrontOnly,
                            )?,
                            back: pipeline.composite_pipeline(
                                runtime,
                                blend,
                                depth,
                                stencil,
                                color_mask,
                                StencilPipelineFace::BackOnly,
                            )?,
                        }
                    } else {
                        SelectedGpuPipeline::Unified(pipeline.composite_pipeline(
                            runtime,
                            blend,
                            depth,
                            stencil,
                            color_mask,
                            StencilPipelineFace::Unified,
                        )?)
                    };
                (selected, true, scissor)
            }
        };

        {
            let blend_mode = match mode {
                GpuCommandMode::Composite { blend, .. } => blend,
                GpuCommandMode::Replace | GpuCommandMode::DepthTested => GpuBlendMode::SourceOver,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("RenderWeave GPU fragment pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if composite {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(wgpu::Color {
                                r: f64::NAN,
                                g: f64::NAN,
                                b: f64::NAN,
                                a: f64::NAN,
                            })
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: if composite {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(1.0)
                        },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: (target.depth_format == TextureFormat::Depth32FloatStencil8)
                        .then_some(wgpu::Operations {
                            load: if composite {
                                wgpu::LoadOp::Load
                            } else {
                                wgpu::LoadOp::Clear(0)
                            },
                            store: wgpu::StoreOp::Store,
                        }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_blend_constant(wgpu_blend_color(blend_mode));
            if let Some([x, y, width, height]) = scissor {
                pass.set_scissor_rect(x, y, width, height);
            }
            pass.set_bind_group(0, &resources.bind_group, &[]);
            pass.set_vertex_buffer(0, vertex_buffer.slice(..));
            if let GpuCommandMode::Composite { stencil, .. } = mode {
                if stencil.enabled {
                    pass.set_stencil_reference(u32::from(stencil.reference));
                }
                match &selected_pipeline {
                    SelectedGpuPipeline::Split { front, back } => {
                        let mut start = 0_usize;
                        let mut draw_front = None;
                        for (triangle, triangle_vertices) in
                            vertices.as_chunks::<3>().0.iter().enumerate()
                        {
                            let [a, b, c] = [
                                &triangle_vertices[0],
                                &triangle_vertices[1],
                                &triangle_vertices[2],
                            ];
                            let area = (b.clip_position[0] - a.clip_position[0])
                                * (c.clip_position[1] - a.clip_position[1])
                                - (b.clip_position[1] - a.clip_position[1])
                                    * (c.clip_position[0] - a.clip_position[0]);
                            let is_front = stencil.front_face.is_front(area);
                            if draw_front.is_some_and(|draw_front| draw_front != is_front) {
                                let range = u32::try_from(start * 3).ok()?
                                    ..u32::try_from(triangle * 3).ok()?;
                                pass.set_pipeline(if draw_front.unwrap_or(is_front) {
                                    front.as_ref()
                                } else {
                                    back.as_ref()
                                });
                                pass.draw(range, 0..1);
                                start = triangle;
                            }
                            draw_front = Some(is_front);
                        }
                        let range =
                            u32::try_from(start * 3).ok()?..u32::try_from(vertices.len()).ok()?;
                        pass.set_pipeline(if draw_front.unwrap_or(false) {
                            front.as_ref()
                        } else {
                            back.as_ref()
                        });
                        pass.draw(range, 0..1);
                    }
                    SelectedGpuPipeline::Static(selected) => {
                        pass.set_pipeline(selected);
                        pass.draw(0..u32::try_from(vertices.len()).ok()?, 0..1);
                    }
                    SelectedGpuPipeline::Unified(selected) => {
                        pass.set_pipeline(selected.as_ref());
                        pass.draw(0..u32::try_from(vertices.len()).ok()?, 0..1);
                    }
                }
            } else {
                let SelectedGpuPipeline::Static(selected) = &selected_pipeline else {
                    return None;
                };
                pass.set_pipeline(selected);
                pass.draw(0..u32::try_from(vertices.len()).ok()?, 0..1);
            }
        }

        let unpadded = width.checked_mul(if target.color_format == COMPOSITE_TARGET_FORMAT {
            4
        } else {
            8
        })?;
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = align_up(unpadded, alignment);
        let readback_size = padded.checked_mul(height)?;
        let depth_unpadded = width.checked_mul(4)?;
        let depth_padded = align_up(depth_unpadded, alignment);
        let depth_readback_size = depth_padded.checked_mul(height)?;
        let stencil_offset = readback_size.checked_add(depth_readback_size)?;
        let read_stencil = matches!(
            mode,
            GpuCommandMode::Composite { stencil, .. } if stencil.enabled
        ) && target.depth_format == TextureFormat::Depth32FloatStencil8;
        let stencil_padded = if read_stencil {
            align_up(width, alignment)
        } else {
            0
        };
        let total_readback = stencil_offset.checked_add(stencil_padded.checked_mul(height)?)?;
        let readback = runtime.device.create_buffer(&BufferDescriptor {
            label: Some("RenderWeave GPU readback"),
            size: u64::from(total_readback),
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: &target.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            TexelCopyBufferInfo {
                buffer: &readback,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        if read_stencil {
            encoder.copy_texture_to_buffer(
                TexelCopyTextureInfo {
                    texture: &target.depth,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::StencilOnly,
                },
                TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: TexelCopyBufferLayout {
                        offset: u64::from(stencil_offset),
                        bytes_per_row: Some(stencil_padded),
                        rows_per_image: Some(height),
                    },
                },
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: &target.depth,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::DepthOnly,
            },
            TexelCopyBufferInfo {
                buffer: &readback,
                layout: TexelCopyBufferLayout {
                    offset: u64::from(readback_size),
                    bytes_per_row: Some(depth_padded),
                    rows_per_image: Some(height),
                },
            },
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        Some(PendingGpuFrame {
            readback,
            width,
            height,
            color_format: target.color_format,
            padded,
            depth_offset: readback_size,
            depth_padded,
            stencil_offset,
            stencil_padded,
        })
    }
}

impl GpuPipeline {
    fn bind(
        &self,
        runtime: &GpuRuntime,
        program: &Program,
        textures: &HashMap<u32, Texture2D<'_>>,
    ) -> Option<GpuResources> {
        let mut entries = Vec::with_capacity(self.bindings.len());
        let mut buffers = Vec::new();
        let mut owned_textures = Vec::new();
        let mut texture_views = Vec::new();
        let mut samplers: Vec<Sampler> = Vec::new();
        for binding in &self.bindings {
            match binding {
                GpuBinding::Uniform { leaves, size, .. } => {
                    let mut bytes = vec![0_u8; usize::try_from(*size).ok()?];
                    for leaf in leaves {
                        let reflected_name = crate::program::reflected_uniform_name(&leaf.name);
                        if std::env::var_os("RW_GPU_TRACE").is_some() {
                            eprintln!(
                                "gpu uniform leaf name={} offset={} kind={:?} value={:?}",
                                leaf.name,
                                leaf.offset,
                                leaf.kind,
                                program.uniform_value(&reflected_name)
                            );
                        }
                        let packed = pack_uniform(
                            leaf.kind,
                            program.uniform_value(&reflected_name),
                            leaf.size,
                        )?;
                        let start = usize::try_from(leaf.offset).ok()?;
                        let end = start.checked_add(packed.len())?;
                        bytes.get_mut(start..end)?.copy_from_slice(&packed);
                    }
                    let buffer = runtime.device.create_buffer(&BufferDescriptor {
                        label: Some("RenderWeave GPU uniform"),
                        size: *size,
                        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    runtime.queue.write_buffer(&buffer, 0, &bytes);
                    buffers.push(buffer);
                }
                GpuBinding::Texture { unit, .. } => {
                    let texture = textures.get(unit)?;
                    if texture.width == 0
                        || texture.height == 0
                        || texture.pixels.len()
                            < texture.width as usize * texture.height as usize * 4
                    {
                        return None;
                    }
                    let handle = runtime.device.create_texture(&TextureDescriptor {
                        label: Some("RenderWeave sampled texture"),
                        size: Extent3d {
                            width: texture.width,
                            height: texture.height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: TextureDimension::D2,
                        format: TextureFormat::Rgba8Unorm,
                        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    });
                    let unpadded = texture.width.checked_mul(4)?;
                    let padded = align_up(unpadded, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
                    let mut upload =
                        vec![0_u8; usize::try_from(padded.checked_mul(texture.height)?).ok()?];
                    for row in 0..texture.height as usize {
                        let source = row * unpadded as usize;
                        let target = row * padded as usize;
                        upload[target..target + unpadded as usize]
                            .copy_from_slice(&texture.pixels[source..source + unpadded as usize]);
                    }
                    runtime.queue.write_texture(
                        TexelCopyTextureInfo {
                            texture: &handle,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &upload,
                        TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(padded),
                            rows_per_image: Some(texture.height),
                        },
                        Extent3d {
                            width: texture.width,
                            height: texture.height,
                            depth_or_array_layers: 1,
                        },
                    );
                    let view = handle.create_view(&TextureViewDescriptor::default());
                    owned_textures.push(handle);
                    texture_views.push(view);
                }
                GpuBinding::Sampler { unit, .. } => {
                    let texture = textures.get(unit)?;
                    let filter = match (texture.min_filter, texture.mag_filter) {
                        (0x2600, 0x2600) => FilterMode::Nearest,
                        (0x2601, 0x2601) => FilterMode::Linear,
                        _ => return None,
                    };
                    let sampler = runtime.device.create_sampler(&SamplerDescriptor {
                        label: Some("RenderWeave texture sampler"),
                        address_mode_u: address_mode(texture.wrap_s)?,
                        address_mode_v: address_mode(texture.wrap_t)?,
                        address_mode_w: AddressMode::ClampToEdge,
                        mag_filter: filter,
                        min_filter: filter,
                        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
                        ..Default::default()
                    });
                    samplers.push(sampler);
                }
            }
            entries.push(None);
        }

        let mut buffer_index = 0_usize;
        let mut texture_index = 0_usize;
        let mut sampler_index = 0_usize;
        for (entry, binding) in entries.iter_mut().zip(&self.bindings) {
            let resource = match binding {
                GpuBinding::Uniform { size, .. } => {
                    let buffer = buffers.get(buffer_index)?;
                    buffer_index += 1;
                    BindingResource::Buffer(wgpu::BufferBinding {
                        buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(*size),
                    })
                }
                GpuBinding::Texture { .. } => {
                    let view = texture_views.get(texture_index)?;
                    texture_index += 1;
                    BindingResource::TextureView(view)
                }
                GpuBinding::Sampler { .. } => {
                    let sampler = samplers.get(sampler_index)?;
                    sampler_index += 1;
                    BindingResource::Sampler(sampler)
                }
            };
            *entry = Some(BindGroupEntry {
                binding: binding.binding(),
                resource,
            });
        }
        let bind_entries: Vec<_> = entries.into_iter().collect::<Option<Vec<_>>>()?;
        let bind_group = runtime
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("RenderWeave fragment resources"),
                layout: &self.layout,
                entries: &bind_entries,
            });
        Some(GpuResources {
            bind_group,
            _buffers: buffers,
            _textures: owned_textures,
            _samples: samplers,
        })
    }
}

fn program_unit(program: &Program, name: &str) -> Option<u32> {
    let reflected_name = crate::program::reflected_uniform_name(name);
    match program.uniform_value(&reflected_name)? {
        UniformValue::Int(unit) => u32::try_from(*unit).ok(),
        _ => None,
    }
}

fn replace_non_host_shareable_uniforms(module: &mut naga::Module) {
    let targets = module
        .global_variables
        .iter()
        .filter(|(_, global)| global.space == AddressSpace::Uniform)
        .filter_map(|(handle, global)| {
            replacement_bool_type(&module.types[global.ty].inner).map(|ty| (handle, ty))
        })
        .collect::<Vec<_>>();
    let mut replacements: HashMap<Handle<naga::Type>, Handle<naga::Type>> = HashMap::new();
    for (global, ty) in targets {
        let old = module.global_variables[global].ty;
        let replacement = *replacements.entry(old).or_insert_with(|| {
            module.types.insert(
                naga::Type {
                    name: None,
                    inner: ty,
                },
                naga::Span::UNDEFINED,
            )
        });
        module.global_variables[global].ty = replacement;
    }
}

fn replacement_bool_type(inner: &TypeInner) -> Option<TypeInner> {
    let scalar = Scalar {
        kind: ScalarKind::Uint,
        width: 4,
    };
    match inner {
        TypeInner::Scalar(value) if value.kind == ScalarKind::Bool => {
            Some(TypeInner::Scalar(scalar))
        }
        TypeInner::Vector {
            size,
            scalar: value,
        } if value.kind == ScalarKind::Bool => Some(TypeInner::Vector {
            size: *size,
            scalar,
        }),
        _ => None,
    }
}

// The GLSL frontend preserves declaration layouts that are legal for its inputs but do
// not always satisfy WebGPU's uniform address-space rules. In particular, an array of
// Three.js light-shadow records can arrive with a 24-byte element stride. WebGPU requires
// every uniform-address-space array stride to be a multiple of 16. Clone-time
// normalization keeps the interpreter on its original layout while the hardware module,
// reflection offsets and packed bytes share one validated ABI.
fn normalize_uniform_layouts(module: &mut naga::Module) -> Option<()> {
    let uniform_globals = module
        .global_variables
        .iter()
        .filter(|(_, global)| global.space == AddressSpace::Uniform)
        .map(|(handle, global)| (handle, global.ty))
        .collect::<Vec<_>>();
    for (global, ty) in uniform_globals {
        module.global_variables[global].ty = normalize_uniform_type(module, ty)?;
    }
    Some(())
}

fn normalize_uniform_type(
    module: &mut naga::Module,
    ty: Handle<naga::Type>,
) -> Option<Handle<naga::Type>> {
    let inner = module.types[ty].inner.clone();
    let name = module.types[ty].name.clone();
    Some(match inner {
        TypeInner::Struct {
            members,
            span: type_span,
        } => {
            let mut normalized = Vec::with_capacity(members.len());
            let mut next_offset = 0_u32;
            for mut member in members {
                member.ty = normalize_uniform_type(module, member.ty)?;
                let (size, alignment) = uniform_layout(module, member.ty)?;
                member.offset = align_up(next_offset, alignment);
                next_offset = member.offset.checked_add(size)?;
                normalized.push(member);
            }
            module.types.insert(
                naga::Type {
                    name,
                    inner: TypeInner::Struct {
                        members: normalized,
                        span: type_span,
                    },
                },
                naga::Span::UNDEFINED,
            )
        }
        TypeInner::Array { base, size, stride } => {
            let base = normalize_uniform_type(module, base)?;
            let (base_size, base_alignment) = uniform_layout(module, base)?;
            let required_alignment = base_alignment.max(16);
            let normalized_stride = align_up(stride.max(base_size), required_alignment);
            module.types.insert(
                naga::Type {
                    name,
                    inner: TypeInner::Array {
                        base,
                        size,
                        stride: normalized_stride,
                    },
                },
                naga::Span::UNDEFINED,
            )
        }
        _ => ty,
    })
}

fn address_mode(mode: u32) -> Option<AddressMode> {
    Some(match mode {
        0x2901 => AddressMode::Repeat,
        0x812F => AddressMode::ClampToEdge,
        0x8370 => AddressMode::MirrorRepeat,
        _ => return None,
    })
}

fn float_components(inner: &TypeInner) -> Option<u32> {
    match inner {
        TypeInner::Scalar(scalar) if scalar.kind == naga::ScalarKind::Float => Some(1),
        TypeInner::Vector { size, scalar } if scalar.kind == naga::ScalarKind::Float => {
            Some(vector_size(*size))
        }
        _ => None,
    }
}

const fn vector_size(size: VectorSize) -> u32 {
    match size {
        VectorSize::Bi => 2,
        VectorSize::Tri => 3,
        VectorSize::Quad => 4,
    }
}

const fn wgsl_float_type(components: u32) -> &'static str {
    match components {
        0 | 1 => "f32",
        2 => "vec2<f32>",
        3 => "vec3<f32>",
        _ => "vec4<f32>",
    }
}

fn vertex_format(components: u32) -> Option<VertexFormat> {
    Some(match components {
        1 => VertexFormat::Float32,
        2 => VertexFormat::Float32x2,
        3 => VertexFormat::Float32x3,
        4 => VertexFormat::Float32x4,
        _ => return None,
    })
}

fn uniform_bytes(module: &naga::Module, ty: naga::Handle<naga::Type>) -> Option<u32> {
    let (size, _) = uniform_layout(module, ty)?;
    Some(size)
}

fn collect_gpu_uniform_leaves(
    module: &naga::Module,
    ty: naga::Handle<naga::Type>,
    prefix: &str,
    base_offset: u32,
    output: &mut Vec<GpuUniformLeaf>,
) -> Option<()> {
    if let Some(kind) = UniformType::from_naga(module, ty) {
        let (size, _) = uniform_layout(module, ty)?;
        output.push(GpuUniformLeaf {
            name: prefix.to_owned(),
            kind,
            offset: base_offset,
            size: u64::from(size),
        });
        return Some(());
    }
    match &module.types[ty].inner {
        TypeInner::Struct { members, .. } => {
            for member in members {
                let name = member.name.as_deref()?;
                collect_gpu_uniform_leaves(
                    module,
                    member.ty,
                    &format!("{prefix}.{name}"),
                    base_offset.checked_add(member.offset)?,
                    output,
                )?;
            }
            Some(())
        }
        TypeInner::Array {
            base,
            size: naga::ArraySize::Constant(length),
            stride,
        } if UniformType::from_naga(module, *base).is_none() => {
            for index in 0..length.get() {
                collect_gpu_uniform_leaves(
                    module,
                    *base,
                    &format!("{prefix}[{index}]"),
                    base_offset.checked_add(stride.checked_mul(index)?)?,
                    output,
                )?;
            }
            Some(())
        }
        _ => None,
    }
}

// WGSL uniform address-space layout for the scalar, vector, matrix and fixed-array
// values exposed by this backend. Array elements use their rounded-up alignment, which
// is especially important for vec3 arrays in Three.js lights.
fn uniform_layout(module: &naga::Module, ty: naga::Handle<naga::Type>) -> Option<(u32, u32)> {
    match &module.types[ty].inner {
        TypeInner::Scalar(_) => Some((4, 4)),
        TypeInner::Vector { size, .. } => {
            let components = vector_size(*size);
            Some((components * 4, if components == 2 { 8 } else { 16 }))
        }
        TypeInner::Matrix { columns, rows, .. } => {
            let columns = vector_size(*columns);
            let rows = vector_size(*rows);
            let alignment = if rows == 2 { 8 } else { 16 };
            let column_stride = align_up(rows * 4, alignment);
            Some((columns.checked_mul(column_stride)?, alignment))
        }
        TypeInner::Struct { members, .. } => {
            let mut size = 0_u32;
            let mut alignment = 1_u32;
            for member in members {
                let (member_size, member_alignment) = uniform_layout(module, member.ty)?;
                size = size.max(member.offset.checked_add(member_size)?);
                alignment = alignment.max(member_alignment);
            }
            Some((align_up(size, alignment), alignment))
        }
        TypeInner::Array {
            base,
            size: naga::ArraySize::Constant(length),
            stride,
        } => {
            let (_, base_alignment) = uniform_layout(module, *base)?;
            Some((stride.checked_mul(length.get())?, base_alignment.max(16)))
        }
        _ => None,
    }
}

fn pack_uniform(kind: UniformType, value: Option<&UniformValue>, size: u64) -> Option<Vec<u8>> {
    let mut bytes = vec![0_u8; usize::try_from(size).ok()?];
    let Some(value) = value else {
        return Some(bytes);
    };
    match kind {
        UniformType::Float => {
            let value = match value {
                UniformValue::Float(value) => *value,
                UniformValue::Int(value) => *value as f32,
                _ => return None,
            };
            bytes[..4].copy_from_slice(&value.to_ne_bytes());
        }
        UniformType::Int => {
            let value = match value {
                UniformValue::Int(value) => *value,
                UniformValue::Float(value) => *value as i32,
                _ => return None,
            };
            bytes[..4].copy_from_slice(&value.to_ne_bytes());
        }
        UniformType::UInt | UniformType::Bool => {
            let value = match value {
                UniformValue::Int(value) => value.cast_unsigned(),
                UniformValue::Float(value) => (*value as i32).cast_unsigned(),
                _ => return None,
            };
            bytes[..4].copy_from_slice(&value.to_ne_bytes());
        }
        UniformType::Vec2 | UniformType::Vec3 | UniformType::Vec4 => {
            let values = float_vector(value)?;
            for (index, value) in values.iter().enumerate() {
                let start = index * 4;
                bytes
                    .get_mut(start..start + 4)?
                    .copy_from_slice(&value.to_ne_bytes());
            }
        }
        UniformType::IVec2 | UniformType::IVec3 | UniformType::IVec4 => {
            let values = int_vector(value)?;
            for (index, value) in values.iter().enumerate() {
                let start = index * 4;
                bytes
                    .get_mut(start..start + 4)?
                    .copy_from_slice(&value.to_ne_bytes());
            }
        }
        UniformType::UVec2 | UniformType::UVec3 | UniformType::UVec4 => {
            let values = uint_vector(value)?;
            for (index, value) in values.iter().enumerate() {
                let start = index * 4;
                bytes
                    .get_mut(start..start + 4)?
                    .copy_from_slice(&value.to_ne_bytes());
            }
        }
        UniformType::BVec2 | UniformType::BVec3 | UniformType::BVec4 => {
            let values = match value {
                UniformValue::IntVector(values) => values.clone(),
                UniformValue::FloatVector(values) => values.iter().map(|v| *v as i32).collect(),
                _ => return None,
            };
            for (index, value) in values.iter().enumerate() {
                let start = index * 4;
                bytes
                    .get_mut(start..start + 4)?
                    .copy_from_slice(&value.cast_unsigned().to_ne_bytes());
            }
        }
        UniformType::Mat2 | UniformType::Mat3 | UniformType::Mat4 => {
            let UniformValue::Matrix {
                columns,
                rows,
                values,
            } = value
            else {
                return None;
            };
            let alignment = if *rows == 2 { 8 } else { 16 };
            let stride = usize::try_from(align_up(
                u32::try_from(*rows).ok()?.checked_mul(4)?,
                alignment,
            ))
            .ok()?;
            for column in 0..*columns {
                for row in 0..*rows {
                    let value = values.get(column * *rows + row)?;
                    let start = column * stride + row * 4;
                    bytes
                        .get_mut(start..start + 4)?
                        .copy_from_slice(&value.to_ne_bytes());
                }
            }
        }
        UniformType::FloatArray { components, length } => {
            let values = float_vector(value)?;
            pack_array(&mut bytes, &values, components, length, f32::to_ne_bytes)?;
        }
        UniformType::IntArray { components, length } => {
            let values = int_vector(value)?;
            pack_array(&mut bytes, &values, components, length, i32::to_ne_bytes)?;
        }
        UniformType::UIntArray { components, length }
        | UniformType::BoolArray { components, length } => {
            let values = uint_vector(value)?;
            pack_array(&mut bytes, &values, components, length, u32::to_ne_bytes)?;
        }
        UniformType::Sampler | UniformType::MatrixArray { .. } => return None,
    }
    Some(bytes)
}

fn pack_array<T: Copy>(
    bytes: &mut [u8],
    values: &[T],
    components: u8,
    length: u32,
    encode: impl Fn(T) -> [u8; 4],
) -> Option<()> {
    let expected = usize::from(components).checked_mul(usize::try_from(length).ok()?)?;
    if values.len() != expected {
        return None;
    }
    if !(1..=4).contains(&components) {
        return None;
    }
    let stride = 16_usize;
    for (index, value) in values.iter().enumerate() {
        let element = index / usize::from(components);
        let component = index % usize::from(components);
        let start = element * stride + component * 4;
        bytes
            .get_mut(start..start + 4)?
            .copy_from_slice(&encode(*value));
    }
    Some(())
}

fn float_vector(value: &UniformValue) -> Option<Vec<f32>> {
    Some(match value {
        UniformValue::FloatVector(values) => values.clone(),
        UniformValue::IntVector(values) => values.iter().map(|value| *value as f32).collect(),
        _ => return None,
    })
}

fn int_vector(value: &UniformValue) -> Option<Vec<i32>> {
    Some(match value {
        UniformValue::IntVector(values) => values.clone(),
        UniformValue::FloatVector(values) => values.iter().map(|value| *value as i32).collect(),
        _ => return None,
    })
}

fn uint_vector(value: &UniformValue) -> Option<Vec<u32>> {
    Some(match value {
        UniformValue::IntVector(values) => {
            values.iter().map(|value| value.cast_unsigned()).collect()
        }
        UniformValue::FloatVector(values) => values
            .iter()
            .map(|value| (*value as i32).cast_unsigned())
            .collect(),
        _ => return None,
    })
}

fn align_up(value: u32, alignment: u32) -> u32 {
    value.div_ceil(alignment).saturating_mul(alignment)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_layout_pads_struct_arrays_and_realigns_later_members() {
        let mut module = naga::Module::default();
        let float = module.types.insert(
            naga::Type {
                name: None,
                inner: TypeInner::Scalar(Scalar {
                    kind: ScalarKind::Float,
                    width: 4,
                }),
            },
            naga::Span::UNDEFINED,
        );
        let shadow = module.types.insert(
            naga::Type {
                name: Some("Shadow".to_owned()),
                inner: TypeInner::Struct {
                    members: [0, 4, 8]
                        .into_iter()
                        .enumerate()
                        .map(|(index, offset)| naga::StructMember {
                            name: Some(format!("field{index}")),
                            ty: float,
                            binding: None,
                            offset,
                        })
                        .collect(),
                    span: 12,
                },
            },
            naga::Span::UNDEFINED,
        );
        let shadows = module.types.insert(
            naga::Type {
                name: Some("ShadowArray".to_owned()),
                inner: TypeInner::Array {
                    base: shadow,
                    size: naga::ArraySize::Constant(2.try_into().unwrap()),
                    stride: 24,
                },
            },
            naga::Span::UNDEFINED,
        );
        let frame = module.types.insert(
            naga::Type {
                name: Some("Frame".to_owned()),
                inner: TypeInner::Struct {
                    members: vec![
                        naga::StructMember {
                            name: Some("shadows".to_owned()),
                            ty: shadows,
                            binding: None,
                            offset: 0,
                        },
                        naga::StructMember {
                            name: Some("after".to_owned()),
                            ty: float,
                            binding: None,
                            offset: 48,
                        },
                    ],
                    span: 52,
                },
            },
            naga::Span::UNDEFINED,
        );

        let normalized = normalize_uniform_type(&mut module, frame).unwrap();
        let TypeInner::Struct { members, .. } = &module.types[normalized].inner else {
            panic!("normalized frame is not a struct");
        };
        let TypeInner::Array { stride, .. } = &module.types[members[0].ty].inner else {
            panic!("normalized shadows are not an array");
        };
        assert_eq!(*stride, 32);
        assert_eq!(members[1].offset, 64);
        assert_eq!(uniform_layout(&module, normalized), Some((80, 16)));
    }
}
