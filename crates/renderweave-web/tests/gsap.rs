#![allow(missing_docs)]

use std::env;
use std::fs;

use renderweave_web::{ScriptedWebDocument, WebRenderOptions};

/// Runs against an externally downloaded, hash-verified GSAP 3.15.0 distribution.
/// The script is intentionally not vendored in this repository. CI fetches the pinned
/// npm tarball in a separate job and passes this variable before invoking the ignored test.
#[test]
#[ignore = "set RW_GSAP_PATH to the SHA-256-verified gsap.min.js 3.15.0"]
fn real_gsap_reads_computed_transform_and_moves_real_blitz_geometry() {
    let path = env::var("RW_GSAP_PATH").expect("RW_GSAP_PATH must point to gsap.min.js 3.15.0");
    let gsap = fs::read_to_string(path).expect("failed to read the pinned GSAP build");
    let html = r#"<!doctype html><html><head><style>
      html, body { margin: 0; width: 100%; height: 100%; background: #08121c; }
      .box {
        position: absolute; left: 20px; top: 25px; width: 40px; height: 30px;
        background: #f97316; transform: translateX(10px);
      }
    </style></head><body><div class="box"></div></body></html>"#;
    let mut document = ScriptedWebDocument::new(
        html,
        WebRenderOptions {
            width: 160,
            height: 80,
        },
    )
    .unwrap();

    document.execute(&gsap).unwrap();
    document
        .execute(
            r"
            if (__rw_console_messages.length) throw new Error(__rw_console_messages.join(' | '));
            const assertRect = expectedX => {
                const rect = document.querySelector('.box').getBoundingClientRect();
                if (Math.abs(rect.x - expectedX) > 0.02 || Math.abs(rect.y - 25) > 0.02 ||
                    Math.abs(rect.width - 40) > 0.02 || Math.abs(rect.height - 30) > 0.02) {
                    throw new Error('unexpected box rect: ' + JSON.stringify(rect));
                }
            };
            globalThis.assertRect = assertRect;
            globalThis.timeline = gsap.timeline({ paused: true });
            timeline.to('.box', { x: 90, duration: 1, ease: 'none' }, 0);
            timeline.seek(0);
            assertRect(30);
            ",
        )
        .unwrap();
    let start = document.render_at_time(0.0).unwrap();

    document
        .execute("timeline.seek(0.5); assertRect(70);")
        .unwrap();
    let middle = document.render_at_time(0.5).unwrap();
    document
        .execute("timeline.seek(1); assertRect(110);")
        .unwrap();
    let end = document.render_at_time(1.0).unwrap();

    assert_ne!(start, middle);
    assert_ne!(middle, end);
}

#[test]
#[ignore = "set RW_GSAP_PATH to the SHA-256-verified gsap.min.js 3.15.0"]
fn composition_time_driver_runs_root_and_scene_update_callbacks() {
    let path = env::var("RW_GSAP_PATH").expect("RW_GSAP_PATH must point to gsap.min.js 3.15.0");
    let gsap = fs::read_to_string(path).expect("failed to read the pinned GSAP build");
    let root = env::temp_dir().join(format!("renderweave-gsap-callbacks-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("gsap.min.js"), gsap).unwrap();
    fs::write(
        root.join("scene.html"),
        r#"<template><div data-composition-id="scene" data-duration="1">
          <span data-scene-value>0.00</span>
          <script>
            (() => {
              const output = document.querySelector('[data-scene-value]');
              const timeline = gsap.timeline({ paused: true });
              const value = { progress: 0 };
              timeline.to(value, { progress: 1, duration: 1, ease: 'none', onUpdate() {
                output.textContent = value.progress.toFixed(2);
              } });
              window.__timelines['scene'] = timeline;
            })();
          </script>
        </div></template>"#,
    )
    .unwrap();
    fs::write(
        root.join("index.html"),
        r#"<!doctype html><html><head><script src="gsap.min.js"></script></head><body>
          <div id="main-value">0.00</div>
          <div id="scene-host" data-composition-id="main" data-start="0" data-duration="1"
               data-composition-src="scene.html"></div>
          <div id="caption-host" data-composition-id="captions" data-start="0.25" data-duration="1">
            <span data-caption-value>0.00</span>
            <script>
              (() => {
                const output = document.querySelector('[data-caption-value]');
                const timeline = gsap.timeline({ paused: true });
                const value = { progress: 0 };
                timeline.to(value, { progress: 1, duration: 1, ease: 'none', onUpdate() {
                  output.textContent = value.progress.toFixed(2);
                } });
                window.__timelines = window.__timelines || {};
                window.__timelines.captions = timeline;
              })();
            </script>
          </div>
          <script>
            const main = gsap.timeline({ paused: true });
            const value = { progress: 0 };
            main.to(value, { progress: 1, duration: 1, ease: 'none', onUpdate() {
              document.getElementById('main-value').textContent = value.progress.toFixed(2);
            } });
            window.__timelines = window.__timelines || {};
            window.__timelines.main = main;
          </script>
        </body></html>"#,
    )
    .unwrap();
    let mut document = ScriptedWebDocument::from_file(
        root.join("index.html"),
        WebRenderOptions {
            width: 160,
            height: 80,
        },
    )
    .unwrap();
    let _ = document.sample_at_time(0.5).unwrap();
    document
        .execute(
            r"if (document.getElementById('main-value').textContent !== '0.50') throw new Error('root callback did not run: ' + document.getElementById('main-value').textContent);
               const scene = document.querySelector('[data-scene-value]');
                if (!scene || scene.textContent !== '0.50') throw new Error('scene callback did not run: ' + (scene && scene.textContent));
                const caption = document.querySelector('[data-caption-value]');
                if (!caption || caption.textContent !== '0.25') {
                  const host = document.getElementById('caption-host');
                  throw new Error('standalone timeline did not run at local time: ' + (caption && caption.textContent) + ' host=' + (host && host.outerHTML));
                }",
        )
        .unwrap();
    drop(document);
    let _ = fs::remove_dir_all(root);
}
