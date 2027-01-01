//! Declarative offline audio timeline mixing for scripted Web video.

use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use renderweave_encode::{EncodeError, EncodeOptions};
use scraper::{Html, Selector};

use crate::WebVideoRequest;

#[derive(Clone, Debug, PartialEq)]
struct AudioTrack {
    path: PathBuf,
    start_ms: u64,
    offset_ms: u64,
    duration_ms: Option<u64>,
    volume: f32,
    looped: bool,
}

pub(crate) struct PreparedAudio {
    pub(crate) options: EncodeOptions,
    temporary: Option<PathBuf>,
    dependency_paths: Vec<PathBuf>,
}

impl Drop for PreparedAudio {
    fn drop(&mut self) {
        if let Some(path) = &self.temporary {
            let _ = fs::remove_file(path);
        }
    }
}

impl PreparedAudio {
    pub(crate) fn new(
        request: WebVideoRequest<'_>,
        runtime_markup: &str,
        encode: &EncodeOptions,
        destination: &Path,
    ) -> Result<Self, EncodeError> {
        let html_tracks = parse_audio_tracks(runtime_markup, request.base_dir)?;
        if html_tracks.is_empty() {
            return Ok(Self {
                options: encode.clone(),
                temporary: None,
                dependency_paths: Vec::new(),
            });
        }
        let dependency_paths = html_tracks.iter().map(|track| track.path.clone()).collect();
        let mut tracks = html_tracks;
        if let Some(path) = &encode.audio {
            tracks.insert(
                0,
                AudioTrack {
                    path: path.clone(),
                    start_ms: 0,
                    offset_ms: 0,
                    duration_ms: None,
                    volume: 1.0,
                    looped: false,
                },
            );
        }
        let duration_seconds = f64::from(request.frames) / f64::from(request.fps);
        let temporary = render_mixed_wav(&tracks, &encode.ffmpeg, destination, duration_seconds)?;
        let mut options = encode.clone();
        options.audio = Some(temporary.clone());
        Ok(Self {
            options,
            temporary: Some(temporary),
            dependency_paths,
        })
    }

    pub(crate) fn dependency_paths(&self) -> &[PathBuf] {
        &self.dependency_paths
    }
}

#[allow(clippy::cast_precision_loss)]
fn parse_audio_tracks(
    source: &str,
    base_dir: Option<&Path>,
) -> Result<Vec<AudioTrack>, EncodeError> {
    let document = Html::parse_document(source);
    let selector = Selector::parse("audio, video").map_err(|error| {
        EncodeError::FrameSource(format!("cannot parse audio selector: {error:?}"))
    })?;
    let mut tracks = Vec::new();
    for element in document.select(&selector) {
        let attributes = element.value();
        if attributes.attr("muted").is_some() {
            continue;
        }
        let Some(source) = audio_source_candidates(element).into_iter().next() else {
            continue;
        };
        let source = source.as_str();
        let lower = source.to_ascii_lowercase();
        if lower.starts_with("http:")
            || lower.starts_with("https:")
            || lower.starts_with("//")
            || lower.starts_with("blob:")
            || lower.starts_with("data:")
        {
            return Err(EncodeError::FrameSource(format!(
                "HTML audio source must be a local file: {source}"
            )));
        }
        let path = Path::new(source);
        let path = if path.is_absolute() {
            path.to_owned()
        } else {
            base_dir.unwrap_or_else(|| Path::new(".")).join(path)
        };
        let start_ms = attribute_time_ms(attributes, "start")?.unwrap_or(0);
        let offset_ms = attribute_time_ms(attributes, "offset")?.unwrap_or(0);
        let duration_ms = attribute_time_ms(attributes, "duration")?;
        if duration_ms == Some(0) {
            continue;
        }
        let volume = attributes
            .attr("data-volume")
            .map(str::parse::<f32>)
            .transpose()
            .map_err(|_| {
                EncodeError::FrameSource(format!("invalid data-volume on audio {source}"))
            })?
            .unwrap_or(1.0);
        if !volume.is_finite() || !(0.0..=4.0).contains(&volume) {
            return Err(EncodeError::FrameSource(format!(
                "audio data-volume must be finite and within 0..=4: {volume}"
            )));
        }
        if volume == 0.0 {
            continue;
        }
        tracks.push(AudioTrack {
            path,
            start_ms,
            offset_ms,
            duration_ms,
            volume,
            looped: attributes.attr("loop").is_some(),
        });
    }
    Ok(tracks)
}

fn audio_source_candidates(element: scraper::ElementRef<'_>) -> Vec<String> {
    element
        .value()
        .attr("src")
        .map(str::trim)
        .filter(|value| !value.is_empty())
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

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn attribute_time_ms(
    attributes: &scraper::node::Element,
    name: &str,
) -> Result<Option<u64>, EncodeError> {
    if let Some(value) = attributes.attr(&format!("data-{name}-ms")) {
        return value.parse::<u64>().map(Some).map_err(|_| {
            EncodeError::FrameSource(format!("invalid data-{name}-ms value: {value}"))
        });
    }
    let Some(value) = attributes.attr(&format!("data-{name}")) else {
        return Ok(None);
    };
    let seconds = value
        .parse::<f64>()
        .map_err(|_| EncodeError::FrameSource(format!("invalid data-{name} value: {value}")))?;
    if !seconds.is_finite() || seconds < 0.0 || seconds > u64::MAX as f64 / 1000.0 {
        return Err(EncodeError::FrameSource(format!(
            "audio data-{name} must be finite and non-negative: {value}"
        )));
    }
    Ok(Some((seconds * 1000.0).round() as u64))
}

#[allow(clippy::cast_precision_loss)]
fn render_mixed_wav(
    tracks: &[AudioTrack],
    ffmpeg: &Path,
    destination: &Path,
    video_seconds: f64,
) -> Result<PathBuf, EncodeError> {
    if !video_seconds.is_finite() || video_seconds <= 0.0 {
        return Err(EncodeError::FrameSource(
            "audio timeline requires a positive video duration".to_owned(),
        ));
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| {
        EncodeError::FrameSource(format!("cannot create output directory: {error}"))
    })?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let output = parent.join(format!(".rw-audio-{}-{nonce}.wav", std::process::id()));

    let mut command = Command::new(ffmpeg);
    command.args(["-hide_banner", "-loglevel", "error", "-y"]);
    // A zero-origin stereo anchor gives amix a defined timeline even when every audible
    // track is delayed. Without it FFmpeg 9.1 can terminate one-input delayed graphs after
    // the silence prefix and produce a truncated WAV. The final trim removes anchor excess.
    let mut filters = vec![format!(
        "anullsrc=r=48000:cl=stereo,atrim=duration={video_seconds:.6}[base]"
    )];
    let mut labels = String::from("[base]");
    let mut input_count = 0_u32;
    for track in tracks {
        let remaining = video_seconds * 1000.0 - track.start_ms as f64;
        if remaining <= 0.0 {
            continue;
        }
        let duration_ms = if track.looped {
            Some(
                track
                    .duration_ms
                    .map_or(remaining, |value| (value as f64).min(remaining)),
            )
        } else {
            track.duration_ms.map(|value| (value as f64).min(remaining))
        };
        if duration_ms.is_some_and(|value| value <= 0.0) {
            continue;
        }
        if track.looped {
            command.args(["-stream_loop", "-1"]);
        }
        command.arg("-i").arg(&track.path);
        let mut filter = format!(
            "[{input_count}:a]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo",
        );
        if track.offset_ms > 0 || duration_ms.is_some() {
            filter.push_str(",atrim=start=");
            let _ = write!(filter, "{:.6}", track.offset_ms as f64 / 1000.0);
            if let Some(duration) = duration_ms {
                filter.push_str(":duration=");
                let _ = write!(filter, "{:.6}", duration / 1000.0);
            }
        }
        filter.push_str(",asetpts=PTS-STARTPTS");
        if (track.volume - 1.0).abs() > f32::EPSILON {
            let _ = write!(filter, ",volume={:.6}", track.volume);
        }
        if track.start_ms > 0 {
            let _ = write!(filter, ",adelay={}:all=1", track.start_ms);
        }
        let _ = write!(filter, "[a{input_count}]");
        filters.push(filter);
        let _ = write!(labels, "[a{input_count}]");
        input_count += 1;
    }
    if input_count == 0 {
        return Err(EncodeError::FrameSource(
            "all HTML audio tracks start after the video ended".to_owned(),
        ));
    }
    filters.push(format!(
        "{labels}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0,apad=whole_dur={video_seconds:.6},atrim=duration={video_seconds:.6}[mixed]",
        input_count + 1
    ));
    command
        .args(["-filter_complex", &filters.join(";"), "-map", "[mixed]"])
        .args(["-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2"])
        .arg("-t")
        .arg(format!("{video_seconds:.6}"))
        .arg(&output);
    let completed = command.output().map_err(|source| EncodeError::Spawn {
        program: ffmpeg.to_owned(),
        source,
    })?;
    if !completed.status.success() {
        let _ = fs::remove_file(&output);
        return Err(EncodeError::FfmpegFailed {
            status: completed.status,
            stderr: String::from_utf8_lossy(&completed.stderr).trim().to_owned(),
        });
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::{AudioTrack, parse_audio_tracks};
    use std::path::Path;

    #[test]
    fn parses_declarative_audio_timeline_attributes() {
        let tracks = parse_audio_tracks(
            r#"<audio src="voice.wav" data-start="1.25" data-duration-ms="750" data-volume="0.5"></audio><audio src="music.wav" loop data-offset="2" data-volume="2"></audio><audio src="muted.wav" muted></audio>"#,
            Some(Path::new("assets")),
        )
        .unwrap();
        assert_eq!(
            tracks,
            vec![
                AudioTrack {
                    path: Path::new("assets/voice.wav").to_owned(),
                    start_ms: 1250,
                    offset_ms: 0,
                    duration_ms: Some(750),
                    volume: 0.5,
                    looped: false,
                },
                AudioTrack {
                    path: Path::new("assets/music.wav").to_owned(),
                    start_ms: 0,
                    offset_ms: 2000,
                    duration_ms: None,
                    volume: 2.0,
                    looped: true,
                },
            ]
        );
    }

    #[test]
    fn rejects_remote_and_invalid_audio_tracks() {
        assert!(
            parse_audio_tracks("<audio src=\"https://example.com/a.wav\"></audio>", None).is_err()
        );
        assert!(
            parse_audio_tracks("<audio src=\"a.wav\" data-volume=\"9\"></audio>", None).is_err()
        );
        assert!(
            parse_audio_tracks("<audio src=\"a.wav\" data-start=\"-1\"></audio>", None).is_err()
        );
    }
}
