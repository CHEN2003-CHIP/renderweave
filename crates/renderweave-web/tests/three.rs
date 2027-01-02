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

/// Textured gate: real Three.js `DataTexture` upload, generated `USE_MAP` shader, interpolated
/// UVs and Rust sampler execution. Kept separate so failures point at one compatibility slice.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_samples_a_data_texture() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #000; }}
        canvas {{ display: block; width: 64px; height: 64px; }}
        </style></head><body><canvas id="stage" width="64" height="64"></canvas>
        <script type="module">
import * as THREE from "{module}";
const canvas = document.querySelector('#stage');
const renderer = new THREE.WebGLRenderer({{ canvas, antialias: false }});
renderer.setClearColor(0x000000, 1);
const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(60, 1, 0.1, 100);
camera.position.z = 2;
const geometry = new THREE.BufferGeometry();
geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
  -0.9, -0.9, 0, 0.9, -0.9, 0, 0, 0.9, 0
]), 3));
geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array([
  0, 0, 1, 0, 0, 1
]), 2));
const texture = new THREE.DataTexture(new Uint8Array([
  255, 0, 0, 255, 0, 0, 255, 255,
  0, 0, 255, 255, 255, 0, 0, 255
]), 2, 2, THREE.RGBAFormat);
texture.minFilter = THREE.NearestFilter;
texture.magFilter = THREE.NearestFilter;
texture.generateMipmaps = false;
texture.needsUpdate = true;
const material = new THREE.MeshBasicMaterial({{ map: texture }});
scene.add(new THREE.Mesh(geometry, material));
renderer.render(scene, camera);
const glError = renderer.getContext().getError();
if (glError !== renderer.getContext().NO_ERROR) throw new Error('textured draw produced WebGL error ' + glError);
globalThis.__rw_three_texture_ready = true;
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
    document
        .execute(
            r"
            if (globalThis.__rw_three_texture_ready !== true) throw new Error('Three.js texture module did not finish');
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
    let pixels = frame.pixels();
    let mut red = 0_u32;
    let mut blue = 0_u32;
    for pixel in pixels.as_chunks::<4>().0 {
        let red_channel = u16::from(pixel[0]);
        let blue_channel = u16::from(pixel[2]);
        if red_channel > blue_channel + 80 {
            red += 1;
        } else if blue_channel > red_channel + 80 {
            blue += 1;
        }
    }
    assert!(
        red > 50 && blue > 50,
        "texture did not produce both red and blue regions: red={red}, blue={blue}"
    );
}

/// Generated `MeshNormalMaterial` gate: the real Three.js shader contains depth-packing
/// helpers with `in highp` parameters and consumes the hardware `gl_FrontFacing` builtin.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_draws_mesh_normal_material_with_builtins() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #000; }}
        canvas {{ display: block; width: 64px; height: 64px; }}
        </style></head><body><canvas id="stage" width="64" height="64"></canvas>
        <script type="module">
import * as THREE from "{module}";
const renderer = new THREE.WebGLRenderer({{ canvas: document.querySelector('#stage'), antialias: false }});
renderer.setClearColor(0x000000, 1);
const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(60, 1, 0.1, 100);
camera.position.z = 2;
const geometry = new THREE.BufferGeometry();
geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
  -0.9, -0.9, 0, 0.9, -0.9, 0, 0, 0.9, 0
]), 3));
geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array([
  0, 0, 1, 0, 0, 1, 0, 0, 1
]), 3));
scene.add(new THREE.Mesh(geometry, new THREE.MeshNormalMaterial()));
renderer.render(scene, camera);
globalThis.__rw_three_normal_ready = true;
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
    document
        .execute(
            r"
            if (globalThis.__rw_three_normal_ready !== true) throw new Error('Three.js normal module did not finish');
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
        pixel[2] > 160 && pixel[0] > 60 && pixel[1] > 60,
        "Three.js MeshNormalMaterial did not render its encoded normal: {pixel:?}"
    );
}

/// Lit-material gate: Three.js `MeshLambertMaterial` sends light data as Naga arrays of
/// structs and enables uniforms through lowered WebGL bool/uint paths.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_draws_lambert_material_with_light_structs() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #000; }}
        canvas {{ display: block; width: 64px; height: 64px; }}
        </style></head><body><canvas id="stage" width="64" height="64"></canvas>
        <script type="module">
import * as THREE from "{module}";
const renderer = new THREE.WebGLRenderer({{ canvas: document.querySelector('#stage'), antialias: false }});
renderer.setClearColor(0x000000, 1);
const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(60, 1, 0.1, 100);
camera.position.z = 2;
const geometry = new THREE.BufferGeometry();
geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
  -0.9, -0.9, 0, 0.9, -0.9, 0, 0, 0.9, 0
]), 3));
geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array([
  0, 0, 1, 0, 0, 1, 0, 0, 1
]), 3));
scene.add(new THREE.AmbientLight(0xffffff, 0.4));
const light = new THREE.DirectionalLight(0xffffff, 2);
light.position.set(1, 1, 1);
scene.add(light);
scene.add(new THREE.Mesh(geometry, new THREE.MeshLambertMaterial({{ color: 0x44aa88 }})));
renderer.render(scene, camera);
globalThis.__rw_three_lambert_ready = true;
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
    document
        .execute(
            r"
            if (globalThis.__rw_three_lambert_ready !== true) throw new Error('Three.js Lambert module did not finish');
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
    let lit = frame
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 20 && pixel[1] > 80 && pixel[2] > 50)
        .count();
    assert!(
        lit > 500,
        "Three.js Lambert light did not reach the mesh: {lit} lit pixels"
    );
}

/// Specular gate: `MeshPhongMaterial` adds specular/shininess uniforms and a different
/// lighting expression over the same composite light records.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_draws_phong_material_with_specular_lighting() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #000; }}
        canvas {{ display: block; width: 64px; height: 64px; }}
        </style></head><body><canvas id="stage" width="64" height="64"></canvas>
        <script type="module">
import * as THREE from "{module}";
const renderer = new THREE.WebGLRenderer({{ canvas: document.querySelector('#stage'), antialias: false }});
renderer.setClearColor(0x000000, 1);
const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(60, 1, 0.1, 100);
camera.position.z = 2;
const geometry = new THREE.BufferGeometry();
geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
  -0.9, -0.9, 0, 0.9, -0.9, 0, 0, 0.9, 0
]), 3));
geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array([
  0, 0, 1, 0, 0, 1, 0, 0, 1
]), 3));
scene.add(new THREE.AmbientLight(0xffffff, 0.4));
const light = new THREE.DirectionalLight(0xffffff, 2);
light.position.set(1, 1, 1);
scene.add(light);
scene.add(new THREE.Mesh(geometry, new THREE.MeshPhongMaterial({{
  color: 0x44aa88, specular: 0xffffff, shininess: 80
}})));
renderer.render(scene, camera);
globalThis.__rw_three_phong_ready = true;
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
    document
        .execute(
            r"
            if (globalThis.__rw_three_phong_ready !== true) throw new Error('Three.js Phong module did not finish');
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
    let lit = frame
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 20 && pixel[1] > 80 && pixel[2] > 50)
        .count();
    assert!(
        lit > 500,
        "Three.js Phong light did not reach the mesh: {lit} lit pixels"
    );
}

/// Multi-light gate: two point lights require two stride-48 composite records and verify
/// that array indices and member offsets do not collapse to the first record.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_draws_multiple_point_light_structs() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #000; }}
        canvas {{ display: block; width: 64px; height: 64px; }}
        </style></head><body><canvas id="stage" width="64" height="64"></canvas>
        <script type="module">
import * as THREE from "{module}";
const renderer = new THREE.WebGLRenderer({{ canvas: document.querySelector('#stage'), antialias: false }});
renderer.setClearColor(0x000000, 1);
const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(60, 1, 0.1, 100);
camera.position.z = 2;
const geometry = new THREE.BufferGeometry();
geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
  -0.9, -0.9, 0, 0.9, -0.9, 0, 0, 0.9, 0
]), 3));
geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array([
  0, 0, 1, 0, 0, 1, 0, 0, 1
]), 3));
scene.add(new THREE.AmbientLight(0xffffff, 0.4));
const key = new THREE.PointLight(0xffffff, 8, 0, 2);
key.position.set(0.8, 0.7, 1.5);
scene.add(key);
const fill = new THREE.PointLight(0xff8040, 4, 0, 2);
fill.position.set(-1, 0.2, 1.2);
scene.add(fill);
scene.add(new THREE.Mesh(geometry, new THREE.MeshLambertMaterial({{ color: 0x44aa88 }})));
renderer.render(scene, camera);
globalThis.__rw_three_points_ready = true;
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
    document
        .execute(
            r"
            if (globalThis.__rw_three_points_ready !== true) throw new Error('Three.js point-light module did not finish');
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
    let lit = frame
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 20 && pixel[1] > 70 && pixel[2] > 15)
        .count();
    assert!(
        lit > 500,
        "two point lights did not reach the mesh: {lit} lit pixels"
    );
}

/// Spot-light gate: Naga emits a stride-64 `spotLights` record and Three.js uses
/// smoothstep for penumbra attenuation.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_draws_spot_light_struct_and_smoothstep() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #000; }}
        canvas {{ display: block; width: 64px; height: 64px; }}
        </style></head><body><canvas id="stage" width="64" height="64"></canvas>
        <script type="module">
import * as THREE from "{module}";
const renderer = new THREE.WebGLRenderer({{ canvas: document.querySelector('#stage'), antialias: false }});
renderer.setClearColor(0x000000, 1);
const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(60, 1, 0.1, 100);
camera.position.z = 2;
const geometry = new THREE.BufferGeometry();
geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
  -0.9, -0.9, 0, 0.9, -0.9, 0, 0, 0.9, 0
]), 3));
geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array([
  0, 0, 1, 0, 0, 1, 0, 0, 1
]), 3));
scene.add(new THREE.AmbientLight(0xffffff, 0.4));
const light = new THREE.SpotLight(0xffffff, 20, 0, Math.PI / 4, 0.3, 2);
light.position.set(0.8, 0.7, 1.5);
scene.add(light);
scene.add(new THREE.Mesh(geometry, new THREE.MeshLambertMaterial({{ color: 0x44aa88 }})));
renderer.render(scene, camera);
globalThis.__rw_three_spot_ready = true;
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
    document
        .execute(
            r"
            if (globalThis.__rw_three_spot_ready !== true) throw new Error('Three.js spot-light module did not finish');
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
    let lit = frame
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 20 && pixel[1] > 70 && pixel[2] > 15)
        .count();
    assert!(
        lit > 500,
        "spot light did not reach the mesh: {lit} lit pixels"
    );
}

/// PBR core gate: `StandardMaterial` introduces roughness/metalness uniforms and a much
/// larger BRDF helper graph while retaining the directional light struct input.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_draws_standard_material_brdf() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #000; }}
        canvas {{ display: block; width: 64px; height: 64px; }}
        </style></head><body><canvas id="stage" width="64" height="64"></canvas>
        <script type="module">
import * as THREE from "{module}";
const renderer = new THREE.WebGLRenderer({{ canvas: document.querySelector('#stage'), antialias: false }});
renderer.setClearColor(0x000000, 1);
const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(60, 1, 0.1, 100);
camera.position.z = 2;
const geometry = new THREE.BufferGeometry();
geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
  -0.9, -0.9, 0, 0.9, -0.9, 0, 0, 0.9, 0
]), 3));
geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array([
  0, 0, 1, 0, 0, 1, 0, 0, 1
]), 3));
scene.add(new THREE.AmbientLight(0xffffff, 0.4));
const light = new THREE.DirectionalLight(0xffffff, 2);
light.position.set(1, 1, 1);
scene.add(light);
scene.add(new THREE.Mesh(geometry, new THREE.MeshStandardMaterial({{
  color: 0x44aa88, roughness: 0.55, metalness: 0.2
}})));
renderer.render(scene, camera);
globalThis.__rw_three_standard_ready = true;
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
    document
        .execute(
            r"
            if (globalThis.__rw_three_standard_ready !== true) throw new Error('Three.js Standard module did not finish');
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
    let lit = frame
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 20 && pixel[1] > 70 && pixel[2] > 15)
        .count();
    assert!(
        lit > 500,
        "Standard BRDF did not reach the mesh: {lit} lit pixels"
    );
}

/// Clearcoat gate: `PhysicalMaterial` mutates private shader globals per fragment. Reused
/// CPU executors must restore those globals for every invocation.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_draws_physical_clearcoat_without_global_leak() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #000; }}
        canvas {{ display: block; width: 64px; height: 64px; }}
        </style></head><body><canvas id="stage" width="64" height="64"></canvas>
        <script type="module">
import * as THREE from "{module}";
const renderer = new THREE.WebGLRenderer({{ canvas: document.querySelector('#stage'), antialias: false }});
renderer.setClearColor(0x000000, 1);
const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(60, 1, 0.1, 100);
camera.position.z = 2;
const geometry = new THREE.BufferGeometry();
geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
  -0.9, -0.9, 0, 0.9, -0.9, 0, 0, 0.9, 0
]), 3));
geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array([
  0, 0, 1, 0, 0, 1, 0, 0, 1
]), 3));
scene.add(new THREE.AmbientLight(0xffffff, 0.4));
const light = new THREE.DirectionalLight(0xffffff, 2);
light.position.set(1, 1, 1);
scene.add(light);
scene.add(new THREE.Mesh(geometry, new THREE.MeshPhysicalMaterial({{
  color: 0x44aa88, roughness: 0.55, metalness: 0.2,
  clearcoat: 0.3, clearcoatRoughness: 0.2
}})));
renderer.render(scene, camera);
globalThis.__rw_three_physical_ready = true;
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
    document
        .execute(
            r"
            if (globalThis.__rw_three_physical_ready !== true) throw new Error('Three.js Physical module did not finish');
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
    let lit = frame
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 20 && pixel[1] > 70 && pixel[2] > 15)
        .count();
    assert!(
        lit > 500,
        "Physical clearcoat did not reach the mesh: {lit} lit pixels"
    );
}

/// Texture-material gate: Standard PBR with a `DataTexture` exercises UV varyings and
/// non-shadow sampler bindings together with lighting structs and BRDF helpers.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_draws_textured_standard_material() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #000; }}
        canvas {{ display: block; width: 64px; height: 64px; }}
        </style></head><body><canvas id="stage" width="64" height="64"></canvas>
        <script type="module">
import * as THREE from "{module}";
const renderer = new THREE.WebGLRenderer({{ canvas: document.querySelector('#stage'), antialias: false }});
renderer.setClearColor(0x000000, 1);
const scene = new THREE.Scene();
const camera = new THREE.PerspectiveCamera(60, 1, 0.1, 100);
camera.position.z = 2;
const geometry = new THREE.BufferGeometry();
geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array([
  -0.9, -0.9, 0, 0.9, -0.9, 0, 0, 0.9, 0
]), 3));
geometry.setAttribute('normal', new THREE.BufferAttribute(new Float32Array([
  0, 0, 1, 0, 0, 1, 0, 0, 1
]), 3));
geometry.setAttribute('uv', new THREE.BufferAttribute(new Float32Array([
  0, 0, 1, 0, 0, 1
]), 2));
const texture = new THREE.DataTexture(new Uint8Array([
  255, 0, 0, 255, 0, 0, 255, 255,
  0, 0, 255, 255, 255, 0, 0, 255
]), 2, 2, THREE.RGBAFormat);
texture.minFilter = THREE.NearestFilter;
texture.magFilter = THREE.NearestFilter;
texture.generateMipmaps = false;
texture.needsUpdate = true;
scene.add(new THREE.AmbientLight(0xffffff, 0.4));
const light = new THREE.DirectionalLight(0xffffff, 2);
light.position.set(1, 1, 1);
scene.add(light);
scene.add(new THREE.Mesh(geometry, new THREE.MeshStandardMaterial({{
  map: texture, roughness: 0.55, metalness: 0.2
}})));
renderer.render(scene, camera);
globalThis.__rw_three_standard_map_ready = true;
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
    document
        .execute(
            r"
            if (globalThis.__rw_three_standard_map_ready !== true) throw new Error('Three.js textured Standard module did not finish');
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
    let lit = frame
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 20 || pixel[2] > 20)
        .count();
    assert!(
        lit > 500,
        "textured Standard material was not sampled: {lit}"
    );
}

/// Normal-map gate: Three.js perturbs the surface normal from `dFdx`/`dFdy` when the mesh
/// has no tangent attribute. Enable and disable the map on the same mesh so the test proves
/// the tangent-space derivative path changes real pixels, rather than only compiling.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_draws_normal_mapped_standard_material() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    let fixture = include_str!("../../../fixtures/web/three-normal-map.js");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #000; }}
        canvas {{ display: block; width: 160px; height: 90px; }}
        </style></head><body><canvas id="stage" width="160" height="90"></canvas>
        <script type="module">
import * as THREE from "{module}";
{fixture}
const render = setupThreeBench(THREE, document.querySelector('#stage'), 160, 90);
globalThis.__rw_three_normal_map_render = render;
globalThis.__rw_three_normal_map_ready = true;
</script></body></html>"#
    );
    let mut document = ScriptedWebDocument::new(
        &html,
        WebRenderOptions {
            width: 160,
            height: 90,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            if (globalThis.__rw_three_normal_map_ready !== true) throw new Error('Three.js normal-map module did not finish');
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
    document
        .execute("globalThis.__rw_three_normal_map_render(0.0);")
        .unwrap();
    let mapped = document.render_at_time(0.0).unwrap();
    document
        .execute(
            r"
            const render = globalThis.__rw_three_normal_map_render;
            const gl = render.gl;
            if (gl.getError() !== gl.NO_ERROR) throw new Error('normal-map draw produced a WebGL error');
            render.withoutNormalMap();
            render(0.0);
            ",
        )
        .unwrap();
    let flat = document.render_at_time(0.0).unwrap();
    assert!(
        document.diagnostics().is_empty(),
        "{}",
        document.diagnostics().join(" | ")
    );
    let mapped_pixels = mapped.pixels();
    let flat_pixels = flat.pixels();
    let visible = mapped_pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[0] > 20 && pixel[1] > 40 && pixel[2] > 40)
        .count();
    let changed = mapped_pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(flat_pixels.as_chunks::<4>().0.iter())
        .filter(|(mapped, flat)| (0..3).any(|channel| mapped[channel].abs_diff(flat[channel]) > 2))
        .count();
    assert!(
        visible > 500,
        "normal-mapped Standard material was not visible: {visible}"
    );
    assert!(
        changed > 500,
        "enabling normalMap did not exercise tangent derivatives: {changed} pixels changed"
    );
}

/// Directional shadow gate: Three.js renders an RGBA-packed depth map into an offscreen
/// framebuffer, uploads a mat4 array, then samples the result through sampler-array helpers.
#[test]
#[ignore = "set RW_THREE_PATH to the SHA-256-verified Three.js 0.160.0 build/three.module.js"]
fn three_renderer_draws_directional_shadow_map() {
    let path = env::var("RW_THREE_PATH").expect("RW_THREE_PATH must point to Three.js 0.160.0");
    let module = path.replace('\\', "/");
    let fixture = include_str!("../../../fixtures/web/three-shadow.js");
    let html = format!(
        r#"<!doctype html><html><head><style>
        html, body {{ margin: 0; width: 100%; height: 100%; background: #08121c; }}
        canvas {{ display: block; width: 160px; height: 90px; }}
        </style></head><body><canvas id="stage" width="160" height="90"></canvas>
        <script type="module">
import * as THREE from "{module}";
{fixture}
globalThis.__rw_three_shadow_render = setupThreeBench(THREE, document.querySelector('#stage'), 160, 90);
globalThis.__rw_three_shadow_ready = true;
</script></body></html>"#
    );
    let mut document = ScriptedWebDocument::new(
        &html,
        WebRenderOptions {
            width: 160,
            height: 90,
        },
    )
    .unwrap();
    document
        .execute(
            r"
            if (globalThis.__rw_three_shadow_ready !== true) throw new Error('Three.js shadow module did not finish');
            const expectedWarnings = [
                'THREE.WebGLRenderer: WebGL 1 support was deprecated in r153 and will be removed in r163.',
                'THREE.WebGLRenderer: EXT_blend_minmax extension not supported.',
                'THREE.WebGLRenderer: OES_vertex_array_object extension not supported.',
            ];
            const unexpected = __rw_console_messages.filter(message => !expectedWarnings.includes(message));
            if (unexpected.length) throw new Error(unexpected.join(' | '));
            globalThis.__rw_three_shadow_render(0.2);
            ",
        )
        .unwrap();
    let frame = document.render_at_time(0.2).unwrap();
    assert!(
        document.diagnostics().is_empty(),
        "{}",
        document.diagnostics().join(" | ")
    );
    let mut shadowed = 0_u32;
    let mut lit = 0_u32;
    let mut caster = 0_u32;
    for pixel in frame.pixels().as_chunks::<4>().0 {
        if (20..=55).contains(&pixel[0])
            && (35..=80).contains(&pixel[1])
            && (25..=65).contains(&pixel[2])
        {
            shadowed += 1;
        }
        if pixel[0] > 90 && pixel[1] > 140 && pixel[2] > 110 {
            lit += 1;
        }
        if pixel[0] > 245 && pixel[1] > 245 && pixel[2] > 245 {
            caster += 1;
        }
    }
    assert!(
        shadowed > 100,
        "directional shadow map did not occlude a receiver region: {shadowed}"
    );
    assert!(lit > 4_000, "unshadowed receiver area was lost: {lit}");
    assert!(
        caster > 500,
        "shadow-casting geometry was not visible: {caster}"
    );
}
