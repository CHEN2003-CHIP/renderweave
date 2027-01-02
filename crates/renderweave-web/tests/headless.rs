#![allow(missing_docs)]

use renderweave_web::{
    ScriptedWebDocument, WebDocument, WebRenderOptions, render_html_at_time, render_static_html,
};
use std::path::Path;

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
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[0] > 150 && pixel[1] > 40)
    );
}

#[test]
fn element_siblings_preserve_gsap_reparent_position() {
    let html = r#"<!doctype html><html><body><div id="parent">text<span id="first"></span>middle<b id="second"></b>tail</div></body></html>"#;
    let document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 20,
            height: 20,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const parent = document.getElementById('parent');
            const first = document.getElementById('first');
            const second = document.getElementById('second');
            if (first.previousSibling.nodeType !== 3 || first.nextSibling.nodeType !== 3) throw new Error('text sibling traversal drifted');
            if (first.previousElementSibling !== null || first.nextElementSibling !== second || second.previousElementSibling !== first) throw new Error('element sibling traversal drifted');
            // GSAP temporarily reparents a target for percentage measurement,
            // records its nextElementSibling, then restores it with insertBefore.
            const anchor = first.nextElementSibling;
            document.documentElement.appendChild(first);
            parent.insertBefore(first, anchor);
            if (parent.children[0] !== first || parent.children[1] !== second) throw new Error('temporary reparenting changed element order');
            ",
        )
        .unwrap();
}

#[test]
fn inline_svg_fill_current_color_uses_inherited_color() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 20px; height: 20px; overflow: hidden; background: #000; }
      .icon { width: 20px; height: 20px; color: #fff; }
      svg { display: block; width: 20px; height: 20px; }
    </style></head><body><div class="icon"><svg viewBox="0 0 10 10"><path d="M0 0H10V10H0Z" fill="currentColor"/></svg></div></body></html>"#;
    let frame = render_static_html(
        html,
        WebRenderOptions {
            width: 20,
            height: 20,
        },
    )
    .unwrap();
    assert_eq!(
        frame.pixel(10, 10),
        Some([255, 255, 255, 255]),
        "computed fill:currentcolor must not override the inherited current color"
    );
}

#[test]
fn filtered_svg_background_restores_tiled_procedural_grain() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 64px; height: 64px; overflow: hidden; background: #f5f0e0; }
      .grain {
        position: absolute; inset: -16px; width: 96px; height: 96px; opacity: 0.15;
        background: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='32' height='32'%3E%3Cfilter id='grain' x='0' y='0' width='100%25' height='100%25'%3E%3CfeTurbulence type='fractalNoise' baseFrequency='0.65' numOctaves='3' stitchTiles='stitch'/%3E%3CfeColorMatrix values='0 0 0 0 1 0 0 0 0 1 0 0 0 0 1 1 0 0 0 -0.37'/%3E%3C/filter%3E%3Crect width='100%25' height='100%25' filter='url(%23grain)'/%3E%3C/svg%3E");
      }
    </style></head><body><div class="grain"></div></body></html>"#;
    let options = WebRenderOptions {
        width: 64,
        height: 64,
    };
    let first = render_static_html(html, options).unwrap();
    let second = render_static_html(html, options).unwrap();
    assert_eq!(first.pixels(), second.pixels());
    let blue = first
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| f64::from(pixel[2]))
        .collect::<Vec<_>>();
    let pixel_count = f64::from(u32::try_from(blue.len()).unwrap());
    let mean = blue.iter().sum::<f64>() / pixel_count;
    let variance = blue.iter().map(|value| (value - mean).powi(2)).sum::<f64>() / pixel_count;
    assert!(
        variance.sqrt() > 0.1,
        "the filtered SVG background must retain visible tiled turbulence, got blue standard deviation {}",
        variance.sqrt()
    );
}

#[test]
fn container_drop_shadow_preserves_source_and_paints_offset_shadow() {
    let html = include_str!("../../../fixtures/web/css-container-drop-shadow.html");
    let frame = render_static_html(
        html,
        WebRenderOptions {
            width: 192,
            height: 144,
        },
    )
    .unwrap();
    assert_eq!(
        frame.pixel(96, 45),
        Some([255, 255, 255, 255]),
        "the filter layer must retain the upper sticker content"
    );
    assert_eq!(
        frame.pixel(96, 106),
        Some([0, 87, 255, 255]),
        "the original sticker must composite above its shadow"
    );
    assert_eq!(
        frame.pixel(96, 110),
        Some([155, 189, 255, 255]),
        "the offset container shadow must match the Chrome oracle sample"
    );
}

#[test]
fn composition_initializes_timeline_registry_before_author_scripts() {
    let html = r#"<!doctype html><html><body>
      <main data-composition-id="probe"></main>
      <script>
        window.__timelines.probe = 'registered-before-script';
        globalThis.__timelineRegistryMarker = window.__timelines.probe;
      </script>
    </body></html>"#;
    let document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 20,
            height: 20,
        },
    )
    .unwrap();
    document
        .execute(
            r"if (globalThis.__timelineRegistryMarker !== 'registered-before-script') throw new Error('timeline registry was not initialized before author scripts');",
        )
        .unwrap();
}

#[test]
fn abort_controller_and_dataset_match_element_contracts() {
    let html =
        r#"<!doctype html><html><body><div id="probe" data-renderer="raster"></div></body></html>"#;
    let document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 20,
            height: 20,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const probe = document.getElementById('probe');
            if (probe.dataset.renderer !== 'raster') throw new Error('dataset getter drifted');
            probe.dataset.sampleCount = '64';
            if (probe.getAttribute('data-sample-count') !== '64' || probe.dataset.sampleCount !== '64') throw new Error('dataset setter drifted');
            delete probe.dataset.sampleCount;
            if (probe.hasAttribute('data-sample-count')) throw new Error('dataset delete drifted');
            const controller = new AbortController();
            let aborts = 0;
            controller.signal.addEventListener('abort', () => { aborts++; }, { once: true });
            controller.abort('stop');
            controller.abort('again');
            if (!controller.signal.aborted || controller.signal.reason !== 'stop' || aborts !== 1) throw new Error('AbortController state drifted');
            ",
        )
        .unwrap();
}

#[test]
fn webgl2_vertex_array_objects_preserve_layout_and_element_buffer_state() {
    let html = r#"<!doctype html><html><body><canvas id="gl" width="8" height="8"></canvas></body></html>"#;
    let document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 8,
            height: 8,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const gl = document.getElementById('gl').getContext('webgl2');
            if (!gl) throw new Error('webgl2 context unavailable');
            const vao = gl.createVertexArray();
            if (!(vao instanceof WebGLVertexArrayObject) || !gl.isVertexArray(vao)) throw new Error('VAO identity drifted');
            const positions = gl.createBuffer();
            const indices = gl.createBuffer();
            gl.bindVertexArray(vao);
            gl.bindBuffer(gl.ARRAY_BUFFER, positions);
            gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, indices);
            gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 12, 0);
            gl.enableVertexAttribArray(0);
            if (gl.getParameter(gl.VERTEX_ARRAY_BINDING) !== vao) throw new Error('VAO binding was not recorded');
            gl.bindVertexArray(null);
            if (gl.getParameter(gl.VERTEX_ARRAY_BINDING) !== null || gl.getParameter(gl.ELEMENT_ARRAY_BUFFER_BINDING) !== null) throw new Error('default VAO state leaked');
            gl.bindVertexArray(vao);
            if (gl.getParameter(gl.ELEMENT_ARRAY_BUFFER_BINDING) !== indices) throw new Error('element buffer state was not restored');
            gl.deleteVertexArray(vao);
            if (gl.isVertexArray(vao) || gl.getParameter(gl.VERTEX_ARRAY_BINDING) !== null) throw new Error('deleted VAO remained bound');
            if (gl.getError() !== gl.NO_ERROR) throw new Error('VAO operations produced a GL error');
            ",
        )
        .unwrap();
}

#[test]
fn hyperframes_seek_waits_for_promises_settled_by_virtual_timers() {
    let html = r#"<!doctype html><html><body><div id="frame" style="width:4px;height:4px;background:#000"></div><script>
        window.addEventListener('hf-seek', event => {
            event.detail.waitUntil(new Promise(resolve => setTimeout(() => {
                document.getElementById('frame').style.background = '#22c55e';
                globalThis.__seekTime = event.detail.time;
                globalThis.__seekSettled = true;
                resolve();
            }, 10)));
        });
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 4,
            height: 4,
        },
    )
    .unwrap();
    document.sample_at_time(0.25).unwrap();
    document
        .execute(
            "if (__seekSettled !== true || __seekTime !== 0.25) throw new Error('hf-seek did not settle its explicit time');",
        )
        .unwrap();
}

#[test]
fn webgl2_float_texture_upload_and_immutable_storage_are_available() {
    let html = r#"<!doctype html><html><body><canvas id="gl" width="8" height="8"></canvas></body></html>"#;
    let document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 8,
            height: 8,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const gl = document.getElementById('gl').getContext('webgl2');
            const data = gl.createTexture();
            gl.bindTexture(gl.TEXTURE_2D, data);
            gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA32F, 2, 1, 0, gl.RGBA, gl.FLOAT, new Float32Array([1, 0, 0, 1, 0, 1, 0, 1]));
            if (gl.getError() !== gl.NO_ERROR) throw new Error('float texture upload failed');
            const target = gl.createTexture();
            const framebuffer = gl.createFramebuffer();
            gl.bindTexture(gl.TEXTURE_2D, target);
            gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA16F, 4, 4);
            gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
            gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, target, 0);
            if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) throw new Error('immutable render target is incomplete');
            if (gl.getError() !== gl.NO_ERROR) throw new Error('WebGL2 storage produced an error');
            ",
        )
        .unwrap();
}

#[test]
fn relative_external_module_entry_imports_from_its_own_directory() {
    let document = ScriptedWebDocument::from_file(
        Path::new("../../fixtures/web/module-loader.html"),
        WebRenderOptions {
            width: 80,
            height: 40,
        },
    )
    .unwrap();
    document
        .execute(
            "if (__moduleWebOrder.join(',') !== 'classic,helper,main:42,inline:42,DOMContentLoaded') throw new Error('relative module graph failed');",
        )
        .unwrap();
}

#[test]
fn text_filter_drop_shadow_list_paints_offsets() {
    let html = r"<!doctype html><html><head><style>
      html, body { margin: 0; width: 180px; height: 70px; overflow: hidden; background: #000; }
      h1 {
        margin: 4px; color: #ff2d8a; font: 900 48px Arial; white-space: nowrap;
        filter: drop-shadow(6px 6px 0 #fff) drop-shadow(10px 10px 0 rgba(0, 0, 0, 0.2));
      }
    </style></head><body><h1>M</h1></body></html>";
    let frame = render_static_html(
        html,
        WebRenderOptions {
            width: 180,
            height: 70,
        },
    )
    .unwrap();
    let white_shadow_pixels = frame
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 240 && pixel[1] > 240 && pixel[2] > 240)
        .count();
    assert!(
        white_shadow_pixels > 50,
        "the first drop-shadow must paint a visible white glyph offset"
    );
}

#[test]
fn replaced_image_widget_clips_to_css_border_radius() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 64px; height: 64px; overflow: hidden; background: #0000ff; }
      img {
        display: block; width: 40px; height: 40px; margin: 12px;
        border-radius: 20px; background: #0000ff;
      }
    </style></head><body>
      <img src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAACgAAAAoCAYAAACM/rhtAAAARUlEQVR4nO3OMQGAMBAAsQf/nh8JDDe0Q6Igz87sXOw9HfgjWAlWgpVgJVgJVoKVYCVYCVaClWAlWAlWgpVgJVgJVoLVByNHAk7K4G19AAAAAElFTkSuQmCC">
    </body></html>"#;
    let frame = render_static_html(
        html,
        WebRenderOptions {
            width: 64,
            height: 64,
        },
    )
    .unwrap();
    assert_eq!(
        frame.pixel(15, 15),
        Some([0, 0, 255, 255]),
        "the replaced image must not paint into a rounded corner"
    );
    assert_eq!(frame.pixel(32, 32), Some([255, 0, 0, 255]));
    assert_eq!(frame.pixel(20, 20), Some([255, 0, 0, 255]));
    assert_eq!(
        frame.pixel(14, 32),
        Some([255, 0, 0, 255]),
        "a border-style of none must not inset replacement content"
    );
}

#[test]
fn replaced_image_content_is_inset_by_the_css_border() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 96px; height: 64px; overflow: hidden; background: #0000ff; }
      img {
        display: block; box-sizing: border-box; width: 40px; height: 24px; margin: 10px;
        border: 4px solid #000000;
      }
    </style></head><body>
      <img src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAABCAIAAAB2XpiaAAAAFUlEQVR4nGP4z8DA8J+BgeH///8MABzwBPw1qFalAAAAAElFTkSuQmCC">
    </body></html>"#;
    let frame = render_static_html(
        html,
        WebRenderOptions {
            width: 96,
            height: 64,
        },
    )
    .unwrap();
    assert_eq!(frame.pixel(8, 8), Some([0, 0, 255, 255]));
    assert_eq!(frame.pixel(12, 20), Some([0, 0, 0, 255]));
    let red = frame.pixel(18, 20).unwrap();
    assert!(red[0] > 200 && red[1] < 64 && red[2] == 0, "{red:?}");
    let green = frame.pixel(24, 20).unwrap();
    assert!(
        green[0] < 64 && green[1] > 200 && green[2] == 0,
        "{green:?}"
    );
    let blue = frame.pixel(33, 20).unwrap();
    assert!(blue[0] == 0 && blue[1] < 64 && blue[2] > 200, "{blue:?}");
    let yellow = frame.pixel(42, 20).unwrap();
    assert!(
        yellow[0] > 200 && yellow[1] > 200 && yellow[2] == 0,
        "{yellow:?}"
    );
    assert_eq!(frame.pixel(48, 20), Some([0, 0, 0, 255]));
    assert_eq!(frame.pixel(42, 34), Some([0, 0, 255, 255]));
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
            const mixedContext = canvas.getContext('webgl');
            if (mixedContext !== null) throw new Error('a canvas returned a second context kind');
            ",
        )
        .unwrap();
    let resized = document.render_at_time(0.0).unwrap();
    // The CSS box remains 100x60, so the 40x30 backing store is sampled across it.
    assert_eq!(resized.pixel(90, 50), Some([255, 255, 0, 255]));
}

#[test]
fn document_classic_scripts_run_in_order_with_microtasks_and_local_sources() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/scripted-page.html");
    let mut document = ScriptedWebDocument::from_file(
        fixture,
        WebRenderOptions {
            width: 160,
            height: 60,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            if (__scriptOrder.join(',') !== 'inline,microtask,external,DOMContentLoaded,load') {
                throw new Error('wrong script/microtask order: ' + __scriptOrder.join(','));
            }
            if (__readyStates.join(',') !== 'loading,loading,loading,interactive,complete') {
                throw new Error('wrong document readyState progression: ' + __readyStates.join(','));
            }
            if (__inlineScriptId !== 'inline-script' || __externalScriptId !== 'external-script') {
                throw new Error('document.currentScript was wrong');
            }
            if (document.currentScript !== null) throw new Error('currentScript leaked after execution');
            if (__moduleRan !== true) throw new Error('static module script did not execute');
            if (document.getElementById('label').textContent !== 'loaded externally') {
                throw new Error('external local script did not mutate the DOM');
            }
            ",
        )
        .unwrap();
    assert!(
        !document
            .diagnostics()
            .iter()
            .any(|message| message.contains("module"))
    );
    let initial = document.render_at_time(0.0).unwrap();
    assert_eq!(initial.pixel(30, 15), Some([249, 115, 22, 255]));
    assert_eq!(document.advance_to_ms(25).unwrap(), 1);
    let timer = document.render_at_time(0.025).unwrap();
    assert_eq!(timer.pixel(30, 15), Some([34, 197, 94, 255]));
    document
        .execute("if (__scriptOrder.join(',') !== 'inline,microtask,external,DOMContentLoaded,load,timer') throw new Error('timer order')")
        .unwrap();
}

#[test]
fn dynamic_classic_scripts_execute_in_queue_order_with_nested_insertions_and_load() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/dynamic-loader.html");
    let document = ScriptedWebDocument::from_file(
        fixture,
        WebRenderOptions {
            width: 80,
            height: 40,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const expected = 'initial:start,after-append,external-dynamic:loading,external-onload:dynamic-external,inline-dynamic:dynamic-inline,dynamic-module,nested-dynamic:dynamic-nested,DOMContentLoaded,window-load';
            if (__scriptOrder.join(',') !== expected) {
                throw new Error('wrong dynamic script order: ' + __scriptOrder.join(','));
            }
            if (__externalDynamicId !== 'dynamic-external') throw new Error('dynamic external currentScript');
            if (__dynamicModuleRan !== true) throw new Error('dynamic module script did not execute');
            if (document.currentScript !== null) throw new Error('currentScript leaked after dynamic script');
            ",
        )
        .unwrap();
    assert_eq!(document.diagnostics(), [] as [std::string::String; 0]);
}

#[test]
fn network_script_sources_are_reported_and_inline_scripts_still_run() {
    let html = r#"<!doctype html><html><body>
      <script src="https://example.invalid/remote.js"></script>
      <script>globalThis.__inlineAfterRemote = 42;</script>
      <script type="application/json">{"ignored":true}</script>
    </body></html>"#;
    let document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 64,
            height: 32,
        },
    )
    .unwrap();
    document
        .execute(
            "if (__inlineAfterRemote !== 42) throw new Error('later inline script did not run')",
        )
        .unwrap();
    document
        .execute(
            "const inserted = document.createElement('script'); inserted.textContent = 'globalThis.__dynamicRan = true'; document.body.appendChild(inserted);",
        )
        .unwrap();
    document
        .execute("if (__dynamicRan !== true) throw new Error('dynamic inline script did not run')")
        .unwrap();
    let diagnostics = document.diagnostics();
    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("https://example.invalid/remote.js"))
    );
    assert!(
        !diagnostics
            .iter()
            .any(|message| message.contains("application/json"))
    );
    assert!(
        !diagnostics
            .iter()
            .any(|message| message.contains("dynamic script"))
    );
    let structured = document.structured_diagnostics();
    assert!(structured.iter().any(|diagnostic| {
        diagnostic.code == "remote_classic_script_skipped"
            && diagnostic.category == "script_compatibility"
            && diagnostic.severity == "warning"
            && diagnostic.requires_browser_fallback
    }));
    let summary = document.diagnostic_summary();
    assert_eq!(summary.schema, "renderweave.web-diagnostics.v1");
    assert!(summary.evaluated);
    assert!(summary.requires_browser_fallback);
    assert_eq!(summary.counts["remote_classic_script_skipped"], 1);
    assert_eq!(summary.total_events, summary.events.len());
    assert_eq!(summary.omitted_events, 0);
}

#[test]
fn canvas_2d_gradients_paint_and_preserve_gradient_identity_across_restore() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 100px; height: 40px; }
    </style></head><body><canvas width="100" height="40"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 100,
            height: 40,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            const linear = ctx.createLinearGradient(0, 0, 100, 0);
            if (!(linear instanceof CanvasGradient)) throw new Error('gradient type');
            linear.addColorStop(1, '#0000ff');
            linear.addColorStop(0, '#ff0000');
            ctx.fillStyle = linear;
            if (ctx.fillStyle !== linear) throw new Error('gradient identity getter/setter');
            ctx.fillRect(0, 0, 100, 40);
            ctx.save();
            ctx.fillStyle = '#00ff00';
            ctx.restore();
            if (ctx.fillStyle !== linear) throw new Error('gradient identity was not restored');

            let badOffset = false;
            try { linear.addColorStop(1.5, 'red'); } catch (error) { badOffset = error.name === 'IndexSizeError'; }
            if (!badOffset) throw new Error('invalid gradient offset was accepted');
            let badColor = false;
            try { linear.addColorStop(0.5, 'not-a-color'); } catch (error) { badColor = error.name === 'SyntaxError'; }
            if (!badColor) throw new Error('invalid gradient color was accepted');
            const ring = ctx.createRadialGradient(50, 20, 5, 50, 20, 20);
            if (!(ring instanceof CanvasGradient)) throw new Error('concentric non-zero radial gradient was rejected');
            const offCenter = ctx.createRadialGradient(40, 20, 1, 50, 20, 20);
            offCenter.addColorStop(0, '#ffffff'); offCenter.addColorStop(1, '#1d4ed8');
            if (!(offCenter instanceof CanvasGradient)) throw new Error('off-center radial gradient was rejected');
            ",
        )
        .unwrap();
    let linear_frame = document.render_at_time(0.0).unwrap();
    let left = linear_frame.pixel(5, 20).unwrap();
    let middle = linear_frame.pixel(50, 20).unwrap();
    let right = linear_frame.pixel(95, 20).unwrap();
    assert!(left[0] > 220 && left[2] < 30, "left stop: {left:?}");
    assert!(right[2] > 220 && right[0] < 30, "right stop: {right:?}");
    assert!(
        middle[0] > 90 && middle[0] < 165 && middle[2] > 90 && middle[2] < 165,
        "middle: {middle:?}"
    );

    document
        .execute(
            r"
            ctx.clearRect(0, 0, 100, 40);
            const radial = ctx.createRadialGradient(50, 20, 0, 50, 20, 20);
            radial.addColorStop(0, 'white');
            radial.addColorStop(1, 'black');
            ctx.fillStyle = radial;
            ctx.fillRect(0, 0, 100, 40);
            ",
        )
        .unwrap();
    let radial_frame = document.render_at_time(1.0).unwrap();
    let center = radial_frame.pixel(50, 20).unwrap();
    let corner = radial_frame.pixel(2, 2).unwrap();
    assert!(
        center[0] > 235 && center[1] > 235 && center[2] > 235,
        "radial center: {center:?}"
    );
    assert!(
        corner[0] < 15 && corner[1] < 15 && corner[2] < 15,
        "radial edge: {corner:?}"
    );

    document
        .execute(
            r"
            ctx.clearRect(0, 0, 100, 40);
            const annulus = ctx.createRadialGradient(50, 20, 5, 50, 20, 20);
            annulus.addColorStop(0, 'white');
            annulus.addColorStop(1, 'black');
            ctx.fillStyle = annulus;
            ctx.fillRect(0, 0, 100, 40);
            ",
        )
        .unwrap();
    let ring_frame = document.render_at_time(2.0).unwrap();
    assert_eq!(ring_frame.pixel(50, 20), Some([255, 255, 255, 255]));
    let ring_middle = ring_frame.pixel(60, 20).unwrap();
    assert!(
        (130..=210).contains(&ring_middle[0])
            && ring_middle[0] == ring_middle[1]
            && ring_middle[1] == ring_middle[2],
        "annular gradient midpoint: {ring_middle:?}"
    );
    assert_eq!(ring_frame.pixel(80, 20), Some([0, 0, 0, 255]));
}

#[test]
fn canvas_2d_strokes_honor_dash_patterns_offsets_and_save_restore() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 100px; height: 20px; }
    </style></head><body><canvas width="100" height="20"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 100,
            height: 20,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            ctx.fillStyle = '#101010'; ctx.fillRect(0, 0, 100, 20);
            ctx.strokeStyle = '#ffffff'; ctx.lineWidth = 2;
            ctx.beginPath(); ctx.moveTo(0, 10); ctx.lineTo(100, 10);
            ctx.setLineDash([10, 10]); ctx.stroke();
            if (ctx.getLineDash().join(',') !== '10,10') throw new Error('dash getter');
            ctx.save(); ctx.setLineDash([5]);
            if (ctx.getLineDash().join(',') !== '5,5') throw new Error('odd dash was not duplicated');
            ctx.setLineDash([]); ctx.restore();
            if (ctx.getLineDash().join(',') !== '10,10') throw new Error('dash state was not restored');
            let invalid = false;
            try { ctx.setLineDash([1, -1]); } catch (error) { invalid = error instanceof TypeError; }
            if (!invalid) throw new Error('negative dash value was accepted');
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(5, 10), Some([255, 255, 255, 255]));
    assert_eq!(frame.pixel(15, 10), Some([16, 16, 16, 255]));
    assert_eq!(frame.pixel(25, 10), Some([255, 255, 255, 255]));
}

#[test]
fn canvas_2d_fill_text_uses_system_fonts_metrics_alignment_and_transforms() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 160px; height: 64px; }
    </style></head><body><canvas width="160" height="64"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 160,
            height: 64,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            ctx.font = '700 36px Arial';
            const measured = ctx.measureText('Hello');
            if (!(measured.width > 55 && measured.width < 150) || !(measured.actualBoundingBoxAscent > 25) || !(measured.actualBoundingBoxDescent > 0)) {
                throw new Error('unexpected text metrics: ' + JSON.stringify(measured));
            }
            ctx.fillStyle = '#ffffff';
            ctx.fillText('Hello', 10, 46);
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    let mut count = 0_usize;
    let mut min_x = u32::MAX;
    let mut max_x = 0;
    let mut min_y = u32::MAX;
    let mut max_y = 0;
    for y in 0..64 {
        for x in 0..160 {
            let pixel = frame.pixel(x, y).unwrap();
            if pixel[0] > 180 && pixel[1] > 180 && pixel[2] > 180 {
                count += 1;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    assert!(count > 180, "too few rendered glyph pixels: {count}");
    assert!(
        min_x >= 8 && max_x < 150,
        "horizontal glyph bounds: {min_x}..{max_x}"
    );
    assert!(
        min_y <= 22 && (42..=46).contains(&max_y),
        "baseline bounds: {min_y}..{max_y}"
    );

    document
        .execute(
            r"
            ctx.clearRect(0, 0, 160, 64);
            ctx.fillStyle = '#ffffff'; ctx.textAlign = 'center'; ctx.textBaseline = 'alphabetic';
            ctx.fillText('A', 80, 48);
            ",
        )
        .unwrap();
    let aligned = document.render_at_time(1.0).unwrap();
    let xs: Vec<u32> = (0..160)
        .filter(|x| (0..64).any(|y| aligned.pixel(*x, y).unwrap()[0] > 180))
        .collect();
    let left = *xs.first().unwrap();
    let right = *xs.last().unwrap();
    let doubled_center = left + right;
    assert!(
        (154..=166).contains(&doubled_center),
        "centered glyph doubled midpoint {doubled_center}"
    );

    document
        .execute(
            r"
            ctx.clearRect(0, 0, 160, 64);
            ctx.font = '700 48px Arial'; ctx.textAlign = 'left'; ctx.textBaseline = 'alphabetic';
            const gradientFill = ctx.createLinearGradient(20, 0, 140, 0);
            gradientFill.addColorStop(0, '#ff0000');
            gradientFill.addColorStop(1, '#0000ff');
            ctx.fillStyle = gradientFill;
            ctx.fillText('RW', 20, 48);
            ",
        )
        .unwrap();
    let gradient = document.render_at_time(2.0).unwrap();
    let red = (0..160)
        .filter(|x| (0..64).any(|y| gradient.pixel(*x, y).unwrap()[0] > 130))
        .count();
    let blue = (0..160)
        .filter(|x| (0..64).any(|y| gradient.pixel(*x, y).unwrap()[2] > 130))
        .count();
    assert!(
        red > 20 && blue > 10,
        "gradient fill coverage: red={red} blue={blue}"
    );
}

#[test]
fn canvas_text_spacing_updates_metrics_rendered_width_and_save_restore() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 180px; height: 60px; }
    </style></head><body><canvas width="180" height="60"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 180,
            height: 60,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            ctx.font = '700 36px Arial'; ctx.fillStyle = '#ffffff';
            const base = ctx.measureText('A B').width;
            ctx.save(); ctx.letterSpacing = '4px';
            const letters = ctx.measureText('A B').width;
            ctx.wordSpacing = '12px';
            const words = ctx.measureText('A B').width;
            ctx.letterSpacing = 'not-a-length';
            if (ctx.letterSpacing !== '4px' || letters < base + 10 || words < letters + 10) throw new Error('spacing metrics: ' + [base, letters, words]);
            ctx.restore();
            if (ctx.letterSpacing !== '0px' || ctx.wordSpacing !== '0px') throw new Error('spacing restore');
            ctx.font = '700 40px Arial';
            const relativeBase = ctx.measureText('A B').width;
            ctx.save(); ctx.letterSpacing = '0.25em';
            const emLetters = ctx.measureText('A B').width;
            ctx.wordSpacing = '50%';
            const percentWords = ctx.measureText('A B').width;
            if (ctx.letterSpacing !== '10px' || ctx.wordSpacing !== '20px' || emLetters < relativeBase + 20 || percentWords < emLetters + 15) throw new Error('relative spacing: ' + [relativeBase, emLetters, percentWords]);
            ctx.restore();
            ctx.fillText('AB', 10, 46);
            ",
        )
        .unwrap();
    let width_of = |frame: &renderweave_web::WebFrame| -> u32 {
        let xs: Vec<u32> = (0..180)
            .filter(|x| (0..60).any(|y| frame.pixel(*x, y).unwrap()[0] > 180))
            .collect();
        xs.last().unwrap() - xs.first().unwrap()
    };
    let base_width = width_of(&document.render_at_time(0.0).unwrap());
    document
        .execute(
            r"
            ctx.clearRect(0, 0, 180, 60); ctx.letterSpacing = '8px'; ctx.fillText('AB', 10, 46);
            ",
        )
        .unwrap();
    let spaced_width = width_of(&document.render_at_time(1.0).unwrap());
    assert!(
        spaced_width >= base_width + 6,
        "spaced width {spaced_width} vs {base_width}"
    );
}

#[test]
fn canvas_path2d_reuses_paths_for_fill_stroke_clip_and_hit_testing() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 100px; height: 70px; }
    </style></head><body><canvas width="100" height="70"></canvas></body></html>"#;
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
            const ctx = document.querySelector('canvas').getContext('2d');
            const reusable = new Path2D(); reusable.roundRect(5, 5, 30, 20, 4);
            ctx.fillStyle = '#06b6d4'; ctx.fill(reusable);
            ctx.beginPath(); ctx.rect(40, 5, 20, 20); ctx.fillStyle = '#f97316'; ctx.fill();
            if (!ctx.isPointInPath(reusable, 15, 15) || ctx.isPointInPath(reusable, 50, 50)) throw new Error('Path2D fill hit test');
            ctx.strokeStyle = '#ef4444'; ctx.lineWidth = 2; ctx.stroke(reusable);
            const composed = new Path2D(); composed.rect(5, 35, 30, 20);
            const copy = new Path2D(composed); copy.rect(40, 35, 20, 20);
            ctx.fillStyle = '#22c55e'; ctx.fill(copy);
            const clip = new Path2D(); clip.rect(65, 35, 20, 20);
            ctx.save(); ctx.clip(clip); ctx.fillStyle = '#3b82f6'; ctx.fillRect(0, 0, 100, 70); ctx.restore();
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(20, 15), Some([6, 182, 212, 255]));
    assert_eq!(frame.pixel(50, 15), Some([249, 115, 22, 255]));
    assert_eq!(frame.pixel(5, 15), Some([239, 68, 68, 255]));
    assert_eq!(frame.pixel(15, 45), Some([34, 197, 94, 255]));
    assert_eq!(frame.pixel(50, 45), Some([34, 197, 94, 255]));
    assert_eq!(frame.pixel(70, 45), Some([59, 130, 246, 255]));
    assert_eq!(frame.pixel(86, 45), Some([0, 0, 0, 255]));
}

#[test]
fn canvas_path2d_transformed_add_path_and_stroke_hit_testing() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 100px; height: 60px; }
    </style></head><body><canvas width="100" height="60"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 100,
            height: 60,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            const base = new Path2D(); base.rect(0, 0, 10, 10);
            const transformed = new Path2D(); transformed.addPath(base, new DOMMatrix([2, 0, 0, 2, 20, 10]));
            ctx.fillStyle = '#f97316'; ctx.fill(transformed);
            if (!ctx.isPointInPath(transformed, 25, 15) || ctx.isPointInPath(base, 25, 15)) throw new Error('transformed Path2D hit');
            const line = new Path2D(); line.moveTo(50, 15); line.lineTo(80, 15);
            ctx.strokeStyle = '#22c55e'; ctx.lineWidth = 4; ctx.stroke(line);
            if (!ctx.isPointInStroke(line, 60, 15) || ctx.isPointInStroke(line, 60, 25)) throw new Error('Path2D stroke hit test');
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(25, 15), Some([249, 115, 22, 255]));
    assert_eq!(frame.pixel(19, 15), Some([0, 0, 0, 255]));
    assert_eq!(frame.pixel(60, 15), Some([34, 197, 94, 255]));
    assert_eq!(frame.pixel(60, 25), Some([0, 0, 0, 255]));
}

#[test]
fn canvas_path2d_parses_svg_commands_and_arcs() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 100px; height: 60px; }
    </style></head><body><canvas width="100" height="60"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 100,
            height: 60,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            const rectangle = new Path2D('M10 10 h30 v20 h-30 z');
            ctx.fillStyle = '#f97316'; ctx.fill(rectangle);
            const arc = new Path2D('M50 30 A10 10 0 0 1 70 30 L70 40 L50 40 Z');
            ctx.fillStyle = '#06b6d4'; ctx.fill(arc);
            if (!ctx.isPointInPath(arc, 60, 25) || ctx.isPointInPath(arc, 20, 50)) throw new Error('SVG arc hit');
            let invalid = false;
            try { new Path2D('M 10 nope'); } catch (error) { invalid = error.name === 'SyntaxError'; }
            if (!invalid) throw new Error('invalid SVG path accepted');
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(20, 20), Some([249, 115, 22, 255]));
    assert_eq!(frame.pixel(60, 25), Some([6, 182, 212, 255]));
    assert_eq!(frame.pixel(20, 50), Some([0, 0, 0, 255]));
}

#[test]
fn canvas_path2d_arc_to_reuses_tangent_geometry() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 80px; height: 50px; }
    </style></head><body><canvas width="80" height="50"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 80,
            height: 50,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            const path = new Path2D(); path.moveTo(20, 10); path.arcTo(60, 10, 60, 40, 10);
            path.arcTo(60, 40, 20, 40, 10); path.arcTo(20, 40, 20, 10, 10); path.arcTo(20, 10, 60, 10, 10); path.closePath();
            ctx.fillStyle = '#a855f7'; ctx.fill(path);
            let negative = false;
            try { path.arcTo(0, 0, 10, 0, -1); } catch (error) { negative = error instanceof RangeError; }
            if (!negative) throw new Error('negative Path2D arcTo radius accepted');
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(40, 25), Some([168, 85, 247, 255]));
    assert_eq!(frame.pixel(21, 11), Some([0, 0, 0, 255]));
}

#[test]
fn blob_encodes_decodes_utf8_and_exposes_promise_views() {
    let html = r"<!doctype html><html><body></body></html>";
    let document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 8,
            height: 8,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const blob = new Blob(['你好🙂', new Uint8Array([33])], { type: 'Text/Plain' });
            if (blob.size !== 11 || blob.type !== 'text/plain') throw new Error('UTF-8 Blob size/type');
            globalThis.__blobText = 'pending'; globalThis.__blobBytes = null; globalThis.__blobSliceText = 'pending';
            blob.text().then(value => { __blobText = value; });
            blob.bytes().then(value => { __blobBytes = value; });
            blob.slice(6, 10).text().then(value => { __blobSliceText = value; });
            ",
        )
        .unwrap();
    document
        .execute(
            r"
            if (__blobText !== '你好🙂!') throw new Error('UTF-8 text: ' + __blobText);
            if (__blobSliceText !== '🙂') throw new Error('UTF-8 slice: ' + __blobSliceText);
            if (!(__blobBytes instanceof Uint8Array) || __blobBytes.length !== 11 || __blobBytes[0] !== 0xe4 || __blobBytes[10] !== 33) throw new Error('Blob bytes view');
            new Blob([new Uint8Array([0xff])]).text().then(value => { globalThis.__invalidUtf8 = value; });
            ",
        )
        .unwrap();
    document
        .execute("if (__invalidUtf8.length !== 1 || __invalidUtf8.charCodeAt(0) !== 0xfffd) throw new Error('invalid UTF-8 replacement')")
        .unwrap();
}

#[test]
fn canvas_2d_stroke_text_uses_vector_outlines_width_join_and_paint() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 160px; height: 64px; }
    </style></head><body><canvas width="160" height="64"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 160,
            height: 64,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            let invalid = false;
            try { ctx.strokeText('x', NaN, 10); } catch (error) { invalid = error.name === 'IndexSizeError'; }
            if (!invalid) throw new Error('invalid strokeText coordinates were accepted');
            ctx.font = '700 48px Arial';
            ctx.strokeStyle = '#ff3b30';
            ctx.lineWidth = 4;
            ctx.lineJoin = 'round';
            ctx.strokeText('Hi', 20, 48);
            ",
        )
        .unwrap();
    let stroke = document.render_at_time(0.0).unwrap();
    let mut red_count = 0_u32;
    let mut min_x = u32::MAX;
    let mut max_x = 0;
    let mut min_y = u32::MAX;
    let mut max_y = 0;
    for y in 0..64 {
        for x in 0..160 {
            let pixel = stroke.pixel(x, y).unwrap();
            if pixel[0] > 160 && pixel[1] < 120 && pixel[2] < 100 {
                red_count += 1;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    assert!(red_count > 180, "too few stroked glyph pixels: {red_count}");
    assert!(
        max_x - min_x > 25,
        "stroke horizontal bounds: {min_x}..{max_x}"
    );
    assert!(
        max_y - min_y > 18,
        "stroke vertical bounds: {min_y}..{max_y}"
    );

    document
        .execute(
            r"
            ctx.clearRect(0, 0, 160, 64);
            const gradientStroke = ctx.createLinearGradient(20, 0, 80, 0);
            gradientStroke.addColorStop(0, '#ff0000');
            gradientStroke.addColorStop(1, '#0000ff');
            ctx.strokeStyle = gradientStroke;
            ctx.lineWidth = 6;
            ctx.strokeText('Hi', 20, 48);
            ",
        )
        .unwrap();
    let gradient = document.render_at_time(1.0).unwrap();
    let red = (0..160)
        .filter(|x| (0..64).any(|y| gradient.pixel(*x, y).unwrap()[0] > 130))
        .count();
    let blue = (0..160)
        .filter(|x| (0..64).any(|y| gradient.pixel(*x, y).unwrap()[2] > 130))
        .count();
    assert!(
        red > 10 && blue > 10,
        "gradient stroke coverage: red={red} blue={blue}"
    );
}

#[test]
fn event_targets_bubble_once_handlers_and_default_actions_work() {
    let html = r#"<!doctype html><html><body><div id="parent"><button id="child">go</button></div></body></html>"#;
    let document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 80,
            height: 40,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            if (document.readyState !== 'complete') throw new Error('document did not become complete');
            const parent = document.getElementById('parent');
            const child = document.getElementById('child');
            globalThis.eventLog = [];
            child.addEventListener('custom', event => {
                eventLog.push('child:' + event.detail);
                event.preventDefault();
            });
            child.addEventListener('custom', { handleEvent() { eventLog.push('once'); } }, { once: true });
            parent.addEventListener('custom', event => {
                eventLog.push('parent:' + (event.target === child) + ':' + (event.currentTarget === parent));
            });
            parent.oncustom = event => { eventLog.push('parent-property'); };
            document.addEventListener('custom', event => eventLog.push('document:' + event.eventPhase));
            window.addEventListener('custom', event => eventLog.push('window'));
            const event = new CustomEvent('custom', { bubbles: true, cancelable: true, detail: 7 });
            const accepted = child.dispatchEvent(event);
            if (accepted !== false || event.defaultPrevented !== true || event.target !== child || event.currentTarget !== null) {
                throw new Error('dispatch result or event fields are wrong');
            }
            const path = event.composedPath();
            if (path[0] !== child || path[1] !== parent || path.indexOf(document) <= 1 || path[path.length - 1] !== window) {
                throw new Error('wrong propagation path');
            }
            child.dispatchEvent(new Event('custom', { bubbles: false, cancelable: true }));

            globalThis.stopLog = [];
            parent.addEventListener('stopped', event => { stopLog.push('parent'); event.stopPropagation(); });
            document.addEventListener('stopped', () => stopLog.push('document'));
            child.dispatchEvent(new Event('stopped', { bubbles: true }));

            globalThis.clicked = false;
            parent.onclick = event => { clicked = event.target === child && event.currentTarget === parent; };
            child.click();
            ",
        )
        .unwrap();
    document
        .execute(
            r"
            if (eventLog.join(',') !== 'child:7,once,parent:true:true,parent-property,document:3,window,child:undefined') {
                throw new Error('wrong bubbling/once order: ' + eventLog.join(','));
            }
            if (stopLog.join(',') !== 'parent') throw new Error('stopPropagation failed');
            if (!clicked) throw new Error('onclick property did not receive bubbled click');
            ",
        )
        .unwrap();
}

#[test]
fn canvas_draw_image_blits_scales_and_crops_another_canvas_backing_store() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      #visible { display: block; width: 100px; height: 50px; }
      #source { display: none; width: 20px; height: 10px; }
    </style></head><body><canvas id="visible" width="100" height="50"></canvas><canvas id="source" width="20" height="10"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 100,
            height: 50,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const visible = document.getElementById('visible');
            const source = document.getElementById('source');
            const ctx = visible.getContext('2d');
            const sourceCtx = source.getContext('2d');
            ctx.fillStyle = '#101010'; ctx.fillRect(0, 0, 100, 50);
            sourceCtx.fillStyle = '#f97316'; sourceCtx.fillRect(0, 0, 20, 10);
            ctx.drawImage(source, 5, 7);
            ctx.drawImage(source, 50, 20, 40, 20);
            sourceCtx.fillStyle = '#16a34a'; sourceCtx.fillRect(10, 0, 10, 5);
            sourceCtx.fillStyle = '#eab308'; sourceCtx.fillRect(10, 5, 10, 5);
            ctx.drawImage(source, 10, 0, 10, 10, 60, 30, 20, 10);
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(6, 8), Some([249, 115, 22, 255]));
    assert_eq!(frame.pixel(24, 16), Some([249, 115, 22, 255]));
    assert_eq!(frame.pixel(25, 8), Some([16, 16, 16, 255]));
    assert_eq!(frame.pixel(60, 25), Some([249, 115, 22, 255]));
    assert_eq!(frame.pixel(95, 25), Some([16, 16, 16, 255]));
    assert_eq!(frame.pixel(62, 32), Some([22, 163, 74, 255]));
    assert_eq!(frame.pixel(62, 38), Some([234, 179, 8, 255]));
    assert_eq!(frame.pixel(85, 45), Some([16, 16, 16, 255]));
}

#[test]
fn canvas_2d_repeating_pattern_snapshots_canvas_pixels_and_preserves_identity() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 100px; height: 40px; }
    </style></head><body><canvas width="100" height="40"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 100,
            height: 40,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            const source = document.createElement('canvas');
            source.width = 4; source.height = 4;
            const sourceContext = source.getContext('2d');
            sourceContext.fillStyle = '#ff0000'; sourceContext.fillRect(0, 0, 2, 2);
            sourceContext.fillStyle = '#00ff00'; sourceContext.fillRect(2, 0, 2, 2);
            sourceContext.fillStyle = '#0000ff'; sourceContext.fillRect(0, 2, 2, 2);
            sourceContext.fillStyle = '#ffff00'; sourceContext.fillRect(2, 2, 2, 2);
            const pattern = ctx.createPattern(source, 'repeat');
            if (!(pattern instanceof CanvasPattern)) throw new Error('pattern type');
            ctx.save(); ctx.imageSmoothingEnabled = false; ctx.fillStyle = pattern;
            if (ctx.fillStyle !== pattern) throw new Error('pattern identity getter/setter');
            ctx.save(); ctx.fillStyle = '#ffffff'; ctx.restore();
            if (ctx.fillStyle !== pattern) throw new Error('pattern identity was not restored');
            ctx.fillRect(0, 0, 40, 20);
            sourceContext.fillStyle = '#ff00ff'; sourceContext.fillRect(0, 0, 4, 4);
            ctx.fillRect(40, 0, 40, 20);
            ctx.restore();
            let invalid = false;
            try { ctx.createPattern(source, 'stretch'); } catch (error) { invalid = error.name === 'SyntaxError'; }
            if (!invalid) throw new Error('invalid pattern repetition was accepted');
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(1, 1), Some([255, 0, 0, 255]));
    assert_eq!(frame.pixel(3, 1), Some([0, 255, 0, 255]));
    assert_eq!(frame.pixel(1, 3), Some([0, 0, 255, 255]));
    assert_eq!(frame.pixel(3, 3), Some([255, 255, 0, 255]));
    assert_eq!(frame.pixel(5, 1), Some([255, 0, 0, 255]));
    assert_eq!(frame.pixel(41, 1), Some([255, 0, 0, 255]));
    assert_eq!(frame.pixel(41, 1), frame.pixel(1, 1));

    document
        .execute(
            r"
            ctx.clearRect(0, 0, 100, 40);
            let invalidTransform = false;
            try { pattern.setTransform({ a: Infinity }); } catch (error) { invalidTransform = error instanceof TypeError; }
            if (!invalidTransform) throw new Error('non-finite pattern transform was accepted');
            pattern.setTransform({ e: 2 });
            ctx.imageSmoothingEnabled = false; ctx.fillStyle = pattern; ctx.fillRect(0, 0, 8, 4);
            ",
        )
        .unwrap();
    let translated = document.render_at_time(1.0).unwrap();
    assert_eq!(translated.pixel(0, 1), Some([0, 255, 0, 255]));
    assert_eq!(translated.pixel(2, 1), Some([255, 0, 0, 255]));
    assert_eq!(translated.pixel(0, 3), Some([255, 255, 0, 255]));

    document
        .execute(
            r"
            ctx.clearRect(0, 0, 100, 40);
            pattern.setTransform({ a: 2, d: 2 });
            ctx.fillStyle = pattern; ctx.fillRect(0, 0, 8, 8);
            ",
        )
        .unwrap();
    let scaled = document.render_at_time(2.0).unwrap();
    assert_eq!(scaled.pixel(3, 3), Some([255, 0, 0, 255]));
    assert_eq!(scaled.pixel(4, 3), Some([0, 255, 0, 255]));
    assert_eq!(scaled.pixel(3, 4), Some([0, 0, 255, 255]));
    assert_eq!(scaled.pixel(4, 4), Some([255, 255, 0, 255]));
}

#[test]
fn canvas_2d_pattern_spread_modes_repeat_on_independent_axes_or_clip_to_origin() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 12px; height: 8px; }
    </style></head><body><canvas width="12" height="8"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 12,
            height: 8,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            const source = document.createElement('canvas'); source.width = 2; source.height = 2;
            const sourceContext = source.getContext('2d');
            sourceContext.fillStyle = '#ff0000'; sourceContext.fillRect(0, 0, 1, 1);
            sourceContext.fillStyle = '#00ff00'; sourceContext.fillRect(1, 0, 1, 1);
            sourceContext.fillStyle = '#0000ff'; sourceContext.fillRect(0, 1, 1, 1);
            sourceContext.fillStyle = '#ffff00'; sourceContext.fillRect(1, 1, 1, 1);
            globalThis.__repeatX = ctx.createPattern(source, 'repeat-x');
            globalThis.__repeatY = ctx.createPattern(source, 'repeat-y');
            globalThis.__noRepeat = ctx.createPattern(source, 'no-repeat');
            ctx.imageSmoothingEnabled = false; ctx.fillStyle = '#000000';
            ctx.fillRect(0, 0, 12, 8); ctx.fillStyle = __repeatX; ctx.fillRect(0, 0, 12, 8);
            ",
        )
        .unwrap();
    let repeat_x = document.render_at_time(0.0).unwrap();
    assert_eq!(repeat_x.pixel(0, 0), Some([255, 0, 0, 255]));
    assert_eq!(repeat_x.pixel(1, 0), Some([0, 255, 0, 255]));
    assert_eq!(repeat_x.pixel(2, 0), Some([255, 0, 0, 255]));
    assert_eq!(repeat_x.pixel(0, 1), Some([0, 0, 255, 255]));
    assert_eq!(repeat_x.pixel(1, 1), Some([255, 255, 0, 255]));
    assert_eq!(repeat_x.pixel(0, 2), Some([0, 0, 0, 255]));

    document
        .execute(
            r"
            ctx.fillStyle = '#000000'; ctx.fillRect(0, 0, 12, 8);
            ctx.fillStyle = __repeatY; ctx.fillRect(0, 0, 12, 8);
            ",
        )
        .unwrap();
    let repeat_y = document.render_at_time(1.0).unwrap();
    assert_eq!(repeat_y.pixel(0, 0), Some([255, 0, 0, 255]));
    assert_eq!(repeat_y.pixel(1, 0), Some([0, 255, 0, 255]));
    assert_eq!(repeat_y.pixel(0, 1), Some([0, 0, 255, 255]));
    assert_eq!(repeat_y.pixel(0, 2), Some([255, 0, 0, 255]));
    assert_eq!(repeat_y.pixel(0, 3), Some([0, 0, 255, 255]));
    assert_eq!(repeat_y.pixel(2, 0), Some([0, 0, 0, 255]));

    document
        .execute(
            r"
            ctx.fillStyle = '#000000'; ctx.fillRect(0, 0, 12, 8);
            __noRepeat.setTransform({ e: 4 }); ctx.fillStyle = __noRepeat; ctx.fillRect(0, 0, 12, 8);
            ",
        )
        .unwrap();
    let no_repeat = document.render_at_time(2.0).unwrap();
    assert_eq!(no_repeat.pixel(0, 0), Some([0, 0, 0, 255]));
    assert_eq!(no_repeat.pixel(4, 0), Some([255, 0, 0, 255]));
    assert_eq!(no_repeat.pixel(5, 0), Some([0, 255, 0, 255]));
    assert_eq!(no_repeat.pixel(4, 1), Some([0, 0, 255, 255]));
    assert_eq!(no_repeat.pixel(6, 0), Some([0, 0, 0, 255]));
    assert_eq!(no_repeat.pixel(4, 2), Some([0, 0, 0, 255]));
}

#[test]
fn canvas_png_data_url_and_blob_preserve_straight_alpha_pixels() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 8px; height: 8px; }
    </style></head><body><canvas id="source" width="8" height="8"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 8,
            height: 8,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const canvas = document.getElementById('source');
            const ctx = canvas.getContext('2d');
            ctx.fillStyle = 'rgba(255, 64, 0, 0.5)';
            ctx.fillRect(0, 0, 4, 4);
            const url = canvas.toDataURL('image/png');
            if (!url.startsWith('data:image/png;base64,') || url.length < 100) throw new Error('invalid PNG data URL');
            if (url !== canvas.toDataURL()) throw new Error('PNG export was not deterministic');
            if (canvas.toDataURL('image/avif') !== 'data:,') throw new Error('unsupported export type did not return data:,');
            const image = new Image(); image.src = url;
            if (!image.complete || image.naturalWidth !== 8 || image.naturalHeight !== 8) throw new Error('exported PNG did not decode');
            const decoded = document.createElement('canvas'); decoded.width = 8; decoded.height = 8;
            const decodedContext = decoded.getContext('2d');
            decodedContext.drawImage(image, 0, 0);
            const pixel = decodedContext.getImageData(1, 1, 1, 1).data;
            if (Math.abs(pixel[0] - 255) > 2 || Math.abs(pixel[1] - 64) > 2 || pixel[2] > 2 || Math.abs(pixel[3] - 128) > 2) {
                throw new Error('PNG roundtrip changed straight-alpha pixel: ' + pixel.join(','));
            }
            globalThis.__pngBlob = null;
            globalThis.__unsupportedBlob = 'pending';
            canvas.toBlob(blob => { globalThis.__pngBlob = blob; }, 'image/png');
            canvas.toBlob(blob => { globalThis.__unsupportedBlob = blob; }, 'image/avif');
            ",
        )
        .unwrap();
    document
        .execute(
            r"
            if (!(__pngBlob instanceof Blob) || __pngBlob.type !== 'image/png' || __pngBlob.size < 100) throw new Error('PNG Blob was not produced');
            const signature = [137, 80, 78, 71, 13, 10, 26, 10];
            if (!signature.every((value, index) => __pngBlob.__bytes[index] === value)) throw new Error('Blob did not contain PNG signature');
            if (__unsupportedBlob !== null) throw new Error('unsupported toBlob type did not yield null');
            let invalidCallback = false;
            try { document.getElementById('source').toBlob(null); } catch (error) { invalidCallback = error instanceof TypeError; }
            if (!invalidCallback) throw new Error('non-function toBlob callback was accepted');
            ",
        )
        .unwrap();
    document.render_at_time(0.0).unwrap();
}

#[test]
fn canvas_jpeg_and_webp_exports_respect_alpha_and_container_signatures() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 8px; height: 8px; }
    </style></head><body><canvas id="source" width="8" height="8"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 8,
            height: 8,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const canvas = document.getElementById('source');
            const ctx = canvas.getContext('2d');
            ctx.fillStyle = 'rgba(255, 64, 0, 0.5)'; ctx.fillRect(0, 0, 8, 8);
            const jpeg = canvas.toDataURL('image/jpeg', 0.9);
            const webp = canvas.toDataURL('image/webp', 0.1);
            const webpHigh = canvas.toDataURL('image/webp', 0.9);
            if (!jpeg.startsWith('data:image/jpeg;base64,') || !webp.startsWith('data:image/webp;base64,')) throw new Error('export MIME prefix');
            if (jpeg !== canvas.toDataURL('image/jpeg', 0.9) || webp !== canvas.toDataURL('image/webp', 0.1) || webpHigh !== canvas.toDataURL('image/webp', 0.9)) throw new Error('non-deterministic export');
            if (webp === webpHigh) throw new Error('WebP quality setting did not affect encoded output');
            const jpegImage = new Image(); jpegImage.src = jpeg;
            const webpImage = new Image(); webpImage.src = webp;
            if (!jpegImage.complete || !webpImage.complete || jpegImage.naturalWidth !== 8 || webpImage.naturalHeight !== 8) throw new Error('exported image did not decode');
            const decodedJpeg = document.createElement('canvas'); decodedJpeg.width = 8; decodedJpeg.height = 8;
            const jpegContext = decodedJpeg.getContext('2d'); jpegContext.drawImage(jpegImage, 0, 0);
            const jpegPixel = jpegContext.getImageData(4, 4, 1, 1).data;
            if (Math.abs(jpegPixel[0] - 128) > 20 || Math.abs(jpegPixel[1] - 32) > 20 || jpegPixel[2] > 15 || jpegPixel[3] !== 255) {
                throw new Error('JPEG alpha-on-black composite mismatch: ' + jpegPixel.join(','));
            }
            const decodedWebp = document.createElement('canvas'); decodedWebp.width = 8; decodedWebp.height = 8;
            const webpContext = decodedWebp.getContext('2d'); webpContext.drawImage(webpImage, 0, 0);
            const webpPixel = webpContext.getImageData(4, 4, 1, 1).data;
            if (Math.abs(webpPixel[0] - 255) > 6 || Math.abs(webpPixel[1] - 64) > 6 || webpPixel[2] > 6 || Math.abs(webpPixel[3] - 128) > 2) {
                throw new Error('lossy WebP changed straight-alpha pixel: ' + webpPixel.join(','));
            }
            globalThis.__jpegBlob = null; globalThis.__webpBlob = null;
            canvas.toBlob(blob => { __jpegBlob = blob; }, 'image/jpeg', 0.8);
            canvas.toBlob(blob => { __webpBlob = blob; }, 'image/webp');
            ",
        )
        .unwrap();
    document
        .execute(
            r"
            if (!(__jpegBlob instanceof Blob) || __jpegBlob.type !== 'image/jpeg' || __jpegBlob.size < 100) throw new Error('JPEG Blob was not produced');
            if (!(__webpBlob instanceof Blob) || __webpBlob.type !== 'image/webp' || __webpBlob.size < 40) throw new Error('WebP Blob was not produced');
            if (!(__jpegBlob.__bytes[0] === 255 && __jpegBlob.__bytes[1] === 216 && __jpegBlob.__bytes[2] === 255)) throw new Error('JPEG signature');
            const ascii = (start, end) => String.fromCharCode(...__webpBlob.__bytes.slice(start, end));
            if (ascii(0, 4) !== 'RIFF' || ascii(8, 12) !== 'WEBP') throw new Error('WebP signature');
            ",
        )
        .unwrap();
    document.render_at_time(0.0).unwrap();
}

#[test]
fn canvas_lossy_webp_quality_tradeoff_is_monotonic_and_reduces_error() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 160px; height: 90px; }
    </style></head><body><canvas id="source" width="160" height="90"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 160,
            height: 90,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const canvas = document.getElementById('source');
            const ctx = canvas.getContext('2d');
            const source = ctx.createImageData(160, 90);
            for (let y = 0; y < 90; y++) for (let x = 0; x < 160; x++) {
                const offset = (y * 160 + x) * 4;
                source.data[offset] = Math.round(24 + x * 1.2 + Math.sin(y * 0.31) * 24);
                source.data[offset + 1] = Math.round(28 + y * 1.8 + Math.cos(x * 0.23) * 20);
                source.data[offset + 2] = Math.round(72 + Math.sin((x + y) * 0.17) * 58);
                source.data[offset + 3] = 255;
            }
            ctx.putImageData(source, 0, 0);
            const low = canvas.toDataURL('image/webp', 0.1);
            const medium = canvas.toDataURL('image/webp', 0.5);
            const high = canvas.toDataURL('image/webp', 0.9);
            if (!(low.length < medium.length && medium.length < high.length)) {
                throw new Error('WebP quality sizes are not monotonic: ' + [low.length, medium.length, high.length].join(','));
            }
            const meanError = url => {
                const decoded = new Image(); decoded.src = url;
                const probe = document.createElement('canvas'); probe.width = 160; probe.height = 90;
                const probeContext = probe.getContext('2d'); probeContext.drawImage(decoded, 0, 0);
                const actual = probeContext.getImageData(0, 0, 160, 90).data;
                let error = 0;
                for (let index = 0; index < actual.length; index += 4) {
                    error += Math.abs(actual[index] - source.data[index]);
                    error += Math.abs(actual[index + 1] - source.data[index + 1]);
                    error += Math.abs(actual[index + 2] - source.data[index + 2]);
                }
                return error / (160 * 90 * 3);
            };
            const lowError = meanError(low), highError = meanError(high);
            if (!(highError < lowError)) throw new Error('higher WebP quality did not reduce error: ' + lowError + ' vs ' + highError);
            ",
        )
        .unwrap();
    document.render_at_time(0.0).unwrap();
}

#[test]
fn canvas_draw_image_decodes_local_and_data_url_images_with_load_and_error_events() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/image-source.html");
    let mut document = ScriptedWebDocument::from_file(
        fixture,
        WebRenderOptions {
            width: 80,
            height: 50,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const expected = 'listener-load,property-load,data-load,remote-error';
            if (__imageEvents.join(',') !== expected) throw new Error('wrong image events: ' + __imageEvents.join(','));
            if (__localImageSize !== '2x2') throw new Error('wrong decoded dimensions: ' + __localImageSize);
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    for (x, y) in [(5, 5), (25, 25), (50, 10)] {
        let pixel = frame.pixel(x, y).unwrap();
        assert!(
            pixel[0] > 230 && (100..=130).contains(&pixel[1]) && pixel[2] < 40 && pixel[3] == 255,
            "decoded image pixel at {x},{y}: {pixel:?}"
        );
    }
    assert_eq!(frame.pixel(70, 30), Some([0, 0, 0, 255]));
    assert!(
        document
            .diagnostics()
            .iter()
            .any(|message| message.contains("requires network/blob fetching"))
    );
    let summary = document.diagnostic_summary();
    assert!(summary.requires_browser_fallback);
    assert_eq!(summary.counts["remote_image_source_unavailable"], 1);
}

#[test]
fn dom_image_elements_layout_paint_and_repaint_after_src_change() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/dom-image.html");
    let mut document = ScriptedWebDocument::from_file(
        fixture,
        WebRenderOptions {
            width: 40,
            height: 30,
        },
    )
    .unwrap();
    document
        .execute("if (__domImageState !== 'true,true,2,2') throw new Error('markup image state: ' + __domImageState)")
        .unwrap();
    let initial = document.render_at_time(0.0).unwrap();
    let pixel = initial.pixel(10, 5).unwrap();
    assert!(
        pixel[0] > 230 && (100..=130).contains(&pixel[1]) && pixel[2] < 40,
        "initial DOM image pixel: {pixel:?}"
    );
    assert_eq!(initial.pixel(28, 5), Some([0, 0, 0, 255]));

    document
        .execute(
            r"
            const reloadedPicture = document.getElementById('picture');
            reloadedPicture.addEventListener('load', () => {
                reloadedPicture.style.width = '10px';
                reloadedPicture.style.height = '5px';
                globalThis.__domImageReloaded = true;
            }, { once: true });
            reloadedPicture.src = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAACXBIWXMAAAABAAAAAQBPJcTWAAAAEklEQVR4nGP8VizCwMDAwgAGABL2AYPVmKfyAAAAAElFTkSuQmCC';
            ",
        )
        .unwrap();
    document
        .execute("if (__domImageReloaded !== true) throw new Error('DOM image reload event did not fire')")
        .unwrap();
    let reloaded = document.render_at_time(1.0).unwrap();
    let resized = reloaded.pixel(10, 7).unwrap();
    assert!(
        resized[0] > 230 && (100..=130).contains(&resized[1]) && resized[2] < 40,
        "reloaded DOM image pixel: {resized:?}"
    );
    assert_eq!(reloaded.pixel(18, 7), Some([0, 0, 0, 255]));
}

#[test]
fn deferred_static_modules_import_relative_graphs_and_complete_before_domcontentloaded() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/module-loader.html");
    let mut document = ScriptedWebDocument::from_file(
        fixture,
        WebRenderOptions {
            width: 80,
            height: 40,
        },
    )
    .unwrap();
    document
        .execute(
            "if (__moduleWebOrder.join(',') !== 'classic,helper,main:42,inline:42,DOMContentLoaded') throw new Error('wrong module order: ' + __moduleWebOrder.join(','))",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(35, 15), Some([249, 115, 22, 255]));
    assert_eq!(frame.pixel(15, 15), Some([0, 0, 0, 255]));
}

#[test]
fn import_maps_resolve_exact_and_prefix_modules_with_relative_children() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/module-importmap.html");
    let mut document = ScriptedWebDocument::from_file(
        fixture,
        WebRenderOptions {
            width: 80,
            height: 40,
        },
    )
    .unwrap();
    document
        .execute(
            "if (__moduleWebOrder.join(',') !== 'classic,helper,answer:41,mapped:42,dynamic:42,DOMContentLoaded') throw new Error('wrong mapped module order: ' + __moduleWebOrder.join(','))",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(20, 15), Some([34, 197, 94, 255]));
    assert_eq!(frame.pixel(35, 15), Some([0, 0, 0, 255]));
}

#[test]
fn package_import_maps_resolve_exact_prefix_scoped_and_dynamic_modules() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/web/module-package-imports.html");
    let mut document = ScriptedWebDocument::from_file(
        fixture,
        WebRenderOptions {
            width: 80,
            height: 40,
        },
    )
    .unwrap();
    document
        .execute(
            "if (__modulePackageResult !== 'global|scoped:global|42') throw new Error('wrong package import result: ' + __modulePackageResult); const actual = __modulePackageOrder.slice().sort().join(','); if (actual !== 'DOMContentLoaded,classic,fallback:global,math:42,package:scoped:global,root:global,scoped:scoped') throw new Error('wrong package import order: ' + actual)",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(20, 15), Some([34, 197, 94, 255]));
}

#[test]
fn svg_geometry_total_length_matches_basic_shape_and_path_geometry() {
    let html = r#"<!doctype html><html><body>
      <svg xmlns="http://www.w3.org/2000/svg">
        <path id="line" d="M0 0 L30 40"></path>
        <path id="curve" d="M0 0 C0 10 10 10 10 0"></path>
        <path id="invalid" d="not a path"></path>
        <line id="segment" x1="1" y1="2" x2="4" y2="6"></line>
        <polyline id="open" points="0,0 3,4 3,8"></polyline>
        <polygon id="closed" points="0 0 3 0 3 4"></polygon>
        <circle id="circle" r="2"></circle>
        <ellipse id="ellipse" rx="3" ry="2"></ellipse>
        <rect id="rectangle" width="10" height="5"></rect>
        <rect id="rounded" width="10" height="5" rx="2" ry="2"></rect>
      </svg><div id="html"></div>
    </body></html>"#;
    let document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 80,
            height: 40,
        },
    )
    .unwrap();
    document
        .execute(
            r"const length = id => document.getElementById(id).getTotalLength();
            const close = (actual, expected, name) => { if (Math.abs(actual - expected) > 0.0001) throw new Error(name + ': ' + actual + ' != ' + expected); };
            close(length('line'), 50, 'path');
            if (!(length('curve') > 19 && length('curve') < 21)) throw new Error('curve: ' + length('curve'));
            close(length('invalid'), 0, 'invalid path');
            close(length('segment'), 5, 'line');
            close(length('open'), 9, 'polyline');
            close(length('closed'), 12, 'polygon');
            close(length('circle'), 4 * Math.PI, 'circle');
            close(length('ellipse'), 15.86543959, 'ellipse');
            close(length('rectangle'), 30, 'rectangle');
            close(length('rounded'), 14 + 4 * Math.PI, 'rounded rectangle');
            if (typeof document.getElementById('html').getTotalLength !== 'undefined') throw new Error('HTML element must not expose SVGGeometryElement.getTotalLength');",
        )
        .unwrap();
}

#[test]
fn svg_author_stylesheet_presentation_properties_paint_for_static_and_dynamic_nodes() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #fff; }
      .filled { fill: #123456; opacity: 1; }
      .hidden { fill: #ef4444; opacity: 0; }
      .stroke { fill: none; stroke: #ef4444; stroke-width: 2px; }
      .anchor { text-anchor: middle; }
    </style></head><body>
      <svg width="80" height="40" xmlns="http://www.w3.org/2000/svg">
        <rect class="filled" x="5" y="5" width="20" height="20"></rect>
        <g id="dynamic"></g>
        <line class="stroke" x1="5" y1="35" x2="75" y2="35"></line>
        <text class="anchor" x="40" y="20">x</text>
      </svg>
      <script>
        const rect = document.createElementNS('http://www.w3.org/2000/svg', 'rect');
        rect.setAttribute('class', 'hidden');
        rect.setAttribute('x', '35'); rect.setAttribute('y', '5');
        rect.setAttribute('width', '20'); rect.setAttribute('height', '20');
        document.getElementById('dynamic').appendChild(rect);
        const style = getComputedStyle(rect);
        if (style.fill !== 'rgb(239, 68, 68)' || style.opacity !== '0') {
          throw new Error('stylesheet presentation style was not computed: ' + style.fill + ' / ' + style.opacity);
        }
        const anchor = getComputedStyle(document.querySelector('.anchor'));
        if (anchor.getPropertyValue('--rw-text-anchor').trim() !== 'middle') {
          throw new Error('text-anchor bridge was not computed');
        }
      </script>
    </body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 80,
            height: 40,
        },
    )
    .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(15, 15), Some([18, 52, 86, 255]));
    assert_eq!(frame.pixel(45, 15), Some([255, 255, 255, 255]));
    let red_pixels = (0..80)
        .flat_map(|x| (0..40).map(move |y| (x, y)))
        .filter(|&(x, y)| {
            frame
                .pixel(x, y)
                .is_some_and(|[red, green, blue, _]| red > 200 && green < 100 && blue < 100)
        })
        .count();
    assert!(
        red_pixels > 20,
        "stroke from author CSS did not paint: {red_pixels}"
    );
}

#[test]
fn svg_external_stylesheet_text_anchor_enters_the_normal_cascade() {
    let root = std::env::temp_dir().join(format!(
        "renderweave-svg-external-css-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("scene.css"),
        ".label { text-anchor: end; fill: #123456; }",
    )
    .unwrap();
    std::fs::write(
        root.join("index.html"),
        r#"<!doctype html><link rel="stylesheet" href="scene.css"><svg><text class="label">x</text></svg>"#,
    )
    .unwrap();
    let document = ScriptedWebDocument::from_file(
        root.join("index.html"),
        WebRenderOptions {
            width: 80,
            height: 40,
        },
    )
    .unwrap();
    document
        .execute(
            r"const style = getComputedStyle(document.querySelector('.label')); if (style.getPropertyValue('--rw-text-anchor').trim() !== 'end' || style.fill !== 'rgb(18, 52, 86)') throw new Error('external SVG CSS was not bridged');",
        )
        .unwrap();
    drop(document);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn repeating_radial_gradient_above_legacy_tile_cap_renders_as_discrete_dots() {
    let html = r"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #fff; }
      body {
        background-image: radial-gradient(#e5e5e5 1px, transparent 1px);
        background-size: 16px 16px;
      }
    </style></head><body></body></html>";
    let frame = render_static_html(
        html,
        WebRenderOptions {
            width: 480,
            height: 300,
        },
    )
    .unwrap();
    let painted = (0..480)
        .flat_map(|x| (0..300).map(move |y| (x, y)))
        .filter(|&(x, y)| frame.pixel(x, y) != Some([255, 255, 255, 255]))
        .count();
    assert!(
        (500..8_000).contains(&painted),
        "expected hundreds of discrete radial-gradient dots, painted {painted} pixels"
    );
}

#[test]
fn import_map_scopes_override_matching_modules_but_not_global_siblings() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/module-scopes.html");
    let document = ScriptedWebDocument::from_file(
        fixture,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    document
        .execute(
            "const actual = __moduleScopeOrder.slice().sort().join(','); if (actual !== 'DOMContentLoaded,classic,entry,global:global,scoped:scoped') throw new Error('wrong scoped module order: ' + actual)",
        )
        .unwrap();
}

#[test]
fn external_import_map_resolves_targets_relative_to_its_own_file() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/web/module-external-importmap.html");
    let document = ScriptedWebDocument::from_file(
        fixture,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    document
        .execute(
            "if (__externalImportMapValue !== 'scoped') throw new Error('external map did not resolve from map directory: ' + __externalImportMapValue)",
        )
        .unwrap();
}

#[test]
fn import_map_integrity_verifies_sources_and_blocks_mismatches() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/module-integrity.html");
    let document = ScriptedWebDocument::from_file(
        fixture.clone(),
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    document
        .execute(
            "if (__integrityValue !== 'scoped') throw new Error('verified module did not evaluate')",
        )
        .unwrap();

    let source = std::fs::read_to_string(&fixture).unwrap();
    let tampered = source.replacen("sha384-sxle", "sha384-Axle", 1);
    assert_ne!(source, tampered);
    let error = ScriptedWebDocument::new_with_base_dir(
        &tampered,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
        fixture.parent(),
    )
    .err()
    .expect("mismatched integrity metadata must reject the module");
    assert!(
        error.to_string().contains("integrity check failed"),
        "{error}"
    );
}

#[test]
fn webgl_canvas_resize_reallocates_depth_and_stencil_buffers() {
    let html = r"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 320px; height: 180px; }
    </style></head><body><canvas></canvas></body></html>";
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 340,
            height: 200,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const canvas = document.querySelector('canvas');
            const gl = canvas.getContext('webgl');
            if (!gl || canvas.width !== 300 || canvas.height !== 150) throw new Error('wrong default canvas size');
            canvas.width = 320;
            canvas.height = 180;
            if (canvas.getContext('webgl') !== gl) throw new Error('context identity changed after resize');
            gl.enable(gl.DEPTH_TEST);
            gl.enable(gl.STENCIL_TEST);
            gl.clearColor(1.0, 0.0, 1.0, 1.0);
            gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
            const pixel = new Uint8Array(4);
            gl.readPixels(319, 179, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
            if (pixel.join(',') !== '255,0,255,255') throw new Error('wrong resized clear pixel: ' + pixel.join(','));
            ",
        )
        .unwrap();
    assert_eq!(
        document.render_at_time(0.0).unwrap().pixel(10, 10),
        Some([255, 0, 255, 255])
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn webgl_context_clears_real_canvas_pixels_with_scissor_and_color_mask() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 16px; height: 12px; }
    </style></head><body><canvas width="16" height="12"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 16,
            height: 12,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const canvas = document.querySelector('canvas');
            const gl = canvas.getContext('webgl');
            if (!(gl instanceof WebGLRenderingContext) || gl.canvas !== canvas) throw new Error('bad WebGL context');
            if (canvas.getContext('2d') !== null) throw new Error('canvas returned two context kinds');
            if (gl.getParameter(gl.VERSION) !== 'WebGL 1.0 RenderWeave' || gl.getExtension('OES_texture_float') !== null) throw new Error('bad WebGL metadata');
            const precision = gl.getShaderPrecisionFormat(gl.FRAGMENT_SHADER, gl.HIGH_FLOAT);
            if (!precision || precision.rangeMin !== 127 || precision.rangeMax !== 127 || precision.precision !== 23) throw new Error('fragment float precision query failed');
            if (gl.getShaderPrecisionFormat(gl.FRAGMENT_SHADER, 0x1234) !== null || gl.getError() !== gl.INVALID_ENUM) throw new Error('invalid precision enum was accepted');
            gl.clearColor(0.2, 0.4, 0.6, 1.0);
            gl.clear(gl.COLOR_BUFFER_BIT);
            if (gl.createShader(0x1234) !== null) throw new Error('invalid shader type was accepted');
            gl.readPixels(-1, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
            if (gl.getError() !== gl.INVALID_ENUM || gl.getError() !== gl.NO_ERROR) throw new Error('WebGL error queue did not preserve first error');
            const unsupported = gl.createShader(gl.VERTEX_SHADER);
            gl.shaderSource(unsupported, 'attribute vec3 position; void main( { gl_Position = vec4(position, 1.0); }');
            gl.compileShader(unsupported);
            if (gl.getShaderParameter(unsupported, gl.COMPILE_STATUS) !== false || gl.getShaderInfoLog(unsupported).length === 0) throw new Error('invalid GLSL compiled silently');
            if (gl.getShaderParameter(unsupported, 0x1234) !== null || gl.getError() !== gl.INVALID_ENUM) throw new Error('invalid shader pname was accepted');
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            if (gl.getError() !== gl.INVALID_OPERATION) throw new Error('drawArrays without a program did not fail');
            ",
        )
        .unwrap();
    let cleared = document.render_at_time(0.0).unwrap();
    assert_eq!(cleared.pixel(5, 5), Some([51, 102, 153, 255]));

    document
        .execute(
            r"
            gl.enable(gl.SCISSOR_TEST);
            gl.scissor(4, 2, 6, 5);
            gl.enable(gl.DEPTH_TEST);
            if (gl.getError() !== gl.NO_ERROR || !gl.isEnabled(gl.DEPTH_TEST)) throw new Error('standard capability state was not retained');
            gl.enable(0x1234);
            if (gl.getError() !== gl.INVALID_ENUM) throw new Error('unknown capability was accepted');
            if (gl.getParameter(gl.SCISSOR_BOX).join(',') !== '4,2,6,5' || gl.getParameter(gl.MAX_VERTEX_ATTRIBS) !== 16 || gl.getParameter(gl.MAX_VIEWPORT_DIMS).join(',') !== '16384,16384') throw new Error('WebGL state/max parameter query failed');
            if (gl.getParameter(gl.IMPLEMENTATION_COLOR_READ_FORMAT) !== gl.RGBA || gl.getParameter(gl.IMPLEMENTATION_COLOR_READ_TYPE) !== gl.UNSIGNED_BYTE) throw new Error('readPixels format discovery failed');
            if (gl.getParameter(0x1234) !== null || gl.getError() !== gl.INVALID_ENUM) throw new Error('invalid getParameter pname was accepted');
            if (gl.getParameter(gl.MAX_TEXTURE_SIZE) !== 4096 || gl.getParameter(gl.MAX_VARYING_VECTORS) !== 8 || gl.getParameter(gl.MAX_VERTEX_UNIFORM_VECTORS) !== 256) throw new Error('capability limits are not truthful');
            gl.clearColor(1, 0, 0, 0.5);
            gl.clear(gl.COLOR_BUFFER_BIT);
            ",
        )
        .unwrap();
    let scissored = document.render_at_time(1.0).unwrap();
    assert_eq!(scissored.pixel(5, 6), Some([128, 0, 0, 255]));
    assert_eq!(scissored.pixel(12, 2), Some([51, 102, 153, 255]));

    document
        .execute(
            r"
            gl.disable(gl.SCISSOR_TEST);
            gl.colorMask(false, true, false, false);
            gl.clearColor(1, 1, 1, 0);
            gl.clear(gl.COLOR_BUFFER_BIT);
            ",
        )
        .unwrap();
    let masked = document.render_at_time(2.0).unwrap();
    assert_eq!(masked.pixel(5, 6), Some([128, 128, 0, 255]));
    assert_eq!(masked.pixel(12, 2), Some([51, 255, 153, 255]));
    document
        .execute(
            r"
            gl.disable(gl.DEPTH_TEST);
            const pixels = new Uint8Array(16 * 12 * 4);
            gl.readPixels(0, 0, 16, 12, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
            const inside = (5 * 16 + 5) * 4;
            const outside = (9 * 16 + 12) * 4;
            if (pixels[inside] !== 255 || pixels[inside + 1] !== 255 || pixels[inside + 2] !== 0 || pixels[inside + 3] !== 128) {
                throw new Error('wrong readPixels inside result: ' + Array.from(pixels.slice(inside, inside + 4)));
            }
            if (pixels[outside] !== 51 || pixels[outside + 1] !== 255 || pixels[outside + 2] !== 153 || pixels[outside + 3] !== 255) {
                throw new Error('wrong readPixels outside result: ' + Array.from(pixels.slice(outside, outside + 4)));
            }
            gl.readPixels(-1, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
            if (gl.getError() !== gl.INVALID_VALUE || gl.getError() !== gl.NO_ERROR) throw new Error('WebGL error state did not round-trip');

            const buffer = gl.createBuffer();
            if (!(buffer instanceof WebGLBuffer)) throw new Error('createBuffer did not return a buffer');
            if (!gl.isBuffer(buffer)) throw new Error('buffer predicate failed');
            gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
            gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([1]), 0x1234);
            if (gl.getError() !== gl.INVALID_ENUM) throw new Error('invalid buffer usage was accepted');
            gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, 0, 3]), gl.STATIC_DRAW);
            if (gl.getBufferParameter(gl.ARRAY_BUFFER, gl.BUFFER_SIZE) !== 24) throw new Error('wrong uploaded buffer size');
            if (gl.getBufferParameter(gl.ARRAY_BUFFER, gl.BUFFER_USAGE) !== gl.STATIC_DRAW) throw new Error('wrong buffer usage');
            if (gl.getBufferParameter(gl.ARRAY_BUFFER, 0x1234) !== null || gl.getError() !== gl.INVALID_ENUM) throw new Error('invalid buffer pname was accepted');
            gl.bufferSubData(gl.ARRAY_BUFFER, 0, new Float32Array([2]));
            gl.bufferSubData(gl.ARRAY_BUFFER, 24, new Float32Array([1]));
            if (gl.getError() !== gl.INVALID_VALUE) throw new Error('out-of-range bufferSubData did not fail');
            gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 8, 0);
            gl.enableVertexAttribArray(0);
            gl.vertexAttrib4f(1, 0.25, 0.5, 0.75, 1);
            gl.disableVertexAttribArray(0);
            gl.enableVertexAttribArray(16);
            if (gl.getError() !== gl.INVALID_VALUE) throw new Error('invalid vertex attribute index did not fail');
            gl.colorMask(true, true, true, true);
            gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.75, -0.5, -0.25, -0.5, -0.75, 0.5]), gl.STATIC_DRAW);
            gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 8, 0);
            gl.enableVertexAttribArray(0);
            const vertex = gl.createShader(gl.VERTEX_SHADER);
            gl.shaderSource(vertex, 'attribute vec2 a_position; uniform vec2 u_offset; uniform mat4 u_matrix; void main() { gl_Position = u_matrix * vec4(a_position + u_offset, 0.0, 1.0); }');
            if (!gl.getShaderSource(vertex).includes('uniform mat4 u_matrix')) throw new Error('getShaderSource failed');
            if (gl.getShaderParameter(vertex, gl.COMPILE_STATUS) !== false) throw new Error('new shader source retained stale compiled state');
            gl.compileShader(vertex);
            if (gl.getShaderParameter(vertex, gl.SHADER_TYPE) !== gl.VERTEX_SHADER || gl.getShaderParameter(vertex, gl.DELETE_STATUS) !== false) throw new Error('shader metadata queries failed');
            const fragment = gl.createShader(gl.FRAGMENT_SHADER);
            gl.shaderSource(fragment, 'precision mediump float; uniform vec4 u_color; void main() { gl_FragColor = u_color; }');
            gl.compileShader(fragment);
            if (!gl.getShaderParameter(vertex, gl.COMPILE_STATUS) || !gl.getShaderParameter(fragment, gl.COMPILE_STATUS)) throw new Error('supported shader did not compile: ' + gl.getShaderInfoLog(vertex) + gl.getShaderInfoLog(fragment));
            const program = gl.createProgram();
            gl.shaderSource({}, 'void main() {}');
            if (gl.getError() !== gl.INVALID_OPERATION) throw new Error('invalid shaderSource target was accepted');
            gl.attachShader(program, {});
            if (gl.getError() !== gl.INVALID_OPERATION) throw new Error('non-shader attachment was accepted');
            gl.attachShader(program, vertex); gl.attachShader(program, fragment);
            if (gl.getAttachedShaders(program).join(',') !== [vertex, fragment].join(',')) throw new Error('getAttachedShaders failed');
            if (!gl.isProgram(program) || !gl.isShader(vertex)) throw new Error('program/shader predicates failed');
            gl.bindAttribLocation(program, 0, 'a_position'); gl.linkProgram(program);
            if (gl.getProgramParameter(program, 0x1234) !== null || gl.getError() !== gl.INVALID_ENUM) throw new Error('invalid program pname was accepted');
            if (!gl.getProgramParameter(program, gl.LINK_STATUS) || gl.getAttribLocation(program, 'a_position') !== 0) throw new Error('shader link failed');
            if (gl.getProgramParameter(program, gl.ATTACHED_SHADERS) !== 2 || gl.getProgramParameter(program, gl.DELETE_STATUS) !== false) throw new Error('program metadata queries failed');
            if (gl.getActiveAttrib(program, 0).name !== 'a_position' || gl.getActiveAttrib(program, 0).type !== gl.FLOAT_VEC2) throw new Error('active attribute reflection failed');
            if (gl.getProgramParameter(program, gl.ACTIVE_UNIFORMS) !== 3) throw new Error('wrong active uniform count');
            const uniformNames = [0, 1, 2].map(index => gl.getActiveUniform(program, index).name).sort().join(',');
            if (uniformNames !== 'u_color,u_matrix,u_offset') throw new Error('active uniform reflection failed: ' + uniformNames);
            gl.useProgram(program);
            gl.validateProgram(program);
            if (!gl.getProgramParameter(program, gl.VALIDATE_STATUS)) throw new Error('validateProgram failed');
            gl.uniform4f(gl.getUniformLocation(program, 'u_offset'), 0, 0, 0, 0);
            gl.uniformMatrix4fv(gl.getUniformLocation(program, 'u_matrix'), false, new Float32Array([1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1]));
            gl.uniform4f(gl.getUniformLocation(program, 'u_color'), 1, 0, 0, 1);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('simple triangle draw failed');
            const indexBuffer = gl.createBuffer();
            gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, indexBuffer);
            gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array([0, 1, 2]), gl.STATIC_DRAW);
            gl.uniform4f(gl.getUniformLocation(program, 'u_color'), 0, 1, 0, 1);
            gl.drawElements(gl.TRIANGLES, 3, gl.UNSIGNED_SHORT, 0);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('indexed triangle draw failed');
            gl.uniformMatrix4fv(gl.getUniformLocation(program, 'u_matrix'), false, new Float32Array([0.5,0,0,0, 0,0.5,0,0, 0,0,1,0, 0,0,0,1]));
            gl.uniform4f(gl.getUniformLocation(program, 'u_color'), 1, 0, 0, 1);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('matrix-transformed triangle draw failed');
            gl.uniformMatrix4fv(gl.getUniformLocation(program, 'u_matrix'), false, new Float32Array([1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1]));
            gl.uniform4f(gl.getUniformLocation(program, 'u_color'), 0, 0, 1, 1);
            gl.enable(gl.SCISSOR_TEST);
            gl.scissor(0, 0, 4, 12);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            gl.disable(gl.SCISSOR_TEST);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('scissored triangle draw failed');
            gl.colorMask(true, false, false, false);
            gl.uniformMatrix4fv(gl.getUniformLocation(program, 'u_matrix'), false, new Float32Array([1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1]));
            gl.uniform4f(gl.getUniformLocation(program, 'u_color'), 1, 1, 1, 1);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            gl.colorMask(true, true, true, true);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('color-masked triangle draw failed');
            gl.viewport(8, 0, 8, 12);
            gl.uniform4f(gl.getUniformLocation(program, 'u_color'), 1, 1, 0, 1);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('viewport-transformed triangle draw failed');
            gl.deleteBuffer(indexBuffer);
            if (gl.isBuffer(indexBuffer)) throw new Error('deleted buffer still reported valid');
            gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, indexBuffer);
            if (gl.getError() !== gl.INVALID_OPERATION) throw new Error('deleted buffer was rebound');
            // Keep the position buffer alive for the blend-mode assertions below.
            ",
        )
        .unwrap();
    let drawn = document.render_at_time(3.0).unwrap();
    assert_eq!(drawn.pixel(3, 8), Some([255, 0, 255, 255]));
    let transformed = drawn.pixel(6, 7).unwrap();
    assert!(
        transformed[0] > 160 && transformed[1] < 100 && transformed[2] < 10,
        "matrix-transformed triangle pixel: {transformed:?}"
    );
    let viewport_pixel = drawn.pixel(9, 6).unwrap();
    assert!(
        viewport_pixel[0] > 220 && viewport_pixel[1] > 220 && viewport_pixel[2] < 20,
        "viewport-transformed triangle pixel: {viewport_pixel:?}"
    );
    assert_eq!(drawn.pixel(12, 3), Some([51, 255, 153, 255]));
    document
        .execute(
            r"
            gl.viewport(0, 0, 16, 12);
            gl.disable(gl.BLEND);
            gl.clearColor(0.2, 0.4, 0.6, 1); gl.clear(gl.COLOR_BUFFER_BIT);
            gl.uniform4f(gl.getUniformLocation(program, 'u_color'), 1, 0, 0, 0.5);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('unblended draw failed');
            ",
        )
        .unwrap();
    let unblended = document.render_at_time(4.0).unwrap().pixel(3, 8).unwrap();
    assert!(
        (115..=140).contains(&unblended[0]) && unblended[1] < 10 && unblended[2] < 10,
        "BLEND-disabled replacement pixel: {unblended:?}"
    );
    document
        .execute(
            r"
            gl.enable(gl.BLEND);
            gl.clearColor(0.2, 0.4, 0.6, 1); gl.clear(gl.COLOR_BUFFER_BIT);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('blended draw failed');
            ",
        )
        .unwrap();
    let blended = document.render_at_time(5.0).unwrap().pixel(3, 8).unwrap();
    assert!(
        blended[0] > 140 && (35..=70).contains(&blended[1]) && (60..=95).contains(&blended[2]),
        "BLEND-enabled SourceOver pixel: {blended:?}"
    );
    document
        .execute(
            r"
            gl.blendFunc(gl.SRC_ALPHA, gl.ONE);
            gl.blendEquation(gl.FUNC_ADD);
            gl.clearColor(0.2, 0.4, 0.6, 1); gl.clear(gl.COLOR_BUFFER_BIT);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            const blendError = gl.getError();
            if (blendError !== gl.NO_ERROR) throw new Error('additive blend draw failed: ' + blendError);
            gl.blendFunc(0x1234, gl.ONE);
            if (gl.getError() !== gl.INVALID_ENUM) throw new Error('unsupported blendFunc was accepted');
            gl.blendEquation(0x1234);
            if (gl.getError() !== gl.INVALID_ENUM) throw new Error('unsupported blendEquation was accepted');
            ",
        )
        .unwrap();
    let additive = document.render_at_time(6.0).unwrap().pixel(3, 8).unwrap();
    assert!(
        additive[0] > 160 && (90..=115).contains(&additive[1]) && additive[2] > 140,
        "additive blend pixel: {additive:?}"
    );
    document
        .execute(
            r"
            gl.disable(gl.BLEND);
            const byteBuffer = gl.createBuffer();
            gl.bindBuffer(gl.ARRAY_BUFFER, byteBuffer);
            gl.bufferData(gl.ARRAY_BUFFER, new Uint8Array([255,0, 255,255, 0,255]), gl.STATIC_DRAW);
            gl.vertexAttribPointer(0, 2, gl.UNSIGNED_BYTE, true, 0, 0);
            gl.clearColor(0, 0, 0, 1); gl.clear(gl.COLOR_BUFFER_BIT);
            gl.uniform4f(gl.getUniformLocation(program, 'u_color'), 0, 1, 1, 1);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('normalized byte attribute draw failed');
            ",
        )
        .unwrap();
    let normalized = document.render_at_time(7.0).unwrap().pixel(13, 2).unwrap();
    assert!(
        normalized[0] < 10 && normalized[1] > 245 && normalized[2] > 245,
        "normalized UNSIGNED_BYTE vertex pixel: {normalized:?}"
    );
    document
        .execute(
            r"
            const literalFragment = gl.createShader(gl.FRAGMENT_SHADER);
            gl.shaderSource(literalFragment, 'precision mediump float; void main() { gl_FragColor = vec4(1.0, 0.0, 1.0, 1.0); }');
            gl.compileShader(literalFragment);
            const literalProgram = gl.createProgram();
            gl.attachShader(literalProgram, vertex); gl.attachShader(literalProgram, literalFragment);
            gl.bindAttribLocation(literalProgram, 0, 'a_position'); gl.linkProgram(literalProgram);
            if (!gl.getProgramParameter(literalProgram, gl.LINK_STATUS)) throw new Error('literal color shader failed');
            gl.useProgram(literalProgram);
            gl.uniform4f(gl.getUniformLocation(literalProgram, 'u_offset'), 0, 0, 0, 0);
            gl.uniformMatrix4fv(gl.getUniformLocation(literalProgram, 'u_matrix'), false, new Float32Array([1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1]));
            gl.clearColor(0, 0, 0, 1); gl.clear(gl.COLOR_BUFFER_BIT);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('literal color draw failed');
            ",
        )
        .unwrap();
    assert_eq!(
        document.render_at_time(8.0).unwrap().pixel(13, 2),
        Some([255, 0, 255, 255])
    );
    document
        .execute(
            r"
            const stripBuffer = gl.createBuffer();
            gl.bindBuffer(gl.ARRAY_BUFFER, stripBuffer);
            gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1,-1, 1,-1, -1,1, 1,1]), gl.STATIC_DRAW);
            gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
            gl.clearColor(0, 0, 0, 1); gl.clear(gl.COLOR_BUFFER_BIT);
            gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('triangle strip draw failed');
            ",
        )
        .unwrap();
    let strip_pixel = document.render_at_time(9.0).unwrap().pixel(8, 6).unwrap();
    assert!(
        strip_pixel[0] > 180 && strip_pixel[1] < 10 && strip_pixel[2] > 180,
        "TRIANGLE_STRIP coverage pixel: {strip_pixel:?}"
    );
    document
        .execute(
            r"
            const rgbFragment = gl.createShader(gl.FRAGMENT_SHADER);
            gl.shaderSource(rgbFragment, 'precision mediump float; uniform vec3 u_rgb; void main() { gl_FragColor = vec4(u_rgb, 1.0); }');
            gl.compileShader(rgbFragment);
            const rgbProgram = gl.createProgram();
            gl.attachShader(rgbProgram, vertex); gl.attachShader(rgbProgram, rgbFragment);
            gl.bindAttribLocation(rgbProgram, 0, 'a_position'); gl.linkProgram(rgbProgram);
            if (!gl.getProgramParameter(rgbProgram, gl.LINK_STATUS)) throw new Error('vec3 color program failed: ' + gl.getShaderInfoLog(rgbFragment));
            gl.useProgram(rgbProgram);
            gl.uniform4f(null, 1, 2, 3, 4);
            gl.uniform2fv(null, new Float32Array(2));
            gl.uniform3fv(null, new Float32Array(3));
            gl.uniform4fv(null, new Float32Array(4));
            gl.uniformMatrix4fv(gl.getUniformLocation(rgbProgram, 'missing'), false, new Float32Array(16));
            if (gl.getError() !== gl.NO_ERROR) throw new Error('null uniform location was not ignored');
            gl.uniform4f(gl.getUniformLocation(rgbProgram, 'u_offset'), 0, 0, 0, 0);
            gl.uniformMatrix4fv(gl.getUniformLocation(rgbProgram, 'u_matrix'), false, new Float32Array([1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1]));
            gl.uniform3fv(gl.getUniformLocation(rgbProgram, 'u_rgb'), new Float32Array([1, 0, 1]));
            gl.clearColor(0, 0, 0, 1); gl.clear(gl.COLOR_BUFFER_BIT);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('vec3 color draw failed');
            ",
        )
        .unwrap();
    let rgb_pixel = document.render_at_time(10.0).unwrap().pixel(4, 9).unwrap();
    assert!(
        rgb_pixel[0] > 180 && rgb_pixel[1] < 10 && rgb_pixel[2] > 180,
        "vec3 color pixel: {rgb_pixel:?}"
    );
    document
        .execute(
            r"
            const previousElement = gl.createBuffer();
            gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, previousElement);
            gl.clearColor(0, 0, 0, 1); gl.clear(gl.COLOR_BUFFER_BIT);
            gl.drawArrays(gl.TRIANGLE_FAN, 0, 4);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('triangle fan draw failed');
            ",
        )
        .unwrap();
    let fan_pixel = document.render_at_time(12.0).unwrap().pixel(4, 9).unwrap();
    assert!(
        fan_pixel[0] > 180 && fan_pixel[1] < 10 && fan_pixel[2] > 180,
        "TRIANGLE_FAN coverage pixel: {fan_pixel:?}"
    );
    document
        .execute(
            "gl.clearColor(NaN, 2, -1, Infinity); gl.clear(gl.COLOR_BUFFER_BIT); if (gl.getError() !== gl.NO_ERROR) throw new Error('clearColor normalization failed');",
        )
        .unwrap();
    assert_eq!(
        document.render_at_time(13.0).unwrap().pixel(8, 6),
        Some([0, 0, 0, 255])
    );
    document
        .execute(
            "gl.detachShader(program, vertex); if (gl.getAttachedShaders(program).length !== 1 || gl.getProgramParameter(program, gl.LINK_STATUS) !== false) throw new Error('detachShader did not invalidate program'); gl.useProgram(program); if (gl.getError() !== gl.INVALID_OPERATION) throw new Error('detached program became current');",
        )
        .unwrap();
    document
        .execute(
            "gl.bindAttribLocation(rgbProgram, 0, 'a_position'); if (gl.getProgramParameter(rgbProgram, gl.LINK_STATUS) !== false) throw new Error('bindAttribLocation did not invalidate link'); gl.linkProgram(rgbProgram); gl.deleteProgram(rgbProgram); if (gl.isProgram(rgbProgram)) throw new Error('deleted program still valid'); gl.deleteShader(rgbFragment); if (gl.isShader(rgbFragment)) throw new Error('deleted shader still valid');",
        )
        .unwrap();
}

#[test]
fn webgl_rust_glsl_interpreter_executes_vec3_and_matrix_program() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 32px; height: 32px; }
    </style></head><body><canvas id="stage" width="32" height="32"></canvas><script>
        const canvas = document.querySelector('#stage');
        const gl = canvas.getContext('webgl');
        const vertex = gl.createShader(gl.VERTEX_SHADER);
        gl.shaderSource(vertex, `precision highp float;
            attribute vec3 position;
            attribute vec3 a_color;
            uniform mat4 u_transform;
            uniform vec2 u_bias;
            varying vec3 v_color;
            void main() { v_color = a_color; gl_Position = u_transform * vec4(position + vec3(u_bias, 0.0), 1.0); }`);
        gl.compileShader(vertex);
        if (!gl.getShaderParameter(vertex, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(vertex));
        const fragment = gl.createShader(gl.FRAGMENT_SHADER);
        gl.shaderSource(fragment, `precision highp float;
            uniform vec3 u_rgb;
            uniform float u_alpha;
            varying vec3 v_color;
            void main() { gl_FragColor = vec4(v_color * u_rgb, u_alpha); }`);
        gl.compileShader(fragment);
        if (!gl.getShaderParameter(fragment, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(fragment));
        const program = gl.createProgram();
        gl.attachShader(program, vertex); gl.attachShader(program, fragment);
        gl.bindAttribLocation(program, 0, 'position'); gl.bindAttribLocation(program, 1, 'a_color'); gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
        gl.useProgram(program);
        gl.uniformMatrix4fv(gl.getUniformLocation(program, 'u_transform'), false, new Float32Array([
            1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1
        ]));
        gl.uniform2f(gl.getUniformLocation(program, 'u_bias'), 0, 0);
        gl.uniform3fv(gl.getUniformLocation(program, 'u_rgb'), new Float32Array([0.2, 0.8, 0.4]));
        gl.uniform1f(gl.getUniformLocation(program, 'u_alpha'), 0.75);
        const texture = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 2, 2, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(16));
        const textureInfo = __rw_webgl_texture_level_info(gl.__handle, texture.__id, gl.TEXTURE_2D, 0);
        if (textureInfo.join(',') !== '2,2,6408,6408,5121,16') throw new Error('texture upload storage mismatch: ' + textureInfo.join(','));
        const positions = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, positions);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.9,-0.9,0, 0.9,-0.9,0, 0,0.9,0]), gl.STATIC_DRAW);
        gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
        gl.disableVertexAttribArray(1); gl.vertexAttrib3f(1, 1, 1, 1);
        gl.clearColor(0, 0, 0, 1); gl.clear(gl.COLOR_BUFFER_BIT);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        if (gl.getError() !== gl.NO_ERROR) throw new Error('general GLSL draw raised a WebGL error');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 32,
            height: 32,
        },
    )
    .unwrap();
    let pixel = document.render_at_time(0.0).unwrap().pixel(16, 20).unwrap();
    // The canvas is composited over the black page, so 0.75 alpha becomes opaque
    // premultiplied RGB in the final frame.
    assert!(pixel[0].abs_diff(38) <= 2, "red: {pixel:?}");
    assert!(pixel[1].abs_diff(153) <= 2, "green: {pixel:?}");
    assert!(pixel[2].abs_diff(76) <= 2, "blue: {pixel:?}");
    assert_eq!(pixel[3], 255);
    let adapter = document.webgl_adapter_diagnostics();
    assert_eq!(adapter.attempted_glsl_draws, 1);
    assert_eq!(
        adapter.gpu_path_draws + adapter.cpu_fallback_draws,
        1,
        "the successful linked draw must have one classified path"
    );
    assert_eq!(adapter.unclassified_glsl_draws, 0);
    assert_eq!(
        adapter.cpu_fallback_reasons.values().sum::<u64>(),
        adapter.cpu_fallback_draws
    );
    let summary = document.diagnostic_summary();
    assert_eq!(summary.webgl_adapter.attempted_glsl_draws, 1);
    assert_eq!(summary.webgl_adapter.unclassified_glsl_draws, 0);
}

#[test]
#[allow(clippy::too_many_lines)]
fn webgl_framebuffer_renders_depth_tested_texture_consumed_by_default_target() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 32px; height: 32px; }
    </style></head><body><canvas id="stage" width="32" height="32"></canvas><script>
        const gl = document.querySelector('#stage').getContext('webgl');
        const compile = (type, source) => {
            const shader = gl.createShader(type);
            gl.shaderSource(shader, source); gl.compileShader(shader);
            if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader));
            return shader;
        };
        const link = (vertexSource, fragmentSource, attributes) => {
            const program = gl.createProgram();
            gl.attachShader(program, compile(gl.VERTEX_SHADER, vertexSource));
            gl.attachShader(program, compile(gl.FRAGMENT_SHADER, fragmentSource));
            attributes.forEach((name, index) => gl.bindAttribLocation(program, index, name));
            gl.linkProgram(program);
            if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
            return program;
        };
        const solid = link(['precision highp float;', 'attribute vec2 position;', 'void main() { gl_Position = vec4(position, 0.0, 1.0); }'].join('\n'), ['precision highp float;', 'uniform vec4 tint;', 'void main() { gl_FragColor = tint; }'].join('\n'), ['position']);
        const sample = link(['precision highp float;', 'attribute vec2 position;', 'varying vec2 vUv;', 'void main() { vUv = position * 0.5 + 0.5; gl_Position = vec4(position, 0.0, 1.0); }'].join('\n'), ['precision highp float;', 'uniform sampler2D u_map;', 'varying vec2 vUv;', 'void main() { gl_FragColor = texture2D(u_map, vUv); }'].join('\n'), ['position']);
        const positions = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, positions);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.9,-0.9, 0.9,-0.9, 0,0.9]), gl.STATIC_DRAW);
        gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);

        const texture = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 8, 8, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
        const depth = gl.createRenderbuffer();
        gl.bindRenderbuffer(gl.RENDERBUFFER, depth);
        gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_COMPONENT16, 8, 8);
        const framebuffer = gl.createFramebuffer();
        gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
        gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0);
        gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.RENDERBUFFER, depth);
        if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) throw new Error('framebuffer is incomplete');
        gl.viewport(0, 0, 8, 8);
        gl.enable(gl.DEPTH_TEST); gl.depthFunc(gl.LESS); gl.depthMask(true);
        gl.clearColor(0.25, 0.5, 0.75, 1); gl.clearDepth(1);
        gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
        gl.useProgram(solid);
        gl.uniform4f(gl.getUniformLocation(solid, 'tint'), 1, 0, 0, 1);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        gl.uniform4f(gl.getUniformLocation(solid, 'tint'), 0, 1, 0, 1);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        const inside = new Uint8Array(4), outside = new Uint8Array(4);
        gl.readPixels(4, 4, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, inside);
        gl.readPixels(0, 7, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, outside);
        if (inside.join(',') !== '255,0,0,255') throw new Error('FBO draw or depth result: ' + inside.join(','));
        if (outside.join(',') !== '64,128,191,255') throw new Error('FBO clear/readback result: ' + outside.join(','));

        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        gl.viewport(0, 0, 32, 32); gl.disable(gl.DEPTH_TEST);
        gl.clearColor(0, 0, 0, 1); gl.clear(gl.COLOR_BUFFER_BIT);
        gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.useProgram(sample);
        gl.uniform1i(gl.getUniformLocation(sample, 'u_map'), 0);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1,-1, 3,-1, -1,3]), gl.STATIC_DRAW);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        if (gl.getError() !== gl.NO_ERROR) throw new Error('framebuffer workflow set a WebGL error');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 32,
            height: 32,
        },
    )
    .unwrap();
    assert_eq!(
        document.render_at_time(0.0).unwrap().pixel(16, 16),
        Some([255, 0, 0, 255])
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn webgl_framebuffer_stencil_and_depth_stencil_attachments_gate_draws() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 32px; height: 32px; }
    </style></head><body><canvas id="stage" width="32" height="32"></canvas><script>
        const gl = document.querySelector('#stage').getContext('webgl');
        const shader = (type, source) => {
            const value = gl.createShader(type); gl.shaderSource(value, source); gl.compileShader(value);
            if (!gl.getShaderParameter(value, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(value));
            return value;
        };
        const vertex = shader(gl.VERTEX_SHADER, [
            'precision highp float;',
            'attribute vec2 position; uniform float z;',
            'void main() { gl_Position = vec4(position, z, 1.0); }',
        ].join('\n'));
        const fragment = shader(gl.FRAGMENT_SHADER,
            'precision highp float; uniform vec4 tint; void main() { gl_FragColor = tint; }');
        const program = gl.createProgram();
        gl.attachShader(program, vertex); gl.attachShader(program, fragment);
        gl.bindAttribLocation(program, 0, 'position'); gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
        gl.useProgram(program);
        const positions = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, positions);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.9,-0.9, 0.9,-0.9, 0,0.9]), gl.STATIC_DRAW);
        gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
        const draw = (r, g, b, z = 0) => {
            gl.uniform4f(gl.getUniformLocation(program, 'tint'), r, g, b, 1);
            gl.uniform1f(gl.getUniformLocation(program, 'z'), z);
            gl.drawArrays(gl.TRIANGLES, 0, 3);
        };
        const expectFbo = (expected, label) => {
            const pixel = new Uint8Array(4);
            gl.readPixels(4, 4, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
            if (pixel.join(',') !== expected.join(',')) throw new Error(label + ': ' + pixel.join(','));
        };

        const texture = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 8, 8, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
        const framebuffer = gl.createFramebuffer();
        gl.bindFramebuffer(gl.FRAMEBUFFER, framebuffer);
        gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, texture, 0);
        const stencil = gl.createRenderbuffer();
        gl.bindRenderbuffer(gl.RENDERBUFFER, stencil);
        gl.renderbufferStorage(gl.RENDERBUFFER, gl.STENCIL_INDEX8, 8, 8);
        gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.STENCIL_ATTACHMENT, gl.RENDERBUFFER, stencil);
        if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) throw new Error('stencil FBO incomplete');

        gl.viewport(0, 0, 8, 8); gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ZERO);
        gl.enable(gl.STENCIL_TEST); gl.stencilMask(0xff);
        gl.clearColor(0, 0, 0, 1); gl.clearStencil(0);
        gl.clear(gl.COLOR_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
        gl.stencilFunc(gl.ALWAYS, 1, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
        draw(0, 1, 0); expectFbo([0,255,0,255], 'stencil FBO REPLACE');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.stencilMask(0);
        gl.stencilFunc(gl.ALWAYS, 3, 0xff); draw(0, 0, 1);
        expectFbo([0,0,255,255], 'stencil FBO masked write rejected color');
        gl.clearStencil(9); gl.clear(gl.STENCIL_BUFFER_BIT);
        gl.clear(gl.COLOR_BUFFER_BIT); gl.stencilMask(0xff);
        gl.stencilFunc(gl.EQUAL, 1, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
        draw(1, 0, 0); expectFbo([255,0,0,255], 'stencil FBO lost stored value');

        const depthStencil = gl.createRenderbuffer();
        gl.bindRenderbuffer(gl.RENDERBUFFER, depthStencil);
        gl.renderbufferStorage(gl.RENDERBUFFER, gl.DEPTH_STENCIL, 8, 8);
        gl.framebufferRenderbuffer(gl.FRAMEBUFFER, gl.DEPTH_STENCIL_ATTACHMENT, gl.RENDERBUFFER, depthStencil);
        if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) throw new Error('depth-stencil FBO incomplete');
        gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
        gl.enable(gl.DEPTH_TEST); gl.depthFunc(gl.LESS); gl.depthMask(true);
        gl.stencilFunc(gl.ALWAYS, 5, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
        draw(0, 1, 0, -0.5); expectFbo([0,255,0,255], 'depth-stencil FBO draw');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.disable(gl.DEPTH_TEST);
        gl.stencilFunc(gl.EQUAL, 5, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
        draw(0, 1, 1, 0.5); expectFbo([0,255,255,255], 'depth-stencil attachment lost stencil');
        if (gl.getError() !== gl.NO_ERROR) throw new Error('FBO stencil workflow set a WebGL error');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 32,
            height: 32,
        },
    )
    .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!((frame.width(), frame.height()), (32, 32));
}

#[test]
#[allow(clippy::too_many_lines)]
fn webgl_glsl_depth_mask_clear_culling_and_stencil_change_pixels() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 32px; height: 32px; }
    </style></head><body><canvas id="stage" width="32" height="32"></canvas><script>
        const gl = document.querySelector('#stage').getContext('webgl');
        const vertex = gl.createShader(gl.VERTEX_SHADER);
        gl.shaderSource(vertex, `precision highp float;
            attribute vec2 position;
            attribute float depth;
            uniform vec2 offset;
            void main() { gl_Position = vec4(position + offset, depth, 1.0); }`);
        gl.compileShader(vertex);
        if (!gl.getShaderParameter(vertex, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(vertex));
        const fragment = gl.createShader(gl.FRAGMENT_SHADER);
        gl.shaderSource(fragment, 'precision highp float; uniform vec4 tint; void main(){ gl_FragColor = tint; }');
        gl.compileShader(fragment);
        if (!gl.getShaderParameter(fragment, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(fragment));
        const program = gl.createProgram();
        gl.attachShader(program, vertex); gl.attachShader(program, fragment);
        gl.bindAttribLocation(program, 0, 'position'); gl.bindAttribLocation(program, 1, 'depth');
        gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
        gl.useProgram(program);
        gl.uniform2f(gl.getUniformLocation(program, 'offset'), 0, 0);
        const tint = gl.getUniformLocation(program, 'tint');
        const positions = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, positions);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.9,-0.9, 0.9,-0.9, 0,0.9]), gl.STATIC_DRAW);
        gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
        const depths = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, depths);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(3), gl.DYNAMIC_DRAW);
        gl.enableVertexAttribArray(1); gl.vertexAttribPointer(1, 1, gl.FLOAT, false, 0, 0);
        const setDepth = value => {
            gl.bindBuffer(gl.ARRAY_BUFFER, depths);
            gl.bufferSubData(gl.ARRAY_BUFFER, 0, new Float32Array([value, value, value]));
        };
        const draw = (r, g, b, a) => { gl.uniform4f(tint, r, g, b, a); gl.drawArrays(gl.TRIANGLES, 0, 3); };
        const expect = (expected, label) => {
            const pixel = new Uint8Array(4);
            gl.readPixels(16, 11, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
            if (pixel.join(',') !== expected.join(',')) throw new Error(label + ': ' + pixel.join(','));
        };
        gl.clearColor(0, 0, 0, 1); gl.clearDepth(1); gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
        gl.enable(gl.DEPTH_TEST); gl.depthFunc(gl.LESS); gl.depthMask(true);
        setDepth(0); draw(1, 0, 0, 1); expect([255,0,0,255], 'far red did not write');
        setDepth(-0.5); draw(0, 1, 0, 1); expect([0,255,0,255], 'nearer green did not pass');
        setDepth(-0.9); gl.depthMask(false); draw(0, 0, 1, 1); expect([0,0,255,255], 'masked blue was not drawn');
        setDepth(-0.2); gl.depthMask(true); draw(1, 1, 0, 1); expect([0,0,255,255], 'depth writes ignored depthMask false');
        gl.disable(gl.DEPTH_TEST); gl.clear(gl.COLOR_BUFFER_BIT);
        setDepth(0.8); draw(1, 0, 0, 1); expect([255,0,0,255], 'disabled depth test rejected fragment');

        gl.clear(gl.COLOR_BUFFER_BIT); gl.enable(gl.CULL_FACE); gl.frontFace(gl.CCW); gl.cullFace(gl.BACK);
        setDepth(0); draw(0, 1, 1, 1); expect([0,255,255,255], 'front-facing CCW triangle was culled');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.cullFace(gl.FRONT); draw(1, 0, 1, 1); expect([0,0,0,255], 'FRONT culling kept CCW triangle');
        gl.disable(gl.CULL_FACE);

        gl.enable(gl.STENCIL_TEST); gl.clearStencil(0); gl.stencilMask(0xff);
        gl.clear(gl.COLOR_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
        gl.stencilFunc(gl.ALWAYS, 1, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
        draw(0, 1, 0, 1); expect([0,255,0,255], 'stencil REPLACE did not draw');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.stencilFunc(gl.EQUAL, 1, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
        draw(1, 0, 0, 1); expect([255,0,0,255], 'stencil EQUAL did not see stored reference');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.stencilMask(0); gl.stencilFunc(gl.ALWAYS, 3, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
        draw(0, 0, 1, 1); expect([0,0,255,255], 'write-masked stencil draw did not color');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.stencilMask(0xff); gl.stencilFunc(gl.EQUAL, 1, 0xff);
        draw(0, 1, 0, 1); expect([0,255,0,255], 'stencilMask(false) changed stored stencil');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.stencilFunc(gl.NOTEQUAL, 1, 0xff); draw(1, 0, 1, 1); expect([0,0,0,255], 'failing stencil test still colored');
        gl.disable(gl.STENCIL_TEST);
        if (gl.getError() !== gl.NO_ERROR) throw new Error('depth, culling or stencil path set a WebGL error');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 32,
            height: 32,
        },
    )
    .unwrap();
    assert_eq!(
        document.render_at_time(0.0).unwrap().pixel(16, 20),
        Some([0, 0, 0, 255])
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn webgl_stencil_separate_faces_apply_ref_masks_and_operations() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 16px; height: 16px; }
    </style></head><body><canvas id="stage" width="16" height="16"></canvas><script>
        const gl = document.querySelector('#stage').getContext('webgl');
        const vertex = gl.createShader(gl.VERTEX_SHADER);
        gl.shaderSource(vertex, `precision highp float;
            attribute vec2 position;
            void main() { gl_Position = vec4(position, 0.0, 1.0); }`);
        gl.compileShader(vertex);
        if (!gl.getShaderParameter(vertex, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(vertex));
        const fragment = gl.createShader(gl.FRAGMENT_SHADER);
        gl.shaderSource(fragment, 'precision highp float; uniform vec4 tint; void main(){ gl_FragColor = tint; }');
        gl.compileShader(fragment);
        if (!gl.getShaderParameter(fragment, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(fragment));
        const program = gl.createProgram();
        gl.attachShader(program, vertex); gl.attachShader(program, fragment);
        gl.bindAttribLocation(program, 0, 'position');
        gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
        gl.useProgram(program);
        const tint = gl.getUniformLocation(program, 'tint');
        const positions = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, positions);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.9,-0.9, 0.9,-0.9, 0,0.9]), gl.STATIC_DRAW);
        gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
        const draw = (r, g, b, a) => { gl.uniform4f(tint, r, g, b, a); gl.drawArrays(gl.TRIANGLES, 0, 3); };
        const expect = (expected, label) => {
            const pixel = new Uint8Array(4);
            gl.readPixels(8, 8, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
            if (pixel.join(',') !== expected.join(',')) throw new Error(label + ': ' + pixel.join(','));
        };

        gl.clearColor(0, 0, 0, 1); gl.clearStencil(0); gl.stencilMask(0xff);
        gl.clear(gl.COLOR_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
        gl.enable(gl.STENCIL_TEST);
        gl.stencilFuncSeparate(gl.FRONT, gl.ALWAYS, 0x11, 0xff);
        gl.stencilFuncSeparate(gl.BACK, gl.NEVER, 0x22, 0xff);
        gl.stencilOpSeparate(gl.FRONT, gl.KEEP, gl.KEEP, gl.REPLACE);
        gl.stencilOpSeparate(gl.BACK, gl.KEEP, gl.KEEP, gl.REPLACE);
        gl.stencilMaskSeparate(gl.FRONT, 0xff); gl.stencilMaskSeparate(gl.BACK, 0xff);
        gl.frontFace(gl.CW); draw(0, 1, 0, 1);
        expect([0,0,0,255], 'back-facing triangle used front stencil comparison');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.frontFace(gl.CCW); draw(1, 0, 0, 1);
        expect([255,0,0,255], 'front-facing triangle used back stencil comparison');

        gl.clearStencil(0); gl.clear(gl.COLOR_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
        gl.frontFace(gl.CW);
        gl.stencilMaskSeparate(gl.FRONT, 0xff); gl.stencilMaskSeparate(gl.BACK, 0x0f);
        gl.stencilFuncSeparate(gl.FRONT, gl.ALWAYS, 0x03, 0xff);
        gl.stencilFuncSeparate(gl.BACK, gl.ALWAYS, 0xab, 0xff);
        gl.stencilOpSeparate(gl.FRONT, gl.KEEP, gl.KEEP, gl.INVERT);
        gl.stencilOpSeparate(gl.BACK, gl.KEEP, gl.KEEP, gl.REPLACE);
        draw(0, 1, 0, 1); expect([0,255,0,255], 'back stencil pass rejected color');
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.stencilFuncSeparate(gl.BACK, gl.EQUAL, 0x0b, 0xff);
        gl.stencilOpSeparate(gl.BACK, gl.KEEP, gl.KEEP, gl.KEEP);
        draw(1, 0, 0, 1);
        expect([255,0,0,255], 'back stencil ref, operation or write mask was not applied');

        gl.clearStencil(0); gl.clear(gl.COLOR_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
        gl.stencilMaskSeparate(gl.BACK, 0xff);
        gl.stencilFuncSeparate(gl.BACK, gl.NEVER, 0x0d, 0xff);
        gl.stencilOpSeparate(gl.BACK, gl.REPLACE, gl.KEEP, gl.KEEP);
        draw(0, 1, 0, 1); expect([0,0,0,255], 'stencil-failing draw wrote color');
        gl.clear(gl.COLOR_BUFFER_BIT);
        gl.stencilFuncSeparate(gl.BACK, gl.EQUAL, 0x0d, 0xff);
        gl.stencilOpSeparate(gl.BACK, gl.KEEP, gl.KEEP, gl.KEEP);
        draw(1, 0, 0, 1); expect([255,0,0,255], 'stencil-fail operation did not update storage');
        if (gl.getError() !== gl.NO_ERROR) throw new Error('separate stencil state set a WebGL error');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    assert_eq!(
        document.render_at_time(0.0).unwrap().pixel(8, 8),
        Some([255, 0, 0, 255])
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn webgl_native_stencil_persists_with_and_without_blending() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 16px; height: 16px; }
    </style></head><body><canvas id="stage" width="16" height="16"></canvas><script>
        const gl = document.querySelector('#stage').getContext('webgl');
        const vertex = gl.createShader(gl.VERTEX_SHADER);
        gl.shaderSource(vertex, `precision highp float;
            attribute vec2 position; uniform float z;
            void main() { gl_Position = vec4(position, z, 1.0); }`);
        gl.compileShader(vertex);
        if (!gl.getShaderParameter(vertex, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(vertex));
        const fragment = gl.createShader(gl.FRAGMENT_SHADER);
        gl.shaderSource(fragment, 'precision highp float; uniform vec4 tint; void main(){ gl_FragColor = tint; }');
        gl.compileShader(fragment);
        if (!gl.getShaderParameter(fragment, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(fragment));
        const program = gl.createProgram();
        gl.attachShader(program, vertex); gl.attachShader(program, fragment);
        gl.bindAttribLocation(program, 0, 'position');
        gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
        gl.useProgram(program);
        const tint = gl.getUniformLocation(program, 'tint');
        const depth = gl.getUniformLocation(program, 'z');
        const positions = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, positions);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.9,-0.9, 0.9,-0.9, 0,0.9]), gl.STATIC_DRAW);
        gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
        const draw = (r, g, b, z = 0) => {
            gl.uniform4f(tint, r, g, b, 1); gl.uniform1f(depth, z); gl.drawArrays(gl.TRIANGLES, 0, 3);
        };
        const expect = (expected, label) => {
            const pixel = new Uint8Array(4);
            gl.readPixels(8, 8, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
            if (pixel.join(',') !== expected.join(',')) throw new Error(label + ': ' + pixel.join(','));
        };

        gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ZERO);
        gl.clearColor(0, 0, 0, 1); gl.clearDepth(1); gl.clearStencil(0);
        gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
        gl.enable(gl.STENCIL_TEST); gl.stencilMask(0xff);
        gl.stencilFunc(gl.ALWAYS, 1, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
        draw(0, 1, 0); expect([0,255,0,255], 'initial stencil REPLACE did not draw');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.stencilMask(0);
        gl.stencilFunc(gl.ALWAYS, 3, 0xff); draw(0, 0, 1);
        expect([0,0,255,255], 'write-masked stencil draw did not color');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.stencilMask(0xff);
        gl.stencilFunc(gl.EQUAL, 1, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
        draw(1, 0, 0); expect([255,0,0,255], 'write mask changed persistent stencil');

        gl.clear(gl.COLOR_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
        gl.frontFace(gl.CW); gl.stencilMaskSeparate(gl.FRONT, 0xff); gl.stencilMaskSeparate(gl.BACK, 0x0f);
        gl.stencilFuncSeparate(gl.FRONT, gl.ALWAYS, 0xab, 0xff);
        gl.stencilFuncSeparate(gl.BACK, gl.ALWAYS, 0xab, 0xff);
        gl.stencilOpSeparate(gl.FRONT, gl.KEEP, gl.KEEP, gl.REPLACE);
        gl.stencilOpSeparate(gl.BACK, gl.KEEP, gl.KEEP, gl.REPLACE);
        draw(0, 1, 0); expect([0,255,0,255], 'back-face stencil REPLACE rejected color');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.stencilMaskSeparate(gl.BACK, 0xff);
        gl.stencilFuncSeparate(gl.BACK, gl.EQUAL, 0x0b, 0xff);
        gl.stencilOpSeparate(gl.BACK, gl.KEEP, gl.KEEP, gl.KEEP);
        draw(1, 0, 0); expect([255,0,0,255], 'back-face write mask was not retained');

        gl.frontFace(gl.CCW); gl.stencilMask(0xff);
        gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
        gl.enable(gl.DEPTH_TEST); gl.depthFunc(gl.LESS); gl.depthMask(true);
        gl.stencilFunc(gl.ALWAYS, 0, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
        draw(0, 1, 0, -0.5); expect([0,255,0,255], 'near draw did not establish depth');
        gl.stencilFunc(gl.ALWAYS, 9, 0xff); gl.stencilOp(gl.KEEP, gl.REPLACE, gl.KEEP);
        draw(1, 0, 0, 0.5); expect([0,255,0,255], 'depth-failing draw changed color');
        gl.disable(gl.DEPTH_TEST); gl.clear(gl.COLOR_BUFFER_BIT);
        gl.stencilFunc(gl.EQUAL, 9, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
        draw(0, 0, 1); expect([0,0,255,255], 'depth-fail operation did not update stencil');

        gl.disable(gl.BLEND);
        gl.clear(gl.COLOR_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
        gl.stencilMask(0xff); gl.stencilFunc(gl.ALWAYS, 7, 0xff);
        gl.stencilOp(gl.KEEP, gl.KEEP, gl.REPLACE);
        draw(1, 0, 1); expect([255,0,255,255], 'unblended stencil REPLACE did not draw');
        gl.clear(gl.COLOR_BUFFER_BIT); gl.stencilFunc(gl.EQUAL, 7, 0xff);
        gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
        draw(0, 1, 1); expect([0,255,255,255], 'unblended stencil EQUAL lost persistent value');
        if (gl.getError() !== gl.NO_ERROR) throw new Error('native stencil path set a WebGL error');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    assert_eq!(
        document.render_at_time(0.0).unwrap().pixel(8, 8),
        Some([0, 255, 255, 255])
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn webgl_depth_failure_updates_stencil_without_writing_color_or_depth() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 16px; height: 16px; }
    </style></head><body><canvas id="stage" width="16" height="16"></canvas><script>
        const gl = document.querySelector('#stage').getContext('webgl');
        const vertex = gl.createShader(gl.VERTEX_SHADER);
        gl.shaderSource(vertex, `precision highp float;
            attribute vec2 position;
            attribute float depth;
            void main() { gl_Position = vec4(position, depth, 1.0); }`);
        gl.compileShader(vertex);
        if (!gl.getShaderParameter(vertex, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(vertex));
        const fragment = gl.createShader(gl.FRAGMENT_SHADER);
        gl.shaderSource(fragment, 'precision highp float; uniform vec4 tint; void main(){ gl_FragColor = tint; }');
        gl.compileShader(fragment);
        if (!gl.getShaderParameter(fragment, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(fragment));
        const program = gl.createProgram();
        gl.attachShader(program, vertex); gl.attachShader(program, fragment);
        gl.bindAttribLocation(program, 0, 'position'); gl.bindAttribLocation(program, 1, 'depth');
        gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
        gl.useProgram(program);
        const tint = gl.getUniformLocation(program, 'tint');
        const positions = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, positions);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-0.9,-0.9, 0.9,-0.9, 0,0.9]), gl.STATIC_DRAW);
        gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
        const depths = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, depths);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(3), gl.DYNAMIC_DRAW);
        gl.enableVertexAttribArray(1); gl.vertexAttribPointer(1, 1, gl.FLOAT, false, 0, 0);
        const setDepth = value => {
            gl.bindBuffer(gl.ARRAY_BUFFER, depths);
            gl.bufferSubData(gl.ARRAY_BUFFER, 0, new Float32Array([value, value, value]));
        };
        const draw = (r, g, b, a) => { gl.uniform4f(tint, r, g, b, a); gl.drawArrays(gl.TRIANGLES, 0, 3); };
        const expect = (expected, label) => {
            const pixel = new Uint8Array(4);
            gl.readPixels(8, 8, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
            if (pixel.join(',') !== expected.join(',')) throw new Error(label + ': ' + pixel.join(','));
        };

        gl.clearColor(0, 0, 0, 1); gl.clearDepth(1); gl.clearStencil(0); gl.stencilMask(0xff);
        gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT | gl.STENCIL_BUFFER_BIT);
        gl.enable(gl.DEPTH_TEST); gl.depthFunc(gl.LESS); gl.depthMask(true);
        gl.enable(gl.STENCIL_TEST); gl.stencilFunc(gl.ALWAYS, 0, 0xff);
        gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
        setDepth(-0.5); draw(0, 1, 0, 1); expect([0,255,0,255], 'near draw did not establish depth');

        gl.stencilFunc(gl.ALWAYS, 9, 0xff); gl.stencilOp(gl.KEEP, gl.REPLACE, gl.KEEP);
        setDepth(0.5); draw(1, 0, 0, 1);
        expect([0,255,0,255], 'depth-failing draw changed color');
        gl.disable(gl.DEPTH_TEST); gl.clear(gl.COLOR_BUFFER_BIT);
        gl.stencilFunc(gl.EQUAL, 9, 0xff); gl.stencilOp(gl.KEEP, gl.KEEP, gl.KEEP);
        draw(0, 0, 1, 1); expect([0,0,255,255], 'depth-fail operation did not update stencil');

        gl.disable(gl.STENCIL_TEST); gl.enable(gl.DEPTH_TEST); gl.clear(gl.COLOR_BUFFER_BIT);
        setDepth(0.0); draw(1, 1, 0, 1);
        expect([0,0,0,255], 'depth-failing draw overwrote the nearer depth');
        if (gl.getError() !== gl.NO_ERROR) throw new Error('depth-fail state set a WebGL error');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    assert_eq!(
        document.render_at_time(0.0).unwrap().pixel(8, 8),
        Some([0, 0, 0, 255])
    );
}

#[test]
fn webgl_tex_image_accepts_canvas_imagedata_flip_and_premultiply() {
    let html = r#"<!doctype html><html><body><canvas id="stage" width="8" height="8"></canvas><script>
        const gl = document.querySelector('#stage').getContext('webgl');
        const source = document.createElement('canvas');
        source.width = 1; source.height = 2;
        const context = source.getContext('2d');
        context.fillStyle = '#ff0000'; context.fillRect(0, 0, 1, 1);
        context.fillStyle = '#0000ff'; context.fillRect(0, 1, 1, 1);
        const texture = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, texture);
        const raw = () => __rw_webgl_texture_level_pixels(gl.__handle, texture.__id, gl.TEXTURE_2D, 0);

        gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, source);
        if (raw().join(',') !== '255,0,0,255,0,0,255,255') throw new Error('canvas rows were not uploaded top-first');

        gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
        const rows = new ImageData(new Uint8ClampedArray([255,0,0,255, 0,0,255,255]), 1, 2);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, rows);
        if (raw().join(',') !== '0,0,255,255,255,0,0,255') throw new Error('UNPACK_FLIP_Y_WEBGL did not reverse rows');

        gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
        gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
        const translucent = new ImageData(new Uint8ClampedArray([200,100,50,128]), 1, 1);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, translucent);
        if (raw().join(',') !== '100,50,25,128') throw new Error('UNPACK_PREMULTIPLY_ALPHA_WEBGL mismatch');
        gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
        const mipPixels = new Uint8ClampedArray(4 * 4 * 4);
        for (let y = 0; y < 4; y++) for (let x = 0; x < 4; x++) {
            const offset = (y * 4 + x) * 4;
            mipPixels[offset] = x * 40; mipPixels[offset + 1] = y * 40;
            mipPixels[offset + 2] = (x + y) * 20; mipPixels[offset + 3] = 255;
        }
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 4, 4, 0, gl.RGBA, gl.UNSIGNED_BYTE, mipPixels);
        gl.generateMipmap(gl.TEXTURE_2D);
        const level1 = __rw_webgl_texture_level_pixels(gl.__handle, texture.__id, gl.TEXTURE_2D, 1);
        const level2 = __rw_webgl_texture_level_pixels(gl.__handle, texture.__id, gl.TEXTURE_2D, 2);
        if (level1.length !== 16 || level1.slice(0, 4).join(',') !== '20,20,20,255') throw new Error('mip level 1 mismatch: ' + level1.slice(0, 4).join(','));
        if (level2.join(',') !== '60,60,60,255') throw new Error('mip level 2 mismatch: ' + level2.join(','));
        gl.texSubImage2D(gl.TEXTURE_2D, 0, 1, 1, 2, 1, gl.RGBA, gl.UNSIGNED_BYTE,
            new Uint8Array([255,0,255,255, 0,255,255,128]));
        const updated = raw();
        if (updated.slice(20, 28).join(',') !== '255,0,255,255,0,255,255,128') throw new Error('texSubImage2D bytes mismatch');
        const subImage = new ImageData(new Uint8ClampedArray([255,0,0,255, 0,0,255,255]), 1, 2);
        gl.texSubImage2D(gl.TEXTURE_2D, 0, 2, 2, gl.RGBA, gl.UNSIGNED_BYTE, subImage);
        const domUpdated = raw();
        if (domUpdated.slice(40, 44).join(',') !== '255,0,0,255' || domUpdated.slice(56, 60).join(',') !== '0,0,255,255') throw new Error('DOM-source texSubImage2D bytes mismatch');
        gl.texSubImage2D(gl.TEXTURE_2D, 0, 3, 0, 2, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(8));
        if (gl.getError() !== gl.INVALID_VALUE) throw new Error('out-of-bounds texSubImage2D did not fail');
        const npot = new ImageData(new Uint8ClampedArray(12), 3, 1);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, npot);
        gl.generateMipmap(gl.TEXTURE_2D);
        if (gl.getError() !== gl.INVALID_OPERATION) throw new Error('non-power-of-two mipmap generation did not fail');
        if (gl.getError() !== gl.NO_ERROR) throw new Error('DOM texture upload set a WebGL error');
    </script></body></html>"#;
    ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 8,
            height: 8,
        },
    )
    .unwrap();
}

#[test]
#[allow(clippy::too_many_lines)]
fn webgl_active_uniform_arrays_report_size_and_upload_flat_values() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 16px; height: 16px; }
    </style></head><body><canvas id="stage" width="16" height="16"></canvas><script>
        const gl = document.querySelector('#stage').getContext('webgl');
        const compile = (type, source) => {
            const shader = gl.createShader(type);
            gl.shaderSource(shader, source); gl.compileShader(shader);
            if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader));
            return shader;
        };
        const program = gl.createProgram();
        gl.attachShader(program, compile(gl.VERTEX_SHADER, `precision highp float;
            attribute vec2 position;
            void main() { gl_Position = vec4(position, 0.0, 1.0); }`));
        gl.attachShader(program, compile(gl.FRAGMENT_SHADER, `precision highp float;
            uniform vec3 tints[2];
            void main() { gl_FragColor = vec4(tints[1], 1.0); }`));
        gl.bindAttribLocation(program, 0, 'position'); gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
        gl.useProgram(program);
        let active = null;
        for (let index = 0; index < gl.getProgramParameter(program, gl.ACTIVE_UNIFORMS); index++) {
            const uniform = gl.getActiveUniform(program, index);
            if (uniform && uniform.name === 'tints[0]') active = uniform;
        }
        if (!active || active.size !== 2 || active.type !== gl.FLOAT_VEC3) {
            throw new Error('array reflection mismatch: ' + JSON.stringify(active));
        }
        const location = gl.getUniformLocation(program, 'tints[0]');
        if (!location || !gl.getUniformLocation(program, 'tints')) throw new Error('array locations missing');
        gl.uniform3fv(location, new Float32Array([0.1, 0.2, 0.3, 0.6, 0.7, 0.8]));
        const positions = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, positions);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1,-1, 3,-1, -1,3]), gl.STATIC_DRAW);
        gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
        gl.clearColor(0, 0, 0, 1); gl.clear(gl.COLOR_BUFFER_BIT);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        const pixel = new Uint8Array(4); gl.readPixels(8, 8, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
        if (pixel.some((value, index) => Math.abs(value - [153,179,204,255][index]) > 1)) throw new Error('array uniform pixel mismatch: ' + pixel.join(','));
        if (gl.getError() !== gl.NO_ERROR) throw new Error('array uniform produced a WebGL error');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    let pixel = document.render_at_time(0.0).unwrap().pixel(8, 8).unwrap();
    for (actual, expected) in pixel.into_iter().zip([153, 179, 204, 255]) {
        assert!(actual.abs_diff(expected) <= 1, "{actual} vs {expected}");
    }
}

/// Two overlapping full-viewport triangles are submitted in one draw. With GPU fragments
/// enabled and reconciliation disabled, the opaque canvas is seeded into the floating
/// target and both premultiplied blend equations run in hardware. The default CPU path
/// remains the byte-level oracle for interior and scissored-out pixels.
#[test]
fn webgl_gpu_native_blend_composites_ordered_triangles_with_scissor() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 16px; height: 16px; }
    </style></head><body><canvas id="stage" width="16" height="16"></canvas><script>
        const gl = document.querySelector('#stage').getContext('webgl');
        const compile = (type, source) => {
            const shader = gl.createShader(type);
            gl.shaderSource(shader, source); gl.compileShader(shader);
            if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader));
            return shader;
        };
        const vertex = compile(gl.VERTEX_SHADER, `precision highp float;
            attribute vec2 position; attribute vec4 tint; varying vec4 vTint;
            void main() { gl_Position = vec4(position, 0.0, 1.0); vTint = tint; }`);
        const fragment = compile(gl.FRAGMENT_SHADER, `precision highp float;
            varying vec4 vTint; void main() { gl_FragColor = vTint; }`);
        const program = gl.createProgram();
        gl.attachShader(program, vertex); gl.attachShader(program, fragment);
        gl.bindAttribLocation(program, 0, 'position'); gl.bindAttribLocation(program, 1, 'tint');
        gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
        gl.useProgram(program);
        const positions = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, positions);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([
            -1,-1, 3,-1, -1,3,
            -1,-1, 3,-1, -1,3,
        ]), gl.STATIC_DRAW);
        gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
        const tints = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, tints);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([
            1,0,0,128/255, 1,0,0,128/255, 1,0,0,128/255,
            0,0,1,64/255, 0,0,1,64/255, 0,0,1,64/255,
        ]), gl.STATIC_DRAW);
        gl.enableVertexAttribArray(1); gl.vertexAttribPointer(1, 4, gl.FLOAT, false, 0, 0);
        gl.clearColor(32/255, 64/255, 96/255, 1); gl.clear(gl.COLOR_BUFFER_BIT);
        gl.enable(gl.BLEND);
        gl.blendFuncSeparate(
            gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA,
            gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
        gl.blendEquation(gl.FUNC_ADD);
        gl.enable(gl.SCISSOR_TEST); gl.scissor(2, 3, 5, 4);
        gl.drawArrays(gl.TRIANGLES, 0, 6);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        const targetTexture = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, targetTexture);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 8, 8, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
        const targetFramebuffer = gl.createFramebuffer();
        gl.bindFramebuffer(gl.FRAMEBUFFER, targetFramebuffer);
        gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, targetTexture, 0);
        if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE) throw new Error('blend target incomplete');
        gl.viewport(0, 0, 8, 8); gl.disable(gl.SCISSOR_TEST);
        gl.clearColor(10/255, 20/255, 30/255, 1); gl.clear(gl.COLOR_BUFFER_BIT);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        const targetPixel = new Uint8Array(4);
        gl.readPixels(4, 4, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, targetPixel);
        if (targetPixel.some((value, index) => Math.abs(value - [133,10,15,255][index]) > 1)) {
            throw new Error('native offscreen blend mismatch: ' + targetPixel.join(','));
        }
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        if (gl.getError() !== gl.NO_ERROR) throw new Error('native blend draw set a WebGL error');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    let composited = frame.pixel(4, 11).unwrap();
    for (actual, expected) in composited.into_iter().zip([182, 12, 50, 255]) {
        assert!(
            actual.abs_diff(expected) <= 1,
            "composited pixel {composited:?} differs from {expected}"
        );
    }
    assert_eq!(frame.pixel(4, 4), Some([32, 64, 96, 255]));
}

/// Transparent draws retain WebGL depth-test state across the deferred hardware batch.
/// The middle green draw is farther than the red depth writer and must be rejected; the
/// final blue draw is nearer and blends normally. With the deferred native flags enabled,
/// this also exercises uploading the CPU depth seed and reconciling contours under the
/// same `LESS` comparison.
#[test]
fn webgl_deferred_native_blend_honors_persistent_depth_test_and_writes() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 16px; height: 16px; }
    </style></head><body><canvas id="stage" width="16" height="16"></canvas><script>
        const gl = document.querySelector('#stage').getContext('webgl');
        const compile = (type, source) => {
            const shader = gl.createShader(type);
            gl.shaderSource(shader, source); gl.compileShader(shader);
            if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader));
            return shader;
        };
        const vertex = compile(gl.VERTEX_SHADER, `precision highp float;
            attribute vec3 position;
            void main() { gl_Position = vec4(position, 1.0); }`);
        const fragment = compile(gl.FRAGMENT_SHADER, `precision highp float;
            uniform vec4 tint;
            void main() { gl_FragColor = tint; }`);
        const program = gl.createProgram();
        gl.attachShader(program, vertex); gl.attachShader(program, fragment);
        gl.bindAttribLocation(program, 0, 'position');
        gl.linkProgram(program);
        if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
        gl.useProgram(program);
        const positions = gl.createBuffer();
        gl.bindBuffer(gl.ARRAY_BUFFER, positions);
        gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([
            -1,-1,-0.6, 3,-1,-0.6, -1,3,-0.6,
            -1,-1,-0.4, 3,-1,-0.4, -1,3,-0.4,
            -1,-1,-0.8, 3,-1,-0.8, -1,3,-0.8,
        ]), gl.STATIC_DRAW);
        gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
        const tint = gl.getUniformLocation(program, 'tint');
        gl.clearColor(32/255, 64/255, 96/255, 1); gl.clearDepth(1);
        gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
        gl.enable(gl.BLEND);
        gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
        gl.enable(gl.DEPTH_TEST); gl.depthFunc(gl.LESS); gl.depthMask(true); gl.disable(gl.CULL_FACE);
        gl.uniform4f(tint, 1, 0, 0, 153/255); gl.drawArrays(gl.TRIANGLES, 0, 3);
        gl.uniform4f(tint, 0, 1, 0, 128/255); gl.drawArrays(gl.TRIANGLES, 3, 3);
        gl.uniform4f(tint, 0, 0, 1, 128/255); gl.drawArrays(gl.TRIANGLES, 6, 3);
        if (gl.getError() !== gl.NO_ERROR) throw new Error('depth-tested native blend set a WebGL error');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    let pixel = frame.pixel(8, 8).unwrap();
    for (actual, expected) in pixel.into_iter().zip([83, 13, 147, 255]) {
        assert!(
            actual.abs_diff(expected) <= 2,
            "depth-tested composited pixel {pixel:?} differs from {expected}"
        );
    }
}

/// The shared benchmark probe queues transparent draws into a depth renderbuffer,
/// reads that target inside the page, then performs a CPU-admitted depth-tested draw.
/// Its in-page assertions fail unless GPU depth was written back with the correct row
/// orientation; this test makes that bridge contract part of the Rust regression suite.
#[test]
fn webgl_fbo_deferred_depth_writeback_continues_on_cpu_path() {
    let probe = include_str!("../../../fixtures/web/webgl-fbo-depth-continuation.js");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #000; }}
        canvas {{ display: block; width: 16px; height: 16px; }}
        </style></head><body><canvas id="stage" width="16" height="16"></canvas>
        <script>{probe}</script><script>
        setupThreeBench(null, document.querySelector('#stage'), 16, 16)(0.1);
        </script></body></html>"#
    );
    let mut document = ScriptedWebDocument::new(
        &html,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    document.render_at_time(0.1).unwrap();
}

#[test]
fn canvas_2d_arc_to_builds_tangent_rounded_rectangles() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 100px; height: 80px; }
    </style></head><body><canvas width="100" height="80"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 100,
            height: 80,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            let negative = false;
            try { ctx.arcTo(0, 0, 10, 0, -1); } catch (error) { negative = error.name === 'IndexSizeError'; }
            if (!negative) throw new Error('negative arcTo radius was accepted');
            ctx.fillStyle = '#22c55e';
            ctx.beginPath();
            ctx.moveTo(30, 10);
            ctx.arcTo(90, 10, 90, 70, 20);
            ctx.arcTo(90, 70, 30, 70, 20);
            ctx.arcTo(30, 70, 30, 10, 20);
            ctx.arcTo(30, 10, 90, 10, 20);
            ctx.closePath();
            ctx.fill();
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(60, 40), Some([34, 197, 94, 255]));
    assert_eq!(frame.pixel(40, 15), Some([34, 197, 94, 255]));
    assert_eq!(frame.pixel(31, 11), Some([0, 0, 0, 255]));
    assert_eq!(frame.pixel(89, 69), Some([0, 0, 0, 255]));
}

#[test]
fn offscreen_canvas_draws_exports_and_transfers_bitmaps() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 60px; height: 20px; }
    </style></head><body><canvas width="60" height="20"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 60,
            height: 20,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const visible = document.querySelector('canvas'), ctx = visible.getContext('2d');
            const offscreen = new OffscreenCanvas(20, 20), offctx = offscreen.getContext('2d');
            offctx.fillStyle = '#f97316'; offctx.fillRect(0, 0, 20, 20);
            ctx.drawImage(offscreen, 0, 0);
            const bitmap = offscreen.transferToImageBitmap();
            globalThis.__transferredBitmap = bitmap;
            if (!(bitmap instanceof ImageBitmap) || bitmap.width !== 20 || bitmap.height !== 20) throw new Error('ImageBitmap transfer');
            if (offctx.getImageData(10, 10, 1, 1).data[3] !== 0) throw new Error('transfer did not clear OffscreenCanvas');
            offctx.fillStyle = '#2563eb'; offctx.fillRect(0, 0, 20, 20);
            ctx.drawImage(bitmap, 20, 0); ctx.drawImage(offscreen, 40, 0);
            globalThis.__createdBitmap = null;
            createImageBitmap(bitmap, { sx: 2, sy: 4, sw: 12, sh: 10, resizeWidth: 6, resizeHeight: 5 }).then(value => { __createdBitmap = value; });
            const pattern = ctx.createPattern(offscreen, 'repeat');
            if (!(pattern instanceof CanvasPattern)) throw new Error('offscreen pattern');
            const gl = document.createElement('canvas').getContext('webgl'); const texture = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, texture); gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, offscreen);
            if (gl.getError() !== gl.NO_ERROR) throw new Error('offscreen WebGL upload');
            globalThis.__offscreenBlob = null; offscreen.convertToBlob({ type: 'image/png' }).then(blob => { globalThis.__offscreenBlob = blob; });
            ",
        )
        .unwrap();
    document
        .execute("if (!(__offscreenBlob instanceof Blob) || __offscreenBlob.type !== 'image/png' || __offscreenBlob.size < 40) throw new Error('OffscreenCanvas convertToBlob'); if (!(__createdBitmap instanceof ImageBitmap) || __createdBitmap.width !== 6 || __createdBitmap.height !== 5 || __createdBitmap.closed) throw new Error('createImageBitmap crop/resize'); __transferredBitmap.close(); let closedRejected = false; try { ctx.drawImage(__transferredBitmap, 0, 0); } catch (error) { closedRejected = error.name === 'InvalidStateError'; } if (!__transferredBitmap.closed || !closedRejected) throw new Error('closed ImageBitmap was accepted')")
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(10, 10), Some([249, 115, 22, 255]));
    assert_eq!(frame.pixel(30, 10), Some([249, 115, 22, 255]));
    assert_eq!(frame.pixel(45, 10), Some([37, 99, 235, 255]));
}

#[test]
fn dommatrix_interoperates_with_canvas_transforms_and_patterns() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 40px; height: 40px; }
    </style></head><body><canvas id="target" width="40" height="40"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 40,
            height: 40,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const identity = new DOMMatrix();
            if (!identity.isIdentity || !identity.is2D || identity.m11 !== 1 || identity.m22 !== 1) throw new Error('identity matrix');
            const parsedMatrix = new DOMMatrix().setMatrixValue('matrix(2, 0, 0, 3, 10, 20)');
            if (parsedMatrix.a !== 2 || parsedMatrix.d !== 3 || parsedMatrix.e !== 10 || parsedMatrix.f !== 20) throw new Error('CSS matrix parsing');
            parsedMatrix.setMatrixValue('matrix3d(1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1)');
            if (!parsedMatrix.isIdentity) throw new Error('2D matrix3d parsing');
            let badMatrix = false, projective = false;
            try { new DOMMatrix().setMatrixValue('matrix(1,2,3)'); } catch (error) { badMatrix = error.name === 'SyntaxError'; }
            try { new DOMMatrix().setMatrixValue('matrix3d(1,0,0,1, 0,1,0,0, 0,0,1,0, 0,0,0,1)'); } catch (error) { projective = error.name === 'NotSupportedError'; }
            if (!badMatrix || !projective) throw new Error('matrix string error types');
            const matrix = new DOMMatrix().translate(10, 20).scale(2, 3);
            const point = matrix.transformPoint({ x: 1, y: 1 });
            if (!(point instanceof DOMPoint) || point.x !== 12 || point.y !== 23) throw new Error('matrix composition: ' + JSON.stringify(point));
            const sourcePoint = new DOMPoint(1, 2), readPoint = DOMPointReadOnly.fromPoint(sourcePoint);
            const movedPoint = new DOMPoint(1, 1).matrixTransform(matrix);
            if (movedPoint.x !== 12 || movedPoint.y !== 23 || readPoint.toJSON().z !== 0 || readPoint.w !== 1) throw new Error('DOMPoint interoperability');
            const restored = matrix.inverse().transformPoint(point);
            if (Math.abs(restored.x - 1) > 1e-9 || Math.abs(restored.y - 1) > 1e-9) throw new Error('inverse matrix');
            const quarter = new DOMMatrix().rotate(90).transformPoint({ x: 1, y: 0 });
            if (Math.abs(quarter.x) > 1e-9 || Math.abs(quarter.y - 1) > 1e-9) throw new Error('rotation matrix');
            const translated = identity.translate(5, 6);
            if (!identity.isIdentity || translated.e !== 5 || translated.f !== 6) throw new Error('immutable translate');
            if (new DOMMatrix([1, 2, 3, 4, 5, 6]).multiply(new DOMMatrix([2, 0, 0, 2, 1, 1])).a !== 2) throw new Error('matrix multiply');
            const ctx = document.getElementById('target').getContext('2d');
            ctx.setTransform(matrix);
            const current = ctx.getTransform();
            if (current.a !== 2 || current.b !== 0 || current.c !== 0 || current.d !== 3 || current.e !== 10 || current.f !== 20) throw new Error('getTransform mismatch');
            ctx.fillStyle = '#ff0000'; ctx.fillRect(0, 0, 4, 4);
            const pattern = ctx.createPattern(document.createElement('canvas'), 'repeat');
            if (pattern) pattern.setTransform(matrix);
            ctx.currentTransform = new DOMMatrix();
            if (!ctx.getTransform().isIdentity) throw new Error('currentTransform setter');
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(12, 22), Some([255, 0, 0, 255]));
    assert_eq!(frame.pixel(9, 22), Some([0, 0, 0, 255]));
}

#[test]
fn canvas_2d_round_rect_applies_scalar_and_corner_radius_rules() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 80px; height: 60px; }
    </style></head><body><canvas width="80" height="60"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 80,
            height: 60,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            let negative = false;
            try { ctx.roundRect(0, 0, 10, 10, -1); } catch (error) { negative = error instanceof RangeError; }
            if (!negative) throw new Error('negative roundRect radius was accepted');
            let empty = false;
            try { ctx.roundRect(0, 0, 10, 10, []); } catch (error) { empty = error instanceof RangeError; }
            if (!empty) throw new Error('empty roundRect radii were accepted');
            ctx.fillStyle = '#06b6d4'; ctx.beginPath(); ctx.roundRect(10, 10, 40, 30, 10); ctx.fill();
            ctx.fillStyle = '#f97316'; ctx.beginPath(); ctx.roundRect(50, 10, 20, 30, [0, 12]); ctx.fill();
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    assert_eq!(frame.pixel(30, 25), Some([6, 182, 212, 255]));
    assert_eq!(frame.pixel(14, 14), Some([6, 182, 212, 255]));
    assert_eq!(frame.pixel(11, 11), Some([0, 0, 0, 255]));
    assert_eq!(frame.pixel(50, 10), Some([249, 115, 22, 255]));
    assert_eq!(frame.pixel(69, 11), Some([0, 0, 0, 255]));
    assert_eq!(frame.pixel(51, 39), Some([0, 0, 0, 255]));
    assert_eq!(frame.pixel(69, 39), Some([249, 115, 22, 255]));
}

#[test]
fn canvas_reset_and_point_hit_testing_share_the_active_path_and_transform() {
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #000; }
      canvas { display: block; width: 80px; height: 60px; }
    </style></head><body><canvas width="80" height="60"></canvas></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 80,
            height: 60,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            const ctx = document.querySelector('canvas').getContext('2d');
            if (ctx.isContextLost()) throw new Error('new context reported lost');
            ctx.beginPath(); ctx.roundRect(10, 10, 40, 40, 10);
            if (!ctx.isPointInPath(30, 30) || ctx.isPointInPath(11, 11)) throw new Error('roundRect fill hit test');
            ctx.translate(20, 0);
            if (!ctx.isPointInPath(65, 30)) throw new Error('transformed path hit test');
            ctx.resetTransform();
            ctx.beginPath(); ctx.moveTo(20, 30); ctx.lineTo(60, 30); ctx.lineWidth = 4;
            if (!ctx.isPointInStroke(40, 30) || ctx.isPointInStroke(40, 38)) throw new Error('stroke hit test');
            ctx.beginPath(); ctx.rect(0, 0, 20, 20); ctx.rect(10, 10, 20, 20);
            if (!ctx.isPointInPath(15, 15, 'nonzero') || ctx.isPointInPath(15, 15, 'evenodd') || !ctx.isPointInPath(25, 15, 'evenodd')) throw new Error('fill rule hit test');
            ctx.resetTransform(); ctx.fillStyle = '#ff0000'; ctx.fillRect(0, 0, 80, 60);
            ",
        )
        .unwrap();
    let painted = document.render_at_time(0.0).unwrap();
    assert_eq!(painted.pixel(40, 30), Some([255, 0, 0, 255]));
    document.execute("ctx.reset()").unwrap();
    document
        .execute(
            "if (!ctx.getTransform().isIdentity || ctx.fillStyle !== '#000000' || ctx.lineWidth !== 1) throw new Error('reset state');",
        )
        .unwrap();
    let reset = document.render_at_time(1.0).unwrap();
    assert_eq!(reset.pixel(40, 30), Some([0, 0, 0, 255]));
}

#[test]
fn canvas_shadow_state_draws_offset_and_blurred_pixels() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 64px; height: 64px; }
    </style></head><body><canvas id="stage" width="64" height="64"></canvas><script>
        const ctx = document.querySelector('#stage').getContext('2d');
        const pixel = (x, y) => Array.from(ctx.getImageData(x, y, 1, 1).data);
        const expect = (actual, expected, label) => {
            if (actual.join(',') !== expected.join(',')) throw new Error(label + ': ' + actual.join(','));
        };
        ctx.clearRect(0, 0, 64, 64);
        ctx.shadowColor = '#ff0000'; ctx.shadowBlur = 0;
        ctx.shadowOffsetX = 5; ctx.shadowOffsetY = 5;
        ctx.fillStyle = '#0000ff'; ctx.fillRect(8, 8, 16, 16);
        expect(pixel(18, 18), [0,0,255,255], 'source covered by shadow');
        expect(pixel(25, 25), [255,0,0,255], 'offset shadow');
        expect(pixel(0, 0), [0,0,0,0], 'untouched transparent pixel');

        ctx.save();
        ctx.shadowColor = '#00ff00'; ctx.shadowBlur = 12;
        ctx.shadowOffsetX = -7; ctx.shadowOffsetY = 9;
        ctx.restore();
        if (ctx.shadowBlur !== 0 || ctx.shadowOffsetX !== 5 || ctx.shadowOffsetY !== 5) {
            throw new Error('shadow state was not restored: ' + ctx.shadowBlur + ',' + ctx.shadowOffsetX + ',' + ctx.shadowOffsetY);
        }
        if (ctx.shadowColor !== 'rgba(255, 0, 0, 1)') throw new Error('restored shadow color: ' + ctx.shadowColor);
        ctx.shadowBlur = 4; ctx.shadowBlur = -1; ctx.shadowBlur = NaN;
        if (ctx.shadowBlur !== 4) throw new Error('invalid blur changed shadow state');

        ctx.clearRect(0, 0, 64, 64);
        ctx.shadowColor = 'rgba(255, 0, 0, 1)'; ctx.shadowBlur = 8;
        ctx.shadowOffsetX = 0; ctx.shadowOffsetY = 0;
        ctx.fillStyle = '#0000ff'; ctx.fillRect(24, 24, 16, 16);
        const halo = pixel(20, 32);
        if (!(halo[0] > 20 && halo[3] > 20 && halo[3] < 220)) throw new Error('blur halo: ' + halo.join(','));
        expect(pixel(32, 32), [0,0,255,255], 'blurred source center');

        ctx.clearRect(0, 0, 64, 64); ctx.shadowBlur = 0;
        ctx.shadowOffsetX = 2.5; ctx.shadowOffsetY = 0;
        ctx.fillRect(8, 8, 16, 16);
        const fractional = pixel(26, 12);
        if (!(fractional[0] > 200 && fractional[3] > 90 && fractional[3] < 170)) {
            throw new Error('subpixel shadow offset: ' + fractional.join(','));
        }
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 64,
            height: 64,
        },
    )
    .unwrap();
    document.render_at_time(0.0).unwrap();
}

#[test]
fn canvas_shadow_composes_paths_strokes_text_and_images() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 96px; height: 64px; }
    </style></head><body><canvas id="stage" width="96" height="64"></canvas><script>
        const canvas = document.querySelector('#stage');
        const ctx = canvas.getContext('2d');
        const pixel = (x, y) => Array.from(ctx.getImageData(x, y, 1, 1).data);
        const expectRed = (x, y, label) => {
            const value = pixel(x, y);
            if (!(value[0] > 180 && value[1] < 40 && value[2] < 40 && value[3] > 180)) {
                throw new Error(label + ': ' + value.join(','));
            }
        };
        ctx.shadowColor = '#ff0000'; ctx.shadowBlur = 0;
        ctx.shadowOffsetX = 4; ctx.shadowOffsetY = 4;
        ctx.fillStyle = '#0000ff';
        ctx.beginPath(); ctx.rect(4, 4, 10, 10); ctx.fill();
        expectRed(16, 16, 'filled path shadow');

        ctx.clearRect(0, 0, 96, 64);
        ctx.strokeStyle = '#0000ff'; ctx.lineWidth = 2; ctx.strokeRect(10, 10, 10, 10);
        expectRed(24, 15, 'stroked path shadow');

        ctx.clearRect(0, 0, 96, 64);
        ctx.fillStyle = '#0000ff'; ctx.font = '32px sans-serif';
        ctx.fillText('Weave', 4, 38);
        const text = ctx.getImageData(0, 0, 96, 64).data;
        let redTextShadow = 0;
        for (let index = 0; index < text.length; index += 4) {
            if (text[index] > 120 && text[index + 1] < 80 && text[index + 2] < 80 && text[index + 3] > 80) redTextShadow++;
        }
        if (redTextShadow === 0) throw new Error('text shadow produced no red pixels');

        ctx.clearRect(0, 0, 96, 64);
        const source = new OffscreenCanvas(8, 8), sourceCtx = source.getContext('2d');
        sourceCtx.fillStyle = '#00ff00'; sourceCtx.fillRect(0, 0, 8, 8);
        ctx.drawImage(source, 4, 4);
        expectRed(15, 8, 'image shadow');
        const imageSource = pixel(7, 7);
        if (!(imageSource[1] > 200 && imageSource[0] < 30)) throw new Error('image source: ' + imageSource.join(','));
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 96,
            height: 64,
        },
    )
    .unwrap();
    document.render_at_time(0.0).unwrap();
}

#[test]
fn canvas_filter_applies_ordered_color_alpha_and_blur_operations() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 64px; height: 64px; }
    </style></head><body><canvas id="stage" width="64" height="64"></canvas><script>
        const ctx = document.querySelector('#stage').getContext('2d');
        const pixel = (x, y) => Array.from(ctx.getImageData(x, y, 1, 1).data);
        const close = (value, expected, tolerance, label) => {
            if (Math.abs(value - expected) > tolerance) throw new Error(label + ': ' + value);
        };
        ctx.fillStyle = '#ff0000';
        ctx.filter = 'grayscale(1)';
        ctx.fillRect(0, 0, 8, 8);
        let value = pixel(4, 4);
        close(value[0], 54, 2, 'grayscale red'); close(value[1], value[0], 1, 'grayscale g'); close(value[2], value[0], 1, 'grayscale b');

        ctx.clearRect(0, 0, 64, 64); ctx.filter = 'sepia(1)'; ctx.fillStyle = '#38bdf8';
        ctx.fillRect(0, 0, 8, 8); value = pixel(4, 4);
        close(value[0], 212, 3, 'sepia red'); close(value[1], 189, 3, 'sepia green'); close(value[2], 148, 3, 'sepia blue');
        ctx.fillStyle = '#ff0000';

        ctx.clearRect(0, 0, 64, 64); ctx.filter = 'brightness(0.5)';
        ctx.fillRect(0, 0, 8, 8); value = pixel(4, 4); close(value[0], 128, 2, 'brightness');

        ctx.clearRect(0, 0, 64, 64); ctx.filter = 'opacity(0.5)';
        ctx.fillRect(0, 0, 8, 8); value = pixel(4, 4);
        if (value[0] < 250 || Math.abs(value[3] - 128) > 2) throw new Error('opacity filter: ' + value.join(','));

        ctx.clearRect(0, 0, 64, 64); ctx.filter = 'brightness(0) invert(1)';
        ctx.fillRect(0, 0, 8, 8); value = pixel(4, 4);
        if (value[0] < 250 || value[1] < 250 || value[2] < 250) throw new Error('ordered filter chain: ' + value.join(','));
        ctx.filter = 'url(not-supported)';
        if (ctx.filter !== 'brightness(0) invert(1)') throw new Error('invalid filter replaced state');

        ctx.clearRect(0, 0, 64, 64); ctx.filter = 'blur(3px)';
        ctx.fillRect(20, 20, 12, 12);
        const halo = pixel(17, 26), center = pixel(26, 26);
        if (!(halo[0] > 10 && halo[3] > 10 && halo[3] < 250)) throw new Error('filter blur halo: ' + halo.join(','));
        if (!(center[0] > 250 && center[3] > 220)) throw new Error('filter blur center: ' + center.join(','));

        ctx.save(); ctx.filter = 'sepia(1)'; ctx.restore();
        if (ctx.filter !== 'blur(3px)') throw new Error('filter save/restore');
        ctx.clearRect(0, 0, 64, 64);
        ctx.filter = 'drop-shadow(rgba(0, 255, 0, 1) 4px 3px 2px)';
        ctx.fillRect(8, 8, 10, 10);
        const source = pixel(10, 10), drop = pixel(20, 18);
        if (!(source[0] > 250 && source[1] < 10)) throw new Error('drop-shadow changed source: ' + source.join(','));
        if (!(drop[1] > 100 && drop[0] < 80 && drop[3] > 80)) throw new Error('drop-shadow halo: ' + drop.join(','));
        ctx.filter = 'drop-shadow(4px)';
        if (ctx.filter !== 'drop-shadow(rgba(0, 255, 0, 1) 4px 3px 2px)') throw new Error('invalid drop-shadow replaced state');
        ctx.filter = 'none'; ctx.clearRect(0, 0, 64, 64);
        ctx.fillRect(0, 0, 8, 8); value = pixel(4, 4);
        if (value.join(',') !== '255,0,0,255') throw new Error('cleared filter: ' + value.join(','));
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 64,
            height: 64,
        },
    )
    .unwrap();
    document.render_at_time(0.0).unwrap();
}

#[test]
fn canvas_conic_gradient_rotates_colors_around_its_center() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 64px; height: 64px; }
    </style></head><body><canvas id="stage" width="64" height="64"></canvas><script>
        const ctx = document.querySelector('#stage').getContext('2d');
        const pixel = (x, y) => Array.from(ctx.getImageData(x, y, 1, 1).data);
        const wheel = ctx.createConicGradient(0, 32, 32);
        if (!(wheel instanceof CanvasGradient)) throw new Error('conic gradient type');
        wheel.addColorStop(0, '#f97316'); wheel.addColorStop(0.25, '#22c55e');
        wheel.addColorStop(0.5, '#3b82f6'); wheel.addColorStop(0.75, '#eab308');
        wheel.addColorStop(1, '#f97316');
        ctx.fillStyle = wheel;
        ctx.beginPath(); ctx.arc(32, 32, 26, 0, Math.PI * 2); ctx.fill();
        const right = pixel(52, 32), bottom = pixel(32, 52), left = pixel(12, 32), top = pixel(32, 12);
        if (!(right[0] > 200 && right[1] > 60 && right[1] < 160 && right[2] < 80)) throw new Error('conic right: ' + right.join(','));
        if (!(bottom[1] > 140 && bottom[0] < 100 && bottom[2] < 140)) throw new Error('conic bottom: ' + bottom.join(','));
        if (!(left[2] > 180 && left[0] < 100 && left[1] < 180)) throw new Error('conic left: ' + left.join(','));
        if (!(top[0] > 180 && top[1] > 130 && top[2] < 100)) throw new Error('conic top: ' + top.join(','));
        let rejected = false;
        try { ctx.createConicGradient(NaN, 0, 0); } catch (error) { rejected = error.name === 'TypeError'; }
        if (!rejected) throw new Error('non-finite conic parameters accepted');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 64,
            height: 64,
        },
    )
    .unwrap();
    document.render_at_time(0.0).unwrap();
}

#[test]
fn create_image_bitmap_accepts_image_data_and_decoded_images() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 16px; height: 16px; }
    </style></head><body><canvas id="stage" width="16" height="16"></canvas><script>
        const ctx = document.querySelector('#stage').getContext('2d');
        const data = new ImageData(new Uint8ClampedArray([10,20,30,255, 200,100,50,128]), 2, 1);
        const image = new Image();
        image.src = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAACXBIWXMAAAABAAAAAQBPJcTWAAAAEklEQVR4nGP8VizCwMDAwgAGABL2AYPVmKfyAAAAAElFTkSuQmCC';
        globalThis.__imageBitmaps = null;
        Promise.all([
            createImageBitmap(data),
            createImageBitmap(data, { resizeWidth: 4, resizeHeight: 2, resizeQuality: 'pixelated' }),
            createImageBitmap(image),
        ]).then(([source, resized, decoded]) => { __imageBitmaps = { source, resized, decoded }; });
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    document.render_at_time(0.0).unwrap();
    document
        .execute(
            r"
            if (!__imageBitmaps) throw new Error('createImageBitmap promises did not resolve');
            const { source, resized, decoded } = __imageBitmaps;
            if (source.width !== 2 || source.height !== 1 || resized.width !== 4 || resized.height !== 2 || decoded.width !== 2 || decoded.height !== 2) throw new Error('ImageData/decoded image dimensions');
            ctx.drawImage(source, 0, 0); ctx.drawImage(decoded, 4, 0);
            const sourcePixel = Array.from(ctx.getImageData(0, 0, 1, 1).data);
            if (sourcePixel.join(',') !== '10,20,30,255') throw new Error('ImageData bitmap pixels: ' + sourcePixel.join(','));
            const decodedPixel = Array.from(ctx.getImageData(4, 0, 1, 1).data);
            if (!(decodedPixel[0] > 200 && decodedPixel[3] === 255)) throw new Error('decoded image bitmap pixels: ' + decodedPixel.join(','));
            const gl = document.createElement('canvas').getContext('webgl');
            const texture = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, texture); source.close();
            gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, source);
            if (gl.getError() !== gl.INVALID_OPERATION) throw new Error('closed ImageBitmap WebGL upload was accepted');
            ",
        )
        .unwrap();
}

#[test]
fn canvas_off_center_radial_gradient_solves_two_circle_geometry() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 64px; height: 64px; }
    </style></head><body><canvas id="stage" width="64" height="64"></canvas><script>
        const ctx = document.querySelector('#stage').getContext('2d');
        const gradient = ctx.createRadialGradient(18, 22, 4, 30, 26, 28);
        gradient.addColorStop(0, '#ffffff');
        gradient.addColorStop(0.5, '#f97316');
        gradient.addColorStop(1, '#1d4ed8');
        ctx.fillStyle = gradient;
        ctx.fillRect(0, 0, 64, 64);
        const inner = Array.from(ctx.getImageData(18, 22, 1, 1).data);
        const middle = Array.from(ctx.getImageData(30, 26, 1, 1).data);
        const outer = Array.from(ctx.getImageData(55, 26, 1, 1).data);
        if (inner.join(',') === middle.join(',')) throw new Error('off-center radial gradient did not vary');
        if (!(inner[0] > 235 && inner[1] > 235 && inner[2] > 235)) throw new Error('inner stop: ' + inner.join(','));
        if (!(middle[0] > 220 && middle[1] > 130 && middle[1] < 220 && middle[2] > 80 && middle[2] < 180)) throw new Error('middle stop: ' + middle.join(','));
        if (!(outer[2] > 180 && outer[0] < 80 && outer[1] < 130)) throw new Error('outer stop: ' + outer.join(','));
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 64,
            height: 64,
        },
    )
    .unwrap();
    document.render_at_time(0.0).unwrap();
}

#[test]
fn canvas_arabic_text_uses_connected_glyph_shaping() {
    let html = r#"<!doctype html><html><head><style>
        html, body { margin: 0; width: 100%; height: 100%; background: #000; }
        canvas { display: block; width: 96px; height: 64px; }
    </style></head><body><canvas id="stage" width="96" height="64"></canvas><script>
        const ctx = document.querySelector('#stage').getContext('2d');
        ctx.font = '30px Arial';
        const connected = ctx.measureText('سلام').width;
        const isolated = Array.from('سلام').reduce((total, glyph) => total + ctx.measureText(glyph).width, 0);
        if (connected > isolated) throw new Error('Arabic shaping increased advance: ' + connected + ' > ' + isolated);
        ctx.fillStyle = '#ffffff'; ctx.textBaseline = 'top'; ctx.fillText('سلام', 8, 8);
        const pixels = ctx.getImageData(0, 0, 96, 64).data;
        let painted = 0;
        let top = 64;
        for (let index = 0; index < pixels.length; index += 4) {
            if (pixels[index] > 40) { painted++; top = Math.min(top, Math.floor(index / 4 / 96)); }
        }
        if (painted < 40) throw new Error('shaped Arabic text produced too few pixels: ' + painted);
        if (top < 7 || top > 12) throw new Error('top baseline did not follow the em-box position: ' + top);
        ctx.clearRect(0, 0, 96, 64);
        let cursor = 8;
        for (const glyph of 'سلام') {
            ctx.fillText(glyph, cursor, 8);
            cursor += ctx.measureText(glyph).width;
        }
        const isolatedPixels = ctx.getImageData(0, 0, 96, 64).data;
        let different = 0;
        for (let index = 0; index < pixels.length; index += 4) {
            if (Math.abs(pixels[index] - isolatedPixels[index]) > 32) different++;
        }
        if (different < 20) throw new Error('connected Arabic glyphs matched isolated drawings: ' + different);
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 96,
            height: 64,
        },
    )
    .unwrap();
    document.render_at_time(0.0).unwrap();
}

#[test]
fn runtime_audio_elements_materialize_offline_mix_properties() {
    let html = r#"<!doctype html><html><body><audio id="declarative" src="static.wav" data-volume="0.75"></audio><script>
        const declarative = document.getElementById('declarative');
        if (!(declarative instanceof HTMLAudioElement) || Math.abs(declarative.volume - 0.75) > 1e-6) {
            throw new Error('static audio did not expose HTMLAudioElement volume');
        }
        const created = document.createElement('audio');
        created.src = 'voice.wav';
        created.volume = 0.25;
        created.loop = true;
        created.currentTime = 0.15;
        created.src = 'replacement.wav';
        if (created.currentTime !== 0) throw new Error('src replacement did not reset currentTime');
        created.src = 'voice.wav';
        created.currentTime = 0.15;
        created.setAttribute('data-start', '0.2');
        created.setAttribute('data-duration', '0.5');
        document.body.appendChild(created);
        const helper = new Audio('bed.wav');
        helper.muted = true;
        helper.muted = false;
        document.body.appendChild(helper);
        const removed = new Audio('removed.wav');
        document.body.appendChild(removed);
        document.body.removeChild(removed);
        created.play();
        if (created.paused) throw new Error('play did not update paused state');
        created.pause();
        if (!created.paused) throw new Error('pause did not update paused state');
        if (!(helper instanceof HTMLAudioElement) || helper.src !== 'bed.wav') throw new Error('Audio constructor did not create an element');
    </script></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    document.render_at_time(0.0).unwrap();
    document
        .execute(
            r#"
            (() => {
            const audio = document.querySelectorAll('audio');
            if (audio.length !== 3) throw new Error('unexpected connected audio count: ' + audio.length);
            const created = audio[1];
            const outer = created.outerHTML;
            for (const expected of ['src="voice.wav"', 'data-volume="0.25"', 'data-offset="0.15"', 'data-start="0.2"', 'data-duration="0.5"', 'loop=""']) {
                if (!outer.includes(expected)) throw new Error('runtime audio omitted ' + expected + ': ' + outer);
            }
            if (audio[2].muted || audio[2].hasAttribute('muted')) throw new Error('setting muted=false retained the attribute');
            if (audio.some(item => item.src === 'removed.wav')) throw new Error('removed audio remained connected');
            })();
            "#,
        )
        .unwrap();
}

#[test]
#[allow(clippy::too_many_lines)]
fn webaudio_wrappers_build_graph_and_evaluate_parameters_at_context_time() {
    let html = r"<!doctype html><html><body><script>
        const context = new AudioContext();
        if (context.sampleRate !== 48000 || context.currentTime !== 0) throw new Error('context clock drifted');
        const panner = context.createStereoPanner();
        if (!(panner instanceof StereoPannerNode) || panner.pan.value !== 0) throw new Error('StereoPannerNode creation drifted');
        panner.pan.value = -0.25;
        if (Math.abs(panner.pan.value + 0.25) > 1e-7) throw new Error('StereoPanner pan AudioParam drifted');
        const splitter = context.createChannelSplitter(), merger = context.createChannelMerger();
        if (!(splitter instanceof ChannelSplitterNode) || splitter.numberOfInputs !== 1 || splitter.numberOfOutputs !== 6) throw new Error('ChannelSplitterNode defaults drifted');
        if (!(merger instanceof ChannelMergerNode) || merger.numberOfInputs !== 6 || merger.numberOfOutputs !== 1) throw new Error('ChannelMergerNode defaults drifted');
        const portGain = context.createGain();
        splitter.connect(portGain, 2, 0);
        portGain.connect(merger, 0, 5);
        let invalidPortRejected = false;
        try { splitter.connect(portGain, 6, 0); } catch (error) { invalidPortRejected = true; }
        if (!invalidPortRejected) throw new Error('out-of-range Web Audio output port was accepted');
        splitter.disconnect(portGain, 2, 0);
        splitter.connect(portGain, 2, 0);
        let invalidDisconnectRejected = false;
        try { splitter.disconnect(portGain, 7, 0); } catch (error) { invalidDisconnectRejected = true; }
        if (!invalidDisconnectRejected) throw new Error('out-of-range Web Audio disconnect port was accepted');
        if (portGain.channelCount !== 2 || portGain.channelCountMode !== 'max' || portGain.channelInterpretation !== 'speakers') throw new Error('AudioNode layout defaults drifted');
        portGain.channelCount = 1; portGain.channelCountMode = 'explicit'; portGain.channelInterpretation = 'discrete';
        if (portGain.channelCount !== 1 || portGain.channelCountMode !== 'explicit' || portGain.channelInterpretation !== 'discrete') throw new Error('AudioNode layout setters drifted');
        let constrainedCountRejected = false;
        try { splitter.channelCount = 3; } catch (error) { constrainedCountRejected = error.name === 'InvalidStateError'; }
        if (!constrainedCountRejected) throw new Error('splitter channelCount constraint was not enforced');
        let constrainedModeRejected = false;
        try { panner.channelCountMode = 'max'; } catch (error) { constrainedModeRejected = error.name === 'InvalidStateError'; }
        if (!constrainedModeRejected) throw new Error('panner channelCountMode constraint was not enforced');
        const compressor = context.createDynamicsCompressor();
        if (!(compressor instanceof DynamicsCompressorNode) || compressor.threshold.value !== -24 || compressor.knee.value !== 30 || compressor.ratio.value !== 12 || Math.abs(compressor.attack.value - 0.003) > 1e-7 || Math.abs(compressor.release.value - 0.25) > 1e-7 || compressor.reduction !== 0) throw new Error('DynamicsCompressor defaults drifted');
        if (compressor.channelCount !== 2 || compressor.channelCountMode !== 'clamped-max') throw new Error('DynamicsCompressor layout defaults drifted');
        const convolver = context.createConvolver();
        if (!(convolver instanceof ConvolverNode) || convolver.buffer !== null || !convolver.normalize || convolver.channelCount !== 2 || convolver.channelCountMode !== 'clamped-max') throw new Error('Convolver defaults drifted');
        const impulse = context.createBuffer(1, 128, 48000); impulse.getChannelData(0)[0] = 1;
        convolver.buffer = impulse;
        if (convolver.buffer !== impulse) throw new Error('Convolver buffer getter drifted');
        convolver.normalize = false; convolver.buffer = impulse;
        if (convolver.normalize !== false || convolver.buffer !== impulse) throw new Error('Convolver normalization state drifted');
        convolver.buffer = null;
        if (convolver.buffer !== null) throw new Error('Convolver buffer clear drifted');
        const trueStereoImpulse = context.createBuffer(4, 128, 48000);
        convolver.buffer = trueStereoImpulse;
        if (convolver.buffer !== trueStereoImpulse || trueStereoImpulse.numberOfChannels !== 4) throw new Error('four-channel Convolver IR drifted');
        convolver.buffer = null;
        const shaper = context.createWaveShaper();
        if (!(shaper instanceof WaveShaperNode) || shaper.curve !== null || shaper.oversample !== 'none') throw new Error('WaveShaper defaults drifted');
        const shapingCurve = new Float32Array([-1, 0, 1]); shaper.curve = shapingCurve; shapingCurve[0] = 9;
        if (shaper.curve[0] !== -1) throw new Error('WaveShaper did not snapshot curve');
        shaper.oversample = '2x'; if (shaper.oversample !== '2x') throw new Error('WaveShaper oversample getter drifted');
        shaper.oversample = '4x'; shaper.curve = null;
        if (shaper.curve !== null) throw new Error('WaveShaper curve clear drifted');
        let curveLockRejected = false;
        try { shaper.curve = new Float32Array([-1, 1]); } catch (error) { curveLockRejected = error.name === 'InvalidStateError'; }
        if (!curveLockRejected) throw new Error('WaveShaper curve lock was not enforced');
        const oscillator = context.createOscillator();
        const gain = context.createGain();
        oscillator.type = 'triangle';
        oscillator.frequency.setValueAtTime(220, 0);
        oscillator.frequency.linearRampToValueAtTime(440, 0.5);
        gain.gain.setValueAtTime(1, 0);
        gain.gain.setTargetAtTime(0.25, 0.25, 0.1);
        const paramControl = context.createConstantSource();
        if (paramControl.connect(gain.gain) !== undefined) throw new Error('AudioParam connection returned a value');
        paramControl.disconnect(gain.gain);
        oscillator.connect(gain).connect(context.destination);
        oscillator.start(0);
        oscillator.stop(1);
        let cycleRejected = false;
        try { gain.connect(oscillator); } catch (error) { cycleRejected = true; }
        if (!cycleRejected) throw new Error('cycle was accepted');
        const feedbackDelay = context.createDelay(0.1);
        const feedbackGain = context.createGain();
        feedbackDelay.delayTime.value = 0.01;
        feedbackGain.gain.value = 0.5;
        feedbackDelay.connect(feedbackGain).connect(feedbackDelay);
        feedbackDelay.connect(feedbackDelay).connect(context.destination);
        globalThis.__audioGraphReady = true;
        globalThis.__oscillator = oscillator;
        globalThis.__gain = gain;
        globalThis.__rw_set_time = seconds => { globalThis.__audioContextTime = context.currentTime; };
    </script></body></html>";
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 16,
            height: 16,
        },
    )
    .unwrap();
    document.sample_at_time(0.5).unwrap();
    document
        .execute(
            r"
            if (!globalThis.__audioGraphReady || globalThis.__audioContextTime !== 0.5) throw new Error('Web Audio clock did not follow explicit sampling');
            if (globalThis.__oscillator.type !== 'triangle' || Math.abs(globalThis.__oscillator.frequency.value - 440) > 1e-6) throw new Error('oscillator parameter schedule drifted');
            if (globalThis.__gain.gain.value < 0.31 || globalThis.__gain.gain.value > 0.32) throw new Error('gain target schedule drifted: ' + globalThis.__gain.gain.value);
            ",
        )
        .unwrap();
}
