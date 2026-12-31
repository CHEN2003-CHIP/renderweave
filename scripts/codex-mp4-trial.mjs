#!/usr/bin/env node
// Real-model edit-and-encode trials with decoded MP4 validation.

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const sceneText = fs.readFileSync(path.join(root, "fixtures/basic/scene.json"), "utf8");
const hyperframesText = fs.readFileSync(path.join(root, "fixtures/token/hyperframes-small.html"), "utf8");
const largeSceneText = fs.readFileSync(path.join(root, "fixtures/token/scene-large.json"), "utf8");
const largeHyperframesText = fs.readFileSync(path.join(root, "fixtures/token/hyperframes-large-small.html"), "utf8");
const cli = path.join(root, "target/release/rweave.exe");
const mcp = path.join(root, "target/release/rweave-mcp.exe");

function argument(name, fallback) {
  const index = process.argv.indexOf(name);
  return index >= 0 && index + 1 < process.argv.length ? process.argv[index + 1] : fallback;
}

const repetitions = Number.parseInt(argument("--repetitions", "3"), 10);
const model = argument("--model", process.env.RW_TRIAL_MODEL || "deepseek-v4-pro");
const codex = argument("--codex", process.env.RW_CODEX_BIN || "codex");
const timeoutMs = Number.parseInt(argument("--timeout-ms", "300000"), 10);
const sandbox = argument("--sandbox", "workspace-write");
if (!["read-only", "workspace-write", "danger-full-access"].includes(sandbox)) {
  throw new Error("--sandbox must be read-only, workspace-write or danger-full-access");
}
const ffmpeg = path.resolve(argument("--ffmpeg", process.env.RW_FFMPEG || ""));
const ffprobe = path.resolve(argument("--ffprobe", process.env.RW_FFPROBE || path.join(path.dirname(ffmpeg), "ffprobe.exe")));
function installedHyperframesModules() {
  const npxRoot = path.join(root, "target/tools/npm-cache/_npx");
  if (!fs.existsSync(npxRoot)) return "";
  for (const entry of fs.readdirSync(npxRoot, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const modules = path.join(npxRoot, entry.name, "node_modules");
    const manifest = path.join(modules, "hyperframes/package.json");
    if (!fs.existsSync(manifest)) continue;
    if (JSON.parse(fs.readFileSync(manifest, "utf8")).version === "0.10.81") return modules;
  }
  return "";
}
const modulesArgument = argument("--hyperframes-modules", process.env.RW_HYPERFRAMES_MODULES || installedHyperframesModules());
if (!modulesArgument) throw new Error("--hyperframes-modules or a warm 0.10.81 npx cache is required");
const hyperframesModules = path.resolve(modulesArgument);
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
const browserArgument = argument("--hyperframes-browser", process.env.RW_HYPERFRAMES_BROWSER || cachedHyperframesBrowser());
if (!browserArgument) throw new Error("--hyperframes-browser or a cached pinned chrome-headless-shell is required");
const hyperframesBrowser = path.resolve(browserArgument);
const outputDirectory = path.resolve(
  root,
  argument("--out-dir", `target/bench/codex-mp4-trials/${Date.now()}`),
);
if (!Number.isSafeInteger(repetitions) || repetitions < 1) {
  throw new Error("--repetitions must be a positive integer");
}
if (!Number.isFinite(timeoutMs) || timeoutMs < 1000) {
  throw new Error("--timeout-ms must be at least 1000");
}
for (const required of [cli, mcp, ffmpeg, ffprobe, hyperframesModules, hyperframesBrowser]) {
  if (!fs.existsSync(required)) throw new Error(`required executable is missing: ${required}`);
}

const forwardedFfmpeg = ffmpeg.replaceAll("\\", "/");
const prompts = {
  mcp_mp4: `You are completing a RenderWeave edit-and-encode task in the current directory. Use only the renderweave MCP tools. First call patch_scene with scene_path "scene.json", output_path "result.scene.json", and patch id "accent" with fill [0,200,255,255]. After it succeeds, call render_scene with scene_path "result.scene.json", output_path "result.mp4", ffmpeg "${forwardedFfmpeg}", preset "medium", and crf 16. Do not use shell commands or edit files manually. After both tools succeed, finish with a one-sentence summary including the encoded frame count and bytes.`,
  mcp_mp4_large: `You are completing a RenderWeave edit-and-encode task with a 27-node scene in the current directory. Use only the renderweave MCP tools. First call patch_nodes with scene_path "scene.json", output_path "result.scene.json", and an inline patches array that atomically sets node "accent" fill to [0,200,255,255] and node "card" opacity to 0.8. After it succeeds, call render_scene with scene_path "result.scene.json", output_path "result.mp4", ffmpeg "${forwardedFfmpeg}", preset "medium", and crf 16. Preserve all 24 tiles. Do not use shell commands or edit files manually. After both tools succeed, finish with a one-sentence summary including the encoded frame count and bytes.`,
  hyperframes_mp4: `You are completing a HyperFrames composition and render task in the current directory. Change the accent element's CSS background from #ffb43c to #00c8ff while preserving the caption, layout, timing and GSAP motion. Edit index.html, then use the installed pinned project CLI to render the deliverable: npx --no-install hyperframes render --quality looks --workers 1 --output result.mp4. The project-local node_modules is already installed. FFmpeg, FFprobe, npm and HyperFrames caches are already configured for this trial; do not download or install packages. Do not stop after editing; verify result.mp4 exists. Finish with a one-sentence summary including the rendered duration and output path.`,
  hyperframes_mp4_large: `You are completing a HyperFrames composition and render task with 27 rendered elements in the current directory. Change the accent element's CSS background from #ffb43c to #00c8ff and change the card element's opacity from 1 to 0.8, while preserving the caption, all 24 tile elements, their layout, timing and GSAP motion. Edit index.html, then use the installed pinned project CLI to render the deliverable: npx --no-install hyperframes render --quality looks --workers 1 --output result.mp4. The project-local node_modules is already installed. FFmpeg, FFprobe, npm and HyperFrames caches are already configured for this trial; do not download or install packages. Do not stop after editing; verify result.mp4 exists. Finish with a one-sentence summary including the rendered duration and output path.`,
};
const arms = argument("--arms", Object.keys(prompts).join(",")).split(",").filter(Boolean);
if (!arms.length || arms.some((arm) => !(arm in prompts))) {
  throw new Error("--arms contains an unknown arm");
}

const isNativeArm = (arm) => arm === "mcp_mp4" || arm === "mcp_mp4_large";
const isLargeArm = (arm) => arm === "mcp_mp4_large" || arm === "hyperframes_mp4_large";

function expectedScene(large = false) {
  const expected = JSON.parse(large ? largeSceneText : sceneText);
  expected.nodes.find((node) => node.id === "accent").fill = [0, 200, 255, 255];
  if (large) expected.nodes.find((node) => node.id === "card").opacity = 0.8;
  return expected;
}

function prepare(arm, directory) {
  fs.mkdirSync(directory, { recursive: true });
  if (isNativeArm(arm)) {
    fs.writeFileSync(path.join(directory, "scene.json"), isLargeArm(arm) ? largeSceneText : sceneText, "utf8");
    return;
  }
  fs.writeFileSync(path.join(directory, "index.html"), isLargeArm(arm) ? largeHyperframesText : hyperframesText, "utf8");
  fs.symlinkSync(hyperframesModules, path.join(directory, "node_modules"), "junction");
  fs.writeFileSync(path.join(directory, "package.json"), `${JSON.stringify({
    name: "hyperframes-mp4-trial",
    private: true,
    type: "module",
    scripts: { render: "npx --no-install hyperframes render" },
  }, null, 2)}\n`, "utf8");
  fs.writeFileSync(path.join(directory, "hyperframes.json"), `${JSON.stringify({
    $schema: "https://hyperframes.heygen.com/schema/hyperframes.json",
    registry: "https://raw.githubusercontent.com/heygen-com/hyperframes/main/registry",
    paths: { blocks: "compositions", components: "compositions/components", assets: "assets" },
    media: { autoProxy: true },
  }, null, 2)}\n`, "utf8");
}

function inspectMp4(file) {
  if (!fs.existsSync(file)) throw new Error(`missing ${file}`);
  const probe = spawnSync(ffprobe, [
    "-v", "error", "-select_streams", "v:0", "-count_frames",
    "-show_entries", "stream=codec_name,width,height,r_frame_rate,avg_frame_rate,nb_read_frames:format=duration,size",
    "-of", "json", file,
  ], { encoding: "utf8", timeout: 30_000 });
  if (probe.status !== 0) throw new Error(`ffprobe failed: ${probe.stderr || probe.error}`);
  const parsed = JSON.parse(probe.stdout);
  const stream = parsed.streams?.[0];
  if (!stream) throw new Error("ffprobe returned no video stream");
  const decode = spawnSync(ffmpeg, ["-v", "error", "-i", file, "-f", "null", "-"], {
    encoding: "utf8", timeout: 30_000,
  });
  if (decode.status !== 0 || decode.stderr.trim()) {
    throw new Error(`decode failed: ${decode.stderr || decode.error}`);
  }
  return {
    bytes: fs.statSync(file).size,
    sha256: createHash("sha256").update(fs.readFileSync(file)).digest("hex"),
    codec: stream.codec_name,
    width: Number(stream.width),
    height: Number(stream.height),
    r_frame_rate: stream.r_frame_rate,
    avg_frame_rate: stream.avg_frame_rate,
    frames: Number(stream.nb_read_frames),
    duration_seconds: Number(parsed.format?.duration),
    decoded: true,
  };
}

function validateMp4(media) {
  return media.codec === "h264"
    && media.width === 160
    && media.height === 100
    && media.r_frame_rate === "10/1"
    && media.avg_frame_rate === "10/1"
    && media.frames === 10
    && Math.abs(media.duration_seconds - 1) < 0.001
    && media.decoded;
}

function validate(arm, directory) {
  const media = inspectMp4(path.join(directory, "result.mp4"));
  if (!validateMp4(media)) throw new Error(`unexpected MP4 metadata: ${JSON.stringify(media)}`);
  if (isNativeArm(arm)) {
    const large = isLargeArm(arm);
    const source = fs.readFileSync(path.join(directory, "scene.json"), "utf8");
    const result = JSON.parse(fs.readFileSync(path.join(directory, "result.scene.json"), "utf8"));
    if (source !== (large ? largeSceneText : sceneText)) throw new Error("source scene was modified");
    if (JSON.stringify(result) !== JSON.stringify(expectedScene(large))) throw new Error("result scene differs from expected edit");
  } else {
    const large = isLargeArm(arm);
    const html = fs.readFileSync(path.join(directory, "index.html"), "utf8");
    const accent = /\.accent\s*\{([^}]*)\}/i.exec(html);
    if (!accent || !/background(?:-color)?\s*:\s*(#00c8ff|rgb\(\s*0\s*,\s*200\s*,\s*255\s*\))/i.test(accent[1])) {
      throw new Error("HyperFrames accent edit is missing");
    }
    if (/#ffb43c/i.test(html)) throw new Error("old accent color remains in HyperFrames source");
    if (!/data-fps=["']10["']/i.test(html) || !/tl\.fromTo\(['"]#caption['"]/i.test(html)) {
      throw new Error("HyperFrames timing or caption motion was removed");
    }
    if (large) {
      const card = /\.card\s*\{([^}]*)\}/i.exec(html);
      if (!card || !/(?:^|;)\s*opacity\s*:\s*(?:0?\.8|0?\.80)(?:\s*;|\s*$)/i.test(card[1])) {
        throw new Error("HyperFrames card opacity edit is missing");
      }
      if ((html.match(/id=["']tile-\d\d["']/g) || []).length !== 24
        || (html.match(/\.tile-\d\d\s*\{/g) || []).length !== 24) {
        throw new Error("HyperFrames did not preserve all 24 tiles");
      }
    }
  }
  return media;
}

function runTrial(arm, repetition) {
  const directory = path.join(outputDirectory, arm, `trial-${repetition}`);
  prepare(arm, directory);
  const args = [
    "exec", "--ephemeral", "--skip-git-repo-check", "--json", "--color", "never",
    "--model", model, "-s", sandbox, "-c", 'approval_policy="never"',
    "-C", directory, prompts[arm],
  ];
  if (isNativeArm(arm)) {
    const forwardMcp = mcp.replaceAll("\\", "/");
    const forwardRoot = directory.replaceAll("\\", "/");
    args.splice(args.length - 3, 0,
      "-c", `mcp_servers.renderweave.command=${JSON.stringify(forwardMcp)}`,
      "-c", `mcp_servers.renderweave.args=["--root", ${JSON.stringify(forwardRoot)}]`,
      "-c", 'mcp_servers.renderweave.default_tools_approval_mode="approve"');
  }
  const environment = {
    ...process.env,
    npm_config_cache: path.join(directory, ".npm-cache"),
    npm_config_offline: "true",
    npm_config_registry: "https://registry.npmjs.org/",
    HYPERFRAMES_CACHE_DIR: path.join(directory, ".hf-cache"),
    HYPERFRAMES_BROWSER_PATH: hyperframesBrowser,
    HYPERFRAMES_FFMPEG_PATH: ffmpeg,
    HYPERFRAMES_FFPROBE_PATH: ffprobe,
    TEMP: path.join(directory, ".temp"),
    TMP: path.join(directory, ".temp"),
  };
  const pathKey = Object.keys(environment).find((key) => key.toLowerCase() === "path") || "PATH";
  environment[pathKey] = `${path.dirname(ffmpeg)}${path.delimiter}${environment[pathKey] || ""}`;
  environment.npm_config_update_notifier = "false";
  fs.mkdirSync(environment.HYPERFRAMES_CACHE_DIR, { recursive: true });
  fs.mkdirSync(environment.TEMP, { recursive: true });
  fs.mkdirSync(environment.npm_config_cache, { recursive: true });
  const started = performance.now();
  const child = spawnSync(codex, args, {
    cwd: root, encoding: "utf8", env: environment,
    maxBuffer: 64 * 1024 * 1024, timeout: timeoutMs,
  });
  const wallMs = Math.round(performance.now() - started);
  fs.writeFileSync(path.join(directory, "stdout.jsonl"), child.stdout || "", "utf8");
  fs.writeFileSync(path.join(directory, "stderr.log"), child.stderr || "", "utf8");
  let usage = null;
  let finalText = "";
  const toolItems = [];
  for (const line of (child.stdout || "").split(/\r?\n/)) {
    if (!line.startsWith("{")) continue;
    let event;
    try { event = JSON.parse(line); } catch { continue; }
    if (event.type === "turn.completed") usage = event.usage;
    if (event.type !== "item.completed") continue;
    const item = event.item;
    if (item?.type === "agent_message" && (!item.phase || item.phase === "final_answer")) {
      finalText = item.text || "";
    }
    if (/command_execution|file_change|mcp_tool_call|web_search/.test(item?.type || "")) {
      toolItems.push(item.type);
    }
  }
  fs.writeFileSync(path.join(directory, "final.txt"), finalText, "utf8");
  let media = null;
  let success = false;
  let validationError = null;
  try {
    media = validate(arm, directory);
    success = Boolean(usage) && child.status === 0;
  } catch (error) {
    validationError = String(error);
  }
  return {
    arm, repetition, exit_code: child.status, wall_ms: wallMs, success,
    validation_error: validationError, tool_items: toolItems,
    tool_calls: toolItems.length, usage,
    total_tokens: usage ? usage.input_tokens + usage.output_tokens : null,
    uncached_input_tokens: usage ? usage.input_tokens - usage.cached_input_tokens : null,
    mp4: media,
  };
}

function median(values) {
  if (!values.length) return null;
  const ordered = [...values].sort((a, b) => a - b);
  const middle = Math.floor(ordered.length / 2);
  return ordered.length % 2 ? ordered[middle] : (ordered[middle - 1] + ordered[middle]) / 2;
}

fs.mkdirSync(outputDirectory, { recursive: true });
const groups = Object.fromEntries(arms.map((arm) => [arm, []]));
for (let repetition = 1; repetition <= repetitions; repetition += 1) {
  const order = repetition % 2 ? arms : [...arms].reverse();
  for (const arm of order) {
    const result = runTrial(arm, repetition);
    groups[arm].push(result);
    process.stderr.write(`${arm} trial ${repetition}: success=${result.success} tools=${result.tool_calls} total=${result.total_tokens} output=${result.usage?.output_tokens} wall=${result.wall_ms}ms bytes=${result.mp4?.bytes}\n`);
  }
}
const summaries = Object.fromEntries(arms.map((arm) => {
  const trials = groups[arm];
  const successful = trials.filter((trial) => trial.success);
  const measured = successful.length ? successful : trials;
  return [arm, {
    arm, trials: trials.length, successes: successful.length,
    median: {
      input_tokens: median(measured.map((trial) => trial.usage?.input_tokens).filter(Number.isFinite)),
      cached_input_tokens: median(measured.map((trial) => trial.usage?.cached_input_tokens).filter(Number.isFinite)),
      uncached_input_tokens: median(measured.map((trial) => trial.uncached_input_tokens).filter(Number.isFinite)),
      output_tokens: median(measured.map((trial) => trial.usage?.output_tokens).filter(Number.isFinite)),
      reasoning_output_tokens: median(measured.map((trial) => trial.usage?.reasoning_output_tokens).filter(Number.isFinite)),
      total_tokens: median(measured.map((trial) => trial.total_tokens).filter(Number.isFinite)),
      tool_calls: median(measured.map((trial) => trial.tool_calls)),
      wall_ms: median(measured.map((trial) => trial.wall_ms)),
      mp4_bytes: median(measured.map((trial) => trial.mp4?.bytes).filter(Number.isFinite)),
    },
    runs: trials,
  }];
}));
const reduction = (base, current) => base && current != null ? ((base - current) / base) * 100 : null;
const comparisons = {};
for (const [nativeArm, hyperframesArm, key] of [
  ["mcp_mp4", "hyperframes_mp4", "mcp_mp4_vs_hyperframes_mp4"],
  ["mcp_mp4_large", "hyperframes_mp4_large", "mcp_mp4_large_vs_hyperframes_mp4_large"],
]) {
  if (!summaries[nativeArm] || !summaries[hyperframesArm]) continue;
  const rw = summaries[nativeArm].median;
  const hf = summaries[hyperframesArm].median;
  comparisons[key] = {
    total_token_reduction_percent: reduction(hf.total_tokens, rw.total_tokens),
    output_token_reduction_percent: reduction(hf.output_tokens, rw.output_tokens),
    uncached_input_reduction_percent: reduction(hf.uncached_input_tokens, rw.uncached_input_tokens),
    wall_speedup: hf.wall_ms && rw.wall_ms ? hf.wall_ms / rw.wall_ms : null,
    tool_call_reduction_percent: reduction(hf.tool_calls, rw.tool_calls),
  };
}
const report = {
  benchmark: "codex-real-model-mp4-trial-v1",
  environment: {
    runner: `codex exec --ephemeral --json -s ${sandbox}`, model, sandbox,
    node: process.version, platform: process.platform, architecture: process.arch,
    repetitions, user_configuration_loaded: true,
    hyperframes: "0.10.81", ffmpeg: "9.1",
  },
  accounting: {
    total_tokens: "input_tokens + output_tokens from turn.completed",
    cached_input_tokens: "subset of input_tokens",
    reasoning_output_tokens: "subset of output_tokens",
    tool_calls: "completed command_execution, file_change, mcp_tool_call and web_search items",
  },
  scope: "One matched edit-and-MP4 task per trial. Includes Codex runtime, real workspace/MCP tools, HyperFrames CLI or RenderWeave FFmpeg encoding and decoded output validation. Warm tool caches were prepared before trials. Excludes human review and package installation.",
  arms: summaries,
  comparisons,
};
fs.writeFileSync(path.join(outputDirectory, "summary.json"), `${JSON.stringify(report, null, 2)}\n`, "utf8");
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
