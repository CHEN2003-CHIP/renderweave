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
    /// Replacement text content and typography.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<renderweave_ir::Text>,
    /// Remove existing text from the node.
    #[serde(default)]
    pub clear_text: bool,
    /// Remove existing translation animation.
    #[serde(default)]
    pub clear_translate: bool,
    /// Remove existing opacity animation.
    #[serde(default)]
    pub clear_opacity_track: bool,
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
    /// A patch attempted to set and clear text simultaneously.
    #[error("patch cannot set text and clear_text together")]
    ConflictingTextPatch,
    /// A patch attempted to set and clear translation animation simultaneously.
    #[error("patch cannot set translate and clear_translate together")]
    ConflictingTranslatePatch,
    /// A patch attempted to set and clear opacity animation simultaneously.
    #[error("patch cannot set opacity_track and clear_opacity_track together")]
    ConflictingOpacityPatch,
    /// The modified scene violates native invariants.
    #[error(transparent)]
    InvalidResult(#[from] SceneError),
}

/// Per-node summary inside a successful multi-node transaction.
#[derive(Clone, Debug, Serialize)]
pub struct NodeChange {
    /// Stable target node identifier.
    pub id: String,
    /// Fields changed by this node's patch.
    pub changed_fields: Vec<&'static str>,
}

/// Compact evidence for an atomic multi-node edit.
#[derive(Clone, Debug, Serialize)]
pub struct BatchReceipt {
    /// Revision before the transaction.
    pub before_revision: String,
    /// Revision after all patches validate.
    pub after_revision: String,
    /// Number of patches applied.
    pub applied: u32,
    /// Per-node change summary.
    pub changes: Vec<NodeChange>,
    /// Combined affected frames relative to the original revision.
    pub dirty: DirtyPlan,
    /// Complete resulting scene, ready for atomic persistence.
    #[serde(skip)]
    pub scene: Scene,
}

/// Applies patches in memory as one transaction and validates the final scene.
///
/// Any failure discards the working copy. Intermediate states are validated as well,
/// so a patch cannot temporarily violate invariants and rely on a later patch to repair it.
pub fn apply_patches(scene: &Scene, patches: &[NodePatch]) -> Result<BatchReceipt, AgentError> {
    if patches.is_empty() {
        return Err(AgentError::EmptyPatch);
    }
    let before_revision = scene.revision_id()?;
    let mut current = scene.clone();
    let mut changes = Vec::with_capacity(patches.len());
    for patch in patches {
        let receipt = apply_patch(&current, patch)?;
        changes.push(NodeChange {
            id: patch.id.clone(),
            changed_fields: receipt.changed_fields,
        });
        current = receipt.scene;
    }
    current.validate()?;
    let after_revision = current.revision_id()?;
    let dirty = current.plan_dirty(scene)?;
    Ok(BatchReceipt {
        before_revision,
        after_revision,
        applied: u32::try_from(changes.len()).map_err(|_| AgentError::EmptyPatch)?,
        changes,
        dirty,
        scene: current,
    })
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
        && patch.text.is_none()
        && !patch.clear_text
        && !patch.clear_translate
        && !patch.clear_opacity_track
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
        if patch.clear_translate {
            return Err(AgentError::ConflictingTranslatePatch);
        }
        node.translate = Some(track);
        changed_fields.push("translate");
    } else if patch.clear_translate {
        node.translate = None;
        changed_fields.push("translate");
    }
    if let Some(track) = patch.opacity_track.clone() {
        if patch.clear_opacity_track {
            return Err(AgentError::ConflictingOpacityPatch);
        }
        node.opacity_track = Some(track);
        changed_fields.push("opacity_track");
    } else if patch.clear_opacity_track {
        node.opacity_track = None;
        changed_fields.push("opacity_track");
    }
    if let Some(text) = patch.text.clone() {
        if patch.clear_text {
            return Err(AgentError::ConflictingTextPatch);
        }
        node.text = Some(text);
        changed_fields.push("text");
    } else if patch.clear_text {
        node.text = None;
        changed_fields.push("text");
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
