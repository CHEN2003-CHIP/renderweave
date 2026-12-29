//! Dependency-free microbenchmarks for the deterministic reference path.

use std::hint::black_box;
use std::time::{Duration, Instant};

use renderweave_ir::{Canvas, FrameRate, Node, Rect, Scene, TimeUs};
use renderweave_render::render_frame;
use serde_json::json;

const FIXTURE: &str = include_str!("../../../fixtures/basic/scene.json");
const HASH_ITERATIONS: u32 = 2_000;
const PLAN_ITERATIONS: u32 = 2_000;
const RENDER_ROUNDS: usize = 7;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let original: Scene = serde_json::from_str(FIXTURE)?;
    let edited: Scene =
        serde_json::from_str(include_str!("../../../fixtures/basic/scene.edited.json"))?;
    let renderer_scene = raster_fixture();

    let parse_hash = median_duration(5, || {
        for _ in 0..HASH_ITERATIONS {
            let scene: Scene = serde_json::from_str(black_box(FIXTURE)).expect("fixture parses");
            black_box(scene.revision_id().expect("fixture is valid"));
        }
    });
    let dirty_plan = median_duration(5, || {
        for _ in 0..PLAN_ITERATIONS {
            black_box(
                edited
                    .plan_dirty(black_box(&original))
                    .expect("scenes are valid"),
            );
        }
    });
    let render = median_duration(RENDER_ROUNDS, || {
        for frame in 0..renderer_scene.frame_count() {
            black_box(render_frame(black_box(&renderer_scene), frame).expect("frame is valid"));
        }
    });

    let frames = u64::from(renderer_scene.frame_count());
    let report = json!({
        "benchmark": "reference-path-v1",
        "environment": {
            "os": std::env::consts::OS,
            "architecture": std::env::consts::ARCH,
            "logical_cpus": std::thread::available_parallelism().map_or(0, std::num::NonZeroUsize::get),
            "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
        },
        "parse_and_hash": {
            "iterations_per_sample": HASH_ITERATIONS,
            "median_ns_per_scene": parse_hash.as_nanos() / u128::from(HASH_ITERATIONS),
        },
        "dirty_plan": {
            "iterations_per_sample": PLAN_ITERATIONS,
            "median_ns_per_plan": dirty_plan.as_nanos() / u128::from(PLAN_ITERATIONS),
            "fixture_frames": original.frame_count(),
        },
        "reference_raster": {
            "width": renderer_scene.canvas.width,
            "height": renderer_scene.canvas.height,
            "frames_per_sample": frames,
            "median_ms_per_program": duration_ms(render),
            "median_ms_per_frame": per_frame_ms(render, frames),
        },
        "scope": "Native validation, timeline sampling, allocation and CPU rectangle rasterization. This is not an MP4 or Chromium comparison.",
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn raster_fixture() -> Scene {
    let mut nodes = Vec::new();
    for index in 0..24 {
        let offset = f64::from(index) * 24.0;
        nodes.push(Node {
            id: format!("tile-{index}"),
            rect: Rect {
                x: 40.0 + offset,
                y: 120.0 + (offset % 5.0) * 18.0,
                width: 360.0,
                height: 180.0,
            },
            fill: [30 + index * 7, 80 + index * 3, 200 - index * 5, 180],
            opacity: 0.9,
            translate: None,
            opacity_track: None,
        });
    }
    Scene {
        schema_version: 1,
        canvas: Canvas {
            width: 1920,
            height: 1080,
            background: [8, 12, 24, 255],
        },
        rate: FrameRate::new(30, 1).expect("non-zero rate"),
        duration: TimeUs(1_000_000),
        nodes,
    }
}

fn median_duration(rounds: usize, mut operation: impl FnMut()) -> Duration {
    operation();
    let mut samples: Vec<_> = (0..rounds)
        .map(|_| {
            let start = Instant::now();
            operation();
            start.elapsed()
        })
        .collect();
    samples.sort_unstable();
    samples[samples.len() / 2]
}

#[allow(clippy::cast_precision_loss)]
fn duration_ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

#[allow(clippy::cast_precision_loss)]
fn per_frame_ms(duration: Duration, frames: u64) -> f64 {
    duration_ms(duration) / frames as f64
}
