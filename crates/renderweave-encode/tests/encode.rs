#![allow(missing_docs)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use renderweave_encode::{EncodeError, EncodeOptions, encode_scene};
use renderweave_ir::{Canvas, Easing, FrameRate, Node, Rect, Scene, TimeUs, TranslateTrack};

fn output(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "renderweave-encode-{label}-{}-{nonce}.mp4",
        std::process::id()
    ))
}

fn scene() -> Scene {
    let mut box_node = Node {
        id: "box".to_owned(),
        rect: Rect {
            x: 8.0,
            y: 24.0,
            width: 32.0,
            height: 16.0,
        },
        fill: [255, 120, 30, 255],
        opacity: 1.0,
        translate: Some(TranslateTrack {
            from: [0.0, 0.0],
            to: [16.0, 0.0],
            start: TimeUs(0),
            end: TimeUs(1_000_000),
            easing: Easing::Linear,
        }),
        opacity_track: None,
        text: None,
    };
    box_node.opacity = 1.0;
    Scene {
        schema_version: 1,
        canvas: Canvas {
            width: 64,
            height: 64,
            background: [8, 12, 24, 255],
        },
        rate: FrameRate::new(10, 1).unwrap(),
        duration: TimeUs(1_000_000),
        nodes: vec![box_node],
    }
}

#[test]
fn missing_ffmpeg_is_a_typed_error_without_leaving_output() {
    let destination = output("missing");
    let error = encode_scene(
        &scene(),
        &destination,
        &EncodeOptions {
            ffmpeg: "definitely-missing-renderweave-ffmpeg".into(),
            ..EncodeOptions::default()
        },
    )
    .unwrap_err();
    assert!(matches!(error, EncodeError::Spawn { .. }));
    assert!(!destination.exists());
}

#[test]
fn streams_frames_into_a_decodable_h264_mp4() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("ffmpeg is not installed; integration assertion skipped");
        return;
    }
    let destination = output("valid");
    let report = encode_scene(&scene(), &destination, &EncodeOptions::default()).unwrap();
    assert_eq!(report.frames, 10);
    assert!(report.bytes > 1_000);
    let bytes = fs::read(&destination).unwrap();
    assert_eq!(&bytes[4..8], b"ftyp");

    let decode = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&destination)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    let _ = fs::remove_file(&destination);
    assert!(
        decode.status.success(),
        "{}",
        String::from_utf8_lossy(&decode.stderr)
    );
}
