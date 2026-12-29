#![allow(missing_docs)]

use renderweave_ir::{
    Canvas, Easing, FrameRate, Node, OpacityTrack, Rect, Scene, Text, TextAlign, TimeUs,
    TranslateTrack,
};
use renderweave_render::{RenderError, RgbaFrame, render_frame, render_into};

fn scene(width: u32, height: u32, background: [u8; 4], nodes: Vec<Node>) -> Scene {
    Scene {
        schema_version: 1,
        canvas: Canvas {
            width,
            height,
            background,
        },
        rate: FrameRate::new(10, 1).unwrap(),
        duration: TimeUs(1_000_000),
        nodes,
    }
}

fn rect(id: &str, x: f64, y: f64, width: f64, height: f64, fill: [u8; 4]) -> Node {
    Node {
        id: id.to_owned(),
        rect: Rect {
            x,
            y,
            width,
            height,
        },
        fill,
        opacity: 1.0,
        translate: None,
        opacity_track: None,
        text: None,
    }
}

#[test]
fn background_creates_a_tight_rgba_frame() {
    let frame = render_frame(&scene(2, 2, [10, 20, 30, 255], vec![]), 0).unwrap();
    assert_eq!(frame.width(), 2);
    assert_eq!(frame.height(), 2);
    assert_eq!(frame.pixels(), &[10, 20, 30, 255].repeat(4));
}

#[test]
fn opaque_rectangles_are_clipped_to_the_surface() {
    let red = [255, 0, 0, 255];
    let scene = scene(
        4,
        4,
        [0, 0, 0, 255],
        vec![rect("clip", -1.0, 2.0, 3.0, 5.0, red)],
    );
    let frame = render_frame(&scene, 0).unwrap();
    for y in 0..4 {
        for x in 0..4 {
            let expected = if y >= 2 && x < 2 { red } else { [0, 0, 0, 255] };
            assert_eq!(frame.pixel(x, y), Some(expected), "pixel ({x}, {y})");
        }
    }
}

#[test]
fn source_over_uses_deterministic_integer_rounding() {
    let translucent = rect("veil", 0.0, 0.0, 1.0, 1.0, [200, 50, 100, 128]);
    let frame = render_frame(&scene(1, 1, [100, 150, 200, 255], vec![translucent]), 0).unwrap();
    assert_eq!(frame.pixel(0, 0), Some([150, 100, 150, 255]));

    let transparent = rect("ghost", 0.0, 0.0, 1.0, 1.0, [200, 50, 100, 0]);
    let untouched = render_frame(&scene(1, 1, [100, 150, 200, 255], vec![transparent]), 0).unwrap();
    assert_eq!(untouched.pixel(0, 0), Some([100, 150, 200, 255]));
}

#[test]
fn paint_order_places_later_nodes_on_top() {
    let bottom = rect("bottom", 0.0, 0.0, 1.0, 1.0, [255, 0, 0, 255]);
    let top = rect("top", 0.0, 0.0, 1.0, 1.0, [0, 0, 255, 255]);
    let frame = render_frame(&scene(1, 1, [0, 0, 0, 255], vec![bottom, top]), 0).unwrap();
    assert_eq!(frame.pixel(0, 0), Some([0, 0, 255, 255]));
}

#[test]
fn sampled_translation_and_opacity_follow_the_exact_frame_clock() {
    let mut moving = rect("moving", 0.0, 0.0, 1.0, 1.0, [255, 0, 0, 255]);
    moving.translate = Some(TranslateTrack {
        from: [0.0, 0.0],
        to: [5.0, 0.0],
        start: TimeUs(0),
        end: TimeUs(1_000_000),
        easing: Easing::Linear,
    });
    moving.opacity_track = Some(OpacityTrack {
        from: 1.0,
        to: 0.0,
        start: TimeUs(0),
        end: TimeUs(1_000_000),
        easing: Easing::Linear,
    });
    let scene = scene(10, 1, [0, 0, 0, 255], vec![moving]);
    let frame = render_frame(&scene, 5).unwrap();
    assert_eq!(frame.pixel(2, 0), Some([0, 0, 0, 255]));
    assert_eq!(frame.pixel(3, 0), Some([128, 0, 0, 255]));
}

#[test]
fn rendering_is_byte_stable_and_rejects_out_of_range_frames() {
    let scene = scene(
        3,
        2,
        [1, 2, 3, 255],
        vec![rect("a", 1.0, 0.0, 1.0, 2.0, [9, 8, 7, 200])],
    );
    assert_eq!(
        render_frame(&scene, 4).unwrap(),
        render_frame(&scene, 4).unwrap()
    );
    assert!(matches!(
        render_frame(&scene, 10),
        Err(RenderError::Scene(_))
    ));
}

#[test]
fn rgba_frame_constructor_enforces_tight_dimensions() {
    let frame = RgbaFrame::new(2, 2, vec![0; 16]).unwrap();
    assert_eq!(frame.pixel(1, 1), Some([0, 0, 0, 0]));
    assert!(RgbaFrame::new(2, 2, vec![0; 15]).is_err());
    assert!(RgbaFrame::new(u32::MAX, u32::MAX, vec![]).is_err());
}

#[test]
fn reusable_target_overwrites_every_pixel_and_matches_owned_frames() {
    let mut scene = scene(
        4,
        2,
        [10, 20, 30, 255],
        vec![rect("a", 0.0, 0.0, 1.0, 1.0, [255, 0, 0, 255])],
    );
    let mut target = RgbaFrame::new(4, 2, vec![99; 4 * 2 * 4]).unwrap();
    render_into(&scene, 0, &mut target).unwrap();
    assert_eq!(target, render_frame(&scene, 0).unwrap());

    scene.canvas.background = [1, 2, 3, 255];
    scene.nodes[0].rect.x = 3.0;
    render_into(&scene, 0, &mut target).unwrap();
    assert_eq!(target, render_frame(&scene, 0).unwrap());
    assert_eq!(target.pixel(0, 0), Some([1, 2, 3, 255]));

    let mut wrong = RgbaFrame::new(1, 1, vec![0; 4]).unwrap();
    assert!(matches!(
        render_into(&scene, 0, &mut wrong),
        Err(RenderError::OutputDimensions { .. })
    ));
}

#[test]
fn embedded_font_renders_deterministic_antialiased_text() {
    let mut label = rect("label", 2.0, 2.0, 40.0, 24.0, [0, 0, 0, 0]);
    label.text = Some(Text {
        content: "Hello, 世界".to_owned(),
        size: 16.0,
        color: [255, 255, 255, 255],
        align: TextAlign::Left,
        line_height: 1.2,
    });
    let scene = scene(100, 32, [0, 0, 0, 255], vec![label]);
    let first = render_frame(&scene, 0).unwrap();
    let lit = first
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 0)
        .count();
    assert!(
        lit > 20,
        "expected visible glyph coverage, got {lit} pixels"
    );
    assert_eq!(first, render_frame(&scene, 0).unwrap());

    let mut missing = scene;
    missing.nodes[0].text.as_mut().unwrap().content = "   ".to_owned();
    let blank = render_frame(&missing, 0).unwrap();
    assert!(
        blank
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[0] == 0)
    );
}

#[test]
fn text_wraps_and_alignment_changes_horizontal_placement() {
    let mut label = rect("label", 5.0, 2.0, 30.0, 46.0, [0, 0, 0, 0]);
    label.text = Some(Text {
        content: "one two three four".to_owned(),
        size: 12.0,
        color: [255, 255, 255, 255],
        align: TextAlign::Center,
        line_height: 1.5,
    });
    let scene = scene(48, 48, [0, 0, 0, 255], vec![label]);
    let centered = render_frame(&scene, 0).unwrap();
    let lit_rows: Vec<u32> = (0..48)
        .filter(|y| (0..48).any(|x| centered.pixel(x, *y).unwrap()[0] > 0))
        .collect();
    assert!(
        lit_rows.iter().any(|row| *row > 18),
        "expected a second wrapped line"
    );

    let mut right = scene;
    right.nodes[0].text.as_mut().unwrap().align = TextAlign::Right;
    assert_ne!(centered, render_frame(&right, 0).unwrap());
}
