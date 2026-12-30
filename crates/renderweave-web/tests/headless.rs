#![allow(missing_docs)]

use renderweave_web::{WebRenderOptions, render_static_html};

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
