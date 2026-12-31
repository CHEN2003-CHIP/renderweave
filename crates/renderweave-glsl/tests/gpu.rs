#![cfg(feature = "gpu")]
#![allow(missing_docs)]

use std::collections::HashMap;

use renderweave_glsl::gpu::{GpuBatch, gpu_adapter};
use renderweave_glsl::{Program, Shader, ShaderStage, Texture2D, UniformValue, VertexOutput};

#[test]
fn hardware_backend_renders_uniform_fragment_color() {
    if gpu_adapter().is_none() {
        return;
    }
    let vertex = Shader::compile(
        ShaderStage::Vertex,
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
    )
    .unwrap();
    let fragment = Shader::compile(
        ShaderStage::Fragment,
        "precision highp float; uniform vec4 tint; void main() { gl_FragColor = tint; }",
    )
    .unwrap();
    let mut program = Program::link(&vertex, &fragment, &[]).unwrap();
    let tint = program.uniform_index("tint").unwrap();
    program
        .set_uniform(tint, UniformValue::FloatVector(vec![0.25, 0.5, 0.75, 1.0]))
        .unwrap();
    let vertices = [
        [-1.0, -1.0, 0.0, 1.0],
        [3.0, -1.0, 0.0, 1.0],
        [-1.0, 3.0, 0.0, 1.0],
    ]
    .map(|clip_position| VertexOutput {
        clip_position,
        varyings: Vec::new(),
    });
    let frame = program
        .render_gpu(&vertices, &HashMap::new(), 4, 4)
        .expect("hardware fragment output");
    assert_eq!(frame.pixels(), &[0.25, 0.5, 0.75, 1.0].repeat(16));
    assert!(
        (frame.depths()[5] - 0.5).abs() < 1.0e-5,
        "{}",
        frame.depths()[5]
    );
}

#[test]
fn hardware_backend_samples_texture_through_naga_bindings() {
    if gpu_adapter().is_none() {
        return;
    }
    let vertex = Shader::compile(
        ShaderStage::Vertex,
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
    )
    .unwrap();
    let fragment = Shader::compile(
        ShaderStage::Fragment,
        "precision highp float;\nuniform sampler2D map;\nvarying vec2 vUv;\nvoid main() { gl_FragColor = texture2D(map, vUv); }",
    )
    .unwrap();
    let mut program = Program::link(&vertex, &fragment, &[]).unwrap();
    let map = program.uniform_index("map").unwrap();
    program.set_uniform(map, UniformValue::Int(0)).unwrap();
    let pixels = [20_u8, 200, 40, 255];
    let textures = HashMap::from([(
        0,
        Texture2D {
            width: 1,
            height: 1,
            pixels: &pixels,
            min_filter: 0x2600,
            mag_filter: 0x2600,
            wrap_s: 0x812F,
            wrap_t: 0x812F,
        },
    )]);
    let positions = [
        [-1.0, -1.0, 0.0, 1.0],
        [3.0, -1.0, 0.0, 1.0],
        [-1.0, 3.0, 0.0, 1.0],
    ];
    let uvs = [[0.0, 0.0], [2.0, 0.0], [0.0, 2.0]];
    let vertices = positions
        .into_iter()
        .zip(uvs)
        .map(|(clip_position, uv)| VertexOutput {
            clip_position,
            varyings: vec![("vUv".to_owned(), uv.to_vec())],
        })
        .collect::<Vec<_>>();
    let frame = program
        .render_gpu(&vertices, &textures, 3, 3)
        .expect("hardware textured output");
    let expected = [20.0 / 255.0, 200.0 / 255.0, 40.0 / 255.0, 1.0];
    for pixel in frame.pixels().chunks_exact(4) {
        for (actual, expected) in pixel.iter().zip(expected) {
            assert!((actual - expected).abs() < 0.002, "{actual} vs {expected}");
        }
    }
}

#[test]
fn hardware_batch_preserves_independent_uniforms_dimensions_and_depth() {
    if gpu_adapter().is_none() {
        return;
    }
    let vertex = Shader::compile(
        ShaderStage::Vertex,
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
    )
    .unwrap();
    let fragment = Shader::compile(
        ShaderStage::Fragment,
        "precision highp float; uniform vec4 tint; void main() { gl_FragColor = tint; }",
    )
    .unwrap();
    let mut program = Program::link(&vertex, &fragment, &[]).unwrap();
    let tint = program.uniform_index("tint").unwrap();
    let vertices = [
        [-1.0, -1.0, 0.0, 1.0],
        [3.0, -1.0, 0.0, 1.0],
        [-1.0, 3.0, 0.0, 1.0],
    ]
    .map(|clip_position| VertexOutput {
        clip_position,
        varyings: Vec::new(),
    });
    let empty = HashMap::new();
    let mut batch = GpuBatch::new().expect("GPU batch runtime");
    for (tint_value, width, height) in [
        ([0.25, 0.5, 0.75, 1.0], 4, 4),
        ([0.75, 0.25, 0.5, 0.5], 3, 2),
    ] {
        program
            .set_uniform(tint, UniformValue::FloatVector(tint_value.to_vec()))
            .unwrap();
        assert!(batch.push(&program, &vertices, &empty, width, height));
    }
    let frames = batch.finish().expect("completed GPU batch");
    assert_eq!(frames.len(), 2);
    assert_eq!((frames[0].width(), frames[0].height()), (4, 4));
    assert_eq!(frames[0].pixels(), &[0.25, 0.5, 0.75, 1.0].repeat(16));
    assert!(
        frames[0]
            .depths()
            .iter()
            .all(|depth| (*depth - 0.5).abs() < 1.0e-5)
    );
    assert_eq!((frames[1].width(), frames[1].height()), (3, 2));
    assert_eq!(frames[1].pixels(), &[0.75, 0.25, 0.5, 0.5].repeat(6));
    assert!(
        frames[1]
            .depths()
            .iter()
            .all(|depth| (*depth - 0.5).abs() < 1.0e-5)
    );
}

#[test]
fn hardware_backend_supplies_fragment_front_facing_builtin() {
    if gpu_adapter().is_none() {
        return;
    }
    let vertex = Shader::compile(
        ShaderStage::Vertex,
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
    )
    .unwrap();
    let fragment = Shader::compile(
        ShaderStage::Fragment,
        "precision highp float; void main() { gl_FragColor = gl_FrontFacing ? vec4(1.0, 0.0, 0.0, 1.0) : vec4(0.0, 0.0, 1.0, 1.0); }",
    )
    .unwrap();
    let program = Program::link(&vertex, &fragment, &[]).unwrap();
    let vertices = [
        [-1.0, -1.0, 0.0, 1.0],
        [3.0, -1.0, 0.0, 1.0],
        [-1.0, 3.0, 0.0, 1.0],
    ]
    .map(|clip_position| VertexOutput {
        clip_position,
        varyings: Vec::new(),
    });
    let frame = program
        .render_gpu(&vertices, &HashMap::new(), 4, 4)
        .expect("hardware front-facing output");
    assert_eq!(frame.pixels(), &[1.0, 0.0, 0.0, 1.0].repeat(16));
    let back_facing = [
        vertices[0].clone(),
        vertices[2].clone(),
        vertices[1].clone(),
    ];
    let frame = program
        .render_gpu(&back_facing, &HashMap::new(), 4, 4)
        .expect("hardware back-facing output");
    assert_eq!(frame.pixels(), &[0.0, 0.0, 1.0, 1.0].repeat(16));
}

#[test]
fn hardware_backend_packs_float_vector_array_uniforms() {
    if gpu_adapter().is_none() {
        return;
    }
    let vertex = Shader::compile(
        ShaderStage::Vertex,
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
    )
    .unwrap();
    let fragment = Shader::compile(
        ShaderStage::Fragment,
        "precision highp float; uniform vec3 tints[2]; uniform ivec4 selectors[2]; void main() { gl_FragColor = vec4(tints[1] * vec3(float(selectors[1].x)), 1.0); }",
    )
    .unwrap();
    let mut program = Program::link(&vertex, &fragment, &[]).unwrap();
    let tints = program.uniform_index("tints").unwrap();
    program
        .set_uniform(
            tints,
            UniformValue::FloatVector(vec![0.1, 0.2, 0.3, 0.6, 0.7, 0.8]),
        )
        .unwrap();
    let selectors = program.uniform_index("selectors").unwrap();
    program
        .set_uniform(
            selectors,
            UniformValue::IntVector(vec![0, 0, 0, 0, 1, 0, 0, 0]),
        )
        .unwrap();
    let vertices = [
        [-1.0, -1.0, 0.0, 1.0],
        [3.0, -1.0, 0.0, 1.0],
        [-1.0, 3.0, 0.0, 1.0],
    ]
    .map(|clip_position| VertexOutput {
        clip_position,
        varyings: Vec::new(),
    });
    let frame = program
        .render_gpu(&vertices, &HashMap::new(), 4, 4)
        .expect("hardware array uniform output");
    for pixel in frame.pixels().chunks_exact(4) {
        for (actual, expected) in pixel.iter().zip([0.6, 0.7, 0.8, 1.0]) {
            assert!((actual - expected).abs() < 0.002, "{actual} vs {expected}");
        }
    }
}

#[test]
fn hardware_backend_packs_struct_array_member_uniforms() {
    if gpu_adapter().is_none() {
        return;
    }
    let vertex = Shader::compile(
        ShaderStage::Vertex,
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
    )
    .unwrap();
    let fragment = Shader::compile(
        ShaderStage::Fragment,
        "precision highp float; struct Light { vec3 direction; vec3 color; }; uniform Light lights[2]; void main() { gl_FragColor = vec4(lights[1].color * lights[1].direction.x, 1.0); }",
    )
    .unwrap();
    let mut program = Program::link(&vertex, &fragment, &[]).unwrap();
    for (name, values) in [
        ("lights[1].direction", vec![1.0, 0.0, 0.0]),
        ("lights[1].color", vec![0.2, 0.4, 0.6]),
    ] {
        let index = program.uniform_index(name).unwrap();
        assert_eq!(
            program.uniforms()[index].kind,
            renderweave_glsl::UniformType::Vec3
        );
        program
            .set_uniform(index, UniformValue::FloatVector(values))
            .unwrap();
    }
    let vertices = [
        [-1.0, -1.0, 0.0, 1.0],
        [3.0, -1.0, 0.0, 1.0],
        [-1.0, 3.0, 0.0, 1.0],
    ]
    .map(|clip_position| VertexOutput {
        clip_position,
        varyings: Vec::new(),
    });
    let frame = program
        .render_gpu(&vertices, &HashMap::new(), 4, 4)
        .expect("hardware struct uniform output");
    for pixel in frame.pixels().chunks_exact(4) {
        for (actual, expected) in pixel.iter().zip([0.2, 0.4, 0.6, 1.0]) {
            assert!((actual - expected).abs() < 0.002, "{actual} vs {expected}");
        }
    }
}

#[test]
fn hardware_backend_lowers_boolean_uniform_loads_for_control_flow() {
    if gpu_adapter().is_none() {
        return;
    }
    let vertex = Shader::compile(
        ShaderStage::Vertex,
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
    )
    .unwrap();
    let fragment = Shader::compile(
        ShaderStage::Fragment,
        "precision highp float; uniform bool enabled; void main() { if (enabled) gl_FragColor = vec4(1.0, 0.0, 0.0, 1.0); else gl_FragColor = vec4(0.0, 0.0, 1.0, 1.0); }",
    )
    .unwrap();
    let mut program = Program::link(&vertex, &fragment, &[]).unwrap();
    let enabled = program.uniform_index("enabled").unwrap();
    program.set_uniform(enabled, UniformValue::Int(1)).unwrap();
    let vertices = [
        [-1.0, -1.0, 0.0, 1.0],
        [3.0, -1.0, 0.0, 1.0],
        [-1.0, 3.0, 0.0, 1.0],
    ]
    .map(|clip_position| VertexOutput {
        clip_position,
        varyings: Vec::new(),
    });
    let frame = program
        .render_gpu(&vertices, &HashMap::new(), 4, 4)
        .expect("hardware boolean uniform output");
    assert_eq!(frame.pixels(), &[1.0, 0.0, 0.0, 1.0].repeat(16));
}
