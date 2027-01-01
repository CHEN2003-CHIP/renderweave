//! Declarative offline audio timeline mixing for scripted Web video.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use renderweave_encode::{EncodeError, EncodeOptions};
use scraper::{Html, Selector};

use crate::{
    WebVideoRequest,
    webaudio::{SAMPLE_RATE, WebAudioGraph},
};

#[derive(Clone, Debug, PartialEq)]
struct AudioTrack {
    path: PathBuf,
    start_ms: u64,
    offset_ms: u64,
    duration_ms: Option<u64>,
    volume: f32,
    looped: bool,
}

struct RuntimeAudioTrack {
    handle: i64,
    track: AudioTrack,
}

#[derive(Clone, Debug, PartialEq)]
struct AudioElementState {
    path: Option<PathBuf>,
    start_ms: u64,
    offset_ms: u64,
    duration_ms: Option<u64>,
    volume: f32,
    looped: bool,
    muted: bool,
    source_revision: u64,
    seek_revision: u64,
}

struct AudioRun {
    state: AudioElementState,
    start_frame: usize,
    epoch_ms: u64,
    base_offset_ms: u64,
}

pub(crate) struct PreparedAudio {
    pub(crate) options: EncodeOptions,
    temporaries: Vec<PathBuf>,
    dependency_paths: Vec<PathBuf>,
}

impl Drop for PreparedAudio {
    fn drop(&mut self) {
        for path in &self.temporaries {
            let _ = fs::remove_file(path);
        }
    }
}

impl PreparedAudio {
    #[allow(clippy::too_many_lines)]
    pub(crate) fn new(
        request: WebVideoRequest<'_>,
        runtime_frames: &[Vec<(i64, String)>],
        web_audio: &WebAudioGraph,
        encode: &EncodeOptions,
        destination: &Path,
    ) -> Result<Self, EncodeError> {
        let compiled_tracks =
            compile_runtime_audio_entries(runtime_frames, request.fps, request.base_dir)?;
        let duration_seconds = f64::from(request.frames) / f64::from(request.fps);
        let routed_handles = web_audio.media_source_handles();
        let mut temporaries = Vec::new();
        let dependency_paths = compiled_tracks
            .iter()
            .map(|entry| entry.track.path.clone())
            .collect::<Vec<_>>();
        let mut graph_inputs = std::collections::HashMap::<i64, Vec<f32>>::new();
        let mut routed_tracks = BTreeMap::<i64, Vec<AudioTrack>>::new();
        let mut html_tracks = Vec::new();
        for entry in compiled_tracks {
            if routed_handles.contains(&entry.handle) {
                routed_tracks
                    .entry(entry.handle)
                    .or_default()
                    .push(entry.track);
            } else {
                html_tracks.push(entry.track);
            }
        }
        for (handle, tracks) in routed_tracks {
            let wav = match render_mixed_wav(&tracks, &encode.ffmpeg, destination, duration_seconds)
            {
                Ok(path) => path,
                Err(error) => {
                    for path in &temporaries {
                        let _ = fs::remove_file(path);
                    }
                    return Err(error);
                }
            };
            let samples = match read_pcm16_stereo_wav(&wav) {
                Ok(samples) => samples,
                Err(error) => {
                    let _ = fs::remove_file(&wav);
                    for path in &temporaries {
                        let _ = fs::remove_file(path);
                    }
                    return Err(error);
                }
            };
            temporaries.push(wav);
            graph_inputs.insert(handle, samples);
        }
        let web_audio_samples = web_audio
            .render_with_inputs(duration_seconds, &graph_inputs)
            .map_err(EncodeError::FrameSource)?;
        let web_audio_track = if web_audio_samples.is_empty() {
            None
        } else {
            let path = temporary_path(destination, ".rw-webaudio", "wav")?;
            if let Err(error) = write_webaudio_wav(&path, &web_audio_samples) {
                let _ = fs::remove_file(&path);
                return Err(error);
            }
            temporaries.push(path.clone());
            Some(AudioTrack {
                path,
                start_ms: 0,
                offset_ms: 0,
                duration_ms: None,
                volume: 1.0,
                looped: false,
            })
        };
        if html_tracks.is_empty() && web_audio_track.is_none() {
            return Ok(Self {
                options: encode.clone(),
                temporaries,
                dependency_paths: Vec::new(),
            });
        }
        let mut tracks = html_tracks;
        if let Some(track) = web_audio_track {
            tracks.push(track);
        }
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
        let mixed = match render_mixed_wav(&tracks, &encode.ffmpeg, destination, duration_seconds) {
            Ok(path) => path,
            Err(error) => {
                for path in &temporaries {
                    let _ = fs::remove_file(path);
                }
                return Err(error);
            }
        };
        temporaries.push(mixed.clone());
        let mut options = encode.clone();
        options.audio = Some(mixed);
        Ok(Self {
            options,
            temporaries,
            dependency_paths,
        })
    }

    pub(crate) fn dependency_paths(&self) -> &[PathBuf] {
        &self.dependency_paths
    }
}

fn temporary_path(
    destination: &Path,
    prefix: &str,
    extension: &str,
) -> Result<PathBuf, EncodeError> {
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| {
        EncodeError::FrameSource(format!("cannot create audio temporary directory: {error}"))
    })?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    Ok(parent.join(format!(
        "{prefix}-{}-{nonce}.{extension}",
        std::process::id()
    )))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn write_webaudio_wav(path: &Path, samples: &[f32]) -> Result<(), EncodeError> {
    if !samples.len().is_multiple_of(2) {
        return Err(EncodeError::FrameSource(
            "Web Audio PCM must be interleaved stereo".to_owned(),
        ));
    }
    let data_bytes = samples
        .len()
        .checked_mul(2)
        .and_then(|bytes| u32::try_from(bytes).ok())
        .ok_or_else(|| EncodeError::FrameSource("Web Audio PCM exceeds WAV limits".to_owned()))?;
    let riff_bytes = data_bytes
        .checked_add(36)
        .ok_or_else(|| EncodeError::FrameSource("Web Audio WAV exceeds RIFF limits".to_owned()))?;
    let mut output = Vec::with_capacity(44_usize.saturating_add(samples.len().saturating_mul(2)));
    output.extend_from_slice(b"RIFF");
    output.extend_from_slice(&riff_bytes.to_le_bytes());
    output.extend_from_slice(b"WAVEfmt ");
    output.extend_from_slice(&16_u32.to_le_bytes());
    output.extend_from_slice(&1_u16.to_le_bytes());
    output.extend_from_slice(&2_u16.to_le_bytes());
    output.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    output.extend_from_slice(&(SAMPLE_RATE * 4).to_le_bytes());
    output.extend_from_slice(&4_u16.to_le_bytes());
    output.extend_from_slice(&16_u16.to_le_bytes());
    output.extend_from_slice(b"data");
    output.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in samples {
        let value = (f64::from(*sample).clamp(-1.0, 1.0) * 32_767.0).round() as i16;
        output.extend_from_slice(&value.to_le_bytes());
    }
    fs::write(path, output).map_err(|error| {
        EncodeError::FrameSource(format!("cannot write Web Audio render: {error}"))
    })
}

fn read_pcm16_stereo_wav(path: &Path) -> Result<Vec<f32>, EncodeError> {
    let bytes = fs::read(path).map_err(|error| {
        EncodeError::FrameSource(format!("cannot read media source PCM: {error}"))
    })?;
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(EncodeError::FrameSource(
            "media source decoder did not produce RIFF/WAVE PCM".to_owned(),
        ));
    }
    let mut offset = 12_usize;
    while offset.checked_add(8).is_some_and(|end| end <= bytes.len()) {
        let length = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]);
        let length = usize::try_from(length)
            .map_err(|_| EncodeError::FrameSource("WAV chunk length overflow".to_owned()))?;
        let start = offset + 8;
        let end = start
            .checked_add(length)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| EncodeError::FrameSource("truncated WAV chunk".to_owned()))?;
        if &bytes[offset..offset + 4] == b"data" {
            if !length.is_multiple_of(4) {
                return Err(EncodeError::FrameSource(
                    "media source PCM is not stereo 16-bit".to_owned(),
                ));
            }
            let mut samples = Vec::with_capacity(length / 2);
            for pair in bytes[start..end].chunks_exact(2) {
                samples.push(f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32_768.0);
            }
            return Ok(samples);
        }
        offset = end + (length & 1);
    }
    Err(EncodeError::FrameSource(
        "media source WAV has no data chunk".to_owned(),
    ))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
fn frame_boundary_ms(frame_index: usize, fps: u32) -> u64 {
    let numerator = (frame_index as u128) * 1000 + u128::from(fps) / 2;
    u64::try_from(numerator / u128::from(fps)).unwrap_or(u64::MAX)
}

fn compile_runtime_audio_entries(
    frames: &[Vec<(i64, String)>],
    fps: u32,
    base_dir: Option<&Path>,
) -> Result<Vec<RuntimeAudioTrack>, EncodeError> {
    if frames.is_empty() {
        return Ok(Vec::new());
    }
    let mut frame_states = Vec::with_capacity(frames.len());
    let mut handles = BTreeSet::new();
    for frame in frames {
        let mut states = BTreeMap::new();
        for (handle, markup) in frame {
            if let Some(state) = parse_audio_element_state(markup, base_dir)? {
                handles.insert(*handle);
                states.insert(*handle, state);
            }
        }
        frame_states.push(states);
    }

    let mut tracks = Vec::new();
    for handle in handles {
        let mut run: Option<AudioRun> = None;
        let mut previous: Option<(AudioElementState, u64, u64)> = None;
        for index in 0..=frame_states.len() {
            let current = frame_states
                .get(index)
                .and_then(|states| states.get(&handle).cloned());
            if index == frame_states.len() {
                if let Some(finished) = run.take() {
                    append_audio_run(
                        handle,
                        finished,
                        index,
                        frame_states.len(),
                        fps,
                        &mut tracks,
                    );
                }
                break;
            }
            let Some(state) = current else {
                if let Some(finished) = run.take() {
                    append_audio_run(
                        handle,
                        finished,
                        index,
                        frame_states.len(),
                        fps,
                        &mut tracks,
                    );
                }
                previous = None;
                continue;
            };
            let boundary_ms = frame_boundary_ms(index, fps);
            let reset = previous.as_ref().is_none_or(|(old, _, _)| {
                old.path != state.path
                    || old.start_ms != state.start_ms
                    || old.offset_ms != state.offset_ms
                    || old.source_revision != state.source_revision
                    || old.seek_revision != state.seek_revision
            });
            let (epoch_ms, base_offset_ms) = if reset {
                (boundary_ms, state.offset_ms)
            } else {
                let (_, epoch_ms, base_offset_ms) = previous.as_ref().expect("checked not reset");
                (*epoch_ms, *base_offset_ms)
            };
            if run.as_ref().is_none_or(|active| active.state != state) {
                if let Some(finished) = run.take() {
                    append_audio_run(
                        handle,
                        finished,
                        index,
                        frame_states.len(),
                        fps,
                        &mut tracks,
                    );
                }
                run = Some(AudioRun {
                    state: state.clone(),
                    start_frame: index,
                    epoch_ms,
                    base_offset_ms,
                });
            }
            previous = Some((state, epoch_ms, base_offset_ms));
        }
    }
    Ok(tracks)
}

#[allow(clippy::cast_precision_loss)]
fn append_audio_run(
    handle: i64,
    run: AudioRun,
    end_frame: usize,
    total_frames: usize,
    fps: u32,
    tracks: &mut Vec<RuntimeAudioTrack>,
) {
    let state = run.state;
    let Some(path) = state.path else {
        return;
    };
    if state.muted
        || state.volume == 0.0
        || state.duration_ms == Some(0)
        || end_frame <= run.start_frame
    {
        return;
    }
    let video_end_ms = frame_boundary_ms(total_frames, fps);
    let run_start_ms = frame_boundary_ms(run.start_frame, fps);
    let run_end_ms = frame_boundary_ms(end_frame, fps).min(video_end_ms);
    let visible_start_ms = run_start_ms.max(state.start_ms);
    let visible_end_ms = state
        .duration_ms
        .map_or(run_end_ms, |duration| {
            run_end_ms.min(state.start_ms.saturating_add(duration))
        })
        .min(video_end_ms);
    if visible_end_ms <= visible_start_ms {
        return;
    }
    let playback_origin_ms = run.epoch_ms.max(state.start_ms);
    let elapsed_ms = visible_start_ms.saturating_sub(playback_origin_ms);
    tracks.push(RuntimeAudioTrack {
        handle,
        track: AudioTrack {
            path,
            start_ms: visible_start_ms,
            offset_ms: run.base_offset_ms.saturating_add(elapsed_ms),
            duration_ms: Some(visible_end_ms - visible_start_ms),
            volume: state.volume,
            looped: state.looped,
        },
    });
}

#[allow(clippy::cast_precision_loss)]
#[cfg(test)]
fn parse_audio_tracks(
    source: &str,
    base_dir: Option<&Path>,
) -> Result<Vec<AudioTrack>, EncodeError> {
    Ok(parse_audio_element_states(source, base_dir)?
        .into_iter()
        .filter_map(|state| {
            if state.muted || state.volume == 0.0 || state.duration_ms == Some(0) {
                return None;
            }
            Some(AudioTrack {
                path: state.path?,
                start_ms: state.start_ms,
                offset_ms: state.offset_ms,
                duration_ms: state.duration_ms,
                volume: state.volume,
                looped: state.looped,
            })
        })
        .collect())
}

fn parse_audio_element_state(
    markup: &str,
    base_dir: Option<&Path>,
) -> Result<Option<AudioElementState>, EncodeError> {
    Ok(parse_audio_element_states(markup, base_dir)?
        .into_iter()
        .next())
}

fn parse_audio_element_states(
    source: &str,
    base_dir: Option<&Path>,
) -> Result<Vec<AudioElementState>, EncodeError> {
    let document = Html::parse_document(source);
    let selector = Selector::parse("audio, video").map_err(|error| {
        EncodeError::FrameSource(format!("cannot parse audio selector: {error:?}"))
    })?;
    let mut states = Vec::new();
    for element in document.select(&selector) {
        let attributes = element.value();
        let source = audio_source_candidates(element).into_iter().next();
        let muted = attributes.attr("muted").is_some();
        let path = match source.as_deref() {
            Some(source) => {
                let lower = source.to_ascii_lowercase();
                if lower.starts_with("http:")
                    || lower.starts_with("https:")
                    || lower.starts_with("//")
                    || lower.starts_with("blob:")
                    || lower.starts_with("data:")
                {
                    if !muted {
                        return Err(EncodeError::FrameSource(format!(
                            "HTML audio source must be a local file: {source}"
                        )));
                    }
                    None
                } else {
                    let path = Path::new(source);
                    Some(if path.is_absolute() {
                        path.to_owned()
                    } else {
                        base_dir.unwrap_or_else(|| Path::new(".")).join(path)
                    })
                }
            }
            None => None,
        };
        let start_ms = attribute_time_ms(attributes, "start")?.unwrap_or(0);
        let offset_ms = attribute_time_ms(attributes, "offset")?.unwrap_or(0);
        let duration_ms = attribute_time_ms(attributes, "duration")?;
        let volume = attributes
            .attr("data-volume")
            .map(str::parse::<f32>)
            .transpose()
            .map_err(|_| {
                EncodeError::FrameSource(format!(
                    "invalid data-volume on audio {}",
                    source.as_deref().unwrap_or("<none>")
                ))
            })?
            .unwrap_or(1.0);
        if !volume.is_finite() || !(0.0..=4.0).contains(&volume) {
            return Err(EncodeError::FrameSource(format!(
                "audio data-volume must be finite and within 0..=4: {volume}"
            )));
        }
        let revision = |name: &str| -> Result<u64, EncodeError> {
            attributes
                .attr(name)
                .map(|value| {
                    value.parse::<u64>().map_err(|_| {
                        EncodeError::FrameSource(format!("invalid {name} value: {value}"))
                    })
                })
                .transpose()
                .map(Option::unwrap_or_default)
        };
        states.push(AudioElementState {
            path,
            start_ms,
            offset_ms,
            duration_ms,
            volume,
            looped: attributes.attr("loop").is_some(),
            muted,
            source_revision: revision("data-rw-source-revision")?,
            seek_revision: revision("data-rw-seek-revision")?,
        });
    }
    Ok(states)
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
    use super::{AudioTrack, compile_runtime_audio_entries, parse_audio_tracks};
    use std::path::Path;

    fn compile(markup: &[&str]) -> Vec<AudioTrack> {
        let frames = markup
            .iter()
            .map(|state| vec![(7, (*state).to_owned())])
            .collect::<Vec<_>>();
        compile_runtime_audio_entries(&frames, 10, Some(Path::new("assets")))
            .unwrap()
            .into_iter()
            .map(|entry| entry.track)
            .collect()
    }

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

    #[test]
    fn compiles_gain_mute_and_resume_as_piecewise_audio() {
        let frames = [
            r#"<audio src="a.wav" data-volume="0.5" data-rw-source-revision="1"></audio>"#,
            r#"<audio src="a.wav" data-volume="0.5" data-rw-source-revision="1"></audio>"#,
            r#"<audio src="a.wav" data-volume="1" data-rw-source-revision="1"></audio>"#,
            r#"<audio src="a.wav" data-volume="1" data-rw-source-revision="1"></audio>"#,
            r#"<audio src="a.wav" data-volume="1" muted data-rw-source-revision="1"></audio>"#,
            r#"<audio src="a.wav" data-volume="1" data-rw-source-revision="1"></audio>"#,
            r#"<audio src="a.wav" data-volume="1" data-rw-source-revision="1"></audio>"#,
            r#"<audio src="a.wav" data-volume="1" data-rw-source-revision="1"></audio>"#,
        ];
        assert_eq!(
            compile(&frames),
            vec![
                AudioTrack {
                    path: Path::new("assets/a.wav").to_owned(),
                    start_ms: 0,
                    offset_ms: 0,
                    duration_ms: Some(200),
                    volume: 0.5,
                    looped: false,
                },
                AudioTrack {
                    path: Path::new("assets/a.wav").to_owned(),
                    start_ms: 200,
                    offset_ms: 200,
                    duration_ms: Some(200),
                    volume: 1.0,
                    looped: false,
                },
                AudioTrack {
                    path: Path::new("assets/a.wav").to_owned(),
                    start_ms: 500,
                    offset_ms: 500,
                    duration_ms: Some(300),
                    volume: 1.0,
                    looped: false,
                },
            ]
        );
    }

    #[test]
    fn compiles_source_replacements_and_runtime_seeks_from_their_epoch() {
        let frames = [
            r#"<audio src="a.wav" data-rw-source-revision="1"></audio>"#,
            r#"<audio src="a.wav" data-rw-source-revision="1"></audio>"#,
            r#"<audio src="b.wav" data-rw-source-revision="1"></audio>"#,
            r#"<audio src="b.wav" data-rw-source-revision="1"></audio>"#,
            r#"<audio src="b.wav" data-offset="0.1" data-rw-source-revision="1" data-rw-seek-revision="1"></audio>"#,
            r#"<audio src="b.wav" data-offset="0.1" data-rw-source-revision="1" data-rw-seek-revision="1"></audio>"#,
            r#"<audio src="b.wav" data-rw-source-revision="2"></audio>"#,
            r#"<audio src="b.wav" data-rw-source-revision="2"></audio>"#,
        ];
        assert_eq!(
            compile(&frames),
            vec![
                AudioTrack {
                    path: Path::new("assets/a.wav").to_owned(),
                    start_ms: 0,
                    offset_ms: 0,
                    duration_ms: Some(200),
                    volume: 1.0,
                    looped: false,
                },
                AudioTrack {
                    path: Path::new("assets/b.wav").to_owned(),
                    start_ms: 200,
                    offset_ms: 0,
                    duration_ms: Some(200),
                    volume: 1.0,
                    looped: false,
                },
                AudioTrack {
                    path: Path::new("assets/b.wav").to_owned(),
                    start_ms: 400,
                    offset_ms: 100,
                    duration_ms: Some(200),
                    volume: 1.0,
                    looped: false,
                },
                AudioTrack {
                    path: Path::new("assets/b.wav").to_owned(),
                    start_ms: 600,
                    offset_ms: 0,
                    duration_ms: Some(200),
                    volume: 1.0,
                    looped: false,
                },
            ]
        );
    }
}
