//! Hardware fragment execution over the validated Naga fragment module.
//!
//! The WebGL-compatible vertex stage is still evaluated by the deterministic Rust path.
//! This backend consumes its clip-space triangles and interpolated varyings, compiles the
//! linked fragment IR for `wgpu`, renders to an offscreen RGBA8 target and reads it back.
//! Unsupported bindings or render states return `None`, so callers retain the CPU path.

#![allow(clippy::too_many_lines)]

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{OnceLock, mpsc};

use half::f16;
use naga::{AddressSpace, Binding, Handle, Scalar, ScalarKind, TypeInner, VectorSize};
use wgpu::{
    AddressMode, Backends, BindGroup, BindGroupEntry, BindGroupLayout, BindGroupLayoutEntry,
    BindingResource, BindingType, Buffer, BufferAsyncError, BufferBindingType, BufferDescriptor,
    BufferUsages, ColorTargetState, ColorWrites, CommandEncoderDescriptor, Device,
    DeviceDescriptor, Extent3d, FilterMode, FragmentState, Instance, MapMode, MultisampleState,
    PipelineLayoutDescriptor, PollType, PowerPreference, PrimitiveState, RenderPipeline,
    RenderPipelineDescriptor, RequestAdapterOptions, Sampler, SamplerBindingType,
    SamplerDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages, TexelCopyBufferInfo,
    TexelCopyBufferLayout, TexelCopyTextureInfo, Texture, TextureDescriptor, TextureDimension,
    TextureFormat, TextureSampleType, TextureUsages, TextureViewDescriptor, TextureViewDimension,
    VertexAttribute, VertexBufferLayout, VertexFormat, VertexState, VertexStepMode,
};

use crate::program::{Program, UniformType, VertexOutput};
use crate::value::{Texture2D, UniformValue};

const TARGET_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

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
}

struct GpuRuntime {
    device: Device,
    queue: wgpu::Queue,
    info: GpuAdapterInfo,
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
                        "gpu adapter name={:?} backend={:?} device_type={:?}",
                        info.name, info.backend, info.device_type
                    );
                }
                let (device, queue) =
                    pollster::block_on(adapter.request_device(&DeviceDescriptor {
                        label: Some("RenderWeave GPU fragment runtime"),
                        required_features: wgpu::Features::empty(),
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
                })
            })
            .as_ref()
    }
}

/// Returns the selected GPU adapter when the optional backend can initialize.
pub fn gpu_adapter() -> Option<GpuAdapterInfo> {
    GpuRuntime::get().map(|runtime| runtime.info.clone())
}

pub(crate) struct GpuPipeline {
    pipeline: RenderPipeline,
    layout: BindGroupLayout,
    bindings: Vec<GpuBinding>,
    arguments: Vec<GpuArgument>,
    stride: u64,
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

impl GpuPipeline {
    fn get(program: &Program) -> Option<&Self> {
        program
            .gpu_pipeline
            .get_or_init(|| {
                let runtime = GpuRuntime::get()?;
                Self::create(runtime, program)
            })
            .as_ref()
    }

    fn create(runtime: &GpuRuntime, program: &Program) -> Option<Self> {
        let mut module = program.fragment.module.clone();
        replace_non_host_shareable_uniforms(&mut module);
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
            if let Some(Binding::Location { location, .. }) = &mut argument.binding {
                *location = next_location;
                next_location = next_location.checked_add(1)?;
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
                    format: wgpu::TextureFormat::Depth32Float,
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
            layout,
            bindings,
            arguments,
            stride,
        })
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
    padded: u32,
    depth_padded: u32,
    readback_size: u32,
}

struct GpuBatchTarget {
    width: u32,
    height: u32,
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
            let end = start.checked_add(self.width as usize * 8)?;
            let row_bytes = mapped.get(start..end)?;
            for components in row_bytes.chunks_exact(2) {
                pixels.push(
                    f16::from_bits(u16::from_ne_bytes([components[0], components[1]])).to_f32(),
                );
            }
        }
        let mut depths =
            Vec::with_capacity(usize::try_from(self.width.checked_mul(self.height)?).ok()?);
        for row in 0..self.height as usize {
            let start =
                self.readback_size as usize + row.checked_mul(self.depth_padded as usize)?;
            let end = start.checked_add(self.width as usize * 4)?;
            for value in mapped.get(start..end)?.chunks_exact(4) {
                depths.push(f32::from_ne_bytes([value[0], value[1], value[2], value[3]]));
            }
        }
        drop(mapped);
        self.readback.unmap();
        Some(GpuFrame {
            width: self.width,
            height: self.height,
            pixels,
            depths,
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
        if width == 0 || height == 0 || vertices.is_empty() || !vertices.len().is_multiple_of(3) {
            return false;
        }
        let runtime = self.runtime;
        let target_index = if let Some(index) = self
            .targets
            .iter()
            .position(|target| target.width == width && target.height == height)
        {
            index
        } else {
            self.targets
                .push(Self::create_target(runtime, width, height));
            self.targets.len() - 1
        };
        let target = &self.targets[target_index];
        let Some(pending) =
            program.encode_gpu_command(runtime, &mut self.encoder, target, vertices, textures)
        else {
            return false;
        };
        self.pending.push(pending);
        true
    }

    fn create_target(runtime: &GpuRuntime, width: u32, height: u32) -> GpuBatchTarget {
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
            format: TARGET_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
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
            format: TextureFormat::Depth32Float,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let depth_view = depth.create_view(&TextureViewDescriptor::default());
        GpuBatchTarget {
            width,
            height,
            color,
            color_view,
            depth,
            depth_view,
        }
    }

    /// Submits every accepted draw, waits once for completion, and decodes frames in push
    /// order. Returns an empty vector for an empty batch.
    pub fn finish(self) -> Option<Vec<GpuFrame>> {
        if self.pending.is_empty() {
            return Some(Vec::new());
        }
        let Self {
            runtime,
            encoder,
            pending,
            targets: _,
        } = self;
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

    fn encode_gpu_command(
        &self,
        runtime: &GpuRuntime,
        encoder: &mut wgpu::CommandEncoder,
        target: &GpuBatchTarget,
        vertices: &[VertexOutput],
        textures: &HashMap<u32, Texture2D<'_>>,
    ) -> Option<PendingGpuFrame> {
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

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("RenderWeave GPU fragment pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::NAN,
                            g: f64::NAN,
                            b: f64::NAN,
                            a: f64::NAN,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline.pipeline);
            pass.set_bind_group(0, &resources.bind_group, &[]);
            pass.set_vertex_buffer(0, vertex_buffer.slice(..));
            pass.draw(0..u32::try_from(vertices.len()).ok()?, 0..1);
        }

        let unpadded = width.checked_mul(8)?;
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = align_up(unpadded, alignment);
        let readback_size = padded.checked_mul(height)?;
        let depth_unpadded = width.checked_mul(4)?;
        let depth_padded = align_up(depth_unpadded, alignment);
        let depth_readback_size = depth_padded.checked_mul(height)?;
        let total_readback = readback_size.checked_add(depth_readback_size)?;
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
            padded,
            depth_padded,
            readback_size,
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
            if !stride.is_multiple_of(16) {
                return None;
            }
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
            if !stride.is_multiple_of(16) {
                return None;
            }
            let (_, base_alignment) = uniform_layout(module, *base)?;
            Some((stride.checked_mul(length.get())?, base_alignment))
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
