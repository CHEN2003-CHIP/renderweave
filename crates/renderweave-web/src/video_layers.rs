//! Deterministic offline decoding of local HTML `<video>` layers.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use scraper::{Html, Selector};

pub(crate) struct VideoFrame {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

pub(crate) struct VideoLayer {
    pub(crate) handle: i64,
    ffmpeg: PathBuf,
    source: PathBuf,
    width: u32,
    height: u32,
    source_duration_ms: f64,
    poster: Option<VideoFrame>,
    start_ms: f64,
    offset_ms: f64,
    duration_ms: Option<f64>,
    playback_rate: f64,
    looped: bool,
    attached_key: Option<u64>,
    last_frame: Option<(u64, VideoFrame)>,
}

impl VideoLayer {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn next_frame(&mut self, seconds: f64) -> Result<Option<VideoFrame>, String> {
        let Some(source_ms) = self.source_time_ms(seconds) else {
            return self.inactive_frame();
        };
        let key = (source_ms * 1000.0).round().max(0.0) as u64 + 1;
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

    fn source_time_ms(&self, seconds: f64) -> Option<f64> {
        let timeline_ms = seconds * 1000.0;
        if timeline_ms + 0.000_001 < self.start_ms {
            return None;
        }
        let elapsed_ms = (timeline_ms - self.start_ms) * self.playback_rate;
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
        let expected = usize::try_from(self.width)
            .ok()
            .and_then(|width| usize::try_from(self.height).ok()?.checked_mul(width))
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| "video dimensions are too large".to_owned())?;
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
    let selector = Selector::parse("video[src]").map_err(|error| format!("{error:?}"))?;
    let elements: Vec<_> = document.select(&selector).collect();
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
        let source_text = attributes.attr("src").unwrap_or_default().trim();
        let path = resolve_local_media(source_text, base_dir, "video")?;
        let (width, height, source_duration_ms) = probe_video(ffmpeg, &path)?;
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
            width,
            height,
            source_duration_ms,
            poster,
            start_ms: optional_time_ms(attributes, "start")?.unwrap_or(0.0),
            offset_ms: optional_time_ms(attributes, "offset")?.unwrap_or(0.0),
            duration_ms: optional_time_ms(attributes, "duration")?,
            playback_rate,
            looped: attributes.attr("loop").is_some(),
            attached_key: None,
            last_frame: None,
        });
    }
    Ok(layers)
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

fn probe_video(ffmpeg: &Path, source: &Path) -> Result<(u32, u32, f64), String> {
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
            "stream=width,height,duration:format=duration",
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
    Ok((width, height, duration * 1000.0))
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
    let expected = usize::try_from(width)
        .ok()
        .and_then(|width| usize::try_from(height).ok()?.checked_mul(width))
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "video dimensions are too large".to_owned())?;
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
            poster: None,
            start_ms: 200.0,
            offset_ms: 0.0,
            duration_ms: Some(300.0),
            playback_rate: 1.0,
            looped: false,
            attached_key: None,
            last_frame: None,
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

        video.start_ms = 0.0;
        video.offset_ms = 100.0;
        video.playback_rate = 2.0;
        video.duration_ms = None;
        video.looped = true;
        assert_eq!(video.source_time_ms(0.1), Some(300.0));
        assert_eq!(video.source_time_ms(0.35), Some(200.0));
    }
}
