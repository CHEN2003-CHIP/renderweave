#![allow(missing_docs)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_rweave")
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/basic")
        .join(name)
}

fn output_path(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "renderweave-{label}-{}-{nonce}.bin",
        std::process::id()
    ))
}

#[test]
fn inspect_reports_a_content_addressed_program() {
    let output = Command::new(binary())
        .args(["inspect", fixture("scene.json").to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema_version"], 1);
    assert_eq!(report["canvas"]["width"], 160);
    assert_eq!(report["frame_count"], 10);
    assert_eq!(report["revision"].as_str().unwrap().len(), 64);
    assert_eq!(report["node_count"], 3);
    assert_eq!(report["capabilities"][0], "solid_fills");
    assert_eq!(report["capabilities"][2], "translation_animations");
}

#[test]
fn plan_edit_returns_a_stable_dirty_frame_contract() {
    let output = Command::new(binary())
        .args([
            "plan-edit",
            "--previous",
            fixture("scene.json").to_str().unwrap(),
            "--next",
            fixture("scene.edited.json").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["all_frames"], false);
    assert_eq!(
        report["frames"],
        serde_json::json!([0, 1, 2, 3, 4, 5, 6, 7, 8, 9])
    );
    assert_eq!(
        report["ranges"],
        serde_json::json!([{"start": 0, "end": 10}])
    );
}

#[test]
fn render_raw_writes_versioned_frames_and_exact_bytes() {
    let destination = output_path("frames");
    let output = Command::new(binary())
        .args([
            "render-raw",
            "--scene",
            fixture("scene.json").to_str().unwrap(),
            "--output",
            destination.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = fs::read(&destination).unwrap();
    let _ = fs::remove_file(&destination);
    assert_eq!(&bytes[..8], b"RWFRAW01");
    assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), 160);
    assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 100);
    assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 10);
    assert_eq!(u32::from_le_bytes(bytes[20..24].try_into().unwrap()), 1);
    assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 10);
    assert_eq!(u32::from_le_bytes(bytes[28..32].try_into().unwrap()), 1);
    assert_eq!(bytes.len(), 32 + 160 * 100 * 4 * 10);
    assert_eq!(&bytes[32..36], &[8, 12, 24, 255]);
    assert!(!destination.exists());
}

#[test]
fn invalid_input_is_reported_without_a_backtrace_or_panic() {
    let invalid = output_path("invalid");
    fs::write(&invalid, r#"{"schema_version":99}"#).unwrap();
    let output = Command::new(binary())
        .args(["inspect", invalid.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = fs::remove_file(&invalid);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error:"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn render_web_preview_writes_a_decodable_png_and_compact_receipt() {
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/ordinary.html");
    let destination = output_path("web-preview").with_extension("png");
    let output = Command::new(binary())
        .args([
            "render-web-preview",
            "--input",
            input.to_str().unwrap(),
            "--output",
            destination.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "100",
            "--time",
            "0.25",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(receipt["width"], 160);
    assert_eq!(receipt["height"], 100);
    assert_eq!(receipt["time"], 0.25);
    assert_eq!(receipt["pixel_hash_fnv64"].as_str().unwrap().len(), 16);
    assert!(receipt["bytes"].as_u64().unwrap() > 0);
    assert_eq!(
        receipt["adapter_diagnostics"]["schema"],
        "renderweave.web-diagnostics.v1"
    );
    assert_eq!(receipt["adapter_diagnostics"]["evaluated"], true);
    assert_eq!(
        receipt["adapter_diagnostics"]["requires_browser_fallback"],
        false
    );
    assert!(receipt["adapter_diagnostics"]["counts"].is_object());
    let decoded = image::open(&destination).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (160, 100));
    let _ = fs::remove_file(destination);
}

#[test]
fn render_web_streams_scripted_frames_to_mp4() {
    let ffmpeg = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe");
    if !ffmpeg.exists() {
        eprintln!("ffmpeg is not installed; render-web assertion skipped");
        return;
    }
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/ordinary.html");
    let destination = output_path("web-video").with_extension("mp4");
    let cache = output_path("web-video-cache");
    let run = || {
        Command::new(binary())
            .args([
                "render-web",
                "--input",
                input.to_str().unwrap(),
                "--output",
                destination.to_str().unwrap(),
                "--width",
                "64",
                "--height",
                "64",
                "--fps",
                "10",
                "--frames",
                "3",
                "--workers",
                "2",
                "--preset",
                "ultrafast",
                "--ffmpeg",
                ffmpeg.to_str().unwrap(),
                "--cache-dir",
                cache.to_str().unwrap(),
                "--chunk-frames",
                "2",
            ])
            .output()
            .unwrap()
    };
    let output = run();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(receipt["frames"], 3);
    assert_eq!(receipt["width"], 64);
    assert_eq!(receipt["fps"], 10);
    assert_eq!(receipt["workers"], 2);
    assert_eq!(receipt["cache_hits"], 0);
    assert_eq!(receipt["cache_misses"], 3);
    assert_eq!(receipt["artifact_cache_hit"], false);
    assert_eq!(receipt["segments_reused"], 0);
    assert_eq!(receipt["segments_created"], 2);
    assert_eq!(
        receipt["adapter_diagnostics"]["schema"],
        "renderweave.web-diagnostics.v1"
    );
    assert_eq!(receipt["adapter_diagnostics"]["evaluated"], true);
    assert_eq!(
        receipt["adapter_diagnostics"]["requires_browser_fallback"],
        false
    );
    assert_eq!(
        receipt["adapter_diagnostics"]["webgl_adapter"]["unclassified_glsl_draws"],
        0
    );
    assert_eq!(receipt["diagnostics"], serde_json::json!([]));
    let bytes = fs::read(&destination).unwrap();
    assert_eq!(&bytes[4..8], b"ftyp");
    let warm_output = run();
    assert!(
        warm_output.status.success(),
        "{}",
        String::from_utf8_lossy(&warm_output.stderr)
    );
    let warm_receipt: serde_json::Value = serde_json::from_slice(&warm_output.stdout).unwrap();
    assert_eq!(warm_receipt["artifact_cache_hit"], true);
    assert_eq!(warm_receipt["cache_hits"], 0);
    assert_eq!(warm_receipt["cache_misses"], 0);
    assert_eq!(warm_receipt["adapter_diagnostics"]["evaluated"], false);
    assert_eq!(warm_receipt["adapter_diagnostics"]["total_events"], 0);
    assert_eq!(fs::read(&destination).unwrap(), bytes);
    let decode = Command::new(&ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(&destination)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    let _ = fs::remove_file(destination);
    let _ = fs::remove_dir_all(cache);
    assert!(
        decode.status.success(),
        "{}",
        String::from_utf8_lossy(&decode.stderr)
    );
}

#[test]
#[allow(clippy::too_many_lines)]
fn render_web_writes_progress_and_honors_cancel_marker() {
    let ffmpeg = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe");
    if !ffmpeg.exists() {
        eprintln!("ffmpeg is not installed; render control assertion skipped");
        return;
    }
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/ordinary.html");
    let destination = output_path("web-progress").with_extension("mp4");
    let progress = output_path("web-progress-state").with_extension("json");
    let cache = output_path("web-progress-cache");
    let output = Command::new(binary())
        .args([
            "render-web",
            "--input",
            input.to_str().unwrap(),
            "--output",
            destination.to_str().unwrap(),
            "--width",
            "64",
            "--height",
            "64",
            "--fps",
            "10",
            "--frames",
            "6",
            "--workers",
            "2",
            "--preset",
            "ultrafast",
            "--ffmpeg",
            ffmpeg.to_str().unwrap(),
            "--cache-dir",
            cache.to_str().unwrap(),
            "--chunk-frames",
            "2",
            "--progress-file",
            progress.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let state: serde_json::Value = serde_json::from_slice(&fs::read(&progress).unwrap()).unwrap();
    assert_eq!(state["schema"], "renderweave.render-progress.v1");
    assert_eq!(state["state"], "completed");
    assert_eq!(state["phase"], "completed");
    assert_eq!(state["frames_total"], 6);
    assert_eq!(state["frames_ready"], 6);
    assert_eq!(state["bytes"], receipt["bytes"]);
    assert_eq!(state["segments_created"], 3);

    let cancelled_output = output_path("web-cancelled").with_extension("mp4");
    let cancelled_progress = output_path("web-cancelled-state").with_extension("json");
    let cancel = output_path("web-cancel-marker").with_extension("stop");
    fs::write(&cancel, "cancel").unwrap();
    let cancelled = Command::new(binary())
        .args([
            "render-web",
            "--input",
            input.to_str().unwrap(),
            "--output",
            cancelled_output.to_str().unwrap(),
            "--width",
            "64",
            "--height",
            "64",
            "--fps",
            "10",
            "--frames",
            "6",
            "--workers",
            "2",
            "--preset",
            "ultrafast",
            "--ffmpeg",
            ffmpeg.to_str().unwrap(),
            "--progress-file",
            cancelled_progress.to_str().unwrap(),
            "--cancel-file",
            cancel.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!cancelled.status.success());
    assert!(String::from_utf8_lossy(&cancelled.stderr).contains("render cancelled"));
    assert!(!cancelled_output.exists());
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(&cancelled_progress).unwrap()).unwrap();
    assert_eq!(state["state"], "cancelled");
    assert_eq!(state["phase"], "cancelled");
    assert_eq!(state["frames_ready"], 0);
    assert_eq!(state["error"], "render cancelled");

    let conflict_output = output_path("web-progress-conflict").with_extension("mp4");
    let conflict = Command::new(binary())
        .args([
            "render-web",
            "--input",
            input.to_str().unwrap(),
            "--output",
            conflict_output.to_str().unwrap(),
            "--width",
            "64",
            "--height",
            "64",
            "--fps",
            "10",
            "--frames",
            "1",
            "--preset",
            "ultrafast",
            "--ffmpeg",
            ffmpeg.to_str().unwrap(),
            "--progress-file",
            conflict_output.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("must differ from the output"));
    assert!(!conflict_output.exists());

    let _ = fs::remove_file(destination);
    let _ = fs::remove_file(progress);
    let _ = fs::remove_file(cancel);
    let _ = fs::remove_file(cancelled_progress);
    let _ = fs::remove_dir_all(cache);
}

#[test]
fn render_web_overlaps_uncached_webaudio_with_frame_producers() {
    let ffmpeg = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe");
    if !ffmpeg.exists() {
        eprintln!("ffmpeg is not installed; overlapping render-web assertion skipped");
        return;
    }
    let input = output_path("web-audio-overlap-input").with_extension("html");
    fs::write(
        &input,
        r#"<!doctype html><html><body style="margin:0"><canvas id="stage" width="64" height="64"></canvas><script>
        const canvas = document.getElementById('stage'), paint = canvas.getContext('2d');
        const audio = new AudioContext({sampleRate:48000}), oscillator = audio.createOscillator(), gain = audio.createGain();
        oscillator.frequency.value = 440; gain.gain.value = .1; oscillator.connect(gain); gain.connect(audio.destination); oscillator.start(0);
        globalThis.__rw_set_time = seconds => { paint.fillStyle = '#07111f'; paint.fillRect(0, 0, 64, 64); paint.fillStyle = '#6ee7f9'; paint.fillRect(8 + seconds * 30, 20, 16, 24); };
        </script></body></html>"#,
    )
    .unwrap();
    let run = |workers: u32, label: &str| {
        let destination = output_path(label).with_extension("mp4");
        let output = Command::new(binary())
            .args([
                "render-web",
                "--input",
                input.to_str().unwrap(),
                "--output",
                destination.to_str().unwrap(),
                "--width",
                "64",
                "--height",
                "64",
                "--fps",
                "12",
                "--frames",
                "4",
                "--workers",
                &workers.to_string(),
                "--preset",
                "ultrafast",
                "--ffmpeg",
                ffmpeg.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let receipt: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(receipt["workers"], workers);
        assert_eq!(receipt["cache_hits"], 0);
        assert_eq!(receipt["artifact_cache_hit"], false);
        let bytes = fs::read(&destination).unwrap();
        (destination, bytes)
    };
    let (single, single_bytes) = run(1, "web-audio-overlap-single");
    let (dual, dual_bytes) = run(2, "web-audio-overlap-dual");
    assert_eq!(&single_bytes[4..8], b"ftyp");
    assert_eq!(single_bytes, dual_bytes);
    for output in [&single, &dual] {
        let decoded = Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(output)
            .args(["-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-"])
            .output()
            .unwrap();
        assert!(
            decoded.status.success(),
            "{}",
            String::from_utf8_lossy(&decoded.stderr)
        );
    }
    let _ = fs::remove_file(input);
    let _ = fs::remove_file(single);
    let _ = fs::remove_file(dual);
}

#[test]
fn render_web_preserves_canvas_readback_dependent_audio_probe() {
    let ffmpeg = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe");
    if !ffmpeg.exists() {
        eprintln!("ffmpeg is not installed; audio probe readback assertion skipped");
        return;
    }
    let input = output_path("web-audio-readback-input").with_extension("html");
    fs::write(
        &input,
        r#"<!doctype html><html><body style="margin:0"><canvas id="stage" width="8" height="8"></canvas><script>
        const canvas = document.getElementById('stage'), paint = canvas.getContext('2d');
        const audio = new AudioContext({sampleRate:48000}), oscillator = audio.createOscillator(), gain = audio.createGain();
        oscillator.frequency.value = 440; gain.gain.value = 0; oscillator.connect(gain); gain.connect(audio.destination); oscillator.start(0);
        const readPixel = paint['get' + 'ImageData'];
        globalThis.__rw_set_time = () => { paint.fillStyle = '#ff0000'; paint.fillRect(0, 0, 8, 8); gain.gain.value = readPixel.call(paint, 0, 0, 1, 1).data[0] > 128 ? .25 : 0; };
        </script></body></html>"#,
    )
    .unwrap();
    let destination = output_path("web-audio-readback").with_extension("mp4");
    let output = Command::new(binary())
        .args([
            "render-web",
            "--input",
            input.to_str().unwrap(),
            "--output",
            destination.to_str().unwrap(),
            "--width",
            "64",
            "--height",
            "64",
            "--fps",
            "12",
            "--frames",
            "4",
            "--workers",
            "1",
            "--preset",
            "ultrafast",
            "--ffmpeg",
            ffmpeg.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let decoded = Command::new(&ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(&destination)
        .args([
            "-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(
        decoded.status.success(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    let samples = decoded
        .stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect::<Vec<_>>();
    assert!(samples.len() >= 16_000);
    let sample_count = f64::from(u32::try_from(samples.len()).unwrap());
    let rms = (samples
        .iter()
        .map(|sample| f64::from(*sample).powi(2))
        .sum::<f64>()
        / sample_count)
        .sqrt();
    assert!(
        rms > 0.1,
        "readback-dependent audio was suppressed: RMS {rms}"
    );
    let _ = fs::remove_file(input);
    let _ = fs::remove_file(destination);
}

#[test]
fn render_cached_reports_cold_misses_then_complete_hits() {
    let cache = output_path("cache-dir");
    let run = || {
        Command::new(binary())
            .args([
                "render-cached",
                "--scene",
                fixture("scene.json").to_str().unwrap(),
                "--cache-dir",
                cache.to_str().unwrap(),
            ])
            .output()
            .unwrap()
    };
    let cold = run();
    assert!(
        cold.status.success(),
        "{}",
        String::from_utf8_lossy(&cold.stderr)
    );
    let cold: serde_json::Value = serde_json::from_slice(&cold.stdout).unwrap();
    assert_eq!(cold["total"], 10);
    assert!(cold["misses"].as_u64().unwrap() > 0);

    let warm = run();
    assert!(warm.status.success());
    let warm: serde_json::Value = serde_json::from_slice(&warm.stdout).unwrap();
    assert_eq!(warm["hits"], 10);
    assert_eq!(warm["misses"], 0);
    let _ = fs::remove_dir_all(&cache);
}

#[test]
fn scene_schema_exposes_the_machine_readable_contract() {
    let output = Command::new(binary()).arg("scene-schema").output().unwrap();
    assert!(output.status.success());
    let schema: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(schema["title"], "Scene");
    assert!(schema["properties"].get("nodes").is_some());
    assert!(schema["properties"].get("duration").is_some());
    assert!(
        schema["required"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("canvas"))
    );
}

#[test]
fn checked_in_scene_schema_matches_generated_contract() {
    let generated = Command::new(binary()).arg("scene-schema").output().unwrap();
    assert!(generated.status.success());
    let generated: serde_json::Value = serde_json::from_slice(&generated.stdout).unwrap();
    let checked_in_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/scene.schema.json");
    let checked_in: serde_json::Value =
        serde_json::from_slice(&fs::read(checked_in_path).unwrap()).unwrap();
    assert_eq!(checked_in, generated);
}

#[test]
fn render_html_rejects_unsupported_markup_before_starting_encoder() {
    let source = output_path("unsupported.html");
    fs::write(
        &source,
        "<style>.x{color:red}</style><div class=\"x\">x</div>",
    )
    .unwrap();
    let destination = output_path("unsupported.mp4");
    let output = Command::new(binary())
        .args([
            "render-html",
            "--input",
            source.to_str().unwrap(),
            "--output",
            destination.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let _ = fs::remove_file(&source);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot import"));
    assert!(!destination.exists());
}

#[test]
fn doctor_reports_a_missing_ffmpeg_as_json_without_panicking() {
    let output = Command::new(binary())
        .args([
            "doctor",
            "--ffmpeg",
            "renderweave-no-such-ffmpeg",
            "--chrome",
            "renderweave-no-such-chrome",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["report_schema"], "renderweave.doctor.v1");
    assert_eq!(report["product"]["name"], "RenderWeave");
    assert_eq!(report["product"]["binary"], "rweave");
    assert_eq!(report["product"]["version"], env!("CARGO_PKG_VERSION"));
    assert_ne!(report["target"]["os"].as_str().unwrap(), "");
    assert_ne!(report["target"]["arch"].as_str().unwrap(), "");
    assert_eq!(report["capabilities"]["rendering"]["canvas_2d"], true);
    assert_eq!(report["capabilities"]["modules"]["scoped_mappings"], true);
    assert_eq!(
        report["capabilities"]["rendering"]["svg_geometry_total_length"],
        true
    );
    assert_eq!(
        report["capabilities"]["rendering"]["svg_stylesheet_presentation_properties"],
        true
    );
    assert_eq!(
        report["capabilities"]["rendering"]["tiled_gradient_backgrounds"],
        true
    );
    assert_eq!(
        report["capabilities"]["network"]["allowlisted_https_assets"],
        true
    );
    assert_eq!(
        report["capabilities"]["network"]["tls_provider"],
        "native-tls-platform-roots"
    );
    assert_eq!(
        report["capabilities"]["modules"]["package_import_maps"],
        true
    );
    assert_eq!(
        report["capabilities"]["modules"]["integrity_algorithms"],
        serde_json::json!(["sha256", "sha384", "sha512"])
    );
    let unsupported = report["unsupported"].as_array().unwrap();
    assert!(
        unsupported
            .iter()
            .any(|item| item["id"] == "remote_mapped_bare_modules")
    );
    assert!(!unsupported.iter().any(|item| item["id"] == "package_maps"));
    assert_eq!(report["ffmpeg_available"], false);
    assert!(report["ffmpeg_version"].is_null());
    assert_eq!(report["capabilities"]["outputs"]["h264_mp4_ready"], false);
    assert_eq!(report["capabilities"]["outputs"]["aac_audio_ready"], false);
    assert_eq!(report["aac_available"], false);
    assert_eq!(report["chrome"]["available"], false);
    assert!(report["chrome"]["version"].is_null());
    assert_eq!(report["chrome"]["render_probe_performed"], false);
    assert!(report["chrome"]["render_probe"].is_null());
    assert_eq!(
        report["capabilities"]["browser_execution"]["bounded_worker_pool"],
        true
    );
    assert_eq!(
        report["capabilities"]["browser_execution"]["browser_provisioning"],
        true
    );
    assert!(
        !unsupported
            .iter()
            .any(|item| item["id"] == "chrome_chunk_frames")
    );
    assert_eq!(
        report["capabilities"]["browser_execution"]["content_addressed_encoded_segments"],
        true
    );
}

#[test]
fn import_html_emits_a_native_scene_that_can_be_rendered() {
    let destination = output_path("scene.json");
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/html/poster.html");
    let output = Command::new(binary())
        .args([
            "import-html",
            "--input",
            input.to_str().unwrap(),
            "--output",
            destination.to_str().unwrap(),
            "--width",
            "160",
            "--height",
            "100",
            "--fps",
            "10",
            "--duration-us",
            "1000000",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let scene: serde_json::Value =
        serde_json::from_slice(&fs::read(&destination).unwrap()).unwrap();
    let _ = fs::remove_file(&destination);
    assert_eq!(scene["canvas"]["width"], 160);
    assert_eq!(scene["nodes"][0]["id"], "card");
    assert_eq!(
        scene["nodes"][1]["fill"],
        serde_json::json!([255, 180, 60, 255])
    );
    assert_eq!(scene["nodes"][1]["rect"]["x"], 30.0);
}
