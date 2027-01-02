//! Persistent Chrome execution backend for browser-assisted rendering.
//!
//! `RenderWeave` owns the page lifecycle, time seeking, diagnostics, frame
//! transport and final encoding. Chrome is treated as a reusable GPU/browser
//! executor rather than a process launched for every frame.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use renderweave_encode::{
    EncodeError, EncodeOptions, EncodeReport, concat_mp4_segments, encode_png_frames,
};
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};
use thiserror::Error;

#[cfg(feature = "provision")]
pub mod provision;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

const LOG_RING_CAPACITY: usize = 160;
const DIAGNOSTIC_RING_CAPACITY: usize = 64;
const PROGRESS_SCHEMA: &str = "renderweave.chrome-render-progress.v1";
const CHECKPOINT_SCHEMA: &str = "renderweave.chrome-png-checkpoint.v1";
static PROGRESS_SEQUENCE: AtomicU64 = AtomicU64::new(1);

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

/// Conservative policy for reusing one captured PNG across frames of a static page.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ChromeStaticFrameMode {
    /// Disable static-frame detection and reuse.
    Off,
    /// Reuse one capture only when the local HTML is conservatively classified as time-independent.
    #[default]
    Auto,
    /// Trust the caller that every sampled frame is visually identical.
    Force,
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
    /// Share one Chrome process across multiple worker pages; false launches one process per worker.
    pub shared_worker_browser: bool,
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
            shared_worker_browser: true,
        }
    }
}

/// Evidence-bounded capture and encode worker plan derived from a memory budget.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChromeWorkerPlan {
    /// Selected capture worker count.
    pub capture_workers: u32,
    /// Selected concurrent encoded-segment worker count.
    pub encode_workers: u32,
    /// Conservative expected peak process-tree RSS for the capture plan.
    pub estimated_capture_rss_mib: u64,
    /// Stable explanation for the capture choice.
    pub capture_reason: &'static str,
    /// Stable explanation for the segment-encoding choice.
    pub encode_reason: &'static str,
    /// Whether measured safe conditions select capture/segment-encode overlap.
    pub overlap_encode: bool,
    /// Stable explanation for the overlap choice.
    pub overlap_reason: &'static str,
    /// Conservative expected overlap peak RSS, or zero when overlap is not selected.
    pub estimated_overlap_peak_rss_mib: u64,
    /// Memory budget supplied by the caller before host inspection.
    pub requested_memory_budget_mb: u64,
    /// Budget after taking the smaller host-available snapshot into account.
    pub effective_memory_budget_mb: u64,
    /// Available host memory observed while planning, in bytes.
    pub available_memory_bytes: Option<u64>,
    /// Source of the memory observation, or `not_probed` for the pure planner.
    pub memory_source: &'static str,
}

/// Point-in-time host memory observation used by automatic Chrome worker planning.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChromeHostMemory {
    /// Memory that can be made available without swapping, in bytes.
    pub available_bytes: u64,
    /// Logical RAM visible to this process or its Linux control group, in bytes.
    pub total_bytes: u64,
    /// Observation source: `system` or `system+cgroup`.
    pub source: &'static str,
}

/// Reads a short-lived host memory snapshot for `evidence-auto` planning.
///
/// On Linux, the smaller of system-available memory and the remaining control-group
/// allowance is reported. Other platforms report the operating system's available memory.
/// The result is advisory: it is neither a reservation nor a GPU/VRAM measurement.
pub fn probe_chrome_host_memory() -> Option<ChromeHostMemory> {
    let system = sysinfo::System::new_with_specifics(
        sysinfo::RefreshKind::nothing().with_memory(sysinfo::MemoryRefreshKind::everything()),
    )
    .ok()?;
    let system_total = system.total_memory();
    let system_available = system.available_memory();
    if system_total == 0 {
        return None;
    }
    let mut available = system_available;
    let mut total = system_total;
    let mut source = "system";
    if let Some(limits) = system.cgroup_limits()
        && limits.total_memory > 0
    {
        // The library reports the hard limit minus current charge. This deliberately does
        // not count reclaimable cache, keeping the planning snapshot conservative.
        available = available.min(limits.free_memory);
        total = total.min(limits.total_memory);
        source = "system+cgroup";
    }
    Some(ChromeHostMemory {
        available_bytes: available,
        total_bytes: total,
        source,
    })
}

/// Plans workers conservatively from measured elbows instead of scaling to all CPUs.
///
/// The 1080p measurements showed a capture benefit at two workers, no further benefit at
/// four, and an encode-phase benefit at two workers. Automatic planning therefore never
/// selects more than two. Short jobs keep one capture worker to avoid startup cost.
pub const fn plan_chrome_workers(
    frames: u32,
    chunk_frames: Option<u32>,
    memory_budget_mb: u64,
) -> ChromeWorkerPlan {
    plan_chrome_workers_with_memory(
        frames,
        chunk_frames,
        memory_budget_mb,
        memory_budget_mb,
        None,
        "not_probed",
    )
}

/// Plans workers from a fresh host-available memory snapshot.
///
/// The caller's budget remains an upper bound. If less host memory is currently available,
/// the smaller allowance is used at the same measured worker thresholds. Planning does not
/// reserve memory, inspect VRAM or continuously re-plan a running render.
pub fn plan_chrome_workers_live(
    frames: u32,
    chunk_frames: Option<u32>,
    memory_budget_mb: u64,
) -> ChromeWorkerPlan {
    let snapshot = probe_chrome_host_memory();
    let available_mb = snapshot.map(|memory| memory.available_bytes / (1024 * 1024));
    let effective = available_mb.map_or(memory_budget_mb, |available| {
        memory_budget_mb.min(available)
    });
    plan_chrome_workers_with_memory(
        frames,
        chunk_frames,
        memory_budget_mb,
        effective,
        snapshot.map(|memory| memory.available_bytes),
        snapshot.map_or("unavailable", |memory| memory.source),
    )
}

const fn plan_chrome_workers_with_memory(
    frames: u32,
    chunk_frames: Option<u32>,
    requested_memory_budget_mb: u64,
    memory_budget_mb: u64,
    available_memory_bytes: Option<u64>,
    memory_source: &'static str,
) -> ChromeWorkerPlan {
    let allow_two_capture = frames >= 24 && memory_budget_mb >= 768;
    let capture_workers = if allow_two_capture { 2 } else { 1 };
    let capture_reason = if capture_workers == 2 {
        "long-enough job and at least 768 MiB budget for two measured capture workers"
    } else if frames < 24 {
        "short job keeps one capture worker to avoid duplicate startup"
    } else {
        "memory budget below 768 MiB keeps one capture worker"
    };
    let enough_segments = match chunk_frames {
        Some(chunk) if chunk > 0 => frames > chunk,
        _ => false,
    };
    let allow_two_encode = enough_segments && memory_budget_mb >= 512;
    let encode_workers = if allow_two_encode { 2 } else { 1 };
    let encode_reason = if encode_workers == 2 {
        "at least two segments and 512 MiB budget select the measured two-worker elbow"
    } else if !enough_segments {
        "fewer than two encoded segments keeps one encoder"
    } else {
        "memory budget below 512 MiB keeps one encoder"
    };
    let enough_overlap_segments = match chunk_frames {
        Some(chunk) if chunk > 0 => frames >= 180 && frames >= chunk.saturating_mul(2),
        _ => false,
    };
    let overlap_encode = enough_overlap_segments && memory_budget_mb >= 1536;
    let overlap_reason = if overlap_encode {
        "at least 180 frames, multiple meaningful segments and 1536 MiB budget cover the measured 1069 MiB overlap peak"
    } else if !enough_overlap_segments {
        "overlap requires at least 180 frames and two meaningful encoded segments"
    } else {
        "memory budget below 1536 MiB keeps capture and encoding sequential"
    };
    ChromeWorkerPlan {
        capture_workers,
        encode_workers,
        estimated_capture_rss_mib: if capture_workers == 2 { 700 } else { 400 },
        capture_reason,
        encode_reason,
        overlap_encode,
        overlap_reason,
        estimated_overlap_peak_rss_mib: if overlap_encode { 1100 } else { 0 },
        requested_memory_budget_mb,
        effective_memory_budget_mb: memory_budget_mb,
        available_memory_bytes,
        memory_source,
    }
}

/// Result of standalone Chrome cache maintenance.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChromeCachePruneReport {
    /// Inactive PNG checkpoint keys removed.
    pub png_keys: u32,
    /// Bytes reclaimed from PNG checkpoint keys.
    pub png_bytes: u64,
    /// Inactive encoded segments removed.
    pub segment_keys: u32,
    /// Bytes reclaimed from encoded segments.
    pub segment_bytes: u64,
    /// Estimated remaining PNG and segment bytes.
    pub remaining_bytes: u64,
}

/// Evicts unlocked inactive Chrome cache entries down to a byte budget.
///
/// PNG keys obey OS leases and eviction markers. Encoded segments recently used by another
/// renderer are protected by the same five-minute grace window as inline maintenance.
pub fn prune_chrome_cache(
    cache_dir: &Path,
    max_bytes: u64,
) -> Result<ChromeCachePruneReport, ChromeError> {
    let png_store = ChromeCheckpointStore {
        root: cache_dir
            .join("chrome-png-v1")
            .join("__standalone_maintenance__"),
        width: 0,
        height: 0,
    };
    let png = png_store.prune(max_bytes);
    let segment_budget = max_bytes.saturating_sub(png.remaining_bytes);
    let segments = ChromeSegmentStore::new(cache_dir)?.prune(segment_budget, &[]);
    Ok(ChromeCachePruneReport {
        png_keys: png.keys,
        png_bytes: png.bytes,
        segment_keys: segments.keys,
        segment_bytes: segments.bytes,
        remaining_bytes: png.remaining_bytes.saturating_add(segments.remaining_bytes),
    })
}

/// Result of a side-effect-free browser discovery and `--version` probe.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChromeAvailability {
    /// Executable selected from options, environment, standard paths or `PATH`.
    pub executable: PathBuf,
    /// Whether `--version` exited successfully.
    pub available: bool,
    /// First line printed by the browser, when available.
    pub version: Option<String>,
    /// Capture protocol selected from the executable name and configured mode.
    pub expected_capture_mode: Option<ChromeCaptureMode>,
    /// Whether the selected executable is a Chrome headless-shell binary.
    pub headless_shell: bool,
}

/// Discovers the configured browser and probes its version without launching a page or GPU.
pub fn probe_chrome(options: &ChromeOptions) -> ChromeAvailability {
    let executable = selected_executable(options);
    let headless_shell = executable_name_is_headless_shell(&executable);
    let output = std::process::Command::new(&executable)
        .arg("--version")
        .output();
    let version = output.ok().and_then(|output| {
        if !output.status.success() {
            return None;
        }
        let text = if output.stdout.is_empty() {
            String::from_utf8_lossy(&output.stderr).into_owned()
        } else {
            String::from_utf8_lossy(&output.stdout).into_owned()
        };
        text.lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_owned)
    });
    let available = version.is_some();
    let expected_capture_mode = version
        .as_ref()
        .map(|_| resolve_capture_mode(options.capture_mode, &executable));
    ChromeAvailability {
        executable,
        available,
        version,
        expected_capture_mode,
        headless_shell,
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
    /// Independent persistent browser workers used to capture missing frames.
    pub workers: u32,
    /// Browser launch and protocol settings.
    pub options: &'a ChromeOptions,
    /// Optional verified PNG checkpoint directory for restart reuse.
    pub cache_dir: Option<&'a Path>,
    /// Maximum retained checkpoint bytes across keys; zero disables automatic eviction.
    pub cache_max_bytes: u64,
    /// Optional independently encoded frame segment size; requires `cache_dir`.
    pub chunk_frames: Option<u32>,
    /// Maximum concurrent segment encoders when `chunk_frames` is enabled.
    pub encode_workers: u32,
    /// Encode completed segments while later frames are still being captured.
    pub overlap_encode: bool,
    /// Optional atomic JSON progress snapshot updated during the run.
    pub progress_file: Option<&'a Path>,
    /// Optional cooperative cancellation marker checked before frames and publication.
    pub cancel_file: Option<&'a Path>,
    /// Policy for proving and reusing a single PNG across visually static frames.
    pub static_frame_mode: ChromeStaticFrameMode,
}

/// Browser-assisted encode result and lifecycle observations.
#[derive(Clone, Debug)]
pub struct ChromeVideoReport {
    /// Final encoder report.
    pub encode: EncodeReport,
    /// Frame capture protocol used by this run.
    pub capture_mode: ChromeCaptureMode,
    /// Requested maximum number of capture workers.
    pub workers: u32,
    /// Static-frame reuse policy selected by the caller.
    pub static_frame_mode: ChromeStaticFrameMode,
    /// Whether this run proved or was explicitly told that every sampled frame is identical.
    pub static_frames_eligible: bool,
    /// Stable reason for the static-frame decision.
    pub static_frame_reason: &'static str,
    /// Missing frames populated by copying the first captured PNG without another browser capture.
    pub static_frames_reused: u32,
    /// Number of browser processes that were actually launched for cache misses.
    pub workers_launched: u32,
    /// Number of OS browser processes launched for the pool (`1` for a shared pool).
    pub browser_processes_launched: u32,
    /// Whether multiple capture pages shared one browser process.
    pub shared_browser_pool: bool,
    /// Startup time observed for each launched browser worker.
    pub worker_startups_ms: Vec<u64>,
    /// Maximum startup time among launched browser workers, or zero when every frame was cached.
    pub startup_ms: u64,
    /// Wall time from request start through atomic MP4 publication.
    pub total_ms: u64,
    /// Wall time for the complete browser capture phase, including PNG spooling.
    pub capture_wall_ms: u64,
    /// Wall time for the final encoder phase after Chrome has been released.
    pub encode_phase_ms: u64,
    /// Whether completed segments were encoded while later frames were still being captured.
    pub overlap_encode: bool,
    /// Longest active duration of one overlapped segment-encoding worker, or zero when disabled.
    pub encode_work_ms: u64,
    /// Total PNG frame bytes available to the encoder from new captures or verified checkpoints.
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
    /// Verified PNG frames reused from `cache_dir`.
    pub cache_hits: u64,
    /// Frames captured and durably stored in `cache_dir`.
    pub cache_misses: u64,
    /// Corrupt or incomplete checkpoint entries discarded and recaptured.
    pub checkpoint_repairs: u64,
    /// Stable content key for this render profile and project tree.
    pub checkpoint_key: String,
    /// Time spent hashing the browser executable and project tree into `checkpoint_key`.
    pub checkpoint_key_ms: u64,
    /// Peak resident memory observed across this process and its descendants.
    pub peak_process_tree_rss_bytes: Option<u64>,
    /// Largest number of processes in the sampled tree at the peak-RSS observation.
    pub peak_process_tree_process_count: Option<u32>,
    /// Number of successful in-process memory samples collected during the render.
    pub memory_samples: u64,
    /// Configured capture-concurrency high-water RSS, when adaptive capture is enabled.
    pub rss_high_water_bytes: Option<u64>,
    /// Number of observed downshifts to one capture worker.
    pub rss_downshift_count: u32,
    /// Number of observed restorations above the 80% recovery threshold.
    pub rss_upshift_count: u32,
    /// Minimum active capture-worker allowance selected by adaptive RSS control.
    pub minimum_active_capture_workers: Option<u32>,
    /// Number of observed downshifts of segment encoders to one worker.
    pub rss_encode_downshift_count: u32,
    /// Number of observed segment-encoder restorations above the recovery threshold.
    pub rss_encode_upshift_count: u32,
    /// Minimum active encoded-segment allowance selected by adaptive RSS control.
    pub minimum_active_encode_workers: Option<u32>,
    /// Inactive checkpoint keys removed to satisfy `cache_max_bytes`.
    pub cache_evicted_keys: u32,
    /// Bytes reclaimed by checkpoint eviction during this run.
    pub cache_evicted_bytes: u64,
    /// Remaining checkpoint bytes after optional eviction.
    pub cache_remaining_bytes: u64,
    /// Verified encoded segments reused from the content-addressed segment cache.
    pub segments_reused: u32,
    /// Encoded segments created during this run.
    pub segments_created: u32,
    /// Requested maximum concurrent segment encoder count.
    pub encode_workers: u32,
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
    /// Request paths or limits would make run control unsafe.
    #[error("invalid Chrome render request: {0}")]
    InvalidRequest(String),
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
    /// The caller-created cancellation marker stopped the render cooperatively.
    #[error("render cancelled")]
    Cancelled,
    /// The observed process-tree RSS exceeded the caller's cooperative limit.
    #[error(
        "Chrome render exceeded the process-tree RSS limit: observed {observed_bytes} bytes, limit {limit_bytes} bytes"
    )]
    MemoryLimitExceeded {
        /// Configured process-tree ceiling in bytes.
        limit_bytes: u64,
        /// Sampled RSS that triggered the limit.
        observed_bytes: u64,
    },
    /// Reading, hashing or publishing a project or checkpoint file failed.
    #[error("{action} {path}: {source}")]
    Checkpoint {
        /// Filesystem operation being attempted.
        action: &'static str,
        /// File or directory involved.
        path: PathBuf,
        /// Operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// Browser provisioning failed while resolving, downloading, verifying or extracting.
    #[error("Chrome provisioning failed: {0}")]
    Provision(String),
    /// A caller-supplied archive digest did not match the downloaded or recorded digest.
    #[error("browser archive SHA-256 mismatch: expected {expected}, got {actual}")]
    Sha256Mismatch {
        /// Caller-supplied or recorded digest.
        expected: String,
        /// Digest computed from the archive under inspection.
        actual: String,
    },
}

/// A reusable Chrome process and one long-lived page.
///
/// The instance amortizes browser startup, page parsing, shader compilation,
/// texture upload and JavaScript state across any number of seeks. Only one
/// screenshot command is outstanding at a time, providing explicit capture
/// backpressure and bounded memory use.
pub struct ChromeRenderer {
    process: Option<OwnedProcess>,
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

struct OwnedProcess {
    child: Child,
    _profile: TempProfile,
}

struct LaunchedChrome {
    process: OwnedProcess,
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    logs: Arc<Mutex<VecDeque<String>>>,
    capture_mode: ChromeCaptureMode,
    endpoint: String,
}

fn prepare_input(input: &Path, width: u32, height: u32) -> Result<PathBuf, ChromeError> {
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
    Ok(input)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct StaticFrameDecision {
    eligible: bool,
    reason: &'static str,
}

fn resolve_static_frame_mode(mode: ChromeStaticFrameMode, input: &Path) -> StaticFrameDecision {
    match mode {
        ChromeStaticFrameMode::Off => StaticFrameDecision {
            eligible: false,
            reason: "disabled_by_caller",
        },
        ChromeStaticFrameMode::Force => StaticFrameDecision {
            eligible: true,
            reason: "forced_by_caller",
        },
        ChromeStaticFrameMode::Auto => classify_static_input(input),
    }
}

fn classify_static_input(input: &Path) -> StaticFrameDecision {
    const MAX_STATIC_INPUT_BYTES: u64 = 4 * 1024 * 1024;
    let ineligible = |reason| StaticFrameDecision {
        eligible: false,
        reason,
    };
    let Ok(metadata) = fs::metadata(input) else {
        return ineligible("input_unreadable");
    };
    if metadata.len() > MAX_STATIC_INPUT_BYTES {
        return ineligible("input_exceeds_static_classifier_limit");
    }
    let Ok(source) = fs::read_to_string(input) else {
        return ineligible("input_not_utf8_or_unreadable");
    };
    let lower = source.to_ascii_lowercase();
    for (marker, reason) in [
        ("<script", "script_element_present"),
        ("<link", "stylesheet_or_linked_resource_present"),
        ("<img", "image_element_may_animate"),
        ("<image", "svg_image_may_animate"),
        ("<video", "video_element_present"),
        ("<audio", "audio_element_present"),
        ("<canvas", "canvas_element_present"),
        ("<iframe", "nested_browsing_context_present"),
        ("<frame", "nested_browsing_context_present"),
        ("<portal", "nested_browsing_context_present"),
        ("<object", "embedded_object_present"),
        ("<embed", "embedded_object_present"),
        ("<applet", "embedded_object_present"),
        ("<input", "editable_or_form_control_present"),
        ("<textarea", "editable_or_form_control_present"),
        ("<select", "editable_or_form_control_present"),
        ("contenteditable", "editable_or_form_control_present"),
        ("<animate", "declarative_svg_animation_present"),
        ("<set", "declarative_svg_set_present"),
        ("<discard", "declarative_svg_discard_present"),
        ("<use", "external_svg_reference_present"),
        ("<marquee", "automatic_marquee_present"),
        ("<blink", "automatic_blink_present"),
        ("http-equiv", "meta_refresh_or_equiv_present"),
        ("@import", "imported_css_may_be_time_dependent"),
        ("@keyframes", "css_keyframes_present"),
        ("animation", "css_animation_or_animatable_property_present"),
        ("transition", "css_transition_present"),
        ("image-set(", "external_or_animated_css_resource_present"),
        ("url(", "external_or_animated_css_resource_present"),
    ] {
        if lower.contains(marker) {
            return ineligible(reason);
        }
    }
    if has_inline_event_handler(&lower) {
        return ineligible("inline_event_handler_present");
    }
    StaticFrameDecision {
        eligible: true,
        reason: "eligible_static_document",
    }
}

fn has_inline_event_handler(lower: &str) -> bool {
    let bytes = lower.as_bytes();
    for index in 0..bytes.len().saturating_sub(3) {
        if bytes[index] != b'o'
            || bytes[index + 1] != b'n'
            || (index > 0 && !bytes[index - 1].is_ascii_whitespace())
        {
            continue;
        }
        let mut cursor = index + 2;
        while cursor < bytes.len() && bytes[cursor].is_ascii_alphabetic() {
            cursor += 1;
        }
        if cursor == index + 2 {
            continue;
        }
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if bytes.get(cursor) == Some(&b'=') {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_lines)]
fn launch_chrome(options: &ChromeOptions) -> Result<LaunchedChrome, ChromeError> {
    let executable = selected_executable(options);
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
    Ok(LaunchedChrome {
        process: OwnedProcess {
            child,
            _profile: profile,
        },
        socket,
        logs,
        capture_mode,
        endpoint,
    })
}

struct SharedChromeBrowser {
    process: OwnedProcess,
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    next_id: u64,
    logs: Arc<Mutex<VecDeque<String>>>,
    capture_mode: ChromeCaptureMode,
    endpoint: String,
    command_timeout: Duration,
}

impl SharedChromeBrowser {
    fn launch(options: &ChromeOptions) -> Result<Self, ChromeError> {
        let launched = launch_chrome(options)?;
        Ok(Self {
            process: launched.process,
            socket: launched.socket,
            next_id: 1,
            logs: launched.logs,
            capture_mode: launched.capture_mode,
            endpoint: launched.endpoint,
            command_timeout: Duration::from_millis(options.command_timeout_ms),
        })
    }

    fn call(&mut self, method: &str, params: &Value) -> Result<Value, ChromeError> {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let text = json!({ "id": id, "method": method, "params": params }).to_string();
        self.socket
            .send(Message::Text(text.into()))
            .map_err(|error| self.transport(&error.to_string()))?;
        let started = Instant::now();
        loop {
            let Some(remaining) = self.command_timeout.checked_sub(started.elapsed()) else {
                return Err(ChromeError::Timeout {
                    method: method.to_owned(),
                    elapsed_ms: elapsed_ms(started),
                });
            };
            if let MaybeTlsStream::Plain(stream) = self.socket.get_mut() {
                stream
                    .set_read_timeout(Some(remaining))
                    .map_err(|error| self.transport(&error.to_string()))?;
            }
            let message = match self.socket.read() {
                Ok(message) => message,
                Err(error) if is_timeout(&error) => {
                    return Err(ChromeError::Timeout {
                        method: method.to_owned(),
                        elapsed_ms: elapsed_ms(started),
                    });
                }
                Err(error) => return Err(self.transport(&error.to_string())),
            };
            if let Message::Text(text) = message {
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
            }
        }
    }

    fn open_page(
        &mut self,
        input: &Path,
        width: u32,
        height: u32,
        options: &ChromeOptions,
    ) -> Result<ChromeRenderer, ChromeError> {
        let input = prepare_input(input, width, height)?;
        let target = self.call("Target.createTarget", &json!({ "url": "about:blank" }))?;
        let target_id = required_string(&target, "targetId", "Target.createTarget")?;
        let (socket, _) = tungstenite::connect(&self.endpoint).map_err(|error| {
            ChromeError::Transport(format!(
                "cannot connect worker DevTools session to {}: {error}",
                self.endpoint
            ))
        })?;
        let mut renderer = ChromeRenderer {
            process: None,
            socket,
            session_id: String::new(),
            next_id: 1,
            logs: Arc::clone(&self.logs),
            diagnostics: VecDeque::new(),
            width,
            height,
            command_timeout: Duration::from_millis(options.command_timeout_ms),
            capture_timings: ChromeCaptureTimings::default(),
            capture_mode: self.capture_mode,
            begin_frame_ticks_ms: 0.0,
            begin_frame_interval_ms: options.begin_frame_interval_ms.max(1.0),
        };
        let attached = renderer.call_raw(
            "Target.attachToTarget",
            json!({ "targetId": target_id, "flatten": true }),
            None,
        )?;
        renderer.session_id = required_string(&attached, "sessionId", "Target.attachToTarget")?;
        renderer.configure_page(&input)?;
        Ok(renderer)
    }

    fn transport(&self, message: &str) -> ChromeError {
        ChromeError::Transport(format!(
            "{message}; recent browser output: {}",
            recent_logs(&self.logs)
        ))
    }
}

impl Drop for SharedChromeBrowser {
    fn drop(&mut self) {
        let _ = self.process.child.kill();
        let _ = self.process.child.wait();
    }
}

impl ChromeRenderer {
    /// Launches Chrome, attaches one page and waits for the local HTML entry point to load.
    pub fn open(
        input: &Path,
        width: u32,
        height: u32,
        options: &ChromeOptions,
    ) -> Result<Self, ChromeError> {
        let input = prepare_input(input, width, height)?;
        let launched = launch_chrome(options)?;
        let mut renderer = Self {
            process: Some(launched.process),
            socket: launched.socket,
            session_id: String::new(),
            next_id: 1,
            logs: launched.logs,
            diagnostics: VecDeque::new(),
            width,
            height,
            command_timeout: Duration::from_millis(options.command_timeout_ms),
            capture_timings: ChromeCaptureTimings::default(),
            capture_mode: launched.capture_mode,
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
        renderer.configure_page(&input)?;
        Ok(renderer)
    }

    #[allow(clippy::too_many_lines)]
    fn configure_page(&mut self, input: &Path) -> Result<(), ChromeError> {
        self.call("Page.enable", json!({}))?;
        self.call("Runtime.enable", json!({}))?;
        self.call("Log.enable", json!({}))?;
        if self.capture_mode == ChromeCaptureMode::BeginFrame {
            self.call("HeadlessExperimental.enable", json!({}))?;
        }
        self.call(
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": self.width,
                "height": self.height,
                "deviceScaleFactor": 1.0,
                "mobile": false
            }),
        )?;
        self.call("Page.navigate", json!({ "url": file_url(input) }))?;
        self.evaluate(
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
        if self.capture_mode == ChromeCaptureMode::BeginFrame {
            self.call(
                "HeadlessExperimental.beginFrame",
                json!({
                    "frameTimeTicks": self.begin_frame_ticks_ms,
                    "interval": self.begin_frame_interval_ms,
                    "noDisplayUpdates": true
                }),
            )?;
            self.begin_frame_ticks_ms += self.begin_frame_interval_ms;
        }
        Ok(())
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
        // A background page target does not receive animation frames. Waiting for them in a
        // shared Chrome can block forever even though captureScreenshot can paint that target.
        // Visible pages still wait for two frames; hidden pages rely on the screenshot flush.
        let settle = if self.capture_mode == ChromeCaptureMode::BeginFrame {
            "return waits.length;"
        } else {
            "if (document.visibilityState === 'visible') await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))); return waits.length;"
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

    /// Evaluates a page expression and returns its JSON value after awaiting promises.
    ///
    /// This is intended for bounded diagnostics and state inspection. Rendering itself still
    /// uses explicit seeks and captures; callers must serialize access through `&mut self`.
    pub fn evaluate_json(&mut self, expression: &str) -> Result<Value, ChromeError> {
        self.evaluate("evaluating JSON", expression)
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
        if self.session_id.is_empty() {
            self.call_raw(method, params, None)
        } else {
            let session = self.session_id.clone();
            self.call_raw(method, params, Some(&session))
        }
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
        if let Some(process) = &mut self.process {
            let _ = process.child.kill();
            let _ = process.child.wait();
        }
    }
}

const RSS_SAMPLE_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Clone, Copy, Debug, Default)]
struct ChromeProcessTreeSample {
    peak_rss_bytes: u64,
    peak_process_count: u32,
    samples: u64,
    limit_exceeded_bytes: u64,
    rss_downshift_count: u32,
    rss_upshift_count: u32,
    minimum_active_capture_workers: u32,
    rss_encode_downshift_count: u32,
    rss_encode_upshift_count: u32,
    minimum_active_encode_workers: u32,
}

struct ChromeProcessTreeSampler {
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<ChromeProcessTreeSample>>,
}

#[derive(Clone)]
struct ChromeAdaptiveRss {
    high_water_bytes: u64,
    capture_workers: Arc<AtomicU32>,
    encode_workers: Arc<AtomicU32>,
}

impl ChromeProcessTreeSampler {
    fn start(
        limit_bytes: Option<u64>,
        cancel: Option<PathBuf>,
        adaptive: Option<ChromeAdaptiveRss>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let Ok(root) = sysinfo::get_current_pid() else {
            return Self { stop, worker: None };
        };
        let thread_stop = Arc::clone(&stop);
        let worker = std::thread::Builder::new()
            .name("renderweave-rss-sampler".to_owned())
            .spawn(move || {
                let mut result = ChromeProcessTreeSample::default();
                let planned_capture_workers = adaptive.as_ref().map_or(1, |adaptive| {
                    adaptive.capture_workers.load(Ordering::Acquire)
                });
                let planned_encode_workers = adaptive.as_ref().map_or(1, |adaptive| {
                    adaptive.encode_workers.load(Ordering::Acquire)
                });
                result.minimum_active_capture_workers = planned_capture_workers;
                result.minimum_active_encode_workers = planned_encode_workers;
                let Ok(mut system) = sysinfo::System::new() else {
                    return result;
                };
                loop {
                    let (rss_bytes, process_count) = sample_process_tree_rss(&mut system, root);
                    result.samples = result.samples.saturating_add(1);
                    if let Some(limit_bytes) = limit_bytes
                        && rss_bytes > limit_bytes
                    {
                        result.limit_exceeded_bytes = result.limit_exceeded_bytes.max(rss_bytes);
                        if let Some(cancel) = &cancel {
                            let _ = OpenOptions::new()
                                .write(true)
                                .create(true)
                                .truncate(true)
                                .open(cancel)
                                .and_then(|mut file| {
                                    file.write_all(b"process-tree RSS limit exceeded\n")
                                });
                        }
                    }
                    if let Some(adaptive) = &adaptive {
                        let (downshifted, upshifted) = update_adaptive_worker_allowance(
                            rss_bytes,
                            adaptive.high_water_bytes,
                            planned_capture_workers,
                            &adaptive.capture_workers,
                        );
                        if downshifted {
                            result.minimum_active_capture_workers = 1;
                            result.rss_downshift_count =
                                result.rss_downshift_count.saturating_add(1);
                        }
                        if upshifted {
                            result.rss_upshift_count = result.rss_upshift_count.saturating_add(1);
                        }
                        let (encode_downshifted, encode_upshifted) =
                            update_adaptive_worker_allowance(
                                rss_bytes,
                                adaptive.high_water_bytes,
                                planned_encode_workers,
                                &adaptive.encode_workers,
                            );
                        if encode_downshifted {
                            result.minimum_active_encode_workers = 1;
                            result.rss_encode_downshift_count =
                                result.rss_encode_downshift_count.saturating_add(1);
                        }
                        if encode_upshifted {
                            result.rss_encode_upshift_count =
                                result.rss_encode_upshift_count.saturating_add(1);
                        }
                    }
                    if rss_bytes > result.peak_rss_bytes {
                        result.peak_rss_bytes = rss_bytes;
                        result.peak_process_count = process_count;
                    } else if rss_bytes == result.peak_rss_bytes {
                        result.peak_process_count = result.peak_process_count.max(process_count);
                    }
                    if thread_stop.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(RSS_SAMPLE_INTERVAL);
                }
                result
            })
            .ok();
        Self { stop, worker }
    }

    fn is_active(&self) -> bool {
        self.worker.is_some()
    }

    fn finish(self) -> Option<ChromeProcessTreeSample> {
        self.stop.store(true, Ordering::Release);
        self.worker
            .and_then(|worker| worker.join().ok())
            .filter(|sample| sample.samples > 0)
    }
}

fn update_adaptive_worker_allowance(
    rss_bytes: u64,
    high_water_bytes: u64,
    planned_workers: u32,
    workers: &AtomicU32,
) -> (bool, bool) {
    let active = workers.load(Ordering::Acquire).max(1);
    if rss_bytes > high_water_bytes && active > 1 {
        workers.store(1, Ordering::Release);
        (true, false)
    } else if rss_bytes < high_water_bytes.saturating_mul(4) / 5 && active < planned_workers {
        workers.store(planned_workers, Ordering::Release);
        (false, true)
    } else {
        (false, false)
    }
}

fn sample_process_tree_rss(system: &mut sysinfo::System, root: sysinfo::Pid) -> (u64, u32) {
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing()
            .with_memory()
            .without_tasks(),
    );
    let processes = system.processes();
    let mut tree = vec![root];
    loop {
        let before = tree.len();
        for (pid, process) in processes {
            if !tree.contains(pid)
                && process
                    .parent()
                    .is_some_and(|parent| tree.contains(&parent))
            {
                tree.push(*pid);
            }
        }
        if tree.len() == before {
            break;
        }
    }
    let rss_bytes = tree.iter().fold(0_u64, |total, pid| {
        total.saturating_add(processes.get(pid).map_or(0, sysinfo::Process::memory))
    });
    let process_count = u32::try_from(tree.len()).unwrap_or(u32::MAX);
    (rss_bytes, process_count)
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
    encode_chrome_video_with_memory_limit(request, destination, encode_options, None)
}

/// Runs the Chrome video pipeline with an optional cooperative process-tree RSS ceiling.
///
/// Exceeding `max_rss_bytes` writes the render's cancellation marker, stops capture or encoding
/// at the next cooperative check, removes any published output and returns
/// [`ChromeError::MemoryLimitExceeded`]. This is a sampled guard, not an OS-enforced reservation.
pub fn encode_chrome_video_with_memory_limit(
    request: ChromeVideoRequest<'_>,
    destination: &Path,
    encode_options: &EncodeOptions,
    max_rss_bytes: Option<u64>,
) -> Result<ChromeVideoReport, ChromeError> {
    encode_chrome_video_with_resource_policy(
        request,
        destination,
        encode_options,
        max_rss_bytes,
        None,
    )
}

/// Runs the Chrome video pipeline with optional RSS guard and capture-concurrency feedback.
///
/// When `rss_high_water_bytes` is exceeded, adaptive capture reduces its active worker allowance
/// to one. It restores the requested concurrency after RSS falls below 80% of that high water
/// mark. `max_rss_bytes` remains an independent cooperative stop ceiling.
#[allow(clippy::too_many_lines)]
pub fn encode_chrome_video_with_resource_policy(
    request: ChromeVideoRequest<'_>,
    destination: &Path,
    encode_options: &EncodeOptions,
    max_rss_bytes: Option<u64>,
    rss_high_water_bytes: Option<u64>,
) -> Result<ChromeVideoReport, ChromeError> {
    validate_chrome_request(&request, destination)?;
    if max_rss_bytes == Some(0) {
        return Err(ChromeError::InvalidRequest(
            "max-rss-bytes must be positive".to_owned(),
        ));
    }
    if rss_high_water_bytes == Some(0) {
        return Err(ChromeError::InvalidRequest(
            "rss-high-water-bytes must be positive".to_owned(),
        ));
    }
    if request.frames == 0 {
        return Err(EncodeError::InvalidFrameCount.into());
    }
    if request.fps == 0 {
        return Err(EncodeError::FrameSource(
            "frame rate numerator and denominator must be positive".to_owned(),
        )
        .into());
    }
    if request.workers == 0 {
        return Err(ChromeError::InvalidRequest(
            "workers must be at least one".to_owned(),
        ));
    }
    let internal_cancel = (max_rss_bytes.is_some() && request.cancel_file.is_none())
        .then(TempSpool::create)
        .transpose()?;
    let internal_cancel_path = internal_cancel
        .as_ref()
        .map(|spool| spool.path.join("rss-limit.marker"));
    let cancel_file = request.cancel_file.or(internal_cancel_path.as_deref());
    let monitored_request = ChromeVideoRequest {
        cancel_file,
        ..request
    };
    let started = Instant::now();
    let key_started = Instant::now();
    let checkpoint_key = chrome_checkpoint_key(&monitored_request, destination)?;
    let checkpoint_key_ms = elapsed_ms(key_started);
    let mut control = ChromeRunControl::new(monitored_request, checkpoint_key, started);
    control.begin()?;
    let active_capture_workers =
        rss_high_water_bytes.map(|_| Arc::new(AtomicU32::new(monitored_request.workers)));
    let active_encode_workers =
        rss_high_water_bytes.map(|_| Arc::new(AtomicU32::new(monitored_request.encode_workers)));
    let adaptive = rss_high_water_bytes.and_then(|high_water_bytes| {
        Some(ChromeAdaptiveRss {
            high_water_bytes,
            capture_workers: active_capture_workers.clone()?,
            encode_workers: active_encode_workers.clone()?,
        })
    });
    let sampler =
        ChromeProcessTreeSampler::start(max_rss_bytes, cancel_file.map(Path::to_owned), adaptive);
    let mut result =
        if (max_rss_bytes.is_some() || rss_high_water_bytes.is_some()) && !sampler.is_active() {
            Err(ChromeError::Startup(
                "cannot start RSS sampler for the requested resource policy".to_owned(),
            ))
        } else {
            encode_chrome_video_run(
                monitored_request,
                destination,
                encode_options,
                &mut control,
                started,
                checkpoint_key_ms,
                active_capture_workers.as_deref(),
                active_encode_workers.as_deref(),
            )
        };
    let memory = sampler.finish();
    if let Some(sample) = memory
        && sample.limit_exceeded_bytes > 0
    {
        let _ = fs::remove_file(destination);
        result = Err(ChromeError::MemoryLimitExceeded {
            limit_bytes: max_rss_bytes.unwrap_or_default(),
            observed_bytes: sample.limit_exceeded_bytes,
        });
    } else if let Ok(report) = &mut result {
        report.peak_process_tree_rss_bytes = memory.map(|sample| sample.peak_rss_bytes);
        report.peak_process_tree_process_count = memory.map(|sample| sample.peak_process_count);
        report.memory_samples = memory.map_or(0, |sample| sample.samples);
        report.rss_high_water_bytes = rss_high_water_bytes;
        report.rss_downshift_count = memory.map_or(0, |sample| sample.rss_downshift_count);
        report.rss_upshift_count = memory.map_or(0, |sample| sample.rss_upshift_count);
        report.minimum_active_capture_workers = rss_high_water_bytes
            .and_then(|_| memory.map(|sample| sample.minimum_active_capture_workers));
        report.rss_encode_downshift_count =
            memory.map_or(0, |sample| sample.rss_encode_downshift_count);
        report.rss_encode_upshift_count =
            memory.map_or(0, |sample| sample.rss_encode_upshift_count);
        report.minimum_active_encode_workers = rss_high_water_bytes
            .and_then(|_| memory.map(|sample| sample.minimum_active_encode_workers));
    }
    match &result {
        Ok(report) => control.complete(report),
        Err(error) => control.fail(error),
    }
    result
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn encode_chrome_video_run(
    request: ChromeVideoRequest<'_>,
    destination: &Path,
    encode_options: &EncodeOptions,
    control: &mut ChromeRunControl<'_>,
    started: Instant,
    checkpoint_key_ms: u64,
    active_capture_workers: Option<&AtomicU32>,
    active_encode_workers: Option<&AtomicU32>,
) -> Result<ChromeVideoReport, ChromeError> {
    control.check_cancel()?;
    control.set_phase("checking_checkpoints");
    let mut chrome_options = request.options.clone();
    chrome_options.begin_frame_interval_ms = 1000.0 / f64::from(request.fps);
    let capture_started = Instant::now();
    let spool = TempSpool::create()?;
    let checkpoint_key = control.checkpoint_key.clone();
    let checkpoint_lease = request
        .cache_dir
        .map(|root| ChromeCheckpointLease::acquire(root, &checkpoint_key, control))
        .transpose()?;
    let checkpoints = request
        .cache_dir
        .map(|root| {
            ChromeCheckpointStore::new(
                root,
                &control.checkpoint_key,
                request.width,
                request.height,
                request.fps,
            )
        })
        .transpose()?;
    let frame_capacity = usize::try_from(request.frames)
        .map_err(|_| ChromeError::InvalidRequest("frame count exceeds this platform".to_owned()))?;
    let mut paths = vec![None; frame_capacity];
    let mut missing = Vec::new();
    let mut worker_startups_ms = Vec::new();
    let mut capture_ms = 0_u64;
    let mut first_frame_capture_ms = 0_u64;
    let mut spooled_bytes = 0_u64;
    for index in 0..request.frames {
        control.check_cancel()?;
        if let Some(store) = &checkpoints {
            let (cached, repaired) = store.load(index, request.width, request.height)?;
            if repaired {
                control.repairs = control.repairs.saturating_add(1);
            }
            if let Some(frame) = cached {
                paths[index as usize] = Some(store.frame_path(index));
                spooled_bytes =
                    spooled_bytes.saturating_add(u64::try_from(frame.len()).unwrap_or(u64::MAX));
                control.advance(true, "checking_checkpoints");
                continue;
            }
        }
        missing.push(index);
    }
    let mut timings = ChromeCaptureTimings::default();
    let mut diagnostics = Vec::new();
    let mut capture_mode = resolved_capture_mode(request.options);
    let mut browser_processes_launched = 0_u32;
    let mut shared_browser_pool = false;
    let mut static_frames_reused = 0_u32;
    let static_decision = resolve_static_frame_mode(request.static_frame_mode, request.input);
    let overlap_active = request.overlap_encode && !missing.is_empty();
    let mut overlap_result = None;
    let mut capture_completed_at = None;
    let mut capture_wall_override = None;
    let workers_launched = if missing.is_empty() {
        0
    } else if overlap_active {
        control.set_phase("capturing_and_encoding");
        let pipeline = OverlapPipeline::new(&paths);
        let cache_dir = request
            .cache_dir
            .expect("validated overlap encode requires cache directory");
        let store = ChromeSegmentStore::new(cache_dir)?;
        let segment_options = EncodeOptions {
            audio: None,
            ..encode_options.clone()
        };
        let chunk_frames = request
            .chunk_frames
            .expect("validated overlap encode requires chunk size");
        let segments = (0..request.frames)
            .step_by(chunk_frames as usize)
            .map(|start| (start, chunk_frames.min(request.frames - start)))
            .collect::<Vec<_>>();
        let next = AtomicUsize::new(0);
        let encode_exhausted = AtomicBool::new(false);
        let plans = std::sync::Mutex::new(vec![None; segments.len()]);
        let key_locks = std::sync::Mutex::new(HashMap::<String, Arc<Mutex<()>>>::new());
        let threads = usize::try_from(request.encode_workers)
            .unwrap_or(usize::MAX)
            .min(segments.len().max(1));
        let (pool, overlapped, completed_at, capture_wall) = std::thread::scope(
            |scope| -> Result<(WorkerPoolReport, OverlappedSegments, Instant, u64), ChromeError> {
                let mut handles = Vec::with_capacity(threads);
                let encode_exhausted_ref = &encode_exhausted;
                for worker in 0..threads {
                    let pipeline = &pipeline;
                    let store = &store;
                    let next = &next;
                    let plans = &plans;
                    let key_locks = &key_locks;
                    let segments = &segments;
                    let segment_options = &segment_options;
                    handles.push(scope.spawn(move || {
                        overlapped_encode_worker(
                            worker,
                            &request,
                            pipeline,
                            store,
                            segment_options,
                            next,
                            plans,
                            key_locks,
                            segments,
                            active_encode_workers,
                            encode_exhausted_ref,
                        )
                    }));
                }
                let capture = capture_png_workers(
                    &request,
                    &chrome_options,
                    &missing,
                    &spool,
                    checkpoints.as_ref(),
                    &mut paths,
                    Some(&pipeline),
                    active_capture_workers,
                    control,
                    &mut capture_ms,
                    &mut first_frame_capture_ms,
                    &mut spooled_bytes,
                    static_decision.eligible,
                );
                let completed_at = Instant::now();
                let capture_wall = elapsed_ms(capture_started);
                if capture.is_err() {
                    pipeline.stop.store(true, Ordering::Release);
                    for handle in handles {
                        let _ = handle.join();
                    }
                    return match capture {
                        Err(error) => Err(error),
                        Ok(_) => unreachable!("capture error was checked above"),
                    };
                }
                let mut reused = 0_u32;
                let mut created = 0_u32;
                let mut work_ms = 0_u64;
                let mut first_error = None;
                for handle in handles {
                    match handle.join() {
                        Ok(Ok((worker_reused, worker_created, worker_ms))) => {
                            reused = reused.saturating_add(worker_reused);
                            created = created.saturating_add(worker_created);
                            work_ms = work_ms.max(worker_ms);
                        }
                        Ok(Err(error)) => {
                            pipeline.stop.store(true, Ordering::Release);
                            if first_error.is_none() {
                                first_error = Some(error);
                            }
                        }
                        Err(_) if first_error.is_none() => {
                            pipeline.stop.store(true, Ordering::Release);
                            first_error = Some(ChromeError::Startup(
                                "overlapped segment encoder thread panicked".to_owned(),
                            ));
                        }
                        Err(_) => {}
                    }
                }
                if let Some(error) = first_error {
                    return Err(error);
                }
                let mut planned = plans.lock().map_err(|_| {
                    ChromeError::Startup("segment plan lock was poisoned".to_owned())
                })?;
                let mut keys = Vec::with_capacity(planned.len());
                let mut paths = Vec::with_capacity(planned.len());
                for (index, plan) in planned.iter_mut().enumerate() {
                    let Some((key, path, _, _)) = plan.take() else {
                        return Err(ChromeError::Startup(format!(
                            "overlapped encoder pool completed without segment {index}"
                        )));
                    };
                    keys.push(key);
                    paths.push(path);
                }
                Ok((
                    capture?,
                    OverlappedSegments {
                        keys,
                        paths,
                        reused,
                        created,
                        work_ms,
                    },
                    completed_at,
                    capture_wall,
                ))
            },
        )?;
        capture_completed_at = Some(completed_at);
        capture_wall_override = Some(capture_wall);
        overlap_result = Some(overlapped);
        worker_startups_ms = pool.worker_startups_ms;
        timings = pool.timings;
        diagnostics = pool.diagnostics;
        capture_mode = pool.capture_mode;
        browser_processes_launched = pool.browser_processes_launched;
        shared_browser_pool = pool.shared_browser_pool;
        static_frames_reused = pool.static_frames_reused;
        pool.workers_launched
    } else {
        control.set_phase("capturing");
        let pool = capture_png_workers(
            &request,
            &chrome_options,
            &missing,
            &spool,
            checkpoints.as_ref(),
            &mut paths,
            None,
            active_capture_workers,
            control,
            &mut capture_ms,
            &mut first_frame_capture_ms,
            &mut spooled_bytes,
            static_decision.eligible,
        )?;
        worker_startups_ms = pool.worker_startups_ms;
        timings = pool.timings;
        diagnostics = pool.diagnostics;
        capture_mode = pool.capture_mode;
        browser_processes_launched = pool.browser_processes_launched;
        shared_browser_pool = pool.shared_browser_pool;
        static_frames_reused = pool.static_frames_reused;
        pool.workers_launched
    };
    let startup_ms = worker_startups_ms.iter().copied().max().unwrap_or(0);
    let capture_wall_ms = capture_wall_override.unwrap_or_else(|| elapsed_ms(capture_started));
    control.check_cancel()?;
    let paths = paths
        .into_iter()
        .enumerate()
        .map(|(index, path)| {
            path.ok_or_else(|| {
                ChromeError::InvalidRequest(format!(
                    "worker pool completed without a path for frame {index}"
                ))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut cache_evicted_keys = 0_u32;
    let mut cache_evicted_bytes = 0_u64;
    let mut cache_remaining_bytes = 0_u64;
    if let Some(store) = &checkpoints
        && request.cache_max_bytes > 0
    {
        let pruned = store.prune(request.cache_max_bytes);
        cache_evicted_keys = pruned.keys;
        cache_evicted_bytes = pruned.bytes;
        cache_remaining_bytes = pruned.remaining_bytes;
        control.record_eviction(pruned.keys, pruned.bytes, pruned.remaining_bytes);
    }
    drop(checkpoint_lease);

    let mut segments_reused = 0_u32;
    let mut segments_created = 0_u32;
    control.set_phase(if request.chunk_frames.is_some() {
        "encoding_segments"
    } else {
        "encoding"
    });
    let encode_started = capture_completed_at.unwrap_or_else(Instant::now);
    let mut overlap_encode_performed = false;
    let mut encode_work_ms = 0_u64;
    let mut encode = if let Some(overlapped) = overlap_result {
        let mut report = concat_mp4_segments(
            &overlapped.paths,
            request.frames,
            destination,
            encode_options,
        )
        .map_err(map_encode_error)?;
        report.frames = request.frames;
        let pruned = ChromeSegmentStore::new(
            request
                .cache_dir
                .expect("validated overlap encode requires cache directory"),
        )?
        .prune(
            request
                .cache_max_bytes
                .saturating_sub(cache_remaining_bytes),
            &overlapped.keys,
        );
        segments_reused = overlapped.reused;
        segments_created = overlapped.created;
        cache_evicted_keys = cache_evicted_keys.saturating_add(pruned.keys);
        cache_evicted_bytes = cache_evicted_bytes.saturating_add(pruned.bytes);
        cache_remaining_bytes = cache_remaining_bytes.saturating_add(pruned.remaining_bytes);
        overlap_encode_performed = true;
        encode_work_ms = overlapped.work_ms;
        report
    } else if request.chunk_frames.is_some() {
        let segmented = encode_chunked_chrome_frames(
            &request,
            &paths,
            destination,
            encode_options,
            control,
            active_encode_workers,
            request
                .cache_max_bytes
                .saturating_sub(cache_remaining_bytes),
        )?;
        segments_reused = segmented.reused;
        segments_created = segmented.created;
        cache_evicted_keys = cache_evicted_keys.saturating_add(segmented.pruned.keys);
        cache_evicted_bytes = cache_evicted_bytes.saturating_add(segmented.pruned.bytes);
        cache_remaining_bytes =
            cache_remaining_bytes.saturating_add(segmented.pruned.remaining_bytes);
        segmented.report
    } else {
        encode_png_frames(
            request.width,
            request.height,
            request.fps,
            1,
            request.frames,
            destination,
            encode_options,
            |index| read_frame_for_encode(&paths, control, index),
        )
        .map_err(map_encode_error)?
    };
    if request.chunk_frames.is_none()
        && let Some(cache_dir) = request.cache_dir
        && request.cache_max_bytes > 0
    {
        let available = request
            .cache_max_bytes
            .saturating_sub(cache_remaining_bytes);
        let pruned = ChromeSegmentStore::new(cache_dir)?.prune(available, &[]);
        cache_evicted_keys = cache_evicted_keys.saturating_add(pruned.keys);
        cache_evicted_bytes = cache_evicted_bytes.saturating_add(pruned.bytes);
        cache_remaining_bytes = cache_remaining_bytes.saturating_add(pruned.remaining_bytes);
    }
    encode.elapsed_ms = elapsed_ms(encode_started);
    let encode_phase_ms = elapsed_ms(encode_started);
    Ok(ChromeVideoReport {
        encode,
        capture_mode,
        workers: request.workers,
        static_frame_mode: request.static_frame_mode,
        static_frames_eligible: static_decision.eligible,
        static_frame_reason: static_decision.reason,
        static_frames_reused,
        workers_launched,
        browser_processes_launched,
        shared_browser_pool,
        worker_startups_ms,
        startup_ms,
        total_ms: elapsed_ms(started),
        capture_wall_ms,
        encode_phase_ms,
        overlap_encode: overlap_encode_performed,
        encode_work_ms,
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
        cache_hits: control.cache_hits,
        cache_misses: control.cache_misses,
        checkpoint_repairs: control.repairs,
        checkpoint_key: control.checkpoint_key.clone(),
        checkpoint_key_ms,
        peak_process_tree_rss_bytes: None,
        peak_process_tree_process_count: None,
        memory_samples: 0,
        rss_high_water_bytes: None,
        rss_downshift_count: 0,
        rss_upshift_count: 0,
        minimum_active_capture_workers: None,
        rss_encode_downshift_count: 0,
        rss_encode_upshift_count: 0,
        minimum_active_encode_workers: None,
        cache_evicted_keys,
        cache_evicted_bytes,
        cache_remaining_bytes,
        segments_reused,
        segments_created,
        encode_workers: request.encode_workers,
    })
}

struct SegmentedEncodeResult {
    report: EncodeReport,
    reused: u32,
    created: u32,
    pruned: SegmentPrune,
}

#[allow(clippy::too_many_lines)]
fn encode_chunked_chrome_frames(
    request: &ChromeVideoRequest<'_>,
    paths: &[PathBuf],
    destination: &Path,
    encode_options: &EncodeOptions,
    control: &mut ChromeRunControl<'_>,
    active_encode_workers: Option<&AtomicU32>,
    segment_budget: u64,
) -> Result<SegmentedEncodeResult, ChromeError> {
    let chunk_frames = request
        .chunk_frames
        .expect("chunked encode requires chunk size");
    let cache_dir = request
        .cache_dir
        .expect("chunked encode requires cache directory");
    let store = ChromeSegmentStore::new(cache_dir)?;
    let segment_options = EncodeOptions {
        audio: None,
        ..encode_options.clone()
    };
    let mut plans = Vec::<(String, PathBuf, u32, u32)>::new();
    let mut missing = Vec::<usize>::new();
    let mut pending_keys = HashSet::<String>::new();
    let mut reused = 0_u32;
    let mut start = 0_u32;
    while start < request.frames {
        control.check_cancel()?;
        let count = chunk_frames.min(request.frames - start);
        let end = start + count;
        let key = chrome_segment_key(
            request.width,
            request.height,
            request.fps,
            &paths[start as usize..end as usize],
            &segment_options,
        )?;
        let path = store.segment_path(&key);
        if store.load_verified(&key, &path) {
            reused = reused.saturating_add(1);
        } else if pending_keys.insert(key.clone()) {
            missing.push(plans.len());
        }
        plans.push((key, path, start, count));
        start = end;
    }
    let mut created = 0_u32;
    if !missing.is_empty() {
        let stop = AtomicBool::new(false);
        let exhausted = AtomicBool::new(false);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let control_ref: &ChromeRunControl<'_> = control;
        let options_ref = &segment_options;
        let store_ref = &store;
        let threads = usize::try_from(request.encode_workers)
            .unwrap_or(usize::MAX)
            .min(missing.len());
        let (created_count, first_error) = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(threads);
            let exhausted_ref = &exhausted;
            for worker in 0..threads {
                let stop = &stop;
                let next = &next;
                let missing = &missing;
                let plans = &plans;
                handles.push(scope.spawn(move || {
                    let mut count = 0_u32;
                    'encode: loop {
                        if let Some(active_encode_workers) = active_encode_workers {
                            while worker
                                >= usize::try_from(
                                    active_encode_workers.load(Ordering::Acquire).max(1),
                                )
                                .unwrap_or(usize::MAX)
                            {
                                if stop.load(Ordering::Acquire)
                                    || cancel_marker_present(request.cancel_file)
                                {
                                    break 'encode;
                                }
                                if exhausted_ref.load(Ordering::Acquire) {
                                    break 'encode;
                                }
                                std::thread::sleep(Duration::from_millis(5));
                            }
                        }
                        if stop.load(Ordering::Acquire)
                            || cancel_marker_present(request.cancel_file)
                        {
                            break;
                        }
                        let queue = next.fetch_add(1, Ordering::Relaxed);
                        let Some(index) = missing.get(queue).copied() else {
                            exhausted_ref.store(true, Ordering::Release);
                            break 'encode;
                        };
                        let (key, path, start, frames) = &plans[index];
                        let encoded = encode_png_frames(
                            request.width,
                            request.height,
                            request.fps,
                            1,
                            *frames,
                            path,
                            options_ref,
                            |local_index| {
                                if cancel_marker_present(request.cancel_file) {
                                    return Err(EncodeError::Cancelled);
                                }
                                read_frame_for_encode(paths, control_ref, start + local_index)
                            },
                        )
                        .map_err(map_encode_error)
                        .and_then(|_| store_ref.record(key, path));
                        match encoded {
                            Ok(()) => count = count.saturating_add(1),
                            Err(error) => {
                                stop.store(true, Ordering::Release);
                                return (count, Some(error));
                            }
                        }
                    }
                    (count, None)
                }));
            }
            let mut created = 0_u32;
            let mut first_error = None;
            for handle in handles {
                match handle.join() {
                    Ok((count, Some(error))) => {
                        created = created.saturating_add(count);
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                    Ok((count, None)) => created = created.saturating_add(count),
                    Err(_) if first_error.is_none() => {
                        first_error = Some(ChromeError::Startup(
                            "segment encoder thread panicked".to_owned(),
                        ));
                    }
                    Err(_) => {}
                }
            }
            (created, first_error)
        });
        created = created_count;
        if let Some(error) = first_error {
            return Err(error);
        }
        if cancel_marker_present(request.cancel_file) {
            return Err(ChromeError::Cancelled);
        }
    }
    let segment_paths = plans
        .iter()
        .map(|(_, path, _, _)| path.clone())
        .collect::<Vec<_>>();
    let current_keys = plans
        .iter()
        .map(|(key, _, _, _)| key.clone())
        .collect::<Vec<_>>();
    let mut report =
        concat_mp4_segments(&segment_paths, request.frames, destination, encode_options)
            .map_err(map_encode_error)?;
    report.frames = request.frames;
    let pruned = store.prune(segment_budget, &current_keys);
    Ok(SegmentedEncodeResult {
        report,
        reused,
        created,
        pruned,
    })
}

fn read_frame_for_encode(
    paths: &[PathBuf],
    control: &ChromeRunControl<'_>,
    index: u32,
) -> Result<Vec<u8>, EncodeError> {
    if control.cancel_requested() {
        return Err(EncodeError::Cancelled);
    }
    let path = &paths[usize::try_from(index).map_err(|_| {
        EncodeError::FrameSource("frame index does not fit this platform".to_owned())
    })?];
    fs::read(path).map_err(|error| {
        EncodeError::FrameSource(format!(
            "cannot read Chrome capture spool {}: {error}",
            path.display()
        ))
    })
}

fn map_encode_error(error: EncodeError) -> ChromeError {
    match error {
        EncodeError::Cancelled => ChromeError::Cancelled,
        error => ChromeError::Encode(error),
    }
}

struct WorkerPoolReport {
    workers_launched: u32,
    browser_processes_launched: u32,
    shared_browser_pool: bool,
    worker_startups_ms: Vec<u64>,
    timings: ChromeCaptureTimings,
    diagnostics: Vec<String>,
    capture_mode: ChromeCaptureMode,
    static_frames_reused: u32,
}

struct WorkerSummary {
    startup_ms: u64,
    timings: ChromeCaptureTimings,
    diagnostics: Vec<String>,
    capture_mode: ChromeCaptureMode,
}

enum CaptureEvent {
    Frame {
        index: u32,
        elapsed_ms: u64,
        png_bytes: u64,
        static_reuse: bool,
    },
    Finished {
        worker: usize,
        summary: Option<WorkerSummary>,
    },
    Failed(ChromeError),
}

struct OverlapPipeline {
    stop: Arc<AtomicBool>,
    paths: std::sync::Mutex<Vec<Option<PathBuf>>>,
}

impl OverlapPipeline {
    fn new(paths: &[Option<PathBuf>]) -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            paths: std::sync::Mutex::new(paths.to_vec()),
        }
    }

    fn publish(&self, index: u32, path: PathBuf) {
        if let Ok(mut paths) = self.paths.lock()
            && let Some(slot) = paths.get_mut(index as usize)
        {
            *slot = Some(path);
        }
    }

    fn segment_paths(&self, start: u32, count: u32) -> Option<Vec<PathBuf>> {
        let paths = self.paths.lock().ok()?;
        paths
            .get(start as usize..(start + count) as usize)?
            .iter()
            .cloned()
            .collect()
    }
}

struct OverlappedSegments {
    keys: Vec<String>,
    paths: Vec<PathBuf>,
    reused: u32,
    created: u32,
    work_ms: u64,
}

type OverlappedPlan = (String, PathBuf, u32, u32);

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn overlapped_encode_worker(
    worker: usize,
    request: &ChromeVideoRequest<'_>,
    pipeline: &OverlapPipeline,
    store: &ChromeSegmentStore,
    options: &EncodeOptions,
    next: &AtomicUsize,
    plans: &std::sync::Mutex<Vec<Option<OverlappedPlan>>>,
    key_locks: &std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>,
    segments: &[(u32, u32)],
    active_encode_workers: Option<&AtomicU32>,
    encode_exhausted: &AtomicBool,
) -> Result<(u32, u32, u64), ChromeError> {
    let mut reused = 0_u32;
    let mut created = 0_u32;
    let mut busy_ms = 0_u64;
    loop {
        if encode_exhausted.load(Ordering::Acquire) {
            break;
        }
        if pipeline.stop.load(Ordering::Acquire) {
            break;
        }
        if cancel_marker_present(request.cancel_file) {
            pipeline.stop.store(true, Ordering::Release);
            return Err(ChromeError::Cancelled);
        }
        if let Some(active_encode_workers) = active_encode_workers {
            while worker
                >= usize::try_from(active_encode_workers.load(Ordering::Acquire).max(1))
                    .unwrap_or(usize::MAX)
            {
                if encode_exhausted.load(Ordering::Acquire) {
                    return Ok((reused, created, busy_ms));
                }
                if pipeline.stop.load(Ordering::Acquire) {
                    return Ok((reused, created, busy_ms));
                }
                if cancel_marker_present(request.cancel_file) {
                    pipeline.stop.store(true, Ordering::Release);
                    return Err(ChromeError::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let queue = next.fetch_add(1, Ordering::Relaxed);
        let Some(&(start, count)) = segments.get(queue) else {
            encode_exhausted.store(true, Ordering::Release);
            break;
        };
        let frame_paths = loop {
            if pipeline.stop.load(Ordering::Acquire) {
                return Ok((reused, created, busy_ms));
            }
            if cancel_marker_present(request.cancel_file) {
                pipeline.stop.store(true, Ordering::Release);
                return Err(ChromeError::Cancelled);
            }
            if let Some(paths) = pipeline.segment_paths(start, count) {
                break paths;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        let segment_started = Instant::now();
        let encoded = (|| {
            let key = chrome_segment_key(
                request.width,
                request.height,
                request.fps,
                &frame_paths,
                options,
            )?;
            let key_lock = {
                let mut locks = key_locks.lock().map_err(|_| {
                    ChromeError::Startup("segment key lock map was poisoned".to_owned())
                })?;
                Arc::clone(
                    locks
                        .entry(key.clone())
                        .or_insert_with(|| Arc::new(Mutex::new(()))),
                )
            };
            let _key_guard = key_lock
                .lock()
                .map_err(|_| ChromeError::Startup("segment key lock was poisoned".to_owned()))?;
            let path = store.segment_path(&key);
            if store.load_verified(&key, &path) {
                reused = reused.saturating_add(1);
            } else {
                encode_png_frames(
                    request.width,
                    request.height,
                    request.fps,
                    1,
                    count,
                    &path,
                    options,
                    |local_index| {
                        if cancel_marker_present(request.cancel_file) {
                            return Err(EncodeError::Cancelled);
                        }
                        let frame_path = &frame_paths[local_index as usize];
                        fs::read(frame_path).map_err(|error| {
                            EncodeError::FrameSource(format!(
                                "cannot read Chrome capture spool {}: {error}",
                                frame_path.display()
                            ))
                        })
                    },
                )
                .map_err(map_encode_error)?;
                store.record(&key, &path)?;
                created = created.saturating_add(1);
            }
            let mut planned = plans
                .lock()
                .map_err(|_| ChromeError::Startup("segment plan lock was poisoned".to_owned()))?;
            let Some(slot) = planned.get_mut(queue) else {
                return Err(ChromeError::Startup(
                    "segment plan index is out of range".to_owned(),
                ));
            };
            *slot = Some((key, path, start, count));
            Ok::<(), ChromeError>(())
        })();
        busy_ms = busy_ms.saturating_add(elapsed_ms(segment_started));
        if let Err(error) = encoded {
            pipeline.stop.store(true, Ordering::Release);
            return Err(error);
        }
    }
    Ok((reused, created, busy_ms))
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn capture_png_workers(
    request: &ChromeVideoRequest<'_>,
    options: &ChromeOptions,
    missing: &[u32],
    spool: &TempSpool,
    checkpoints: Option<&ChromeCheckpointStore>,
    paths: &mut [Option<PathBuf>],
    pipeline: Option<&OverlapPipeline>,
    active_capture_workers: Option<&AtomicU32>,
    control: &mut ChromeRunControl<'_>,
    capture_ms: &mut u64,
    first_frame_capture_ms: &mut u64,
    spooled_bytes: &mut u64,
    static_frames: bool,
) -> Result<WorkerPoolReport, ChromeError> {
    let requested = usize::try_from(request.workers).unwrap_or(usize::MAX);
    let worker_count = if static_frames {
        1
    } else {
        requested.min(missing.len()).max(1)
    };
    let shared_browser_pool = options.shared_worker_browser
        && worker_count > 1
        && resolved_capture_mode(options) != ChromeCaptureMode::BeginFrame;
    let stop = pipeline.map_or_else(
        || Arc::new(AtomicBool::new(false)),
        |pipeline| Arc::clone(&pipeline.stop),
    );
    let (sender, receiver) = mpsc::channel::<CaptureEvent>();
    let next_frame = AtomicUsize::new(0);
    let capture_exhausted = AtomicBool::new(false);
    let mut report = WorkerPoolReport {
        workers_launched: 0,
        browser_processes_launched: 0,
        shared_browser_pool,
        worker_startups_ms: Vec::with_capacity(worker_count),
        timings: ChromeCaptureTimings::default(),
        diagnostics: Vec::new(),
        capture_mode: resolved_capture_mode(options),
        static_frames_reused: 0,
    };
    let mut shared_browser = shared_browser_pool
        .then(|| SharedChromeBrowser::launch(options))
        .transpose()?;
    let mut preopened = VecDeque::with_capacity(worker_count);
    if let Some(browser) = shared_browser.as_mut() {
        let launch_started = Instant::now();
        for worker in 0..worker_count {
            let page_started = Instant::now();
            let renderer =
                browser.open_page(request.input, request.width, request.height, options)?;
            let startup_ms = if worker == 0 {
                elapsed_ms(launch_started)
            } else {
                elapsed_ms(page_started)
            };
            preopened.push_back(Some((renderer, startup_ms)));
        }
    }
    let mut first_error = None;
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(worker_count);
        let next_frame = active_capture_workers.map(|_| &next_frame);
        let capture_exhausted_ref = &capture_exhausted;
        for worker in 0..worker_count {
            let sender = sender.clone();
            let stop = Arc::clone(&stop);
            let preopened_renderer = preopened.pop_front().flatten();
            handles.push(scope.spawn(move || {
                match capture_worker(
                    worker,
                    worker_count,
                    request,
                    options,
                    missing,
                    spool,
                    checkpoints,
                    next_frame,
                    active_capture_workers,
                    capture_exhausted_ref,
                    &stop,
                    &sender,
                    preopened_renderer,
                    static_frames,
                ) {
                    Ok(summary) => {
                        let _ = sender.send(CaptureEvent::Finished { worker, summary });
                    }
                    Err(error) => {
                        let _ = sender.send(CaptureEvent::Failed(error));
                    }
                }
            }));
        }
        drop(sender);
        for event in receiver {
            match event {
                CaptureEvent::Frame {
                    index,
                    elapsed_ms,
                    png_bytes,
                    static_reuse,
                } => {
                    let path = checkpoints.map_or_else(
                        || spool.path.join(format!("{index:08}.png")),
                        |store| store.frame_path(index),
                    );
                    if let Some(pipeline) = pipeline {
                        pipeline.publish(index, path.clone());
                    }
                    paths[index as usize] = Some(path);
                    *capture_ms = capture_ms.saturating_add(elapsed_ms);
                    if index == 0 {
                        *first_frame_capture_ms = elapsed_ms;
                    }
                    *spooled_bytes = spooled_bytes.saturating_add(png_bytes);
                    if static_reuse {
                        report.static_frames_reused = report.static_frames_reused.saturating_add(1);
                    }
                    control.advance(
                        false,
                        if pipeline.is_some() {
                            "capturing_and_encoding"
                        } else {
                            "capturing"
                        },
                    );
                }
                CaptureEvent::Finished { worker, summary } => {
                    if let Some(summary) = summary {
                        report.workers_launched = report.workers_launched.saturating_add(1);
                        report.worker_startups_ms.push(summary.startup_ms);
                        merge_capture_timings(&mut report.timings, summary.timings);
                        report.capture_mode = summary.capture_mode;
                        report.diagnostics.extend(
                            summary
                                .diagnostics
                                .into_iter()
                                .map(|message| format!("worker {}: {message}", worker + 1)),
                        );
                    }
                }
                CaptureEvent::Failed(error) => {
                    stop.store(true, Ordering::Release);
                    let replace = first_error.is_none()
                        || (matches!(error, ChromeError::Cancelled)
                            && !matches!(first_error, Some(ChromeError::Cancelled)));
                    if replace {
                        first_error = Some(error);
                    }
                }
            }
        }
        for (worker, handle) in handles.into_iter().enumerate() {
            if handle.join().is_err() && first_error.is_none() {
                first_error = Some(ChromeError::Startup(format!(
                    "Chrome capture worker {} panicked",
                    worker + 1
                )));
            }
        }
    });
    if let Some(error) = first_error {
        Err(error)
    } else {
        report.browser_processes_launched = if shared_browser_pool {
            1
        } else {
            report.workers_launched
        };
        Ok(report)
    }
}

#[allow(clippy::too_many_arguments)]
fn capture_worker(
    worker: usize,
    worker_count: usize,
    request: &ChromeVideoRequest<'_>,
    options: &ChromeOptions,
    missing: &[u32],
    spool: &TempSpool,
    checkpoints: Option<&ChromeCheckpointStore>,
    next_frame: Option<&AtomicUsize>,
    active_capture_workers: Option<&AtomicU32>,
    capture_exhausted: &AtomicBool,
    stop: &AtomicBool,
    sender: &mpsc::Sender<CaptureEvent>,
    preopened: Option<(ChromeRenderer, u64)>,
    static_frames: bool,
) -> Result<Option<WorkerSummary>, ChromeError> {
    let (mut renderer, startup_ms) = if let Some(preopened) = preopened {
        preopened
    } else {
        let opened = Instant::now();
        let renderer = ChromeRenderer::open(request.input, request.width, request.height, options)?;
        (renderer, elapsed_ms(opened))
    };
    let mut static_index = worker;
    let mut retained_png: Option<Vec<u8>> = None;
    'frames: loop {
        if cancel_marker_present(request.cancel_file) {
            return Err(ChromeError::Cancelled);
        }
        if stop.load(Ordering::Acquire) {
            return Ok(None);
        }
        let index = if let (Some(next_frame), Some(active_workers)) =
            (next_frame, active_capture_workers)
        {
            while worker.saturating_add(
                usize::try_from(active_workers.load(Ordering::Acquire).max(1))
                    .unwrap_or(usize::MAX),
            ) < worker_count
            {
                if cancel_marker_present(request.cancel_file) {
                    return Err(ChromeError::Cancelled);
                }
                if stop.load(Ordering::Acquire) {
                    return Ok(None);
                }
                if capture_exhausted.load(Ordering::Acquire) {
                    break 'frames;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let queue = next_frame.fetch_add(1, Ordering::Relaxed);
            let Some(index) = missing.get(queue).copied() else {
                capture_exhausted.store(true, Ordering::Release);
                break 'frames;
            };
            index
        } else {
            let Some(index) = missing.get(static_index).copied() else {
                break;
            };
            static_index = static_index.saturating_add(worker_count);
            index
        };
        let frame_started = Instant::now();
        let time = f64::from(index) / f64::from(request.fps);
        let (frame, static_reuse) = if static_frames {
            if let Some(frame) = retained_png.as_ref() {
                (frame.clone(), true)
            } else {
                let frame = renderer.capture_png_at_time(time)?;
                retained_png = Some(frame.clone());
                (frame, false)
            }
        } else {
            (renderer.capture_png_at_time(time)?, false)
        };
        let elapsed_ms = if static_reuse {
            0
        } else {
            elapsed_ms(frame_started)
        };
        if let Some(store) = checkpoints {
            store.store(index, &frame)?;
        } else {
            let path = spool.path.join(format!("{index:08}.png"));
            write_spool_frame(&path, &frame)?;
        }
        if sender
            .send(CaptureEvent::Frame {
                index,
                elapsed_ms,
                png_bytes: u64::try_from(frame.len()).unwrap_or(u64::MAX),
                static_reuse,
            })
            .is_err()
        {
            return Ok(None);
        }
    }
    Ok(Some(WorkerSummary {
        startup_ms,
        timings: renderer.capture_timings(),
        diagnostics: renderer.diagnostics(),
        capture_mode: renderer.capture_mode(),
    }))
}

fn cancel_marker_present(path: Option<&Path>) -> bool {
    path.is_some_and(Path::exists)
}

fn merge_capture_timings(target: &mut ChromeCaptureTimings, source: ChromeCaptureTimings) {
    target.seek_ms = target.seek_ms.saturating_add(source.seek_ms);
    target.screenshot_ms = target.screenshot_ms.saturating_add(source.screenshot_ms);
    target.decode_ms = target.decode_ms.saturating_add(source.decode_ms);
    target.captures = target.captures.saturating_add(source.captures);
    target.max_screenshot_ms = target.max_screenshot_ms.max(source.max_screenshot_ms);
    target.max_seek_ms = target.max_seek_ms.max(source.max_seek_ms);
    target.largest_png_bytes = target.largest_png_bytes.max(source.largest_png_bytes);
    target.total_png_bytes = target
        .total_png_bytes
        .saturating_add(source.total_png_bytes);
}

struct ChromeRunControl<'a> {
    progress_file: Option<&'a Path>,
    cancel_file: Option<&'a Path>,
    cache_dir: Option<&'a Path>,
    checkpoint_key: String,
    checkpoint_key_ms: u64,
    frames_total: u32,
    workers: u32,
    frames_ready: u32,
    cache_hits: u64,
    cache_misses: u64,
    repairs: u64,
    evicted_keys: u32,
    evicted_bytes: u64,
    remaining_bytes: u64,
    started: Instant,
    phase: &'static str,
    last_emit_ms: u64,
}

impl<'a> ChromeRunControl<'a> {
    fn new(request: ChromeVideoRequest<'a>, checkpoint_key: String, started: Instant) -> Self {
        let checkpoint_key_ms = elapsed_ms(started);
        Self {
            progress_file: request.progress_file,
            cancel_file: request.cancel_file,
            cache_dir: request.cache_dir,
            checkpoint_key,
            checkpoint_key_ms,
            frames_total: request.frames,
            workers: request.workers,
            frames_ready: 0,
            cache_hits: 0,
            cache_misses: 0,
            repairs: 0,
            evicted_keys: 0,
            evicted_bytes: 0,
            remaining_bytes: 0,
            started,
            phase: "initializing",
            last_emit_ms: 0,
        }
    }

    fn begin(&mut self) -> Result<(), ChromeError> {
        self.emit("running", true, None)
    }

    fn cancel_requested(&self) -> bool {
        self.cancel_file.is_some_and(Path::exists)
    }

    fn check_cancel(&self) -> Result<(), ChromeError> {
        if self.cancel_requested() {
            Err(ChromeError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn set_phase(&mut self, phase: &'static str) {
        if self.phase != phase {
            self.phase = phase;
            let _ = self.emit("running", true, None);
        }
    }

    fn advance(&mut self, cache_hit: bool, phase: &'static str) {
        self.frames_ready = self.frames_ready.saturating_add(1);
        if cache_hit {
            self.cache_hits = self.cache_hits.saturating_add(1);
        } else {
            self.cache_misses = self.cache_misses.saturating_add(1);
        }
        self.phase = phase;
        let _ = self.emit("running", false, None);
    }

    fn complete(&mut self, report: &ChromeVideoReport) {
        self.frames_ready = self.frames_total;
        self.phase = "completed";
        let _ = self.emit(
            "completed",
            true,
            Some(&json!({
                "bytes": report.encode.bytes,
                "checkpoint_key": report.checkpoint_key,
                "cache_hits": report.cache_hits,
                "cache_misses": report.cache_misses,
                "checkpoint_repairs": self.repairs,
                "cache_evicted_keys": report.cache_evicted_keys,
                "cache_evicted_bytes": report.cache_evicted_bytes,
                "cache_remaining_bytes": report.cache_remaining_bytes,
                "static_frame_mode": static_frame_mode_name(report.static_frame_mode),
                "static_frames_eligible": report.static_frames_eligible,
                "static_frame_reason": report.static_frame_reason,
                "static_frames_reused": report.static_frames_reused,
            })),
        );
    }

    fn fail(&mut self, error: &ChromeError) {
        let (state, phase) = if matches!(error, ChromeError::Cancelled) {
            ("cancelled", "cancelled")
        } else {
            ("failed", "failed")
        };
        self.phase = phase;
        let _ = self.emit(state, true, Some(&json!(error.to_string())));
    }

    fn record_eviction(&mut self, keys: u32, bytes: u64, remaining_bytes: u64) {
        self.evicted_keys = keys;
        self.evicted_bytes = bytes;
        self.remaining_bytes = remaining_bytes;
        let _ = self.emit("running", true, None);
    }

    fn emit(
        &mut self,
        state: &str,
        force: bool,
        detail: Option<&Value>,
    ) -> Result<(), ChromeError> {
        let Some(path) = self.progress_file else {
            return Ok(());
        };
        let elapsed_ms = elapsed_ms(self.started);
        if state == "running" && !force && elapsed_ms.saturating_sub(self.last_emit_ms) < 100 {
            return Ok(());
        }
        self.last_emit_ms = elapsed_ms;
        let snapshot = json!({
            "schema": PROGRESS_SCHEMA,
            "state": state,
            "phase": self.phase,
            "frames_total": self.frames_total,
            "workers": self.workers,
            "frames_ready": self.frames_ready,
            "cache_hits": self.cache_hits,
            "cache_misses": self.cache_misses,
            "checkpoint_repairs": self.repairs,
            "cache_evicted_keys": self.evicted_keys,
            "cache_evicted_bytes": self.evicted_bytes,
            "cache_remaining_bytes": self.remaining_bytes,
            "checkpoint_key": self.checkpoint_key,
            "checkpoint_key_ms": self.checkpoint_key_ms,
            "cache_dir": self.cache_dir.map(|value| value.to_string_lossy().into_owned()),
            "cancel_file": self.cancel_file.map(|value| value.to_string_lossy().into_owned()),
            "elapsed_ms": elapsed_ms,
            "detail": detail.cloned().unwrap_or(Value::Null),
        });
        let mut payload = snapshot.to_string();
        payload.push('\n');
        write_atomic(path, payload.as_bytes()).map_err(|source| ChromeError::Checkpoint {
            action: "write progress",
            path: path.to_owned(),
            source,
        })
    }
}

struct ChromeCheckpointStore {
    root: PathBuf,
    width: u32,
    height: u32,
}

struct ChromeCheckpointLease {
    _file: File,
}

impl ChromeCheckpointLease {
    fn acquire(
        cache_dir: &Path,
        key: &str,
        control: &mut ChromeRunControl<'_>,
    ) -> Result<Self, ChromeError> {
        let key_dir = cache_dir.join("chrome-png-v1").join(key);
        let lock_path = key_dir.join(".lease.lock");
        let evicting_path = key_dir.join(".evicting");
        let mut evicting_since = None;
        let mut file = loop {
            fs::create_dir_all(&key_dir).map_err(|source| ChromeError::Checkpoint {
                action: "create checkpoint directory",
                path: key_dir.clone(),
                source,
            })?;
            let candidate = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&lock_path)
                .map_err(|source| ChromeError::Checkpoint {
                    action: "open checkpoint lease",
                    path: lock_path.clone(),
                    source,
                })?;
            match candidate.try_lock() {
                Ok(()) => {
                    if evicting_path.exists() {
                        drop(candidate);
                        control.set_phase("waiting_for_checkpoint_eviction");
                        control.check_cancel()?;
                        let _ = control.emit("running", false, None);
                        let since = evicting_since.get_or_insert_with(Instant::now);
                        if since.elapsed() > Duration::from_secs(5) {
                            let _ = fs::remove_file(&evicting_path);
                            evicting_since = None;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                        continue;
                    }
                    break candidate;
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    control.set_phase("waiting_for_checkpoint_lock");
                    control.check_cancel()?;
                    let _ = control.emit("running", false, None);
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(std::fs::TryLockError::Error(source)) => {
                    return Err(ChromeError::Checkpoint {
                        action: "lock checkpoint lease",
                        path: lock_path,
                        source,
                    });
                }
            }
        };
        let metadata = json!({
            "schema": "renderweave.chrome-checkpoint-lease.v1",
            "pid": std::process::id(),
            "key": key,
            "acquired_unix_seconds": SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        });
        file.set_len(0)
            .and_then(|()| file.seek(SeekFrom::Start(0)).map(|_| ()))
            .and_then(|()| writeln!(file, "{metadata}"))
            .and_then(|()| file.sync_data())
            .map_err(|source| ChromeError::Checkpoint {
                action: "write checkpoint lease",
                path: lock_path,
                source,
            })?;
        control.set_phase("checking_checkpoints");
        Ok(Self { _file: file })
    }
}

struct CheckpointPrune {
    keys: u32,
    bytes: u64,
    remaining_bytes: u64,
}

impl ChromeCheckpointStore {
    fn new(
        cache_dir: &Path,
        key: &str,
        width: u32,
        height: u32,
        fps: u32,
    ) -> Result<Self, ChromeError> {
        let root = cache_dir.join("chrome-png-v1").join(key);
        fs::create_dir_all(&root).map_err(|source| ChromeError::Checkpoint {
            action: "create checkpoint directory",
            path: root.clone(),
            source,
        })?;
        let manifest = json!({
            "schema": CHECKPOINT_SCHEMA,
            "key": key,
            "width": width,
            "height": height,
            "fps": fps,
        });
        let mut payload = manifest.to_string();
        payload.push('\n');
        let manifest_path = root.join("manifest.json");
        write_atomic(&manifest_path, payload.as_bytes()).map_err(|source| {
            ChromeError::Checkpoint {
                action: "write checkpoint manifest",
                path: manifest_path,
                source,
            }
        })?;
        Ok(Self {
            root,
            width,
            height,
        })
    }

    fn frame_path(&self, index: u32) -> PathBuf {
        self.root.join(format!("{index:08}.png"))
    }

    fn digest_path(&self, index: u32) -> PathBuf {
        self.root.join(format!("{index:08}.sha256"))
    }

    fn load(
        &self,
        index: u32,
        width: u32,
        height: u32,
    ) -> Result<(Option<Vec<u8>>, bool), ChromeError> {
        let frame_path = self.frame_path(index);
        if !frame_path.exists() {
            return Ok((None, false));
        }
        let digest_path = self.digest_path(index);
        let frame = match fs::read(&frame_path) {
            Ok(frame) => frame,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                return Ok((None, true));
            }
            Err(source) => {
                return Err(ChromeError::Checkpoint {
                    action: "read checkpoint frame",
                    path: frame_path,
                    source,
                });
            }
        };
        let digest = match fs::read(&digest_path) {
            Ok(digest) => String::from_utf8(digest).ok(),
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => None,
            Err(source) => {
                return Err(ChromeError::Checkpoint {
                    action: "read checkpoint digest",
                    path: digest_path,
                    source,
                });
            }
        };
        let actual = hex_digest(&sha256_bytes(&frame));
        let expected = digest
            .as_deref()
            .and_then(|digest| digest.strip_prefix(CHECKPOINT_SCHEMA))
            .and_then(|value| value.trim().strip_prefix("sha256:"));
        if expected != Some(actual.as_str()) || !png_matches_dimensions(&frame, width, height) {
            let _ = fs::remove_file(&frame_path);
            let _ = fs::remove_file(&digest_path);
            return Ok((None, true));
        }
        Ok((Some(frame), false))
    }

    fn store(&self, index: u32, frame: &[u8]) -> Result<PathBuf, ChromeError> {
        if !png_matches_dimensions(frame, self.width, self.height) {
            return Err(ChromeError::InvalidScreenshot(format!(
                "checkpoint frame {index} is not a valid {}x{} PNG",
                self.width, self.height
            )));
        }
        let frame_path = self.frame_path(index);
        write_atomic(&frame_path, frame).map_err(|source| ChromeError::Checkpoint {
            action: "store checkpoint frame",
            path: frame_path.clone(),
            source,
        })?;
        let digest = format!(
            "{CHECKPOINT_SCHEMA} sha256:{}\n",
            hex_digest(&sha256_bytes(frame))
        );
        let digest_path = self.digest_path(index);
        write_atomic(&digest_path, digest.as_bytes()).map_err(|source| {
            ChromeError::Checkpoint {
                action: "store checkpoint digest",
                path: digest_path,
                source,
            }
        })?;
        Ok(frame_path)
    }

    #[allow(clippy::too_many_lines)]
    fn prune(&self, max_bytes: u64) -> CheckpointPrune {
        let Some(base) = self.root.parent() else {
            return CheckpointPrune {
                keys: 0,
                bytes: 0,
                remaining_bytes: directory_size(&self.root),
            };
        };
        let current_key = self.root.file_name().and_then(|value| value.to_str());
        let mut candidates = Vec::<(PathBuf, String, u64, SystemTime)>::new();
        let mut total = 0_u64;
        let Ok(entries) = fs::read_dir(base) else {
            return CheckpointPrune {
                keys: 0,
                bytes: 0,
                remaining_bytes: directory_size(&self.root),
            };
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() {
                continue;
            }
            if name.starts_with(".evicting-") {
                let _ = fs::remove_dir_all(entry.path());
                continue;
            }
            if name.starts_with('.') {
                continue;
            }
            let size = directory_size(&entry.path());
            total = total.saturating_add(size);
            if current_key == Some(name.as_str()) {
                continue;
            }
            let modified = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .unwrap_or(UNIX_EPOCH);
            candidates.push((entry.path(), name, size, modified));
        }
        candidates.sort_by_key(|(_, _, _, modified)| *modified);
        let mut evicted_keys = 0_u32;
        let mut evicted_bytes = 0_u64;
        for (path, name, size, _) in candidates {
            if total <= max_bytes {
                break;
            }
            let lock_path = path.join(".lease.lock");
            let Ok(file) = OpenOptions::new()
                .read(true)
                .write(true)
                .create(false)
                .open(&lock_path)
            else {
                continue;
            };
            match file.try_lock() {
                Ok(()) => {}
                Err(std::fs::TryLockError::WouldBlock | std::fs::TryLockError::Error(_)) => {
                    continue;
                }
            }
            let sequence = PROGRESS_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let quarantine = base.join(format!(
                ".evicting-{name}-{}-{sequence}",
                std::process::id()
            ));
            let marker = path.join(".evicting");
            let marker_written =
                fs::write(&marker, format!("pid={}\n", std::process::id())).is_ok();
            drop(file);
            let mut moved = false;
            if marker_written {
                for _ in 0..50 {
                    if fs::rename(&path, &quarantine).is_ok() {
                        moved = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                if !moved {
                    let _ = fs::remove_file(&marker);
                }
            }
            if moved && (fs::remove_dir_all(&quarantine).is_ok() || !quarantine.exists()) {
                total = total.saturating_sub(size);
                evicted_keys = evicted_keys.saturating_add(1);
                evicted_bytes = evicted_bytes.saturating_add(size);
            }
        }
        CheckpointPrune {
            keys: evicted_keys,
            bytes: evicted_bytes,
            remaining_bytes: total,
        }
    }
}

fn directory_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries.flatten().fold(0_u64, |total, entry| {
        let Ok(file_type) = entry.file_type() else {
            return total;
        };
        let size = if file_type.is_dir() {
            directory_size(&entry.path())
        } else {
            entry.metadata().map_or(0, |metadata| metadata.len())
        };
        total.saturating_add(size)
    })
}

const SEGMENT_SCHEMA: &str = "renderweave.chrome-encoded-segment.v1";

struct ChromeSegmentStore {
    root: PathBuf,
}

struct SegmentPrune {
    keys: u32,
    bytes: u64,
    remaining_bytes: u64,
}

impl ChromeSegmentStore {
    fn new(cache_dir: &Path) -> Result<Self, ChromeError> {
        let root = cache_dir.join("chrome-segments-v1");
        fs::create_dir_all(&root).map_err(|source| ChromeError::Checkpoint {
            action: "create encoded segment directory",
            path: root.clone(),
            source,
        })?;
        Ok(Self { root })
    }

    fn segment_path(&self, key: &str) -> PathBuf {
        self.root.join(format!("{key}.mp4"))
    }

    fn digest_path(&self, key: &str) -> PathBuf {
        self.root.join(format!("{key}.sha256"))
    }

    fn load_verified(&self, key: &str, path: &Path) -> bool {
        let Ok(expected) = fs::read_to_string(self.digest_path(key)) else {
            let _ = fs::remove_file(path);
            return false;
        };
        let Some(expected) = expected
            .strip_prefix(SEGMENT_SCHEMA)
            .and_then(|value| value.trim().strip_prefix("sha256:"))
        else {
            let _ = fs::remove_file(path);
            let _ = fs::remove_file(self.digest_path(key));
            return false;
        };
        let Ok(actual) = sha256_file(path) else {
            let _ = fs::remove_file(path);
            let _ = fs::remove_file(self.digest_path(key));
            return false;
        };
        if actual != expected {
            let _ = fs::remove_file(path);
            let _ = fs::remove_file(self.digest_path(key));
            return false;
        }
        true
    }

    fn record(&self, key: &str, path: &Path) -> Result<(), ChromeError> {
        let digest = sha256_file(path)?;
        let payload = format!("{SEGMENT_SCHEMA} sha256:{digest}\n");
        let digest_path = self.digest_path(key);
        write_atomic(&digest_path, payload.as_bytes()).map_err(|source| ChromeError::Checkpoint {
            action: "write encoded segment digest",
            path: digest_path,
            source,
        })
    }

    fn prune(&self, max_bytes: u64, current_keys: &[String]) -> SegmentPrune {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return SegmentPrune {
                keys: 0,
                bytes: 0,
                remaining_bytes: 0,
            };
        };
        let cutoff = SystemTime::now()
            .checked_sub(Duration::from_mins(5))
            .unwrap_or(UNIX_EPOCH);
        let mut total = 0_u64;
        let mut candidates = Vec::<(PathBuf, PathBuf, u64, SystemTime)>::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("mp4") {
                continue;
            }
            let size = entry.metadata().map_or(0, |metadata| metadata.len());
            let key = path
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or_default();
            let digest = self.digest_path(key);
            let digest_size = digest.metadata().map_or(0, |metadata| metadata.len());
            let combined = size.saturating_add(digest_size);
            total = total.saturating_add(combined);
            if current_keys.iter().any(|current| current == key) {
                continue;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|metadata| metadata.modified().ok());
            if let Some(modified) = modified
                && modified <= cutoff
            {
                candidates.push((path, digest, combined, modified));
            }
        }
        candidates.sort_by_key(|(_, _, _, modified)| *modified);
        let mut evicted_keys = 0_u32;
        let mut evicted_bytes = 0_u64;
        for (path, digest, size, _) in candidates {
            if total <= max_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                let _ = fs::remove_file(digest);
                total = total.saturating_sub(size);
                evicted_keys = evicted_keys.saturating_add(1);
                evicted_bytes = evicted_bytes.saturating_add(size);
            }
        }
        SegmentPrune {
            keys: evicted_keys,
            bytes: evicted_bytes,
            remaining_bytes: total,
        }
    }
}

fn chrome_segment_key(
    width: u32,
    height: u32,
    fps: u32,
    frame_paths: &[PathBuf],
    options: &EncodeOptions,
) -> Result<String, ChromeError> {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, b"renderweave-chrome-segment-v1");
    hash_field(&mut hasher, &width.to_le_bytes());
    hash_field(&mut hasher, &height.to_le_bytes());
    hash_field(&mut hasher, &fps.to_le_bytes());
    hash_field(&mut hasher, options.preset.as_str().as_bytes());
    hash_field(&mut hasher, &[options.crf]);
    hash_field(&mut hasher, options.ffmpeg.to_string_lossy().as_bytes());
    if let Ok(metadata) = fs::metadata(&options.ffmpeg) {
        hash_field(&mut hasher, &metadata.len().to_le_bytes());
        if let Ok(modified) = metadata.modified()
            && let Ok(duration) = modified.duration_since(UNIX_EPOCH)
        {
            hash_field(&mut hasher, &duration.as_secs().to_le_bytes());
            hash_field(&mut hasher, &duration.subsec_nanos().to_le_bytes());
        }
    }
    hash_field(&mut hasher, &(frame_paths.len() as u64).to_le_bytes());
    for path in frame_paths {
        let digest = fs::read(path)
            .map(|frame| sha256_bytes(&frame))
            .map_err(|source| ChromeError::Checkpoint {
                action: "read frame for encoded segment key",
                path: path.clone(),
                source,
            })?;
        hash_field(&mut hasher, &digest);
    }
    Ok(hex_digest(&hasher.finalize()))
}

fn sha256_file(path: &Path) -> Result<String, ChromeError> {
    let mut hasher = Sha256::new();
    hash_file(path, &mut hasher)?;
    Ok(hex_digest(&hasher.finalize()))
}

fn write_spool_frame(path: &Path, frame: &[u8]) -> Result<(), ChromeError> {
    fs::write(path, frame).map_err(|source| ChromeError::Spool {
        action: "write",
        path: path.to_owned(),
        source,
    })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|value| !value.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("renderweave-chrome");
    let sequence = PROGRESS_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(".{name}.{}.{sequence}.tmp", std::process::id()));
    fs::write(&temporary, bytes)?;
    match fs::rename(&temporary, path) {
        Ok(()) => return Ok(()),
        Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        Err(_) => {}
    }
    if path.exists()
        && let Err(source) = fs::remove_file(path)
    {
        let _ = fs::remove_file(&temporary);
        return Err(source);
    }
    if let Err(source) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(source);
    }
    Ok(())
}

fn validate_chrome_request(
    request: &ChromeVideoRequest<'_>,
    destination: &Path,
) -> Result<(), ChromeError> {
    let special = [
        ("progress-file", request.progress_file),
        ("cancel-file", request.cancel_file),
        ("cache-dir", request.cache_dir),
    ];
    for (name, path) in special {
        if let Some(path) = path {
            if path == request.input {
                return Err(ChromeError::InvalidRequest(format!(
                    "{name} must differ from the input path"
                )));
            }
            if path == destination {
                return Err(ChromeError::InvalidRequest(format!(
                    "{name} must differ from the output path"
                )));
            }
        }
    }
    if request.progress_file.is_some() && request.progress_file == request.cancel_file {
        return Err(ChromeError::InvalidRequest(
            "progress-file and cancel-file must be different paths".to_owned(),
        ));
    }
    if request.chunk_frames == Some(0) {
        return Err(ChromeError::InvalidRequest(
            "chunk-frames must be positive".to_owned(),
        ));
    }
    if request.chunk_frames.is_some() && request.cache_dir.is_none() {
        return Err(ChromeError::InvalidRequest(
            "chunk-frames requires cache-dir".to_owned(),
        ));
    }
    if request.encode_workers == 0 {
        return Err(ChromeError::InvalidRequest(
            "encode-workers must be at least one".to_owned(),
        ));
    }
    if request.encode_workers > 1 && request.chunk_frames.is_none() {
        return Err(ChromeError::InvalidRequest(
            "encode-workers greater than one requires chunk-frames".to_owned(),
        ));
    }
    if request.overlap_encode && request.chunk_frames.is_none() {
        return Err(ChromeError::InvalidRequest(
            "overlap-encode requires chunk-frames".to_owned(),
        ));
    }
    Ok(())
}

fn chrome_checkpoint_key(
    request: &ChromeVideoRequest<'_>,
    destination: &Path,
) -> Result<String, ChromeError> {
    let input = request
        .input
        .canonicalize()
        .map_err(|source| ChromeError::Input {
            path: request.input.to_owned(),
            source,
        })?;
    let executable = request
        .options
        .executable
        .clone()
        .or_else(discover_chrome)
        .unwrap_or_else(|| PathBuf::from(default_chrome_name()));
    let capture_mode = resolve_capture_mode(request.options.capture_mode, &executable);
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, b"renderweave-chrome-checkpoint-v1");
    hash_field(&mut hasher, std::env::consts::OS.as_bytes());
    hash_field(&mut hasher, std::env::consts::ARCH.as_bytes());
    hash_field(&mut hasher, &request.width.to_le_bytes());
    hash_field(&mut hasher, &request.height.to_le_bytes());
    hash_field(&mut hasher, &request.fps.to_le_bytes());
    hash_field(&mut hasher, capture_mode_name(capture_mode).as_bytes());
    let static_policy = match request.static_frame_mode {
        ChromeStaticFrameMode::Force => Some("force"),
        ChromeStaticFrameMode::Auto
            if resolve_static_frame_mode(request.static_frame_mode, &input).eligible =>
        {
            Some("auto_static_reuse")
        }
        ChromeStaticFrameMode::Auto | ChromeStaticFrameMode::Off => None,
    };
    if let Some(static_policy) = static_policy {
        hash_field(&mut hasher, static_policy.as_bytes());
    }
    for argument in &request.options.extra_args {
        hash_field(&mut hasher, argument.as_bytes());
    }
    let executable_path = normalized_absolute(&executable);
    hash_field(&mut hasher, executable_path.to_string_lossy().as_bytes());
    if executable_path.is_file() {
        hash_file(&executable_path, &mut hasher)?;
    }
    let mut excluded = vec![normalized_absolute(destination)];
    if let Some(path) = request.cache_dir {
        excluded.push(normalized_absolute(path));
    }
    if let Some(path) = request.progress_file {
        excluded.push(normalized_absolute(path));
    }
    if let Some(path) = request.cancel_file {
        excluded.push(normalized_absolute(path));
    }
    let project_root = input.parent().unwrap_or_else(|| Path::new("."));
    hash_project_tree(project_root, project_root, &excluded, &mut hasher)?;
    Ok(hex_digest(&hasher.finalize()))
}

fn hash_project_tree(
    root: &Path,
    directory: &Path,
    excluded: &[PathBuf],
    hasher: &mut Sha256,
) -> Result<(), ChromeError> {
    let entries = fs::read_dir(directory).map_err(|source| ChromeError::Checkpoint {
        action: "read project directory",
        path: directory.to_owned(),
        source,
    })?;
    let mut entries =
        entries
            .collect::<Result<Vec<_>, _>>()
            .map_err(|source| ChromeError::Checkpoint {
                action: "read project directory entry",
                path: directory.to_owned(),
                source,
            })?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = normalized_absolute(&entry.path());
        if excluded.contains(&path) {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(root)
            .unwrap_or(&entry.path())
            .to_string_lossy()
            .replace('\\', "/");
        let file_type = entry
            .file_type()
            .map_err(|source| ChromeError::Checkpoint {
                action: "inspect project entry",
                path: path.clone(),
                source,
            })?;
        if file_type.is_dir() {
            hash_field(hasher, b"dir");
            hash_field(hasher, relative.as_bytes());
            hash_project_tree(root, &path, excluded, hasher)?;
        } else if file_type.is_file() {
            hash_field(hasher, b"file");
            hash_field(hasher, relative.as_bytes());
            hash_file(&path, hasher)?;
        } else if file_type.is_symlink() {
            hash_field(hasher, b"symlink");
            hash_field(hasher, relative.as_bytes());
            let target = fs::read_link(&path).map_err(|source| ChromeError::Checkpoint {
                action: "read project symlink",
                path: path.clone(),
                source,
            })?;
            hash_field(hasher, target.to_string_lossy().as_bytes());
        }
    }
    Ok(())
}

fn hash_file(path: &Path, hasher: &mut Sha256) -> Result<(), ChromeError> {
    let mut file = fs::File::open(path).map_err(|source| ChromeError::Checkpoint {
        action: "open file for checkpoint key",
        path: path.to_owned(),
        source,
    })?;
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|source| ChromeError::Checkpoint {
                action: "read file for checkpoint key",
                path: path.to_owned(),
                source,
            })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(())
}

fn hash_field(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update(u64::try_from(bytes.len()).unwrap_or(u64::MAX).to_le_bytes());
    hasher.update(bytes);
}

fn normalized_absolute(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    if let Ok(canonical) = absolute.canonicalize() {
        return canonical;
    }
    if let (Some(parent), Some(name)) = (absolute.parent(), absolute.file_name()) {
        return normalized_absolute(parent).join(name);
    }
    absolute
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn hex_digest(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(output, "{byte:02x}");
    }
    output
}

fn png_matches_dimensions(frame: &[u8], width: u32, height: u32) -> bool {
    if frame.len() < 24 || !frame.starts_with(b"\x89PNG\r\n\x1a\n") || &frame[12..16] != b"IHDR" {
        return false;
    }
    let actual_width = u32::from_be_bytes(frame[16..20].try_into().expect("four-byte PNG width"));
    let actual_height = u32::from_be_bytes(frame[20..24].try_into().expect("four-byte PNG height"));
    actual_width == width && actual_height == height
}

const fn capture_mode_name(mode: ChromeCaptureMode) -> &'static str {
    match mode {
        ChromeCaptureMode::Auto => "auto",
        ChromeCaptureMode::BeginFrame => "begin_frame",
        ChromeCaptureMode::Screenshot => "screenshot",
    }
}

const fn static_frame_mode_name(mode: ChromeStaticFrameMode) -> &'static str {
    match mode {
        ChromeStaticFrameMode::Auto => "auto",
        ChromeStaticFrameMode::Off => "off",
        ChromeStaticFrameMode::Force => "force",
    }
}

fn resolved_capture_mode(options: &ChromeOptions) -> ChromeCaptureMode {
    let executable = selected_executable(options);
    resolve_capture_mode(options.capture_mode, &executable)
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
    if let Some(path) = candidate_installed_chrome_paths()
        .into_iter()
        .find(|path| path.is_file())
    {
        return Some(path);
    }
    candidate_chrome_paths()
        .into_iter()
        .find(|path| path.is_file())
}

fn resolve_capture_mode(mode: ChromeCaptureMode, executable: &Path) -> ChromeCaptureMode {
    if mode != ChromeCaptureMode::Auto {
        return mode;
    }
    if executable_name_is_headless_shell(executable) {
        ChromeCaptureMode::BeginFrame
    } else {
        ChromeCaptureMode::Screenshot
    }
}

fn selected_executable(options: &ChromeOptions) -> PathBuf {
    options
        .executable
        .clone()
        .or_else(discover_chrome)
        .unwrap_or_else(|| PathBuf::from(default_chrome_name()))
}

fn executable_name_is_headless_shell(executable: &Path) -> bool {
    let name = executable
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    name.contains("headless-shell") || name.contains("headless_shell")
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

/// Per-user root used by `rweave install-chrome` and automatic browser discovery.
///
/// `RW_CHROME_INSTALL_ROOT` overrides the platform default. Custom `--install-dir` values
/// remain explicit and are returned to the caller.
pub fn default_chrome_install_root() -> Result<PathBuf, ChromeError> {
    if let Some(path) = std::env::var_os("RW_CHROME_INSTALL_ROOT")
        && !path.is_empty()
    {
        return Ok(PathBuf::from(path));
    }
    if cfg!(windows) {
        if let Some(root) = std::env::var_os("LOCALAPPDATA") {
            return Ok(PathBuf::from(root).join("RenderWeave").join("browsers"));
        }
    } else if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home).join("Library/Caches/renderweave/browsers"));
        }
    } else {
        if let Some(cache) = std::env::var_os("XDG_CACHE_HOME") {
            return Ok(PathBuf::from(cache).join("renderweave/browsers"));
        }
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home).join(".cache/renderweave/browsers"));
        }
    }
    Err(ChromeError::Provision(
        "cannot resolve a per-user browser directory; set RW_CHROME_INSTALL_ROOT".to_owned(),
    ))
}

fn candidate_installed_chrome_paths() -> Vec<PathBuf> {
    let Ok(root) = default_chrome_install_root() else {
        return Vec::new();
    };
    let platform = if cfg!(windows) {
        if cfg!(target_arch = "x86") {
            "win32"
        } else {
            "win64"
        }
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "mac-arm64"
        } else {
            "mac-x64"
        }
    } else if cfg!(target_arch = "aarch64") {
        "linux-arm64"
    } else {
        "linux64"
    };
    let Ok(entries) = fs::read_dir(root.join(platform)) else {
        return Vec::new();
    };
    let mut installed = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let version = entry.file_name().into_string().ok()?;
            let directory = entry.path();
            let marker: Value = serde_json::from_slice(
                &fs::read(directory.join(".renderweave-browser.json")).ok()?,
            )
            .ok()?;
            if marker.get("schema").and_then(Value::as_str)
                != Some("renderweave.browser-install.v1")
                || marker.get("status").and_then(Value::as_str) != Some("complete")
                || marker.get("platform").and_then(Value::as_str) != Some(platform)
                || marker.get("version").and_then(Value::as_str) != Some(version.as_str())
            {
                return None;
            }
            let relative = PathBuf::from(marker.get("executable")?.as_str()?);
            if relative.is_absolute()
                || relative
                    .components()
                    .any(|component| !matches!(component, std::path::Component::Normal(_)))
            {
                return None;
            }
            Some((version, directory.join(relative)))
        })
        .collect::<Vec<_>>();
    installed.sort_by_key(|entry| std::cmp::Reverse(version_sort_key(&entry.0)));
    installed
        .into_iter()
        .map(|(_, executable)| executable)
        .collect()
}

fn version_sort_key(version: &str) -> [u64; 4] {
    let mut key = [0_u64; 4];
    for (slot, part) in key.iter_mut().zip(version.split('.')) {
        *slot = part.parse().unwrap_or(0);
    }
    key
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
        "--enable-unsafe-swiftshader",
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
    use super::{
        CHECKPOINT_SCHEMA, ChromeCheckpointLease, ChromeCheckpointStore, ChromeError,
        ChromeOptions, ChromeRunControl, ChromeStaticFrameMode, ChromeVideoRequest,
        PROGRESS_SCHEMA, StaticFrameDecision, chrome_checkpoint_key, directory_size,
        encode_chrome_video, file_url, plan_chrome_workers, plan_chrome_workers_with_memory,
        resolve_static_frame_mode, validate_chrome_request,
    };
    use renderweave_encode::EncodeOptions;
    use std::fs;
    use std::path::{Path, PathBuf};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "renderweave-chrome-unit-{label}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&width.to_be_bytes());
        png.extend_from_slice(&height.to_be_bytes());
        png
    }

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

    #[test]
    fn checkpoint_key_tracks_project_content_but_not_run_control_files() {
        let temp = TempDir::new("key");
        let project = temp.0.join("project");
        fs::create_dir_all(project.join("assets")).unwrap();
        let input = project.join("index.html");
        let module = project.join("assets/chart.js");
        let progress = project.join("progress.json");
        let cancel = project.join("cancel.marker");
        let output = temp.0.join("output.mp4");
        let cache = temp.0.join("cache");
        let executable = temp.0.join("fake-chrome.exe");
        fs::write(&input, "<canvas></canvas>").unwrap();
        fs::write(&module, "export const value = 1;").unwrap();
        fs::write(&executable, "fake executable").unwrap();
        let options = ChromeOptions {
            executable: Some(executable),
            capture_mode: super::ChromeCaptureMode::Screenshot,
            ..ChromeOptions::default()
        };
        let request = ChromeVideoRequest {
            input: &input,
            width: 16,
            height: 16,
            fps: 30,
            frames: 3,
            workers: 1,
            options: &options,
            cache_dir: Some(&cache),
            cache_max_bytes: 0,
            chunk_frames: None,
            encode_workers: 1,
            overlap_encode: false,
            progress_file: Some(&progress),
            cancel_file: Some(&cancel),
            static_frame_mode: ChromeStaticFrameMode::Off,
        };
        let original = chrome_checkpoint_key(&request, &output).unwrap();
        fs::write(&progress, "{}").unwrap();
        assert_eq!(chrome_checkpoint_key(&request, &output).unwrap(), original);
        fs::write(&module, "export const value = 2;").unwrap();
        assert_ne!(chrome_checkpoint_key(&request, &output).unwrap(), original);
        fs::write(&module, "export const value = 1;").unwrap();
        assert_eq!(chrome_checkpoint_key(&request, &output).unwrap(), original);
        let mut forced = request;
        forced.static_frame_mode = ChromeStaticFrameMode::Force;
        assert_ne!(chrome_checkpoint_key(&forced, &output).unwrap(), original);
        let mut automatic = request;
        automatic.static_frame_mode = ChromeStaticFrameMode::Auto;
        assert_eq!(
            chrome_checkpoint_key(&automatic, &output).unwrap(),
            original,
            "an ineligible auto-mode page must retain the existing frame-by-frame key"
        );
        fs::write(&input, "<html><body>static</body></html>").unwrap();
        let off_static = chrome_checkpoint_key(&request, &output).unwrap();
        let auto_static = chrome_checkpoint_key(&automatic, &output).unwrap();
        assert_ne!(auto_static, off_static);
    }

    #[test]
    fn checkpoint_store_round_trips_and_repairs_corrupt_png() {
        let temp = TempDir::new("store");
        let cache = temp.0.join("cache");
        let store = ChromeCheckpointStore::new(&cache, "abc123", 2, 3, 30).unwrap();
        let png = png_header(2, 3);
        let path = store.store(0, &png).unwrap();
        let digest = fs::read_to_string(store.digest_path(0)).unwrap();
        assert!(digest.starts_with(CHECKPOINT_SCHEMA));
        let (loaded, repaired) = store.load(0, 2, 3).unwrap();
        assert!(!repaired);
        assert_eq!(loaded.as_deref(), Some(png.as_slice()));

        fs::write(&path, b"corrupt").unwrap();
        let (loaded, repaired) = store.load(0, 2, 3).unwrap();
        assert!(loaded.is_none());
        assert!(repaired);
        assert!(!path.exists());
        assert!(!store.digest_path(0).exists());
    }

    #[test]
    fn run_control_publishes_cancellation_and_frame_progress_atomically() {
        let temp = TempDir::new("progress");
        let project = temp.0.join("project");
        fs::create_dir_all(&project).unwrap();
        let input = project.join("index.html");
        fs::write(&input, "<html></html>").unwrap();
        let progress = temp.0.join("progress.json");
        let cancel = temp.0.join("cancel.marker");
        let options = ChromeOptions::default();
        let request = ChromeVideoRequest {
            input: &input,
            width: 16,
            height: 16,
            fps: 30,
            frames: 3,
            workers: 1,
            options: &options,
            cache_dir: None,
            cache_max_bytes: 0,
            chunk_frames: None,
            encode_workers: 1,
            overlap_encode: false,
            progress_file: Some(&progress),
            cancel_file: Some(&cancel),
            static_frame_mode: ChromeStaticFrameMode::Off,
        };
        let mut control =
            ChromeRunControl::new(request, "key".to_owned(), std::time::Instant::now());
        control.begin().unwrap();
        control.advance(false, "capturing");
        fs::write(&cancel, "stop").unwrap();
        assert!(matches!(
            control.check_cancel(),
            Err(ChromeError::Cancelled)
        ));
        control.fail(&ChromeError::Cancelled);
        let snapshot: serde_json::Value =
            serde_json::from_slice(&fs::read(&progress).unwrap()).unwrap();
        assert_eq!(snapshot["schema"], PROGRESS_SCHEMA);
        assert_eq!(snapshot["state"], "cancelled");
        assert_eq!(snapshot["frames_ready"], 1);
        assert_eq!(snapshot["cache_misses"], 1);
    }

    #[test]
    fn worker_failure_is_typed_and_does_not_publish_output() {
        let temp = TempDir::new("worker-failure");
        let project = temp.0.join("project");
        fs::create_dir_all(&project).unwrap();
        let input = project.join("index.html");
        let fake_chrome = temp.0.join("fake-chrome.exe");
        let output = temp.0.join("output.mp4");
        fs::write(&input, "<html></html>").unwrap();
        fs::write(&fake_chrome, "not an executable").unwrap();
        let options = ChromeOptions {
            executable: Some(fake_chrome),
            ..ChromeOptions::default()
        };
        let error = encode_chrome_video(
            ChromeVideoRequest {
                input: &input,
                width: 16,
                height: 16,
                fps: 4,
                frames: 4,
                workers: 2,
                options: &options,
                cache_dir: None,
                cache_max_bytes: 0,
                chunk_frames: None,
                encode_workers: 1,
                overlap_encode: false,
                progress_file: None,
                cancel_file: None,
                static_frame_mode: ChromeStaticFrameMode::Off,
            },
            &output,
            &EncodeOptions::default(),
        )
        .unwrap_err();
        assert!(matches!(error, ChromeError::Spawn { .. }));
        assert!(!output.exists());
    }

    #[test]
    fn overlap_encoding_requires_content_addressed_segments() {
        let input = Path::new("index.html");
        let output = Path::new("output.mp4");
        let options = ChromeOptions::default();
        let request = ChromeVideoRequest {
            input,
            width: 16,
            height: 16,
            fps: 4,
            frames: 4,
            workers: 1,
            options: &options,
            cache_dir: None,
            cache_max_bytes: 0,
            chunk_frames: None,
            encode_workers: 1,
            overlap_encode: true,
            progress_file: None,
            cancel_file: None,
            static_frame_mode: ChromeStaticFrameMode::Off,
        };
        assert!(matches!(
            validate_chrome_request(&request, output),
            Err(ChromeError::InvalidRequest(message))
                if message == "overlap-encode requires chunk-frames"
        ));
    }

    #[test]
    fn checkpoint_lease_blocks_same_key_and_wait_is_cancellable() {
        let temp = TempDir::new("lease");
        let project = temp.0.join("project");
        let cache = temp.0.join("cache");
        let input = project.join("index.html");
        fs::create_dir_all(&project).unwrap();
        fs::write(&input, "<html></html>").unwrap();
        let progress_one = temp.0.join("progress-one.json");
        let progress_two = temp.0.join("progress-two.json");
        let cancel = temp.0.join("cancel.marker");
        let options = ChromeOptions::default();
        let request_one = ChromeVideoRequest {
            input: &input,
            width: 16,
            height: 16,
            fps: 4,
            frames: 1,
            workers: 1,
            options: &options,
            cache_dir: Some(&cache),
            cache_max_bytes: 0,
            chunk_frames: None,
            encode_workers: 1,
            overlap_encode: false,
            progress_file: Some(&progress_one),
            cancel_file: Some(&cancel),
            static_frame_mode: ChromeStaticFrameMode::Off,
        };
        let request_two = ChromeVideoRequest {
            progress_file: Some(&progress_two),
            ..request_one
        };
        let started = std::time::Instant::now();
        let mut control_one = ChromeRunControl::new(request_one, "key".to_owned(), started);
        control_one.begin().unwrap();
        let _lease = ChromeCheckpointLease::acquire(&cache, "key", &mut control_one).unwrap();
        let mut control_two = ChromeRunControl::new(request_two, "key".to_owned(), started);
        control_two.begin().unwrap();
        let result = std::thread::scope(|scope| {
            let waiter =
                scope.spawn(|| ChromeCheckpointLease::acquire(&cache, "key", &mut control_two));
            std::thread::sleep(std::time::Duration::from_millis(30));
            fs::write(&cancel, "stop waiting").unwrap();
            waiter.join().unwrap()
        });
        assert!(matches!(result, Err(ChromeError::Cancelled)));
        let waiting: serde_json::Value =
            serde_json::from_slice(&fs::read(progress_two).unwrap()).unwrap();
        assert_eq!(waiting["phase"], "waiting_for_checkpoint_lock");
    }

    #[test]
    fn checkpoint_prune_removes_oldest_inactive_key_under_budget() {
        let temp = TempDir::new("prune");
        let cache = temp.0.join("cache");
        let png = png_header(2, 3);
        let create = |key: &str| {
            let store = ChromeCheckpointStore::new(&cache, key, 2, 3, 30).unwrap();
            fs::write(store.root.join(".lease.lock"), "{}").unwrap();
            store.store(0, &png).unwrap();
            store
        };
        let old = create("old");
        std::thread::sleep(std::time::Duration::from_millis(20));
        let middle = create("middle");
        std::thread::sleep(std::time::Duration::from_millis(20));
        let current = create("current");
        let middle_size = directory_size(&middle.root);
        let current_size = directory_size(&current.root);
        let old_size = directory_size(&old.root);
        let result = current.prune(middle_size + current_size);
        assert_eq!(result.keys, 1);
        assert_eq!(result.bytes, old_size);
        assert!(!old.root.exists());
        assert!(middle.root.exists());
        assert!(current.root.exists());
        assert!(result.remaining_bytes <= middle_size + current_size);
    }

    #[test]
    fn process_tree_sampler_records_current_process() {
        let sampler = super::ChromeProcessTreeSampler::start(None, None, None);
        std::thread::sleep(std::time::Duration::from_millis(30));
        let sample = sampler.finish().expect("RSS sampler should return samples");
        assert!(sample.peak_rss_bytes > 0);
        assert!(sample.peak_process_count >= 1);
        assert!(sample.samples >= 1);
    }

    #[test]
    fn process_tree_sampler_signals_an_exceeded_limit() {
        let temp = TempDir::new("rss-limit");
        let marker = temp.0.join("limit.marker");
        let sampler = super::ChromeProcessTreeSampler::start(Some(1), Some(marker.clone()), None);
        std::thread::sleep(std::time::Duration::from_millis(30));
        let sample = sampler.finish().expect("RSS sampler should return samples");
        assert!(sample.limit_exceeded_bytes > 1);
        assert!(marker.is_file());
    }

    #[test]
    fn process_tree_sampler_downshifts_capture_and_encode_concurrency() {
        let capture = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(2));
        let encode = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(2));
        let sampler = super::ChromeProcessTreeSampler::start(
            None,
            None,
            Some(super::ChromeAdaptiveRss {
                high_water_bytes: 1,
                capture_workers: std::sync::Arc::clone(&capture),
                encode_workers: std::sync::Arc::clone(&encode),
            }),
        );
        std::thread::sleep(std::time::Duration::from_millis(30));
        let sample = sampler.finish().expect("RSS sampler should return samples");
        assert_eq!(capture.load(std::sync::atomic::Ordering::Acquire), 1);
        assert_eq!(encode.load(std::sync::atomic::Ordering::Acquire), 1);
        assert_eq!(sample.minimum_active_capture_workers, 1);
        assert_eq!(sample.minimum_active_encode_workers, 1);
        assert!(sample.rss_downshift_count >= 1);
        assert!(sample.rss_encode_downshift_count >= 1);
    }

    #[test]
    fn adaptive_capture_uses_hysteresis_for_recovery() {
        let workers = std::sync::atomic::AtomicU32::new(2);
        assert_eq!(
            super::update_adaptive_worker_allowance(1_001, 1_000, 2, &workers),
            (true, false)
        );
        assert_eq!(workers.load(std::sync::atomic::Ordering::Acquire), 1);
        assert_eq!(
            super::update_adaptive_worker_allowance(800, 1_000, 2, &workers),
            (false, false)
        );
        assert_eq!(workers.load(std::sync::atomic::Ordering::Acquire), 1);
        assert_eq!(
            super::update_adaptive_worker_allowance(799, 1_000, 2, &workers),
            (false, true)
        );
        assert_eq!(workers.load(std::sync::atomic::Ordering::Acquire), 2);
    }

    #[test]
    fn evidence_auto_worker_plan_respects_length_chunks_and_budget() {
        let full = plan_chrome_workers(90, Some(15), 2048);
        assert_eq!((full.capture_workers, full.encode_workers), (2, 2));
        assert_eq!(full.estimated_capture_rss_mib, 700);
        assert!(!full.overlap_encode);

        let long = plan_chrome_workers(180, Some(15), 2048);
        assert_eq!((long.capture_workers, long.encode_workers), (2, 2));
        assert!(long.overlap_encode);
        assert_eq!(long.estimated_overlap_peak_rss_mib, 1100);

        let overlap_budget_edge = plan_chrome_workers(180, Some(15), 1536);
        assert!(overlap_budget_edge.overlap_encode);
        let below_overlap_budget = plan_chrome_workers(180, Some(15), 1535);
        assert!(!below_overlap_budget.overlap_encode);
        assert_eq!(below_overlap_budget.estimated_overlap_peak_rss_mib, 0);
        assert!(!plan_chrome_workers(179, Some(15), 4096).overlap_encode);
        assert!(!plan_chrome_workers(180, Some(180), 4096).overlap_encode);

        let low_budget = plan_chrome_workers(90, Some(15), 512);
        assert_eq!(
            (low_budget.capture_workers, low_budget.encode_workers),
            (1, 2)
        );

        let short = plan_chrome_workers(12, Some(15), 4096);
        assert_eq!((short.capture_workers, short.encode_workers), (1, 1));

        let unchunked = plan_chrome_workers(180, None, 4096);
        assert_eq!(
            (unchunked.capture_workers, unchunked.encode_workers),
            (2, 1)
        );
        assert!(!unchunked.overlap_encode);
        assert_eq!(full.requested_memory_budget_mb, 2048);
        assert_eq!(full.effective_memory_budget_mb, 2048);
        assert_eq!(full.available_memory_bytes, None);
        assert_eq!(full.memory_source, "not_probed");
    }

    #[test]
    fn live_memory_snapshot_can_only_reduce_the_caller_budget() {
        let available_bytes = 600 * 1024 * 1024;
        let clamped = plan_chrome_workers_with_memory(
            90,
            Some(15),
            2048,
            600,
            Some(available_bytes),
            "system",
        );
        assert_eq!(clamped.requested_memory_budget_mb, 2048);
        assert_eq!(clamped.effective_memory_budget_mb, 600);
        assert_eq!(clamped.available_memory_bytes, Some(available_bytes));
        assert_eq!(clamped.memory_source, "system");
        assert_eq!((clamped.capture_workers, clamped.encode_workers), (1, 2));

        let severely_clamped = plan_chrome_workers_with_memory(
            90,
            Some(15),
            2048,
            300,
            Some(300 * 1024 * 1024),
            "system+cgroup",
        );
        assert_eq!(
            (
                severely_clamped.capture_workers,
                severely_clamped.encode_workers
            ),
            (1, 1)
        );

        let caller_limit = plan_chrome_workers_with_memory(
            90,
            Some(15),
            512,
            512,
            Some(8 * 1024 * 1024 * 1024),
            "system",
        );
        assert_eq!(caller_limit.effective_memory_budget_mb, 512);
        assert_eq!(
            (caller_limit.capture_workers, caller_limit.encode_workers),
            (1, 2)
        );
    }

    #[test]
    fn static_frame_classifier_is_conservative_and_reports_stable_reasons() {
        let temp = TempDir::new("static-classifier");
        let input = temp.0.join("page.html");
        fs::write(
            &input,
            "<!doctype html><style>body{margin:0;background:linear-gradient(#123,#456)}</style><h1>Static title depending on values</h1>",
        )
        .unwrap();
        assert_eq!(
            resolve_static_frame_mode(ChromeStaticFrameMode::Auto, &input),
            StaticFrameDecision {
                eligible: true,
                reason: "eligible_static_document"
            }
        );
        assert_eq!(
            resolve_static_frame_mode(ChromeStaticFrameMode::Off, &input),
            StaticFrameDecision {
                eligible: false,
                reason: "disabled_by_caller"
            }
        );
        assert_eq!(
            resolve_static_frame_mode(ChromeStaticFrameMode::Force, &input),
            StaticFrameDecision {
                eligible: true,
                reason: "forced_by_caller"
            }
        );

        for (source, reason) in [
            ("<script>draw()</script>", "script_element_present"),
            (
                "<style>.x{animation:spin 1s linear infinite}</style>",
                "css_animation_or_animatable_property_present",
            ),
            (
                "<style>.x{background:url(tile.gif)}</style>",
                "external_or_animated_css_resource_present",
            ),
            (
                "<body onload = 'start()'></body>",
                "inline_event_handler_present",
            ),
            (
                "<svg><animate attributeName='x'/></svg>",
                "declarative_svg_animation_present",
            ),
            ("<img src='frame.gif'>", "image_element_may_animate"),
            (
                "<style>.x{background-image:image-set('frame.gif' 1x)}</style>",
                "external_or_animated_css_resource_present",
            ),
            (
                "<input autofocus value='caret'>",
                "editable_or_form_control_present",
            ),
            (
                "<meta http-equiv='refresh' content='1'>",
                "meta_refresh_or_equiv_present",
            ),
        ] {
            fs::write(&input, source).unwrap();
            assert_eq!(
                resolve_static_frame_mode(ChromeStaticFrameMode::Auto, &input),
                StaticFrameDecision {
                    eligible: false,
                    reason
                },
                "source: {source}"
            );
        }
    }
}
