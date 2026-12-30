#![allow(missing_docs)]

use renderweave_web::{
    ScriptedWebDocument, WebDocument, WebRenderOptions, render_html_at_time, render_static_html,
};

#[test]
fn ordinary_classes_variables_and_flex_render_without_a_window() {
    let html = r#"<!doctype html>
    <html><head><style>
      :root { --ink: #f8fafc; --paper: #0f172a; }
      * { box-sizing: border-box; }
      html, body { margin: 0; width: 100%; height: 100%; }
      .stage {
        width: 100vw; height: 100vh; display: flex;
        align-items: center; justify-content: center;
        background: var(--paper);
      }
      .card {
        width: 80px; height: 40px; display: grid; place-items: center;
        color: var(--ink); background: #f97316; border-radius: 8px;
        font: 700 16px sans-serif;
      }
    </style></head><body>
      <main class="stage"><div class="card">Weave</div></main>
    </body></html>"#;
    let frame = render_static_html(
        html,
        WebRenderOptions {
            width: 160,
            height: 100,
        },
    )
    .unwrap();
    assert_eq!(frame.width(), 160);
    assert_eq!(frame.height(), 100);
    let corner = frame.pixel(2, 2).unwrap();
    let center = frame.pixel(80, 50).unwrap();
    assert_ne!(
        corner, center,
        "ordinary CSS layout must visibly differ from background"
    );
    assert!(
        frame
            .pixels()
            .chunks_exact(4)
            .any(|pixel| pixel[0] > 150 && pixel[1] > 40)
    );
}

#[test]
fn invalid_surface_is_rejected() {
    assert!(
        render_static_html(
            "",
            WebRenderOptions {
                width: 0,
                height: 10
            }
        )
        .is_err()
    );
}

#[test]
fn css_animation_is_sampled_at_explicit_deterministic_times() {
    let html = r#"<!doctype html><html><head><style>
      @keyframes slide { from { transform: translateX(0px); } to { transform: translateX(90px); } }
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      .box {
        position: absolute; left: 10px; top: 20px; width: 30px; height: 20px;
        background: #ff0000; animation: slide 1s linear 0s both;
      }
    </style></head><body><div class="box"></div></body></html>"#;
    let options = WebRenderOptions {
        width: 140,
        height: 60,
    };
    let start = render_html_at_time(html, options, 0.0).unwrap();
    let middle = render_html_at_time(html, options, 0.5).unwrap();
    let end = render_html_at_time(html, options, 1.0).unwrap();
    assert_ne!(start.pixels(), middle.pixels());
    assert_ne!(middle.pixels(), end.pixels());
    assert_eq!(start, render_html_at_time(html, options, 0.0).unwrap());
    assert!(render_html_at_time(html, options, f64::NAN).is_err());
}

#[test]
fn warm_document_reuses_layout_and_renderer_across_timestamps() {
    let html = r#"<!doctype html><html><head><style>
      @keyframes fade { from { opacity: 0.1; } to { opacity: 1; } }
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      .box { width: 80px; height: 40px; background: #0ea5e9; animation: fade 1s linear 0s both; }
    </style></head><body><div class="box"></div></body></html>"#;
    let options = WebRenderOptions {
        width: 100,
        height: 60,
    };
    let mut document = WebDocument::new(html, options).unwrap();
    let first = document.render_at_time(0.0).unwrap();
    let middle = document.render_at_time(0.5).unwrap();
    let again = document.render_at_time(0.0).unwrap();
    assert_ne!(first, middle);
    assert_eq!(first, again);
    assert_eq!(document.options(), options);
}

#[test]
fn javascript_mutates_blitz_dom_and_changes_rendered_pixels() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      .box { position: absolute; left: 10px; top: 10px; width: 30px; height: 20px; background: #0ea5e9; }
    </style></head><body><div class="box"></div></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 120,
            height: 50,
        },
    )
    .unwrap();
    let initial = document.render_at_time(0.0).unwrap();
    document
        .execute(
            r"
            const box = document.querySelector('.box');
            if (!box) throw new Error('missing .box');
            box.style.setProperty('transform', 'translateX(60px)');
            setTimeout(() => box.style.setProperty('background', '#ef4444'), 50);
            ",
        )
        .unwrap();
    let moved = document.render_at_time(0.0).unwrap();
    assert_ne!(initial, moved);
    assert_eq!(document.advance_to_ms(50).unwrap(), 1);
    let recolored = document.render_at_time(0.05).unwrap();
    assert_ne!(moved, recolored);
}
