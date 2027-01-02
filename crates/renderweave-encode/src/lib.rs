//! Streaming video encoder boundary.

use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use renderweave_ir::{Scene, SceneError};
use renderweave_render::{RenderError, RgbaFrame, render_into};
use thiserror::Error;

const RGB_TO_BT709_TV_FILTER: &str =
    "format=gbrp,scale=out_color_matrix=bt709:out_range=tv:flags=bilinear+accurate_rnd";

/// H.264 speed/compression preset.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Preset {
    /// Fastest preset.
    UltraFast,
    /// Very fast preset.
    SuperFast,
    /// Fast preset with moderate size.
    VeryFast,
    /// Faster preset.
    Faster,
    /// Fast preset.
    Fast,
    /// Balanced default.
    #[default]
    Medium,
    /// Slower, smaller output.
    Slow,
    /// Much slower, smaller output.
    Slower,
    /// Slowest preset.
    VerySlow,
}

impl Preset {
    /// Stable `FFmpeg` preset name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UltraFast => "ultrafast",
            Self::SuperFast => "superfast",
            Self::VeryFast => "veryfast",
            Self::Faster => "faster",
            Self::Fast => "fast",
            Self::Medium => "medium",
            Self::Slow => "slow",
            Self::Slower => "slower",
            Self::VerySlow => "veryslow",
        }
    }
}

/// Encoding backend and quality settings.
#[derive(Clone, Debug)]
pub struct EncodeOptions {
    /// `FFmpeg` executable name or absolute path.
    pub ffmpeg: PathBuf,
    /// H.264 speed/compression preset.
    pub preset: Preset,
    /// Constant rate factor from 0 (lossless) through 51 (smallest).
    pub crf: u8,
    /// Optional external audio file muxed as AAC and trimmed to the video duration.
    pub audio: Option<PathBuf>,
}

impl Default for EncodeOptions {
    fn default() -> Self {
        Self {
            ffmpeg: PathBuf::from("ffmpeg"),
            preset: Preset::Medium,
            crf: 18,
            audio: None,
        }
    }
}

/// Successful encoding evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EncodeReport {
    /// Frames streamed to the encoder.
    pub frames: u32,
    /// Final MP4 size in bytes.
    pub bytes: u64,
    /// Wall-clock duration of the complete encode.
    pub elapsed_ms: u64,
}

/// Encoder validation, process or filesystem failure.
#[derive(Debug, Error)]
pub enum EncodeError {
    /// Output path must use the `.mp4` extension.
    #[error("output path must end in .mp4: {0}")]
    InvalidOutput(PathBuf),
    /// H.264 yuv420p requires even canvas edges.
    #[error("H.264 yuv420p requires even dimensions, got {width}x{height}")]
    OddDimensions {
        /// Scene canvas width.
        width: u32,
        /// Scene canvas height.
        height: u32,
    },
    /// CRF was outside the H.264 range.
    #[error("CRF must be within 0..=51, got {0}")]
    InvalidCrf(u8),
    /// The `FFmpeg` process could not be started.
    #[error("cannot start FFmpeg at {program}: {source}")]
    Spawn {
        /// Executable that was attempted.
        program: PathBuf,
        /// Operating-system launch error.
        #[source]
        source: std::io::Error,
    },
    /// Writing raw frames to `FFmpeg` failed.
    #[error("cannot write frames to FFmpeg: {0}")]
    FramePipe(#[source] std::io::Error),
    /// `FFmpeg` exited unsuccessfully.
    #[error("FFmpeg failed ({status}): {stderr}")]
    FfmpegFailed {
        /// Process exit status.
        status: std::process::ExitStatus,
        /// Captured standard error.
        stderr: String,
    },
    /// Waiting for `FFmpeg` failed.
    #[error("cannot wait for FFmpeg: {0}")]
    Wait(#[source] std::io::Error),
    /// Publishing or inspecting the encoded file failed.
    #[error("{action} {path}: {source}")]
    OutputIo {
        /// Operation being attempted.
        action: &'static str,
        /// File involved.
        path: PathBuf,
        /// Operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// The scene could not be sampled.
    #[error(transparent)]
    Scene(#[from] SceneError),
    /// A frame could not be rendered.
    #[error(transparent)]
    Render(#[from] RenderError),
    /// A caller-supplied frame source failed.
    #[error("frame source failed: {0}")]
    FrameSource(String),
    /// The caller cooperatively cancelled the render before publication.
    #[error("render cancelled")]
    Cancelled,
    /// Frame count must be positive.
    #[error("frame count must be positive")]
    InvalidFrameCount,
    /// A caller-supplied frame did not match the declared RGBA size.
    #[error("frame has {actual} bytes, expected {expected}")]
    InvalidFrameLength {
        /// Required tight RGBA byte count.
        expected: usize,
        /// Actual frame byte count.
        actual: usize,
    },
    /// A caller-supplied browser frame was not a valid PNG for the declared viewport.
    #[error("frame {index} is not a valid {width}x{height} PNG frame: {reason}")]
    InvalidPngFrame {
        /// Zero-based frame index in the ordered stream.
        index: u32,
        /// Declared viewport width.
        width: u32,
        /// Declared viewport height.
        height: u32,
        /// Cheap structural validation failure before the frame enters `FFmpeg`.
        reason: &'static str,
    },
}

#[derive(Clone, Copy)]
enum FrameInput {
    Rgba,
    Png,
}

/// Streams native frames directly into an `FFmpeg` process and atomically publishes MP4.
#[allow(clippy::too_many_lines)]
pub fn encode_scene(
    scene: &Scene,
    destination: &Path,
    options: &EncodeOptions,
) -> Result<EncodeReport, EncodeError> {
    scene.validate()?;
    if destination
        .extension()
        .and_then(|value| value.to_str())
        .is_none_or(|value| !value.eq_ignore_ascii_case("mp4"))
    {
        return Err(EncodeError::InvalidOutput(destination.to_owned()));
    }
    if !scene.canvas.width.is_multiple_of(2) || !scene.canvas.height.is_multiple_of(2) {
        return Err(EncodeError::OddDimensions {
            width: scene.canvas.width,
            height: scene.canvas.height,
        });
    }
    if options.crf > 51 {
        return Err(EncodeError::InvalidCrf(options.crf));
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = destination
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| EncodeError::InvalidOutput(destination.to_owned()))?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = parent.join(format!(".{name}.{}.{nonce}.tmp.mp4", std::process::id()));
    let started = Instant::now();
    let mut command = Command::new(&options.ffmpeg);
    command
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "rawvideo", "-pix_fmt", "rgba"])
        .args([
            "-video_size",
            &format!("{}x{}", scene.canvas.width, scene.canvas.height),
        ])
        .args([
            "-framerate",
            &format!("{}/{}", scene.rate.numerator, scene.rate.denominator),
        ])
        .args(["-i", "pipe:0"]);
    if let Some(audio) = &options.audio {
        command.arg("-i").arg(audio).args([
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-c:a",
            "aac",
            "-shortest",
        ]);
    } else {
        command.arg("-an");
    }
    command
        .args([
            "-vf",
            RGB_TO_BT709_TV_FILTER,
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-color_range",
            "tv",
        ])
        .args(["-c:v", "libx264"])
        .args([
            "-preset",
            options.preset.as_str(),
            "-crf",
            &options.crf.to_string(),
        ])
        .args([
            "-x264-params",
            "colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv",
        ])
        .args([
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ])
        .arg(&temporary)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|source| EncodeError::Spawn {
        program: options.ffmpeg.clone(),
        source,
    })?;
    let byte_count =
        usize::try_from(scene.canvas.width * scene.canvas.height * 4).map_err(|_| {
            EncodeError::OddDimensions {
                width: scene.canvas.width,
                height: scene.canvas.height,
            }
        })?;
    let mut frame = RgbaFrame::new(scene.canvas.width, scene.canvas.height, vec![0; byte_count])?;
    let mut pipe_error = None;
    let mut render_error = None;
    {
        let Some(stdin) = child.stdin.as_mut() else {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&temporary);
            return Err(EncodeError::FramePipe(std::io::Error::other(
                "FFmpeg stdin pipe was unavailable",
            )));
        };
        for index in 0..scene.frame_count() {
            if let Err(error) = render_into(scene, index, &mut frame) {
                render_error = Some(error);
                break;
            }
            if let Err(error) = stdin.write_all(frame.pixels()) {
                pipe_error = Some(error);
                break;
            }
        }
    }
    drop(child.stdin.take());
    let output = child.wait_with_output().map_err(|source| {
        let _ = fs::remove_file(&temporary);
        EncodeError::Wait(source)
    })?;
    if let Some(source) = pipe_error {
        let _ = fs::remove_file(&temporary);
        return Err(EncodeError::FramePipe(source));
    }
    if let Some(error) = render_error {
        let _ = fs::remove_file(&temporary);
        return Err(EncodeError::Render(error));
    }
    if !output.status.success() {
        let _ = fs::remove_file(&temporary);
        return Err(EncodeError::FfmpegFailed {
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    let bytes = fs::metadata(&temporary)
        .map_err(|source| EncodeError::OutputIo {
            action: "inspect",
            path: temporary.clone(),
            source,
        })?
        .len();
    if destination.exists() {
        fs::remove_file(destination).map_err(|source| EncodeError::OutputIo {
            action: "replace",
            path: destination.to_owned(),
            source,
        })?;
    }
    fs::rename(&temporary, destination).map_err(|source| {
        let _ = fs::remove_file(&temporary);
        EncodeError::OutputIo {
            action: "publish",
            path: destination.to_owned(),
            source,
        }
    })?;
    Ok(EncodeReport {
        frames: scene.frame_count(),
        bytes,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

/// Streams caller-supplied RGBA8 frames into H.264 MP4 and publishes atomically.
///
/// The callback is evaluated in strictly increasing frame order after `FFmpeg` has started.
/// Any callback, pipe, encoder or filesystem failure removes the temporary output.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn encode_rgba_frames<F>(
    width: u32,
    height: u32,
    fps_numerator: u32,
    fps_denominator: u32,
    frame_count: u32,
    destination: &Path,
    options: &EncodeOptions,
    frame_source: F,
) -> Result<EncodeReport, EncodeError>
where
    F: FnMut(u32) -> Result<Vec<u8>, EncodeError>,
{
    let expected = usize::try_from(width)
        .ok()
        .and_then(|width| {
            usize::try_from(height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| EncodeError::FrameSource("frame dimensions overflow memory".to_owned()))?;
    encode_frames(
        width,
        height,
        fps_numerator,
        fps_denominator,
        frame_count,
        destination,
        options,
        FrameInput::Rgba,
        frame_source,
        |_, frame| {
            if frame.len() == expected {
                Ok(())
            } else {
                Err(EncodeError::InvalidFrameLength {
                    expected,
                    actual: frame.len(),
                })
            }
        },
    )
}

/// Streams browser-encoded PNG frames into H.264 MP4 without decoding them in Rust.
///
/// Each payload must contain a PNG signature and IHDR dimensions matching the declared
/// viewport. `FFmpeg` performs the full image decode and color conversion in its native
/// codec path. The callback and its frames remain bounded by the same two-frame channel as
/// raw RGBA streaming.
#[allow(clippy::too_many_arguments)]
pub fn encode_png_frames<F>(
    width: u32,
    height: u32,
    fps_numerator: u32,
    fps_denominator: u32,
    frame_count: u32,
    destination: &Path,
    options: &EncodeOptions,
    frame_source: F,
) -> Result<EncodeReport, EncodeError>
where
    F: FnMut(u32) -> Result<Vec<u8>, EncodeError>,
{
    encode_frames(
        width,
        height,
        fps_numerator,
        fps_denominator,
        frame_count,
        destination,
        options,
        FrameInput::Png,
        frame_source,
        |index, frame| validate_png_frame(index, width, height, frame),
    )
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn encode_frames<F, V>(
    width: u32,
    height: u32,
    fps_numerator: u32,
    fps_denominator: u32,
    frame_count: u32,
    destination: &Path,
    options: &EncodeOptions,
    input: FrameInput,
    mut frame_source: F,
    mut validate: V,
) -> Result<EncodeReport, EncodeError>
where
    F: FnMut(u32) -> Result<Vec<u8>, EncodeError>,
    V: FnMut(u32, &[u8]) -> Result<(), EncodeError>,
{
    if destination
        .extension()
        .and_then(|value| value.to_str())
        .is_none_or(|value| !value.eq_ignore_ascii_case("mp4"))
    {
        return Err(EncodeError::InvalidOutput(destination.to_owned()));
    }
    if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err(EncodeError::OddDimensions { width, height });
    }
    if frame_count == 0 {
        return Err(EncodeError::InvalidFrameCount);
    }
    if fps_numerator == 0 || fps_denominator == 0 {
        return Err(EncodeError::FrameSource(
            "frame rate numerator and denominator must be positive".to_owned(),
        ));
    }
    if options.crf > 51 {
        return Err(EncodeError::InvalidCrf(options.crf));
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = destination
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| EncodeError::InvalidOutput(destination.to_owned()))?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = parent.join(format!(".{name}.{}.{nonce}.tmp.mp4", std::process::id()));
    let started = Instant::now();
    let mut command = Command::new(&options.ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error", "-y"]);
    match input {
        FrameInput::Rgba => {
            command
                .args(["-f", "rawvideo", "-pix_fmt", "rgba"])
                .args(["-video_size", &format!("{width}x{height}")]);
        }
        FrameInput::Png => {
            command.args(["-f", "image2pipe", "-c:v", "png"]);
        }
    }
    command
        .args(["-framerate", &format!("{fps_numerator}/{fps_denominator}")])
        .args(["-i", "pipe:0"]);
    if let Some(audio) = &options.audio {
        command.arg("-i").arg(audio).args([
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-c:a",
            "aac",
            "-shortest",
        ]);
    } else {
        command.arg("-an");
    }
    command
        .args([
            "-vf",
            RGB_TO_BT709_TV_FILTER,
            "-colorspace",
            "bt709",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-color_range",
            "tv",
        ])
        .args(["-c:v", "libx264"])
        .args([
            "-preset",
            options.preset.as_str(),
            "-crf",
            &options.crf.to_string(),
        ])
        .args([
            "-x264-params",
            "colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv",
        ])
        .args([
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ])
        .arg(&temporary)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|source| EncodeError::Spawn {
        program: options.ffmpeg.clone(),
        source,
    })?;
    let mut source_error = None;
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        let _ = fs::remove_file(&temporary);
        return Err(EncodeError::FramePipe(std::io::Error::other(
            "FFmpeg stdin pipe was unavailable",
        )));
    };
    let (sender, receiver) = std::sync::mpsc::sync_channel::<Vec<u8>>(2);
    let pipe_result = std::thread::scope(|scope| {
        let writer = scope.spawn(move || -> std::io::Result<()> {
            while let Ok(frame) = receiver.recv() {
                stdin.write_all(&frame)?;
            }
            Ok(())
        });
        for index in 0..frame_count {
            let frame = match frame_source(index).and_then(|frame| {
                validate(index, &frame)?;
                Ok(frame)
            }) {
                Ok(frame) => frame,
                Err(error) => {
                    source_error = Some(error);
                    break;
                }
            };
            if sender.send(frame).is_err() {
                break;
            }
        }
        drop(sender);
        writer
            .join()
            .unwrap_or_else(|_| Err(std::io::Error::other("FFmpeg frame writer thread panicked")))
    });
    let output = child.wait_with_output().map_err(|source| {
        let _ = fs::remove_file(&temporary);
        EncodeError::Wait(source)
    })?;
    if let Err(source) = pipe_result {
        let _ = fs::remove_file(&temporary);
        return Err(EncodeError::FramePipe(source));
    }
    if let Some(error) = source_error {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    if !output.status.success() {
        let _ = fs::remove_file(&temporary);
        return Err(EncodeError::FfmpegFailed {
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    let bytes = fs::metadata(&temporary)
        .map_err(|source| EncodeError::OutputIo {
            action: "inspect",
            path: temporary.clone(),
            source,
        })?
        .len();
    if destination.exists() {
        fs::remove_file(destination).map_err(|source| EncodeError::OutputIo {
            action: "replace",
            path: destination.to_owned(),
            source,
        })?;
    }
    fs::rename(&temporary, destination).map_err(|source| {
        let _ = fs::remove_file(&temporary);
        EncodeError::OutputIo {
            action: "publish",
            path: destination.to_owned(),
            source,
        }
    })?;
    Ok(EncodeReport {
        frames: frame_count,
        bytes,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

fn validate_png_frame(
    index: u32,
    width: u32,
    height: u32,
    frame: &[u8],
) -> Result<(), EncodeError> {
    let invalid = |reason| {
        Err(EncodeError::InvalidPngFrame {
            index,
            width,
            height,
            reason,
        })
    };
    if frame.len() < 24 || !frame.starts_with(b"\x89PNG\r\n\x1a\n") {
        return invalid("missing PNG signature or IHDR");
    }
    if &frame[12..16] != b"IHDR" {
        return invalid("first PNG chunk is not IHDR");
    }
    let actual_width = u32::from_be_bytes(frame[16..20].try_into().expect("four-byte PNG width"));
    let actual_height = u32::from_be_bytes(frame[20..24].try_into().expect("four-byte PNG height"));
    if actual_width != width || actual_height != height {
        return invalid("IHDR dimensions do not match the requested viewport");
    }
    Ok(())
}

/// Concatenates already encoded MP4 segments without re-encoding video and publishes atomically.
///
/// Optional audio is encoded to AAC only during the final mux. Segments must share codec,
/// dimensions, pixel format and frame rate. The caller owns reusable segment caching and
/// passes them in presentation order.
#[allow(clippy::too_many_lines)]
pub fn concat_mp4_segments(
    segments: &[PathBuf],
    frame_count: u32,
    destination: &Path,
    options: &EncodeOptions,
) -> Result<EncodeReport, EncodeError> {
    if segments.is_empty() {
        return Err(EncodeError::FrameSource(
            "at least one encoded segment is required".to_owned(),
        ));
    }
    if frame_count == 0 {
        return Err(EncodeError::InvalidFrameCount);
    }
    if destination
        .extension()
        .and_then(|value| value.to_str())
        .is_none_or(|value| !value.eq_ignore_ascii_case("mp4"))
    {
        return Err(EncodeError::InvalidOutput(destination.to_owned()));
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = destination
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| EncodeError::InvalidOutput(destination.to_owned()))?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = parent.join(format!(".{name}.{}.{nonce}.tmp.mp4", std::process::id()));
    let list_path = parent.join(format!(".{name}.{}.{nonce}.ffconcat", std::process::id()));
    let mut list = String::from("ffconcat version 1.0\n");
    for segment in segments {
        let absolute = segment
            .canonicalize()
            .map_err(|source| EncodeError::OutputIo {
                action: "resolve encoded segment",
                path: segment.clone(),
                source,
            })?;
        let path = absolute
            .to_string_lossy()
            .replace('\\', "/")
            .replace('\'', "'\\''");
        let _ = writeln!(list, "file '{path}'");
    }
    fs::write(&list_path, list).map_err(|source| EncodeError::OutputIo {
        action: "write concat manifest",
        path: list_path.clone(),
        source,
    })?;
    let started = Instant::now();
    let mut command = Command::new(&options.ffmpeg);
    command
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "concat", "-safe", "0", "-i"])
        .arg(&list_path);
    if let Some(audio) = &options.audio {
        command.arg("-i").arg(audio).args([
            "-map",
            "0:v:0",
            "-map",
            "1:a:0",
            "-c:a",
            "aac",
            "-shortest",
        ]);
    } else {
        command.arg("-an");
    }
    command
        .args(["-c:v", "copy", "-movflags", "+faststart", "-f", "mp4"])
        .arg(&temporary)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let output = command.output().map_err(|source| {
        let _ = fs::remove_file(&list_path);
        EncodeError::Spawn {
            program: options.ffmpeg.clone(),
            source,
        }
    })?;
    let _ = fs::remove_file(&list_path);
    if !output.status.success() {
        let _ = fs::remove_file(&temporary);
        return Err(EncodeError::FfmpegFailed {
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    let bytes = fs::metadata(&temporary)
        .map_err(|source| EncodeError::OutputIo {
            action: "inspect",
            path: temporary.clone(),
            source,
        })?
        .len();
    if destination.exists() {
        fs::remove_file(destination).map_err(|source| EncodeError::OutputIo {
            action: "replace",
            path: destination.to_owned(),
            source,
        })?;
    }
    fs::rename(&temporary, destination).map_err(|source| {
        let _ = fs::remove_file(&temporary);
        EncodeError::OutputIo {
            action: "publish",
            path: destination.to_owned(),
            source,
        }
    })?;
    Ok(EncodeReport {
        frames: frame_count,
        bytes,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}
