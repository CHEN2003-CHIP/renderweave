# Runtime-created HTML audio in the offline mix

Scripts can now create and connect audio with document.createElement('audio') or
new Audio(src), then set src, volume, muted, loop, currentTime, and timeline attributes
before rendering. The engine runs document initialization once, reads the connected
audio/video nodes from the real Blitz DOM, and passes that state to the offline mixer.
A detached node is not included.

The release probe starts with no audio tags. Its script creates and appends a voice
element, replaces an intermediate invalid src before append, sets volume 0.5 and
currentTime = 0.15, then creates a looping Audio bed at volume 0.25. It also appends
then removes one sound and appends a muted sound. Both excluded files do not exist on
disk, so accidentally mixing either would fail resolution.

## Measured output

The 160x90, 10 fps, 12-frame page produced a 1.2-second H.264 main video and exact
1.2-second stereo 48 kHz AAC output. The decoded PCM contained 57,600 mono samples for
spectral analysis.

| Window | Expected content | Measurement |
|---|---|---|
| 0.02–0.15 s | silence before delayed tracks | RMS 0 |
| 0.24–0.34 s | voice after source seek | 660 Hz **0.200008**; 440 Hz 0.00000153 |
| 0.65–0.85 s | voice plus looping bed | 660 Hz **0.199995**; 880 Hz **0.059989** |
| 0.90–1.00 s | second bed source pass only | 880 Hz **0.059993**; 660 Hz 0.00000038 |
| 1.08–1.18 s | silence after both visible durations | RMS 0.00000050 |

The source starts with 150 ms of 440 Hz and continues with 660 Hz. Setting runtime
currentTime = 0.15 removes the opening tone: the first active window contains
0.200008 amplitude at 660 Hz and only 0.00000153 at 440 Hz. The bed repeats beyond
its 0.3-second source with stable 0.05999 output amplitude. The bed/voice amplitude
ratio is **0.299952**, matching the requested 0.25/0.5 gains times the 0.24/0.4 source
amplitudes. The largest amplitude at either excluded tone, 220 Hz or 330 Hz, was
**0.00000124**. All twelve assertions passed.

The identical source rendered with two independent workers produced the same
**18,625-byte MP4** and SHA-256
24fd1f3f53f1fe6e4fb07d1a972ef1be952bca64b1762517014a1d0f8177bf94 as the single-worker
output. This checks deterministic frame/audio assembly; its short timings are not a
parallel-speedup claim.

The artifact-cache path stores both the mixed-audio content key and a raw
source/dependency alias. A fresh cold cache render took 166 ms in the CLI receipt; the
next process returned artifact_cache_hit: true in **5 ms** with the same SHA-256 and
bytes. External wall including process startup was 245.7 ms cold and 92.8 ms warm.
These startup-heavy numbers only prove the fast path and byte identity on this fixture;
they are not a general cache speedup claim.

Changing only the WAV bytes invalidated that warm alias: the next render was a miss,
reported 12 frame writes, changed the MP4 from 18,625 to 18,570 bytes, and produced a
different SHA-256. Static HTML audio, surrounding classic-script literals, module
references and inline script media literals now enter dependency hashes. The alias is
published only when every mixed audio path was actually tracked; dynamic paths the
scanner cannot establish safely retain only the canonical mixed-content key.

The existing declarative audio probe was rerun after the mixer change and still passed:
six frames at 160x90 produced exact 0.6-second video/audio, 440 Hz and 880 Hz overlap,
requested gain, silence outside active windows and loop repetition.

## Mixer correction

The new probe exposed a real edge case in the existing mixer. With FFmpeg 9.1, when all
audible tracks were delayed through adelay, direct amix processing could terminate
after the delay prefix and leave a truncated, silent WAV. The encoder then saw a closed
input pipe.

The mixer now starts with a stereo anullsrc anchor spanning the video duration, mixes
delayed tracks onto that defined timeline, and trims the final result back to the exact
video duration. The test above verifies both delayed voice and looped bed content, and
the old static-track probe confirms no regression for an undelayed first track.

## Runtime mapping and boundary

HTMLAudioElement.volume maps to the existing data-volume gain control; muted and loop
map to their boolean attributes. Initialization-time currentTime maps to the offline
source offset and data-start/data-duration control visible placement. Audio(src)
returns a real connected-capable element. play(), pause() and paused maintain the
script-visible flag, but playback promises are not used to gate the deterministic
offline timeline.

This stage snapshots connected nodes after initialization, before mixing. The later
[frame-sampled automation report](audio-timeline-automation.md) covers source, gain,
mute, seek and connection changes from __rw_set_time. Continuous sub-frame curves, full
HTML media-event/clock behavior, MediaElementAudioSourceNode and Web Audio graphs
remain open. Remote sources are still rejected. The stage adds no language-model call,
token percentage or general performance claim.

Raw values, exact commands, receipts and all twelve checks are in
[runtime-audio-mix.json](runtime-audio-mix.json). Reproduce with:

~~~sh
cargo build --release -p renderweave-cli --bin rweave
python scripts/runtime_audio_mix_probe.py
~~~
