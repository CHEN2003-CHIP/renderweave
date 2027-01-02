#![allow(missing_docs)]
#![allow(clippy::float_cmp, clippy::needless_raw_string_hashes)]

use std::collections::HashMap;

use renderweave_glsl::{Program, Shader, ShaderStage, Texture2D, UniformType, UniformValue};

fn link(vertex: &str, fragment: &str) -> Program {
    let vertex = Shader::compile(ShaderStage::Vertex, vertex).unwrap();
    let fragment = Shader::compile(ShaderStage::Fragment, fragment).unwrap();
    Program::link(&vertex, &fragment, &[]).unwrap()
}

fn set(program: &mut Program, name: &str, value: UniformValue) {
    let index = program.uniform_index(name).unwrap();
    program.set_uniform(index, value).unwrap();
}

#[test]
fn executes_offset_and_color_uniforms_through_typed_ir() {
    let mut program = link(
        r#"
        precision highp float;
        attribute vec2 a_position;
        uniform vec2 u_offset;
        void main() { gl_Position = vec4(a_position + u_offset, 0.0, 1.0); }
        "#,
        r#"
        precision highp float;
        uniform vec4 tint;
        void main() { gl_FragColor = tint; }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    assert_eq!(program.attribute_location("a_position"), Some(0));
    set(
        &mut program,
        "u_offset",
        UniformValue::FloatVector(vec![0.25, -0.5]),
    );
    set(
        &mut program,
        "tint",
        UniformValue::FloatVector(vec![0.1, 0.2, 0.3, 0.4]),
    );
    let attributes = HashMap::from([("a_position".to_owned(), vec![0.25, 0.5])]);
    assert_eq!(
        program.execute_vertex(&attributes).unwrap(),
        [0.5, 0.0, 0.0, 1.0]
    );
    assert_eq!(
        program.execute_fragment([0.0; 4]).unwrap(),
        Some([0.1, 0.2, 0.3, 0.4])
    );
}

#[test]
fn es300_named_fragment_output_and_reflect_execute_through_typed_ir() {
    let program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        #version 300 es
        precision highp float;
        out vec4 pc_fragColor;
        void main() {
            vec3 reflected = reflect(vec3(1.0, -1.0, 0.0), vec3(0.0, 1.0, 0.0));
            pc_fragColor = vec4(reflected, 1.0);
        }
        "#,
    );
    assert_eq!(
        program.execute_fragment([0.0; 4]).unwrap(),
        Some([1.0, 1.0, 0.0, 1.0])
    );
}

#[test]
fn matrix_vector_product_is_column_major() {
    let mut program = link(
        r#"
        precision highp float;
        attribute vec3 position;
        uniform mat4 transform;
        void main() { gl_Position = transform * vec4(position, 1.0); }
        "#,
        "precision mediump float; void main() { gl_FragColor = vec4(1.0); }",
    );
    set(
        &mut program,
        "transform",
        UniformValue::Matrix {
            columns: 4,
            rows: 4,
            values: vec![
                2.0, 0.0, 0.0, 0.0, // column 0
                0.0, 3.0, 0.0, 0.0, // column 1
                0.0, 0.0, 4.0, 0.0, // column 2
                5.0, 6.0, 7.0, 1.0, // column 3
            ],
        },
    );
    let attributes = HashMap::from([("position".to_owned(), vec![1.0, -2.0, 0.5])]);
    assert_eq!(
        program.execute_vertex(&attributes).unwrap(),
        [7.0, 0.0, 9.0, 1.0]
    );
}

#[test]
fn runs_three_style_functions_swizzles_and_power_mix_select() {
    let mut program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        uniform vec3 diffuse;
        uniform float opacity;
        vec4 sRGBTransferOETF(in vec4 value) {
            vec3 high = pow(value.rgb, vec3(0.41666)) * 1.055 - vec3(0.055);
            vec3 low = value.rgb * 12.92;
            bvec3 selectLow = lessThanEqual(value.rgb, vec3(0.0031308));
            return vec4(mix(high, low, selectLow), value.a);
        }
        void main() {
            vec4 c = vec4(diffuse, opacity);
            gl_FragColor = sRGBTransferOETF(c);
        }
        "#,
    );
    set(
        &mut program,
        "diffuse",
        UniformValue::FloatVector(vec![0.2, 0.0, 0.5]),
    );
    set(&mut program, "opacity", UniformValue::Float(0.75));
    let color = program.execute_fragment([0.0; 4]).unwrap().unwrap();
    let expected = [
        1.055 * 0.2_f32.powf(0.41666) - 0.055,
        0.0,
        1.055 * 0.5_f32.powf(0.41666) - 0.055,
        0.75,
    ];
    for (actual, expected) in color.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-5, "{actual} vs {expected}");
    }
}

#[test]
fn discard_returns_no_fragment_color() {
    let mut program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        "precision highp float; uniform float opacity; void main() { if (opacity < 0.0) discard; gl_FragColor = vec4(opacity); }",
    );
    assert!(program.uses_compiled_fragment_path());
    set(&mut program, "opacity", UniformValue::Float(-1.0));
    assert_eq!(program.execute_fragment([0.0; 4]).unwrap(), None);
}

#[test]
fn compiled_conditionals_do_not_reuse_values_across_branches() {
    let mut program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        uniform float cutoff;
        varying float amount;
        void main() {
            if (amount < cutoff) discard;
            vec4 color;
            if (amount > 0.75) {
                color = vec4(0.0, 1.0, 0.0, 1.0);
            } else {
                color = vec4(0.0, 0.0, 1.0, 1.0);
            }
            gl_FragColor = color;
        }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    set(&mut program, "cutoff", UniformValue::Float(0.3));
    let textures = HashMap::new();
    let mut executor = program.fragment_executor(&textures).unwrap();
    for (amount, expected) in [
        (0.1, None),
        (0.5, Some([0.0, 0.0, 1.0, 1.0])),
        (0.9, Some([0.0, 1.0, 0.0, 1.0])),
        (0.4, Some([0.0, 0.0, 1.0, 1.0])),
        (0.2, None),
        (0.8, Some([0.0, 1.0, 0.0, 1.0])),
    ] {
        let inputs = HashMap::from([("amount".to_owned(), vec![amount])]);
        assert_eq!(executor.execute(&inputs, [0.0; 4]).unwrap(), expected);
    }
}

#[test]
fn compiled_loops_execute_iterations_and_break() {
    let program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        void main() {
            float sum = 0.0;
            for (int index = 0; index < 4; index++) sum += float(index);
            gl_FragColor = vec4(sum / 6.0, 0.5, 0.25, 1.0);
        }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    assert_eq!(
        program.execute_fragment([0.0; 4]).unwrap(),
        Some([1.0, 0.5, 0.25, 1.0])
    );
}

#[test]
fn compiled_loops_support_nested_break_and_continue() {
    let program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        void main() {
            float sum = 0.0;
            for (int index = 0; index < 6; index++) {
                if (index == 1) continue;
                if (index == 4) break;
                sum += float(index);
            }
            gl_FragColor = vec4(sum / 10.0, 0.5, 0.25, 1.0);
        }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    assert_eq!(
        program.execute_fragment([0.0; 4]).unwrap(),
        Some([0.5, 0.5, 0.25, 1.0])
    );
}

#[test]
fn compiled_loops_support_switch_and_case_breaks() {
    let program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        void main() {
            float sum = 0.0;
            for (int index = 0; index < 4; index++) {
                switch (index) {
                    case 0: sum += 1.0; break;
                    case 1: sum += 2.0; break;
                    default: sum += 3.0; break;
                }
            }
            gl_FragColor = vec4(sum / 12.0, 0.5, 0.25, 1.0);
        }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    assert_eq!(
        program.execute_fragment([0.0; 4]).unwrap(),
        Some([0.75, 0.5, 0.25, 1.0])
    );
}

#[test]
fn compiled_switch_supports_fallthrough_and_default_selection() {
    let program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        void main() {
            int choice = 2;
            float value = 0.0;
            switch (choice) {
                case 1: value += 1.0; break;
                case 2: value += 2.0;
                case 3: value += 4.0; break;
                default: value = 9.0; break;
            }
            gl_FragColor = vec4(value / 10.0, 0.5, 0.25, 1.0);
        }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    assert_eq!(
        program.execute_fragment([0.0; 4]).unwrap(),
        Some([0.6, 0.5, 0.25, 1.0])
    );
}

#[test]
fn compiled_dynamic_index_reads_uniform_vector_components() {
    let mut program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        uniform vec4 palette;
        uniform int channel;
        void main() {
            gl_FragColor = vec4(palette[channel], 0.25, 0.75, 1.0);
        }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    set(
        &mut program,
        "palette",
        UniformValue::FloatVector(vec![0.125, 0.25, 0.5, 0.875]),
    );
    let textures = HashMap::new();
    for (channel, expected) in [(1, 0.25), (3, 0.875), (0, 0.125)] {
        set(&mut program, "channel", UniformValue::Int(channel));
        let mut executor = program.fragment_executor(&textures).unwrap();
        assert_eq!(
            executor.execute(&HashMap::new(), [0.0; 4]).unwrap(),
            Some([expected, 0.25, 0.75, 1.0])
        );
    }
}

#[test]
fn compiled_dynamic_index_writes_and_reads_local_arrays() {
    let program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        void main() {
            float values[4];
            for (int index = 0; index < 4; index++) {
                values[index] = float(index) * 0.25;
            }
            int selected = 3;
            gl_FragColor = vec4(values[selected], 0.25, 0.75, 1.0);
        }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    assert_eq!(
        program.execute_fragment([0.0; 4]).unwrap(),
        Some([0.75, 0.25, 0.75, 1.0])
    );
}

#[test]
fn compiled_loops_are_iteration_bounded() {
    let program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        void main() {
            int index = 0;
            while (true) { index++; }
            gl_FragColor = vec4(float(index));
        }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    let error = program.execute_fragment([0.0; 4]).unwrap_err().to_string();
    assert!(error.contains("exceeded 1000000 iterations"), "{error}");
}

#[test]
fn passes_varying_inputs_and_samples_bound_rgba_texture() {
    let mut program = link(
        r"precision highp float;
        attribute vec2 position;
        varying vec2 vUv;
        void main() { vUv = position * 0.5 + 0.5; gl_Position = vec4(position, 0.0, 1.0); }
        ",
        r"precision highp float;
        uniform sampler2D map;
        varying vec2 vUv;
        void main() { gl_FragColor = texture2D(map, vUv); }
        ",
    );
    set(&mut program, "map", UniformValue::Int(0));
    let attributes = HashMap::from([("position".to_owned(), vec![0.0, 0.0])]);
    let vertex = program.execute_vertex_output(&attributes).unwrap();
    let inputs = vertex.varyings.into_iter().collect::<HashMap<_, _>>();
    assert_eq!(inputs["vUv"], vec![0.5, 0.5]);
    let pixels = [255, 0, 0, 255, 0, 0, 255, 255];
    let textures = HashMap::from([(
        0,
        Texture2D {
            width: 2,
            height: 1,
            pixels: &pixels,
            min_filter: 0x2600,
            mag_filter: 0x2600,
            wrap_s: 0x812F,
            wrap_t: 0x812F,
        },
    )]);
    assert!(program.uses_compiled_fragment_path());
    let mut executor = program.fragment_executor(&textures).unwrap();
    assert_eq!(
        executor.execute(&inputs, [0.0; 4]).unwrap(),
        Some([0.0, 0.0, 1.0, 1.0])
    );
    let other = HashMap::from([("vUv".to_owned(), vec![0.25, 0.5])]);
    assert_eq!(
        executor.execute(&other, [0.0; 4]).unwrap(),
        Some([1.0, 0.0, 0.0, 1.0])
    );
}

#[test]
fn compiled_fragment_cache_preserves_varying_results_through_helper_calls() {
    let mut program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        uniform vec4 tint;
        varying float vMix;
        float curve(float x) { return x * x * 0.5 + tint.r; }
        void main() { gl_FragColor = vec4(curve(vMix), tint.g, 0.25, 1.0); }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    set(
        &mut program,
        "tint",
        UniformValue::FloatVector(vec![0.1, 0.2, 0.3, 1.0]),
    );
    let textures = HashMap::new();
    let mut executor = program.fragment_executor(&textures).unwrap();
    let first = executor
        .execute(&HashMap::from([("vMix".to_owned(), vec![0.0])]), [0.0; 4])
        .unwrap()
        .unwrap();
    let second = executor
        .execute(&HashMap::from([("vMix".to_owned(), vec![1.0])]), [0.0; 4])
        .unwrap()
        .unwrap();
    assert!((first[0] - 0.1).abs() < 1e-6, "first={first:?}");
    assert!((second[0] - 0.6).abs() < 1e-6, "second={second:?}");
    assert_eq!(first[1], second[1]);
}

#[test]
fn compiled_uniform_color_updates_between_draws() {
    let mut program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        "precision mediump float; uniform vec4 u_color; void main() { gl_FragColor = u_color; }",
    );
    assert!(program.uses_compiled_fragment_path());
    let textures = HashMap::new();
    for color in [[0.0, 0.0, 1.0, 1.0], [1.0, 0.0, 0.0, 1.0]] {
        set(
            &mut program,
            "u_color",
            UniformValue::FloatVector(color.to_vec()),
        );
        let mut executor = program.fragment_executor(&textures).unwrap();
        for _ in 0..40 {
            assert_eq!(
                executor.execute(&HashMap::new(), [0.0; 4]).unwrap(),
                Some(color)
            );
        }
    }
}

#[test]
fn compiled_nested_helpers_preserve_arguments_locals_and_varying_values() {
    let mut program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        uniform vec4 tint;
        varying float amount;
        float inner(float first, float second) {
            float local = first * 2.0 + second;
            return local;
        }
        vec4 outer(float value) {
            return vec4(inner(value, tint.r) + 0.25, tint.g, tint.b, 1.0);
        }
        void main() { gl_FragColor = outer(amount); }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    set(
        &mut program,
        "tint",
        UniformValue::FloatVector(vec![0.125, 0.25, 0.5, 1.0]),
    );
    let textures = HashMap::new();
    let mut executor = program.fragment_executor(&textures).unwrap();
    let first = executor
        .execute(
            &HashMap::from([("amount".to_owned(), vec![0.25])]),
            [0.0; 4],
        )
        .unwrap()
        .unwrap();
    let second = executor
        .execute(
            &HashMap::from([("amount".to_owned(), vec![0.75])]),
            [0.0; 4],
        )
        .unwrap()
        .unwrap();
    assert!((first[0] - 0.875).abs() < 1e-6);
    assert!((second[0] - 1.875).abs() < 1e-6);
    assert_eq!(&first[1..], &[0.25, 0.5, 1.0]);
    assert_eq!(&second[1..], &[0.25, 0.5, 1.0]);
}

#[test]
fn reflected_float_vector_arrays_execute_through_typed_ir() {
    let mut program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        uniform vec3 weights[2];
        uniform ivec2 selectors[2];
        void main() { gl_FragColor = vec4(weights[1] * vec3(float(selectors[1].x)), 1.0); }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    let weights = program.uniform_index("weights").unwrap();
    assert_eq!(
        program.uniforms()[weights].kind,
        UniformType::FloatArray {
            components: 3,
            length: 2,
        }
    );
    program
        .set_uniform(
            weights,
            UniformValue::FloatVector(vec![0.1, 0.2, 0.3, 0.6, 0.7, 0.8]),
        )
        .unwrap();
    let selectors = program.uniform_index("selectors").unwrap();
    assert_eq!(
        program.uniforms()[selectors].kind,
        UniformType::IntArray {
            components: 2,
            length: 2,
        }
    );
    program
        .set_uniform(selectors, UniformValue::IntVector(vec![0, 0, 1, 0]))
        .unwrap();
    let color = program.execute_fragment([0.0; 4]).unwrap().unwrap();
    for (actual, expected) in color.into_iter().zip([0.6, 0.7, 0.8, 1.0]) {
        assert!((actual - expected).abs() < 1.0e-6, "{actual} vs {expected}");
    }
    assert!(
        program
            .set_uniform(weights, UniformValue::FloatVector(vec![0.1, 0.2, 0.3]),)
            .is_err()
    );
}

#[test]
fn reflected_struct_array_members_rebuild_nested_uniform_values() {
    let mut program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        struct Light { vec3 direction; vec3 color; };
        uniform Light lights[2];
        void main() { gl_FragColor = vec4(lights[1].color * lights[1].direction.x, 1.0); }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    for (name, expected) in [
        ("lights[0].direction", UniformType::Vec3),
        ("lights[0].color", UniformType::Vec3),
        ("lights[1].direction", UniformType::Vec3),
        ("lights[1].color", UniformType::Vec3),
    ] {
        let index = program.uniform_index(name).unwrap();
        assert_eq!(program.uniforms()[index].kind, expected);
    }
    let direction = program.uniform_index("lights[1].direction").unwrap();
    let color = program.uniform_index("lights[1].color").unwrap();
    program
        .set_uniform(direction, UniformValue::FloatVector(vec![1.0, 0.0, 0.0]))
        .unwrap();
    program
        .set_uniform(color, UniformValue::FloatVector(vec![0.2, 0.4, 0.6]))
        .unwrap();
    let actual = program.execute_fragment([0.0; 4]).unwrap().unwrap();
    for (actual, expected) in actual.into_iter().zip([0.2, 0.4, 0.6, 1.0]) {
        assert!((actual - expected).abs() < 1.0e-6, "{actual} vs {expected}");
    }
}

#[test]
fn compiled_smoothstep_matches_scalar_and_vector_glsl_semantics() {
    let program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        void main() {
            float scalar = smoothstep(0.0, 1.0, 0.25);
            vec3 vector = smoothstep(vec3(0.0), vec3(1.0), vec3(-1.0, 0.25, 2.0));
            gl_FragColor = vec4(vector.xy, scalar, 1.0);
        }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    let actual = program.execute_fragment([0.0; 4]).unwrap().unwrap();
    let expected = [0.0, 0.15625, 0.15625, 1.0];
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1.0e-6, "{actual} vs {expected}");
    }
}

#[test]
fn compiled_step_uses_edge_then_value_argument_order() {
    let program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        void main() {
            float below = step(0.5, 0.25);
            float above = step(0.5, 1.0);
            float equal = step(0.5, 0.5);
            gl_FragColor = vec4(below, above, equal, 1.0);
        }
        "#,
    );
    assert!(program.uses_compiled_fragment_path());
    let actual = program.execute_fragment([0.0; 4]).unwrap().unwrap();
    assert_eq!(actual, [0.0, 1.0, 1.0, 1.0]);
}

#[test]
fn vertex_matrix_array_reflects_flat_elements_and_transforms_position() {
    let mut program = link(
        r#"
        precision highp float;
        attribute vec2 a_position;
        uniform mat4 transforms[2];
        void main() { gl_Position = transforms[1] * vec4(a_position, 0.0, 1.0); }
        "#,
        "precision highp float; void main() { gl_FragColor = vec4(1.0); }",
    );
    let uniform = program
        .uniforms()
        .iter()
        .find(|uniform| uniform.name == "transforms")
        .unwrap();
    assert_eq!(
        uniform.kind,
        UniformType::MatrixArray {
            components: 16,
            length: 2,
        }
    );
    let mut first = vec![0.0_f32; 16];
    let mut second = vec![0.0_f32; 16];
    for diagonal in [0, 5, 10, 15] {
        first[diagonal] = 1.0;
        second[diagonal] = 1.0;
    }
    second[12] = 0.5;
    let mut flat = first;
    flat.extend(second);
    set(&mut program, "transforms", UniformValue::FloatVector(flat));
    let mut attributes = HashMap::new();
    attributes.insert("a_position".to_owned(), vec![-0.5, 0.25]);
    let output = program.execute_vertex_output(&attributes).unwrap();
    assert!((output.clip_position[0]).abs() < 1.0e-6);
    assert!((output.clip_position[1] - 0.25).abs() < 1.0e-6);
}

#[test]
fn fragment_invocations_reset_mutable_private_globals() {
    let program = link(
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        vec3 accumulator = vec3(0.0);
        void addFragmentContribution() { accumulator += vec3(0.25, 0.5, 0.75); }
        void main() {
            addFragmentContribution();
            gl_FragColor = vec4(accumulator, 1.0);
        }
        "#,
    );
    let textures = HashMap::new();
    let mut executor = program.fragment_executor(&textures).unwrap();
    let inputs = HashMap::new();
    for _ in 0..3 {
        assert_eq!(
            executor.execute(&inputs, [0.0; 4]).unwrap(),
            Some([0.25, 0.5, 0.75, 1.0])
        );
    }
}

#[test]
fn interpreter_propagates_varying_derivatives_through_helpers() {
    let program = link(
        "precision highp float; attribute vec2 position; varying vec2 vUv; varying vec3 vView; void main() { vUv = position; vView = vec3(position, 1.0); gl_Position = vec4(position, 0.0, 1.0); }",
        r#"
        precision highp float;
        varying vec2 vUv;
        varying vec3 vView;
        vec3 derivativeSample(vec3 view, vec2 uv) {
            return vec3(dFdx(view).x, dFdx(uv).x, dFdy(uv).y);
        }
        void main() {
            vec3 sampleValue = derivativeSample(vView, vUv);
            gl_FragColor = vec4(sampleValue, fwidth(vUv).x);
        }
        "#,
    );
    assert!(!program.uses_compiled_fragment_path());
    let inputs = HashMap::from([
        ("vUv".to_owned(), vec![0.4, 0.6]),
        ("vView".to_owned(), vec![1.0, 2.0, 3.0]),
    ]);
    let dx = HashMap::from([
        ("vUv".to_owned(), vec![0.5, 0.25]),
        ("vView".to_owned(), vec![-0.25, 0.0, 0.0]),
    ]);
    let dy = HashMap::from([
        ("vUv".to_owned(), vec![0.125, 0.75]),
        ("vView".to_owned(), vec![0.5, 0.0, 0.0]),
    ]);
    let textures = HashMap::new();
    let mut executor = program.fragment_executor(&textures).unwrap();
    let actual = executor
        .execute_with_derivatives(&inputs, &dx, &dy, [0.0; 4])
        .unwrap()
        .unwrap();
    let expected = [-0.25, 0.5, -0.75, 0.625];
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1.0e-6, "{actual} vs {expected}");
    }
}
