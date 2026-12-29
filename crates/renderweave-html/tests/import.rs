#![allow(missing_docs)]
#![allow(clippy::float_cmp)]

use renderweave_html::{HtmlImportError, ImportOptions, import_html};
use renderweave_ir::TimeUs;
use renderweave_render::render_frame;

fn options() -> ImportOptions {
    ImportOptions {
        width: 40,
        height: 24,
        background: [0, 0, 0, 255],
        fps_numerator: 10,
        fps_denominator: 1,
        duration_us: 1_000_000,
    }
}

#[test]
fn inline_absolute_boxes_become_the_native_scene() {
    let html = r#"<!doctype html><html><body>
      <div data-rw-id="card" style="position:absolute;left:10px;top:5px;width:20px;height:10px;background-color:#ff0000;opacity:0.5"></div>
    </body></html>"#;
    let scene = import_html(html, &options()).unwrap();
    assert_eq!(scene.canvas.width, 40);
    assert_eq!(scene.frame_count(), 10);
    assert_eq!(scene.nodes.len(), 1);
    assert_eq!(scene.nodes[0].id, "card");
    assert_eq!(scene.nodes[0].rect.x, 10.0);
    assert_eq!(scene.nodes[0].fill, [255, 0, 0, 255]);
    assert_eq!(scene.nodes[0].opacity, 0.5);

    let frame = render_frame(&scene, 0).unwrap();
    assert_eq!(frame.pixel(0, 0), Some([0, 0, 0, 255]));
    assert_eq!(frame.pixel(11, 6), Some([128, 0, 0, 255]));
}

#[test]
fn document_order_defines_paint_order_and_colour_forms_are_explicit() {
    let html = r#"<html><body>
      <div data-rw-id="back" style="position:absolute;left:0;top:0;width:4px;height:4px;background:#00ff00"></div>
      <div data-rw-id="front" style="position:absolute;left:0;top:0;width:2px;height:2px;background:rgba(0, 0, 255, 0.5)"></div>
      <div data-rw-id="hidden" style="display:none;position:static"></div>
    </body></html>"#;
    let scene = import_html(html, &options()).unwrap();
    let ids: Vec<_> = scene.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(ids, ["back", "front"]);
    assert_eq!(scene.nodes[0].rect.x, 0.0);
    assert_eq!(scene.nodes[1].fill, [0, 0, 255, 128]);
    assert_eq!(scene.nodes[1].opacity, 1.0);
    let pixel = render_frame(&scene, 0).unwrap().pixel(1, 1).unwrap();
    assert_eq!(pixel, [0, 127, 128, 255]);
}

#[test]
fn unsupported_features_are_errors_instead_of_silent_approximations() {
    let cases = [
        (
            r#"<div data-rw-id="x" style="position:relative;left:0;top:0;width:1px;height:1px;background:red"></div>"#,
            "position",
        ),
        (
            r#"<div data-rw-id="x" style="position:absolute;left:0;top:0;width:1px;height:1px;background:linear-gradient(red,blue)"></div>"#,
            "background",
        ),
        (
            r#"<div data-rw-id="x" style="position:absolute;left:5%;top:0;width:1px;height:1px;background:red"></div>"#,
            "left",
        ),
        (
            r#"<div style="position:absolute;left:0;top:0;width:1px;height:1px;background:red"></div>"#,
            "data-rw-id",
        ),
        (
            r#"<span>loose text</span><div data-rw-id="x" style="position:absolute;left:0;top:0;width:1px;height:1px;background:red"></div>"#,
            "text",
        ),
        (
            r#"<style>.x { color: red; }</style><div data-rw-id="x" style="position:absolute;left:0;top:0;width:1px;height:1px;background:red"></div>"#,
            "stylesheet",
        ),
    ];
    for (html, expected) in cases {
        let error = import_html(html, &options()).unwrap_err();
        let message = error.to_string();
        assert!(message.to_lowercase().contains(expected), "{message}");
        assert!(matches!(
            error,
            HtmlImportError::Unsupported { .. }
                | HtmlImportError::InvalidStyle { .. }
                | HtmlImportError::InvalidStylesheet { .. }
        ));
    }
}

#[test]
fn css_keyframes_compile_to_deterministic_native_tracks() {
    let html = r#"<html><head><style>
      @keyframes slide { from { transform: translateX(-4px); } to { transform: translateX(6px); } }
      @keyframes fade { from { opacity: 0.2; } to { opacity: 1; } }
    </style></head><body>
      <div data-rw-id="hero" style="position:absolute;left:10px;top:4px;width:8px;height:6px;background:#ff0000;animation: slide 1s linear 0s both, fade 1s ease-out 0s both"></div>
    </body></html>"#;
    let scene = import_html(html, &options()).unwrap();
    let node = &scene.nodes[0];
    let translate = node.translate.as_ref().unwrap();
    assert_eq!(translate.from, [-4.0, 0.0]);
    assert_eq!(translate.to, [6.0, 0.0]);
    assert_eq!(translate.start, TimeUs(0));
    assert_eq!(translate.end, TimeUs(1_000_000));
    let opacity = node.opacity_track.as_ref().unwrap();
    assert_eq!(opacity.from, 0.2);
    assert_eq!(opacity.to, 1.0);
    assert_eq!(
        opacity.easing,
        renderweave_ir::Easing::CubicBezier([0.0, 0.0, 0.58, 1.0])
    );
    assert_eq!(scene.frame_count(), 10);
    let frame = render_frame(&scene, 0).unwrap();
    assert_eq!(frame.pixel(6, 5), Some([51, 0, 0, 255]));
}

#[test]
fn css_translate_y_and_two_axis_translate_compile_to_two_dimensional_tracks() {
    let html = r#"<style>
      @keyframes rise { from { transform: translateY(8px); } to { transform: translateY(-2px); } }
      @keyframes diagonal { from { transform: translate(1px, 2px); } to { transform: translate(5px, 9px); } }
    </style>
    <div data-rw-id="rise" style="position:absolute;left:0;top:0;width:2px;height:2px;background:red;animation: rise 1s linear 0s both"></div>
    <div data-rw-id="diagonal" style="position:absolute;left:0;top:0;width:2px;height:2px;background:blue;animation: diagonal 1s linear 0s both"></div>"#;
    let scene = import_html(html, &options()).unwrap();
    assert_eq!(scene.nodes[0].translate.as_ref().unwrap().from, [0.0, 8.0]);
    assert_eq!(scene.nodes[0].translate.as_ref().unwrap().to, [0.0, -2.0]);
    assert_eq!(scene.nodes[1].translate.as_ref().unwrap().from, [1.0, 2.0]);
    assert_eq!(scene.nodes[1].translate.as_ref().unwrap().to, [5.0, 9.0]);
}

#[test]
fn owned_html_text_compiles_to_embedded_font_node() {
    let html = r#"<div data-rw-id="title" style="position:absolute;left:4px;top:2px;width:80px;height:24px;font-size:16px;color:#ffffff">Hello</div>"#;
    let scene = import_html(html, &options()).unwrap();
    let node = &scene.nodes[0];
    assert_eq!(node.fill[3], 0);
    let text = node.text.as_ref().unwrap();
    assert_eq!(text.content, "Hello");
    assert_eq!(text.size, 16.0);
    assert_eq!(text.color, [255, 255, 255, 255]);
    let frame = render_frame(&scene, 0).unwrap();
    assert!(
        frame
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[0] > 0)
    );
}
