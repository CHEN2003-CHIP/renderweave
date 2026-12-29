//! Transactional semantic edits for agent-facing workflows.

use renderweave_ir::{DirtyPlan, Scene, SceneError};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// One semantic node edit. Omitted fields remain unchanged.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NodePatch {
    /// Stable identifier of the target node.
    pub id: String,
    /// New straight-alpha sRGB fill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<[u8; 4]>,
    /// New base opacity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// New logical x coordinate.
    pub x: Option<f64>,
    /// New logical y coordinate.
    pub y: Option<f64>,
    /// New logical width.
    pub width: Option<f64>,
    /// New logical height.
    pub height: Option<f64>,
    /// Replacement translation track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translate: Option<renderweave_ir::TranslateTrack>,
    /// Replacement opacity track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity_track: Option<renderweave_ir::OpacityTrack>,
}

/// Successful immutable edit result and compact evidence for the agent.
#[derive(Clone, Debug, Serialize)]
pub struct PatchReceipt {
    /// Revision before the transaction.
    pub before_revision: String,
    /// Revision after validation.
    pub after_revision: String,
    /// Names of properties changed by this patch.
    pub changed_fields: Vec<&'static str>,
    /// Frames whose sampled visual state changed.
    pub dirty: DirtyPlan,
    /// Complete resulting scene, ready for atomic persistence.
    #[serde(skip)]
    pub scene: Scene,
}

/// Patch validation or missing-target failure.
#[derive(Clone, Debug, Error, PartialEq)]
pub enum AgentError {
    /// The target ID did not exist in the input revision.
    #[error("node not found: {0}")]
    NodeNotFound(String),
    /// At least one mutable property must be supplied.
    #[error("patch contains no changes")]
    EmptyPatch,
    /// The modified scene violates native invariants.
    #[error(transparent)]
    InvalidResult(#[from] SceneError),
}

/// Applies a patch to a clone, validates it and computes semantic frame impact.
///
/// The input scene is never mutated, so a failed call leaves the caller's revision intact.
pub fn apply_patch(scene: &Scene, patch: &NodePatch) -> Result<PatchReceipt, AgentError> {
    if patch.fill.is_none()
        && patch.opacity.is_none()
        && patch.x.is_none()
        && patch.y.is_none()
        && patch.width.is_none()
        && patch.height.is_none()
        && patch.translate.is_none()
        && patch.opacity_track.is_none()
    {
        return Err(AgentError::EmptyPatch);
    }
    scene.validate()?;
    let before_revision = scene.revision_id()?;
    let mut next = scene.clone();
    let node = next
        .nodes
        .iter_mut()
        .find(|node| node.id == patch.id)
        .ok_or_else(|| AgentError::NodeNotFound(patch.id.clone()))?;
    let mut changed_fields = Vec::new();
    if let Some(fill) = patch.fill {
        node.fill = fill;
        changed_fields.push("fill");
    }
    if let Some(opacity) = patch.opacity {
        node.opacity = opacity;
        changed_fields.push("opacity");
    }
    for (name, value, target) in [
        ("x", patch.x, &mut node.rect.x),
        ("y", patch.y, &mut node.rect.y),
        ("width", patch.width, &mut node.rect.width),
        ("height", patch.height, &mut node.rect.height),
    ] {
        if let Some(value) = value {
            *target = value;
            changed_fields.push(name);
        }
    }
    if let Some(track) = patch.translate.clone() {
        node.translate = Some(track);
        changed_fields.push("translate");
    }
    if let Some(track) = patch.opacity_track.clone() {
        node.opacity_track = Some(track);
        changed_fields.push("opacity_track");
    }
    next.validate()?;
    let after_revision = next.revision_id()?;
    let dirty = next.plan_dirty(scene)?;
    Ok(PatchReceipt {
        before_revision,
        after_revision,
        changed_fields,
        dirty,
        scene: next,
    })
}
