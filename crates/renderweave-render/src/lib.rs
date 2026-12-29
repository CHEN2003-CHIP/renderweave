//! Native CPU reference rasterizer.

mod renderer;

pub use renderer::{RenderError, RgbaFrame, render_frame, render_into};

/// Version of the deterministic CPU rendering contract used in cache keys.
///
/// Bump this whenever rasterization or frame-state semantics change in a way that can
/// alter pixels produced for an unchanged scene fingerprint.
pub const RENDERER_ABI: &str = "reference-cpu-v1";
