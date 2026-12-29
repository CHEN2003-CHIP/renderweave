#![allow(missing_docs)]
#![allow(clippy::float_cmp)]

use renderweave_agent::{AgentError, NodePatch, apply_patch, apply_patches};
use renderweave_ir::{
    Canvas, Easing, FrameRate, Node, OpacityTrack, Rect, Scene, Text, TextAlign, TimeUs,
    TranslateTrack,
};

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
            text: None,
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
            ..NodePatch::default()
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
            ..NodePatch::default()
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
            ..NodePatch::default()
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
            ..NodePatch::default()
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
            ..NodePatch::default()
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
            ..NodePatch::default()
        },
    );
    assert!(matches!(invalid, Err(AgentError::InvalidResult(_))));
}

#[test]
fn animation_tracks_replace_validated_node_tracks() {
    let original = scene();
    let receipt = apply_patch(
        &original,
        &NodePatch {
            id: "hero".to_owned(),
            translate: Some(TranslateTrack {
                from: [-4.0, 0.0],
                to: [12.0, 2.0],
                start: TimeUs(0),
                end: TimeUs(1_000_000),
                easing: Easing::CubicOut,
            }),
            opacity_track: Some(OpacityTrack {
                from: 0.2,
                to: 1.0,
                start: TimeUs(0),
                end: TimeUs(1_000_000),
                easing: Easing::Linear,
            }),
            ..NodePatch::default()
        },
    )
    .unwrap();
    assert_eq!(receipt.changed_fields, ["translate", "opacity_track"]);
    assert!(receipt.scene.nodes[0].translate.is_some());
    assert!(receipt.scene.nodes[0].opacity_track.is_some());
    assert!(original.nodes[0].translate.is_none());
    assert_eq!(receipt.dirty.frames.len(), 10);

    let invalid = apply_patch(
        &original,
        &NodePatch {
            id: "hero".to_owned(),
            translate: Some(TranslateTrack {
                from: [0.0, 0.0],
                to: [1.0, 0.0],
                start: TimeUs(500_000),
                end: TimeUs(2_000_000),
                easing: Easing::Linear,
            }),
            ..NodePatch::default()
        },
    );
    assert!(matches!(invalid, Err(AgentError::InvalidResult(_))));
}

#[test]
fn text_patch_replaces_typography_and_validates_limits() {
    let original = scene();
    let receipt = apply_patch(
        &original,
        &NodePatch {
            id: "hero".to_owned(),
            text: Some(Text {
                content: "Edited title".to_owned(),
                size: 20.0,
                color: [255, 255, 255, 255],
                align: TextAlign::Center,
                line_height: 1.3,
            }),
            ..NodePatch::default()
        },
    )
    .unwrap();
    assert_eq!(receipt.changed_fields, ["text"]);
    assert_eq!(
        receipt.scene.nodes[0].text.as_ref().unwrap().content,
        "Edited title"
    );
    assert!(original.nodes[0].text.is_none());
    assert_eq!(receipt.dirty.frames.len(), 10);

    let invalid = apply_patch(
        &original,
        &NodePatch {
            id: "hero".to_owned(),
            text: Some(Text {
                content: "bad".to_owned(),
                size: 5000.0,
                color: [255, 255, 255, 255],
                align: TextAlign::Left,
                line_height: 1.2,
            }),
            ..NodePatch::default()
        },
    );
    assert!(matches!(invalid, Err(AgentError::InvalidResult(_))));
}

#[test]
fn batch_patch_is_atomic_and_reports_each_node_once() {
    let mut original = scene();
    let mut second = original.nodes[0].clone();
    second.id = "caption".to_owned();
    second.rect.width = 8.0;
    original.nodes.push(second);
    let patches = vec![
        NodePatch {
            id: "hero".to_owned(),
            fill: Some([0, 200, 255, 255]),
            ..NodePatch::default()
        },
        NodePatch {
            id: "caption".to_owned(),
            width: Some(20.0),
            opacity: Some(0.75),
            ..NodePatch::default()
        },
    ];
    let receipt = apply_patches(&original, &patches).unwrap();
    assert_eq!(receipt.applied, 2);
    assert_eq!(receipt.changes[0].changed_fields, ["fill"]);
    assert_eq!(receipt.changes[1].changed_fields, ["opacity", "width"]);
    assert_eq!(receipt.scene.nodes[0].fill, [0, 200, 255, 255]);
    assert_eq!(receipt.scene.nodes[1].rect.width, 20.0);
    assert_eq!(original.nodes[1].rect.width, 8.0);

    let mut invalid = patches;
    invalid.push(NodePatch {
        id: "missing".to_owned(),
        fill: Some([0, 0, 0, 255]),
        ..NodePatch::default()
    });
    assert!(matches!(
        apply_patches(&original, &invalid),
        Err(AgentError::NodeNotFound(_))
    ));
    assert_eq!(original.nodes[0].fill, [255, 0, 0, 255]);
}

#[test]
fn text_can_be_cleared_but_conflicting_set_and_clear_is_rejected() {
    let original = scene();
    let mut with_text = original.clone();
    with_text.nodes[0].text = Some(Text {
        content: "old".to_owned(),
        size: 12.0,
        color: [255, 255, 255, 255],
        align: TextAlign::Left,
        line_height: 1.2,
    });
    let receipt = apply_patch(
        &with_text,
        &NodePatch {
            id: "hero".to_owned(),
            clear_text: true,
            ..NodePatch::default()
        },
    )
    .unwrap();
    assert!(receipt.scene.nodes[0].text.is_none());
    assert_eq!(receipt.changed_fields, ["text"]);
    assert!(with_text.nodes[0].text.is_some());

    let conflict = apply_patch(
        &with_text,
        &NodePatch {
            id: "hero".to_owned(),
            text: Some(Text {
                content: "new".to_owned(),
                size: 12.0,
                color: [255, 255, 255, 255],
                align: TextAlign::Left,
                line_height: 1.2,
            }),
            clear_text: true,
            ..NodePatch::default()
        },
    );
    assert!(matches!(conflict, Err(AgentError::ConflictingTextPatch)));
}

#[test]
fn animation_tracks_can_be_cleared_without_changing_other_properties() {
    let original = scene();
    let mut animated = original.clone();
    animated.nodes[0].translate = Some(TranslateTrack {
        from: [0.0, 0.0],
        to: [10.0, 0.0],
        start: TimeUs(0),
        end: TimeUs(1_000_000),
        easing: Easing::Linear,
    });
    animated.nodes[0].opacity_track = Some(OpacityTrack {
        from: 0.25,
        to: 1.0,
        start: TimeUs(0),
        end: TimeUs(1_000_000),
        easing: Easing::Linear,
    });
    let receipt = apply_patch(
        &animated,
        &NodePatch {
            id: "hero".to_owned(),
            clear_translate: true,
            clear_opacity_track: true,
            ..NodePatch::default()
        },
    )
    .unwrap();
    assert!(receipt.scene.nodes[0].translate.is_none());
    assert!(receipt.scene.nodes[0].opacity_track.is_none());
    assert!(animated.nodes[0].translate.is_some());
    assert_eq!(receipt.scene.nodes[0].fill, original.nodes[0].fill);
    assert_eq!(receipt.changed_fields, ["translate", "opacity_track"]);

    let conflict = apply_patch(
        &animated,
        &NodePatch {
            id: "hero".to_owned(),
            translate: animated.nodes[0].translate.clone(),
            clear_translate: true,
            ..NodePatch::default()
        },
    );
    assert!(matches!(
        conflict,
        Err(AgentError::ConflictingTranslatePatch)
    ));
}
