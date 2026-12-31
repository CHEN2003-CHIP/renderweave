//! Measures independent GPU fragment submissions with and without shared readback.

use std::collections::HashMap;
use std::env;
use std::time::Instant;

use renderweave_glsl::gpu::{GpuBatch, gpu_adapter};
use renderweave_glsl::{Program, Shader, ShaderStage, UniformValue, VertexOutput};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mode = env::args().nth(1).unwrap_or_else(|| "batch".to_owned());
    let width = 1280;
    let height = 720;
    let draws = 8_u16;
    let frames = 30_u16;
    let vertex = Shader::compile(
        ShaderStage::Vertex,
        "precision highp float; attribute vec2 position; void main() { gl_Position = vec4(position, 0.0, 1.0); }",
    )?;
    let fragment = Shader::compile(
        ShaderStage::Fragment,
        "precision highp float; uniform vec4 tint; void main() { gl_FragColor = tint; }",
    )?;
    let mut program = Program::link(&vertex, &fragment, &[])?;
    let tint = program
        .uniform_index("tint")
        .ok_or("tint uniform missing")?;
    let vertices = [
        [-1.0, -1.0, 0.0, 1.0],
        [3.0, -1.0, 0.0, 1.0],
        [-1.0, 3.0, 0.0, 1.0],
    ]
    .map(|clip_position| VertexOutput {
        clip_position,
        varyings: Vec::new(),
    });
    let textures = HashMap::new();
    let mut checksum = 0_u64;

    // Build the pipeline and warm the adapter before measurement.
    if mode == "batch" {
        let mut batch = GpuBatch::new().ok_or("GPU batch unavailable")?;
        if !batch.push(&program, &vertices, &textures, width, height) {
            return Err("GPU batch rejected warm draw".into());
        }
        checksum ^= frame_checksum(&batch.finish().ok_or("warm batch failed")?[0]);
    } else {
        checksum ^= frame_checksum(
            &program
                .render_gpu(&vertices, &textures, width, height)
                .ok_or("GPU warm draw failed")?,
        );
    }

    let started = Instant::now();
    for frame in 0..frames {
        if mode == "batch" {
            let mut batch = GpuBatch::new().ok_or("GPU batch unavailable")?;
            for draw in 0..draws {
                let value = f32::from(frame * draws + draw + 1) / 241.0;
                program
                    .set_uniform(tint, UniformValue::FloatVector(vec![value, 0.25, 0.5, 1.0]))?;
                if !batch.push(&program, &vertices, &textures, width, height) {
                    return Err("GPU batch rejected draw".into());
                }
            }
            for output in batch.finish().ok_or("GPU batch finish failed")? {
                checksum = checksum.wrapping_add(frame_checksum(&output));
            }
        } else {
            for draw in 0..draws {
                let value = f32::from(frame * draws + draw + 1) / 241.0;
                program
                    .set_uniform(tint, UniformValue::FloatVector(vec![value, 0.25, 0.5, 1.0]))?;
                let output = program
                    .render_gpu(&vertices, &textures, width, height)
                    .ok_or("GPU draw failed")?;
                checksum = checksum.wrapping_add(frame_checksum(&output));
            }
        }
    }
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
    let adapter = gpu_adapter().ok_or("GPU adapter unavailable")?;
    println!(
        "{{\"mode\":\"{mode}\",\"adapter\":\"{}\",\"backend\":\"{}\",\"width\":{width},\"height\":{height},\"frames\":{frames},\"draws_per_frame\":{draws},\"elapsed_ms\":{elapsed:.3},\"checksum\":\"{checksum:016x}\"}}",
        adapter.name, adapter.backend
    );
    Ok(())
}

fn frame_checksum(frame: &renderweave_glsl::gpu::GpuFrame) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for value in frame.pixels().iter().chain(frame.depths()) {
        for byte in value.to_ne_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}
