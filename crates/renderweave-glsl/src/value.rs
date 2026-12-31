use naga::{Literal, Scalar, ScalarKind, TypeInner, VectorSize};
use smallvec::SmallVec;

/// A value uploaded through a WebGL uniform setter.
#[derive(Clone, Debug, PartialEq)]
pub enum UniformValue {
    /// Floating-point scalar (`uniform1f`) or boolean encoded as zero/non-zero (`uniform1i`).
    Float(f32),
    /// Signed integer scalar (`uniform1i`).
    Int(i32),
    /// Floating-point vector (`uniformNf` / `uniformNfv`).
    FloatVector(Vec<f32>),
    /// Signed integer vector (`uniformNiv`).
    IntVector(Vec<i32>),
    /// Column-major floating-point matrix (`uniformMatrixNfv`).
    Matrix {
        /// Column count.
        columns: usize,
        /// Row count.
        rows: usize,
        /// Column-major components.
        values: Vec<f32>,
    },
}

/// Borrowed RGBA8 texture view supplied to fragment sampling for one draw call.
#[derive(Clone, Copy, Debug)]
pub struct Texture2D<'a> {
    /// Base-level texture width in texels.
    pub width: u32,
    /// Base-level texture height in texels.
    pub height: u32,
    /// Straight-alpha RGBA8 texels, row-major from the bottom texture row.
    pub pixels: &'a [u8],
    /// WebGL `TEXTURE_MIN_FILTER` enum.
    pub min_filter: u32,
    /// WebGL `TEXTURE_MAG_FILTER` enum.
    pub mag_filter: u32,
    /// WebGL `TEXTURE_WRAP_S` enum.
    pub wrap_s: u32,
    /// WebGL `TEXTURE_WRAP_T` enum.
    pub wrap_t: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ScalarValue {
    Float(f32),
    Sint(i32),
    Uint(u32),
    Bool(bool),
}

impl ScalarValue {
    pub(crate) fn as_f32(self) -> f32 {
        match self {
            Self::Float(value) => value,
            Self::Sint(value) => value as f32,
            Self::Uint(value) => value as f32,
            Self::Bool(value) => f32::from(u8::from(value)),
        }
    }

    pub(crate) fn as_i32(self) -> i32 {
        match self {
            Self::Float(value) => value as i32,
            Self::Sint(value) => value,
            Self::Uint(value) => value as i32,
            Self::Bool(value) => i32::from(value),
        }
    }

    pub(crate) fn as_u32(self) -> u32 {
        match self {
            Self::Float(value) => value as u32,
            Self::Sint(value) => value as u32,
            Self::Uint(value) => value,
            Self::Bool(value) => u32::from(value),
        }
    }

    pub(crate) fn as_bool(self) -> bool {
        match self {
            Self::Bool(value) => value,
            other => other.as_f32() != 0.0,
        }
    }

    pub(crate) fn from_literal(literal: Literal) -> Option<Self> {
        Some(match literal {
            Literal::F32(value) => Self::Float(value),
            Literal::F64(value) | Literal::AbstractFloat(value) => Self::Float(value as f32),
            Literal::I32(value) => Self::Sint(value),
            Literal::I64(value) | Literal::AbstractInt(value) => Self::Sint(value as i32),
            Literal::U32(value) => Self::Uint(value),
            Literal::U64(value) => Self::Uint(value as u32),
            Literal::Bool(value) => Self::Bool(value),
            _ => return None,
        })
    }

    pub(crate) fn zero(scalar: Scalar) -> Self {
        match scalar.kind {
            ScalarKind::Float | ScalarKind::AbstractFloat => Self::Float(0.0),
            ScalarKind::Sint | ScalarKind::AbstractInt => Self::Sint(0),
            ScalarKind::Uint => Self::Uint(0),
            ScalarKind::Bool => Self::Bool(false),
        }
    }

    pub(crate) fn convert(self, target: Scalar) -> Self {
        match target.kind {
            ScalarKind::Float | ScalarKind::AbstractFloat => Self::Float(self.as_f32()),
            ScalarKind::Sint | ScalarKind::AbstractInt => Self::Sint(self.as_i32()),
            ScalarKind::Uint => Self::Uint(self.as_u32()),
            ScalarKind::Bool => Self::Bool(self.as_bool()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Scalar(ScalarValue),
    Vector(SmallVec<[ScalarValue; 4]>),
    Matrix {
        columns: usize,
        rows: usize,
        values: SmallVec<[f32; 16]>,
    },
    Struct(Vec<Value>),
    Array(Vec<Value>),
    Pointer(Pointer),
    Opaque,
    Texture(u32),
    Sampler,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pointer {
    pub(crate) storage: Storage,
    pub(crate) path: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Storage {
    Global(usize),
    Local { depth: usize, index: usize },
}

pub(crate) const fn vector_len(size: VectorSize) -> usize {
    size as usize
}

impl Value {
    pub(crate) fn zero(module: &naga::Module, ty: naga::Handle<naga::Type>) -> Self {
        match &module.types[ty].inner {
            TypeInner::Scalar(scalar) => Self::Scalar(ScalarValue::zero(*scalar)),
            TypeInner::Vector { size, scalar } => Self::Vector(SmallVec::from_elem(
                ScalarValue::zero(*scalar),
                vector_len(*size),
            )),
            TypeInner::Matrix {
                columns,
                rows,
                scalar: _,
            } => {
                let columns = vector_len(*columns);
                let rows = vector_len(*rows);
                Self::Matrix {
                    columns,
                    rows,
                    values: SmallVec::from_elem(0.0, columns.saturating_mul(rows)),
                }
            }
            TypeInner::Struct { members, .. } => Self::Struct(
                members
                    .iter()
                    .map(|member| Self::zero(module, member.ty))
                    .collect(),
            ),
            TypeInner::Sampler { .. } => Self::Sampler,
            TypeInner::Array { base, size, .. } => {
                let length = match size {
                    naga::ArraySize::Constant(size) => Some(size.get()),
                    naga::ArraySize::Pending(_) | naga::ArraySize::Dynamic => None,
                };
                Self::Array(
                    std::iter::repeat_with(|| Self::zero(module, *base))
                        .take(length.unwrap_or(0) as usize)
                        .collect(),
                )
            }
            _ => Self::Opaque,
        }
    }

    pub(crate) fn as_scalar(&self) -> Option<ScalarValue> {
        match self {
            Self::Scalar(value) => Some(*value),
            Self::Vector(values) if values.len() == 1 => values.first().copied(),
            _ => None,
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        self.as_scalar().map(ScalarValue::as_bool)
    }

    pub(crate) fn as_vector(&self) -> Option<Vec<f32>> {
        match self {
            Self::Vector(values) => Some(values.iter().map(|value| value.as_f32()).collect()),
            Self::Scalar(value) => Some(vec![value.as_f32()]),
            _ => None,
        }
    }

    pub(crate) fn from_uniform(
        module: &naga::Module,
        ty: naga::Handle<naga::Type>,
        value: &UniformValue,
    ) -> Option<Self> {
        let result = match (&module.types[ty].inner, value) {
            (TypeInner::Image { .. }, UniformValue::Int(unit)) => {
                Self::Texture(u32::try_from(*unit).unwrap_or(0))
            }
            (TypeInner::Sampler { .. }, _) => Self::Sampler,
            (TypeInner::Scalar(scalar), UniformValue::Float(number)) => {
                { ScalarValue::Float(*number).convert(*scalar) }.into()
            }
            (TypeInner::Scalar(scalar), UniformValue::Int(number)) => {
                { ScalarValue::Sint(*number).convert(*scalar) }.into()
            }
            (TypeInner::Vector { size, scalar }, UniformValue::FloatVector(values)) => {
                let length = vector_len(*size);
                if values.len() != length {
                    return None;
                }
                Self::Vector(
                    values
                        .iter()
                        .map(|number| ScalarValue::Float(*number).convert(*scalar))
                        .collect(),
                )
            }
            (TypeInner::Vector { size, scalar }, UniformValue::IntVector(values)) => {
                let length = vector_len(*size);
                if values.len() != length {
                    return None;
                }
                Self::Vector(
                    values
                        .iter()
                        .map(|number| ScalarValue::Sint(*number).convert(*scalar))
                        .collect(),
                )
            }
            (
                TypeInner::Array {
                    base,
                    size: naga::ArraySize::Constant(length),
                    ..
                },
                UniformValue::FloatVector(values),
            ) => {
                let components = flat_component_count(module, *base)?;
                let expected = components.checked_mul(length.get() as usize)?;
                if values.len() != expected {
                    return None;
                }
                Self::Array(
                    values
                        .chunks_exact(components)
                        .map(|chunk| float_flat_value(module, *base, chunk))
                        .collect::<Option<Vec<_>>>()?,
                )
            }
            (
                TypeInner::Array {
                    base,
                    size: naga::ArraySize::Constant(length),
                    ..
                },
                UniformValue::IntVector(values),
            ) => {
                let components = flat_component_count(module, *base)?;
                let expected = components.checked_mul(length.get() as usize)?;
                if values.len() != expected {
                    return None;
                }
                Self::Array(
                    values
                        .chunks_exact(components)
                        .map(|chunk| int_flat_value(module, *base, chunk))
                        .collect::<Option<Vec<_>>>()?,
                )
            }
            (
                TypeInner::Matrix {
                    columns,
                    rows,
                    scalar: _,
                },
                UniformValue::Matrix {
                    columns: actual_columns,
                    rows: actual_rows,
                    values,
                },
            ) if *actual_columns == vector_len(*columns)
                && *actual_rows == vector_len(*rows)
                && values.len() == vector_len(*columns) * vector_len(*rows) =>
            {
                Self::Matrix {
                    columns: *actual_columns,
                    rows: *actual_rows,
                    values: values.as_slice().into(),
                }
            }
            _ => return None,
        };
        Some(result)
    }
}

fn flat_component_count(module: &naga::Module, ty: naga::Handle<naga::Type>) -> Option<usize> {
    match &module.types[ty].inner {
        TypeInner::Scalar(_) => Some(1),
        TypeInner::Vector { size, .. } => Some(vector_len(*size)),
        TypeInner::Matrix { columns, rows, .. } => {
            vector_len(*columns).checked_mul(vector_len(*rows))
        }
        TypeInner::Array {
            base,
            size: naga::ArraySize::Constant(length),
            ..
        } => flat_component_count(module, *base)?.checked_mul(length.get() as usize),
        _ => None,
    }
}

fn float_flat_value(
    module: &naga::Module,
    ty: naga::Handle<naga::Type>,
    values: &[f32],
) -> Option<Value> {
    match &module.types[ty].inner {
        TypeInner::Scalar(scalar) if values.len() == 1 => {
            Some(ScalarValue::Float(values[0]).convert(*scalar).into())
        }
        TypeInner::Vector { size, scalar } if values.len() == vector_len(*size) => {
            Some(Value::Vector(
                values
                    .iter()
                    .map(|value| ScalarValue::Float(*value).convert(*scalar))
                    .collect(),
            ))
        }
        TypeInner::Matrix { columns, rows, .. }
            if values.len() == vector_len(*columns) * vector_len(*rows) =>
        {
            Some(Value::Matrix {
                columns: vector_len(*columns),
                rows: vector_len(*rows),
                values: values.iter().copied().collect(),
            })
        }
        TypeInner::Array {
            base,
            size: naga::ArraySize::Constant(length),
            ..
        } => {
            let components = flat_component_count(module, *base)?;
            if values.len() != components.checked_mul(length.get() as usize)? {
                return None;
            }
            Some(Value::Array(
                values
                    .chunks_exact(components)
                    .map(|chunk| float_flat_value(module, *base, chunk))
                    .collect::<Option<Vec<_>>>()?,
            ))
        }
        _ => None,
    }
}

fn int_flat_value(
    module: &naga::Module,
    ty: naga::Handle<naga::Type>,
    values: &[i32],
) -> Option<Value> {
    match &module.types[ty].inner {
        TypeInner::Scalar(scalar) if values.len() == 1 => {
            Some(ScalarValue::Sint(values[0]).convert(*scalar).into())
        }
        TypeInner::Vector { size, scalar } if values.len() == vector_len(*size) => {
            Some(Value::Vector(
                values
                    .iter()
                    .map(|value| ScalarValue::Sint(*value).convert(*scalar))
                    .collect(),
            ))
        }
        TypeInner::Array {
            base,
            size: naga::ArraySize::Constant(length),
            ..
        } => {
            let components = flat_component_count(module, *base)?;
            if values.len() != components.checked_mul(length.get() as usize)? {
                return None;
            }
            Some(Value::Array(
                values
                    .chunks_exact(components)
                    .map(|chunk| int_flat_value(module, *base, chunk))
                    .collect::<Option<Vec<_>>>()?,
            ))
        }
        _ => None,
    }
}

impl From<ScalarValue> for Value {
    fn from(value: ScalarValue) -> Self {
        Self::Scalar(value)
    }
}
