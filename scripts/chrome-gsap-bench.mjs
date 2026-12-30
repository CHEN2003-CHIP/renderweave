#!/usr/bin/env node
// Same-protocol Chrome capture oracle for fixtures/web/gsap-bench.html + gsap-scene.js.
// Uses only Node 24 built-ins (native WebSocket, fetch and child_process).

import { spawn, execFile } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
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
const frames = Number(args.frames ?? 30), fps = Number(args.fps ?? 10);
const outDir = resolve(args['out-dir'] ?? 'target/bench/chrome');
const chrome = args.chrome ?? process.env.CHROME_PATH ?? 'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe';
if (!(width > 0 && height > 0 && frames > 0 && fps > 0)) throw new Error('width, height, frames and fps must be positive');

mkdirSync(outDir, { recursive: true });
const fixture = readFileSync(resolve(args.html ?? 'fixtures/web/gsap-bench.html'), 'utf8');
const gsapUrl = pathToFileURL(resolve(args.gsap ?? 'target/e2e/gsap.min.js')).href;
const sceneUrl = pathToFileURL(resolve(args.scene ?? 'fixtures/web/gsap-scene.js')).href;
const bootstrap = `<script src="${gsapUrl}"></script><script src="${sceneUrl}"></script><script>globalThis.__setTime = setupRenderWeaveScene(gsap); __setTime(0);</script>`;
if (!fixture.includes('</body>')) throw new Error('fixture must contain </body>');
const assembled = fixture.replace('</body>', `${bootstrap}</body>`);
const htmlPath = join(outDir, 'assembled.html');
writeFileSync(htmlPath, assembled);

const freePort = () => new Promise((resolvePort, reject) => {
  const server = createServer();
  server.once('error', reject);
  server.listen(0, '127.0.0.1', () => { const { port } = server.address(); server.close(() => resolvePort(port)); });
});

class Cdp {
  constructor(url) {
    this.nextId = 1;
    this.pending = new Map();
    this.events = [];
    this.socket = new WebSocket(url);
    this.opened = new Promise((resolveOpen, reject) => {
      this.socket.addEventListener('open', resolveOpen, { once: true });
      this.socket.addEventListener('error', reject, { once: true });
    });
    this.socket.addEventListener('message', event => {
      const message = JSON.parse(event.data);
      if (message.id) {
        const pending = this.pending.get(message.id);
        if (!pending) return;
        this.pending.delete(message.id);
        if (message.error) pending.reject(new Error(`${pending.method}: ${message.error.message}`));
        else pending.resolve(message.result);
      } else {
        this.events.push(message);
      }
    });
  }
  async send(method, params = {}) {
    await this.opened;
    const id = this.nextId++;
    const result = new Promise((resolveResult, reject) => this.pending.set(id, { resolve: resolveResult, reject, method }));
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
    const value = Number(stdout.trim());
    return Number.isFinite(value) ? value : null;
  } catch { return null; }
}

const sleep = milliseconds => new Promise(resolveSleep => setTimeout(resolveSleep, milliseconds));
const profile = mkdtempSync(join(tmpdir(), 'rw-chrome-gsap-'));
const port = await freePort();
const browser = spawn(chrome, [
  '--headless=new', '--disable-gpu', '--no-sandbox', '--hide-scrollbars', '--disable-extensions',
  '--disable-background-networking', '--force-device-scale-factor=1', '--no-first-run',
  `--remote-debugging-port=${port}`, `--user-data-dir=${profile}`, `--window-size=${width},${height}`, 'about:blank',
], { stdio: ['ignore', 'ignore', 'pipe'] });
let stderr = '';
browser.stderr.on('data', chunk => { stderr += chunk.toString(); });

let cdp;
try {
  let target;
  for (let attempt = 0; attempt < 200 && !target; attempt++) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
      target = list.find(entry => entry.type === 'page');
    } catch {}
    if (!target) await sleep(50);
  }
  if (!target) throw new Error(`Chrome DevTools endpoint did not start: ${stderr}`);
  cdp = new Cdp(target.webSocketDebuggerUrl);
  await cdp.send('Page.enable');
  await cdp.send('Runtime.enable');
  await cdp.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });

  const initStart = performance.now();
  await cdp.send('Page.navigate', { url: pathToFileURL(htmlPath).href });
  let ready = false;
  for (let attempt = 0; attempt < 400; attempt++) {
    const probe = await cdp.send('Runtime.evaluate', { expression: "document.readyState === 'complete' && typeof __setTime === 'function'", returnByValue: true });
    if (probe.result.value === true) { ready = true; break; }
    await sleep(25);
  }
  if (!ready) {
    const exceptions = cdp.events.filter(event => event.method === 'Runtime.exceptionThrown').map(event => event.params.exceptionDetails.text + ': ' + (event.params.exceptionDetails.exception?.description ?? ''));
    throw new Error(`Chrome page did not initialize GSAP: ${exceptions.join(' | ') || stderr}`);
  }
  const initMs = performance.now() - initStart;
  const frameMs = [];
  let peakWorkingSet = 0;
  for (let index = 0; index < frames; index++) {
    const seconds = index / fps;
    const frameStart = performance.now();
    const evaluated = await cdp.send('Runtime.evaluate', { expression: `void __setTime(${seconds.toFixed(9)})`, returnByValue: true });
    if (evaluated.exceptionDetails) throw new Error(`__setTime failed: ${evaluated.exceptionDetails.text}`);
    const screenshot = await cdp.send('Page.captureScreenshot', { format: 'png', fromSurface: true, captureBeyondViewport: false, optimizeForSpeed: true });
    frameMs.push(performance.now() - frameStart);
    writeFileSync(join(outDir, `frame-${String(index).padStart(4, '0')}.png`), Buffer.from(screenshot.data, 'base64'));
    if (index % 5 === 0 || index + 1 === frames) {
      const memory = await processTreeWorkingSetBytes(browser.pid);
      if (memory !== null) peakWorkingSet = Math.max(peakWorkingSet, memory);
    }
  }
  const result = {
    width, height, frames, fps, init_ms: initMs,
    capture_ms: frameMs.reduce((sum, value) => sum + value, 0),
    frame_ms: frameMs,
    peak_working_set_mb: peakWorkingSet ? peakWorkingSet / 1048576 : null,
    chrome,
  };
  writeFileSync(join(outDir, 'chrome-result.json'), JSON.stringify(result, null, 2));
  console.log(JSON.stringify(result));
  await cdp.send('Browser.close').catch(() => {});
} finally {
  cdp?.close();
  if (browser.exitCode === null) browser.kill();
  await sleep(150);
  try { rmSync(profile, { recursive: true, force: true }); } catch {}
}
