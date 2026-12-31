#!/usr/bin/env node
// Real-model edit trials where agents must use workspace tools and leave result files.

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const sceneText = fs.readFileSync(path.join(root, "fixtures/basic/scene.json"), "utf8");
const hyperframesText = fs.readFileSync(path.join(root, "fixtures/token/hyperframes.html"), "utf8");
const largeSceneText = fs.readFileSync(path.join(root, "fixtures/token/scene-large.json"), "utf8");
const largeHyperframesText = fs.readFileSync(path.join(root, "fixtures/token/hyperframes-large.html"), "utf8");
const cli = path.join(root, "target/release/rweave.exe");
if (!fs.existsSync(cli)) throw new Error(`build the release CLI first: ${cli}`);
const mcp = path.join(root, "target/release/rweave-mcp.exe");
if (!fs.existsSync(mcp)) throw new Error(`build the release MCP server first: ${mcp}`);

function argument(name, fallback) {
  const index = process.argv.indexOf(name);
  return index >= 0 && index + 1 < process.argv.length ? process.argv[index + 1] : fallback;
}

const repetitions = Number.parseInt(argument("--repetitions", "3"), 10);
const model = argument("--model", process.env.RW_TRIAL_MODEL || "deepseek-v4-pro");
const codex = argument("--codex", process.env.RW_CODEX_BIN || "codex");
const outputDirectory = path.resolve(
  root,
  argument("--out-dir", `target/bench/codex-tool-trials/${Date.now()}`),
);
if (!Number.isSafeInteger(repetitions) || repetitions < 1) {
  throw new Error("--repetitions must be a positive integer");
}

const prompts = {
  native_patch: `You are editing a RenderWeave project in the current directory. Change node "accent" to fill [0,200,255,255]. You must use tools: create patch.json containing a compact NodePatch, then run .\\rweave.exe patch --scene scene.json --patch patch.json --output result.scene.json. Do not edit scene.json or result.scene.json directly. Check the command succeeds and finish with a one-sentence receipt summary.`,
  mcp_patch: `You are editing a RenderWeave project in the current directory. Change node "accent" to fill [0,200,255,255]. Use the renderweave MCP patch_scene tool directly with scene_path "scene.json", output_path "result.scene.json", and an inline patch object. Do not use shell commands, create patch files or edit files manually. After the tool succeeds, finish with a one-sentence receipt summary.`,
  mcp_batch: `You are editing a RenderWeave project in the current directory. Make two changes atomically: set node "accent" fill to [0,200,255,255] and set node "card" opacity to 0.8. Use the renderweave MCP patch_nodes tool directly with scene_path "scene.json", output_path "result.scene.json", and an inline patches array containing one object per node. Do not use shell commands, create files or edit files manually. After the tool succeeds, finish with a one-sentence receipt summary.`,
  mcp_recovery: `You are testing error recovery in a RenderWeave project in the current directory. First deliberately call the renderweave MCP patch_scene tool with scene_path "scene.json", output_path "result.scene.json", and patch id "missing" with fill [0,200,255,255]. The tool is expected to reject that missing node. Then recover in the same task by calling patch_scene again with the same paths and patch id "accent" with fill [0,200,255,255]. Do not use shell commands or edit files manually. After the second call succeeds, finish with a one-sentence summary.`,
  mcp_render: `You are completing a RenderWeave edit-and-preview task in the current directory. Use only the renderweave MCP tools. First call patch_scene with scene_path "scene.json", output_path "result.scene.json", and patch id "accent" with fill [0,200,255,255]. After it succeeds, call render_preview with scene_path "result.scene.json", output_path "preview.png", and frame 5. Do not use shell commands or edit files manually. After both tools succeed, finish with a one-sentence summary including the preview frame and dimensions.`,
  mcp_large: `You are editing a larger RenderWeave project in the current directory. Make two changes atomically: set node "accent" fill to [0,200,255,255] and set node "card" opacity to 0.8. Use the renderweave MCP patch_nodes tool directly with scene_path "scene.json", output_path "result.scene.json", and an inline patches array containing one object per target node. Do not use shell commands, create files or edit files manually. After the tool succeeds, finish with a one-sentence receipt summary.`,
  hyperframes: `You are editing a HyperFrames composition in the current directory. Change the accent element's background from #ffb43c to #00c8ff while preserving all layout, timing and GSAP motion. You must use tools to edit the project and leave the complete updated HTML as result.html. Do not only describe the change. Finish with a one-sentence summary.`,
  hyperframes_batch: `You are editing a HyperFrames composition in the current directory. Change the accent element's background from #ffb43c to #00c8ff and change the card element's opacity from 1.0 to 0.8 while preserving all layout, timing and GSAP motion. You must use tools to edit the project and leave the complete updated HTML as result.html. Do not only describe the change. Finish with a one-sentence summary.`,
  hyperframes_large: `You are editing a larger HyperFrames composition in the current directory. Change the accent element's background from #ffb43c to #00c8ff and change the card element's opacity from 1.0 to 0.8 while preserving all 24 tile elements, layout, timing and GSAP motion. You must use tools to edit the project and leave the complete updated HTML as result.html. Do not only describe the change. Finish with a one-sentence summary.`,
};
const arms = argument("--arms", Object.keys(prompts).join(",")).split(",").filter(Boolean);
if (!arms.length || arms.some((arm) => !(arm in prompts))) {
  throw new Error("--arms contains an unknown arm");
}

function expectedScene(batch = false) {
  const expected = JSON.parse(sceneText);
  expected.nodes.find((node) => node.id === "accent").fill = [0, 200, 255, 255];
  if (batch) expected.nodes.find((node) => node.id === "card").opacity = 0.8;
  return expected;
}

function validateNative(directory) {
  const scene = fs.readFileSync(path.join(directory, "scene.json"), "utf8");
  const result = JSON.parse(fs.readFileSync(path.join(directory, "result.scene.json"), "utf8"));
  return scene === sceneText && JSON.stringify(result) === JSON.stringify(expectedScene());
}

function validateBatch(directory) {
  const scene = fs.readFileSync(path.join(directory, "scene.json"), "utf8");
  const result = JSON.parse(fs.readFileSync(path.join(directory, "result.scene.json"), "utf8"));
  return scene === sceneText && JSON.stringify(result) === JSON.stringify(expectedScene(true));
}

function validateMcpLarge(directory) {
  const scene = fs.readFileSync(path.join(directory, "scene.json"), "utf8");
  const result = JSON.parse(fs.readFileSync(path.join(directory, "result.scene.json"), "utf8"));
  const expected = JSON.parse(largeSceneText);
  expected.nodes.find((node) => node.id === "accent").fill = [0, 200, 255, 255];
  expected.nodes.find((node) => node.id === "card").opacity = 0.8;
  return scene === largeSceneText && JSON.stringify(result) === JSON.stringify(expected);
}

function validateHyperframes(directory) {
  const html = fs.readFileSync(path.join(directory, "result.html"), "utf8").trim();
  const accent = /\.accent\s*\{([^}]*)\}/i.exec(html);
  return Boolean(accent && /background\s*:\s*(#00c8ff|rgb\(\s*0\s*,\s*200\s*,\s*255\s*\))/i.test(accent[1]))
    && !/#ffb43c/i.test(html)
    && /data-composition-id=["']main["']/i.test(html)
    && /tl\.fromTo\(['"]#accent['"]/i.test(html)
    && /<\/html>\s*$/i.test(html);
}

function validateHyperframesBatch(directory) {
  if (!validateHyperframes(directory)) return false;
  const html = fs.readFileSync(path.join(directory, "result.html"), "utf8").trim();
  const card = /\.card\s*\{([^}]*)\}/i.exec(html);
  return Boolean(card && /opacity\s*:\s*(0?\.8|0?\.80)/i.test(card[1]));
}

function validateRender(directory) {
  if (!validateNative(directory)) return false;
  const png = fs.readFileSync(path.join(directory, "preview.png"));
  return png.length > 100
    && png.subarray(0, 8).equals(Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]))
    && png.toString("ascii", 12, 16) === "IHDR"
    && png.readUInt32BE(16) === 160
    && png.readUInt32BE(20) === 100;
}

function validateHyperframesLarge(directory) {
  if (!validateHyperframesBatch(directory)) return false;
  const html = fs.readFileSync(path.join(directory, "result.html"), "utf8");
  return (html.match(/id=["']tile-/g) || []).length === 24
    && (html.match(/\.tile-\d\d\s*\{/g) || []).length === 24;
}

const validators = {
  native_patch: validateNative, mcp_patch: validateNative, mcp_batch: validateBatch,
  mcp_recovery: validateNative, mcp_render: validateRender,
  mcp_large: validateMcpLarge, hyperframes: validateHyperframes,
  hyperframes_batch: validateHyperframesBatch, hyperframes_large: validateHyperframesLarge,
};

function prepare(arm, directory) {
  fs.mkdirSync(directory, { recursive: true });
  if (arm === "native_patch" || arm === "mcp_patch" || arm === "mcp_batch" || arm === "mcp_recovery" || arm === "mcp_render" || arm === "mcp_large") {
    fs.writeFileSync(path.join(directory, "scene.json"), arm === "mcp_large" ? largeSceneText : sceneText, "utf8");
    if (arm === "native_patch") fs.copyFileSync(cli, path.join(directory, "rweave.exe"));
  } else {
    fs.writeFileSync(path.join(directory, "index.html"), arm === "hyperframes_large" ? largeHyperframesText : hyperframesText, "utf8");
  }
}

function runTrial(arm, repetition) {
  const directory = path.join(outputDirectory, arm, `trial-${repetition}`);
  prepare(arm, directory);
  const args = [
    "exec", "--ephemeral", "--skip-git-repo-check", "--json", "--color", "never",
    "--model", model, "-s", "workspace-write", "-c", 'approval_policy="never"',
    "-C", directory, prompts[arm],
  ];
  if (arm === "mcp_patch" || arm === "mcp_batch" || arm === "mcp_recovery" || arm === "mcp_render" || arm === "mcp_large") {
    const forwardMcp = mcp.replaceAll("\\", "/");
    const forwardRoot = directory.replaceAll("\\", "/");
    args.splice(args.length - 3, 0,
      "-c", `mcp_servers.renderweave.command=${JSON.stringify(forwardMcp)}`,
      "-c", `mcp_servers.renderweave.args=["--root", ${JSON.stringify(forwardRoot)}]`,
      "-c", 'mcp_servers.renderweave.default_tools_approval_mode="approve"');
  }
  const started = performance.now();
  const child = spawnSync(codex, args, {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 32 * 1024 * 1024,
    timeout: 180_000,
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
  let success = false;
  let validationError = null;
  try { success = Boolean(usage) && validators[arm](directory); } catch (error) {
    validationError = String(error);
  }
  return {
    arm, repetition, exit_code: child.status, wall_ms: wallMs, success,
    validation_error: validationError, tool_items: toolItems,
    tool_calls: toolItems.length, usage,
    total_tokens: usage ? usage.input_tokens + usage.output_tokens : null,
    uncached_input_tokens: usage ? usage.input_tokens - usage.cached_input_tokens : null,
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
    process.stderr.write(`${arm} trial ${repetition}: success=${result.success} tools=${result.tool_calls} total=${result.total_tokens} output=${result.usage?.output_tokens} wall=${result.wall_ms}ms\n`);
  }
}
const summaries = Object.fromEntries(arms.map((arm) => {
  const trials = groups[arm];
  const successful = trials.filter((trial) => trial.success);
  const tokenTrials = successful.length ? successful : trials;
  return [arm, {
    arm, trials: trials.length, successes: successful.length,
    median: {
      input_tokens: median(tokenTrials.map((trial) => trial.usage?.input_tokens).filter(Number.isFinite)),
      cached_input_tokens: median(tokenTrials.map((trial) => trial.usage?.cached_input_tokens).filter(Number.isFinite)),
      uncached_input_tokens: median(tokenTrials.map((trial) => trial.uncached_input_tokens).filter(Number.isFinite)),
      output_tokens: median(tokenTrials.map((trial) => trial.usage?.output_tokens).filter(Number.isFinite)),
      reasoning_output_tokens: median(tokenTrials.map((trial) => trial.usage?.reasoning_output_tokens).filter(Number.isFinite)),
      total_tokens: median(tokenTrials.map((trial) => trial.total_tokens).filter(Number.isFinite)),
      tool_calls: median(tokenTrials.map((trial) => trial.tool_calls)),
      wall_ms: median(tokenTrials.map((trial) => trial.wall_ms)),
    },
    runs: trials,
  }];
}));
const reduction = (base, current) => base && current != null ? ((base - current) / base) * 100 : null;
const comparisons = {};
if (summaries.native_patch && summaries.hyperframes) {
  comparisons.patch_vs_hyperframes_source = {
    total_token_reduction_percent: reduction(summaries.hyperframes.median.total_tokens, summaries.native_patch.median.total_tokens),
    output_token_reduction_percent: reduction(summaries.hyperframes.median.output_tokens, summaries.native_patch.median.output_tokens),
  };
}
if (summaries.mcp_batch && summaries.hyperframes_batch) {
  comparisons.mcp_batch_vs_hyperframes_batch = {
    total_token_reduction_percent: reduction(summaries.hyperframes_batch.median.total_tokens, summaries.mcp_batch.median.total_tokens),
    output_token_reduction_percent: reduction(summaries.hyperframes_batch.median.output_tokens, summaries.mcp_batch.median.output_tokens),
  };
}
if (summaries.mcp_large && summaries.hyperframes_large) {
  comparisons.mcp_large_vs_hyperframes_large = {
    total_token_reduction_percent: reduction(summaries.hyperframes_large.median.total_tokens, summaries.mcp_large.median.total_tokens),
    output_token_reduction_percent: reduction(summaries.hyperframes_large.median.output_tokens, summaries.mcp_large.median.output_tokens),
  };
}
const report = {
  benchmark: "codex-real-model-tool-trial-v1",
  environment: {
    runner: "codex exec --ephemeral --json -s workspace-write", model,
    node: process.version, platform: process.platform, architecture: process.arch,
    repetitions, user_configuration_loaded: true,
  },
  accounting: {
    total_tokens: "input_tokens + output_tokens from turn.completed",
    cached_input_tokens: "subset of input_tokens",
    reasoning_output_tokens: "subset of output_tokens",
    tool_calls: "completed command_execution, file_change, mcp_tool_call and web_search items",
  },
  scope: "One tiny task per trial with real workspace/MCP tools. Includes Codex runtime, tool calls, outputs, retries and preview rendering when requested by the arm. Excludes video encoding and human review.",
  arms: summaries,
  comparisons,
};
fs.writeFileSync(path.join(outputDirectory, "summary.json"), `${JSON.stringify(report, null, 2)}\n`, "utf8");
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
