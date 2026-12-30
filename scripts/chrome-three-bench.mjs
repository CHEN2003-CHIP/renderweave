#!/usr/bin/env node
// Same-workload Chrome headless oracle for fixtures/web/three-bench.js.
// Uses Node 24 built-ins and CDP; the Three.js module is served from the pinned file.

import { spawn, execFile } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer as createHttpServer } from 'node:http';
import { createServer as createNetServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { performance } from 'node:perf_hooks';
import { promisify } from 'node:util';

const execFileAsync = promisify(execFile);
function argumentsMap(argv) {
  const result = {};
  for (let index = 0; index < argv.length; index += 2) {
    if (!argv[index]?.startsWith('--') || argv[index + 1] === undefined) throw new Error(`bad argument near ${argv[index]}`);
    result[argv[index].slice(2)] = argv[index + 1];
  }
  return result;
}

const args = argumentsMap(process.argv.slice(2));
const width = Number(args.width ?? 1280), height = Number(args.height ?? 720);
const frames = Number(args.frames ?? 10), fps = Number(args.fps ?? 10);
const outDir = resolve(args['out-dir'] ?? 'target/bench/chrome-three');
const chrome = args.chrome ?? process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
const threePath = resolve(args.three ?? 'target/e2e/three/package/build/three.module.js');
const fixturePath = resolve(args.fixture ?? 'fixtures/web/three-bench.js');
if (!(width > 0 && height > 0 && frames > 0 && fps > 0)) throw new Error('width, height, frames and fps must be positive');
mkdirSync(outDir, { recursive: true });
const fixture = readFileSync(fixturePath, 'utf8');
const threeModule = readFileSync(threePath);
const html = `<!doctype html><html><head><style>
html, body { margin: 0; width: 100%; height: 100%; overflow: hidden; background: #08121c; }
canvas { display: block; width: 100%; height: 100%; }
</style></head><body><canvas id="stage"></canvas><script>${fixture}</script>
<script type="module">import * as THREE from '/three.module.js';
globalThis.__set_time = setupThreeBench(THREE, document.querySelector('#stage'), ${width}, ${height});
</script></body></html>`;

const httpServer = createHttpServer((request, response) => {
  if (request.url === '/three.module.js') {
    response.writeHead(200, { 'content-type': 'text/javascript', 'content-length': threeModule.length });
    response.end(threeModule);
  } else if (request.url === '/' || request.url === '/index.html') {
    response.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
    response.end(html);
  } else {
    response.writeHead(404);
    response.end('not found');
  }
});
await new Promise((resolveListen, reject) => {
  httpServer.once('error', reject);
  httpServer.listen(0, '127.0.0.1', resolveListen);
});
const httpPort = httpServer.address().port;

const freePort = () => new Promise((resolvePort, reject) => {
  const server = createNetServer();
  server.once('error', reject);
  server.listen(0, '127.0.0.1', () => { const { port } = server.address(); server.close(() => resolvePort(port)); });
});

class Cdp {
  constructor(url) {
    this.nextId = 1; this.pending = new Map(); this.events = []; this.socket = new WebSocket(url);
    this.opened = new Promise((resolveOpen, reject) => {
      this.socket.addEventListener('open', resolveOpen, { once: true });
      this.socket.addEventListener('error', reject, { once: true });
    });
    this.socket.addEventListener('message', event => {
      const message = JSON.parse(event.data);
      if (message.id) {
        const pending = this.pending.get(message.id); if (!pending) return;
        clearTimeout(pending.timer);
        this.pending.delete(message.id);
        if (message.error) pending.reject(new Error(`${pending.method}: ${message.error.message}`));
        else pending.resolve(message.result);
      } else this.events.push(message);
    });
  }
  async send(method, params = {}) {
    await this.opened;
    const id = this.nextId++;
    const result = new Promise((resolveResult, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`${method}: CDP response timed out`));
      }, 60000);
      this.pending.set(id, { resolve: resolveResult, reject, method, timer });
    });
    this.socket.send(JSON.stringify({ id, method, params }));
    return result;
  }
  close() { this.socket.close(); }
}

async function processTreeWorkingSetBytes(rootPid) {
  if (process.platform !== 'win32') return null;
  const script = `$all=Get-CimInstance Win32_Process; $ids=@(${rootPid}); $total=0; for($i=0;$i -lt $ids.Count;$i++){ $id=$ids[$i]; $p=$all | Where-Object ProcessId -eq $id; if($p){$total += [int64]$p.WorkingSetSize; foreach($c in ($all | Where-Object ParentProcessId -eq $id)){ if($ids -notcontains $c.ProcessId){$ids += [int]$c.ProcessId} } } }; Write-Output $total`;
  try {
    const { stdout } = await execFileAsync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], { encoding: 'utf8' });
    const value = Number(stdout.trim()); return Number.isFinite(value) ? value : null;
  } catch { return null; }
}

const sleep = milliseconds => new Promise(resolveSleep => setTimeout(resolveSleep, milliseconds));
const profile = mkdtempSync(join(tmpdir(), 'rw-chrome-three-'));
const port = await freePort();
const browser = spawn(chrome, [
  '--headless=new', '--no-sandbox', '--hide-scrollbars', '--disable-extensions',
  '--disable-background-networking', '--force-device-scale-factor=1', '--no-first-run',
  '--enable-webgl', '--ignore-gpu-blocklist', '--use-angle=swiftshader', '--enable-unsafe-swiftshader',
  `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, `--window-size=${width},${height}`, 'about:blank',
], { stdio: ['ignore', 'ignore', 'pipe'] });
let stderr = '';
browser.stderr.on('data', chunk => { stderr += chunk.toString(); });

let cdp;
try {
  let target;
  for (let attempt = 0; attempt < 200 && !target; attempt++) {
    try { target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find(entry => entry.type === 'page'); } catch {}
    if (!target) await sleep(50);
  }
  if (!target) throw new Error(`Chrome DevTools endpoint did not start: ${stderr}`);
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.send('Page.enable'); await cdp.send('Runtime.enable');
  await cdp.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
  const initStart = performance.now();
  await cdp.send('Page.navigate', { url: `http://127.0.0.1:${httpPort}/` });
  let ready = false;
  for (let attempt = 0; attempt < 600; attempt++) {
    const probe = await cdp.send('Runtime.evaluate', { expression: "document.readyState === 'complete' && typeof __set_time === 'function'", returnByValue: true });
    if (probe.result.value === true) { ready = true; break; }
    await sleep(25);
  }
  if (!ready) {
    const exceptions = cdp.events.filter(event => event.method === 'Runtime.exceptionThrown').map(event => event.params.exceptionDetails.text + ': ' + (event.params.exceptionDetails.exception?.description ?? ''));
    throw new Error(`Chrome Three page did not initialize: ${exceptions.join(' | ') || stderr}`);
  }
  const initMs = performance.now() - initStart;
  const frameMs = []; let peakWorkingSet = 0;
  for (let index = 0; index < frames; index++) {
    const seconds = index / fps;
    const frameStart = performance.now();
    if (args.verbose) console.error(`frame ${index}: evaluate`);
    // Render and synchronously read one pixel. This forces WebGL completion without adding
    // PNG encoding/CDP transfer, matching the Rust benchmark's in-memory RGBA boundary.
    const evaluated = await cdp.send('Runtime.evaluate', {
      expression: `void (() => { __set_time(${seconds.toFixed(9)}); const gl = __set_time.gl; const p = new Uint8Array(4); gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, p); })()`,
      returnByValue: true,
    });
    if (evaluated.exceptionDetails) throw new Error(`__set_time failed: ${evaluated.exceptionDetails.text} ${evaluated.exceptionDetails.exception?.description ?? ''}`);
    frameMs.push(performance.now() - frameStart);
    if (index % 2 === 0 || index + 1 === frames) {
      if (args.verbose) console.error(`frame ${index}: memory`);
      const memory = await processTreeWorkingSetBytes(browser.pid);
      if (args.verbose) console.error(`frame ${index}: memory=${memory}`);
      if (memory !== null) peakWorkingSet = Math.max(peakWorkingSet, memory);
    }
  }
  const result = { width, height, frames, fps, init_ms: initMs, render_ms: frameMs.reduce((sum, value) => sum + value, 0), frame_ms: frameMs, peak_working_set_mb: peakWorkingSet ? peakWorkingSet / 1048576 : null, chrome, boundary: 'gl.readPixels(1 pixel) synchronous completion; no PNG capture' };
  writeFileSync(join(outDir, 'chrome-result.json'), JSON.stringify(result, null, 2));
  console.log(JSON.stringify(result));
  await cdp.send('Browser.close').catch(() => {});
} finally {
  cdp?.close(); if (browser.exitCode === null) browser.kill();
  httpServer.close();
  await sleep(150); try { rmSync(profile, { recursive: true, force: true }); } catch {}
}
