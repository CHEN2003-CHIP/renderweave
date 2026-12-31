//! Dependency-free microbenchmarks for the deterministic reference path.

use std::fs;
use std::hint::black_box;
use std::time::{Duration, Instant};
use std::time::{SystemTime, UNIX_EPOCH};

use renderweave_agent::{NodePatch, apply_patch};
use renderweave_cache::FrameCache;
use renderweave_html::{ImportOptions, import_html};
use renderweave_ir::{
    Canvas, Easing, FrameRate, Node, OpacityTrack, Rect, Scene, Text, TimeUs, TranslateTrack,
};
use renderweave_render::{RgbaFrame, render_frame, render_into};
use serde_json::json;

const FIXTURE: &str = include_str!("../../../fixtures/basic/scene.json");
const HASH_ITERATIONS: u32 = 2_000;
const PLAN_ITERATIONS: u32 = 2_000;
const RENDER_ROUNDS: usize = 7;
const IMPORT_ITERATIONS: u32 = 2_000;
const WEB_PREVIEW_REQUEST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"render_web_preview","arguments":{"input_path":"page.html","output_path":"preview.png","width":160,"height":90,"time":0.2}}}"#;
const WEB_PREVIEW_RECEIPT: &str = r#"{"bytes":4099,"elapsed_ms":1240,"height":90,"pixel_hash_fnv64":"7c178168a6a0b37f","time":0.2,"width":160}"#;
const WEB_RENDER_REQUEST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"render_web","arguments":{"input_path":"page.html","output_path":"video.mp4","width":160,"height":90,"fps":10,"frames":4,"workers":2,"preset":"ultrafast","crf":18}}}"#;
const WEB_RENDER_RECEIPT: &str = r#"{"artifact_cache_hit":false,"bytes":4776,"cache_hits":0,"cache_misses":0,"elapsed_ms":830,"fps":10,"frames":4,"height":90,"width":160,"workers":2}"#;

#[allow(clippy::too_many_lines)]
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
    let import_options = ImportOptions {
        width: 160,
        height: 100,
        background: [8, 12, 24, 255],
        fps_numerator: 10,
        fps_denominator: 1,
        duration_us: 1_000_000,
    };
    let html_import = median_duration(5, || {
        for _ in 0..IMPORT_ITERATIONS {
            let scene = import_html(
                black_box(include_str!("../../../fixtures/html/poster.html")),
                &import_options,
            )
            .expect("fixture imports");
            black_box(scene.revision_id().expect("imported scene is valid"));
        }
    });
    let patch: NodePatch =
        serde_json::from_str(include_str!("../../../fixtures/basic/patch.json"))?;
    let receipt = apply_patch(&original, &patch)?;
    let rewritten = serde_json::to_string_pretty(&receipt.scene)?;
    let receipt_json = serde_json::to_string(&receipt)?;
    let patch_json = include_str!("../../../fixtures/basic/patch.json").trim();
    let tokenizer = tiktoken_rs::cl100k_base()?;
    let full_tokens = tokenizer.encode_with_special_tokens(FIXTURE).len()
        + tokenizer.encode_with_special_tokens(&rewritten).len();
    let semantic_tokens = tokenizer.encode_with_special_tokens(patch_json).len()
        + tokenizer.encode_with_special_tokens(&receipt_json).len();
    let web_preview_tokens = tokenizer
        .encode_with_special_tokens(WEB_PREVIEW_REQUEST)
        .len()
        + tokenizer
            .encode_with_special_tokens(WEB_PREVIEW_RECEIPT)
            .len();
    let web_render_tokens = tokenizer
        .encode_with_special_tokens(WEB_RENDER_REQUEST)
        .len()
        + tokenizer
            .encode_with_special_tokens(WEB_RENDER_RECEIPT)
            .len();
    let render = median_duration(RENDER_ROUNDS, || {
        for frame in 0..renderer_scene.frame_count() {
            black_box(render_frame(black_box(&renderer_scene), frame).expect("frame is valid"));
        }
    });
    let mut target = RgbaFrame::new(
        renderer_scene.canvas.width,
        renderer_scene.canvas.height,
        vec![0; usize::try_from(renderer_scene.canvas.width * renderer_scene.canvas.height * 4)?],
    )?;
    let render_reused = median_duration(RENDER_ROUNDS, || {
        for frame in 0..renderer_scene.frame_count() {
            render_into(black_box(&renderer_scene), frame, black_box(&mut target))
                .expect("frame is valid");
        }
    });
    let mut text_scene = renderer_scene.clone();
    text_scene.nodes.push(Node {
        id: "benchmark-text".to_owned(),
        rect: Rect {
            x: 80.0,
            y: 80.0,
            width: 1600.0,
            height: 80.0,
        },
        fill: [0, 0, 0, 0],
        opacity: 1.0,
        translate: None,
        opacity_track: None,
        text: Some(Text {
            content: "RenderWeave deterministic text 0123456789".to_owned(),
            size: 48.0,
            color: [255, 255, 255, 255],
            align: renderweave_ir::TextAlign::Center,
            line_height: 1.2,
        }),
    });
    let mut text_target = RgbaFrame::new(
        text_scene.canvas.width,
        text_scene.canvas.height,
        vec![0; usize::try_from(text_scene.canvas.width * text_scene.canvas.height * 4)?],
    )?;
    let text_cold_start = Instant::now();
    for frame in 0..text_scene.frame_count() {
        render_into(&text_scene, frame, &mut text_target)?;
    }
    let text_cold = text_cold_start.elapsed();
    let text_warm = median_duration(RENDER_ROUNDS, || {
        for frame in 0..text_scene.frame_count() {
            render_into(&text_scene, frame, &mut text_target).expect("text frame is valid");
        }
    });

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after epoch")
        .as_nanos();
    let cache_path = std::env::temp_dir().join(format!(
        "renderweave-bench-cache-{}-{nonce}",
        std::process::id()
    ));
    let cache = FrameCache::open(&cache_path)?;
    let cold_start = Instant::now();
    let cold_summary = cache.render_program(&renderer_scene, |_, _, _| {})?;
    let cache_cold = cold_start.elapsed();
    let warm_summary = median_cached_summary(RENDER_ROUNDS, &cache, &renderer_scene)?;
    let warm_duration = median_duration(RENDER_ROUNDS, || {
        black_box(
            cache
                .render_program(&renderer_scene, |_, _, _| {})
                .expect("cache works"),
        );
    });

    let mut incremental = renderer_scene.clone();
    incremental.nodes[0].opacity_track = Some(OpacityTrack {
        from: 1.0,
        to: 0.3,
        start: TimeUs(900_000),
        end: TimeUs(1_000_000),
        easing: Easing::Linear,
    });
    let incremental_start = Instant::now();
    let incremental_summary = cache.render_program(&incremental, |_, _, _| {})?;
    let incremental_duration = incremental_start.elapsed();
    fs::remove_dir_all(&cache_path)?;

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
        "html_import": {
            "iterations_per_sample": IMPORT_ITERATIONS,
            "median_ns_per_document_and_revision": html_import.as_nanos() / u128::from(IMPORT_ITERATIONS),
            "fixture_nodes": 2,
        },
        "agent_payload": {
            "tokenizer": "cl100k_base",
            "full_rewrite_tokens": full_tokens,
            "semantic_patch_tokens": semantic_tokens,
            "token_reduction_percent": percent_reduction(full_tokens, semantic_tokens),
            "full_rewrite_bytes": FIXTURE.len() + rewritten.len(),
            "semantic_patch_bytes": patch_json.len() + receipt_json.len(),
            "web_preview_tool_tokens": web_preview_tokens,
            "web_preview_tool_bytes": WEB_PREVIEW_REQUEST.len() + WEB_PREVIEW_RECEIPT.len(),
            "web_render_tool_tokens": web_render_tokens,
            "web_render_tool_bytes": WEB_RENDER_REQUEST.len() + WEB_RENDER_RECEIPT.len(),
        },
        "reference_raster": {
            "width": renderer_scene.canvas.width,
            "height": renderer_scene.canvas.height,
            "frames_per_sample": frames,
            "median_ms_per_program": duration_ms(render),
            "median_ms_per_frame": per_frame_ms(render, frames),
            "reused_target_ms_per_program": duration_ms(render_reused),
            "reused_target_ms_per_frame": per_frame_ms(render_reused, frames),
        },
        "text_raster": {
            "width": text_scene.canvas.width,
            "height": text_scene.canvas.height,
            "frames_per_sample": text_scene.frame_count(),
            "font_size": 48,
            "characters_per_frame": 43,
            "cold_cache_ms_per_program": duration_ms(text_cold),
            "warm_cache_ms_per_program": duration_ms(text_warm),
            "warm_cache_ms_per_frame": per_frame_ms(text_warm, u64::from(text_scene.frame_count())),
        },
        "content_addressed_cache": {
            "program_frames": cold_summary.total,
            "cold_misses": cold_summary.misses,
            "cold_ms": duration_ms(cache_cold),
            "warm_hits": warm_summary.hits,
            "warm_ms": duration_ms(warm_duration),
            "single_node_edit_hits": incremental_summary.hits,
            "single_node_edit_misses": incremental_summary.misses,
            "single_node_edit_ms": duration_ms(incremental_duration),
            "filesystem_note": "Warm reads use the operating-system page cache; this is not a cold-disk benchmark.",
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
            opacity: if index == 0 { 1.0 } else { 0.9 },
            translate: (index == 0).then_some(TranslateTrack {
                from: [-160.0, 0.0],
                to: [160.0, 0.0],
                start: TimeUs(0),
                end: TimeUs(1_000_000),
                easing: Easing::Linear,
            }),
            opacity_track: None,
            text: None,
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

fn median_cached_summary(
    rounds: usize,
    cache: &FrameCache,
    scene: &Scene,
) -> Result<renderweave_cache::RenderSummary, renderweave_cache::CacheError> {
    let mut samples = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        samples.push(cache.render_program(scene, |_, _, _| {})?);
    }
    Ok(samples[rounds / 2])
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

#[allow(clippy::cast_precision_loss)]
fn percent_reduction(before: usize, after: usize) -> f64 {
    (1.0 - after as f64 / before as f64) * 100.0
}
