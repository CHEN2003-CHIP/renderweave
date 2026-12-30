#![allow(missing_docs)]

use std::{collections::HashMap, env, fs};

use renderweave_glsl::{Program, Shader, ShaderStage, UniformValue};

#[test]
#[ignore = "set RW_THREE_SHADER_DIR to captured Three.js 0.160 MeshBasicMaterial vertex.glsl/fragment.glsl"]
fn unmodified_three_mesh_basic_shaders_compile_link_and_run() {
    let directory = env::var("RW_THREE_SHADER_DIR").unwrap();
    let vertex = fs::read_to_string(format!("{directory}/vertex.glsl")).unwrap();
    let fragment = fs::read_to_string(format!("{directory}/fragment.glsl")).unwrap();
    let vertex = Shader::compile(ShaderStage::Vertex, &vertex).unwrap();
    let fragment = Shader::compile(ShaderStage::Fragment, &fragment).unwrap();
    let mut program = Program::link(&vertex, &fragment, &[]).unwrap();
    let identity = UniformValue::Matrix {
        columns: 4,
        rows: 4,
        values: vec![
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    };
    for name in ["modelViewMatrix", "projectionMatrix"] {
        let index = program.uniform_index(name).unwrap();
        program.set_uniform(index, identity.clone()).unwrap();
    }
    let diffuse = program.uniform_index("diffuse").unwrap();
    program
        .set_uniform(diffuse, UniformValue::FloatVector(vec![0.0, 1.0, 0.0]))
        .unwrap();
    let opacity = program.uniform_index("opacity").unwrap();
    program
        .set_uniform(opacity, UniformValue::Float(1.0))
        .unwrap();

    let attributes = HashMap::from([("position".to_owned(), vec![0.25, -0.5, 0.0])]);
    let position = program.execute_vertex(&attributes).unwrap();
    assert!((position[0] - 0.25).abs() < 1e-6);
    assert!((position[1] + 0.5).abs() < 1e-6);
    let color = program.execute_fragment([0.0; 4]).unwrap().unwrap();
    assert!(color[0].abs() < 1e-5 && (color[1] - 1.0).abs() < 1e-5 && color[2].abs() < 1e-5);
}
