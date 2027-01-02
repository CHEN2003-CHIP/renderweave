#![allow(missing_docs)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use renderweave_encode::{
    EncodeError, EncodeOptions, encode_png_frames, encode_rgba_frames, encode_scene,
};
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

#[test]
fn streams_browser_png_frames_without_rgba_redecode() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("ffmpeg is not installed; PNG pipeline assertion skipped");
        return;
    }
    let destination = output("png-frames");
    let source = destination.with_extension("source.png");
    let generated = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=0x22c55e:s=16x16",
            "-frames:v",
            "1",
        ])
        .arg(&source)
        .status()
        .unwrap();
    assert!(generated.success());
    let png = fs::read(&source).unwrap();
    let report = encode_png_frames(
        16,
        16,
        10,
        1,
        3,
        &destination,
        &EncodeOptions::default(),
        |_| Ok(png.clone()),
    )
    .unwrap();
    assert_eq!(report.frames, 3);
    let decode = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&destination)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    let _ = fs::remove_file(&destination);
    let _ = fs::remove_file(&source);
    assert!(
        decode.status.success(),
        "{}",
        String::from_utf8_lossy(&decode.stderr)
    );
}

#[test]
fn optional_external_audio_is_muxed_as_aac() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("ffmpeg is not installed; audio mux assertion skipped");
        return;
    }
    let destination = output("audio");
    let wav = destination.with_extension("wav");
    let generated = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
        ])
        .arg(&wav)
        .status()
        .unwrap();
    assert!(generated.success());
    encode_scene(
        &scene(),
        &destination,
        &EncodeOptions {
            audio: Some(wav.clone()),
            ..EncodeOptions::default()
        },
    )
    .unwrap();
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_name",
            "-of",
            "csv=p=0",
        ])
        .arg(&destination)
        .output()
        .unwrap();
    let _ = fs::remove_file(&destination);
    let _ = fs::remove_file(&wav);
    assert!(
        probe.status.success(),
        "{}",
        String::from_utf8_lossy(&probe.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&probe.stdout).trim(), "aac");
}

#[test]
fn pipelined_frame_source_error_closes_ffmpeg_and_removes_temporary_output() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("ffmpeg is not installed; pipeline failure assertion skipped");
        return;
    }
    let destination = output("pipeline-error");
    let error = encode_rgba_frames(
        16,
        16,
        10,
        1,
        8,
        &destination,
        &EncodeOptions::default(),
        |index| {
            if index == 3 {
                Err(EncodeError::FrameSource(
                    "injected frame failure".to_owned(),
                ))
            } else {
                Ok(vec![u8::try_from(index).unwrap(); 16 * 16 * 4])
            }
        },
    )
    .unwrap_err();
    assert!(matches!(error, EncodeError::FrameSource(_)));
    assert!(!destination.exists());
}

#[test]
fn encoded_h264_declares_bt709_limited_color_contract() {
    let repository_ffmpeg = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe");
    let (ffmpeg, ffprobe) = if repository_ffmpeg.exists() {
        (
            repository_ffmpeg.clone(),
            repository_ffmpeg.with_file_name("ffprobe.exe"),
        )
    } else {
        (PathBuf::from("ffmpeg"), PathBuf::from("ffprobe"))
    };
    if Command::new(&ffprobe).arg("-version").output().is_err() {
        eprintln!("ffprobe is not installed; color metadata assertion skipped");
        return;
    }
    let options = EncodeOptions {
        ffmpeg,
        ..EncodeOptions::default()
    };
    let scene_output = output("color-scene");
    encode_scene(&scene(), &scene_output, &options).unwrap();
    let frame_output = output("color-frames");
    encode_rgba_frames(16, 16, 10, 1, 3, &frame_output, &options, |index| {
        Ok(vec![u8::try_from(40 + index * 30).unwrap(); 16 * 16 * 4])
    })
    .unwrap();
    for destination in [&scene_output, &frame_output] {
        let probe = Command::new(&ffprobe)
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=color_range,color_space,color_transfer,color_primaries",
                "-of",
                "default=noprint_wrappers=1",
            ])
            .arg(destination)
            .output()
            .unwrap();
        assert!(
            probe.status.success(),
            "{}",
            String::from_utf8_lossy(&probe.stderr)
        );
        let metadata = String::from_utf8_lossy(&probe.stdout);
        for field in [
            "color_range=tv",
            "color_space=bt709",
            "color_transfer=bt709",
            "color_primaries=bt709",
        ] {
            assert!(metadata.contains(field), "missing {field} in {metadata}");
        }
    }
    let _ = fs::remove_file(scene_output);
    let _ = fs::remove_file(frame_output);
}
