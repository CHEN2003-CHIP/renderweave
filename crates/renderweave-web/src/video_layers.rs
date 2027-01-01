//! Deterministic offline decoding of local HTML `<video>` layers.

use std::{
    io::Read as _,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
};

use scraper::{Html, Selector};

pub(crate) struct VideoFrame {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

struct VideoProbe {
    width: u32,
    height: u32,
    duration_ms: f64,
    fps: Option<f64>,
    total_frames: Option<u64>,
}

pub(crate) struct VideoLayer {
    pub(crate) handle: i64,
    ffmpeg: PathBuf,
    source: PathBuf,
    width: u32,
    height: u32,
    source_duration_ms: f64,
    source_fps: Option<f64>,
    total_frames: Option<u64>,
    poster: Option<VideoFrame>,
    start_ms: f64,
    offset_ms: f64,
    duration_ms: Option<f64>,
    playback_rate: f64,
    looped: bool,
    attached_key: Option<u64>,
    last_frame: Option<(u64, VideoFrame)>,
    decoder: Option<PersistentDecoder>,
    use_persistent: bool,
    timeline_seconds: f64,
    seek_override: Option<(f64, f64)>,
}

struct PersistentDecoder {
    child: Child,
    stdout: ChildStdout,
    next_frame: u64,
    frame_bytes: usize,
}

impl PersistentDecoder {
    fn start(ffmpeg: &Path, source: &Path, frame_bytes: usize) -> Result<Self, String> {
        let mut child = Command::new(ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
            .arg(source)
            .args([
                "-map",
                "0:v:0",
                "-an",
                "-fps_mode",
                "passthrough",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| {
                format!(
                    "cannot start persistent FFmpeg at {}: {error}",
                    ffmpeg.display()
                )
            })?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "persistent FFmpeg stdout pipe was unavailable".to_owned())?;
        Ok(Self {
            child,
            stdout,
            next_frame: 0,
            frame_bytes,
        })
    }

    fn frame_at(
        &mut self,
        target: u64,
        ffmpeg: &Path,
        source: &Path,
    ) -> Result<Option<Vec<u8>>, String> {
        if target < self.next_frame {
            self.restart(ffmpeg, source)?;
        }
        let mut bytes = vec![0_u8; self.frame_bytes];
        while self.next_frame <= target {
            match self.stdout.read_exact(&mut bytes) {
                Ok(()) => self.next_frame += 1,
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
                Err(error) => return Err(format!("cannot read persistent video frame: {error}")),
            }
        }
        Ok(Some(bytes))
    }

    fn restart(&mut self, ffmpeg: &Path, source: &Path) -> Result<(), String> {
        self.child.kill().ok();
        self.child.wait().ok();
        *self = Self::start(ffmpeg, source, self.frame_bytes)?;
        Ok(())
    }
}

impl Drop for PersistentDecoder {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

impl VideoLayer {
    pub(crate) fn dynamic(
        handle: i64,
        source: &str,
        base_dir: Option<&Path>,
        ffmpeg: &Path,
    ) -> Result<Self, String> {
        let source = resolve_local_media(source.trim(), base_dir, "video")?;
        let probe = probe_video(ffmpeg, &source)?;
        Ok(Self {
            handle,
            ffmpeg: ffmpeg.to_owned(),
            source,
            width: probe.width,
            height: probe.height,
            source_duration_ms: probe.duration_ms,
            source_fps: probe.fps,
            total_frames: probe.total_frames,
            poster: None,
            start_ms: 0.0,
            offset_ms: 0.0,
            duration_ms: None,
            playback_rate: 1.0,
            looped: false,
            attached_key: None,
            last_frame: None,
            decoder: None,
            use_persistent: !std::env::var("RW_VIDEO_DECODER")
                .is_ok_and(|value| value.eq_ignore_ascii_case("oneshot")),
            timeline_seconds: 0.0,
            seek_override: None,
        })
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn next_frame(&mut self, seconds: f64) -> Result<Option<VideoFrame>, String> {
        self.timeline_seconds = seconds;
        let Some(source_ms) = self.source_time_ms(seconds) else {
            return self.inactive_frame();
        };
        let persistent_target = self
            .use_persistent
            .then_some(self.source_fps)
            .flatten()
            .map(|fps| {
                let mut target = (source_ms / 1000.0 * fps + 0.000_001).floor().max(0.0) as u64;
                if let Some(total) = self.total_frames {
                    target = target.min(total.saturating_sub(1));
                }
                target
            });
        let key = persistent_target.map_or_else(
            || (source_ms * 1000.0).round().max(0.0) as u64 + 1,
            |target| target + 1,
        );
        if self.attached_key == Some(key) {
            return Ok(None);
        }
        let frame = if let Some((cached_key, cached)) = &self.last_frame
            && *cached_key == key
        {
            VideoFrame {
                width: cached.width,
                height: cached.height,
                rgba: cached.rgba.clone(),
            }
        } else if let Some(target) = persistent_target {
            let frame_bytes = pixel_bytes(self.width, self.height)?;
            if self.decoder.is_none() {
                self.decoder = Some(PersistentDecoder::start(
                    &self.ffmpeg,
                    &self.source,
                    frame_bytes,
                )?);
            }
            let bytes = self
                .decoder
                .as_mut()
                .expect("started persistent decoder")
                .frame_at(target, &self.ffmpeg, &self.source)?;
            match bytes {
                Some(rgba) => VideoFrame {
                    width: self.width,
                    height: self.height,
                    rgba,
                },
                None => self.last_frame.as_ref().map_or_else(
                    || {
                        Err(
                            "persistent video decoder reached EOF before its first frame"
                                .to_owned(),
                        )
                    },
                    |(_, cached)| {
                        Ok(VideoFrame {
                            width: cached.width,
                            height: cached.height,
                            rgba: cached.rgba.clone(),
                        })
                    },
                )?,
            }
        } else {
            decode_frame(
                &self.ffmpeg,
                &self.source,
                source_ms / 1000.0,
                self.width,
                self.height,
            )?
        };
        self.last_frame = Some((
            key,
            VideoFrame {
                width: frame.width,
                height: frame.height,
                rgba: frame.rgba.clone(),
            },
        ));
        self.attached_key = Some(key);
        Ok(Some(frame))
    }

    pub(crate) fn set_audio_probe_time(&mut self, seconds: f64) {
        self.timeline_seconds = seconds;
    }

    pub(crate) fn timeline_state(&self) -> (f64, f64, bool) {
        let current = self
            .source_time_ms(self.timeline_seconds)
            .unwrap_or(self.offset_ms)
            / 1000.0;
        let elapsed =
            (self.timeline_seconds * 1000.0 - self.start_ms).max(0.0) * self.playback_rate;
        let duration_ended = self.duration_ms.is_some_and(|duration| elapsed >= duration);
        let source_ended = self.offset_ms + elapsed >= self.source_duration_ms;
        let override_ended = self
            .seek_override
            .is_some_and(|_| current * 1000.0 >= self.source_duration_ms - 0.5);
        let ended = !self.looped && (duration_ended || source_ended || override_ended);
        (current, self.source_duration_ms / 1000.0, ended)
    }

    pub(crate) fn set_current_time(&mut self, seconds: f64) -> bool {
        if !seconds.is_finite() || seconds < 0.0 {
            return false;
        }
        let baseline = self.timeline_seconds.max(self.start_ms / 1000.0);
        self.seek_override = Some((seconds * 1000.0, baseline));
        self.attached_key = None;
        true
    }

    pub(crate) fn replace_source(
        &mut self,
        source: &str,
        base_dir: Option<&Path>,
    ) -> Result<(), String> {
        let path = resolve_local_media(source.trim(), base_dir, "video")?;
        let probe = probe_video(&self.ffmpeg, &path)?;
        self.source = path;
        self.width = probe.width;
        self.height = probe.height;
        self.source_duration_ms = probe.duration_ms;
        self.source_fps = probe.fps;
        self.total_frames = probe.total_frames;
        self.decoder = None;
        self.last_frame = None;
        self.attached_key = None;
        self.seek_override = None;
        Ok(())
    }

    pub(crate) fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn source_time_ms(&self, seconds: f64) -> Option<f64> {
        let timeline_ms = seconds * 1000.0;
        if timeline_ms + 0.000_001 < self.start_ms {
            return None;
        }
        let elapsed_ms = (timeline_ms - self.start_ms) * self.playback_rate;
        if let Some((seek_ms, baseline_seconds)) = self.seek_override {
            let elapsed_ms = (seconds - baseline_seconds).max(0.0) * 1000.0 * self.playback_rate;
            let mut source_ms = seek_ms + elapsed_ms;
            if self.looped {
                source_ms %= self.source_duration_ms;
            } else if source_ms >= self.source_duration_ms {
                source_ms = (self.source_duration_ms - 0.001).max(0.0);
            }
            return Some(source_ms);
        }
        let elapsed_ms = self
            .duration_ms
            .map_or(elapsed_ms, |duration| elapsed_ms.min(duration.max(0.0)));
        let mut source_ms = self.offset_ms + elapsed_ms;
        if self.looped {
            source_ms %= self.source_duration_ms;
        } else if source_ms >= self.source_duration_ms {
            source_ms = (self.source_duration_ms - 0.001).max(0.0);
        }
        Some(source_ms)
    }

    fn inactive_frame(&mut self) -> Result<Option<VideoFrame>, String> {
        if self.attached_key == Some(0) {
            return Ok(None);
        }
        self.attached_key = Some(0);
        if let Some(poster) = &self.poster {
            return Ok(Some(VideoFrame {
                width: poster.width,
                height: poster.height,
                rgba: poster.rgba.clone(),
            }));
        }
        let expected = pixel_bytes(self.width, self.height)?;
        Ok(Some(VideoFrame {
            width: self.width,
            height: self.height,
            rgba: vec![0; expected],
        }))
    }
}

pub(crate) fn open_layers(
    source: &str,
    handles: &[i64],
    base_dir: Option<&Path>,
    ffmpeg: &Path,
) -> Result<Vec<VideoLayer>, String> {
    let document = Html::parse_document(source);
    let selector = Selector::parse("video").map_err(|error| format!("{error:?}"))?;
    let elements: Vec<_> = document
        .select(&selector)
        .filter(|element| !video_source_candidates(*element).is_empty())
        .collect();
    if elements.len() != handles.len() {
        return Err(format!(
            "video markup count {} does not match DOM count {}",
            elements.len(),
            handles.len()
        ));
    }
    let mut layers = Vec::with_capacity(elements.len());
    for (element, handle) in elements.into_iter().zip(handles.iter().copied()) {
        let attributes = element.value();
        let mut selected = None;
        let mut last_error = None;
        for source_text in video_source_candidates(element) {
            match resolve_local_media(&source_text, base_dir, "video")
                .and_then(|path| probe_video(ffmpeg, &path).map(|probe| (path, probe)))
            {
                Ok(value) => {
                    selected = Some(value);
                    break;
                }
                Err(error) => last_error = Some(error),
            }
        }
        let (path, probe) = selected.ok_or_else(|| {
            last_error.unwrap_or_else(|| "video has no usable local source".to_owned())
        })?;
        let poster = attributes
            .attr("poster")
            .filter(|value| !value.trim().is_empty())
            .map(|value| {
                let path = resolve_local_media(value, base_dir, "poster")?;
                let image = image::open(&path)
                    .map_err(|error| {
                        format!("failed to decode video poster {}: {error}", path.display())
                    })?
                    .to_rgba8();
                Ok::<VideoFrame, String>(VideoFrame {
                    width: image.width(),
                    height: image.height(),
                    rgba: image.into_raw(),
                })
            })
            .transpose()?;
        let playback_rate = optional_float(attributes.attr("data-playback-rate"), 1.0)?;
        if !playback_rate.is_finite() || playback_rate <= 0.0 {
            return Err(format!(
                "video data-playback-rate must be positive: {playback_rate}"
            ));
        }
        layers.push(VideoLayer {
            handle,
            ffmpeg: ffmpeg.to_owned(),
            source: path,
            width: probe.width,
            height: probe.height,
            source_duration_ms: probe.duration_ms,
            source_fps: probe.fps,
            total_frames: probe.total_frames,
            poster,
            start_ms: optional_time_ms(attributes, "start")?.unwrap_or(0.0),
            offset_ms: optional_time_ms(attributes, "offset")?.unwrap_or(0.0),
            duration_ms: optional_time_ms(attributes, "duration")?,
            playback_rate,
            looped: attributes.attr("loop").is_some(),
            attached_key: None,
            last_frame: None,
            decoder: None,
            use_persistent: !std::env::var("RW_VIDEO_DECODER")
                .is_ok_and(|value| value.eq_ignore_ascii_case("oneshot")),
            timeline_seconds: 0.0,
            seek_override: None,
        });
    }
    Ok(layers)
}

fn video_source_candidates(element: scraper::ElementRef<'_>) -> Vec<String> {
    let direct = element
        .value()
        .attr("src")
        .map(str::trim)
        .filter(|value| !value.is_empty());
    direct
        .map(str::to_owned)
        .into_iter()
        .chain(
            element
                .children()
                .filter_map(scraper::ElementRef::wrap)
                .filter_map(|child| {
                    (&*child.value().name.local == "source")
                        .then(|| child.value().attr("src"))
                        .flatten()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned)
                }),
        )
        .collect()
}

fn resolve_local_media(
    source: &str,
    base_dir: Option<&Path>,
    kind: &str,
) -> Result<PathBuf, String> {
    if source.is_empty() {
        return Err(format!("HTML {kind} src cannot be empty"));
    }
    let lower = source.to_ascii_lowercase();
    if lower.starts_with("http:")
        || lower.starts_with("https:")
        || lower.starts_with("//")
        || lower.starts_with("blob:")
        || lower.starts_with("data:")
    {
        return Err(format!("HTML {kind} source must be a local file: {source}"));
    }
    let path = Path::new(source);
    Ok(if path.is_absolute() {
        path.to_owned()
    } else {
        base_dir.unwrap_or_else(|| Path::new(".")).join(path)
    })
}

fn optional_float(value: Option<&str>, default: f64) -> Result<f64, String> {
    value.map_or(Ok(default), |value| {
        value
            .parse::<f64>()
            .map_err(|_| format!("invalid numeric media attribute: {value}"))
    })
}

fn optional_time_ms(
    attributes: &scraper::node::Element,
    name: &str,
) -> Result<Option<f64>, String> {
    if let Some(value) = attributes.attr(&format!("data-{name}-ms")) {
        let value = value
            .parse::<f64>()
            .map_err(|_| format!("invalid data-{name}-ms value: {value}"))?;
        if !value.is_finite() || value < 0.0 {
            return Err(format!(
                "video data-{name}-ms must be finite and non-negative"
            ));
        }
        return Ok(Some(value));
    }
    let Some(value) = attributes.attr(&format!("data-{name}")) else {
        return Ok(None);
    };
    let value = value
        .parse::<f64>()
        .map_err(|_| format!("invalid data-{name} value: {value}"))?;
    if !value.is_finite() || value < 0.0 {
        return Err(format!("video data-{name} must be finite and non-negative"));
    }
    Ok(Some(value * 1000.0))
}

fn probe_video(ffmpeg: &Path, source: &Path) -> Result<VideoProbe, String> {
    let ffprobe = ffmpeg.with_file_name(if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    });
    let output = Command::new(&ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,duration,avg_frame_rate,r_frame_rate,nb_frames:format=duration",
            "-of",
            "json",
        ])
        .arg(source)
        .output()
        .map_err(|error| format!("cannot start ffprobe at {}: {error}", ffprobe.display()))?;
    if !output.status.success() {
        return Err(format!(
            "ffprobe failed for {}: {}",
            source.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("invalid ffprobe output for {}: {error}", source.display()))?;
    let stream = value["streams"]
        .as_array()
        .and_then(|streams| streams.first())
        .ok_or_else(|| format!("no video stream in {}", source.display()))?;
    let width = stream["width"]
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("invalid video width in {}", source.display()))?;
    let height = stream["height"]
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("invalid video height in {}", source.display()))?;
    let duration = stream["duration"]
        .as_str()
        .or_else(|| value["format"]["duration"].as_str())
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value > 0.0)
        .ok_or_else(|| format!("invalid video duration in {}", source.display()))?;
    let average_fps = stream["avg_frame_rate"].as_str().and_then(parse_frame_rate);
    let nominal_fps = stream["r_frame_rate"].as_str().and_then(parse_frame_rate);
    // The persistent frame-indexed path is only safe when average and nominal rates
    // agree. Variable frame rate media falls back to timestamp-accurate one-shot seeks.
    let source_fps = match (average_fps, nominal_fps) {
        (Some(average), Some(nominal)) if (average - nominal).abs() / average > 0.005 => None,
        (average, nominal) => average.or(nominal),
    };
    let total_frames = stream["nb_frames"]
        .as_str()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0);
    Ok(VideoProbe {
        width,
        height,
        duration_ms: duration * 1000.0,
        fps: source_fps,
        total_frames,
    })
}

fn parse_frame_rate(value: &str) -> Option<f64> {
    let (numerator, denominator) = value.split_once('/')?;
    let numerator = numerator.parse::<u64>().ok()?;
    let denominator = denominator.parse::<u64>().ok()?;
    if numerator == 0 || denominator == 0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    Some(numerator as f64 / denominator as f64)
}

fn pixel_bytes(width: u32, height: u32) -> Result<usize, String> {
    usize::try_from(width)
        .ok()
        .and_then(|width| usize::try_from(height).ok()?.checked_mul(width))
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "video dimensions are too large".to_owned())
}

fn decode_frame(
    ffmpeg: &Path,
    source: &Path,
    seconds: f64,
    width: u32,
    height: u32,
) -> Result<VideoFrame, String> {
    let output = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-ss"])
        .arg(format!("{seconds:.9}"))
        .arg("-i")
        .arg(source)
        .args([
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-an",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .output()
        .map_err(|error| format!("cannot start FFmpeg at {}: {error}", ffmpeg.display()))?;
    if !output.status.success() {
        return Err(format!(
            "video frame decode failed for {} at {seconds:.6}s: {}",
            source.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let expected = pixel_bytes(width, height)?;
    if output.stdout.len() != expected {
        return Err(format!(
            "video frame decode returned {} bytes, expected {expected}",
            output.stdout.len()
        ));
    }
    Ok(VideoFrame {
        width,
        height,
        rgba: output.stdout,
    })
}

#[cfg(test)]
mod tests {
    use super::VideoLayer;
    use std::path::PathBuf;

    fn layer() -> VideoLayer {
        VideoLayer {
            handle: 1,
            ffmpeg: PathBuf::from("ffmpeg"),
            source: PathBuf::from("clip.mp4"),
            width: 64,
            height: 36,
            source_duration_ms: 600.0,
            source_fps: Some(10.0),
            total_frames: Some(6),
            poster: None,
            start_ms: 200.0,
            offset_ms: 0.0,
            duration_ms: Some(300.0),
            playback_rate: 1.0,
            looped: false,
            attached_key: None,
            last_frame: None,
            decoder: None,
            use_persistent: true,
            timeline_seconds: 0.0,
            seek_override: None,
        }
    }

    #[test]
    fn maps_timeline_delay_duration_rate_offset_and_loop_to_source_time() {
        let mut video = layer();
        assert_eq!(video.source_time_ms(0.1), None);
        assert_eq!(video.source_time_ms(0.2), Some(0.0));
        assert_eq!(video.source_time_ms(0.4), Some(200.0));
        assert_eq!(video.source_time_ms(0.6), Some(300.0));
        assert_eq!(video.source_time_ms(0.9), Some(300.0));
        video.timeline_seconds = 0.1;
        let (current, duration, ended) = video.timeline_state();
        assert!((current - 0.0).abs() < 1e-9 && (duration - 0.6).abs() < 1e-9 && !ended);
        video.timeline_seconds = 0.4;
        let (current, duration, ended) = video.timeline_state();
        assert!((current - 0.2).abs() < 1e-9 && (duration - 0.6).abs() < 1e-9 && !ended);
        video.timeline_seconds = 0.9;
        let (current, duration, ended) = video.timeline_state();
        assert!((current - 0.3).abs() < 1e-9 && (duration - 0.6).abs() < 1e-9 && ended);

        video.start_ms = 0.0;
        video.offset_ms = 100.0;
        video.playback_rate = 2.0;
        video.duration_ms = None;
        video.looped = true;
        assert_eq!(video.source_time_ms(0.1), Some(300.0));
        assert_eq!(video.source_time_ms(0.35), Some(200.0));
        video.timeline_seconds = 0.35;
        let (current, duration, ended) = video.timeline_state();
        assert!((current - 0.2).abs() < 1e-9 && (duration - 0.6).abs() < 1e-9 && !ended);

        video.looped = false;
        video.playback_rate = 1.0;
        video.duration_ms = None;
        video.timeline_seconds = 0.4;
        assert!(video.set_current_time(0.5));
        let (current, _, ended) = video.timeline_state();
        assert!((current - 0.5).abs() < 1e-9 && !ended);
        video.timeline_seconds = 0.5;
        let (current, _, ended) = video.timeline_state();
        assert!((current - 0.6).abs() < 1e-6 && ended);
        assert!(!video.set_current_time(-0.1));
    }
}
