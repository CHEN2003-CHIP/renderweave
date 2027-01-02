#![allow(missing_docs)]

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use clap::{Parser, Subcommand, ValueEnum};
use renderweave_agent::{NodePatch, apply_patch, apply_patches};
use renderweave_cache::FrameCache;
use renderweave_chrome::{
    ChromeOptions, ChromeRenderer, ChromeVideoRequest, encode_chrome_video_with_resource_policy,
    plan_chrome_workers_live, probe_chrome, prune_chrome_cache,
};
use renderweave_encode::{EncodeOptions, Preset, encode_scene};
use renderweave_html::{ImportOptions, import_html, parse_color};
use renderweave_ir::Scene;
use renderweave_render::render_frame;
use renderweave_web::{
    ScriptedWebDocument, WebRenderOptions, WebVideoRequest, encode_scripted_web,
};
use serde_json::{Value, json};

const RAW_MAGIC: &[u8; 8] = b"RWFRAW01";
const PIXEL_FORMAT_RGBA8: u32 = 1;
const DOCTOR_REPORT_SCHEMA: &str = "renderweave.doctor.v1";

fn encoder_availability(output: &str) -> (bool, bool) {
    let has = |name: &str| {
        output
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(name))
    };
    (has("libx264"), has("aac"))
}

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

#[derive(Clone, Copy, Debug, ValueEnum)]
enum WebBackend {
    /// `RenderWeave`'s in-process Rust Web Runtime.
    Rust,
    /// Persistent Chrome executor for complex WebGL and browser compatibility.
    Chrome,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum ChromeCaptureModeArg {
    Auto,
    BeginFrame,
    Screenshot,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum ChromeStaticFrameModeArg {
    Auto,
    Off,
    Force,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum WorkerPolicyArg {
    Manual,
    EvidenceAuto,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect local encoder availability without failing on a missing dependency.
    Doctor {
        #[arg(long, default_value = "ffmpeg")]
        ffmpeg: PathBuf,
        /// Optional Chrome/headless-shell executable; otherwise discover a standard install.
        #[arg(long)]
        chrome: Option<PathBuf>,
        /// Launch the selected browser, seek a built-in page and verify a captured pixel.
        #[arg(long)]
        probe_chrome: bool,
        /// Disable Chromium's process sandbox for trusted CI or container pages.
        #[arg(long)]
        chrome_disable_sandbox: bool,
    },
    /// Install a pinned or channel-selected Chrome for Testing browser.
    InstallChrome {
        /// `stable`, `beta`, `dev`, `canary` or an exact four-part Chrome version.
        #[arg(long, default_value = "stable")]
        version: String,
        /// Browser installation root; defaults to the per-user `RenderWeave` browser cache.
        #[arg(long)]
        install_dir: Option<PathBuf>,
        /// Require this trusted SHA-256 for the downloaded archive.
        #[arg(long)]
        sha256: Option<String>,
        /// Install an already-downloaded official archive instead of using the network.
        #[arg(long)]
        archive: Option<PathBuf>,
    },
    /// Evict inactive Chrome PNG keys and old encoded segments to a byte budget.
    CachePrune {
        #[arg(long)]
        cache_dir: PathBuf,
        #[arg(long)]
        max_bytes: u64,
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
    /// Render one scripted Web/Three.js frame to a PNG preview.
    RenderWebPreview {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value_t = 1280)]
        width: u32,
        #[arg(long, default_value_t = 720)]
        height: u32,
        #[arg(long, default_value_t = 0.0)]
        time: f64,
        /// Execution backend for the page.
        #[arg(long, value_enum, default_value = "rust")]
        backend: WebBackend,
        /// Chrome or compatible Chromium executable; defaults to a standard installation.
        #[arg(long)]
        chrome: Option<PathBuf>,
        /// Disable Chromium's process sandbox for trusted CI or container pages.
        #[arg(long)]
        chrome_disable_sandbox: bool,
    },
    /// Render a scripted Web/Three.js page into an H.264 MP4.
    RenderWeb {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long, default_value_t = 1280)]
        width: u32,
        #[arg(long, default_value_t = 720)]
        height: u32,
        #[arg(long, default_value_t = 30)]
        fps: u32,
        #[arg(long, default_value_t = 30)]
        frames: u32,
        /// Independent Rust Web documents sampled concurrently.
        #[arg(long, default_value_t = 1)]
        workers: u32,
        #[arg(long, default_value = "ffmpeg")]
        ffmpeg: PathBuf,
        #[arg(long, default_value = "medium")]
        preset: String,
        #[arg(long, default_value_t = 18)]
        crf: u8,
        #[arg(long)]
        audio: Option<PathBuf>,
        /// Optional verified frame checkpoint directory for resumable runs.
        #[arg(long)]
        cache_dir: Option<PathBuf>,
        /// Chrome checkpoint byte budget; inactive older keys are evicted (0 disables eviction).
        #[arg(long, default_value_t = 32 * 1024 * 1024 * 1024)]
        cache_max_bytes: u64,
        /// Optional independently encoded/cached segment size (requires cache-dir).
        #[arg(long)]
        chunk_frames: Option<u32>,
        /// Concurrent segment encoders when `--chunk-frames` is used.
        #[arg(long, default_value_t = 1)]
        encode_workers: u32,
        /// Encode completed Chrome segments while later frames are still being captured.
        #[arg(long)]
        overlap_encode: bool,
        /// Chrome worker policy; evidence-auto selects only the measured 1/2-worker elbows.
        #[arg(long, value_enum, default_value = "manual")]
        worker_policy: WorkerPolicyArg,
        /// Memory budget used by evidence-auto planning, in MiB.
        #[arg(long, default_value_t = 2048)]
        memory_budget_mb: u64,
        /// Cooperative process-tree RSS ceiling for Chrome rendering, in MiB.
        #[arg(long)]
        max_rss_mb: Option<u64>,
        /// RSS high-water mark that temporarily reduces adaptive capture concurrency.
        #[arg(long)]
        rss_high_water_mb: Option<u64>,
        /// Optional complete-file JSON progress snapshot updated throughout the run.
        #[arg(long)]
        progress_file: Option<PathBuf>,
        /// Optional cancellation marker; creating this file stops the render cooperatively.
        #[arg(long)]
        cancel_file: Option<PathBuf>,
        /// Execution backend for the page.
        #[arg(long, value_enum, default_value = "rust")]
        backend: WebBackend,
        /// Chrome or compatible Chromium executable; defaults to a standard installation.
        #[arg(long)]
        chrome: Option<PathBuf>,
        /// Disable Chromium's process sandbox for trusted CI or container pages.
        #[arg(long)]
        chrome_disable_sandbox: bool,
        /// Launch one browser process per worker instead of sharing one browser across pages.
        #[arg(long)]
        chrome_separate_browsers: bool,
        /// Override Chrome frame capture protocol for controlled compatibility/benchmark runs.
        #[arg(long, value_enum, default_value = "auto")]
        chrome_capture_mode: ChromeCaptureModeArg,
        /// Reuse one PNG for an auto-detected static page, disable detection, or force reuse.
        #[arg(long, value_enum, default_value = "auto")]
        chrome_static_frame_mode: ChromeStaticFrameModeArg,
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
        Command::Doctor {
            ffmpeg,
            chrome,
            probe_chrome: run_chrome_probe,
            chrome_disable_sandbox,
        } => {
            let version_output = std::process::Command::new(&ffmpeg).arg("-version").output();
            let (available, version, libx264, aac) = match version_output {
                Ok(output) if output.status.success() => {
                    let text = String::from_utf8_lossy(&output.stdout);
                    let version = text.lines().next().map(str::to_owned);
                    let (libx264, aac) = std::process::Command::new(&ffmpeg)
                        .args(["-hide_banner", "-encoders"])
                        .output()
                        .map_or((false, false), |encoders| {
                            if !encoders.status.success() {
                                return (false, false);
                            }
                            let text = String::from_utf8_lossy(&encoders.stdout);
                            encoder_availability(&text)
                        });
                    (true, version, libx264, aac)
                }
                _ => (false, None, false, false),
            };
            let chrome_options = ChromeOptions {
                executable: chrome,
                disable_sandbox: chrome_disable_sandbox,
                ..ChromeOptions::default()
            };
            let chrome_availability = probe_chrome(&chrome_options);
            let render_probe = if run_chrome_probe {
                Some(chrome_render_probe(&chrome_options))
            } else {
                None
            };
            print_json(&json!({
                "report_schema": DOCTOR_REPORT_SCHEMA,
                "product": {
                    "name": "RenderWeave",
                    "binary": "rweave",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "target": {
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                },
                // These describe capabilities compiled into this binary. They are
                // intentionally narrower than full browser or HyperFrames support;
                // `unsupported` below is part of the machine-readable contract.
                "capabilities": {
                    "rendering": {
                        "dom_css": true,
                        "canvas_2d": true,
                        "webgl": true,
                        "glsl": true,
                        "deterministic_frame_sampling": true,
                        "svg_geometry_total_length": true,
                        "svg_stylesheet_presentation_properties": true,
                        "tiled_gradient_backgrounds": true,
                    },
                    "media": {
                        "offline_web_audio": true,
                        "offline_video_layers": true,
                    },
                    "network": {
                        "disabled_by_default": true,
                        "allowlisted_https_assets": true,
                        "pinned_asset_cache": true,
                        "tls_provider": "native-tls-platform-roots",
                        "configuration": [
                            "RW_NETWORK_ALLOW",
                            "RW_ASSET_CACHE_DIR",
                            "RW_NETWORK_REFRESH",
                        ],
                    },
                    "modules": {
                        "relative_es_modules": true,
                        "inline_import_maps": true,
                        "local_external_import_maps": true,
                        "exact_and_prefix_mappings": true,
                        "scoped_mappings": true,
                        "package_import_maps": true,
                        "dynamic_import": true,
                        "entry_and_dependency_integrity": true,
                        "integrity_algorithms": ["sha256", "sha384", "sha512"],
                    },
                    "outputs": {
                        "raw_rgba": true,
                        "png_preview": true,
                        "h264_mp4_ready": libx264,
                        "aac_audio_ready": aac,
                    },
                    "browser_execution": {
                        "chrome_backend": true,
                        "browser_provisioning": true,
                        "persistent_worker": true,
                        "bounded_worker_pool": true,
                        "shared_screenshot_worker_pool": true,
                        "shared_begin_frame_worker_pool": false,
                        "begin_frame_capture": true,
                        "progress_and_cancellation": true,
                        "verified_png_checkpoints": true,
                        "cross_process_checkpoint_lease": true,
                        "automatic_cache_eviction": true,
                        "segmented_checkpoint_cache": false,
                        "content_addressed_encoded_segments": true,
                    },
                },
                "unsupported": [
                    {
                        "id": "remote_mapped_bare_modules",
                        "reason": "remote module graphs do not resolve mapped bare specifiers",
                    },
                    {
                        "id": "bundled_chrome_binary",
                        "reason": "Chrome/headless-shell must be supplied by the caller under its own license",
                    },
                ],
                "ffmpeg_available": available,
                "ffmpeg_version": version,
                "libx264_available": libx264,
                "aac_available": aac,
                "ffmpeg": ffmpeg,
                "chrome": {
                    "available": chrome_availability.available,
                    "executable": chrome_availability.executable,
                    "version": chrome_availability.version,
                    "headless_shell": chrome_availability.headless_shell,
                    "expected_capture_mode": chrome_availability
                        .expected_capture_mode
                        .map(capture_mode_name),
                    "render_probe_performed": render_probe.is_some(),
                    "render_probe": render_probe,
                },
            }))
        }
        Command::InstallChrome {
            version,
            install_dir,
            sha256,
            archive,
        } => {
            let root = install_dir
                .map_or_else(renderweave_chrome::default_chrome_install_root, Ok)
                .map_err(|error| error.to_string())?;
            let report = if let Some(archive) = archive {
                renderweave_chrome::provision::install_chrome_from_archive(
                    &version,
                    &root,
                    &archive,
                    sha256.as_deref(),
                )
            } else {
                renderweave_chrome::provision::install_chrome(&version, &root, sha256.as_deref())
            }
            .map_err(|error| error.to_string())?;
            print_json(&json!({
                "schema": "renderweave.browser-install.v1",
                "version": report.version,
                "revision": report.revision,
                "platform": report.platform,
                "executable": report.executable,
                "install_dir": report.install_dir,
                "archive_url": report.archive_url,
                "archive_sha256": report.archive_sha256,
                "archive_bytes": report.archive_bytes,
                "reused": report.reused,
                "expected_sha256_verified": report.expected_sha256_verified,
            }))
        }
        Command::CachePrune {
            cache_dir,
            max_bytes,
        } => {
            let report =
                prune_chrome_cache(&cache_dir, max_bytes).map_err(|error| error.to_string())?;
            print_json(&json!({
                "schema": "renderweave.chrome-cache-prune.v1",
                "cache_dir": cache_dir,
                "max_bytes": max_bytes,
                "png_keys": report.png_keys,
                "png_bytes": report.png_bytes,
                "segment_keys": report.segment_keys,
                "segment_bytes": report.segment_bytes,
                "remaining_bytes": report.remaining_bytes,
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
        Command::RenderWebPreview {
            input,
            output,
            width,
            height,
            time,
            backend,
            chrome,
            chrome_disable_sandbox,
        } => {
            let started = Instant::now();
            match backend {
                WebBackend::Rust => {
                    let source = fs::read_to_string(&input)
                        .map_err(|error| format!("cannot read {}: {error}", input.display()))?;
                    let mut document = ScriptedWebDocument::new_with_base_dir(
                        &source,
                        WebRenderOptions { width, height },
                        input.parent(),
                    )
                    .map_err(|error| format!("cannot initialize {}: {error}", input.display()))?;
                    let frame = document
                        .sample_at_time(time)
                        .map_err(|error| format!("cannot render {}: {error}", input.display()))?;
                    image::save_buffer_with_format(
                        &output,
                        frame.pixels(),
                        frame.width(),
                        frame.height(),
                        image::ColorType::Rgba8,
                        image::ImageFormat::Png,
                    )
                    .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
                    let bytes = fs::metadata(&output)
                        .map_err(|error| format!("cannot inspect {}: {error}", output.display()))?
                        .len();
                    let elapsed_ms =
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                    let diagnostics = document.diagnostics();
                    let adapter_diagnostics = document.diagnostic_summary();
                    print_json(&json!({
                        "backend": "rust",
                        "width": frame.width(),
                        "height": frame.height(),
                        "time": time,
                        "bytes": bytes,
                        "elapsed_ms": elapsed_ms,
                        "pixel_hash_fnv64": format!("{:016x}", frame_hash(&frame)),
                        "input": input,
                        "output": output,
                        "diagnostics": diagnostics,
                        "adapter_diagnostics": adapter_diagnostics,
                    }))
                }
                WebBackend::Chrome => {
                    let options = ChromeOptions {
                        executable: chrome,
                        disable_sandbox: chrome_disable_sandbox,
                        ..ChromeOptions::default()
                    };
                    let mut renderer = ChromeRenderer::open(&input, width, height, &options)
                        .map_err(|error| error.to_string())?;
                    let frame = renderer
                        .capture_at_time(time)
                        .map_err(|error| error.to_string())?;
                    fs::write(&output, frame.png())
                        .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
                    let bytes = fs::metadata(&output)
                        .map_err(|error| format!("cannot inspect {}: {error}", output.display()))?
                        .len();
                    let elapsed_ms =
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                    let capture_timings = renderer.capture_timings();
                    let capture_mode = capture_mode_name(renderer.capture_mode());
                    print_json(&json!({
                        "backend": "chrome",
                        "capture_mode": capture_mode,
                        "width": frame.width(),
                        "height": frame.height(),
                        "time": time,
                        "bytes": bytes,
                        "elapsed_ms": elapsed_ms,
                        "seek_ms": capture_timings.seek_ms,
                        "screenshot_ms": capture_timings.screenshot_ms,
                        "decode_ms": capture_timings.decode_ms,
                        "captures": capture_timings.captures,
                        "screenshot_png_bytes": capture_timings.largest_png_bytes,
                        "pixel_hash_fnv64": format!("{:016x}", pixel_hash(frame.rgba())),
                        "input": input,
                        "output": output,
                        "diagnostics": renderer.diagnostics(),
                    }))
                }
            }
        }
        Command::RenderWeb {
            input,
            output,
            width,
            height,
            fps,
            frames,
            workers,
            ffmpeg,
            preset,
            crf,
            audio,
            cache_dir,
            cache_max_bytes,
            chunk_frames,
            encode_workers,
            overlap_encode,
            worker_policy,
            memory_budget_mb,
            max_rss_mb,
            rss_high_water_mb,
            progress_file,
            cancel_file,
            backend,
            chrome,
            chrome_disable_sandbox,
            chrome_separate_browsers,
            chrome_capture_mode,
            chrome_static_frame_mode,
        } => {
            if progress_file.as_ref().is_some_and(|path| path == &input)
                || cancel_file.as_ref().is_some_and(|path| path == &input)
            {
                return Err(
                    "progress-file and cancel-file must differ from the input path".to_owned(),
                );
            }
            let started = Instant::now();
            let encode_options = EncodeOptions {
                ffmpeg,
                preset: parse_preset(&preset)?,
                crf,
                audio,
            };
            match backend {
                WebBackend::Rust => {
                    if max_rss_mb.is_some() || rss_high_water_mb.is_some() {
                        return Err(
                            "--max-rss-mb and --rss-high-water-mb apply only to --backend chrome"
                                .to_owned(),
                        );
                    }
                    if overlap_encode {
                        return Err("--overlap-encode applies only to --backend chrome".to_owned());
                    }
                    if matches!(worker_policy, WorkerPolicyArg::EvidenceAuto) {
                        return Err(
                            "--worker-policy evidence-auto applies only to --backend chrome"
                                .to_owned(),
                        );
                    }
                    let source = fs::read_to_string(&input)
                        .map_err(|error| format!("cannot read {}: {error}", input.display()))?;
                    let report = encode_scripted_web(
                        WebVideoRequest {
                            source: &source,
                            width,
                            height,
                            fps,
                            frames,
                            workers,
                            cache_dir: cache_dir.as_deref(),
                            base_dir: input.parent(),
                            chunk_frames,
                            progress_file: progress_file.as_deref(),
                            cancel_file: cancel_file.as_deref(),
                        },
                        &output,
                        &encode_options,
                    )
                    .map_err(|error| error.to_string())?;
                    let elapsed_ms =
                        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                    print_json(&json!({
                        "backend": "rust",
                        "frames": report.encode.frames,
                        "width": width,
                        "height": height,
                        "fps": fps,
                        "workers": workers,
                        "bytes": report.encode.bytes,
                        "elapsed_ms": elapsed_ms,
                        "cache_hits": report.cache_hits,
                        "cache_misses": report.cache_misses,
                        "artifact_cache_hit": report.artifact_cache_hit,
                        "segments_reused": report.segments_reused,
                        "segments_created": report.segments_created,
                        "diagnostics": report.diagnostic_messages(),
                        "adapter_diagnostics": report.diagnostic_summary(),
                        "input": input,
                        "output": output,
                    }))
                }
                WebBackend::Chrome => {
                    if frames == 0 {
                        return Err("frame count must be positive".to_owned());
                    }
                    let options = ChromeOptions {
                        executable: chrome,
                        disable_sandbox: chrome_disable_sandbox,
                        shared_worker_browser: !chrome_separate_browsers,
                        capture_mode: chrome_capture_mode_value(chrome_capture_mode),
                        ..ChromeOptions::default()
                    };
                    let plan = matches!(worker_policy, WorkerPolicyArg::EvidenceAuto)
                        .then(|| plan_chrome_workers_live(frames, chunk_frames, memory_budget_mb));
                    let capture_workers = plan.map_or(workers, |value| value.capture_workers);
                    let segment_workers = plan.map_or(encode_workers, |value| value.encode_workers);
                    let selected_overlap =
                        overlap_encode || plan.is_some_and(|value| value.overlap_encode);
                    let max_rss_bytes = max_rss_mb.map(|mib| mib.saturating_mul(1024 * 1024));
                    let rss_high_water_bytes =
                        rss_high_water_mb.map(|mib| mib.saturating_mul(1024 * 1024));
                    let report = encode_chrome_video_with_resource_policy(
                        ChromeVideoRequest {
                            input: &input,
                            width,
                            height,
                            fps,
                            frames,
                            workers: capture_workers,
                            options: &options,
                            cache_dir: cache_dir.as_deref(),
                            cache_max_bytes,
                            chunk_frames,
                            encode_workers: segment_workers,
                            overlap_encode: selected_overlap,
                            progress_file: progress_file.as_deref(),
                            cancel_file: cancel_file.as_deref(),
                            static_frame_mode: chrome_static_frame_mode_value(
                                chrome_static_frame_mode,
                            ),
                        },
                        &output,
                        &encode_options,
                        max_rss_bytes,
                        rss_high_water_bytes,
                    )
                    .map_err(|error| error.to_string())?;
                    let mut receipt = json!({
                        "backend": "chrome",
                        "capture_mode": capture_mode_name(report.capture_mode),
                        "frames": report.encode.frames,
                        "width": width,
                        "height": height,
                        "fps": fps,
                        "workers": report.workers,
                        "workers_launched": report.workers_launched,
                        "browser_processes_launched": report.browser_processes_launched,
                        "shared_browser_pool": report.shared_browser_pool,
                        "worker_startups_ms": report.worker_startups_ms,
                        "bytes": report.encode.bytes,
                        "elapsed_ms": report.total_ms,
                        "encoder_elapsed_ms": report.encode.elapsed_ms,
                        "chrome_startup_ms": report.startup_ms,
                        "capture_wall_ms": report.capture_wall_ms,
                        "encode_phase_ms": report.encode_phase_ms,
                        "spooled_png_bytes": report.spooled_bytes,
                        "first_frame_capture_ms": report.first_frame_capture_ms,
                        "capture_ms": report.capture_ms,
                        "seek_ms": report.seek_ms,
                        "screenshot_ms": report.screenshot_ms,
                        "decode_ms": report.decode_ms,
                        "max_screenshot_ms": report.max_screenshot_ms,
                        "max_seek_ms": report.max_seek_ms,
                        "largest_screenshot_png_bytes": report.largest_png_bytes,
                        "total_screenshot_png_bytes": report.total_png_bytes,
                        "cache_hits": report.cache_hits,
                        "cache_misses": report.cache_misses,
                        "checkpoint_repairs": report.checkpoint_repairs,
                        "checkpoint_key": report.checkpoint_key,
                        "checkpoint_key_ms": report.checkpoint_key_ms,
                        "cache_evicted_keys": report.cache_evicted_keys,
                        "cache_evicted_bytes": report.cache_evicted_bytes,
                        "cache_remaining_bytes": report.cache_remaining_bytes,
                        "segments_reused": report.segments_reused,
                        "segments_created": report.segments_created,
                        "encode_workers": report.encode_workers,
                        "input": input,
                        "output": output,
                        "diagnostics": report.diagnostics,
                    });
                    receipt["static_frame_mode"] =
                        json!(static_frame_mode_name(report.static_frame_mode));
                    receipt["static_frames_eligible"] = json!(report.static_frames_eligible);
                    receipt["static_frame_reason"] = json!(report.static_frame_reason);
                    receipt["static_frames_reused"] = json!(report.static_frames_reused);
                    receipt["overlap_encode"] = json!(report.overlap_encode);
                    receipt["encode_work_ms"] = json!(report.encode_work_ms);
                    receipt["worker_plan"] = json!({
                        "policy": match worker_policy {
                            WorkerPolicyArg::Manual => "manual",
                            WorkerPolicyArg::EvidenceAuto => "evidence-auto",
                        },
                        "requested_memory_budget_mb": memory_budget_mb,
                        "effective_memory_budget_mb": plan.map_or(memory_budget_mb, |value| value.effective_memory_budget_mb),
                        "available_memory_bytes": plan.and_then(|value| value.available_memory_bytes),
                        "memory_source": plan.map_or("not_applicable", |value| value.memory_source),
                        "capture_workers": capture_workers,
                        "encode_workers": segment_workers,
                        "requested_overlap_encode": overlap_encode,
                        "selected_overlap_encode": selected_overlap,
                        "overlap_reason": plan.map(|value| value.overlap_reason),
                        "estimated_overlap_peak_rss_mib": plan.map(|value| value.estimated_overlap_peak_rss_mib),
                        "estimated_capture_rss_mib": plan.map(|value| value.estimated_capture_rss_mib),
                        "capture_reason": plan.map(|value| value.capture_reason),
                        "encode_reason": plan.map(|value| value.encode_reason),
                    });
                    receipt["peak_process_tree_rss_bytes"] =
                        json!(report.peak_process_tree_rss_bytes);
                    receipt["peak_process_tree_rss_mib"] = json!(
                        report
                            .peak_process_tree_rss_bytes
                            .map(|bytes| bytes.div_ceil(1024 * 1024))
                    );
                    receipt["peak_process_tree_process_count"] =
                        json!(report.peak_process_tree_process_count);
                    receipt["memory_samples"] = json!(report.memory_samples);
                    receipt["max_rss_bytes"] = json!(max_rss_bytes);
                    receipt["rss_limit_enforced"] = json!(max_rss_bytes.is_some());
                    receipt["rss_high_water_bytes"] = json!(report.rss_high_water_bytes);
                    receipt["rss_downshift_count"] = json!(report.rss_downshift_count);
                    receipt["rss_upshift_count"] = json!(report.rss_upshift_count);
                    receipt["minimum_active_capture_workers"] =
                        json!(report.minimum_active_capture_workers);
                    receipt["rss_encode_downshift_count"] =
                        json!(report.rss_encode_downshift_count);
                    receipt["rss_encode_upshift_count"] = json!(report.rss_encode_upshift_count);
                    receipt["minimum_active_encode_workers"] =
                        json!(report.minimum_active_encode_workers);
                    print_json(&receipt)
                }
            }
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

fn frame_hash(frame: &renderweave_web::WebFrame) -> u64 {
    pixel_hash(frame.pixels())
}

fn pixel_hash(pixels: &[u8]) -> u64 {
    pixels.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn chrome_render_probe(options: &ChromeOptions) -> Value {
    let path = std::env::temp_dir().join(format!(
        "renderweave-doctor-chrome-probe-{}.html",
        std::process::id()
    ));
    let html = r#"<!doctype html><html><body style="margin:0;background:#000"><div id="frame" style="position:fixed;inset:0;background:#000"></div><script>window.addEventListener('hf-seek', event => event.detail.waitUntil(new Promise(resolve => setTimeout(() => { document.getElementById('frame').style.background = 'rgb(34, 197, 94)'; resolve(); }, 5))));</script></body></html>"#;
    let started = Instant::now();
    let result = fs::write(&path, html)
        .map_err(|error| error.to_string())
        .and_then(|()| {
            ChromeRenderer::open(&path, 32, 24, options)
                .map_err(|error| error.to_string())
                .and_then(|mut renderer| {
                    let gpu_probe = r"(() => {
                        const canvas = document.createElement('canvas');
                        const gl = canvas.getContext('webgl2');
                        if (!gl) return { webgl2: false, vendor: null, renderer: null, software: null };
                        const debug = gl.getExtension('WEBGL_debug_renderer_info');
                        const vendor = debug ? gl.getParameter(debug.UNMASKED_VENDOR_WEBGL) : gl.getParameter(gl.VENDOR);
                        const adapter = debug ? gl.getParameter(debug.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER);
                        return { webgl2: true, vendor, renderer: adapter, software: /swiftshader|llvmpipe|softpipe|lavapipe|swrast|microsoft basic render driver|software/i.test(String(adapter)) };
                    })()";
                    renderer
                        .capture_at_time(0.25)
                        .map_err(|error| error.to_string())
                        .and_then(|frame| {
                            renderer
                                .evaluate_json(gpu_probe)
                                .map(|gpu| (renderer.capture_mode(), frame, gpu))
                                .map_err(|error| error.to_string())
                        })
                })
        });
    let _ = fs::remove_file(&path);
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    match result {
        Ok((mode, frame, gpu)) => {
            let pixel = frame.rgba().get(..4).unwrap_or_default();
            json!({
                "scope": "launch, async seek, capture pixel, WebGL2 context/adapter discovery; not a PBR quality or performance probe",
                "passed": pixel == [34, 197, 94, 255],
                "capture_mode": capture_mode_name(mode),
                "elapsed_ms": elapsed_ms,
                "pixel_rgba": pixel,
                "gpu": gpu,
                "error": Value::Null,
            })
        }
        Err(error) => json!({
            "scope": "launch, async seek, capture pixel, WebGL2 context/adapter discovery; not a PBR quality or performance probe",
            "passed": false,
            "capture_mode": Value::Null,
            "elapsed_ms": elapsed_ms,
            "pixel_rgba": Value::Null,
            "gpu": Value::Null,
            "error": error,
        }),
    }
}

fn capture_mode_name(mode: renderweave_chrome::ChromeCaptureMode) -> &'static str {
    match mode {
        renderweave_chrome::ChromeCaptureMode::BeginFrame => "begin_frame",
        renderweave_chrome::ChromeCaptureMode::Screenshot => "screenshot",
        renderweave_chrome::ChromeCaptureMode::Auto => "auto",
    }
}

fn chrome_capture_mode_value(mode: ChromeCaptureModeArg) -> renderweave_chrome::ChromeCaptureMode {
    match mode {
        ChromeCaptureModeArg::Auto => renderweave_chrome::ChromeCaptureMode::Auto,
        ChromeCaptureModeArg::BeginFrame => renderweave_chrome::ChromeCaptureMode::BeginFrame,
        ChromeCaptureModeArg::Screenshot => renderweave_chrome::ChromeCaptureMode::Screenshot,
    }
}

fn static_frame_mode_name(mode: renderweave_chrome::ChromeStaticFrameMode) -> &'static str {
    match mode {
        renderweave_chrome::ChromeStaticFrameMode::Auto => "auto",
        renderweave_chrome::ChromeStaticFrameMode::Off => "off",
        renderweave_chrome::ChromeStaticFrameMode::Force => "force",
    }
}

fn chrome_static_frame_mode_value(
    mode: ChromeStaticFrameModeArg,
) -> renderweave_chrome::ChromeStaticFrameMode {
    match mode {
        ChromeStaticFrameModeArg::Auto => renderweave_chrome::ChromeStaticFrameMode::Auto,
        ChromeStaticFrameModeArg::Off => renderweave_chrome::ChromeStaticFrameMode::Off,
        ChromeStaticFrameModeArg::Force => renderweave_chrome::ChromeStaticFrameMode::Force,
    }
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

#[cfg(test)]
mod tests {
    use super::encoder_availability;

    #[test]
    fn parses_ffmpeg_encoder_rows_by_name_column() {
        let output = "Encoders:\n V....D libx264   libx264 H.264 codec\n A....D aac   AAC\n";
        assert_eq!(encoder_availability(output), (true, true));
    }

    #[test]
    fn does_not_treat_descriptions_as_encoder_names() {
        let output = "Encoders:\n V....D mpeg4   mentions libx264 in description\n";
        assert_eq!(encoder_availability(output), (false, false));
    }
}
