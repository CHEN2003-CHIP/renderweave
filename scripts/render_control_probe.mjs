#!/usr/bin/env node
// Exercises bounded progress, cooperative cancellation and crash-safe segment reuse.

import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const argument = (name, fallback) => {
  const index = process.argv.indexOf(name);
  return index >= 0 && index + 1 < process.argv.length ? process.argv[index + 1] : fallback;
};
const binary = path.resolve(root, argument("--binary", "target/release/rweave.exe"));
const resultPath = path.resolve(root, argument("--result", "target/bench/render-control-probe.json"));
const workRoot = path.resolve(root, argument("--work-dir", "target/bench/render-control-probe"));
const ffmpeg = path.resolve(root, argument("--ffmpeg", "target/tools/ffmpeg/extracted/ffmpeg-9.1-essentials_build/bin/ffmpeg.exe"));
const fixture = path.join(root, "fixtures/web/webaudio-rich/index.html");
const gsap = path.join(root, "target/e2e/gsap.min.js");
const sleep = milliseconds => new Promise(resolve => setTimeout(resolve, milliseconds));
const sha256 = value => createHash("sha256").update(value).digest("hex");
const median = values => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)];

for (const required of [binary, ffmpeg, fixture, gsap]) {
  if (!fs.existsSync(required)) throw new Error(`missing prerequisite: ${required}`);
}
fs.rmSync(workRoot, { recursive: true, force: true });
fs.mkdirSync(workRoot, { recursive: true });

function prepare(name) {
  const directory = path.join(workRoot, name);
  fs.mkdirSync(directory, { recursive: true });
  fs.copyFileSync(fixture, path.join(directory, "index.html"));
  fs.copyFileSync(gsap, path.join(directory, "gsap.min.js"));
  return directory;
}

function filesBelow(directory) {
  if (!fs.existsSync(directory)) return [];
  const files = [];
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const target = path.join(directory, entry.name);
    if (entry.isDirectory()) files.push(...filesBelow(target));
    else files.push(target);
  }
  return files;
}

function completedSegments(cacheDirectory) {
  const rootDirectory = path.join(cacheDirectory, "encoded-v1", "segments-v1");
  if (!fs.existsSync(rootDirectory)) return [];
  const files = [];
  for (const entry of fs.readdirSync(rootDirectory, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const directory = path.join(rootDirectory, entry.name);
    for (const file of fs.readdirSync(directory)) {
      const target = path.join(directory, file);
      if (/^\d{8}-\d{8}\.mp4$/.test(file) && fs.existsSync(target.replace(/\.mp4$/, ".sha256"))) {
        files.push(target);
      }
    }
  }
  return files.sort();
}

function renderArguments(directory, options = {}) {
  const args = [
    "render-web", "--input", path.join(directory, "index.html"), "--output",
    path.join(directory, "output.mp4"), "--width", "640", "--height", "360", "--fps",
    "24", "--frames", "72", "--workers", "2", "--ffmpeg", ffmpeg, "--preset", "medium",
    "--crf", "18", "--cache-dir", path.join(directory, "cache"), "--chunk-frames", "8",
    "--progress-file", path.join(directory, "progress.json"),
  ];
  if (options.cancel) args.push("--cancel-file", path.join(directory, "cancel.marker"));
  return args;
}

function run(directory, options = {}) {
  const started = performance.now();
  const child = spawnSync(binary, renderArguments(directory, options), {
    cwd: root, encoding: "utf8", timeout: 300000, windowsHide: true,
  });
  return { child, wall_ms: Math.round(performance.now() - started), directory };
}

function readProgress(directory) {
  const file = path.join(directory, "progress.json");
  return fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, "utf8")) : null;
}

function terminateTree(child) {
  if (process.platform === "win32") {
    spawnSync("taskkill", ["/PID", String(child.pid), "/T", "/F"], { windowsHide: true });
  } else {
    try { child.kill("SIGKILL"); } catch { /* process already exited */ }
  }
}

async function spawnTracked(directory, options = {}) {
  const child = spawn(binary, renderArguments(directory, options), {
    cwd: root, windowsHide: true, stdio: ["ignore", "pipe", "pipe"],
  });
  let stdout = "";
  let stderr = "";
  let exited = false;
  let exit = null;
  child.stdout.setEncoding("utf8").on("data", value => { stdout += value; });
  child.stderr.setEncoding("utf8").on("data", value => { stderr += value; });
  const closed = new Promise(resolve => child.on("close", (code, signal) => {
    exited = true;
    exit = { code, signal };
    resolve();
  }));
  return { child, closed, get exited() { return exited; }, get exit() { return exit; }, get stdout() { return stdout; }, get stderr() { return stderr; } };
}

const controls = {
  fixture: "fixtures/web/webaudio-rich/index.html",
  fixture_sha256: sha256(fs.readFileSync(fixture)),
  gsap_sha256: sha256(fs.readFileSync(gsap)),
  width: 640, height: 360, fps: 24, frames: 72, workers: 2, chunk_frames: 8,
  preset: "medium", crf: 18,
};

process.stderr.write("render-control: uninterrupted reference\n");
const controlDirectory = prepare("control");
const control = run(controlDirectory);
if (control.child.status !== 0) throw new Error(`control render failed: ${control.child.stderr}`);
const controlReceipt = JSON.parse(control.child.stdout);
const controlBytes = fs.readFileSync(path.join(controlDirectory, "output.mp4"));
const controlDigest = sha256(controlBytes);

process.stderr.write("render-control: hard-kill after two verified segments\n");
const crashDirectory = prepare("crash-resume");
const first = await spawnTracked(crashDirectory);
const killDeadline = performance.now() + 120000;
let segmentsAtKill = [];
while (!first.exited && performance.now() < killDeadline) {
  segmentsAtKill = completedSegments(path.join(crashDirectory, "cache"));
  if (segmentsAtKill.length >= 2) break;
  await sleep(5);
}
if (first.exited) throw new Error(`crash arm finished before kill: ${first.stderr}`);
if (segmentsAtKill.length < 2) throw new Error("timed out waiting for two verified segments");
const progressAtKill = readProgress(crashDirectory);
terminateTree(first.child);
first.child.stdout.destroy();
first.child.stderr.destroy();
first.child.unref();
await Promise.race([first.closed, sleep(1000)]);
await sleep(250);
const preserved = completedSegments(path.join(crashDirectory, "cache"));
const partialFiles = filesBelow(path.join(crashDirectory, "cache", "encoded-v1", "segments-v1"))
  .filter(file => path.basename(file).startsWith(".") || path.basename(file).includes(".tmp-"));
const outputAbsentAfterKill = !fs.existsSync(path.join(crashDirectory, "output.mp4"));
if (preserved.length < 1 || !outputAbsentAfterKill) throw new Error("hard kill did not preserve the expected resumable state");

const resumed = run(crashDirectory);
if (resumed.child.status !== 0) throw new Error(`resumed render failed: ${resumed.child.stderr}`);
const resumedReceipt = JSON.parse(resumed.child.stdout);
const resumedDigest = sha256(fs.readFileSync(path.join(crashDirectory, "output.mp4")));
const resumedProgress = readProgress(crashDirectory);
if (resumedReceipt.segments_reused < 1 || resumedDigest !== controlDigest || resumedProgress?.state !== "completed") {
  throw new Error("resumed output did not match the uninterrupted reference");
}

process.stderr.write("render-control: cooperative cancellation during a live encode\n");
const cancelDirectory = prepare("cancel-live");
const live = await spawnTracked(cancelDirectory, { cancel: true });
const cancelDeadline = performance.now() + 120000;
let segmentsAtCancel = [];
let progressAtCancel = null;
while (!live.exited && performance.now() < cancelDeadline) {
  segmentsAtCancel = completedSegments(path.join(cancelDirectory, "cache"));
  progressAtCancel = readProgress(cancelDirectory);
  if (segmentsAtCancel.length >= 1 && progressAtCancel?.state === "running") break;
  await sleep(5);
}
if (live.exited) throw new Error(`cancel arm finished before cancellation: ${live.stderr}`);
if (segmentsAtCancel.length < 1 || progressAtCancel?.state !== "running") throw new Error("timed out waiting for a live cancel point");
fs.writeFileSync(path.join(cancelDirectory, "cancel.marker"), "cancel\n");
await Promise.race([live.closed, sleep(30000)]);
if (!live.exited) {
  terminateTree(live.child);
  throw new Error("cooperative cancellation did not finish within 30 seconds");
}
const cancelProgress = readProgress(cancelDirectory);
if (live.exit.code === 0 || fs.existsSync(path.join(cancelDirectory, "output.mp4")) || cancelProgress?.state !== "cancelled") {
  throw new Error(`live cancellation was not clean: ${JSON.stringify({ exit: live.exit, progress: cancelProgress, stderr: live.stderr })}`);
}

const report = {
  schema: "renderweave.render-control-probe.v1", generated_at: new Date().toISOString(),
  platform: process.platform, binary: path.relative(root, binary).replaceAll("\\", "/"),
  binary_sha256: sha256(fs.readFileSync(binary)), controls,
  uninterrupted: { wall_ms: control.wall_ms, receipt: controlReceipt, sha256: controlDigest },
  crash_resume: {
    kill_mechanism: process.platform === "win32" ? "taskkill /PID <pid> /T /F" : "SIGKILL child",
    progress_before_kill: progressAtKill, segments_at_kill: segmentsAtKill.length,
    preserved_verified_segments: preserved.length, partial_files_after_kill: partialFiles.length,
    output_absent_after_kill: outputAbsentAfterKill, resumed_wall_ms: resumed.wall_ms,
    resumed_receipt: resumedReceipt, resumed_progress: resumedProgress,
    sha256: resumedDigest, identical_to_uninterrupted: resumedDigest === controlDigest,
  },
  live_cancel: {
    progress_before_marker: progressAtCancel, completed_segments_before_marker: segmentsAtCancel.length,
    exit: live.exit, stderr: live.stderr.trim(), final_progress: cancelProgress,
    output_absent: !fs.existsSync(path.join(cancelDirectory, "output.mp4")),
  },
  checks: {
    progress_completed: controlReceipt.frames === 72 && readProgress(controlDirectory)?.state === "completed",
    crash_resume_reused_verified_segments: resumedReceipt.segments_reused >= 1,
    crash_resume_byte_identical: resumedDigest === controlDigest,
    live_cancel_removed_publication: !fs.existsSync(path.join(cancelDirectory, "output.mp4")),
    live_cancel_reported_terminal_state: cancelProgress?.state === "cancelled",
  },
};
fs.mkdirSync(path.dirname(resultPath), { recursive: true });
fs.writeFileSync(resultPath, `${JSON.stringify(report, null, 2)}\n`);
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
if (Object.values(report.checks).some(value => !value)) process.exitCode = 1;
