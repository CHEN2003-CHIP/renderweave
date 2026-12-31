#!/usr/bin/env node
// Repeatable paired Rust CPU/GPU benchmark for a Three.js fixture.
// The executable emits full RGB frames and per-frame release timings; this harness
// preserves every sample, compares complete final frames and writes one raw summary.

import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { arch, platform } from 'node:os';
import { join, resolve } from 'node:path';

function parseArguments(argv) {
  const result = {};
  for (let index = 0; index < argv.length; index += 2) {
    if (!argv[index]?.startsWith('--') || argv[index + 1] === undefined) {
      throw new Error(`bad argument near ${argv[index] ?? '<end>'}`);
    }
    result[argv[index].slice(2)] = argv[index + 1];
  }
  return result;
}

function positiveNumber(value, fallback, name) {
  const parsed = Number(value ?? fallback);
  if (!Number.isFinite(parsed) || parsed <= 0) throw new Error(`${name} must be positive`);
  return parsed;
}

function median(values) {
  if (values.length === 0) throw new Error('median requires at least one sample');
  const sorted = [...values].sort((left, right) => left - right);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 0 ? (sorted[middle - 1] + sorted[middle]) / 2 : sorted[middle];
}

function rounded(value) {
  return Number(value.toFixed(6));
}

function parsePpm(path, expectedWidth, expectedHeight) {
  const bytes = readFileSync(path);
  const header = /^P6\s+(\d+)\s+(\d+)\s+255\s/.exec(bytes.toString('ascii', 0, Math.min(bytes.length, 80)));
  if (!header) throw new Error(`invalid P6 header: ${path}`);
  const width = Number(header[1]);
  const height = Number(header[2]);
  const offset = Buffer.byteLength(header[0], 'ascii');
  if (width !== expectedWidth || height !== expectedHeight || bytes.length - offset !== width * height * 3) {
    throw new Error(`unexpected PPM dimensions or payload: ${path}`);
  }
  return { bytes, offset, width, height };
}

function comparePpm(cpuPath, gpuPath, width, height) {
  const cpu = parsePpm(cpuPath, width, height);
  const gpu = parsePpm(gpuPath, width, height);
  let differentPixels = 0;
  let differentChannels = 0;
  let maximumChannelDifference = 0;
  let absoluteDifference = 0;
  let channelsOverOneLevel = 0;
  let channelsOverFourLevels = 0;
  let channelsOverSixteenLevels = 0;
  for (let pixel = 0; pixel < width * height; pixel++) {
    let different = false;
    for (let channel = 0; channel < 3; channel++) {
      const index = pixel * 3 + channel;
      const difference = Math.abs(cpu.bytes[cpu.offset + index] - gpu.bytes[gpu.offset + index]);
      if (difference !== 0) {
        different = true;
        differentChannels++;
        absoluteDifference += difference;
        maximumChannelDifference = Math.max(maximumChannelDifference, difference);
        if (difference > 1) channelsOverOneLevel++;
        if (difference > 4) channelsOverFourLevels++;
        if (difference > 16) channelsOverSixteenLevels++;
      }
    }
    if (different) differentPixels++;
  }
  return {
    compared_final_frame: true,
    width,
    height,
    different_pixels: differentPixels,
    different_pixels_percent: rounded(differentPixels * 100 / (width * height)),
    different_channels: differentChannels,
    maximum_channel_difference: maximumChannelDifference,
    mean_absolute_channel_difference: rounded(absoluteDifference / (width * height * 3)),
    channels_over_one_level: channelsOverOneLevel,
    channels_over_four_levels: channelsOverFourLevels,
    channels_over_sixteen_levels: channelsOverSixteenLevels,
  };
}

function runBenchmark(exe, three, fixture, width, height, frames, fps, outDir, gpu, gpuReconcile, gpuDefer) {
  mkdirSync(outDir, { recursive: true });
  const environment = { ...process.env };
  delete environment.RW_GPU_FRAGMENTS;
  delete environment.RW_GPU_RECONCILE;
  delete environment.RW_GPU_DEFER_BLEND;
  if (gpu) {
    environment.RW_GPU_FRAGMENTS = '1';
    if (gpuReconcile) environment.RW_GPU_RECONCILE = '1';
    if (gpuDefer) environment.RW_GPU_DEFER_BLEND = '1';
  }
  const executed = spawnSync(exe, [
    three.replaceAll('\\', '/'), fixture, String(width), String(height), String(frames), String(fps), outDir,
  ], { env: environment, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 });
  if (executed.error) throw executed.error;
  if (executed.status !== 0) throw new Error(`rust benchmark failed (${executed.status}): ${executed.stderr || executed.stdout}`);
  const lines = executed.stdout.trim().split(/\r?\n/).filter(Boolean);
  if (lines.length === 0) throw new Error('rust benchmark emitted no JSON');
  return JSON.parse(lines.at(-1));
}

const args = parseArguments(process.argv.slice(2));
const width = positiveNumber(args.width, 640, 'width');
const height = positiveNumber(args.height, 360, 'height');
const frames = positiveNumber(args.frames, 3, 'frames');
const fps = positiveNumber(args.fps, 10, 'fps');
const runs = positiveNumber(args.runs, 3, 'runs');
if (![width, height, frames, runs].every(Number.isInteger)) throw new Error('width, height, frames and runs must be integers');
const executableInput = (args.exe ?? 'target/release/rw-web-three-bench.exe').replaceAll('\\', '/');
const threeInput = (args.three ?? 'target/e2e/three/package/build/three.module.js').replaceAll('\\', '/');
const fixtureInput = (args.fixture ?? 'fixtures/web/three-shadow.js').replaceAll('\\', '/');
if (!existsSync(executableInput)) throw new Error('benchmark executable is missing; build rw-web-three-bench in release mode');

const executable = resolve(executableInput);
const three = resolve(threeInput);
const fixture = resolve(fixtureInput);
const output = resolve(args['out-dir'] ?? 'target/bench/shadow-gpu');
const gpuReconcile = (args['gpu-reconcile'] ?? '1') !== '0';
const gpuDefer = (args['gpu-defer'] ?? '0') !== '0';
const threeBytes = readFileSync(three);
const paired = [];
for (let run = 1; run <= runs; run++) {
  const cpuDir = join(output, `cpu-${run}`);
  const gpuDir = join(output, `gpu-${run}`);
  const cpu = runBenchmark(executable, three, fixture, width, height, frames, fps, cpuDir, false, false, false);
  const gpu = runBenchmark(executable, three, fixture, width, height, frames, fps, gpuDir, true, gpuReconcile, gpuDefer);
  const finalFrame = `frame-${String(frames - 1).padStart(4, '0')}.ppm`;
  paired.push({
    run,
    cpu,
    gpu,
    render_speedup: rounded(cpu.render_ms / gpu.render_ms),
    final_frame_difference: comparePpm(join(cpuDir, finalFrame), join(gpuDir, finalFrame), width, height),
  });
  process.stderr.write(`run ${run}/${runs}: CPU ${cpu.render_ms.toFixed(3)} ms, GPU ${gpu.render_ms.toFixed(3)} ms\n`);
}

const cpuRender = paired.map(run => run.cpu.render_ms);
const gpuRender = paired.map(run => run.gpu.render_ms);
const cpuWarm = paired.flatMap(run => run.cpu.frame_ms.slice(1));
const gpuWarm = paired.flatMap(run => run.gpu.frame_ms.slice(1));
const cpuMedian = median(cpuRender);
const gpuMedian = median(gpuRender);
const cpuWarmMedian = median(cpuWarm);
const gpuWarmMedian = median(gpuWarm);
const summary = {
  benchmark: args.name ?? 'three-directional-shadow-gpu-v1',
  generated_at: new Date().toISOString(),
  environment: {
    platform: `${platform()} ${arch()}`,
    node: process.version,
    three: '0.160.0',
    three_sha256: createHash('sha256').update(threeBytes).digest('hex'),
    adapter: args.adapter ?? null,
    backend: args.backend ?? null,
    executable: executableInput,
    fixture: fixtureInput,
    renderer_flags: {
      RW_GPU_FRAGMENTS: '1',
      ...(gpuReconcile ? { RW_GPU_RECONCILE: '1' } : {}),
      ...(gpuDefer ? { RW_GPU_DEFER_BLEND: '1' } : {}),
    },
  },
  protocol: {
    width,
    height,
    frames,
    fps,
    runs,
    result_boundary: 'Rust release benchmark returns and writes the complete RGB frame; timings are in-process init and per-frame work, excluding process startup and PPM output for frame_ms/render_ms.',
    warm_frame_definition: 'All frame_ms entries after index zero across every run; excludes first-use pipeline compilation.',
  },
  paired_runs: paired,
  summary: {
    cpu_render_ms_median: rounded(cpuMedian),
    gpu_render_ms_median: rounded(gpuMedian),
    render_speedup_ratio_of_medians: rounded(cpuMedian / gpuMedian),
    paired_render_speedup_median: rounded(median(paired.map(run => run.render_speedup))),
    cpu_warm_frame_ms_median: rounded(cpuWarmMedian),
    gpu_warm_frame_ms_median: rounded(gpuWarmMedian),
    warm_frame_speedup_ratio_of_medians: rounded(cpuWarmMedian / gpuWarmMedian),
    cpu_final_hashes: [...new Set(paired.map(run => run.cpu.pixel_hash_fnv64))],
    gpu_final_hashes: [...new Set(paired.map(run => run.gpu.pixel_hash_fnv64))],
    maximum_different_pixels_percent: Math.max(...paired.map(run => run.final_frame_difference.different_pixels_percent)),
    maximum_channel_difference: Math.max(...paired.map(run => run.final_frame_difference.maximum_channel_difference)),
  },
};
mkdirSync(output, { recursive: true });
const destination = join(output, 'summary.json');
writeFileSync(destination, `${JSON.stringify(summary, null, 2)}\n`);
console.log(JSON.stringify({ destination, summary: summary.summary }, null, 2));
