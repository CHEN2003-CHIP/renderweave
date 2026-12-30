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

#[test]
fn cssom_geometry_computed_styles_and_inline_styles_come_from_blitz_layout() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      .box {
        position: absolute; left: 20px; top: 25px; width: 40px; height: 30px;
        box-sizing: border-box; opacity: 0.25; transform: translateX(12px);
        background: #f97316;
      }
    </style></head><body><div class="box"></div></body></html>"#;
    let document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 180,
            height: 90,
        },
    )
    .unwrap();

    document
        .execute(
            r"
            const box = document.querySelector('.box');
            const rect = box.getBoundingClientRect();
            if (rect.x !== 32 || rect.y !== 25 || rect.width !== 40 || rect.height !== 30) {
                throw new Error('wrong transformed rect: ' + JSON.stringify(rect));
            }
            const computed = getComputedStyle(box);
            if (computed.width !== '40px' || computed.height !== '30px' || computed.opacity !== '0.25') {
                throw new Error('wrong used geometry styles: ' + computed.width + '/' + computed.height + '/' + computed.opacity);
            }
            if (!computed.transform.startsWith('matrix(') || !computed.transform.includes('12')) {
                throw new Error('wrong computed transform: ' + computed.transform);
            }
            if (box.style.width !== '' || box.style.getPropertyValue('opacity') !== '') {
                throw new Error('computed cascade leaked into the inline style declaration');
            }

            box.style.left = '35px';
            box.style.setProperty('--accent', '#38bdf8');
            if (box.style.left !== '35px' || box.style.getPropertyValue('--accent') !== '#38bdf8') {
                throw new Error('inline CSSStyleDeclaration did not round-trip');
            }
            const moved = box.getBoundingClientRect();
            if (moved.x !== 47 || moved.y !== 25) throw new Error('inline left did not relayout');

            computed.width = '100px';
            if (box.getBoundingClientRect().width !== 40) throw new Error('computed style mutated layout');
            ",
        )
        .unwrap();
}

#[test]
fn nested_css_transforms_are_reflected_by_bounding_client_rect() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; }
      .parent { position: absolute; left: 20px; top: 25px; width: 100px; height: 50px; transform: translateX(10px); }
      .child { position: absolute; left: 5px; top: 6px; width: 40px; height: 30px; transform: translateX(7px); }
    </style></head><body><div class="parent"><div class="child"></div></div></body></html>"#;
    let document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 180,
            height: 90,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const parent = document.querySelector('.parent').getBoundingClientRect();
            const child = document.querySelector('.child').getBoundingClientRect();
            if (parent.x !== 30 || parent.y !== 25) throw new Error('wrong parent rect: ' + JSON.stringify(parent));
            if (child.x !== 42 || child.y !== 31 || child.width !== 40 || child.height !== 30) {
                throw new Error('ancestor and local transforms were not accumulated: ' + JSON.stringify(child));
            }
            ",
        )
        .unwrap();
}

#[test]
fn dom_tree_attributes_classes_text_and_inner_html_round_trip() {
    let html = r#"<!doctype html><html><body><section id="host" class="host"><span class="old">old</span></section></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 160,
            height: 80,
        },
    )
    .unwrap();
    let before = document.render_at_time(0.0).unwrap();
    document
        .execute(
            r#"
            const host = document.getElementById('host');
            host.classList.add('active', 'wide');
            if (!host.classList.contains('active') || host.classList.toggle('active', false) ||
                host.className !== 'host wide') throw new Error('classList failed');

            const child = document.createElement('div');
            child.id = 'made';
            child.className = 'item';
            child.style.cssText = 'position:absolute;left:12px;top:8px;width:70px;height:35px;background:#f97316';
            child.textContent = 'Hello';
            host.appendChild(child);
            if (document.querySelector('#made') !== child || child.parentNode !== host ||
                host.children.length !== 2 || host.firstElementChild.localName !== 'span') {
                throw new Error('tree insertion or identity failed');
            }
            if (child.textContent !== 'Hello' || child.outerHTML !== '<div id="made" class="item" style="position: absolute; left: 12px; top: 8px; width: 70px; height: 35px; background: rgb(249, 115, 22);">Hello</div>') {
                throw new Error('node serialization failed: ' + child.outerHTML);
            }
            child.setAttribute('data-ready', 'yes');
            if (!child.hasAttribute('data-ready') || child.getAttribute('data-ready') !== 'yes') throw new Error('attributes failed');
            child.removeAttribute('data-ready');
            if (child.getAttribute('data-ready') !== null) throw new Error('attribute removal failed');

            const second = document.createElement('p');
            second.className = 'second';
            host.insertBefore(second, child);
            if (host.children[1] !== second || host.children[2] !== child) throw new Error('insertBefore failed');
            host.removeChild(second);
            if (second.parentNode !== null || document.querySelector('.second') !== null) throw new Error('removeChild failed');

            host.innerHTML = '<em class="fresh">Replaced</em>';
            if (document.querySelector('.old') !== null || document.querySelector('.fresh').textContent !== 'Replaced') {
                throw new Error('innerHTML mutation failed');
            }
            document.querySelector('.fresh').textContent = 'Changed';
            if (document.querySelector('.fresh').textContent !== 'Changed') throw new Error('textContent mutation failed');
            "#,
        )
        .unwrap();
    let after = document.render_at_time(0.0).unwrap();
    assert_ne!(before, after);
}

#[test]
fn canvas_2d_draws_through_a_blitz_widget_and_samples_explicit_frames() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { position: absolute; left: 10px; top: 10px; width: 80px; height: 50px; }
    </style></head><body><canvas width="80" height="50"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 100,
            height: 70,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const canvas = document.querySelector('canvas');
            if (canvas.width !== 80 || canvas.height !== 50) throw new Error('canvas dimensions');
            const context = canvas.getContext('2d');
            if (!context || context !== canvas.getContext('2d')) throw new Error('2d context identity');
            context.fillStyle = '#123456';
            context.fillRect(0, 0, 80, 50);
            context.fillStyle = 'rgb(249, 115, 22)';
            context.fillRect(5, 5, 20, 15);
            ",
        )
        .unwrap();
    let first = document.render_at_time(0.0).unwrap();
    assert_eq!(first.pixel(15, 15), Some([249, 115, 22, 255]));
    assert_eq!(first.pixel(50, 50), Some([18, 52, 86, 255]));
    assert_eq!(first.pixel(2, 2), Some([0, 0, 0, 255]));

    document
        .execute(
            r"
            const sample = context.getImageData(5, 5, 1, 1);
            if (sample.width !== 1 || sample.height !== 1 || sample.data.length !== 4 ||
                sample.data[0] !== 249 || sample.data[1] !== 115 || sample.data[2] !== 22 || sample.data[3] !== 255) {
                throw new Error('getImageData returned wrong pixels: ' + Array.from(sample.data));
            }
            context.putImageData(new ImageData(new Uint8ClampedArray([10, 20, 30, 255]), 1, 1), 1, 1);
            ",
        )
        .unwrap();
    let edited = document.render_at_time(0.5).unwrap();
    assert_eq!(edited.pixel(11, 11), Some([10, 20, 30, 255]));

    document
        .execute(
            r"
            context.globalAlpha = 1;
            context.clearRect(0, 0, 80, 50);
            context.fillStyle = '#0ea5e9';
            context.beginPath();
            context.arc(40, 25, 15, 0, Math.PI * 2);
            context.fill();
            ",
        )
        .unwrap();
    let second = document.render_at_time(1.0).unwrap();
    assert_ne!(first, second);
    let center = second.pixel(50, 35).unwrap();
    assert!(
        center[2] > 200 && center[0] < 40,
        "unexpected circle center: {center:?}"
    );
    assert_eq!(second.pixel(15, 15), Some([0, 0, 0, 255]));
}

#[test]
fn canvas_2d_preserves_transform_clip_and_resize_semantics() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 100px; height: 60px; }
    </style></head><body><canvas width="100" height="60"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 120,
            height: 80,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const canvas = document.querySelector('canvas');
            if (!(canvas instanceof HTMLCanvasElement) || !(canvas.getContext('2d') instanceof CanvasRenderingContext2D)) {
                throw new Error('canvas constructors are not exposed');
            }
            const ctx = canvas.getContext('2d');
            ctx.fillStyle = '#101010';
            ctx.fillRect(0, 0, 100, 60);
            ctx.save();
            ctx.translate(10, 10);
            ctx.fillStyle = '#ff0000';
            ctx.fillRect(0, 0, 30, 20);
            ctx.restore();
            ctx.fillStyle = '#0000ff';
            ctx.fillRect(0, 0, 8, 8);
            ctx.save();
            ctx.beginPath();
            ctx.rect(20, 10, 20, 20);
            ctx.clip();
            ctx.fillStyle = '#00ff00';
            ctx.fillRect(0, 0, 100, 60);
            ctx.restore();
            ",
        )
        .unwrap();
    let first = document.render_at_time(0.0).unwrap();
    assert_eq!(first.pixel(15, 25), Some([255, 0, 0, 255]));
    assert_eq!(first.pixel(4, 4), Some([0, 0, 255, 255]));
    assert_eq!(first.pixel(35, 25), Some([0, 255, 0, 255]));
    assert_eq!(first.pixel(50, 25), Some([16, 16, 16, 255]));
    assert_eq!(first.pixel(15, 50), Some([16, 16, 16, 255]));

    document
        .execute(
            r"
            canvas.width = 40;
            canvas.height = 30;
            if (canvas.width !== 40 || canvas.height !== 30) throw new Error('resize dimensions');
            ctx.fillStyle = '#ffff00';
            ctx.fillRect(0, 0, 40, 30);
            const unsupported = canvas.getContext('webgl');
            if (unsupported !== null) throw new Error('webgl must not be fabricated');
            ",
        )
        .unwrap();
    let resized = document.render_at_time(0.0).unwrap();
    // The CSS box remains 100x60, so the 40x30 backing store is sampled across it.
    assert_eq!(resized.pixel(90, 50), Some([255, 255, 0, 255]));
    document
        .execute(
            "if (!__rw_console_messages.some(message => message.includes(\"'webgl' is not implemented\"))) throw new Error('missing webgl capability report');",
        )
        .unwrap();
}
