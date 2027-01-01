#!/usr/bin/env node
// Paired end-to-end benchmark: RenderWeave Rust web runtime versus pinned HyperFrames.

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import { homedir, release as osRelease, totalmem, cpus } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function argument(name, fallback) {
  const index = process.argv.indexOf(name);
  return index >= 0 && index + 1 < process.argv.length ? process.argv[index + 1] : fallback;
}

function numericArgument(name) {
  const index = process.argv.indexOf(name);
  if (index < 0) return null;
  const raw = process.argv[index + 1];
  if (raw === undefined || raw.startsWith("--")) throw new Error(`${name} requires a numeric value`);
  const value = Number(raw);
  if (!Number.isFinite(value)) throw new Error(`${name} must be a finite number`);
  return value;
}

const fixture = path.resolve(root, argument("--fixture", "fixtures/web/media-rich"));
const width = Number.parseInt(argument("--width", "640"), 10);
const height = Number.parseInt(argument("--height", "360"), 10);
const fps = Number.parseInt(argument("--fps", "24"), 10);
const frames = Number.parseInt(argument("--frames", "36"), 10);
const duration = Number(argument("--duration", "1.5"));
const crf = Number.parseInt(argument("--crf", "18"), 10);

const repetitions = Number.parseInt(argument("--repetitions", "3"), 10);
const timeoutMs = Number.parseInt(argument("--timeout-ms", "300000"), 10);
const workRoot = path.resolve(root, argument("--work-dir", "target/bench/media-rich-web"));
const resultPath = path.resolve(root, argument("--result", "docs/results/web-media-rich-benchmark.json"));
const renderweave = path.resolve(root, argument("--renderweave", "target/release/rweave.exe"));
const ffmpeg = path.resolve(root, argument(
  "--ffmpeg",
  "target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe",
));
const ffprobe = path.resolve(root, argument("--ffprobe", path.join(path.dirname(ffmpeg), "ffprobe.exe")));
const gsap = path.resolve(root, argument("--gsap", "target/e2e/gsap.min.js"));
const arms = argument("--arms", "renderweave,hyperframes").split(",").filter(Boolean);
const gateThresholds = {
  minSsim: numericArgument("--min-ssim"),
  minPsnrDb: numericArgument("--min-psnr-db"),
  minSpeedup: numericArgument("--min-speedup"),
  minSizeReductionPercent: numericArgument("--min-size-reduction-percent"),
};
const requireDeterministic = process.argv.includes("--require-deterministic");

function installedHyperframesModules() {
  const npxRoot = path.join(root, "target/tools/npm-cache/_npx");
  if (!fs.existsSync(npxRoot)) return "";
  for (const entry of fs.readdirSync(npxRoot, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const modules = path.join(npxRoot, entry.name, "node_modules");
    const manifest = path.join(modules, "hyperframes/package.json");
    if (fs.existsSync(manifest) && JSON.parse(fs.readFileSync(manifest, "utf8")).version === "0.10.81") {
      return modules;
    }
  }
  return "";
}

const modules = path.resolve(argument(
  "--hyperframes-modules",
  process.env.RW_HYPERFRAMES_MODULES || installedHyperframesModules() || "target/tools/missing-hyperframes",
));
const hyperframesMain = path.join(modules, "hyperframes/bin/hyperframes.mjs");

function cachedHyperframesBrowser() {
  const directory = path.join(homedir(), ".cache/hyperframes/chrome/chrome-headless-shell");
  if (!fs.existsSync(directory)) return "";
  const pending = [directory];
  while (pending.length) {
    const current = pending.pop();
    for (const entry of fs.readdirSync(current, { withFileTypes: true })) {
      const candidate = path.join(current, entry.name);
      if (entry.isDirectory()) pending.push(candidate);
      else if (/^chrome-headless-shell(\.exe)?$/i.test(entry.name)) return candidate;
    }
  }
  return "";
}

const browser = path.resolve(argument(
  "--hyperframes-browser",
  process.env.RW_HYPERFRAMES_BROWSER || cachedHyperframesBrowser() || "target/tools/missing-chrome",
));

if (!Number.isSafeInteger(repetitions) || repetitions < 1) throw new Error("--repetitions must be positive");
if (!Number.isFinite(timeoutMs) || timeoutMs < 1000) throw new Error("--timeout-ms must be at least 1000");
for (const [name, value] of Object.entries({ width, height, fps, frames, crf })) {
  if (!Number.isSafeInteger(value) || value < 1) throw new Error(`--${name} must be a positive integer`);
}
if (crf > 51) throw new Error("--crf must be within 0..=51");
if (!Number.isFinite(duration) || duration <= 0) throw new Error("--duration must be positive");
if (gateThresholds.minSsim !== null && (gateThresholds.minSsim < 0 || gateThresholds.minSsim > 1)) {
  throw new Error("--min-ssim must be within 0..=1");
}
if (gateThresholds.minPsnrDb !== null && gateThresholds.minPsnrDb < 0) {
  throw new Error("--min-psnr-db must not be negative");
}
if (gateThresholds.minSpeedup !== null && gateThresholds.minSpeedup < 0) {
  throw new Error("--min-speedup must not be negative");
}
if (gateThresholds.minSizeReductionPercent !== null && gateThresholds.minSizeReductionPercent < 0) {
  throw new Error("--min-size-reduction-percent must not be negative");
}
if (!arms.length || arms.some((arm) => !["renderweave", "hyperframes"].includes(arm))) {
  throw new Error("--arms may contain renderweave and hyperframes");
}
if (new Set(arms).size !== arms.length) throw new Error("--arms must not contain duplicates");
if (arms.includes("hyperframes") && !fs.existsSync(hyperframesMain)) {
  throw new Error(`pinned HyperFrames 0.10.81 CLI is missing: ${hyperframesMain}`);
}
if (arms.includes("hyperframes") && !fs.existsSync(browser)) {
  throw new Error(`cached HyperFrames browser is missing: ${browser}`);
}
for (const required of [fixture, renderweave, ffmpeg, ffprobe, gsap]) {
  if (!fs.existsSync(required)) throw new Error(`required prerequisite is missing: ${required}`);
}

function sha256(value) {
  return createHash("sha256").update(value).digest("hex");
}

function relative(file) {
  return path.relative(root, file).replaceAll("\\", "/");
}

function execute(command, args, options = {}) {
  const started = performance.now();
  const child = spawnSync(command, args, {
    cwd: options.cwd || root,
    env: options.env || process.env,
    encoding: options.encoding === undefined ? "utf8" : options.encoding,
    maxBuffer: options.maxBuffer || 256 * 1024 * 1024,
    timeout: options.timeoutMs || timeoutMs,
    windowsHide: true,
  });
  return { child, wallMs: Math.round(performance.now() - started) };
}

function copyTree(source, destination) {
  fs.mkdirSync(destination, { recursive: true });
  for (const entry of fs.readdirSync(source, { withFileTypes: true })) {
    const from = path.join(source, entry.name);
    const to = path.join(destination, entry.name);
    if (entry.isDirectory()) copyTree(from, to);
    else fs.copyFileSync(from, to);
  }
}

function removeTree(target) {
  if (!fs.existsSync(target)) return;
  const stat = fs.lstatSync(target);
  if (stat.isSymbolicLink()) {
    fs.unlinkSync(target);
    return;
  }
  if (!stat.isDirectory()) {
    fs.unlinkSync(target);
    return;
  }
  for (const entry of fs.readdirSync(target)) removeTree(path.join(target, entry));
  fs.rmdirSync(target);
}

function prepareRun(arm, runDirectory) {
  fs.mkdirSync(runDirectory, { recursive: true });
  copyTree(fixture, runDirectory);
  fs.copyFileSync(gsap, path.join(runDirectory, "assets/gsap.min.js"));
  if (arm === "renderweave") return;
  fs.symlinkSync(modules, path.join(runDirectory, "node_modules"), "junction");
  fs.writeFileSync(path.join(runDirectory, "package.json"), `${JSON.stringify({
    name: "renderweave-media-rich-hyperframes-benchmark",
    private: true,
    type: "module",
  }, null, 2)}\n`);
  fs.writeFileSync(path.join(runDirectory, "hyperframes.json"), `${JSON.stringify({
    $schema: "https://hyperframes.heygen.com/schema/hyperframes.json",
    registry: "https://raw.githubusercontent.com/heygen-com/hyperframes/main/registry",
    paths: { blocks: "compositions", components: "compositions/components", assets: "assets" },
    media: { autoProxy: false },
  }, null, 2)}\n`);
}

function hyperframesEnvironment(runDirectory) {
  const cache = path.join(runDirectory, ".hf-cache");
  const temporary = path.join(runDirectory, ".temp");
  fs.mkdirSync(cache, { recursive: true });
  fs.mkdirSync(temporary, { recursive: true });
  const environment = {
    ...process.env,
    HYPERFRAMES_BROWSER_PATH: browser,
    HYPERFRAMES_FFMPEG_PATH: ffmpeg,
    HYPERFRAMES_FFPROBE_PATH: ffprobe,
    HYPERFRAMES_CACHE_DIR: cache,
    HYPERFRAMES_RENDER_LOCK: "off",
    TEMP: temporary,
    TMP: temporary,
  };
  const pathKey = Object.keys(environment).find((key) => key.toLowerCase() === "path") || "PATH";
  environment[pathKey] = `${path.dirname(ffmpeg)}${path.delimiter}${environment[pathKey] || ""}`;
  return environment;
}

function inspectMedia(file) {
  if (!fs.existsSync(file)) throw new Error(`render did not produce ${file}`);
  const probe = execute(ffprobe, [
    "-v", "error", "-count_frames", "-show_entries",
    "stream=index,codec_type,codec_name,width,height,r_frame_rate,avg_frame_rate,nb_read_frames,duration,channels,sample_rate:format=duration,size",
    "-of", "json", file,
  ], { timeoutMs: 60000 });
  if (probe.child.status !== 0) throw new Error(`ffprobe failed: ${probe.child.stderr || probe.child.error}`);
  const parsed = JSON.parse(probe.child.stdout);
  const video = parsed.streams.find((stream) => stream.codec_type === "video");
  const audio = parsed.streams.find((stream) => stream.codec_type === "audio");
  if (!video) throw new Error("ffprobe found no video stream");
  const decode = execute(ffmpeg, ["-v", "error", "-i", file, "-map", "0:v:0", "-map", "0:a:0", "-f", "null", "-"], {
    timeoutMs: 60000,
  });
  const metadata = {
    codec: video.codec_name,
    width: Number(video.width),
    height: Number(video.height),
    frame_rate: video.r_frame_rate,
    average_frame_rate: video.avg_frame_rate,
    frames: Number(video.nb_read_frames),
    video_duration_seconds: Number(video.duration),
    container_duration_seconds: Number(parsed.format.duration),
    audio_codec: audio?.codec_name || null,
    audio_channels: audio ? Number(audio.channels) : null,
    audio_sample_rate: audio ? Number(audio.sample_rate) : null,
    audio_duration_seconds: audio ? Number(audio.duration) : null,
    bytes: fs.statSync(file).size,
    sha256: sha256(fs.readFileSync(file)),
    decoded: decode.child.status === 0 && !String(decode.child.stderr || "").trim(),
  };
  if (!metadata.decoded) throw new Error(`full video+audio decode failed: ${decode.child.stderr || decode.child.error}`);
  if (metadata.codec !== "h264" || metadata.width !== width || metadata.height !== height) {
    throw new Error(`unexpected video format: ${JSON.stringify(metadata)}`);
  }
  if (metadata.frames !== frames || Math.abs(metadata.container_duration_seconds - duration) > 0.002) {
    throw new Error(`unexpected frame count or duration: ${JSON.stringify(metadata)}`);
  }
  if (metadata.audio_codec !== "aac" || metadata.audio_channels !== 2 || metadata.audio_sample_rate !== 48000) {
    throw new Error(`unexpected audio format: ${JSON.stringify(metadata)}`);
  }
  return metadata;
}

function rms(samples, sampleRate, start, end) {
  const first = Math.max(0, Math.floor(start * sampleRate));
  const last = Math.min(samples.length, Math.floor(end * sampleRate));
  let sum = 0;
  for (let index = first; index < last; index += 1) sum += samples[index] * samples[index];
  return Math.sqrt(sum / Math.max(1, last - first));
}

function analyzeAudio(file) {
  const decoded = execute(ffmpeg, [
    "-v", "error", "-i", file, "-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "pipe:1",
  ], { encoding: null, timeoutMs: 60000 });
  if (decoded.child.status !== 0) throw new Error(`audio PCM decode failed: ${decoded.child.stderr || decoded.child.error}`);
  const raw = decoded.child.stdout;
  const samples = new Float32Array(raw.buffer, raw.byteOffset, Math.floor(raw.byteLength / 4));
  const sampleRate = 48000;
  const start = Math.floor(0.25 * sampleRate);
  const count = Math.floor(1.0 * sampleRate);
  let real = 0;
  let imaginary = 0;
  for (let index = 0; index < count; index += 1) {
    const angle = 2 * Math.PI * 440 * index / sampleRate;
    real += samples[start + index] * Math.cos(angle);
    imaginary -= samples[start + index] * Math.sin(angle);
  }
  const activeRms = rms(samples, sampleRate, 0.25, 1.25);
  const toneAmplitude = 2 * Math.hypot(real, imaginary) / count;
  const toneRatio = activeRms > 0 ? toneAmplitude / (activeRms * Math.sqrt(2)) : 0;
  return {
    decoded_samples: samples.length,
    rms_before_start: rms(samples, sampleRate, 0, 0.07),
    rms_active: activeRms,
    rms_after_end: rms(samples, sampleRate, 1.43, 1.5),
    tone_440hz_amplitude: toneAmplitude,
    tone_440hz_purity: toneRatio,
  };
}

function runRender(arm, repetition) {
  const runDirectory = path.join(workRoot, arm, `run-${String(repetition).padStart(2, "0")}`);
  prepareRun(arm, runDirectory);
  const output = path.join(runDirectory, "output.mp4");
  let command;
  let args;
  let environment = process.env;
  let recordedCommand;
  if (arm === "renderweave") {
    command = renderweave;
    args = [
      "render-web", "--input", path.join(runDirectory, "index.html"), "--output", output,
      "--width", String(width), "--height", String(height), "--fps", String(fps), "--frames", String(frames),
      "--workers", "1", "--ffmpeg", ffmpeg, "--preset", "medium", "--crf", String(crf),
    ];
    recordedCommand = [
      "rweave", "render-web", "--input", "$RUN/index.html", "--output", "$RUN/output.mp4",
      "--width", String(width), "--height", String(height), "--fps", String(fps), "--frames", String(frames),
      "--workers", "1", "--ffmpeg", "$FFMPEG", "--preset", "medium", "--crf", String(crf),
    ];
  } else {
    command = process.execPath;
    args = [
      hyperframesMain, "render", "--quality", "looks", "--crf", String(crf), "--workers", "1",
      "--no-browser-gpu", "--no-wait", "--output", output, runDirectory,
    ];
    environment = hyperframesEnvironment(runDirectory);
    recordedCommand = [
      "node", "$HYPERFRAMES_0_10_81/hyperframes.mjs", "render", "--quality", "looks", "--crf", String(crf),
      "--workers", "1", "--no-browser-gpu", "--no-wait", "--output", "$RUN/output.mp4", "$RUN",
    ];
  }
  const measurement = execute(command, args, { cwd: runDirectory, env: environment });
  fs.writeFileSync(path.join(runDirectory, "stdout.log"), measurement.child.stdout || "");
  fs.writeFileSync(path.join(runDirectory, "stderr.log"), measurement.child.stderr || "");
  const result = {
    arm,
    repetition,
    exit_code: measurement.child.status,
    signal: measurement.child.signal || null,
    wall_ms: measurement.wallMs,
    success: false,
    stdout_log: relative(path.join(runDirectory, "stdout.log")),
    stderr_log: relative(path.join(runDirectory, "stderr.log")),
  };
  if (measurement.child.error) result.process_error = measurement.child.error.message;
  if (measurement.child.status !== 0) return result;
  try {
    result.media = inspectMedia(output);
    result.audio = analyzeAudio(output);
    if (arm === "renderweave") {
      try {
        const receipt = JSON.parse(measurement.child.stdout);
        result.renderer_elapsed_ms = receipt.elapsed_ms;
        result.renderer_reported_bytes = receipt.bytes;
      } catch {
        result.process_error = "RenderWeave did not emit a JSON receipt";
        return result;
      }
    }
    result.success = result.audio.rms_active > 0.001
      && result.audio.rms_before_start < result.audio.rms_active * 0.1
      && result.audio.rms_after_end < result.audio.rms_active * 0.1
      && result.audio.tone_440hz_purity > 0.9;
    if (!result.success) result.process_error = "audio did not preserve the requested tone and silent edges";
  } catch (error) {
    result.process_error = String(error);
  }
  return result;
}

function decodeRgb(file) {
  const decoded = execute(ffmpeg, [
    "-v", "error", "-i", file, "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1",
  ], { encoding: null, timeoutMs: 120000 });
  if (decoded.child.status !== 0) throw new Error(`RGB decode failed: ${decoded.child.stderr || decoded.child.error}`);
  const expected = width * height * 3 * frames;
  if (decoded.child.stdout.byteLength !== expected) {
    throw new Error(`RGB byte count ${decoded.child.stdout.byteLength} does not equal ${expected}`);
  }
  return decoded.child.stdout;
}

function compareRgb(reference, candidate) {
  const frameBytes = width * height * 3;
  const perFrame = [];
  let squared = 0;
  let absolute = 0;
  let maximum = 0;
  let above16 = 0;
  for (let frame = 0; frame < frames; frame += 1) {
    let frameSquared = 0;
    let frameAbsolute = 0;
    const start = frame * frameBytes;
    for (let index = start; index < start + frameBytes; index += 1) {
      const difference = Math.abs(reference[index] - candidate[index]);
      frameAbsolute += difference;
      frameSquared += difference * difference;
      if (difference > maximum) maximum = difference;
      if (difference > 16) above16 += 1;
    }
    squared += frameSquared;
    absolute += frameAbsolute;
    const mseFrame = frameSquared / frameBytes;
    perFrame.push(Number((mseFrame === 0 ? 99 : 10 * Math.log10(255 * 255 / mseFrame)).toFixed(4)));
  }
  const channels = reference.byteLength;
  const mse = squared / channels;
  return {
    score_basis: "HyperFrames 0.10.81 decoded RGB is the reference; RenderWeave is the candidate",
    psnr_db: mse === 0 ? null : Number((10 * Math.log10(255 * 255 / mse)).toFixed(4)),
    mean_absolute_channel_difference: Number((absolute / channels).toFixed(6)),
    maximum_channel_difference: maximum,
    channels_above_16_levels: above16,
    channels_compared: channels,
    per_frame_psnr_db: perFrame,
    lowest_frame_psnr_db: Math.min(...perFrame),
    highest_frame_psnr_db: Math.max(...perFrame),
  };
}

function compareSsim(referencePath, candidatePath) {
  const measured = execute(ffmpeg, [
    "-hide_banner", "-i", referencePath, "-i", candidatePath,
    "-lavfi", "[0:v][1:v]ssim", "-an", "-f", "null", "-",
  ], { timeoutMs: 120000 });
  const output = `${measured.child.stdout || ""}\n${measured.child.stderr || ""}`;
  const match = /SSIM.*All:([0-9.]+)/.exec(output);
  if (measured.child.status !== 0 || !match) {
    throw new Error(`FFmpeg SSIM comparison failed: ${measured.child.stderr || measured.child.error}`);
  }
  return Number(match[1]);
}

function median(values) {
  const ordered = values.filter(Number.isFinite).sort((left, right) => left - right);
  if (!ordered.length) return null;
  const middle = Math.floor(ordered.length / 2);
  return ordered.length % 2 ? ordered[middle] : (ordered[middle - 1] + ordered[middle]) / 2;
}

function armSummary(records) {
  const successful = records.filter((record) => record.success);
  return {
    attempted: records.length,
    completed: successful.length,
    success_rate: records.length ? successful.length / records.length : 0,
    median_wall_ms: median(successful.map((record) => record.wall_ms)),
    minimum_wall_ms: successful.length ? Math.min(...successful.map((record) => record.wall_ms)) : null,
    maximum_wall_ms: successful.length ? Math.max(...successful.map((record) => record.wall_ms)) : null,
    median_renderer_elapsed_ms: median(successful.map((record) => record.renderer_elapsed_ms)),
    median_bytes: median(successful.map((record) => record.media.bytes)),
    median_audio_active_rms: median(successful.map((record) => record.audio.rms_active)),
    median_audio_440hz_purity: median(successful.map((record) => record.audio.tone_440hz_purity)),
  };
}

removeTree(workRoot);
fs.mkdirSync(workRoot, { recursive: true });
const records = [];
for (let repetition = 1; repetition <= repetitions; repetition += 1) {
  const order = repetition % 2 ? ["renderweave", "hyperframes"] : ["hyperframes", "renderweave"];
  for (const arm of order.filter((candidate) => arms.includes(candidate))) {
    process.stderr.write(`run ${repetition}/${repetitions}: ${arm}...\n`);
    const record = runRender(arm, repetition);
    records.push(record);
    process.stderr.write(`  ${record.success ? "ok" : "failed"} (${record.wall_ms} ms)\n`);
  }
}

const byArm = Object.fromEntries(["renderweave", "hyperframes"].map((arm) => [
  arm, records.filter((record) => record.arm === arm),
]));
const summaries = Object.fromEntries(Object.entries(byArm).map(([arm, values]) => [arm, armSummary(values)]));
let comparison = null;
const paired = byArm.renderweave.length > 0 && byArm.hyperframes.length > 0;
const pairedComplete = paired
  && byArm.renderweave.filter((record) => record.success).length === repetitions
  && byArm.hyperframes.filter((record) => record.success).length === repetitions;
if (pairedComplete) {
  const rw = byArm.renderweave;
  const hf = byArm.hyperframes;
  const rwReference = decodeRgb(path.join(workRoot, "renderweave/run-01/output.mp4"));
  const hfReference = decodeRgb(path.join(workRoot, "hyperframes/run-01/output.mp4"));
  const rwMedian = summaries.renderweave.median_wall_ms;
  const hfMedian = summaries.hyperframes.median_wall_ms;
  const rwBytes = summaries.renderweave.median_bytes;
  const hfBytes = summaries.hyperframes.median_bytes;
  comparison = {
    wall_time_speedup: Number((hfMedian / rwMedian).toFixed(4)),
    wall_time_reduction_percent: Number(((1 - rwMedian / hfMedian) * 100).toFixed(2)),
    output_size_reduction_percent: Number(((1 - rwBytes / hfBytes) * 100).toFixed(2)),
    ssim: compareSsim(
      path.join(workRoot, "hyperframes/run-01/output.mp4"),
      path.join(workRoot, "renderweave/run-01/output.mp4"),
    ),
    ...compareRgb(hfReference, rwReference),
  };
}

const selectedArms = arms.map((arm) => ({
  arm,
  completed: summaries[arm].completed,
  attempted: summaries[arm].attempted,
  hashes: [...new Set(byArm[arm].filter((record) => record.success).map((record) => record.media.sha256))],
}));
const gateRequested = requireDeterministic || Object.values(gateThresholds).some((value) => value !== null);
let releaseGate = null;
if (gateRequested) {
  const checks = [];
  const addCheck = (name, actual, required, passed) => checks.push({ name, actual, required, passed });
  for (const selected of selectedArms) {
    addCheck(
      `${selected.arm}.complete`,
      `${selected.completed}/${selected.attempted}`,
      `${repetitions}/${repetitions}`,
      selected.attempted === repetitions && selected.completed === repetitions,
    );
  }
  if (requireDeterministic) {
    for (const selected of selectedArms) {
      addCheck(
        `${selected.arm}.deterministic_output`,
        selected.hashes.length,
        1,
        selected.completed === repetitions && selected.hashes.length === 1,
      );
    }
  }
  const comparisons = [
    ["min_ssim", gateThresholds.minSsim, (value) => value.ssim, (actual, required) => actual >= required],
    ["min_psnr_db", gateThresholds.minPsnrDb, (value) => value.psnr_db, (actual, required) => actual >= required],
    ["min_speedup", gateThresholds.minSpeedup, (value) => value.wall_time_speedup, (actual, required) => actual >= required],
    [
      "min_size_reduction_percent",
      gateThresholds.minSizeReductionPercent,
      (value) => value.output_size_reduction_percent,
      (actual, required) => actual >= required,
    ],
  ];
  for (const [name, required, selectActual, passes] of comparisons) {
    if (required === null) continue;
    const actual = comparison ? selectActual(comparison) : null;
    addCheck(name, actual, required, actual !== null && passes(actual, required));
  }
  if (checks.some((check) => check.passed === false) && arms.length !== 2) {
    checks.push({
      name: "paired_comparison_available",
      actual: arms,
      required: ["renderweave", "hyperframes"],
      passed: false,
    });
  }
  releaseGate = {
    passed: checks.every((check) => check.passed),
    require_deterministic: requireDeterministic,
    thresholds: gateThresholds,
    checks,
  };
}

function version(command, args) {
  const result = execute(command, args, { timeoutMs: 10000 });
  return result.child.status === 0 ? String(result.child.stdout).split(/\r?\n/)[0] : null;
}

const fixtureFiles = [];
function collect(directory) {
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const target = path.join(directory, entry.name);
    if (entry.isDirectory()) collect(target);
    else if (entry.name !== "gsap.min.js") {
      fixtureFiles.push({ path: relative(target), bytes: fs.statSync(target).size, sha256: sha256(fs.readFileSync(target)) });
    }
  }
}
collect(fixture);
fixtureFiles.sort((left, right) => left.path.localeCompare(right.path));

const report = {
  schema: "renderweave.web-media-rich-benchmark.v1",
  generated_at: new Date().toISOString(),
  scope: "End-to-end software-rendered MP4 with DOM/GSAP, Canvas 2D, local webfont, CSS PNG and SVG backgrounds, responsive picture sources, local H.264 video and local WAV audio.",
  token_claim: null,
  token_note: "This render benchmark invokes no language model and makes no new token claim. Existing measured model workflow results remain separate.",
  fixture: {
    path: relative(fixture), width, height, fps, frames, duration_seconds: duration,
    gsap_sha256: sha256(fs.readFileSync(gsap)), files: fixtureFiles,
  },
  environment: {
    platform: process.platform, os_release: osRelease(), architecture: process.arch,
    cpu: cpus()[0]?.model || null, logical_cpus: cpus().length,
    total_memory_bytes: totalmem(), node: process.version,
    ffmpeg: version(ffmpeg, ["-version"]), ffprobe: version(ffprobe, ["-version"]),
    renderweave: version(renderweave, ["--version"]),
    renderweave_executable_sha256: sha256(fs.readFileSync(renderweave)),
    ffmpeg_executable_sha256: sha256(fs.readFileSync(ffmpeg)),
    hyperframes_version: "0.10.81", browser: relative(browser),
    browser_executable_sha256: sha256(fs.readFileSync(browser)),
  },
  controls: {
    repetitions, order: "alternating; repetition 1 RenderWeave then HyperFrames, repetition 2 reversed",
    workers: 1, video_codec: "h264", encoder: "libx264", crf, renderweave_preset: "medium",
    hyperframes_quality: "looks", browser_gpu: false, renderweave_cache_dir: null,
    audio: { codec: "aac", channels: 2, sample_rate_hz: 48000 },
    renderweave_command: ["rweave", "render-web", "--input", "$RUN/index.html", "--output", "$RUN/output.mp4", "--width", String(width), "--height", String(height), "--fps", String(fps), "--frames", String(frames), "--workers", "1", "--ffmpeg", "$FFMPEG", "--preset", "medium", "--crf", String(crf)],
    hyperframes_command: ["node", "$HYPERFRAMES_0_10_81/hyperframes.mjs", "render", "--quality", "looks", "--crf", String(crf), "--workers", "1", "--no-browser-gpu", "--no-wait", "--output", "$RUN/output.mp4", "$RUN"],
  },
  summaries,
  comparison,
  release_gate: releaseGate,
  runs: records,
};
fs.mkdirSync(path.dirname(resultPath), { recursive: true });
fs.writeFileSync(resultPath, `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify({ result: relative(resultPath), summaries, comparison, release_gate: releaseGate }, null, 2)}\n`);
if (records.some((record) => !record.success) || (paired && !comparison) || (releaseGate && !releaseGate.passed)) {
  process.exitCode = 1;
}
