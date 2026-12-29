use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{FrameRate, OpacityTrack, TimeUs, TranslateTrack};

/// Largest canvas edge accepted by the reference implementation.
pub const MAX_CANVAS_EDGE: u32 = 16_384;
/// Upper bound protecting planning from accidental multi-hour frame explosions.
pub const MAX_FRAMES: u32 = 1_000_000;
/// Format version understood by this crate.
pub const SCENE_SCHEMA_VERSION: u32 = 1;

/// Failures produced while parsing, validating or executing scene operations.
#[derive(Clone, Debug, Error, PartialEq)]
pub enum SceneError {
    /// A frame rate had a zero numerator or denominator.
    #[error("frame rate numerator and denominator must be positive")]
    InvalidRate,
    /// A scene or track contained a non-finite value.
    #[error("non-finite value in {0}")]
    NonFinite(&'static str),
    /// A timestamp or duration was negative or outside the supported range.
    #[error("invalid timestamp or duration")]
    InvalidTime,
    /// The schema version is not supported.
    #[error("unsupported scene schema version {0}")]
    UnsupportedSchema(u32),
    /// The canvas is empty or exceeds implementation limits.
    #[error("invalid canvas: {0}")]
    InvalidCanvas(String),
    /// A duration was zero or produced no frames.
    #[error("scene duration must produce at least one frame")]
    InvalidDuration,
    /// A node identifier is empty, too long or uses unsupported characters.
    #[error("invalid node id: {0}")]
    InvalidNodeId(String),
    /// Two nodes used the same stable identifier.
    #[error("duplicate node id: {0}")]
    DuplicateNode(String),
    /// A node property failed validation.
    #[error("invalid node {id}: {reason}")]
    InvalidNode {
        /// Identifier of the invalid node.
        id: String,
        /// Human-readable reason for rejection.
        reason: &'static str,
    },
    /// An animation interval was empty, reversed or outside the scene.
    #[error("invalid animation interval on node {0}")]
    InvalidInterval(String),
    /// The program exceeds the bounded frame limit.
    #[error("scene requires too many frames: {0}")]
    TooManyFrames(u32),
    /// A requested frame is outside the program.
    #[error("frame {frame} is outside the scene's {frame_count}-frame program")]
    FrameOutOfRange {
        /// Requested frame index.
        frame: u32,
        /// Number of frames available in the program.
        frame_count: u32,
    },
    /// Canonical serialization failed.
    #[error("failed to serialize scene: {0}")]
    Serialization(String),
}

/// Output surface dimensions and background colour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Canvas {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Straight-alpha sRGB background colour.
    pub background: [u8; 4],
}

/// Axis-aligned rectangle in logical pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rect {
    /// Left edge before translation.
    pub x: f64,
    /// Top edge before translation.
    pub y: f64,
    /// Width in logical pixels.
    pub width: f64,
    /// Height in logical pixels.
    pub height: f64,
}

/// Single-line, left-aligned text drawn inside a node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Text {
    /// Unicode content shaped with the embedded `DejaVu Sans` font.
    pub content: String,
    /// Font size in logical pixels.
    pub size: f64,
    /// Straight-alpha sRGB colour.
    pub color: [u8; 4],
    /// Horizontal alignment within the node width.
    #[serde(default)]
    pub align: TextAlign,
    /// Line height as a multiple of font size.
    #[serde(default = "default_line_height")]
    pub line_height: f64,
}

/// Horizontal text alignment inside the node rectangle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    /// Align to the node's left edge.
    #[default]
    Left,
    /// Center within the node width.
    Center,
    /// Align to the node's right edge.
    Right,
}

const fn default_line_height() -> f64 {
    1.2
}

/// A painted rectangle and its optional animation tracks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Node {
    /// Stable semantic identifier used by agents and diff planning.
    pub id: String,
    /// Untransformed geometry.
    pub rect: Rect,
    /// Straight-alpha sRGB fill colour.
    pub fill: [u8; 4],
    /// Base opacity applied when no opacity track is active.
    pub opacity: f64,
    /// Optional translation track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translate: Option<TranslateTrack>,
    /// Optional opacity track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity_track: Option<OpacityTrack>,
    /// Optional single-line text painted above the node fill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Text>,
}

/// Versioned, immutable input to the native renderer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Scene {
    /// Scene schema version.
    pub schema_version: u32,
    /// Output surface.
    pub canvas: Canvas,
    /// Exact output frame rate.
    pub rate: FrameRate,
    /// Program duration in integer microseconds.
    pub duration: TimeUs,
    /// Paint order from back to front.
    pub nodes: Vec<Node>,
}

/// Fully evaluated paint properties for one node at a frame timestamp.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SampledNode {
    /// Stable source node identifier.
    pub id: String,
    /// Rounded-independent horizontal position including translation.
    pub x: f64,
    /// Vertical position including translation.
    pub y: f64,
    /// Width in logical pixels.
    pub width: f64,
    /// Height in logical pixels.
    pub height: f64,
    /// Straight-alpha source colour.
    pub fill: [u8; 4],
    /// Evaluated combined opacity.
    pub opacity: f64,
    /// Optional text painted at the sampled node origin.
    pub text: Option<Text>,
}

/// Evaluated scene state at one scheduled frame.
#[derive(Clone, Debug, PartialEq)]
pub struct SampledFrame {
    /// Zero-based frame index.
    pub index: u32,
    /// Quantized timestamp used to evaluate every track.
    pub time: TimeUs,
    /// Nodes in paint order.
    pub nodes: Vec<SampledNode>,
}

impl Scene {
    /// Validates structural, numeric and bounded-resource invariants.
    pub fn validate(&self) -> Result<(), SceneError> {
        if self.schema_version != SCENE_SCHEMA_VERSION {
            return Err(SceneError::UnsupportedSchema(self.schema_version));
        }
        if self.canvas.width == 0
            || self.canvas.height == 0
            || self.canvas.width > MAX_CANVAS_EDGE
            || self.canvas.height > MAX_CANVAS_EDGE
        {
            return Err(SceneError::InvalidCanvas(format!(
                "{}x{} is outside 1..={MAX_CANVAS_EDGE}",
                self.canvas.width, self.canvas.height
            )));
        }
        if self.rate.numerator == 0 || self.rate.denominator == 0 {
            return Err(SceneError::InvalidRate);
        }
        if self.duration.0 == 0 {
            return Err(SceneError::InvalidDuration);
        }
        let frame_count = self.frame_count();
        if frame_count == 0 {
            return Err(SceneError::InvalidDuration);
        }
        if frame_count > MAX_FRAMES {
            return Err(SceneError::TooManyFrames(frame_count));
        }

        let mut ids = std::collections::HashSet::with_capacity(self.nodes.len());
        for node in &self.nodes {
            validate_node_id(&node.id)?;
            if !ids.insert(node.id.as_str()) {
                return Err(SceneError::DuplicateNode(node.id.clone()));
            }
            validate_node(node, self.duration)?;
        }
        Ok(())
    }

    /// Returns the exact number of scheduled frames.
    pub fn frame_count(&self) -> u32 {
        self.rate.frame_count(self.duration)
    }

    /// Returns the canonical content-addressed revision identifier.
    pub fn revision_id(&self) -> Result<String, SceneError> {
        self.validate()?;
        let bytes = serde_json::to_vec(self)
            .map_err(|error| SceneError::Serialization(error.to_string()))?;
        Ok(crate::hash::sha256_hex(&bytes))
    }

    /// Returns a content hash of the visual inputs consumed by the rasterizer at a frame.
    ///
    /// The fingerprint intentionally excludes the frame number and timestamp: identical
    /// sampled paint state at two timestamps is safe to reuse on the same renderer ABI.
    pub fn frame_fingerprint(&self, frame: u32) -> Result<String, SceneError> {
        #[derive(Serialize)]
        struct Fingerprint<'a> {
            width: u32,
            height: u32,
            background: &'a [u8; 4],
            nodes: &'a [SampledNode],
        }

        let sampled = self.sample_frame(frame)?;
        let input = Fingerprint {
            width: self.canvas.width,
            height: self.canvas.height,
            background: &self.canvas.background,
            nodes: &sampled.nodes,
        };
        let bytes = serde_json::to_vec(&input)
            .map_err(|error| SceneError::Serialization(error.to_string()))?;
        Ok(crate::hash::sha256_hex(&bytes))
    }

    /// Evaluates all animated properties at a scheduled frame.
    pub fn sample_frame(&self, frame: u32) -> Result<SampledFrame, SceneError> {
        self.validate()?;
        let frame_count = self.frame_count();
        if frame >= frame_count {
            return Err(SceneError::FrameOutOfRange { frame, frame_count });
        }
        Ok(SampledFrame {
            index: frame,
            time: self.rate.time_of(frame),
            nodes: self.sample_nodes_unchecked(frame),
        })
    }

    pub(crate) fn sample_nodes_unchecked(&self, frame: u32) -> Vec<SampledNode> {
        let time = self.rate.time_of(frame);
        self.nodes
            .iter()
            .map(|node| {
                let translation = node
                    .translate
                    .as_ref()
                    .map_or([0.0, 0.0], |track| track.sample(time));
                let opacity = node
                    .opacity_track
                    .as_ref()
                    .map_or(node.opacity, |track| track.sample(time));
                SampledNode {
                    id: node.id.clone(),
                    x: node.rect.x + translation[0],
                    y: node.rect.y + translation[1],
                    width: node.rect.width,
                    height: node.rect.height,
                    fill: node.fill,
                    opacity,
                    text: node.text.clone(),
                }
            })
            .collect()
    }
}

fn validate_node_id(id: &str) -> Result<(), SceneError> {
    let valid = !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':'));
    if valid {
        Ok(())
    } else {
        Err(SceneError::InvalidNodeId(id.to_owned()))
    }
}

fn validate_node(node: &Node, duration: TimeUs) -> Result<(), SceneError> {
    for value in [
        node.rect.x,
        node.rect.y,
        node.rect.width,
        node.rect.height,
        node.opacity,
    ] {
        if !value.is_finite() {
            return Err(SceneError::NonFinite("node property"));
        }
    }
    if node.rect.width < 0.0 || node.rect.height < 0.0 {
        return Err(SceneError::InvalidNode {
            id: node.id.clone(),
            reason: "rectangle dimensions must be non-negative",
        });
    }
    if !(0.0..=1.0).contains(&node.opacity) {
        return Err(SceneError::InvalidNode {
            id: node.id.clone(),
            reason: "base opacity must be within 0..=1",
        });
    }
    if let Some(track) = &node.translate {
        if !track
            .from
            .iter()
            .chain(&track.to)
            .all(|value| value.is_finite())
        {
            return Err(SceneError::NonFinite("translation track"));
        }
        validate_interval(&node.id, track.start, track.end, duration)?;
        if !track.easing.is_valid() {
            return Err(SceneError::InvalidNode {
                id: node.id.clone(),
                reason: "translation easing control points are invalid",
            });
        }
    }
    if let Some(track) = &node.opacity_track {
        if !track.from.is_finite() || !track.to.is_finite() {
            return Err(SceneError::NonFinite("opacity track"));
        }
        if !(0.0..=1.0).contains(&track.from) || !(0.0..=1.0).contains(&track.to) {
            return Err(SceneError::InvalidNode {
                id: node.id.clone(),
                reason: "opacity track endpoints must be within 0..=1",
            });
        }
        validate_interval(&node.id, track.start, track.end, duration)?;
        if !track.easing.is_valid() {
            return Err(SceneError::InvalidNode {
                id: node.id.clone(),
                reason: "opacity easing control points are invalid",
            });
        }
    }
    if let Some(text) = &node.text {
        if text.content.is_empty() || text.content.len() > 1_000_000 {
            return Err(SceneError::InvalidNode {
                id: node.id.clone(),
                reason: "text content must contain 1..=1000000 bytes",
            });
        }
        if !text.size.is_finite() || !(1.0..=4096.0).contains(&text.size) {
            return Err(SceneError::InvalidNode {
                id: node.id.clone(),
                reason: "text size must be finite and within 1..=4096",
            });
        }
        if !text.line_height.is_finite() || !(0.25..=16.0).contains(&text.line_height) {
            return Err(SceneError::InvalidNode {
                id: node.id.clone(),
                reason: "text line height must be finite and within 0.25..=16",
            });
        }
    }
    Ok(())
}

fn validate_interval(
    id: &str,
    start: TimeUs,
    end: TimeUs,
    duration: TimeUs,
) -> Result<(), SceneError> {
    if start >= end || end > duration {
        Err(SceneError::InvalidInterval(id.to_owned()))
    } else {
        Ok(())
    }
}
