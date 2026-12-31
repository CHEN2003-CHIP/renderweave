#![allow(missing_docs)]

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use renderweave_agent::{NodePatch, apply_patch, apply_patches};
use renderweave_cache::FrameCache;
use renderweave_encode::{EncodeOptions, Preset, encode_scene};
use renderweave_html::{ImportOptions, import_html, parse_color};
use renderweave_ir::Scene;
use renderweave_render::render_frame;
use serde_json::{Value, json};

const RAW_MAGIC: &[u8; 8] = b"RWFRAW01";
const PIXEL_FORMAT_RGBA8: u32 = 1;

#[derive(Parser)]
#[command(
    name = "rweave",
    version,
    about = "Deterministic HTML video rendering kernel"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect local encoder availability without failing on a missing dependency.
    Doctor {
        #[arg(long, default_value = "ffmpeg")]
        ffmpeg: PathBuf,
    },
    /// Print the machine-readable JSON Schema for native Scene revisions.
    SceneSchema,
    /// Validate a scene and report its revision and native capabilities.
    Inspect { scene: PathBuf },
    /// Predict frames whose sampled scene state changes after an edit.
    PlanEdit {
        #[arg(long)]
        previous: PathBuf,
        #[arg(long)]
        next: PathBuf,
    },
    /// Render every frame to a versioned raw RGBA stream.
    RenderRaw {
        #[arg(long)]
        scene: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Render through the persistent content-addressed frame cache.
    RenderCached {
        #[arg(long)]
        scene: PathBuf,
        #[arg(long)]
        cache_dir: PathBuf,
    },
    /// Compile the supported HTML/inline-CSS subset into a native scene JSON file.
    ImportHtml {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value_t = 1920)]
        width: u32,
        #[arg(long, default_value_t = 1080)]
        height: u32,
        #[arg(long, default_value_t = 30)]
        fps: u32,
        #[arg(long, default_value_t = 5_000_000)]
        duration_us: u64,
        #[arg(long, default_value = "#080c18")]
        background: String,
    },
    /// Compile supported HTML in memory and encode it directly to an MP4.
    RenderHtml {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value_t = 1920)]
        width: u32,
        #[arg(long, default_value_t = 1080)]
        height: u32,
        #[arg(long, default_value_t = 30)]
        fps: u32,
        #[arg(long, default_value_t = 5_000_000)]
        duration_us: u64,
        #[arg(long, default_value = "#080c18")]
        background: String,
        #[arg(long, default_value = "ffmpeg")]
        ffmpeg: PathBuf,
        #[arg(long, default_value = "medium")]
        preset: String,
        #[arg(long, default_value_t = 18)]
        crf: u8,
        /// Optional external audio input muxed as AAC.
        #[arg(long)]
        audio: Option<PathBuf>,
    },
    /// Stream native frames to `FFmpeg` and publish an H.264 MP4.
    Encode {
        #[arg(long)]
        scene: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value = "ffmpeg")]
        ffmpeg: PathBuf,
        #[arg(long, default_value = "medium")]
        preset: String,
        #[arg(long, default_value_t = 18)]
        crf: u8,
        /// Optional external audio input muxed as AAC.
        #[arg(long)]
        audio: Option<PathBuf>,
    },
    /// Apply a transactional semantic node patch and emit compact evidence JSON.
    #[command(
        long_about = "Apply one atomic semantic node patch and emit compact JSON evidence.",
        after_help = "PATCH JSON: a JSON object with required string 'id' and one or more changed fields.\n\nExample:\n  {\"id\":\"accent\",\"fill\":[0,200,255,255]}\n\nFields: fill [r,g,b,a]; opacity number; x, y, width, height numbers;\ntranslate and opacity_track objects; text object; clear_text, clear_translate\nand clear_opacity_track booleans. Omitted fields stay unchanged."
    )]
    Patch {
        #[arg(long)]
        scene: PathBuf,
        #[arg(long)]
        patch: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Apply an atomic array of semantic node patches.
    #[command(
        long_about = "Apply a JSON array of NodePatch objects as one validated transaction.",
        after_help = "Example:\n  [{\"id\":\"accent\",\"fill\":[0,200,255,255]}]\n\nEach object accepts the fields shown by 'rweave patch --help'."
    )]
    PatchBatch {
        #[arg(long)]
        scene: PathBuf,
        #[arg(long)]
        patches: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

#[allow(clippy::too_many_lines)]
fn run(cli: Cli) -> Result<(), String> {
    match cli.command {
        Command::Doctor { ffmpeg } => {
            let version_output = std::process::Command::new(&ffmpeg).arg("-version").output();
            let (available, version, libx264) = match version_output {
                Ok(output) if output.status.success() => {
                    let text = String::from_utf8_lossy(&output.stdout);
                    let version = text.lines().next().map(str::to_owned);
                    let encoders = std::process::Command::new(&ffmpeg)
                        .args(["-hide_banner", "-encoders"])
                        .output()
                        .is_ok_and(|encoders| {
                            String::from_utf8_lossy(&encoders.stdout).contains("libx264")
                        });
                    (true, version, encoders)
                }
                _ => (false, None, false),
            };
            print_json(&json!({
                "ffmpeg_available": available,
                "ffmpeg_version": version,
                "libx264_available": libx264,
                "ffmpeg": ffmpeg,
            }))
        }
        Command::SceneSchema => {
            let schema = schemars::schema_for!(Scene);
            let value = serde_json::to_value(schema).map_err(|error| error.to_string())?;
            print_json(&value)
        }
        Command::Inspect { scene } => {
            let scene = load_scene(&scene)?;
            print_json(&inspect_report(&scene)?)
        }
        Command::PlanEdit { previous, next } => {
            let previous = load_scene(&previous)?;
            let next = load_scene(&next)?;
            let plan = next
                .plan_dirty(&previous)
                .map_err(|error| error.to_string())?;
            print_json(&serde_json::to_value(plan).map_err(|error| error.to_string())?)
        }
        Command::RenderRaw { scene, output } => {
            let scene = load_scene(&scene)?;
            render_raw(&scene, &output)
        }
        Command::RenderCached { scene, cache_dir } => {
            let scene = load_scene(&scene)?;
            let cache = FrameCache::open(&cache_dir).map_err(|error| error.to_string())?;
            let summary = cache
                .render_program(&scene, |_, _, _| {})
                .map_err(|error| error.to_string())?;
            print_json(&json!({
                "total": summary.total,
                "hits": summary.hits,
                "misses": summary.misses,
                "cache_dir": cache_dir,
            }))
        }
        Command::ImportHtml {
            input,
            output,
            width,
            height,
            fps,
            duration_us,
            background,
        } => {
            let source = fs::read_to_string(&input)
                .map_err(|error| format!("cannot read {}: {error}", input.display()))?;
            let scene = import_html(
                &source,
                &ImportOptions {
                    width,
                    height,
                    background: parse_color(&background)
                        .map_err(|error| format!("invalid background: {error}"))?,
                    fps_numerator: fps,
                    fps_denominator: 1,
                    duration_us,
                },
            )
            .map_err(|error| format!("cannot import {}: {error}", input.display()))?;
            let json = serde_json::to_string_pretty(&scene).map_err(|error| error.to_string())?;
            fs::write(&output, format!("{json}\n"))
                .map_err(|error| format!("cannot write {}: {error}", output.display()))
        }
        Command::RenderHtml {
            input,
            output,
            width,
            height,
            fps,
            duration_us,
            background,
            ffmpeg,
            preset,
            crf,
            audio,
        } => {
            let source = fs::read_to_string(&input)
                .map_err(|error| format!("cannot read {}: {error}", input.display()))?;
            let scene = import_html(
                &source,
                &ImportOptions {
                    width,
                    height,
                    background: parse_color(&background)
                        .map_err(|error| format!("invalid background: {error}"))?,
                    fps_numerator: fps,
                    fps_denominator: 1,
                    duration_us,
                },
            )
            .map_err(|error| format!("cannot import {}: {error}", input.display()))?;
            let report = encode_scene(
                &scene,
                &output,
                &EncodeOptions {
                    ffmpeg,
                    preset: parse_preset(&preset)?,
                    crf,
                    audio,
                },
            )
            .map_err(|error| error.to_string())?;
            print_json(&json!({
                "frames": report.frames,
                "bytes": report.bytes,
                "elapsed_ms": report.elapsed_ms,
                "input": input,
                "output": output,
            }))
        }
        Command::Encode {
            scene,
            output,
            ffmpeg,
            preset,
            crf,
            audio,
        } => {
            let scene = load_scene(&scene)?;
            let preset = parse_preset(&preset)?;
            let report = encode_scene(
                &scene,
                &output,
                &EncodeOptions {
                    ffmpeg,
                    preset,
                    crf,
                    audio,
                },
            )
            .map_err(|error| error.to_string())?;
            print_json(&json!({
                "frames": report.frames,
                "bytes": report.bytes,
                "elapsed_ms": report.elapsed_ms,
                "output": output,
            }))
        }
        Command::Patch {
            scene,
            patch,
            output,
        } => {
            let scene = load_scene(&scene)?;
            let patch_source = fs::read_to_string(&patch)
                .map_err(|error| format!("cannot read {}: {error}", patch.display()))?;
            let patch: NodePatch = serde_json::from_str(&patch_source)
                .map_err(|error| format!("cannot parse {}: {error}", patch.display()))?;
            let receipt = apply_patch(&scene, &patch).map_err(|error| error.to_string())?;
            let json =
                serde_json::to_string_pretty(&receipt.scene).map_err(|error| error.to_string())?;
            fs::write(&output, format!("{json}\n"))
                .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
            let receipt = serde_json::to_string(&receipt).map_err(|error| error.to_string())?;
            println!("{receipt}");
            Ok(())
        }
        Command::PatchBatch {
            scene,
            patches,
            output,
        } => {
            let scene = load_scene(&scene)?;
            let source = fs::read_to_string(&patches)
                .map_err(|error| format!("cannot read {}: {error}", patches.display()))?;
            let patches: Vec<NodePatch> = serde_json::from_str(&source)
                .map_err(|error| format!("cannot parse {}: {error}", patches.display()))?;
            let receipt = apply_patches(&scene, &patches).map_err(|error| error.to_string())?;
            let json =
                serde_json::to_string_pretty(&receipt.scene).map_err(|error| error.to_string())?;
            fs::write(&output, format!("{json}\n"))
                .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
            let receipt = serde_json::to_string(&receipt).map_err(|error| error.to_string())?;
            println!("{receipt}");
            Ok(())
        }
    }
}

fn load_scene(path: &Path) -> Result<Scene, String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let scene: Scene = serde_json::from_str(&source)
        .map_err(|error| format!("cannot parse {}: {error}", path.display()))?;
    scene
        .validate()
        .map_err(|error| format!("invalid scene {}: {error}", path.display()))?;
    Ok(scene)
}

fn inspect_report(scene: &Scene) -> Result<Value, String> {
    let revision = scene.revision_id().map_err(|error| error.to_string())?;
    let mut capabilities = vec!["solid_fills"];
    if scene.nodes.iter().any(|node| node.opacity_track.is_some()) {
        capabilities.push("opacity_animations");
    }
    if scene.nodes.iter().any(|node| node.translate.is_some()) {
        capabilities.push("translation_animations");
    }
    let raw_bytes = u64::from(scene.canvas.width)
        .checked_mul(u64::from(scene.canvas.height))
        .and_then(|pixels| pixels.checked_mul(4))
        .and_then(|bytes| bytes.checked_mul(u64::from(scene.frame_count())))
        .ok_or_else(|| "raw program size overflows u64".to_owned())?;
    Ok(json!({
        "schema_version": scene.schema_version,
        "revision": revision,
        "canvas": scene.canvas,
        "rate": scene.rate,
        "duration_us": scene.duration.0,
        "frame_count": scene.frame_count(),
        "node_count": scene.nodes.len(),
        "estimated_raw_bytes": raw_bytes,
        "capabilities": capabilities,
    }))
}

fn render_raw(scene: &Scene, output: &Path) -> Result<(), String> {
    let file_name = output
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("output path has no file name: {}", output.display()))?;
    let temporary = output.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)
        .map_err(|error| format!("cannot create {}: {error}", temporary.display()))?;
    let result = write_raw(scene, file);
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    fs::rename(&temporary, output).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("cannot publish {}: {error}", output.display())
    })
}

fn write_raw(scene: &Scene, file: File) -> Result<(), String> {
    let mut writer = BufWriter::new(file);
    writer.write_all(RAW_MAGIC).map_err(io_error)?;
    for value in [
        scene.canvas.width,
        scene.canvas.height,
        scene.rate.numerator,
        scene.rate.denominator,
        scene.frame_count(),
        PIXEL_FORMAT_RGBA8,
    ] {
        writer.write_all(&value.to_le_bytes()).map_err(io_error)?;
    }
    for index in 0..scene.frame_count() {
        let frame = render_frame(scene, index).map_err(|error| error.to_string())?;
        writer.write_all(frame.pixels()).map_err(io_error)?;
    }
    writer.flush().map_err(io_error)
}

#[allow(clippy::needless_pass_by_value)]
fn io_error(error: std::io::Error) -> String {
    format!("I/O error: {error}")
}

fn print_json(value: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|error| error.to_string())?;
    println!("{text}");
    Ok(())
}

fn parse_preset(value: &str) -> Result<Preset, String> {
    match value {
        "ultrafast" => Ok(Preset::UltraFast),
        "superfast" => Ok(Preset::SuperFast),
        "veryfast" => Ok(Preset::VeryFast),
        "faster" => Ok(Preset::Faster),
        "fast" => Ok(Preset::Fast),
        "medium" => Ok(Preset::Medium),
        "slow" => Ok(Preset::Slow),
        "slower" => Ok(Preset::Slower),
        "veryslow" => Ok(Preset::VerySlow),
        _ => Err(format!("unknown preset: {value}")),
    }
}
