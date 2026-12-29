#![allow(missing_docs)]
#![allow(clippy::float_cmp)]

use renderweave_agent::{AgentError, NodePatch, apply_patch};
use renderweave_ir::{Canvas, FrameRate, Node, Rect, Scene, TimeUs};

fn scene() -> Scene {
    Scene {
        schema_version: 1,
        canvas: Canvas {
            width: 40,
            height: 24,
            background: [0, 0, 0, 255],
        },
        rate: FrameRate::new(10, 1).unwrap(),
        duration: TimeUs(1_000_000),
        nodes: vec![Node {
            id: "hero".to_owned(),
            rect: Rect {
                x: 4.0,
                y: 5.0,
                width: 12.0,
                height: 8.0,
            },
            fill: [255, 0, 0, 255],
            opacity: 1.0,
            translate: None,
            opacity_track: None,
        }],
    }
}

#[test]
fn semantic_patch_changes_only_the_target_and_reports_dirty_frames() {
    let original = scene();
    let receipt = apply_patch(
        &original,
        &NodePatch {
            id: "hero".to_owned(),
            fill: None,
            opacity: Some(0.5),
            x: None,
            y: None,
            width: None,
            height: None,
        },
    )
    .unwrap();
    assert_eq!(original.nodes[0].opacity, 1.0);
    assert_eq!(receipt.scene.nodes[0].opacity, 0.5);
    assert_eq!(receipt.changed_fields, ["opacity"]);
    assert_eq!(receipt.dirty.frames.len(), 10);
    assert_ne!(receipt.before_revision, receipt.after_revision);
}

#[test]
fn invalid_or_missing_targets_do_not_produce_a_scene() {
    let original = scene();
    let missing = apply_patch(
        &original,
        &NodePatch {
            id: "missing".to_owned(),
            fill: Some([0, 0, 0, 255]),
            opacity: None,
            x: None,
            y: None,
            width: None,
            height: None,
        },
    )
    .unwrap_err();
    assert!(matches!(missing, AgentError::NodeNotFound(_)));
    let empty = apply_patch(
        &original,
        &NodePatch {
            id: "hero".to_owned(),
            fill: None,
            opacity: None,
            x: None,
            y: None,
            width: None,
            height: None,
        },
    )
    .unwrap_err();
    assert!(matches!(empty, AgentError::EmptyPatch));
    let invalid = apply_patch(
        &original,
        &NodePatch {
            id: "hero".to_owned(),
            fill: None,
            opacity: Some(2.0),
            x: None,
            y: None,
            width: None,
            height: None,
        },
    )
    .unwrap_err();
    assert!(matches!(invalid, AgentError::InvalidResult(_)));
}

#[test]
fn geometry_patch_updates_multiple_fields_atomically() {
    let original = scene();
    let receipt = apply_patch(
        &original,
        &NodePatch {
            id: "hero".to_owned(),
            fill: None,
            opacity: None,
            x: Some(-4.0),
            y: None,
            width: Some(20.0),
            height: None,
        },
    )
    .unwrap();
    assert_eq!(receipt.changed_fields, ["x", "width"]);
    assert_eq!(receipt.scene.nodes[0].rect.x, -4.0);
    assert_eq!(receipt.scene.nodes[0].rect.width, 20.0);
    assert_eq!(original.nodes[0].rect.x, 4.0);
    assert_eq!(receipt.dirty.frames.len(), 10);

    let invalid = apply_patch(
        &original,
        &NodePatch {
            id: "hero".to_owned(),
            fill: None,
            opacity: None,
            x: None,
            y: None,
            width: Some(-1.0),
            height: None,
        },
    );
    assert!(matches!(invalid, Err(AgentError::InvalidResult(_))));
}
