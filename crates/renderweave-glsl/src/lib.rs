//! Typed GLSL compilation, reflection and CPU execution for WebGL programs.
//!
//! WebGL 1 ships GLSL ES 1.00 while Naga parses modern Vulkan GLSL. The front door
//! therefore performs a small syntax lift (`attribute`, `varying`, `gl_FragColor` and
//! uniform bindings) and delegates preprocessing, parsing and type resolution to Naga.
//! The resulting IR is executed directly by this crate's deterministic interpreter; no
//! browser or external shader compiler is involved.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

mod interpreter;
mod program;
mod translate;
mod value;
mod vm;

#[cfg(feature = "gpu")]
pub mod gpu;

pub use program::{
    AttributeInfo, FragmentExecutor, Program, Shader, ShaderError, ShaderStage, UniformInfo,
    UniformType, VertexOutput,
};
pub use value::{Texture2D, UniformValue};
