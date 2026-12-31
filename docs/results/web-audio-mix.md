# Declarative HTML audio timeline and mixing

`rweave render-web` and MCP `render_web` now turn static HTML `<audio src>` elements into
an offline audio timeline. The existing external `--audio` remains supported; when both
are present, FFmpeg mixes the external input and HTML tracks into the same AAC stream.

## Authoring contract

Each local-file `<audio>` element supports:

- `src`: local audio path resolved relative to the HTML file. Remote, Blob and data URLs
  return an explicit frame-source error.
- `data-start` seconds or `data-start-ms`: timeline delay; default zero.
- `data-offset` seconds or `data-offset-ms`: source trim offset; default zero.
- `data-duration` seconds or `data-duration-ms`: played length. A looped track defaults
  to the remaining video duration when this is omitted.
- `data-volume`: linear gain in `0..=4`; default one. Zero-volume and `muted` tracks are
  ignored. Invalid or non-finite values return an error.
- `loop`: repeats the local input, including after its first source pass.

Tracks are resampled and normalized to 48kHz stereo float, trimmed, gained, delayed and
mixed without destructive normalization. The result is padded with silence to the video
duration, written as PCM, and muxed to AAC with the H.264 picture. Temporary mixed WAV
files are removed on return or error and do not depend on the caller's output extension.

This is a declarative offline composition boundary. It does not implement live
`HTMLAudioElement` playback, Web Audio API graphs, crossfades, remote media, `<source>`
fallback selection or dynamic audio inserted after document parsing. Scene JSON audio
graphs remain separate.

## Release evidence

`python scripts/audio_mix_probe.py --cli target/release/rweave.exe` generates two WAV
inputs and a 160x90, 10fps, six-frame scripted page. Track A is 440Hz at amplitude 0.4,
gain 0.5, played for 0.3s. Track B is 880Hz at amplitude 0.2, delayed to 0.2s and played
for 0.25s. The video duration is 0.6s.

The release CLI produced an 8,375-byte MP4 with a 160x90 H.264 stream of six frames and
a stereo 48kHz AAC stream; both durations are exactly 0.6s. FFmpeg decoded 28,800 mono
samples. Windowed Fourier amplitudes were:

| Window | 440Hz amplitude | 880Hz amplitude | RMS |
|---|---:|---:|---:|
| Track A only, 0.04-0.15s | 0.19984 | 0.00104 | 0.14119 |
| Overlap, 0.23-0.29s | 0.19825 | 0.19786 | 0.19904 |
| Track B only, 0.34-0.42s | 0.00110 | 0.19990 | 0.14137 |
| Silence tail, 0.50-0.57s | 0.00000 | 0.00000 | 0.00000 |

The 440Hz gain matches the requested 0.4 × 0.5 = 0.2 amplitude, the delayed 880Hz track
appears only in its window, and padding preserves the full video duration. A second
10,414-byte loop encode repeats the 880Hz track at RMS 0.07068, 0.07073 and 0.07072 in
three windows after its first source pass, with RMS zero before `data-start` and
0.000034 in the final tail.

Raw output, receipts and decoded spectral values are in
[web-audio-mix.json](web-audio-mix.json). The timings in that file are a single small
CLI smoke, not a general performance claim. This stage adds no model-token measurement.
