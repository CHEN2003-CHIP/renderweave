#!/usr/bin/env node
// Real-model token trials through an already authenticated Codex CLI installation.
// No API key is read or printed. The script records the CLI's reported usage verbatim.

import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const sceneText = fs.readFileSync(path.join(root, "fixtures/basic/scene.json"), "utf8");
const hyperframesText = fs.readFileSync(path.join(root, "fixtures/token/hyperframes.html"), "utf8");

function argument(name, fallback) {
  const index = process.argv.indexOf(name);
  return index >= 0 && index + 1 < process.argv.length ? process.argv[index + 1] : fallback;
}

const repetitions = Number.parseInt(argument("--repetitions", "3"), 10);
const model = argument("--model", process.env.RW_TRIAL_MODEL || "deepseek-v4-pro");
const codex = argument("--codex", process.env.RW_CODEX_BIN || "codex");
const outputDirectory = path.resolve(
  root,
  argument("--out-dir", `target/bench/codex-token-trials/${Date.now()}`),
);
if (!Number.isSafeInteger(repetitions) || repetitions < 1) {
  throw new Error("--repetitions must be a positive integer");
}

const prompts = {
  native_patch: `You are completing one edit in a RenderWeave project. A RenderWeave NodePatch has a required string "id" and optional changed fields such as "fill" [r,g,b,a], "opacity", "x", "y", "width" and "height". Change the fill of node "accent" to [0,200,255,255]. Return only one compact JSON NodePatch object, with no Markdown fence or explanation. Do not call tools.`,
  full_rewrite: `You are completing one edit in a RenderWeave project. Change the fill of node "accent" to [0,200,255,255], preserving every other field exactly. Return only the complete updated scene JSON, with no Markdown fence or explanation. Do not call tools.\n\n<scene>\n${sceneText.trim()}\n</scene>`,
  hyperframes: `You are editing this unmodified HyperFrames composition. Change the accent element's background fill to #00c8ff while preserving its layout, timing, GSAP motion and every other detail. Return only the complete updated HTML document, with no Markdown fence or explanation. Do not call tools.\n\n<composition>\n${hyperframesText.trim()}\n</composition>`,
};

function unfence(text) {
  const trimmed = text.trim();
  const fenced = /^```(?:json|html)?\s*\n([\s\S]*?)\n```$/i.exec(trimmed);
  return (fenced ? fenced[1] : trimmed).trim();
}

function validatePatch(text) {
  const value = JSON.parse(unfence(text));
  const allowed = new Set([
    "id", "fill", "opacity", "x", "y", "width", "height", "translate",
    "opacity_track", "text", "clear_text", "clear_translate", "clear_opacity_track",
  ]);
  return value && typeof value === "object" && !Array.isArray(value)
    && Object.keys(value).every((key) => allowed.has(key))
    && value.id === "accent"
    && JSON.stringify(value.fill) === JSON.stringify([0, 200, 255, 255]);
}

function validateRewrite(text) {
  const actual = JSON.parse(unfence(text));
  const expected = JSON.parse(sceneText);
  const accent = expected.nodes.find((node) => node.id === "accent");
  accent.fill = [0, 200, 255, 255];
  return JSON.stringify(actual) === JSON.stringify(expected);
}

function validateHyperframes(text) {
  const html = unfence(text);
  const accent = /\.accent\s*\{([^}]*)\}/i.exec(html);
  const background = accent && /background\s*:\s*(#00c8ff|rgb\(\s*0\s*,\s*200\s*,\s*255\s*\))/i.test(accent[1]);
  return Boolean(background)
    && !/#ffb43c/i.test(html)
    && /data-composition-id=["']main["']/i.test(html)
    && /tl\.fromTo\(['"]#accent['"]/i.test(html)
    && /<\/html>\s*$/i.test(html);
}

const validators = {
  native_patch: validatePatch,
  full_rewrite: validateRewrite,
  hyperframes: validateHyperframes,
};

function runTrial(arm, repetition) {
  const directory = path.join(outputDirectory, arm, `trial-${repetition}`);
  fs.mkdirSync(directory, { recursive: true });
  const prompt = prompts[arm];
  const args = [
    "exec", "--ephemeral", "--skip-git-repo-check", "--json", "--color", "never",
    "--model", model, "-s", "read-only", "-C", directory, prompt,
  ];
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
  fs.writeFileSync(path.join(directory, "prompt.txt"), prompt, "utf8");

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
  try {
    success = Boolean(usage) && validators[arm](finalText);
  } catch (error) {
    validationError = String(error);
  }
  return {
    arm,
    repetition,
    exit_code: child.status,
    wall_ms: wallMs,
    success,
    validation_error: validationError,
    tool_items: toolItems,
    usage,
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

function summarize(arm, trials) {
  const successful = trials.filter((trial) => trial.success);
  const tokenTrials = successful.length ? successful : trials;
  const medians = {
    input_tokens: median(tokenTrials.map((trial) => trial.usage?.input_tokens).filter(Number.isFinite)),
    cached_input_tokens: median(tokenTrials.map((trial) => trial.usage?.cached_input_tokens).filter(Number.isFinite)),
    uncached_input_tokens: median(tokenTrials.map((trial) => trial.uncached_input_tokens).filter(Number.isFinite)),
    output_tokens: median(tokenTrials.map((trial) => trial.usage?.output_tokens).filter(Number.isFinite)),
    reasoning_output_tokens: median(tokenTrials.map((trial) => trial.usage?.reasoning_output_tokens).filter(Number.isFinite)),
    total_tokens: median(tokenTrials.map((trial) => trial.total_tokens).filter(Number.isFinite)),
    wall_ms: median(tokenTrials.map((trial) => trial.wall_ms)),
  };
  return { arm, trials: trials.length, successes: successful.length, median: medians, runs: trials };
}

function reduction(baseline, candidate) {
  return baseline && candidate != null ? ((baseline - candidate) / baseline) * 100 : null;
}

fs.mkdirSync(outputDirectory, { recursive: true });
const arms = Object.keys(prompts);
const groups = Object.fromEntries(arms.map((arm) => [arm, []]));
for (let repetition = 1; repetition <= repetitions; repetition += 1) {
  const order = repetition % 2 ? arms : [...arms].reverse();
  for (const arm of order) {
    const result = runTrial(arm, repetition);
    groups[arm].push(result);
    process.stderr.write(
      `${arm} trial ${repetition}: success=${result.success} total=${result.total_tokens} output=${result.usage?.output_tokens} wall=${result.wall_ms}ms\n`,
    );
  }
}
const summaries = Object.fromEntries(arms.map((arm) => [arm, summarize(arm, groups[arm])]));
const comparisons = {};
if (summaries.native_patch && summaries.full_rewrite) {
  const baseline = summaries.full_rewrite.median.total_tokens;
  const candidate = summaries.native_patch.median.total_tokens;
  comparisons.patch_vs_full_rewrite = {
    total_token_reduction_percent: reduction(baseline, candidate),
    output_token_reduction_percent: reduction(
      summaries.full_rewrite.median.output_tokens,
      summaries.native_patch.median.output_tokens,
    ),
  };
}
if (summaries.native_patch && summaries.hyperframes) {
  const baseline = summaries.hyperframes.median.total_tokens;
  const candidate = summaries.native_patch.median.total_tokens;
  comparisons.patch_vs_hyperframes_source = {
    total_token_reduction_percent: reduction(baseline, candidate),
    output_token_reduction_percent: reduction(
      summaries.hyperframes.median.output_tokens,
      summaries.native_patch.median.output_tokens,
    ),
  };
}
const report = {
  benchmark: "codex-real-model-token-trial-v1",
  environment: {
    runner: "codex exec --ephemeral --json",
    model,
    node: process.version,
    platform: process.platform,
    architecture: process.arch,
    repetitions,
    user_configuration_loaded: true,
  },
  accounting: {
    total_tokens: "input_tokens + output_tokens exactly as reported in turn.completed",
    cached_input_tokens: "reported detail and subset of input_tokens, never added again",
    reasoning_output_tokens: "reported detail and subset of output_tokens, never added again",
    medians: "successful trials; billed usage for every run remains in runs",
  },
  scope: "One tiny fill edit per trial. Codex CLI system prompt, skills and fixed tool overhead are included. This is one model, one machine and one authoring task, not a general HyperFrames rendering or agent-productivity claim.",
  arms: summaries,
  comparisons,
};
const summaryPath = path.join(outputDirectory, "summary.json");
fs.writeFileSync(summaryPath, `${JSON.stringify(report, null, 2)}\n`, "utf8");
process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
