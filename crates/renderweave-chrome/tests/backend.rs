//! Real-browser integration coverage for the persistent Chrome executor.

use std::path::PathBuf;

use renderweave_chrome::{
    ChromeOptions, ChromeRenderer, ChromeStaticFrameMode, ChromeVideoRequest, encode_chrome_video,
};
use renderweave_encode::EncodeOptions;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web/chrome-backend-seek.html")
}

struct CleanupDirectory(PathBuf);

impl Drop for CleanupDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "requires a locally installed Chrome 159 or compatible Chromium"]
fn persistent_page_seeks_waits_for_page_work_and_preserves_diagnostics() {
    let mut renderer = ChromeRenderer::open(&fixture(), 32, 24, &ChromeOptions::default())
        .expect("installed Chrome should launch");
    let green = renderer.capture_at_time(0.25).unwrap();
    assert_eq!((green.width(), green.height()), (32, 24));
    assert_eq!(green.rgba().len(), 32 * 24 * 4);
    assert_eq!(green.rgba()[..4], [34, 197, 94, 255]);
    assert!(green.png().starts_with(b"\x89PNG\r\n\x1a\n"));

    let blue = renderer.capture_at_time(0.75).unwrap();
    assert_eq!(blue.rgba()[..4], [37, 99, 235, 255]);
    assert_ne!(green.rgba(), blue.rgba());

    let green_again = renderer.capture_at_time(0.25).unwrap();
    assert_eq!(green.rgba(), green_again.rgba());
    assert!(
        renderer
            .diagnostics()
            .iter()
            .any(|message| message.contains("chrome-backend-probe")),
        "page warning was not retained: {:?}",
        renderer.diagnostics()
    );
}

#[test]
#[ignore = "requires local Chrome and FFmpeg"]
fn parallel_workers_preserve_ordered_byte_identical_output() {
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_err()
    {
        return;
    }
    let options = ChromeOptions {
        executable: std::env::var_os("RW_CHROME_EXECUTABLE").map(Into::into),
        capture_mode: renderweave_chrome::ChromeCaptureMode::Screenshot,
        ..ChromeOptions::default()
    };
    let directory = std::env::temp_dir().join(format!(
        "renderweave-chrome-parallel-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let _cleanup = CleanupDirectory(directory.clone());
    let single = directory.join("single.mp4");
    let parallel = directory.join("parallel.mp4");
    for (workers, destination) in [(1, &single), (2, &parallel)] {
        let report = encode_chrome_video(
            ChromeVideoRequest {
                input: &fixture(),
                width: 32,
                height: 24,
                fps: 4,
                frames: 12,
                workers,
                options: &options,
                cache_dir: None,
                cache_max_bytes: 0,
                chunk_frames: None,
                encode_workers: 1,
                overlap_encode: false,
                progress_file: None,
                cancel_file: None,
                static_frame_mode: ChromeStaticFrameMode::Auto,
            },
            destination,
            &EncodeOptions::default(),
        )
        .unwrap();
        assert_eq!(report.workers, workers);
        assert_eq!(report.workers_launched, workers);
        assert_eq!(report.browser_processes_launched, 1);
        assert_eq!(report.shared_browser_pool, workers > 1);
        assert!(!report.static_frames_eligible);
        assert_eq!(report.static_frame_reason, "script_element_present");
        assert_eq!(report.static_frames_reused, 0);
    }
    let single_bytes = std::fs::read(&single).unwrap();
    let parallel_bytes = std::fs::read(&parallel).unwrap();
    assert_eq!(single_bytes, parallel_bytes);
}

#[test]
#[ignore = "requires local Chrome and FFmpeg"]
fn overlapped_segment_encoding_matches_capture_then_encode() {
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_err()
    {
        return;
    }
    let options = ChromeOptions {
        executable: std::env::var_os("RW_CHROME_EXECUTABLE").map(Into::into),
        capture_mode: renderweave_chrome::ChromeCaptureMode::Screenshot,
        ..ChromeOptions::default()
    };
    let directory =
        std::env::temp_dir().join(format!("renderweave-chrome-overlap-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let _cleanup = CleanupDirectory(directory.clone());
    let baseline_cache = directory.join("baseline-cache");
    let overlap_cache = directory.join("overlap-cache");
    let baseline = directory.join("baseline.mp4");
    let overlapped = directory.join("overlapped.mp4");
    for (overlap_encode, cache, destination) in [
        (false, &baseline_cache, &baseline),
        (true, &overlap_cache, &overlapped),
    ] {
        let report = encode_chrome_video(
            ChromeVideoRequest {
                input: &fixture(),
                width: 32,
                height: 24,
                fps: 4,
                frames: 12,
                workers: 2,
                options: &options,
                cache_dir: Some(cache),
                cache_max_bytes: 0,
                chunk_frames: Some(3),
                encode_workers: 2,
                overlap_encode,
                progress_file: None,
                cancel_file: None,
                static_frame_mode: ChromeStaticFrameMode::Off,
            },
            destination,
            &EncodeOptions::default(),
        )
        .unwrap();
        assert_eq!(report.overlap_encode, overlap_encode);
        // The fixture has two unique visual segments across four logical chunks. RC17
        // schedules each content key once; only the overlapping path counts the two
        // later duplicate chunks as observations of an already-scheduled result.
        assert_eq!(report.segments_created, 2);
        assert_eq!(report.segments_reused, if overlap_encode { 2 } else { 0 });
        assert_eq!(report.encode_work_ms > 0, overlap_encode);
    }
    assert_eq!(
        std::fs::read(&baseline).unwrap(),
        std::fs::read(&overlapped).unwrap()
    );
}

#[test]
#[ignore = "requires local Chrome and FFmpeg"]
fn chunked_encoding_schedules_identical_content_keys_once() {
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_err()
    {
        return;
    }
    let options = ChromeOptions {
        executable: std::env::var_os("RW_CHROME_EXECUTABLE").map(Into::into),
        capture_mode: renderweave_chrome::ChromeCaptureMode::Screenshot,
        ..ChromeOptions::default()
    };
    let directory = std::env::temp_dir().join(format!(
        "renderweave-chrome-identical-segments-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let _cleanup = CleanupDirectory(directory.clone());
    let input = directory.join("index.html");
    let progress = directory.join("progress.json");
    std::fs::write(
        &input,
        "<!doctype html><style>html,body{margin:0;width:16px;height:16px;background:#123456}</style>",
    )
    .unwrap();
    let output = directory.join("output.mp4");
    let report = encode_chrome_video(
        ChromeVideoRequest {
            input: &input,
            width: 16,
            height: 16,
            fps: 4,
            frames: 8,
            workers: 2,
            options: &options,
            cache_dir: Some(&directory.join("cache")),
            cache_max_bytes: 0,
            chunk_frames: Some(2),
            encode_workers: 2,
            overlap_encode: false,
            progress_file: Some(&progress),
            cancel_file: None,
            static_frame_mode: ChromeStaticFrameMode::Auto,
        },
        &output,
        &EncodeOptions::default(),
    )
    .unwrap();
    assert_eq!(report.segments_created, 1);
    assert!(report.static_frames_eligible);
    assert_eq!(report.static_frame_reason, "eligible_static_document");
    assert_eq!(report.static_frames_reused, 7);
    assert_eq!(report.workers_launched, 1);
    let snapshot: serde_json::Value =
        serde_json::from_slice(&std::fs::read(progress).unwrap()).unwrap();
    assert_eq!(snapshot["detail"]["static_frames_eligible"], true);
    assert_eq!(
        snapshot["detail"]["static_frame_reason"],
        "eligible_static_document"
    );
    assert_eq!(snapshot["detail"]["static_frames_reused"], 7);
    assert!(output.is_file());
}
