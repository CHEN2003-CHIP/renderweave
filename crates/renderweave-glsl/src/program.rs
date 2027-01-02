use std::collections::HashMap;
#[cfg(feature = "gpu")]
use std::sync::{Arc, OnceLock};

use naga::front::glsl::{Frontend, Options};
use naga::{AddressSpace, Expression, ShaderStage as NagaStage, TypeInner, VectorSize};
use smallvec::SmallVec;
use thiserror::Error;

use crate::interpreter::{Runtime, create_runtime, execute_entry, run_entry_with_derivatives};
use crate::translate::legacy_glsl_to_vulkan;
use crate::value::{Texture2D, UniformValue, Value, vector_len};
use crate::vm::{CompiledProgram, Executor as VmExecutor};

/// Pipeline stage of a WebGL shader object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShaderStage {
    /// Vertex shader.
    Vertex,
    /// Fragment shader.
    Fragment,
}

/// Compilation, linking or shader execution failure.
#[derive(Debug, Error)]
pub enum ShaderError {
    /// GLSL preprocessing, parsing or type resolution failed.
    #[error("GLSL compile failed: {0}")]
    Compile(String),
    /// Vertex and fragment interfaces were incompatible.
    #[error("shader link failed: {0}")]
    Link(String),
    /// The shader used a valid construct that the CPU execution layer does not implement.
    #[error("unsupported shader construct: {0}")]
    Unsupported(String),
    /// Execution could not complete, for example because an attribute or uniform was invalid.
    #[error("shader execution failed: {0}")]
    Runtime(String),
}

/// Reflected GLSL uniform or attribute type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UniformType {
    /// Floating-point scalar.
    Float,
    /// Two-component float vector.
    Vec2,
    /// Three-component float vector.
    Vec3,
    /// Four-component float vector.
    Vec4,
    /// Signed integer scalar.
    Int,
    /// Two-component signed integer vector.
    IVec2,
    /// Three-component signed integer vector.
    IVec3,
    /// Four-component signed integer vector.
    IVec4,
    /// Boolean scalar.
    Bool,
    /// Two-component boolean vector.
    BVec2,
    /// Three-component boolean vector.
    BVec3,
    /// Four-component boolean vector.
    BVec4,
    /// Unsigned integer scalar.
    UInt,
    /// Two-component unsigned integer vector.
    UVec2,
    /// Three-component unsigned integer vector.
    UVec3,
    /// Four-component unsigned integer vector.
    UVec4,
    /// Two-by-two float matrix.
    Mat2,
    /// Three-by-three float matrix.
    Mat3,
    /// Four-by-four float matrix.
    Mat4,
    /// Fixed-length array of floating-point column-major matrices.
    MatrixArray {
        /// Scalar components per matrix.
        components: u8,
        /// Number of matrices.
        length: u32,
    },
    /// Fixed-length array of floating-point scalars or vectors.
    FloatArray {
        /// Components per array element.
        components: u8,
        /// Number of array elements.
        length: u32,
    },
    /// Fixed-length array of signed integer scalars or vectors.
    IntArray {
        /// Components per array element.
        components: u8,
        /// Number of array elements.
        length: u32,
    },
    /// Fixed-length array of unsigned integer scalars or vectors.
    UIntArray {
        /// Components per array element.
        components: u8,
        /// Number of array elements.
        length: u32,
    },
    /// Fixed-length array of boolean scalars or vectors.
    BoolArray {
        /// Components per array element.
        components: u8,
        /// Number of array elements.
        length: u32,
    },
    /// A sampled texture (currently reflected, sampling is added with the texture stage).
    Sampler,
}

impl UniformType {
    pub(crate) fn from_naga(module: &naga::Module, ty: naga::Handle<naga::Type>) -> Option<Self> {
        let inner = &module.types[ty].inner;
        Some(match inner {
            TypeInner::Scalar(scalar) => match scalar.kind {
                naga::ScalarKind::Float | naga::ScalarKind::AbstractFloat => Self::Float,
                naga::ScalarKind::Sint | naga::ScalarKind::AbstractInt => Self::Int,
                naga::ScalarKind::Uint => Self::UInt,
                naga::ScalarKind::Bool => Self::Bool,
            },
            TypeInner::Vector { size, scalar } => match (scalar.kind, size) {
                (naga::ScalarKind::Float | naga::ScalarKind::AbstractFloat, VectorSize::Bi) => {
                    Self::Vec2
                }
                (naga::ScalarKind::Float | naga::ScalarKind::AbstractFloat, VectorSize::Tri) => {
                    Self::Vec3
                }
                (naga::ScalarKind::Float | naga::ScalarKind::AbstractFloat, VectorSize::Quad) => {
                    Self::Vec4
                }
                (naga::ScalarKind::Sint | naga::ScalarKind::AbstractInt, VectorSize::Bi) => {
                    Self::IVec2
                }
                (naga::ScalarKind::Sint | naga::ScalarKind::AbstractInt, VectorSize::Tri) => {
                    Self::IVec3
                }
                (naga::ScalarKind::Sint | naga::ScalarKind::AbstractInt, VectorSize::Quad) => {
                    Self::IVec4
                }
                (naga::ScalarKind::Uint, VectorSize::Bi) => Self::UVec2,
                (naga::ScalarKind::Uint, VectorSize::Tri) => Self::UVec3,
                (naga::ScalarKind::Uint, VectorSize::Quad) => Self::UVec4,
                (naga::ScalarKind::Bool, VectorSize::Bi) => Self::BVec2,
                (naga::ScalarKind::Bool, VectorSize::Tri) => Self::BVec3,
                (naga::ScalarKind::Bool, VectorSize::Quad) => Self::BVec4,
            },
            TypeInner::Matrix { columns, .. } => match columns {
                VectorSize::Bi => Self::Mat2,
                VectorSize::Tri => Self::Mat3,
                VectorSize::Quad => Self::Mat4,
            },
            TypeInner::Array {
                base,
                size: naga::ArraySize::Constant(length),
                ..
            } => {
                let length = length.get();
                match &module.types[*base].inner {
                    TypeInner::Scalar(scalar) => match scalar.kind {
                        naga::ScalarKind::Float | naga::ScalarKind::AbstractFloat => {
                            Self::FloatArray {
                                components: 1,
                                length,
                            }
                        }
                        naga::ScalarKind::Sint | naga::ScalarKind::AbstractInt => Self::IntArray {
                            components: 1,
                            length,
                        },
                        naga::ScalarKind::Uint => Self::UIntArray {
                            components: 1,
                            length,
                        },
                        naga::ScalarKind::Bool => Self::BoolArray {
                            components: 1,
                            length,
                        },
                    },
                    TypeInner::Vector { size, scalar } => {
                        let components = match size {
                            VectorSize::Bi => 2,
                            VectorSize::Tri => 3,
                            VectorSize::Quad => 4,
                        };
                        match scalar.kind {
                            naga::ScalarKind::Float | naga::ScalarKind::AbstractFloat => {
                                Self::FloatArray { components, length }
                            }
                            naga::ScalarKind::Sint | naga::ScalarKind::AbstractInt => {
                                Self::IntArray { components, length }
                            }
                            naga::ScalarKind::Uint => Self::UIntArray { components, length },
                            naga::ScalarKind::Bool => Self::BoolArray { components, length },
                        }
                    }
                    TypeInner::Matrix { columns, rows, .. } => {
                        let columns = vector_len(*columns);
                        let rows = vector_len(*rows);
                        if columns != rows {
                            return None;
                        }
                        Self::MatrixArray {
                            components: (columns * rows) as u8,
                            length,
                        }
                    }
                    _ => return None,
                }
            }
            TypeInner::Image { .. } | TypeInner::Sampler { .. } => Self::Sampler,
            _ => return None,
        })
    }

    /// Number of scalar components in one reflected value.
    pub const fn component_count(self) -> usize {
        match self {
            Self::Float | Self::Int | Self::UInt | Self::Bool | Self::Sampler => 1,
            Self::Vec2 | Self::IVec2 | Self::UVec2 | Self::BVec2 => 2,
            Self::Vec3 | Self::IVec3 | Self::UVec3 | Self::BVec3 => 3,
            Self::Vec4 | Self::IVec4 | Self::UVec4 | Self::BVec4 | Self::Mat2 => 4,
            Self::Mat3 => 9,
            Self::Mat4 => 16,
            Self::MatrixArray { components, length }
            | Self::FloatArray { components, length }
            | Self::IntArray { components, length }
            | Self::UIntArray { components, length }
            | Self::BoolArray { components, length } => components as usize * length as usize,
        }
    }

    /// Number of elements when this reflected type is a fixed-length array.
    pub const fn array_length(self) -> Option<u32> {
        match self {
            Self::FloatArray { length, .. }
            | Self::IntArray { length, .. }
            | Self::UIntArray { length, .. }
            | Self::BoolArray { length, .. }
            | Self::MatrixArray { length, .. } => Some(length),
            _ => None,
        }
    }

    const fn component_slot(components: u8) -> u32 {
        match components {
            1 => 0,
            2 => 1,
            3 => 2,
            _ => 3,
        }
    }

    /// Compact numeric tag used by the WebGL binding reflection table.
    pub const fn code(self) -> u32 {
        match self {
            Self::Float => 0,
            Self::Vec2 => 1,
            Self::Vec3 => 2,
            Self::Vec4 => 3,
            Self::Int => 4,
            Self::IVec2 => 5,
            Self::IVec3 => 6,
            Self::IVec4 => 7,
            Self::Bool => 8,
            Self::BVec2 => 9,
            Self::BVec3 => 10,
            Self::BVec4 => 11,
            Self::UInt => 12,
            Self::UVec2 => 13,
            Self::UVec3 => 14,
            Self::UVec4 => 15,
            Self::Mat2 => 16,
            Self::Mat3 => 17,
            Self::Mat4 => 18,
            Self::MatrixArray { components, length } => {
                let base = match components {
                    4 => 16,
                    9 => 17,
                    _ => 18,
                };
                (length << 8) | base
            }
            Self::Sampler => 19,
            Self::FloatArray { components, length } => {
                (length << 8) | Self::component_slot(components)
            }
            Self::IntArray { components, length } => {
                (length << 8) | (4 + Self::component_slot(components))
            }
            Self::BoolArray { components, length } => {
                (length << 8) | (8 + Self::component_slot(components))
            }
            Self::UIntArray { components, length } => {
                (length << 8) | (12 + Self::component_slot(components))
            }
        }
    }

    fn accepts(self, value: &UniformValue) -> bool {
        match value {
            UniformValue::Float(_) | UniformValue::Int(_) => {
                matches!(
                    self,
                    Self::Float | Self::Int | Self::UInt | Self::Bool | Self::Sampler
                )
            }
            UniformValue::FloatVector(values) => {
                matches!(self, Self::Sampler)
                    || matches!(
                        self,
                        Self::Vec2
                            | Self::Vec3
                            | Self::Vec4
                            | Self::FloatArray { .. }
                            | Self::MatrixArray { .. }
                    ) && values.len() == self.component_count()
            }
            UniformValue::IntVector(values) => {
                matches!(self, Self::Sampler)
                    || matches!(
                        self,
                        Self::IVec2
                            | Self::IVec3
                            | Self::IVec4
                            | Self::UVec2
                            | Self::UVec3
                            | Self::UVec4
                            | Self::BVec2
                            | Self::BVec3
                            | Self::BVec4
                            | Self::IntArray { .. }
                            | Self::UIntArray { .. }
                            | Self::BoolArray { .. }
                    ) && values.len() == self.component_count()
            }
            UniformValue::Matrix {
                columns,
                rows,
                values,
            } => {
                let expected = match self {
                    Self::Mat2 => (2, 2),
                    Self::Mat3 => (3, 3),
                    Self::Mat4 => (4, 4),
                    _ => return false,
                };
                *columns == expected.0
                    && *rows == expected.1
                    && values.len() == expected.0 * expected.1
            }
        }
    }
}

/// One active vertex attribute exposed by reflection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttributeInfo {
    /// GLSL attribute name.
    pub name: String,
    /// Location returned by `getAttribLocation` and used by `vertexAttribPointer`.
    pub location: u32,
    /// Component type and arity.
    pub kind: UniformType,
}

/// One named uniform shared across the linked stages.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UniformInfo {
    /// GLSL uniform name.
    pub name: String,
    /// Component type and arity.
    pub kind: UniformType,
}

/// Result of executing a vertex shader once.
#[derive(Clone, Debug, PartialEq)]
pub struct VertexOutput {
    /// Clip-space `(x, y, z, w)` written to `gl_Position`.
    pub clip_position: [f32; 4],
    /// Named vertex outputs (`varying` values) as flat numeric components.
    pub varyings: Vec<(String, Vec<f32>)>,
}

/// Reusable fragment execution state for many pixels sharing one program and texture set.
///
/// The session keeps uniform globals, call-frame scratch buffers and the runtime dispatcher
/// alive across pixels so drawing a triangle does not allocate a complete interpreter state
/// for every fragment.
pub struct FragmentExecutor<'a> {
    program: &'a Program,
    backend: FragmentBackend<'a>,
}

enum FragmentBackend<'a> {
    Interpreter(Runtime<'a>),
    Compiled(VmExecutor<'a>),
}

impl FragmentExecutor<'_> {
    /// Whether this executor must receive explicit varying derivatives.
    pub const fn uses_derivatives(&self) -> bool {
        self.program.uses_fragment_derivatives()
    }

    /// Executes one fragment with interpolated varying inputs and returns non-premultiplied
    /// linear RGBA, or `None` for `discard`.
    pub fn execute(
        &mut self,
        inputs: &HashMap<String, Vec<f32>>,
        frag_coord: [f32; 4],
    ) -> Result<Option<[f32; 4]>, ShaderError> {
        self.execute_with_derivatives(inputs, &HashMap::new(), &HashMap::new(), frag_coord)
    }

    /// Executes one fragment with explicit screen-space derivatives for its interpolated
    /// varying inputs. Derivative expressions in helper functions use these vectors to
    /// evaluate `dFdx`, `dFdy` and `fwidth` with finite screen-space semantics.
    pub fn execute_with_derivatives(
        &mut self,
        inputs: &HashMap<String, Vec<f32>>,
        horizontal_input_derivatives: &HashMap<String, Vec<f32>>,
        vertical_input_derivatives: &HashMap<String, Vec<f32>>,
        frag_coord: [f32; 4],
    ) -> Result<Option<[f32; 4]>, ShaderError> {
        let _ = frag_coord;
        let args = fragment_arguments(&self.program.fragment, inputs)?;
        let derivatives = fragment_argument_derivatives(
            &self.program.fragment,
            horizontal_input_derivatives,
            vertical_input_derivatives,
        )?;
        let output = match &mut self.backend {
            FragmentBackend::Interpreter(runtime) => run_entry_with_derivatives(
                runtime,
                &self.program.fragment.module,
                args.into_vec(),
                derivatives,
            )?,
            FragmentBackend::Compiled(executor) => {
                let module = &self.program.fragment.module;
                let plan = self.program.fragment_plan.as_ref().ok_or_else(|| {
                    ShaderError::Runtime("fragment plan is unavailable".to_owned())
                })?;
                executor.run_entry(module, plan, module.functions.len(), &args)?
            }
        };
        let entry = &self.program.fragment.module.entry_points[0];
        fragment_color(&self.program.fragment, entry, output)
    }
}

/// A compiled GLSL stage. Compilation retains a fully typed Naga IR module.
pub struct Shader {
    pub(crate) stage: ShaderStage,
    pub(crate) module: naga::Module,
}

impl Shader {
    /// Lifts, preprocesses and compiles one GLSL ES 1.00 shader source.
    pub fn compile(stage: ShaderStage, source: &str) -> Result<Self, ShaderError> {
        let source = source.to_owned();
        std::thread::Builder::new()
            .name("renderweave-glsl-compile".to_owned())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || Self::compile_on_current_thread(stage, &source))
            .map_err(|error| {
                ShaderError::Compile(format!("could not start shader compiler: {error}"))
            })?
            .join()
            .map_err(|_| ShaderError::Compile("shader compiler thread panicked".to_owned()))?
    }

    fn compile_on_current_thread(stage: ShaderStage, source: &str) -> Result<Self, ShaderError> {
        let lifted = legacy_glsl_to_vulkan(stage, source);
        let naga_stage = match stage {
            ShaderStage::Vertex => NagaStage::Vertex,
            ShaderStage::Fragment => NagaStage::Fragment,
        };
        let mut frontend = Frontend::default();
        let module = frontend
            .parse(&Options::from(naga_stage), &lifted)
            .map_err(|errors| {
                let messages = errors
                    .errors
                    .iter()
                    .map(|error| {
                        let location = error.location(&lifted);
                        let snippet = location.as_ref().and_then(|location| {
                            let start = usize::try_from(location.offset).ok()?;
                            let end = start.checked_add(usize::try_from(location.length).ok()?)?;
                            lifted.get(start..end)
                        });
                        format!(
                            "{} at {}:{} near {:?}",
                            error.kind,
                            location.as_ref().map_or(0, |location| location.line_number),
                            location
                                .as_ref()
                                .map_or(0, |location| location.line_position),
                            snippet.unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                ShaderError::Compile(messages)
            })?;
        if module.entry_points.is_empty() {
            return Err(ShaderError::Compile("shader has no entry point".to_owned()));
        }
        Ok(Self { stage, module })
    }
}

/// A linked vertex/fragment program with reflection, uniform storage and CPU execution.
pub struct Program {
    pub(crate) vertex: Shader,
    pub(crate) fragment: Shader,
    attributes: Vec<AttributeInfo>,
    uniforms: Vec<UniformInfo>,
    uniform_values: Vec<Option<UniformValue>>,
    fragment_plan: Option<CompiledProgram>,
    fragment_derivatives: bool,
    #[cfg(feature = "gpu")]
    pub(crate) gpu_pipeline: OnceLock<Option<Arc<crate::gpu::GpuPipeline>>>,
}

impl Clone for Program {
    fn clone(&self) -> Self {
        Self {
            vertex: self.vertex.clone_for_link(),
            fragment: self.fragment.clone_for_link(),
            attributes: self.attributes.clone(),
            uniforms: self.uniforms.clone(),
            uniform_values: self.uniform_values.clone(),
            fragment_plan: self.fragment_plan.clone(),
            fragment_derivatives: self.fragment_derivatives,
            #[cfg(feature = "gpu")]
            gpu_pipeline: OnceLock::new(),
        }
    }
}

impl Program {
    /// Captures CPU uniforms and shader modules for deferred software edge replay.
    #[doc(hidden)]
    #[must_use]
    pub fn replay_snapshot(&self) -> Self {
        self.clone()
    }
}

/// Maps compiler-private lowered sampler bindings back to the WebGL array element name.
pub(crate) fn reflected_uniform_name(name: &str) -> String {
    name.strip_prefix("__rw_sa_")
        .and_then(|remainder| remainder.rsplit_once('_'))
        .and_then(|(original, index)| {
            index
                .parse::<usize>()
                .ok()
                .map(|index| format!("{original}[{index}]"))
        })
        .unwrap_or_else(|| name.to_owned())
}

fn collect_uniform_leaves(
    module: &naga::Module,
    ty: naga::Handle<naga::Type>,
    prefix: &str,
    output: &mut Vec<(String, UniformType)>,
) -> bool {
    if let Some(kind) = UniformType::from_naga(module, ty) {
        output.push((prefix.to_owned(), kind));
        return true;
    }
    match &module.types[ty].inner {
        TypeInner::Struct { members, .. } => {
            for member in members {
                let Some(name) = member.name.as_deref() else {
                    return false;
                };
                let leaf = format!("{prefix}.{name}");
                if !collect_uniform_leaves(module, member.ty, &leaf, output) {
                    return false;
                }
            }
            true
        }
        TypeInner::Array {
            base,
            size: naga::ArraySize::Constant(length),
            ..
        } if UniformType::from_naga(module, *base).is_none() => {
            for index in 0..length.get() {
                let leaf = format!("{prefix}[{index}]");
                if !collect_uniform_leaves(module, *base, &leaf, output) {
                    return false;
                }
            }
            true
        }
        _ => false,
    }
}

impl Program {
    /// Links a compiled vertex and fragment shader. `binding_overrides` mirrors prior
    /// `bindAttribLocation` calls and maps attribute names to explicit locations.
    #[allow(clippy::too_many_lines)]
    pub fn link(
        vertex: &Shader,
        fragment: &Shader,
        binding_overrides: &[(String, u32)],
    ) -> Result<Self, ShaderError> {
        if vertex.stage != ShaderStage::Vertex || fragment.stage != ShaderStage::Fragment {
            return Err(ShaderError::Link(
                "linkProgram requires one vertex and one fragment shader".to_owned(),
            ));
        }
        let mut attributes = Vec::new();
        let entry = &vertex.module.entry_points[0];
        let mut next_location = 0_u32;
        for argument in &entry.function.arguments {
            let Some(name) = argument.name.clone() else {
                continue;
            };
            let kind = UniformType::from_naga(&vertex.module, argument.ty).ok_or_else(|| {
                ShaderError::Link(format!("unsupported attribute type for '{name}'"))
            })?;
            let location = binding_overrides
                .iter()
                .rev()
                .find(|(binding, _)| binding == &name)
                .map_or_else(
                    || {
                        let location = next_location;
                        next_location = next_location.saturating_add(1);
                        location
                    },
                    |(_, location)| *location,
                );
            attributes.push(AttributeInfo {
                name,
                location,
                kind,
            });
        }
        attributes.sort_by_key(|attribute| attribute.location);

        let mut uniforms: Vec<UniformInfo> = Vec::new();
        for shader in [&vertex, &fragment] {
            for (_, global) in shader.module.global_variables.iter() {
                let is_sampled_texture = global.space == AddressSpace::Handle
                    && matches!(
                        shader.module.types[global.ty].inner,
                        TypeInner::Image { .. }
                    );
                if global.space != AddressSpace::Uniform && !is_sampled_texture {
                    continue;
                }
                let Some(name) = global.name.clone() else {
                    continue;
                };
                if name.ends_with("__rw_sampler") {
                    continue;
                }
                let mut leaves = Vec::new();
                if !collect_uniform_leaves(&shader.module, global.ty, &name, &mut leaves) {
                    continue;
                }
                for (leaf_name, kind) in leaves {
                    let leaf_name = reflected_uniform_name(&leaf_name);
                    if let Some(existing) =
                        uniforms.iter().find(|uniform| uniform.name == leaf_name)
                    {
                        if existing.kind != kind {
                            return Err(ShaderError::Link(format!(
                                "uniform '{leaf_name}' has different types in vertex and fragment stages"
                            )));
                        }
                    } else {
                        uniforms.push(UniformInfo {
                            name: leaf_name,
                            kind,
                        });
                    }
                }
            }
        }
        let uniform_values = vec![None; uniforms.len()];
        let fragment = fragment.clone_for_link();
        let fragment_uses_opaque_parameters =
            fragment.module.functions.iter().any(|(_, function)| {
                function.arguments.iter().any(|argument| {
                    matches!(
                        fragment.module.types[argument.ty].inner,
                        TypeInner::Image { .. } | TypeInner::Sampler { .. }
                    )
                })
            });
        let fragment_plan = if fragment_uses_opaque_parameters {
            None
        } else {
            crate::vm::compile(&fragment.module, &fragment.module.entry_points[0].function)
        };
        let fragment_derivatives = fragment.module.functions.iter().any(|(_, function)| {
            function
                .expressions
                .iter()
                .any(|(_, expression)| matches!(expression, Expression::Derivative { .. }))
        });
        Ok(Self {
            vertex: vertex.clone_for_link(),
            fragment,
            attributes,
            uniforms,
            uniform_values,
            fragment_plan,
            fragment_derivatives,
            #[cfg(feature = "gpu")]
            gpu_pipeline: OnceLock::new(),
        })
    }

    /// Reflected vertex attributes ordered by their assigned location.
    pub fn attributes(&self) -> &[AttributeInfo] {
        &self.attributes
    }

    /// Reflected program uniforms ordered by their stable location index.
    pub fn uniforms(&self) -> &[UniformInfo] {
        &self.uniforms
    }

    /// Whether fragment draws use the compiled straight-line execution plan.
    ///
    /// A `false` result means the linked fragment stage retains the complete tree-walking
    /// interpreter, for example because it contains control flow or dynamic pointer access.
    pub const fn uses_compiled_fragment_path(&self) -> bool {
        self.fragment_plan.is_some()
    }

    /// Whether the fragment shader contains `dFdx`, `dFdy` or `fwidth` expressions.
    pub const fn uses_fragment_derivatives(&self) -> bool {
        self.fragment_derivatives
    }

    /// Stable location index for `name`, or `None` when no such uniform was declared.
    pub fn uniform_index(&self, name: &str) -> Option<usize> {
        self.uniforms
            .iter()
            .position(|uniform| uniform.name == name)
    }

    /// Attribute location assigned at link time.
    pub fn attribute_location(&self, name: &str) -> Option<u32> {
        self.attributes
            .iter()
            .find(|attribute| attribute.name == name)
            .map(|attribute| attribute.location)
    }

    /// Stores a typed uniform value at a stable location returned by [`Self::uniform_index`].
    pub fn set_uniform(&mut self, index: usize, value: UniformValue) -> Result<(), ShaderError> {
        let Some(uniform) = self.uniforms.get(index) else {
            return Err(ShaderError::Runtime(format!(
                "uniform location {index} is out of range"
            )));
        };
        if !uniform.kind.accepts(&value) {
            return Err(ShaderError::Runtime(format!(
                "uniform '{}' expects {:?}, received {value:?}",
                uniform.name, uniform.kind
            )));
        }
        self.uniform_values[index] = Some(value);
        Ok(())
    }

    pub(crate) fn uniform_value(&self, name: &str) -> Option<&UniformValue> {
        let index = self.uniform_index(name)?;
        self.uniform_values[index].as_ref()
    }

    pub(crate) fn uniform_value_tree(
        &self,
        module: &naga::Module,
        ty: naga::Handle<naga::Type>,
        prefix: &str,
    ) -> Option<Value> {
        if let Some(value) = self.uniform_value(prefix) {
            return Value::from_uniform(module, ty, value);
        }
        if UniformType::from_naga(module, ty).is_some() {
            return Some(Value::zero(module, ty));
        }
        match &module.types[ty].inner {
            TypeInner::Struct { members, .. } => Some(Value::Struct(
                members
                    .iter()
                    .map(|member| {
                        let name = member.name.as_deref()?;
                        self.uniform_value_tree(module, member.ty, &format!("{prefix}.{name}"))
                    })
                    .collect::<Option<Vec<_>>>()?,
            )),
            TypeInner::Array {
                base,
                size: naga::ArraySize::Constant(length),
                ..
            } if self.uniform_value(prefix).is_none() => Some(Value::Array(
                (0..length.get())
                    .map(|index| {
                        self.uniform_value_tree(module, *base, &format!("{prefix}[{index}]"))
                    })
                    .collect::<Option<Vec<_>>>()?,
            )),
            _ => None,
        }
    }

    /// Current texture-unit assignments for reflected sampler uniforms.
    pub fn sampler_units(&self) -> Vec<(String, u32)> {
        self.uniforms
            .iter()
            .zip(&self.uniform_values)
            .filter(|(uniform, _)| uniform.kind == UniformType::Sampler)
            .filter_map(|(uniform, value)| match value {
                Some(UniformValue::Int(unit)) => u32::try_from(*unit)
                    .ok()
                    .map(|unit| (uniform.name.clone(), unit)),
                _ => None,
            })
            .collect()
    }

    /// Executes the vertex shader and returns clip position plus named varying outputs.
    pub fn execute_vertex_output(
        &self,
        attributes: &HashMap<String, Vec<f32>>,
    ) -> Result<VertexOutput, ShaderError> {
        let entry = &self.vertex.module.entry_points[0];
        let mut args = Vec::with_capacity(entry.function.arguments.len());
        for argument in &entry.function.arguments {
            let name = argument.name.as_deref().unwrap_or_default();
            let values = if let Some(values) = attributes.get(name) {
                values.clone()
            } else {
                zero_components(&self.vertex.module, argument.ty)
            };
            args.push(vector_argument(&self.vertex.module, argument.ty, &values)?);
        }
        let textures = HashMap::<u32, Texture2D<'_>>::new();
        let output = execute_entry(self, &self.vertex, args, &textures)?.ok_or_else(|| {
            ShaderError::Runtime("vertex shader terminated without an output".to_owned())
        })?;
        let fields = entry_result_fields(&self.vertex.module, &entry.function, output);
        let mut position = None;
        let mut varyings = Vec::new();
        for (name, value) in fields {
            if name.as_deref() == Some("gl_Position") || position.is_none() && name.is_none() {
                position = Some(value);
            } else if let Some(name) = name
                && let Some(values) = value.as_vector()
            {
                varyings.push((name, values));
            }
        }
        let position = position.ok_or_else(|| {
            ShaderError::Runtime("vertex shader produced no gl_Position".to_owned())
        })?;
        let position = position.as_vector().ok_or_else(|| {
            ShaderError::Runtime("gl_Position is not a floating-point vector".to_owned())
        })?;
        if position.len() != 4 {
            return Err(ShaderError::Runtime(format!(
                "gl_Position has {} components, expected 4",
                position.len()
            )));
        }
        Ok(VertexOutput {
            clip_position: [position[0], position[1], position[2], position[3]],
            varyings,
        })
    }

    /// Executes the vertex shader for one vertex and returns clip-space `(x, y, z, w)`.
    pub fn execute_vertex(
        &self,
        attributes: &HashMap<String, Vec<f32>>,
    ) -> Result<[f32; 4], ShaderError> {
        Ok(self.execute_vertex_output(attributes)?.clip_position)
    }

    /// Executes the fragment shader. `Ok(None)` represents `discard`; otherwise the result
    /// is non-premultiplied RGBA in the shader's linear output space.
    pub fn execute_fragment(&self, frag_coord: [f32; 4]) -> Result<Option<[f32; 4]>, ShaderError> {
        let inputs = HashMap::new();
        let textures = HashMap::new();
        self.execute_fragment_with_inputs(&inputs, &textures, frag_coord)
    }

    /// Executes the fragment shader with interpolated `varying` inputs and bound textures.
    pub fn execute_fragment_with_inputs(
        &self,
        inputs: &HashMap<String, Vec<f32>>,
        textures: &HashMap<u32, Texture2D<'_>>,
        frag_coord: [f32; 4],
    ) -> Result<Option<[f32; 4]>, ShaderError> {
        let mut executor = self.fragment_executor(textures)?;
        executor.execute(inputs, frag_coord)
    }

    /// Creates reusable execution state for a batch of fragments sharing this program and
    /// its currently bound textures.
    pub fn fragment_executor<'a>(
        &'a self,
        textures: &'a HashMap<u32, Texture2D<'a>>,
    ) -> Result<FragmentExecutor<'a>, ShaderError> {
        let runtime = create_runtime(self, &self.fragment, textures)?;
        let backend = if self.fragment_plan.is_some() {
            if std::env::var_os("RW_GLSL_TRACE").is_some() {
                eprintln!("GLSL fragment backend=compiled");
            }
            FragmentBackend::Compiled(VmExecutor::new(
                runtime,
                self.fragment.module.functions.len() + 1,
            ))
        } else {
            if std::env::var_os("RW_GLSL_TRACE").is_some() {
                eprintln!("GLSL fragment backend=interpreter");
            }
            FragmentBackend::Interpreter(runtime)
        };
        Ok(FragmentExecutor {
            program: self,
            backend,
        })
    }
}

impl Shader {
    fn clone_for_link(&self) -> Self {
        // A linked program owns its typed modules. Naga modules are cloneable plain arenas;
        // this also keeps WebGL shader deletion independent from linked program lifetime.
        Self {
            stage: self.stage,
            module: self.module.clone(),
        }
    }
}

fn zero_components(module: &naga::Module, ty: naga::Handle<naga::Type>) -> Vec<f32> {
    let count = match &module.types[ty].inner {
        TypeInner::Vector { size, .. } => vector_len(*size),
        TypeInner::Matrix { columns, rows, .. } => vector_len(*columns) * vector_len(*rows),
        _ => 1,
    };
    vec![0.0; count]
}

fn fragment_arguments(
    shader: &Shader,
    inputs: &HashMap<String, Vec<f32>>,
) -> Result<SmallVec<[Value; 4]>, ShaderError> {
    let entry = &shader.module.entry_points[0];
    let mut args = SmallVec::with_capacity(entry.function.arguments.len());
    for argument in &entry.function.arguments {
        let name = argument.name.as_deref().unwrap_or_default();
        let value = if let Some(values) = inputs.get(name) {
            vector_argument(&shader.module, argument.ty, values)?
        } else {
            let values = zero_components(&shader.module, argument.ty);
            vector_argument(&shader.module, argument.ty, &values)?
        };
        args.push(value);
    }
    Ok(args)
}

fn fragment_argument_derivatives(
    shader: &Shader,
    horizontal_input_derivatives: &HashMap<String, Vec<f32>>,
    vertical_input_derivatives: &HashMap<String, Vec<f32>>,
) -> Result<Vec<(Value, Value)>, ShaderError> {
    let entry = &shader.module.entry_points[0];
    let mut derivatives = Vec::with_capacity(entry.function.arguments.len());
    for argument in &entry.function.arguments {
        let name = argument.name.as_deref().unwrap_or_default();
        let zero = zero_components(&shader.module, argument.ty);
        let dx = vector_argument(
            &shader.module,
            argument.ty,
            horizontal_input_derivatives
                .get(name)
                .map_or(&zero, Vec::as_slice),
        )?;
        let dy = vector_argument(
            &shader.module,
            argument.ty,
            vertical_input_derivatives
                .get(name)
                .map_or(&zero, Vec::as_slice),
        )?;
        derivatives.push((dx, dy));
    }
    Ok(derivatives)
}

fn fragment_color(
    shader: &Shader,
    entry: &naga::EntryPoint,
    output: Option<Value>,
) -> Result<Option<[f32; 4]>, ShaderError> {
    let Some(output) = output else {
        return Ok(None);
    };
    let fields = entry_result_fields(&shader.module, &entry.function, output);
    // GLSL ES 1.00 is lowered to the internal `__rw_fragColor` output. ES 3.00
    // shaders declare their own location-zero output (Three.js calls it
    // `pc_fragColor`), so accept that single output under its reflected name.
    let position = fields
        .iter()
        .position(|(name, _)| name.as_deref() == Some("__rw_fragColor"))
        .or_else(|| (!fields.is_empty()).then_some(0))
        .ok_or_else(|| ShaderError::Runtime("fragment shader produced no color".to_owned()))?;
    let color = fields
        .into_iter()
        .nth(position)
        .map(|(_, value)| value)
        .ok_or_else(|| ShaderError::Runtime("fragment shader produced no color".to_owned()))?;
    let color = color.as_vector().ok_or_else(|| {
        ShaderError::Runtime("fragment color is not a floating-point vector".to_owned())
    })?;
    if color.len() != 4 {
        return Err(ShaderError::Runtime(format!(
            "fragment color has {} components, expected 4",
            color.len()
        )));
    }
    Ok(Some([color[0], color[1], color[2], color[3]]))
}

fn vector_argument(
    module: &naga::Module,
    ty: naga::Handle<naga::Type>,
    values: &[f32],
) -> Result<Value, ShaderError> {
    match &module.types[ty].inner {
        TypeInner::Scalar(scalar) => {
            let value = values.first().copied().unwrap_or(0.0);
            Ok(Value::Scalar(
                crate::value::ScalarValue::Float(value).convert(*scalar),
            ))
        }
        TypeInner::Vector { size, scalar } => {
            let length = vector_len(*size);
            if values.len() < length {
                return Err(ShaderError::Runtime(format!(
                    "attribute/input has {} components, expected {length}",
                    values.len()
                )));
            }
            Ok(Value::Vector(
                values[..length]
                    .iter()
                    .map(|value| crate::value::ScalarValue::Float(*value).convert(*scalar))
                    .collect(),
            ))
        }
        _ => Err(ShaderError::Runtime(
            "stage input type is not scalar or vector".to_owned(),
        )),
    }
}

fn entry_result_fields(
    module: &naga::Module,
    function: &naga::Function,
    output: Value,
) -> Vec<(Option<String>, Value)> {
    let Value::Struct(fields) = output else {
        return vec![(None, output)];
    };
    let members =
        function
            .result
            .as_ref()
            .and_then(|result| match &module.types[result.ty].inner {
                TypeInner::Struct { members, .. } => Some(members.as_slice()),
                _ => None,
            });
    if let Some(members) = members {
        fields
            .into_iter()
            .enumerate()
            .map(|(index, value)| {
                (
                    members.get(index).and_then(|member| member.name.clone()),
                    value,
                )
            })
            .collect()
    } else {
        fields.into_iter().map(|value| (None, value)).collect()
    }
}
