//! Persistent Chrome execution backend for browser-assisted rendering.
//!
//! `RenderWeave` owns the page lifecycle, time seeking, diagnostics, frame
//! transport and final encoding. Chrome is treated as a reusable GPU/browser
//! executor rather than a process launched for every frame.

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead as _, BufReader};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use renderweave_encode::{EncodeError, EncodeOptions, EncodeReport, encode_png_frames};
use serde_json::{Map, Value, json};
use thiserror::Error;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

const LOG_RING_CAPACITY: usize = 160;
const DIAGNOSTIC_RING_CAPACITY: usize = 64;

/// Browser frame capture protocol.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ChromeCaptureMode {
    /// Use begin-frame control for headless-shell binaries and screenshots for full Chrome.
    #[default]
    Auto,
    /// Advance and capture through `HeadlessExperimental.beginFrame`.
    BeginFrame,
    /// Capture the current surface through `Page.captureScreenshot`.
    Screenshot,
}

/// Launch and protocol settings for a persistent Chrome executor.
#[derive(Clone, Debug)]
pub struct ChromeOptions {
    /// Chrome or compatible Chromium executable. `None` discovers a standard installation.
    pub executable: Option<PathBuf>,
    /// Maximum time to wait for the `DevTools` endpoint to become ready.
    pub startup_timeout_ms: u64,
    /// Maximum time for one browser command, including shader compilation and screenshots.
    pub command_timeout_ms: u64,
    /// Additional command-line flags passed through for a pinned render profile.
    pub extra_args: Vec<String>,
    /// Frame capture protocol selection.
    pub capture_mode: ChromeCaptureMode,
    /// Timestamp interval used to advance controlled frames, in milliseconds.
    pub begin_frame_interval_ms: f64,
    /// Disable Chromium's process sandbox for trusted container environments.
    pub disable_sandbox: bool,
}

impl Default for ChromeOptions {
    fn default() -> Self {
        Self {
            executable: None,
            startup_timeout_ms: 30_000,
            command_timeout_ms: 180_000,
            extra_args: Vec::new(),
            capture_mode: ChromeCaptureMode::Auto,
            begin_frame_interval_ms: 1000.0 / 60.0,
            disable_sandbox: false,
        }
    }
}

/// One fully decoded browser frame plus the original screenshot payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChromeFrame {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    png: Vec<u8>,
}

impl ChromeFrame {
    /// Viewport width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Viewport height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Tight straight-alpha RGBA8 pixels in row-major order.
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Consumes the frame and returns its RGBA buffer for the streaming encoder.
    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }

    /// PNG bytes returned by the browser screenshot command.
    pub fn png(&self) -> &[u8] {
        &self.png
    }
}

/// Request for a browser-assisted H.264 render.
#[derive(Clone, Copy, Debug)]
pub struct ChromeVideoRequest<'a> {
    /// Local HTML entry point.
    pub input: &'a Path,
    /// Output viewport width.
    pub width: u32,
    /// Output viewport height.
    pub height: u32,
    /// Constant output frame rate.
    pub fps: u32,
    /// Number of frames to sample at `index / fps` seconds.
    pub frames: u32,
    /// Browser launch and protocol settings.
    pub options: &'a ChromeOptions,
}

/// Browser-assisted encode result and lifecycle observations.
#[derive(Clone, Debug)]
pub struct ChromeVideoReport {
    /// Final encoder report.
    pub encode: EncodeReport,
    /// Frame capture protocol used by this run.
    pub capture_mode: ChromeCaptureMode,
    /// Time spent launching Chrome, attaching a page and completing page load.
    pub startup_ms: u64,
    /// Wall time from request start through atomic MP4 publication.
    pub total_ms: u64,
    /// Wall time for the complete browser capture phase, including PNG spooling.
    pub capture_wall_ms: u64,
    /// Wall time for the final encoder phase after Chrome has been released.
    pub encode_phase_ms: u64,
    /// Total PNG bytes durably spooled between capture and encode.
    pub spooled_bytes: u64,
    /// Time spent seeking and decoding the first frame.
    pub first_frame_capture_ms: u64,
    /// Sum of all seek and screenshot capture times.
    pub capture_ms: u64,
    /// Time spent dispatching and awaiting page frame work.
    pub seek_ms: u64,
    /// Time spent requesting the PNG screenshot through `DevTools`.
    pub screenshot_ms: u64,
    /// Time spent decoding screenshots into encoder-ready RGBA.
    pub decode_ms: u64,
    /// Longest single screenshot request.
    pub max_screenshot_ms: u64,
    /// Longest single page seek.
    pub max_seek_ms: u64,
    /// Largest raw PNG screenshot received from Chrome.
    pub largest_png_bytes: usize,
    /// Sum of raw PNG screenshot bytes transferred from Chrome.
    pub total_png_bytes: usize,
    /// Browser warnings and exceptions observed through the run.
    pub diagnostics: Vec<String>,
}

/// Cumulative timing split for browser capture work.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChromeCaptureTimings {
    /// Time spent dispatching and awaiting page frame work.
    pub seek_ms: u64,
    /// Time spent requesting screenshots through `DevTools`.
    pub screenshot_ms: u64,
    /// Time spent decoding screenshot payloads into RGBA.
    pub decode_ms: u64,
    /// Number of completed captures represented by these timings.
    pub captures: u64,
    /// Longest single `DevTools` screenshot request.
    pub max_screenshot_ms: u64,
    /// Longest single page seek and frame-work wait.
    pub max_seek_ms: u64,
    /// Largest screenshot PNG received from Chrome.
    pub largest_png_bytes: usize,
    /// Sum of raw PNG bytes received from Chrome.
    pub total_png_bytes: usize,
}

/// Chrome process, `DevTools` transport, page script or encoder failure.
#[derive(Debug, Error)]
pub enum ChromeError {
    /// No installed Chrome executable could be discovered.
    #[error("cannot find a Chrome executable; pass --chrome or set RW_CHROME_EXECUTABLE")]
    ChromeNotFound,
    /// The browser process could not be started.
    #[error("cannot start Chrome at {executable}: {source}")]
    Spawn {
        /// Executable that was attempted.
        executable: PathBuf,
        /// Operating-system launch error.
        #[source]
        source: std::io::Error,
    },
    /// The browser did not publish a usable `DevTools` endpoint before the deadline.
    #[error("Chrome startup failed: {0}")]
    Startup(String),
    /// Local profile creation or cleanup failed before launch.
    #[error("{action} Chrome profile at {path}: {source}")]
    Profile {
        /// Filesystem operation being attempted.
        action: &'static str,
        /// Temporary profile directory.
        path: PathBuf,
        /// Operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// Temporary capture spooling failed.
    #[error("{action} Chrome capture spool at {path}: {source}")]
    Spool {
        /// Filesystem operation being attempted.
        action: &'static str,
        /// Temporary spool directory or frame file.
        path: PathBuf,
        /// Operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// Reading the input page failed.
    #[error("cannot read Chrome render input {path}: {source}")]
    Input {
        /// Requested input path.
        path: PathBuf,
        /// Filesystem error.
        #[source]
        source: std::io::Error,
    },
    /// A WebSocket or process I/O operation failed.
    #[error("Chrome transport failed: {0}")]
    Transport(String),
    /// A `DevTools` command did not complete before its deadline.
    #[error("Chrome command timed out after {elapsed_ms} ms: {method}")]
    Timeout {
        /// `DevTools` method that was awaiting a response.
        method: String,
        /// Elapsed command wall time.
        elapsed_ms: u64,
    },
    /// Chrome returned a protocol error.
    #[error("Chrome {method} failed: {message}")]
    Protocol {
        /// `DevTools` method that failed.
        method: String,
        /// Error detail returned by Chrome.
        message: String,
    },
    /// Page JavaScript rejected or raised an uncaught exception.
    #[error("page script failed while {action}: {message}")]
    Script {
        /// Operation that triggered script execution.
        action: &'static str,
        /// Browser-provided exception text.
        message: String,
    },
    /// A screenshot did not decode to the requested exact viewport.
    #[error("invalid Chrome screenshot: {0}")]
    InvalidScreenshot(String),
    /// Streaming RGBA frames into the common encoder failed.
    #[error(transparent)]
    Encode(#[from] EncodeError),
}

/// A reusable Chrome process and one long-lived page.
///
/// The instance amortizes browser startup, page parsing, shader compilation,
/// texture upload and JavaScript state across any number of seeks. Only one
/// screenshot command is outstanding at a time, providing explicit capture
/// backpressure and bounded memory use.
pub struct ChromeRenderer {
    child: Child,
    _profile: TempProfile,
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    session_id: String,
    next_id: u64,
    logs: Arc<Mutex<VecDeque<String>>>,
    diagnostics: VecDeque<String>,
    width: u32,
    height: u32,
    command_timeout: Duration,
    capture_timings: ChromeCaptureTimings,
    capture_mode: ChromeCaptureMode,
    begin_frame_ticks_ms: f64,
    begin_frame_interval_ms: f64,
}

impl ChromeRenderer {
    /// Launches Chrome, attaches one page and waits for the local HTML entry point to load.
    #[allow(clippy::too_many_lines)]
    pub fn open(
        input: &Path,
        width: u32,
        height: u32,
        options: &ChromeOptions,
    ) -> Result<Self, ChromeError> {
        if width == 0 || height == 0 {
            return Err(ChromeError::InvalidScreenshot(
                "viewport dimensions must be positive".to_owned(),
            ));
        }
        let input = input.canonicalize().map_err(|source| ChromeError::Input {
            path: input.to_owned(),
            source,
        })?;
        fs::metadata(&input).map_err(|source| ChromeError::Input {
            path: input.clone(),
            source,
        })?;
        let executable = options
            .executable
            .clone()
            .or_else(discover_chrome)
            .unwrap_or_else(|| PathBuf::from(default_chrome_name()));
        let capture_mode = resolve_capture_mode(options.capture_mode, &executable);
        let profile = TempProfile::create()?;
        let port = reserve_loopback_port()?;
        let mut command = Command::new(&executable);
        command
            .args([
                "--headless=new",
                "--enable-gpu",
                "--enable-webgl",
                "--ignore-gpu-blocklist",
                "--allow-file-access-from-files",
                "--remote-allow-origins=*",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-background-timer-throttling",
                "--disable-renderer-backgrounding",
                "--disable-backgrounding-occluded-windows",
                "--disable-extensions",
                "--disable-sync",
                "--metrics-recording-only",
                "--mute-audio",
                "--hide-scrollbars",
                "--force-device-scale-factor=1",
                "--force-color-profile=srgb",
            ])
            .arg(format!("--remote-debugging-port={port}"))
            .arg(format!("--user-data-dir={}", profile.path.display()));
        command.args(hardware_gpu_args());
        if options.disable_sandbox {
            command.arg("--no-sandbox");
        }
        if capture_mode == ChromeCaptureMode::BeginFrame {
            command.args([
                "--deterministic-mode",
                "--enable-begin-frame-control",
                "--disable-new-content-rendering-timeout",
                "--run-all-compositor-stages-before-draw",
                "--disable-threaded-animation",
                "--disable-threaded-scrolling",
                "--disable-checker-imaging",
                "--disable-image-animation-resync",
                "--enable-surface-synchronization",
            ]);
        }
        command
            .args(&options.extra_args)
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|source| ChromeError::Spawn {
            executable: executable.clone(),
            source,
        })?;
        let Some(stderr) = child.stderr.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ChromeError::Startup(
                "browser stderr pipe was unavailable".to_owned(),
            ));
        };
        let logs = Arc::new(Mutex::new(VecDeque::new()));
        let thread_logs = Arc::clone(&logs);
        let (line_sender, line_receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Ok(mut ring) = thread_logs.lock() {
                    if ring.len() == LOG_RING_CAPACITY {
                        ring.pop_front();
                    }
                    ring.push_back(line.clone());
                }
                let _ = line_sender.send(line);
            }
        });
        let deadline = Instant::now() + Duration::from_millis(options.startup_timeout_ms);
        let endpoint = loop {
            if let Ok(line) = line_receiver.recv_timeout(Duration::from_millis(50))
                && let Some(url) = line.strip_prefix("DevTools listening on ")
            {
                break url.trim().to_owned();
            }
            if let Ok(Some(status)) = child.try_wait() {
                let recent = recent_logs(&logs);
                return Err(ChromeError::Startup(format!(
                    "browser exited with {status}; recent output: {recent}"
                )));
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                let recent = recent_logs(&logs);
                return Err(ChromeError::Startup(format!(
                    "DevTools endpoint was not ready after {} ms; recent output: {recent}",
                    options.startup_timeout_ms
                )));
            }
        };
        let (socket, _) = tungstenite::connect(&endpoint).map_err(|error| {
            let _ = child.kill();
            let _ = child.wait();
            ChromeError::Transport(format!("cannot connect to {endpoint}: {error}"))
        })?;
        let command_timeout = Duration::from_millis(options.command_timeout_ms);
        let mut renderer = Self {
            child,
            _profile: profile,
            socket,
            session_id: String::new(),
            next_id: 1,
            logs,
            diagnostics: VecDeque::new(),
            width,
            height,
            command_timeout,
            capture_timings: ChromeCaptureTimings::default(),
            capture_mode,
            begin_frame_ticks_ms: 0.0,
            begin_frame_interval_ms: options.begin_frame_interval_ms.max(1.0),
        };
        let target =
            renderer.call_raw("Target.createTarget", json!({ "url": "about:blank" }), None)?;
        let target_id = required_string(&target, "targetId", "Target.createTarget")?;
        let attached = renderer.call_raw(
            "Target.attachToTarget",
            json!({ "targetId": target_id, "flatten": true }),
            None,
        )?;
        renderer.session_id = required_string(&attached, "sessionId", "Target.attachToTarget")?;
        renderer.call("Page.enable", json!({}))?;
        renderer.call("Runtime.enable", json!({}))?;
        renderer.call("Log.enable", json!({}))?;
        if capture_mode == ChromeCaptureMode::BeginFrame {
            renderer.call("HeadlessExperimental.enable", json!({}))?;
        }
        renderer.call(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": width,
                "height": height,
                "deviceScaleFactor": 1.0,
                "mobile": false
            }),
        )?;
        renderer.call("Page.navigate", json!({ "url": file_url(&input) }))?;
        renderer.evaluate(
            "load",
            r"(async () => {
                if (document.readyState !== 'complete') {
                    await new Promise((resolve, reject) => {
                        const timer = setTimeout(() => reject(new Error('document load timed out')), 30000);
                        addEventListener('load', () => { clearTimeout(timer); resolve(); }, { once: true });
                    });
                }
                if (document.fonts && document.fonts.ready) await document.fonts.ready;
                return { readyState: document.readyState, title: document.title };
            })()",
        )?;
        if capture_mode == ChromeCaptureMode::BeginFrame {
            renderer.call(
                "HeadlessExperimental.beginFrame",
                json!({
                    "frameTimeTicks": renderer.begin_frame_ticks_ms,
                    "interval": renderer.begin_frame_interval_ms,
                    "noDisplayUpdates": true
                }),
            )?;
            renderer.begin_frame_ticks_ms += renderer.begin_frame_interval_ms;
        }
        Ok(renderer)
    }

    /// Explicitly seeks the `HyperFrames` page, waits for its registered work and captures one frame.
    pub fn capture_at_time(&mut self, time: f64) -> Result<ChromeFrame, ChromeError> {
        let png = self.capture_png_at_time(time)?;
        let decode_started = Instant::now();
        let decoded = image::load_from_memory(&png).map_err(|error| {
            ChromeError::InvalidScreenshot(format!("PNG did not decode: {error}"))
        })?;
        let rgba = decoded.to_rgba8();
        if rgba.dimensions() != (self.width, self.height) {
            return Err(ChromeError::InvalidScreenshot(format!(
                "browser returned {}x{}, expected {}x{}",
                rgba.width(),
                rgba.height(),
                self.width,
                self.height
            )));
        }
        self.capture_timings.decode_ms = self
            .capture_timings
            .decode_ms
            .saturating_add(elapsed_ms(decode_started));
        Ok(ChromeFrame {
            width: self.width,
            height: self.height,
            rgba: rgba.into_raw(),
            png,
        })
    }

    /// Seeks and returns the original browser PNG for direct streaming into `FFmpeg`.
    #[allow(clippy::too_many_lines)]
    pub fn capture_png_at_time(&mut self, time: f64) -> Result<Vec<u8>, ChromeError> {
        if !time.is_finite() || time < 0.0 {
            return Err(ChromeError::Script {
                action: "seeking",
                message: format!("invalid seek time {time}"),
            });
        }
        let settle = if self.capture_mode == ChromeCaptureMode::BeginFrame {
            "return waits.length;"
        } else {
            "await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))); return waits.length;"
        };
        let expression = format!(
            r"(async () => {{
                const time = {time:?};
                const waits = [];
                const detail = {{
                    time,
                    waitUntil(promise) {{
                        if (!promise || typeof promise.then !== 'function') {{
                            throw new TypeError('hf-seek waitUntil expects a Promise');
                        }}
                        waits.push(Promise.resolve(promise));
                    }}
                }};
                window.dispatchEvent(new CustomEvent('hf-seek', {{ detail }}));
                if (waits.length === 0 && document.getAnimations) {{
                    for (const animation of document.getAnimations()) {{
                        animation.pause();
                        animation.currentTime = time * 1000;
                    }}
                }}
                await Promise.all(waits);
                {settle}
            }})()"
        );
        let seek_started = Instant::now();
        self.evaluate("seeking", &expression)?;
        let seek_elapsed = elapsed_ms(seek_started);
        self.capture_timings.seek_ms = self.capture_timings.seek_ms.saturating_add(seek_elapsed);
        self.capture_timings.max_seek_ms = self.capture_timings.max_seek_ms.max(seek_elapsed);
        let screenshot_started = Instant::now();
        let result = if self.capture_mode == ChromeCaptureMode::BeginFrame {
            let ticks = self.begin_frame_ticks_ms;
            self.begin_frame_ticks_ms += self.begin_frame_interval_ms;
            let result = self.call(
                "HeadlessExperimental.beginFrame",
                json!({
                    "frameTimeTicks": ticks,
                    "interval": self.begin_frame_interval_ms,
                    "screenshot": { "format": "png", "optimizeForSpeed": true }
                }),
            )?;
            if result
                .get("screenshotData")
                .and_then(Value::as_str)
                .is_none()
            {
                let retry_ticks = self.begin_frame_ticks_ms;
                self.begin_frame_ticks_ms += self.begin_frame_interval_ms;
                self.call(
                    "HeadlessExperimental.beginFrame",
                    json!({
                        "frameTimeTicks": retry_ticks,
                        "interval": self.begin_frame_interval_ms,
                        "screenshot": { "format": "png", "optimizeForSpeed": true },
                        "noDisplayUpdates": false
                    }),
                )?
            } else {
                result
            }
        } else {
            self.call(
                "Page.captureScreenshot",
                json!({
                    "format": "png",
                    "fromSurface": true,
                    "captureBeyondViewport": false,
                    "optimizeForSpeed": true
                }),
            )?
        };
        let screenshot_elapsed = elapsed_ms(screenshot_started);
        self.capture_timings.screenshot_ms = self
            .capture_timings
            .screenshot_ms
            .saturating_add(screenshot_elapsed);
        self.capture_timings.max_screenshot_ms = self
            .capture_timings
            .max_screenshot_ms
            .max(screenshot_elapsed);
        let data_field = if self.capture_mode == ChromeCaptureMode::BeginFrame {
            "screenshotData"
        } else {
            "data"
        };
        let encoded = result
            .get(data_field)
            .and_then(Value::as_str)
            .ok_or_else(|| ChromeError::InvalidScreenshot("response has no PNG data".to_owned()))?;
        let png = STANDARD.decode(encoded).map_err(|error| {
            ChromeError::InvalidScreenshot(format!("PNG base64 did not decode: {error}"))
        })?;
        self.capture_timings.largest_png_bytes =
            self.capture_timings.largest_png_bytes.max(png.len());
        self.capture_timings.total_png_bytes = self
            .capture_timings
            .total_png_bytes
            .saturating_add(png.len());
        self.capture_timings.captures = self.capture_timings.captures.saturating_add(1);
        Ok(png)
    }

    /// Returns recent browser warnings, console messages and uncaught exceptions.
    pub fn diagnostics(&self) -> Vec<String> {
        self.diagnostics.iter().cloned().collect()
    }

    /// Returns the resolved capture protocol used by this page.
    pub const fn capture_mode(&self) -> ChromeCaptureMode {
        self.capture_mode
    }

    /// Returns cumulative time split for completed seek and capture operations.
    pub const fn capture_timings(&self) -> ChromeCaptureTimings {
        self.capture_timings
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ChromeError> {
        let session = self.session_id.clone();
        self.call_raw(method, params, Some(&session))
    }

    fn call_raw(
        &mut self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value, ChromeError> {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let mut message = Map::new();
        message.insert("id".to_owned(), Value::from(id));
        message.insert("method".to_owned(), Value::from(method));
        message.insert("params".to_owned(), params);
        if let Some(session) = session {
            message.insert("sessionId".to_owned(), Value::from(session));
        }
        let text = Value::Object(message).to_string();
        self.socket
            .send(Message::Text(text.into()))
            .map_err(|error| self.transport(&error.to_string()))?;
        let started = Instant::now();
        loop {
            let Some(remaining) = self.command_timeout.checked_sub(started.elapsed()) else {
                return Err(ChromeError::Timeout {
                    method: method.to_owned(),
                    elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                });
            };
            self.set_read_timeout(remaining)?;
            let message = match self.socket.read() {
                Ok(message) => message,
                Err(error) if is_timeout(&error) => {
                    return Err(ChromeError::Timeout {
                        method: method.to_owned(),
                        elapsed_ms: u64::try_from(started.elapsed().as_millis())
                            .unwrap_or(u64::MAX),
                    });
                }
                Err(error) => return Err(self.transport(&error.to_string())),
            };
            match message {
                Message::Text(text) => {
                    let value: Value = serde_json::from_str(text.as_str())
                        .map_err(|error| self.transport(&format!("invalid CDP JSON: {error}")))?;
                    if value.get("id").and_then(Value::as_u64) == Some(id) {
                        if let Some(error) = value.get("error") {
                            return Err(ChromeError::Protocol {
                                method: method.to_owned(),
                                message: error
                                    .get("message")
                                    .and_then(Value::as_str)
                                    .unwrap_or("unknown protocol error")
                                    .to_owned(),
                            });
                        }
                        return Ok(value.get("result").cloned().unwrap_or(Value::Null));
                    }
                    if let Some(event) = value.get("method").and_then(Value::as_str) {
                        self.observe_event(event, value.get("params"));
                    }
                }
                Message::Ping(_) | Message::Pong(_) | Message::Frame(_) | Message::Binary(_) => {}
                Message::Close(frame) => {
                    return Err(self.transport(&format!("browser closed DevTools: {frame:?}")));
                }
            }
        }
    }

    fn evaluate(&mut self, action: &'static str, expression: &str) -> Result<Value, ChromeError> {
        let result = self.call(
            "Runtime.evaluate",
            json!({
                "expression": expression,
                "awaitPromise": true,
                "returnByValue": true,
                "userGesture": true
            }),
        )?;
        if let Some(details) = result.get("exceptionDetails") {
            let message = details
                .get("exception")
                .and_then(|error| error.get("description"))
                .and_then(Value::as_str)
                .or_else(|| details.get("text").and_then(Value::as_str))
                .unwrap_or("unknown page exception");
            return Err(ChromeError::Script {
                action,
                message: message.to_owned(),
            });
        }
        Ok(result
            .get("result")
            .and_then(|remote| remote.get("value"))
            .cloned()
            .unwrap_or(Value::Null))
    }

    fn observe_event(&mut self, method: &str, params: Option<&Value>) {
        let Some(params) = params else {
            return;
        };
        let message = match method {
            "Runtime.consoleAPICalled" => {
                let level = params.get("type").and_then(Value::as_str).unwrap_or("log");
                let values = params
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|args| {
                        args.iter()
                            .map(console_argument)
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                Some(format!("console.{level}: {values}"))
            }
            "Runtime.exceptionThrown" => params.get("exceptionDetails").map(|details| {
                let text = details
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("uncaught exception");
                let description = details
                    .get("exception")
                    .and_then(|error| error.get("description"))
                    .and_then(Value::as_str);
                match description {
                    Some(description) => format!("exception: {text}: {description}"),
                    None => format!("exception: {text}"),
                }
            }),
            "Log.entryAdded" => params.get("entry").map(|entry| {
                format!(
                    "log.{}: {}",
                    entry.get("level").and_then(Value::as_str).unwrap_or("info"),
                    entry.get("text").and_then(Value::as_str).unwrap_or("")
                )
            }),
            _ => None,
        };
        if let Some(message) = message {
            if self.diagnostics.len() == DIAGNOSTIC_RING_CAPACITY {
                self.diagnostics.pop_front();
            }
            self.diagnostics.push_back(message);
        }
    }

    fn set_read_timeout(&mut self, timeout: Duration) -> Result<(), ChromeError> {
        if let MaybeTlsStream::Plain(stream) = self.socket.get_mut() {
            stream
                .set_read_timeout(Some(timeout))
                .map_err(|error| self.transport(&error.to_string()))?;
        }
        Ok(())
    }

    fn transport(&self, message: &str) -> ChromeError {
        ChromeError::Transport(format!(
            "{message}; recent browser output: {}",
            recent_logs(&self.logs)
        ))
    }
}

impl Drop for ChromeRenderer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Captures a reusable browser page to a bounded temporary PNG sequence, then encodes it.
///
/// Chrome is launched once and retained through every capture. Each PNG is written before the
/// next seek, so memory holds at most one browser frame. The browser is terminated before
/// `FFmpeg` starts, preventing x264 CPU load from starving GPU composition and reducing sampled
/// peak memory. The spool is removed on success, error or cancellation.
pub fn encode_chrome_video(
    request: ChromeVideoRequest<'_>,
    destination: &Path,
    encode_options: &EncodeOptions,
) -> Result<ChromeVideoReport, ChromeError> {
    if request.frames == 0 {
        return Err(EncodeError::InvalidFrameCount.into());
    }
    if request.fps == 0 {
        return Err(EncodeError::FrameSource(
            "frame rate numerator and denominator must be positive".to_owned(),
        )
        .into());
    }
    let started = Instant::now();
    let mut chrome_options = request.options.clone();
    chrome_options.begin_frame_interval_ms = 1000.0 / f64::from(request.fps);
    let mut renderer = ChromeRenderer::open(
        request.input,
        request.width,
        request.height,
        &chrome_options,
    )?;
    let startup_ms = elapsed_ms(started);
    let capture_started = Instant::now();
    let spool = TempSpool::create()?;
    let mut paths = Vec::new();
    let mut capture_ms = 0_u64;
    let mut first_frame_capture_ms = 0_u64;
    let mut spooled_bytes = 0_u64;
    for index in 0..request.frames {
        let frame_started = Instant::now();
        let time = f64::from(index) / f64::from(request.fps);
        let frame = renderer.capture_png_at_time(time)?;
        let elapsed = elapsed_ms(frame_started);
        capture_ms = capture_ms.saturating_add(elapsed);
        if index == 0 {
            first_frame_capture_ms = elapsed;
        }
        let path = spool.path.join(format!("{index:08}.png"));
        fs::write(&path, &frame).map_err(|source| ChromeError::Spool {
            action: "write",
            path: path.clone(),
            source,
        })?;
        spooled_bytes =
            spooled_bytes.saturating_add(u64::try_from(frame.len()).unwrap_or(u64::MAX));
        paths.push(path);
    }
    let capture_wall_ms = elapsed_ms(capture_started);
    let timings = renderer.capture_timings;
    let diagnostics = renderer.diagnostics();
    let capture_mode = renderer.capture_mode();
    drop(renderer);

    let encode_started = Instant::now();
    let encode = encode_png_frames(
        request.width,
        request.height,
        request.fps,
        1,
        request.frames,
        destination,
        encode_options,
        |index| {
            let path = &paths[usize::try_from(index).map_err(|_| {
                EncodeError::FrameSource("frame index does not fit this platform".to_owned())
            })?];
            fs::read(path).map_err(|error| {
                EncodeError::FrameSource(format!(
                    "cannot read Chrome capture spool {}: {error}",
                    path.display()
                ))
            })
        },
    )?;
    let encode_phase_ms = elapsed_ms(encode_started);
    Ok(ChromeVideoReport {
        encode,
        capture_mode,
        startup_ms,
        total_ms: elapsed_ms(started),
        capture_wall_ms,
        encode_phase_ms,
        spooled_bytes,
        first_frame_capture_ms,
        capture_ms,
        seek_ms: timings.seek_ms,
        screenshot_ms: timings.screenshot_ms,
        decode_ms: timings.decode_ms,
        max_screenshot_ms: timings.max_screenshot_ms,
        max_seek_ms: timings.max_seek_ms,
        largest_png_bytes: timings.largest_png_bytes,
        total_png_bytes: timings.total_png_bytes,
        diagnostics,
    })
}

struct TempSpool {
    path: PathBuf,
}

impl TempSpool {
    fn create() -> Result<Self, ChromeError> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "renderweave-chrome-spool-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).map_err(|source| ChromeError::Spool {
            action: "create",
            path: path.clone(),
            source,
        })?;
        Ok(Self { path })
    }
}

impl Drop for TempSpool {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct TempProfile {
    path: PathBuf,
}

impl TempProfile {
    fn create() -> Result<Self, ChromeError> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("renderweave-chrome-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).map_err(|source| ChromeError::Profile {
            action: "create",
            path: path.clone(),
            source,
        })?;
        Ok(Self { path })
    }
}

impl Drop for TempProfile {
    fn drop(&mut self) {
        for _ in 0..10 {
            if fs::remove_dir_all(&self.path).is_ok() || !self.path.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn reserve_loopback_port() -> Result<u16, ChromeError> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .map_err(|error| ChromeError::Startup(format!("cannot reserve loopback port: {error}")))?;
    listener
        .local_addr()
        .map(|address| address.port())
        .map_err(|error| ChromeError::Startup(format!("cannot inspect loopback port: {error}")))
}

fn discover_chrome() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("RW_CHROME_EXECUTABLE") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    candidate_chrome_paths()
        .into_iter()
        .find(|path| path.is_file())
}

fn resolve_capture_mode(mode: ChromeCaptureMode, executable: &Path) -> ChromeCaptureMode {
    if mode != ChromeCaptureMode::Auto {
        return mode;
    }
    let name = executable
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name.contains("headless-shell") || name.contains("headless_shell") {
        ChromeCaptureMode::BeginFrame
    } else {
        ChromeCaptureMode::Screenshot
    }
}

fn candidate_chrome_paths() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if cfg!(windows) {
        for root in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
            if let Some(root) = std::env::var_os(root) {
                candidates.push(PathBuf::from(root).join("Google/Chrome/Application/chrome.exe"));
            }
        }
    } else if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from(
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        ));
    } else {
        candidates.extend([
            PathBuf::from("/usr/bin/google-chrome"),
            PathBuf::from("/usr/bin/google-chrome-stable"),
            PathBuf::from("/usr/bin/chromium"),
            PathBuf::from("/usr/bin/chromium-browser"),
        ]);
    }
    candidates
}

const fn default_chrome_name() -> &'static str {
    if cfg!(windows) {
        "chrome.exe"
    } else if cfg!(target_os = "macos") {
        "Google Chrome"
    } else {
        "google-chrome"
    }
}

#[cfg(target_os = "windows")]
fn hardware_gpu_args() -> &'static [&'static str] {
    &[
        "--use-gl=angle",
        "--use-angle=d3d11",
        "--enable-gpu-rasterization",
        "--force_high_performance_gpu",
        "--enable-unsafe-webgpu",
        "--disable-dawn-features=use_dxc",
    ]
}

#[cfg(target_os = "macos")]
fn hardware_gpu_args() -> &'static [&'static str] {
    &[
        "--use-gl=angle",
        "--use-angle=metal",
        "--enable-gpu-rasterization",
        "--enable-unsafe-webgpu",
    ]
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn hardware_gpu_args() -> &'static [&'static str] {
    &[
        "--use-gl=angle",
        "--use-angle=gl-egl",
        "--enable-gpu-rasterization",
        "--ignore-gpu-blocklist",
        "--disable-software-rasterizer",
        "--enable-unsafe-webgpu",
    ]
}

fn recent_logs(logs: &Arc<Mutex<VecDeque<String>>>) -> String {
    let Ok(logs) = logs.lock() else {
        return "<log lock poisoned>".to_owned();
    };
    logs.iter()
        .rev()
        .take(8)
        .rev()
        .cloned()
        .collect::<Vec<_>>()
        .join(" | ")
}

fn required_string(value: &Value, field: &str, method: &str) -> Result<String, ChromeError> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| ChromeError::Protocol {
            method: method.to_owned(),
            message: format!("response has no string {field}"),
        })
}

fn file_url(path: &Path) -> String {
    let mut raw = path.to_string_lossy().replace('\\', "/");
    if let Some(stripped) = raw.strip_prefix("//?/UNC/") {
        raw = format!("//{stripped}");
    } else if let Some(stripped) = raw.strip_prefix("//?/") {
        raw = stripped.to_owned();
    }
    let encoded = raw
        .as_bytes()
        .iter()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                char::from(*byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect::<String>();
    if encoded.starts_with("//") {
        format!("file:{encoded}")
    } else if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

fn console_argument(argument: &Value) -> String {
    argument.get("value").map_or_else(
        || {
            argument
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("<unavailable>")
                .to_owned()
        },
        |value| {
            value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned)
        },
    )
}

fn is_timeout(error: &tungstenite::Error) -> bool {
    matches!(
        error,
        tungstenite::Error::Io(source)
            if matches!(source.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)
    )
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::file_url;
    use std::path::Path;

    #[test]
    fn file_urls_preserve_drive_colons_and_encode_spaces() {
        assert_eq!(
            file_url(Path::new(r"C:\Users\Test User\clip.html")),
            "file:///C:/Users/Test%20User/clip.html"
        );
        assert_eq!(
            file_url(Path::new(r"\\?\C:\Users\Test User\clip.html")),
            "file:///C:/Users/Test%20User/clip.html"
        );
        assert_eq!(
            file_url(Path::new(r"\\?\UNC\server\share\clip.html")),
            "file://server/share/clip.html"
        );
    }
}
