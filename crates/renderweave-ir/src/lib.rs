//! Deterministic scene representation and frame planning.

mod hash;
mod plan;
mod scene;
mod timeline;

pub use plan::{DirtyPlan, FrameRange};
pub use scene::{
    Canvas, Node, Rect, SampledFrame, SampledNode, Scene, SceneError, Text, TextAlign,
};
pub use timeline::{Easing, FrameRate, OpacityTrack, TimeUs, TranslateTrack};
