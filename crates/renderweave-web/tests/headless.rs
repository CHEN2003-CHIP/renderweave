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
