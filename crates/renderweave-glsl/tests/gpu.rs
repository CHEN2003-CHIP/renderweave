//! Hardware GPU integration tests and pixel-level regression coverage.

#![cfg(feature = "gpu")]
#![allow(missing_docs)]

use std::collections::HashMap;

use renderweave_glsl::gpu::{
    GpuBatch, GpuBlendFactor, GpuBlendMode, GpuBlendOperation, GpuBlendState, GpuCompareFunction,
    GpuCompositeSession, GpuComposition, GpuCompositor, GpuCompositorState, GpuDepthState,
    GpuFrontFace, GpuStencilFaceState, GpuStencilOperation, GpuStencilState, gpu_adapter,
    gpu_pipeline_identity, gpu_stencil_supported,
};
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
fn hardware_compositing_blends_ordered_triangles_and_honors_scissor() {
    if gpu_adapter().is_none() {
        return;
    }
    let vertex = Shader::compile(
        ShaderStage::Vertex,
        "precision highp float; attribute vec2 position; attribute vec4 tint; varying vec4 vTint; void main() { gl_Position = vec4(position, 0.0, 1.0); vTint = tint; }",
    )
    .unwrap();
    let fragment = Shader::compile(
        ShaderStage::Fragment,
        "precision highp float; varying vec4 vTint; void main() { gl_FragColor = vTint; }",
    )
    .unwrap();
    let program = Program::link(&vertex, &fragment, &[]).unwrap();
    let triangle = |tint: [f32; 4]| {
        [
            [-1.0, -1.0, 0.0, 1.0],
            [3.0, -1.0, 0.0, 1.0],
            [-1.0, 3.0, 0.0, 1.0],
        ]
        .map(|clip_position| VertexOutput {
            clip_position,
            varyings: vec![("vTint".to_owned(), tint.to_vec())],
        })
    };
    let mut vertices = triangle([1.0, 0.0, 0.0, 128.0 / 255.0]).to_vec();
    vertices.extend(triangle([0.0, 0.0, 1.0, 64.0 / 255.0]));
    let destination = [32_u8, 64, 96, 255].repeat(16);
    let frame = program
        .render_gpu_composited(
            &vertices,
            &HashMap::new(),
            4,
            4,
            GpuComposition {
                destination: &destination,
                blend: GpuBlendMode::SourceOver,
                scissor: Some([1, 2, 2, 1]),
                color_mask: 0x0F,
            },
        )
        .expect("hardware source-over output");
    let destination_unit: [f32; 3] = [32.0 / 255.0, 64.0 / 255.0, 96.0 / 255.0];
    let first: [f32; 3] = std::array::from_fn(|channel| {
        let source = if channel == 0 { 1.0 } else { 0.0 };
        source * (128.0 / 255.0) + destination_unit[channel] * (1.0 - 128.0 / 255.0)
    });
    let expected: [f32; 3] = std::array::from_fn(|channel| {
        let source = if channel == 2 { 1.0 } else { 0.0 };
        source * (64.0 / 255.0) + first[channel] * (1.0 - 64.0 / 255.0)
    });
    for y in 0..4 {
        for x in 0..4 {
            let offset = (y * 4 + x) * 4;
            let actual = &frame.pixels()[offset..offset + 4];
            let scissored = y == 2 && (1..3).contains(&x);
            for channel in 0..3 {
                let wanted = if scissored {
                    expected[channel]
                } else {
                    destination_unit[channel]
                };
                assert!(
                    (actual[channel] - wanted).abs() < 0.002,
                    "pixel ({x}, {y}) channel {channel}: {} vs {wanted}",
                    actual[channel]
                );
            }
            assert!((actual[3] - 1.0).abs() < 0.002);
        }
    }

    let additive = program
        .render_gpu_composited(
            &vertices[..3],
            &HashMap::new(),
            4,
            4,
            GpuComposition {
                destination: &destination,
                blend: GpuBlendMode::Additive,
                scissor: None,
                color_mask: 0x0F,
            },
        )
        .expect("hardware additive output");
    for pixel in additive.pixels().as_chunks::<4>().0 {
        let red = destination_unit[0] + 128.0 / 255.0;
        assert!((pixel[0] - red).abs() < 0.002, "{} vs {red}", pixel[0]);
        assert!((pixel[1] - destination_unit[1]).abs() < 0.002);
        assert!((pixel[2] - destination_unit[2]).abs() < 0.002);
        assert!(
            (pixel[3] - 1.0).abs() < 0.002,
            "{} vs saturated alpha",
            pixel[3]
        );
    }
}

#[test]
fn hardware_compositor_reuses_its_target_across_destinations() {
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
        .set_uniform(tint, UniformValue::FloatVector(vec![1.0, 0.0, 0.0, 0.5]))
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
    let mut compositor = GpuCompositor::new(4, 4).expect("reusable hardware compositor");
    assert_eq!((compositor.width(), compositor.height()), (4, 4));
    for destination in [
        [32_u8, 64, 96, 255].repeat(16),
        [200, 100, 50, 255].repeat(16),
    ] {
        let frame = compositor
            .render(
                &program,
                &vertices,
                &HashMap::new(),
                GpuComposition {
                    destination: &destination,
                    blend: GpuBlendMode::SourceOver,
                    scissor: None,
                    color_mask: 0x0F,
                },
            )
            .expect("reused target frame");
        for (pixel, destination) in frame
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(destination.as_chunks::<4>().0.iter())
        {
            let red = 0.5 + f32::from(destination[0]) / 255.0 * 0.5;
            let green = f32::from(destination[1]) / 255.0 * 0.5;
            let blue = f32::from(destination[2]) / 255.0 * 0.5;
            for (actual, expected) in pixel.iter().zip([red, green, blue, 1.0]) {
                assert!((actual - expected).abs() < 0.003, "{actual} vs {expected}");
            }
        }
    }
}

#[test]
fn hardware_pipeline_cache_is_shared_across_identical_programs() {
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
        "precision highp float; void main() { gl_FragColor = vec4(0.137, 0.271, 0.409, 1.0); }",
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
    let first = Program::link(&vertex, &fragment, &[]).unwrap();
    let first_pipeline = gpu_pipeline_identity(&first).expect("first compiled pipeline");
    let first_frame = first
        .render_gpu(&vertices, &HashMap::new(), 3, 2)
        .expect("first cached pipeline output");

    let second = Program::link(&vertex, &fragment, &[]).unwrap();
    let second_pipeline = gpu_pipeline_identity(&second).expect("second compiled pipeline");
    assert_eq!(first_pipeline, second_pipeline);
    let second_frame = second
        .render_gpu(&vertices, &HashMap::new(), 3, 2)
        .expect("shared cached pipeline output");
    assert_eq!(first_frame.pixels(), second_frame.pixels());
    for pixel in second_frame.pixels().as_chunks::<4>().0 {
        for (actual, expected) in pixel.iter().zip([0.137, 0.271, 0.409, 1.0]) {
            assert!((actual - expected).abs() < 0.002, "{actual} vs {expected}");
        }
    }
}

#[test]
fn hardware_composite_session_batches_ordered_uniform_snapshots() {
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
    let destination = [32_u8, 64, 96, 255].repeat(16);
    let mut session = GpuCompositeSession::new(4, 4, &destination).expect("GPU composite session");
    assert_eq!(
        (session.width(), session.height(), session.draw_count()),
        (4, 4, 0)
    );
    program
        .set_uniform(
            tint,
            UniformValue::FloatVector(vec![1.0, 0.0, 0.0, 128.0 / 255.0]),
        )
        .unwrap();
    assert!(session.push(
        &program,
        &vertices,
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None
    ));
    program
        .set_uniform(
            tint,
            UniformValue::FloatVector(vec![0.0, 0.0, 1.0, 64.0 / 255.0]),
        )
        .unwrap();
    assert!(session.push(
        &program,
        &vertices,
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None
    ));
    assert_eq!(session.draw_count(), 2);
    let frame = session.finish().expect("batched session frame");
    for pixel in frame.pixels().as_chunks::<4>().0 {
        for (actual, expected) in
            pixel
                .iter()
                .zip([108.0 / 255.0, 24.0 / 255.0, 100.0 / 255.0, 1.0])
        {
            assert!((actual - expected).abs() < 0.003, "{actual} vs {expected}");
        }
    }

    program
        .set_uniform(tint, UniformValue::FloatVector(vec![1.0, 0.0, 0.0, 1.0]))
        .unwrap();
    let masked_destination = [10_u8, 20, 30, 255].repeat(16);
    let mut masked =
        GpuCompositeSession::new(4, 4, &masked_destination).expect("masked GPU session");
    assert!(masked.push_with_state(
        &program,
        &vertices,
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState::default(),
        0b0101,
    ));
    let frame = masked.finish().expect("masked frame");
    for pixel in frame.pixels().as_chunks::<4>().0 {
        for (actual, expected) in pixel.iter().zip([1.0, 20.0 / 255.0, 0.0, 1.0]) {
            assert!((actual - expected).abs() < 0.003, "{actual} vs {expected}");
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn hardware_composite_session_retains_depth_between_ordered_draws() {
    if gpu_adapter().is_none() {
        return;
    }
    let vertex = Shader::compile(
        ShaderStage::Vertex,
        "precision highp float; attribute vec3 position; void main() { gl_Position = vec4(position, 1.0); }",
    )
    .unwrap();
    let fragment = Shader::compile(
        ShaderStage::Fragment,
        "precision highp float; uniform vec4 tint; void main() { gl_FragColor = tint; }",
    )
    .unwrap();
    let mut program = Program::link(&vertex, &fragment, &[]).unwrap();
    let tint = program.uniform_index("tint").unwrap();
    let triangle = |depth: f32| {
        [[-1.0, -1.0, depth], [3.0, -1.0, depth], [-1.0, 3.0, depth]].map(|[x, y, depth]| {
            VertexOutput {
                clip_position: [x, y, depth, 1.0],
                varyings: Vec::new(),
            }
        })
    };
    let destination = [32_u8, 64, 96, 255].repeat(16);
    let initial_depth = vec![0.5_f32; 16];

    let mut session = GpuCompositeSession::new_with_depth(4, 4, &destination, Some(&initial_depth))
        .expect("depth-seeded GPU composite session");
    program
        .set_uniform(tint, UniformValue::FloatVector(vec![1.0, 0.0, 0.0, 1.0]))
        .unwrap();
    assert!(session.push_with_depth(
        &program,
        &triangle(-0.6),
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState {
            compare: GpuCompareFunction::Less,
            write: true,
        },
    ));
    program
        .set_uniform(tint, UniformValue::FloatVector(vec![0.0, 1.0, 0.0, 1.0]))
        .unwrap();
    assert!(session.push_with_depth(
        &program,
        &triangle(-0.4),
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState {
            compare: GpuCompareFunction::Less,
            write: true,
        },
    ));
    let frame = session.finish().expect("depth-tested session frame");
    assert_eq!(frame.pixels(), &[1.0, 0.0, 0.0, 1.0].repeat(16));
    assert!(
        frame
            .depths()
            .iter()
            .all(|depth| (*depth - 0.2).abs() < 1.0e-4)
    );

    let mut session = GpuCompositeSession::new_with_depth(4, 4, &destination, Some(&initial_depth))
        .expect("read-only depth GPU composite session");
    program
        .set_uniform(tint, UniformValue::FloatVector(vec![1.0, 0.0, 0.0, 1.0]))
        .unwrap();
    assert!(session.push_with_depth(
        &program,
        &triangle(-0.6),
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState {
            compare: GpuCompareFunction::Less,
            write: false,
        },
    ));
    program
        .set_uniform(tint, UniformValue::FloatVector(vec![0.0, 1.0, 0.0, 1.0]))
        .unwrap();
    assert!(session.push_with_depth(
        &program,
        &triangle(-0.4),
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState {
            compare: GpuCompareFunction::Less,
            write: false,
        },
    ));
    let frame = session.finish().expect("read-only depth session frame");
    assert_eq!(frame.pixels(), &[0.0, 1.0, 0.0, 1.0].repeat(16));
    assert!(
        frame
            .depths()
            .iter()
            .all(|depth| (*depth - 0.5).abs() < 1.0e-4)
    );

    let mut session =
        GpuCompositeSession::new(4, 4, &destination).expect("cleared-depth GPU composite session");
    program
        .set_uniform(tint, UniformValue::FloatVector(vec![1.0, 0.0, 0.0, 1.0]))
        .unwrap();
    assert!(session.push_with_depth(
        &program,
        &triangle(-0.6),
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState {
            compare: GpuCompareFunction::Less,
            write: true,
        },
    ));
    let frame = session.finish().expect("cleared-depth session frame");
    assert_eq!(frame.pixels(), &[1.0, 0.0, 0.0, 1.0].repeat(16));
}

#[test]
fn hardware_composite_session_applies_premultiplied_and_multiplicative_factors() {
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
    for (mode, destination, source, expected) in [
        (
            GpuBlendMode::Multiply,
            [200_u8, 100, 50, 255],
            [128.0, 64.0, 255.0, 255.0],
            [100_u8, 25, 50, 255],
        ),
        (
            GpuBlendMode::PremultipliedAdditive,
            [32_u8, 64, 96, 128],
            [64.0, 32.0, 16.0, 128.0],
            [96_u8, 96, 112, 255],
        ),
    ] {
        program
            .set_uniform(
                tint,
                UniformValue::FloatVector(source.into_iter().map(|value| value / 255.0).collect()),
            )
            .unwrap();
        let destination = destination.repeat(16);
        let mut session =
            GpuCompositeSession::new(4, 4, &destination).expect("factor blend GPU session");
        assert!(session.push(&program, &vertices, &HashMap::new(), mode, None,));
        let frame = session.finish().expect("factor blend frame");
        for pixel in frame.pixels().as_chunks::<4>().0 {
            for (actual, expected) in pixel
                .iter()
                .zip(expected.into_iter().map(|value| f32::from(value) / 255.0))
            {
                assert!(
                    (actual - expected).abs() < 0.005,
                    "{mode:?}: {actual} vs {expected}"
                );
            }
        }
    }
}

#[test]
fn hardware_composite_session_applies_separate_blend_operations() {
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
        .set_uniform(
            tint,
            UniformValue::FloatVector(vec![50.0 / 255.0, 100.0 / 255.0, 80.0 / 255.0, 1.0]),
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
    let destination = [100_u8, 80, 60, 255].repeat(16);
    for (operation, expected) in [
        (GpuBlendOperation::Subtract, [0_u8, 20, 20]),
        (GpuBlendOperation::ReverseSubtract, [50, 0, 0]),
        (GpuBlendOperation::Min, [50, 80, 60]),
        (GpuBlendOperation::Max, [100, 100, 80]),
    ] {
        let mode = GpuBlendMode::Custom(GpuBlendState {
            color_source: GpuBlendFactor::One,
            color_destination: GpuBlendFactor::One,
            alpha_source: GpuBlendFactor::One,
            alpha_destination: GpuBlendFactor::Zero,
            color_operation: operation,
            alpha_operation: GpuBlendOperation::Add,
            blend_constant: [0; 4],
        });
        let mut session =
            GpuCompositeSession::new(4, 4, &destination).expect("operation blend session");
        assert!(session.push(&program, &vertices, &HashMap::new(), mode, None));
        let frame = session.finish().expect("operation blend frame");
        for pixel in frame.pixels().as_chunks::<4>().0 {
            for (channel, actual) in pixel[..3].iter().enumerate() {
                let wanted = f32::from(expected[channel]) / 255.0;
                assert!(
                    (actual - wanted).abs() < 0.005,
                    "{operation:?} channel {channel}: {actual} vs {wanted}"
                );
            }
            assert!((pixel[3] - 1.0).abs() < 0.005);
        }
    }
}

#[test]
fn hardware_composite_session_applies_constant_blend_color_factors() {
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
        .set_uniform(
            tint,
            UniformValue::FloatVector(vec![50.0 / 255.0, 100.0 / 255.0, 80.0 / 255.0, 1.0]),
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
    let destination = [100_u8, 80, 60, 255].repeat(16);
    for (mode, expected) in [
        (
            GpuBlendMode::Custom(GpuBlendState {
                color_source: GpuBlendFactor::ConstantColor,
                color_destination: GpuBlendFactor::OneMinusConstantColor,
                alpha_source: GpuBlendFactor::One,
                alpha_destination: GpuBlendFactor::Zero,
                color_operation: GpuBlendOperation::Add,
                alpha_operation: GpuBlendOperation::Add,
                blend_constant: [128, 64, 192, 128],
            }),
            [75_u8, 85, 76],
        ),
        (
            GpuBlendMode::Custom(GpuBlendState {
                color_source: GpuBlendFactor::ConstantAlpha,
                color_destination: GpuBlendFactor::Zero,
                alpha_source: GpuBlendFactor::One,
                alpha_destination: GpuBlendFactor::Zero,
                color_operation: GpuBlendOperation::Add,
                alpha_operation: GpuBlendOperation::Add,
                blend_constant: [128, 64, 192, 128],
            }),
            [25_u8, 50, 40],
        ),
    ] {
        let mut session =
            GpuCompositeSession::new(4, 4, &destination).expect("constant blend session");
        assert!(session.push(&program, &vertices, &HashMap::new(), mode, None));
        let frame = session.finish().expect("constant blend frame");
        for pixel in frame.pixels().as_chunks::<4>().0 {
            for (channel, actual) in pixel[..3].iter().enumerate() {
                let wanted = f32::from(expected[channel]) / 255.0;
                assert!(
                    (actual - wanted).abs() < 0.005,
                    "{mode:?} channel {channel}: {actual} vs {wanted}"
                );
            }
            assert!((pixel[3] - 1.0).abs() < 0.005);
        }
    }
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
    for pixel in frame.pixels().as_chunks::<4>().0 {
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
    for pixel in frame.pixels().as_chunks::<4>().0 {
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
    for pixel in frame.pixels().as_chunks::<4>().0 {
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

fn stencil_test_program() -> Program {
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
    Program::link(&vertex, &fragment, &[]).unwrap()
}

fn set_stencil_test_tint(program: &mut Program, tint: [f32; 4]) {
    let uniform = program.uniform_index("tint").unwrap();
    program
        .set_uniform(uniform, UniformValue::FloatVector(tint.to_vec()))
        .unwrap();
}

fn full_screen_triangle(clip_z: f32) -> Vec<VertexOutput> {
    [
        [-1.0, -1.0, clip_z, 1.0],
        [3.0, -1.0, clip_z, 1.0],
        [-1.0, 3.0, clip_z, 1.0],
    ]
    .map(|clip_position| VertexOutput {
        clip_position,
        varyings: Vec::new(),
    })
    .to_vec()
}

fn replaced_stencil(reference: u8) -> GpuStencilState {
    let face = GpuStencilFaceState {
        compare: GpuCompareFunction::Always,
        pass_operation: GpuStencilOperation::Replace,
        ..GpuStencilFaceState::default()
    };
    GpuStencilState {
        enabled: true,
        front: face,
        back: face,
        reference,
        ..GpuStencilState::default()
    }
}

#[test]
fn hardware_stencil_session_persists_replace_equal_and_write_masks() {
    if !gpu_stencil_supported() {
        return;
    }
    let mut program = stencil_test_program();
    let vertices = full_screen_triangle(0.0);
    let destination = [0_u8, 0, 0, 255].repeat(16);
    let depth = [1.0_f32].repeat(16);
    let stencil = [0_u8].repeat(16);
    let mut session = GpuCompositeSession::new_with_depth_stencil(
        4,
        4,
        &destination,
        Some(&depth),
        Some(&stencil),
    )
    .expect("combined depth-stencil session");

    set_stencil_test_tint(&mut program, [0.0, 1.0, 0.0, 1.0]);
    assert!(session.push_with_render_state(
        &program,
        &vertices,
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState::default(),
        replaced_stencil(1),
        0x0F,
    ));

    let equal_one = GpuStencilState {
        front: GpuStencilFaceState {
            compare: GpuCompareFunction::Equal,
            ..GpuStencilFaceState::default()
        },
        ..replaced_stencil(1)
    };
    set_stencil_test_tint(&mut program, [1.0, 0.0, 0.0, 1.0]);
    assert!(session.push_with_render_state(
        &program,
        &vertices,
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState::default(),
        equal_one,
        0x0F,
    ));

    let masked = GpuStencilState {
        front_write_mask: 0,
        back_write_mask: 0,
        ..replaced_stencil(3)
    };
    set_stencil_test_tint(&mut program, [0.0, 0.0, 1.0, 1.0]);
    assert!(session.push_with_render_state(
        &program,
        &vertices,
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState::default(),
        masked,
        0x0F,
    ));

    set_stencil_test_tint(&mut program, [1.0, 1.0, 1.0, 1.0]);
    assert!(session.push_with_render_state(
        &program,
        &vertices,
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState::default(),
        equal_one,
        0x0F,
    ));

    let frame = session.finish().expect("finished stencil session");
    assert!(
        frame.pixels()[40..44]
            .iter()
            .all(|channel| (*channel - 1.0).abs() < 0.01)
    );
    assert_eq!(frame.stencil(), &[1_u8].repeat(16));
}

#[test]
fn hardware_depth_failure_updates_stencil_without_writing_color_or_depth() {
    if !gpu_stencil_supported() {
        return;
    }
    let mut program = stencil_test_program();
    let destination = [0_u8, 0, 0, 255].repeat(16);
    let depth = [1.0_f32].repeat(16);
    let stencil = [0_u8].repeat(16);
    let mut session = GpuCompositeSession::new_with_depth_stencil(
        4,
        4,
        &destination,
        Some(&depth),
        Some(&stencil),
    )
    .expect("combined depth-stencil session");
    let depth_write = GpuDepthState {
        compare: GpuCompareFunction::Less,
        write: true,
    };

    set_stencil_test_tint(&mut program, [0.0, 1.0, 0.0, 1.0]);
    assert!(session.push_with_render_state(
        &program,
        &full_screen_triangle(0.0),
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        depth_write,
        GpuStencilState::default(),
        0x0F,
    ));

    let depth_fail = GpuStencilState {
        enabled: true,
        front: GpuStencilFaceState {
            depth_fail_operation: GpuStencilOperation::Replace,
            ..GpuStencilFaceState::default()
        },
        back: GpuStencilFaceState {
            depth_fail_operation: GpuStencilOperation::Replace,
            ..GpuStencilFaceState::default()
        },
        reference: 9,
        ..GpuStencilState::default()
    };
    set_stencil_test_tint(&mut program, [1.0, 0.0, 0.0, 1.0]);
    assert!(session.push_with_render_state(
        &program,
        &full_screen_triangle(0.5),
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        depth_write,
        depth_fail,
        0x0F,
    ));

    let frame = session.finish().expect("finished depth-fail session");
    let pixel = &frame.pixels()[40..44];
    assert!(pixel[1] > 0.99 && pixel[0] < 0.01);
    assert!((frame.depths()[5] - 0.5).abs() < 0.001);
    assert_eq!(frame.stencil(), &[9_u8].repeat(16));
}

#[test]
fn hardware_stencil_supports_all_eight_update_operations() {
    if !gpu_stencil_supported() {
        return;
    }
    let mut program = stencil_test_program();
    set_stencil_test_tint(&mut program, [1.0, 1.0, 1.0, 1.0]);
    let destination = [0_u8, 0, 0, 255].repeat(16);
    let depth = [1.0_f32].repeat(16);
    let cases = [
        (GpuStencilOperation::Keep, 0x77, 0x77),
        (GpuStencilOperation::Zero, 0x05, 0x00),
        (GpuStencilOperation::Replace, 0x00, 0x55),
        (GpuStencilOperation::IncrementClamp, 0xFE, 0xFF),
        (GpuStencilOperation::DecrementClamp, 0x01, 0x00),
        (GpuStencilOperation::Invert, 0x0F, 0xF0),
        (GpuStencilOperation::IncrementWrap, 0xFF, 0x00),
        (GpuStencilOperation::DecrementWrap, 0x00, 0xFF),
    ];
    for (operation, initial, expected) in cases {
        let stencil = [initial].repeat(16);
        let mut session = GpuCompositeSession::new_with_depth_stencil(
            4,
            4,
            &destination,
            Some(&depth),
            Some(&stencil),
        )
        .expect("combined depth-stencil session");
        let face = GpuStencilFaceState {
            pass_operation: operation,
            ..GpuStencilFaceState::default()
        };
        let state = GpuStencilState {
            enabled: true,
            front: face,
            back: face,
            reference: 0x55,
            ..GpuStencilState::default()
        };
        assert!(session.push_with_render_state(
            &program,
            &full_screen_triangle(0.0),
            &HashMap::new(),
            GpuBlendMode::SourceOver,
            None,
            GpuDepthState::default(),
            state,
            0x0F,
        ));
        let frame = session.finish().expect("finished operation session");
        assert_eq!(
            frame.stencil(),
            &[expected].repeat(16),
            "operation {operation:?}"
        );
    }
}

#[test]
fn hardware_stencil_separate_write_masks_preserve_triangle_order() {
    if !gpu_stencil_supported() {
        return;
    }
    let mut program = stencil_test_program();
    let destination = [0_u8, 0, 0, 255].repeat(16);
    let depth = [1.0_f32].repeat(16);
    let stencil = [0_u8].repeat(16);
    let mut session = GpuCompositeSession::new_with_depth_stencil(
        4,
        4,
        &destination,
        Some(&depth),
        Some(&stencil),
    )
    .expect("combined depth-stencil session");
    let face = GpuStencilFaceState {
        pass_operation: GpuStencilOperation::Replace,
        ..GpuStencilFaceState::default()
    };
    let state = GpuStencilState {
        enabled: true,
        front_face: GpuFrontFace::Clockwise,
        front: face,
        back: face,
        front_write_mask: 0xFF,
        back_write_mask: 0x0F,
        reference: 0xAB,
        ..GpuStencilState::default()
    };
    let clockwise = [
        [-1.0, -1.0, 0.0, 1.0],
        [-1.0, 3.0, 0.0, 1.0],
        [3.0, -1.0, 0.0, 1.0],
    ]
    .map(|clip_position| VertexOutput {
        clip_position,
        varyings: Vec::new(),
    })
    .to_vec();

    set_stencil_test_tint(&mut program, [0.0, 1.0, 0.0, 1.0]);
    assert!(session.push_with_render_state(
        &program,
        &full_screen_triangle(0.0),
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState::default(),
        state,
        0x0F,
    ));
    set_stencil_test_tint(&mut program, [1.0, 0.0, 0.0, 1.0]);
    assert!(session.push_with_render_state(
        &program,
        &clockwise,
        &HashMap::new(),
        GpuBlendMode::SourceOver,
        None,
        GpuDepthState::default(),
        state,
        0x0F,
    ));

    let frame = session.finish().expect("finished split stencil session");
    let pixel = &frame.pixels()[40..44];
    assert!(pixel[0] > 0.99 && pixel[1] < 0.01, "{pixel:?}");
    assert_eq!(frame.stencil(), &[0xAB_u8].repeat(16));
}

#[test]
fn hardware_premultiplied_replace_writes_unblended_straight_alpha_output() {
    if gpu_adapter().is_none() {
        return;
    }
    let mut program = stencil_test_program();
    set_stencil_test_tint(&mut program, [0.8, 0.4, 0.2, 0.5]);
    let destination = [17_u8, 34, 51, 255].repeat(16);
    let mut session = GpuCompositeSession::new(4, 4, &destination).expect("RGBA8 session");
    assert!(session.push(
        &program,
        &full_screen_triangle(0.0),
        &HashMap::new(),
        GpuBlendMode::PremultipliedReplace,
        None,
    ));
    let frame = session.finish().expect("finished replace session");
    let expected = [0.4_f32, 0.2, 0.1, 0.5];
    for (actual, wanted) in frame.pixels()[40..44].iter().zip(expected) {
        assert!(
            (actual - wanted).abs() <= 1.0 / 255.0,
            "{actual} vs {wanted}"
        );
    }
}

#[test]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::too_many_lines
)]
fn hardware_compositor_round_trips_depth_and_stencil_between_per_draw_calls() {
    if !gpu_stencil_supported() {
        return;
    }
    let mut program = stencil_test_program();
    let vertices = full_screen_triangle(0.0);
    let far_vertices = full_screen_triangle(0.5);
    let destination = [0_u8, 0, 0, 255].repeat(16);
    let depth = [1.0_f32].repeat(16);
    let stencil = [0_u8].repeat(16);
    let mut compositor = GpuCompositor::new(4, 4).expect("reusable compositor");
    set_stencil_test_tint(&mut program, [0.0, 1.0, 0.0, 1.0]);
    let first = compositor
        .render_with_state(
            &program,
            &vertices,
            &HashMap::new(),
            GpuCompositorState {
                composition: GpuComposition {
                    destination: &destination,
                    blend: GpuBlendMode::SourceOver,
                    scissor: None,
                    color_mask: 0x0F,
                },
                depth: Some(&depth),
                stencil: Some(&stencil),
                depth_state: GpuDepthState {
                    compare: GpuCompareFunction::Always,
                    write: true,
                },
                stencil_state: replaced_stencil(1),
            },
        )
        .expect("stateful compositor draw");
    assert!(first.pixels()[40..44][1] > 0.99);
    assert_eq!(first.stencil(), &[1_u8].repeat(16));
    assert!((first.depths()[5] - 0.5).abs() < 0.001);

    let destination = first
        .pixels()
        .iter()
        .map(|value| {
            u8::try_from((value.clamp(0.0, 1.0) * 255.0).round() as u32).unwrap_or_default()
        })
        .collect::<Vec<_>>();
    let equal_one = GpuStencilState {
        front: GpuStencilFaceState {
            compare: GpuCompareFunction::Equal,
            ..GpuStencilFaceState::default()
        },
        back: GpuStencilFaceState {
            compare: GpuCompareFunction::Equal,
            ..GpuStencilFaceState::default()
        },
        ..replaced_stencil(1)
    };
    let rejected = GpuStencilState {
        reference: 9,
        ..equal_one
    };
    set_stencil_test_tint(&mut program, [1.0, 0.0, 0.0, 1.0]);
    let rejected_frame = compositor
        .render_with_state(
            &program,
            &far_vertices,
            &HashMap::new(),
            GpuCompositorState {
                composition: GpuComposition {
                    destination: &destination,
                    blend: GpuBlendMode::SourceOver,
                    scissor: None,
                    color_mask: 0x0F,
                },
                depth: Some(first.depths()),
                stencil: Some(first.stencil()),
                depth_state: GpuDepthState {
                    compare: GpuCompareFunction::Less,
                    write: true,
                },
                stencil_state: rejected,
            },
        )
        .expect("rejected stateful compositor draw");
    assert!(rejected_frame.pixels()[40..44][1] > 0.99);
    assert_eq!(rejected_frame.stencil(), &[1_u8].repeat(16));
    assert!((rejected_frame.depths()[5] - 0.5).abs() < 0.001);

    let accepted = compositor
        .render_with_state(
            &program,
            &vertices,
            &HashMap::new(),
            GpuCompositorState {
                composition: GpuComposition {
                    destination: &destination,
                    blend: GpuBlendMode::SourceOver,
                    scissor: None,
                    color_mask: 0x0F,
                },
                depth: Some(first.depths()),
                stencil: Some(first.stencil()),
                depth_state: GpuDepthState::default(),
                stencil_state: equal_one,
            },
        )
        .expect("accepted stateful compositor draw");
    assert!(accepted.pixels()[40..44][0] > 0.99);
    assert_eq!(accepted.stencil(), &[1_u8].repeat(16));
}
