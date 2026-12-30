#![allow(missing_docs)]

use std::env;

use renderweave_web::{ScriptedWebDocument, WebRenderOptions};

/// Conformance gate for the unmodified, hash-verified Three.js 0.160.0 ES module build.
/// The distribution is intentionally not vendored; set `RW_THREE_PATH` to run this test.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_draws_a_buffer_geometry_mesh() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    assert!(
        module.ends_with("/build/three.module.js"),
        "unexpected Three.js build path: {path}"
    );
    let html = format!(
        r#"<!doctype html><html><body style="margin:0;background:#000"><canvas id="stage" width="64" height="64"></canvas>
        <script type="module">
import * as THREE from "{module}";
if (THREE.REVISION !== '160') throw new Error('unexpected Three.js revision ' + THREE.REVISION);
const canvas = document.querySelector('#stage');
const renderer = new THREE.WebGLRenderer({{ canvas, antialias: false }});
renderer.setClearColor(0xff0000, 1);
renderer.clear();
const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(60, 1, 0.1, 100);
camera.position.z = 2;
const geometry = new THREE.BufferGeometry();
geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
  -0.8, -0.8, 0, 0.8, -0.8, 0, 0, 0.8, 0
]), 3));
const material = new THREE.MeshBasicMaterial({{ color: 0x00ff00 }});
scene.add(new THREE.Mesh(geometry, material));
renderer.render(scene, camera);
globalThis.__rw_three_ready = true;
</script></body></html>"#
    );
    let mut document = ScriptedWebDocument::new(
        &html,
        WebRenderOptions {
            width: 64,
            height: 64,
        },
    )
    .unwrap();
    let diagnostics = document.diagnostics();
    assert!(diagnostics.is_empty(), "diagnostics: {diagnostics:?}");
    document
        .execute(
            r"
            if (globalThis.__rw_three_ready !== true) throw new Error('Three.js module did not finish');
            const expectedWarnings = [
                'THREE.WebGLRenderer: WebGL 1 support was deprecated in r153 and will be removed in r163.',
                'THREE.WebGLRenderer: EXT_blend_minmax extension not supported.',
                'THREE.WebGLRenderer: OES_vertex_array_object extension not supported.',
            ];
            const unexpected = __rw_console_messages.filter(message => !expectedWarnings.includes(message));
            if (unexpected.length) throw new Error(unexpected.join(' | '));
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.0).unwrap();
    let pixel = frame.pixel(32, 32).unwrap();
    assert!(
        pixel[0] < 20 && pixel[1] > 180 && pixel[2] < 20 && pixel[3] > 240,
        "Three.js mesh did not replace the red clear at the triangle centroid: {pixel:?}"
    );
}
