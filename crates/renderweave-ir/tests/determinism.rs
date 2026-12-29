#![allow(missing_docs)]
#![allow(clippy::float_cmp)]

use renderweave_ir::{
    Canvas, Easing, FrameRange, FrameRate, Node, OpacityTrack, Rect, Scene, SceneError, TimeUs,
    TranslateTrack,
};

fn node(id: &str) -> Node {
    Node {
        id: id.to_owned(),
        rect: Rect {
            x: 10.5,
            y: 20.0,
            width: 100.0,
            height: 50.0,
        },
        fill: [255, 0, 0, 255],
        opacity: 1.0,
        translate: None,
        opacity_track: None,
        text: None,
    }
}

fn scene(nodes: Vec<Node>) -> Scene {
    Scene {
        schema_version: 1,
        canvas: Canvas {
            width: 320,
            height: 180,
            background: [0, 0, 0, 255],
        },
        rate: FrameRate::new(10, 1).unwrap(),
        duration: TimeUs::from_seconds(1.0).unwrap(),
        nodes,
    }
}

#[test]
fn frame_rates_quantize_to_exact_frame_indices() {
    let rate = FrameRate::new(30, 1).unwrap();
    assert_eq!(rate.frame_at(TimeUs(0)), 0);
    assert_eq!(rate.time_of(29), TimeUs(966_667));
    assert_eq!(rate.time_of(30), TimeUs(1_000_000));
    assert_eq!(rate.frame_count(TimeUs(1_000_000)), 30);
    assert_eq!(rate.frame_count(TimeUs(1_000_001)), 31);

    let ntsc = FrameRate::new(30_000, 1_001).unwrap();
    assert_eq!(ntsc.frame_count(TimeUs(1_000_000)), 30);
}

#[test]
fn invalid_time_and_rates_are_rejected() {
    assert!(TimeUs::from_seconds(-0.1).is_err());
    assert!(TimeUs::from_seconds(f64::NAN).is_err());
    assert!(TimeUs::from_seconds(f64::INFINITY).is_err());
    assert!(FrameRate::new(0, 1).is_err());
    assert!(FrameRate::new(30, 0).is_err());
}

#[test]
fn easings_have_stable_endpoint_and_midpoint_contracts() {
    let cases = [
        (Easing::Linear, 0.25),
        (Easing::QuadIn, 0.0625),
        (Easing::QuadOut, 0.4375),
        (Easing::CubicIn, 0.015_625),
        (Easing::CubicOut, 0.578_125),
        (Easing::OutBounce, 0.472_656_25),
    ];
    for (easing, expected) in cases {
        assert!((easing.sample(0.0) - 0.0).abs() < 1e-12, "{easing:?}");
        assert!((easing.sample(0.25) - expected).abs() < 1e-9, "{easing:?}");
        assert!((easing.sample(1.0) - 1.0).abs() < 1e-12, "{easing:?}");
    }
}

#[test]
fn css_cubic_bezier_is_solved_deterministically() {
    let ease = Easing::CubicBezier([0.25, 0.1, 0.25, 1.0]);
    assert!((ease.sample(0.5) - 0.8024).abs() < 0.001);
    assert_eq!(ease.sample(0.5), ease.sample(0.5));
    assert!(!Easing::CubicBezier([-0.1, 0.0, 0.25, 1.0]).is_valid());
}

#[test]
fn tracks_hold_outside_their_interval() {
    let track = TranslateTrack {
        from: [0.0, 10.0],
        to: [100.0, 30.0],
        start: TimeUs(500_000),
        end: TimeUs(1_000_000),
        easing: Easing::Linear,
    };
    assert_eq!(track.sample(TimeUs(0)), [0.0, 10.0]);
    assert_eq!(track.sample(TimeUs(500_000)), [0.0, 10.0]);
    assert_eq!(track.sample(TimeUs(750_000)), [50.0, 20.0]);
    assert_eq!(track.sample(TimeUs(1_000_000)), [100.0, 30.0]);
    assert_eq!(track.sample(TimeUs(9_000_000)), [100.0, 30.0]);

    let opacity = OpacityTrack {
        from: 0.2,
        to: 1.0,
        start: TimeUs(250_000),
        end: TimeUs(750_000),
        easing: Easing::Linear,
    };
    assert!((opacity.sample(TimeUs(500_000)) - 0.6).abs() < 1e-12);
}

#[test]
fn validation_rejects_ambiguous_or_unbounded_scenes() {
    let mut duplicate = scene(vec![node("same"), node("same")]);
    assert!(matches!(duplicate.validate(), Err(SceneError::DuplicateNode(id)) if id == "same"));

    duplicate.nodes.pop();
    duplicate.nodes[0].opacity = f64::NAN;
    assert!(matches!(
        duplicate.validate(),
        Err(SceneError::NonFinite(_))
    ));

    duplicate.nodes[0].opacity = 1.0;
    duplicate.rate = FrameRate {
        numerator: 1,
        denominator: 1,
    };
    duplicate.duration = TimeUs(2_000_000_000_000);
    assert!(matches!(
        duplicate.validate(),
        Err(SceneError::TooManyFrames(_))
    ));
}

#[test]
fn revision_ids_ignore_json_formatting_and_change_with_content() {
    let original = scene(vec![node("title")]);
    let pretty: Scene =
        serde_json::from_str(&serde_json::to_string_pretty(&original).unwrap()).unwrap();
    let mut changed = original.clone();
    changed.nodes[0].fill = [0, 255, 0, 255];

    let original_id = original.revision_id().unwrap();
    assert_eq!(original_id.len(), 64);
    assert_eq!(original_id, pretty.revision_id().unwrap());
    assert_ne!(original_id, changed.revision_id().unwrap());
}

#[test]
fn dirty_plan_is_empty_for_an_unchanged_scene() {
    let current = scene(vec![node("title")]);
    let plan = current.plan_dirty(&current).unwrap();
    assert!(!plan.all_frames);
    assert_eq!(plan.frames, Vec::<u32>::new());
    assert_eq!(plan.ranges, Vec::<FrameRange>::new());
}

#[test]
fn dirty_plan_marks_all_frames_for_visual_field_changes() {
    let previous = scene(vec![node("title")]);
    let mut next = previous.clone();
    next.nodes[0].fill = [0, 0, 255, 255];
    let plan = next.plan_dirty(&previous).unwrap();
    assert!(!plan.all_frames);
    assert_eq!(plan.frames, (0..10).collect::<Vec<_>>());
    assert_eq!(plan.ranges, vec![FrameRange { start: 0, end: 10 }]);
}

#[test]
fn dirty_plan_compresses_only_the_animated_suffix() {
    let previous = scene(vec![node("title")]);
    let mut next = previous.clone();
    next.nodes[0].opacity_track = Some(OpacityTrack {
        from: 1.0,
        to: 0.25,
        start: TimeUs(500_000),
        end: TimeUs(1_000_000),
        easing: Easing::Linear,
    });
    let plan = next.plan_dirty(&previous).unwrap();
    assert!(!plan.all_frames);
    assert_eq!(plan.frames, vec![6, 7, 8, 9]);
    assert_eq!(plan.ranges, vec![FrameRange { start: 6, end: 10 }]);
}

#[test]
fn canvas_changes_invalidate_the_entire_program() {
    let previous = scene(vec![node("title")]);
    let mut next = previous.clone();
    next.canvas.width = 640;
    let plan = next.plan_dirty(&previous).unwrap();
    assert!(plan.all_frames);
    assert_eq!(plan.frames.len(), 10);
}

#[test]
fn frame_fingerprints_are_stable_and_sensitive_only_to_sampled_visual_state() {
    let original = scene(vec![node("title")]);
    let pretty: Scene =
        serde_json::from_str(&serde_json::to_string_pretty(&original).unwrap()).unwrap();
    let first = original.frame_fingerprint(0).unwrap();
    assert_eq!(first.len(), 64);
    assert_eq!(first, pretty.frame_fingerprint(0).unwrap());
    assert_eq!(first, original.frame_fingerprint(9).unwrap());

    let mut animated = original.clone();
    animated.nodes[0].translate = Some(TranslateTrack {
        from: [0.0, 0.0],
        to: [10.0, 0.0],
        start: TimeUs(0),
        end: TimeUs(1_000_000),
        easing: Easing::Linear,
    });
    assert_ne!(
        animated.frame_fingerprint(0).unwrap(),
        animated.frame_fingerprint(5).unwrap()
    );
    assert_eq!(
        animated.frame_fingerprint(5).unwrap(),
        animated.frame_fingerprint(5).unwrap()
    );

    let mut recoloured = original;
    recoloured.canvas.background = [1, 2, 3, 255];
    assert_ne!(first, recoloured.frame_fingerprint(0).unwrap());
    assert!(recoloured.frame_fingerprint(10).is_err());
}
