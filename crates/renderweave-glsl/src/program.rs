use std::collections::HashMap;

use naga::front::glsl::{Frontend, Options};
use naga::{AddressSpace, ShaderStage as NagaStage, TypeInner, VectorSize};
use thiserror::Error;

use crate::interpreter::{execute_entry, extract_named_value};
use crate::translate::legacy_glsl_to_vulkan;
use crate::value::{UniformValue, Value, vector_len};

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
    /// A sampled texture (currently reflected, sampling is added with the texture stage).
    Sampler,
}

impl UniformType {
    fn from_naga(inner: &TypeInner) -> Option<Self> {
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
            Self::Sampler => 19,
        }
    }

    fn accepts(self, value: &UniformValue) -> bool {
        match value {
            UniformValue::Float(_) | UniformValue::Int(_) => {
                matches!(self, Self::Float | Self::Int | Self::UInt | Self::Bool)
            }
            UniformValue::FloatVector(values) => {
                matches!(self, Self::Sampler)
                    || (!matches!(
                        self,
                        Self::Mat2
                            | Self::Mat3
                            | Self::Mat4
                            | Self::Float
                            | Self::Int
                            | Self::UInt
                            | Self::Bool
                            | Self::Sampler
                    ) && values.len() == self.component_count())
            }
            UniformValue::IntVector(values) => {
                matches!(self, Self::Sampler)
                    || (!matches!(
                        self,
                        Self::Mat2
                            | Self::Mat3
                            | Self::Mat4
                            | Self::Float
                            | Self::Int
                            | Self::UInt
                            | Self::Bool
                            | Self::Sampler
                    ) && values.len() == self.component_count())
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

/// A compiled GLSL stage. Compilation retains a fully typed Naga IR module.
pub struct Shader {
    pub(crate) stage: ShaderStage,
    pub(crate) module: naga::Module,
}

impl Shader {
    /// Lifts, preprocesses and compiles one GLSL ES 1.00 shader source.
    pub fn compile(stage: ShaderStage, source: &str) -> Result<Self, ShaderError> {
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
                    .map(|error| format!("{error:?}"))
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
}

impl Program {
    /// Links a compiled vertex and fragment shader. `binding_overrides` mirrors prior
    /// `bindAttribLocation` calls and maps attribute names to explicit locations.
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
            let kind = UniformType::from_naga(&vertex.module.types[argument.ty].inner).ok_or_else(
                || ShaderError::Link(format!("unsupported attribute type for '{name}'")),
            )?;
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
                if global.space != AddressSpace::Uniform {
                    continue;
                }
                let Some(name) = global.name.clone() else {
                    continue;
                };
                let Some(kind) = UniformType::from_naga(&shader.module.types[global.ty].inner)
                else {
                    continue;
                };
                if let Some(existing) = uniforms.iter().find(|uniform| uniform.name == name) {
                    if existing.kind != kind {
                        return Err(ShaderError::Link(format!(
                            "uniform '{name}' has different types in vertex and fragment stages"
                        )));
                    }
                } else {
                    uniforms.push(UniformInfo { name, kind });
                }
            }
        }
        let uniform_values = vec![None; uniforms.len()];
        Ok(Self {
            vertex: vertex.clone_for_link(),
            fragment: fragment.clone_for_link(),
            attributes,
            uniforms,
            uniform_values,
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

    /// Executes the vertex shader for one vertex and returns clip-space `(x, y, z, w)`.
    pub fn execute_vertex(
        &self,
        attributes: &HashMap<String, Vec<f32>>,
    ) -> Result<[f32; 4], ShaderError> {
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
        let output = execute_entry(self, &self.vertex, args)?;
        let position = extract_named_value(&self.vertex.module, output.as_ref(), "gl_Position")
            .or(output)
            .ok_or_else(|| {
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
        Ok([position[0], position[1], position[2], position[3]])
    }

    /// Executes the fragment shader. `Ok(None)` represents `discard`; otherwise the result
    /// is non-premultiplied RGBA in the shader's linear output space.
    pub fn execute_fragment(&self, frag_coord: [f32; 4]) -> Result<Option<[f32; 4]>, ShaderError> {
        let entry = &self.fragment.module.entry_points[0];
        let mut args = Vec::with_capacity(entry.function.arguments.len());
        for argument in &entry.function.arguments {
            let values = zero_components(&self.fragment.module, argument.ty);
            args.push(vector_argument(
                &self.fragment.module,
                argument.ty,
                &values,
            )?);
        }
        let output = execute_entry(self, &self.fragment, args)?;
        let Some(output) = output else {
            return Ok(None);
        };
        let color = extract_named_value(&self.fragment.module, Some(&output), "__rw_fragColor")
            .or(Some(output))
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
        let _ = frag_coord;
        Ok(Some([color[0], color[1], color[2], color[3]]))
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
