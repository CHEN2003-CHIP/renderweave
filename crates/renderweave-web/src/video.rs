//! Deterministic scripted-page video encoding with optional parallel page workers.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use regex::Regex;
use renderweave_cache::RgbaCache;
use renderweave_encode::{EncodeError, EncodeOptions, EncodeReport, encode_rgba_frames};
use renderweave_script::ModuleImportMap;
use scraper::{Html, Selector};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{
    ScriptedWebDocument, WebDiagnostic, WebDiagnosticSummary, WebFrame, WebGlAdapterDiagnostics,
    WebRenderOptions,
};

/// Frame sampling request for a scripted Web/Three.js video.
#[derive(Clone, Copy, Debug)]
pub struct WebVideoRequest<'a> {
    /// Complete HTML source. External local module paths follow runtime rules.
    pub source: &'a str,
    /// Output width in pixels.
    pub width: u32,
    /// Output height in pixels.
    pub height: u32,
    /// Frames per second.
    pub fps: u32,
    /// Number of ordered frames to render.
    pub frames: u32,
    /// Independent documents sampled concurrently. One is the streaming baseline.
    pub workers: u32,
    /// Optional verified RGBA frame checkpoint directory for restart reuse.
    pub cache_dir: Option<&'a Path>,
    /// Optional directory used to resolve relative local scripts and images.
    pub base_dir: Option<&'a Path>,
    /// Optional independently encoded/cached `GOP` segment size.
    pub chunk_frames: Option<u32>,
    /// Optional complete-file JSON status snapshot updated while rendering runs.
    pub progress_file: Option<&'a Path>,
    /// Optional cooperative cancellation marker; creating the file stops the run.
    pub cancel_file: Option<&'a Path>,
}

/// Video encoding result plus frame-checkpoint accounting.
#[derive(Clone, Debug)]
pub struct WebVideoReport {
    /// Encoder publication metrics.
    pub encode: EncodeReport,
    /// Verified cached frames reused when a cache directory was supplied.
    pub cache_hits: u64,
    /// Frames rendered and checkpointed when a cache directory was supplied.
    pub cache_misses: u64,
    /// Whether a verified complete MP4 was copied from the artifact cache.
    pub artifact_cache_hit: bool,
    /// Verified independently encoded segments reused on this run.
    pub segments_reused: u32,
    /// Independently encoded segments created on this run.
    pub segments_created: u32,
    /// Structured findings observed in initialized page workers.
    pub structured_diagnostics: Vec<WebDiagnostic>,
    /// Whether at least one generated page was initialized and inspected for findings.
    pub diagnostics_evaluated: bool,
    /// Native WebGL adapter path accounting across initialized page workers.
    pub webgl_adapter_diagnostics: WebGlAdapterDiagnostics,
}

impl WebVideoReport {
    /// Versioned bounded diagnostics for CLI, MCP and progress receipts.
    pub fn diagnostic_summary(&self) -> WebDiagnosticSummary {
        WebDiagnosticSummary::new(
            self.diagnostics_evaluated,
            &self.structured_diagnostics,
            self.webgl_adapter_diagnostics.clone(),
        )
    }

    /// Human-readable findings retained alongside the original string diagnostics contract.
    pub fn diagnostic_messages(&self) -> Vec<String> {
        self.structured_diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.clone())
            .collect()
    }
}

const PROGRESS_SCHEMA: &str = "renderweave.render-progress.v1";
const PROGRESS_INTERVAL_MS: u64 = 100;
static PROGRESS_FILE_SEQUENCE: AtomicU64 = AtomicU64::new(1);

struct RunControl<'a> {
    progress_file: Option<&'a Path>,
    cancel_file: Option<&'a Path>,
    frames_total: u32,
    frames_ready: AtomicU64,
    started: Instant,
    phase: Mutex<&'static str>,
    last_emit_ms: AtomicU64,
}

impl<'a> RunControl<'a> {
    fn new(request: WebVideoRequest<'a>) -> Self {
        Self {
            progress_file: request.progress_file,
            cancel_file: request.cancel_file,
            frames_total: request.frames,
            frames_ready: AtomicU64::new(0),
            started: Instant::now(),
            phase: Mutex::new("initializing"),
            last_emit_ms: AtomicU64::new(0),
        }
    }

    fn begin(&self) -> Result<(), EncodeError> {
        self.emit("running", "initializing", true, None, None)
            .map_err(|source| EncodeError::OutputIo {
                action: "write render progress",
                path: self
                    .progress_file
                    .expect("progress errors require a progress path")
                    .to_owned(),
                source,
            })
    }

    fn check_cancel(&self) -> Result<(), EncodeError> {
        if self.cancel_file.is_some_and(Path::exists) {
            Err(EncodeError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn set_phase(&self, phase: &'static str) {
        let mut current = self
            .phase
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *current == phase {
            return;
        }
        *current = phase;
        drop(current);
        let _ = self.emit("running", phase, true, None, None);
    }

    fn advance(&self, count: u32, phase: &'static str) {
        self.frames_ready
            .fetch_add(u64::from(count), Ordering::Relaxed);
        self.set_phase(phase);
        let _ = self.emit("running", phase, false, None, None);
    }

    fn complete(&self, report: &WebVideoReport) {
        self.frames_ready
            .store(u64::from(self.frames_total), Ordering::Relaxed);
        self.update_phase("completed");
        let _ = self.emit("completed", "completed", true, None, Some(report));
    }

    fn fail(&self, error: &EncodeError) {
        let (state, phase) = if matches!(error, EncodeError::Cancelled) {
            ("cancelled", "cancelled")
        } else {
            ("failed", "failed")
        };
        self.update_phase(phase);
        let _ = self.emit(state, phase, true, Some(&error.to_string()), None);
    }

    fn update_phase(&self, phase: &'static str) {
        *self
            .phase
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = phase;
    }

    fn emit(
        &self,
        state: &str,
        phase: &str,
        force: bool,
        error: Option<&str>,
        report: Option<&WebVideoReport>,
    ) -> std::io::Result<()> {
        let Some(path) = self.progress_file else {
            return Ok(());
        };
        let elapsed_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        if state == "running" && !force {
            let previous = self.last_emit_ms.load(Ordering::Relaxed);
            if elapsed_ms.saturating_sub(previous) < PROGRESS_INTERVAL_MS
                || self
                    .last_emit_ms
                    .compare_exchange(previous, elapsed_ms, Ordering::Relaxed, Ordering::Relaxed)
                    .is_err()
            {
                return Ok(());
            }
        } else {
            self.last_emit_ms.store(elapsed_ms, Ordering::Relaxed);
        }
        let frames_ready = self.frames_ready.load(Ordering::Relaxed);
        let snapshot = json!({
            "schema": PROGRESS_SCHEMA,
            "state": state,
            "phase": phase,
            "frames_total": self.frames_total,
            "frames_ready": frames_ready,
            "elapsed_ms": elapsed_ms,
            "cancel_file": self.cancel_file.map(|value| value.to_string_lossy().into_owned()),
            "error": error,
            "bytes": report.map(|value| value.encode.bytes),
            "cache_hits": report.map(|value| value.cache_hits),
            "cache_misses": report.map(|value| value.cache_misses),
            "artifact_cache_hit": report.map(|value| value.artifact_cache_hit),
            "segments_reused": report.map(|value| value.segments_reused),
            "segments_created": report.map(|value| value.segments_created),
            "adapter_diagnostics": report.map(WebVideoReport::diagnostic_summary),
        });
        let payload = format!("{snapshot}\n");
        let parent = path
            .parent()
            .filter(|value| !value.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("render-progress.json");
        let sequence = PROGRESS_FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temporary = parent.join(format!(
            ".{name}.progress-{}-{sequence}.tmp",
            std::process::id()
        ));
        fs::write(&temporary, payload)?;
        if fs::rename(&temporary, path).is_err() {
            let _ = fs::remove_file(path);
            if let Err(source) = fs::rename(&temporary, path) {
                let _ = fs::remove_file(temporary);
                return Err(source);
            }
        }
        Ok(())
    }
}

struct ArtifactCache {
    root: PathBuf,
    key: String,
}

const ARTIFACT_CACHE_ENTRIES: usize = 256;
const ARTIFACT_CACHE_BYTES: u64 = 32 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
struct ArtifactCacheLimits {
    max_entries: usize,
    max_bytes: u64,
}

impl Default for ArtifactCacheLimits {
    fn default() -> Self {
        Self {
            max_entries: ARTIFACT_CACHE_ENTRIES,
            max_bytes: ARTIFACT_CACHE_BYTES,
        }
    }
}

impl ArtifactCache {
    fn new(
        checkpoints: &FrameCheckpoints,
        request: WebVideoRequest<'_>,
        encode: &EncodeOptions,
    ) -> Result<Option<Self>, EncodeError> {
        if checkpoints.cache.is_none() {
            return Ok(None);
        }
        if request.frames == 0
            || !request.width.is_multiple_of(2)
            || !request.height.is_multiple_of(2)
            || encode.crf > 51
        {
            return Ok(None);
        }
        let root = request
            .cache_dir
            .expect("cache key requires cache directory")
            .join("encoded-v1");
        fs::create_dir_all(&root).map_err(|error| {
            EncodeError::FrameSource(format!("cannot create artifact cache: {error}"))
        })?;
        let mut hasher = Sha256::new();
        hasher.update(b"renderweave-encoded-artifact-v1\0");
        hasher.update(checkpoints.base_key);
        hasher.update(encode.preset.as_str().as_bytes());
        hasher.update([0, encode.crf]);
        hasher.update(request.chunk_frames.unwrap_or(0).to_le_bytes());
        hasher.update(encode.ffmpeg.to_string_lossy().as_bytes());
        if let Ok(metadata) = fs::metadata(&encode.ffmpeg) {
            hasher.update(metadata.len().to_le_bytes());
            if let Ok(modified) = metadata.modified()
                && let Ok(duration) = modified.duration_since(UNIX_EPOCH)
            {
                hasher.update(duration.as_secs().to_le_bytes());
                hasher.update(duration.subsec_nanos().to_le_bytes());
            }
        }
        if let Some(audio) = &encode.audio {
            let digest = file_sha256(audio).map_err(|error| {
                EncodeError::FrameSource(format!("cannot hash audio input: {error}"))
            })?;
            hasher.update(digest);
        }
        let key = format!("{:x}", hasher.finalize());
        prune_artifact_directory(&root, ArtifactCacheLimits::default(), &key).map_err(|error| {
            EncodeError::FrameSource(format!("cannot prune artifact cache: {error}"))
        })?;
        Ok(Some(Self { root, key }))
    }

    fn artifact_path(&self) -> PathBuf {
        self.root.join(format!("{}.mp4", self.key))
    }

    fn digest_path(&self) -> PathBuf {
        self.root.join(format!("{}.sha256", self.key))
    }

    fn load(&self, destination: &Path) -> Result<bool, EncodeError> {
        if destination
            .extension()
            .and_then(|value| value.to_str())
            .is_none_or(|value| !value.eq_ignore_ascii_case("mp4"))
        {
            return Ok(false);
        }
        let artifact = self.artifact_path();
        let Ok(expected) = fs::read_to_string(self.digest_path()) else {
            return Ok(false);
        };
        let Ok(actual) = file_sha256(&artifact) else {
            return Ok(false);
        };
        let mut header = [0_u8; 8];
        if fs::File::open(&artifact)
            .and_then(|mut file| file.read_exact(&mut header))
            .is_err()
            || &header[4..8] != b"ftyp"
            || hex_digest(&actual) != expected.trim()
        {
            return Ok(false);
        }
        publish_file(destination, &artifact)?;
        Ok(true)
    }

    fn store(&self, artifact: &Path) -> Result<(), EncodeError> {
        let digest = file_sha256(artifact).map_err(|error| {
            EncodeError::FrameSource(format!("cannot read encoded artifact: {error}"))
        })?;
        publish_file(&self.artifact_path(), artifact)?;
        let digest_path = self.digest_path();
        let temporary = digest_path.with_extension(format!("tmp-{}", std::process::id()));
        fs::write(&temporary, hex_digest(&digest)).map_err(|error| {
            EncodeError::FrameSource(format!("cannot write artifact digest: {error}"))
        })?;
        let _ = fs::remove_file(&digest_path);
        fs::rename(&temporary, digest_path).map_err(|error| {
            let _ = fs::remove_file(&temporary);
            EncodeError::FrameSource(format!("cannot publish artifact digest: {error}"))
        })?;
        prune_artifact_directory(&self.root, ArtifactCacheLimits::default(), &self.key).map_err(
            |error| EncodeError::FrameSource(format!("cannot prune artifact cache: {error}")),
        )?;
        Ok(())
    }
}

fn prune_artifact_directory(
    root: &Path,
    limits: ArtifactCacheLimits,
    protected_key: &str,
) -> std::io::Result<usize> {
    let mut artifacts = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("mp4") {
            continue;
        }
        let metadata = entry.metadata()?;
        let stamp = metadata.modified().unwrap_or(UNIX_EPOCH);
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_owned();
        artifacts.push((stamp, name, path, metadata.len()));
    }
    artifacts.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    let mut entries = artifacts.len();
    let mut bytes = artifacts.iter().map(|entry| entry.3).sum::<u64>();
    let mut removed = 0;
    for (_, name, path, size) in artifacts {
        let over_entries = limits.max_entries > 0 && entries > limits.max_entries;
        let over_bytes = limits.max_bytes > 0 && bytes > limits.max_bytes;
        if !over_entries && !over_bytes {
            break;
        }
        if name.strip_suffix(".mp4") == Some(protected_key) {
            continue;
        }
        match fs::remove_file(&path) {
            Ok(()) => {
                entries -= 1;
                bytes = bytes.saturating_sub(size);
                removed += 1;
                let key = name.trim_end_matches(".mp4");
                let _ = fs::remove_file(root.join(format!("{key}.sha256")));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                entries -= 1;
                bytes = bytes.saturating_sub(size);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(removed)
}

fn file_sha256(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().into())
}

fn hex_digest(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    bytes.iter().fold(String::new(), |mut output, byte| {
        let _ = write!(output, "{byte:02x}");
        output
    })
}

fn publish_file(destination: &Path, source: &Path) -> Result<(), EncodeError> {
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| {
        EncodeError::FrameSource(format!("cannot create output directory: {error}"))
    })?;
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = parent.join(format!(".rw-artifact-{}-{unique}.tmp", std::process::id()));
    if let Err(error) = fs::copy(source, &temporary) {
        let _ = fs::remove_file(&temporary);
        return Err(EncodeError::FrameSource(error.to_string()));
    }
    let _ = fs::remove_file(destination);
    fs::rename(&temporary, destination).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        EncodeError::FrameSource(error.to_string())
    })
}

struct FrameCheckpoints {
    cache: Option<RgbaCache>,
    base_key: [u8; 32],
    dependencies: HashSet<PathBuf>,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl FrameCheckpoints {
    fn new(request: WebVideoRequest<'_>) -> Result<Self, EncodeError> {
        let cache = request
            .cache_dir
            .map(RgbaCache::open)
            .transpose()
            .map_err(|error| EncodeError::FrameSource(error.to_string()))?;
        let mut hasher = Sha256::new();
        hasher.update(b"renderweave-scripted-video-frame-v1\0");
        hasher.update(request.source.as_bytes());
        if let Some(base_dir) = request.base_dir {
            hasher.update(b"\0base-dir\0");
            hasher.update(base_dir.to_string_lossy().as_bytes());
        }
        let mut dependencies =
            hash_page_dependencies(request.source, request.base_dir, &mut hasher);
        let expanded = crate::composition::expand(request.source, request.base_dir)
            .map_err(EncodeError::FrameSource)?;
        if expanded != request.source {
            hasher.update(b"\0expanded-composition\0");
            hasher.update(expanded.as_bytes());
            dependencies.extend(hash_page_dependencies(
                &expanded,
                request.base_dir,
                &mut hasher,
            ));
        }
        crate::assets::pin_network_dependencies(&expanded, &mut hasher)
            .map_err(EncodeError::FrameSource)?;
        hasher.update(request.width.to_le_bytes());
        hasher.update(request.height.to_le_bytes());
        hasher.update(request.fps.to_le_bytes());
        for key in ["RW_GPU_FRAGMENTS", "RW_GPU_RECONCILE", "RW_GPU_DEFER_BLEND"] {
            hasher.update(key.as_bytes());
            hasher.update(std::env::var(key).unwrap_or_default().as_bytes());
            hasher.update([0]);
        }
        Ok(Self {
            cache,
            base_key: hasher.finalize().into(),
            dependencies,
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        })
    }

    fn load(&self, index: u32, width: u32, height: u32) -> Result<Option<Vec<u8>>, EncodeError> {
        let Some(cache) = &self.cache else {
            return Ok(None);
        };
        cache
            .get(&self.frame_key(index), width, height)
            .map_err(|error| EncodeError::FrameSource(error.to_string()))
    }

    fn store(&self, index: u32, width: u32, height: u32, frame: &[u8]) -> Result<(), EncodeError> {
        let Some(cache) = &self.cache else {
            return Ok(());
        };
        cache
            .put(&self.frame_key(index), width, height, frame)
            .map_err(|error| EncodeError::FrameSource(error.to_string()))
    }

    fn frame_key(&self, index: u32) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.base_key);
        hasher.update(index.to_le_bytes());
        format!("{:x}", hasher.finalize())
    }

    fn tracks_dependency(&self, path: &Path) -> bool {
        let identity = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        self.dependencies.contains(&identity)
    }

    fn might_configure_audio(&self, source: &str) -> bool {
        let token = AUDIO_SCRIPT_TOKEN.get_or_init(|| {
            Regex::new(
                r#"(?i)(?:\bAudio(?:Element|Context)?\b|webkitAudioContext|OfflineAudioContext|['\"]audio['\"])"#,
            )
                .expect("constant audio script token regex")
        });
        if token.is_match(source) {
            return true;
        }
        self.dependencies.iter().any(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| matches!(extension, "js" | "mjs" | "cjs"))
                && fs::read_to_string(path).is_ok_and(|script| token.is_match(&script))
        })
    }

    fn can_suppress_probe_canvas_paint(&self, source: &str) -> bool {
        let observation = CANVAS_OBSERVATION_TOKEN.get_or_init(|| {
            Regex::new(
                r"(?i)\b(?:getImageData|isPointInPath|isPointInStroke|toDataURL|toBlob|createImageBitmap|transferToImageBitmap|captureStream|convertToBlob|createPattern|drawImage|readPixels|texImage2D|texSubImage2D|copyExternalImageToTexture|toBuffer)\b",
            )
            .expect("constant Canvas observation regex")
        });
        if observation.is_match(source) {
            return false;
        }
        !self.dependencies.iter().any(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| matches!(extension, "js" | "mjs" | "cjs"))
                && fs::read_to_string(path).is_ok_and(|script| observation.is_match(&script))
        })
    }

    fn counts(&self) -> (u64, u64) {
        if self.cache.is_none() {
            return (0, 0);
        }
        (
            self.hits.load(Ordering::Relaxed),
            self.misses.load(Ordering::Relaxed),
        )
    }
}

static SCRIPT_MEDIA: OnceLock<Regex> = OnceLock::new();
static AUDIO_SCRIPT_TOKEN: OnceLock<Regex> = OnceLock::new();
static CANVAS_OBSERVATION_TOKEN: OnceLock<Regex> = OnceLock::new();
static CSS_URL: OnceLock<Regex> = OnceLock::new();
static CSS_IMPORT: OnceLock<Regex> = OnceLock::new();

fn page_import_map(document: &Html, base_dir: Option<&Path>) -> ModuleImportMap {
    let script_selector = Selector::parse("script").expect("constant script selector");
    let mut import_map = ModuleImportMap::default();
    for (index, script) in document.select(&script_selector).enumerate() {
        let is_import_map = script
            .value()
            .attr("type")
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("importmap"));
        if !is_import_map {
            continue;
        }
        let inline = script.text().collect::<String>();
        let label = format!("script[{index}] import map");
        // Invalid maps fail during document construction. For cache hashing, retain every
        // successfully parsed mapping and let the runtime report the structural error.
        let _ = crate::dom::parse_import_map_element(
            base_dir,
            &label,
            &inline,
            script.value().attr("src"),
            &mut import_map,
        );
    }
    import_map
}

fn hash_page_dependencies(
    source: &str,
    base_dir: Option<&Path>,
    hasher: &mut Sha256,
) -> HashSet<PathBuf> {
    let document = Html::parse_document(source);
    let mut visited = HashSet::new();
    let script_selector = Selector::parse("script").expect("constant script selector");
    let import_map = page_import_map(&document, base_dir);
    let import_map = Some(&import_map);
    for script in document.select(&script_selector) {
        let module = script
            .value()
            .attr("type")
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("module"));
        if let Some(source_path) = script.value().attr("src") {
            hash_dependency(
                source_path,
                base_dir,
                import_map,
                module,
                hasher,
                &mut visited,
            );
            continue;
        }
        if module {
            let text = script.text().collect::<String>();
            hash_module_imports(&text, base_dir, import_map, hasher, &mut visited);
        }
    }
    let image_selector = Selector::parse("img[src]").expect("constant image selector");
    for image in document.select(&image_selector) {
        if let Some(source_path) = image.value().attr("src") {
            hash_dependency(source_path, base_dir, None, false, hasher, &mut visited);
        }
    }
    let srcset_selector =
        Selector::parse("img[srcset], picture source[srcset]").expect("constant srcset selector");
    for candidate in document.select(&srcset_selector) {
        if let Some(srcset) = candidate.value().attr("srcset") {
            hash_srcset(srcset, base_dir, hasher, &mut visited);
        }
    }
    let video_selector = Selector::parse("video[src]").expect("constant video selector");
    for video in document.select(&video_selector) {
        if let Some(source_path) = video.value().attr("src") {
            hash_dependency(source_path, base_dir, None, false, hasher, &mut visited);
        }
        if let Some(poster_path) = video.value().attr("poster") {
            hash_dependency(poster_path, base_dir, None, false, hasher, &mut visited);
        }
    }
    let video_source_selector =
        Selector::parse("video source[src]").expect("constant video source selector");
    for source_element in document.select(&video_source_selector) {
        if let Some(source_path) = source_element.value().attr("src") {
            hash_dependency(source_path, base_dir, None, false, hasher, &mut visited);
        }
    }
    let audio_selector = Selector::parse("audio[src]").expect("constant audio selector");
    for audio in document.select(&audio_selector) {
        if let Some(source_path) = audio.value().attr("src") {
            hash_dependency(source_path, base_dir, None, false, hasher, &mut visited);
        }
    }
    let audio_source_selector =
        Selector::parse("audio source[src]").expect("constant audio source selector");
    for source_element in document.select(&audio_source_selector) {
        if let Some(source_path) = source_element.value().attr("src") {
            hash_dependency(source_path, base_dir, None, false, hasher, &mut visited);
        }
    }
    hash_script_media(source, base_dir, hasher, &mut visited);
    hash_css_references(source, base_dir, hasher, &mut visited);
    let link_selector =
        Selector::parse("link[rel][href]").expect("constant stylesheet link selector");
    for link in document.select(&link_selector) {
        let is_stylesheet = link.value().attr("rel").is_some_and(|value| {
            value
                .split_ascii_whitespace()
                .any(|token| token.eq_ignore_ascii_case("stylesheet"))
        });
        if is_stylesheet && let Some(href) = link.value().attr("href") {
            hash_css_reference(href, base_dir, true, hasher, &mut visited);
        }
    }
    visited
}

fn hash_script_media(
    source: &str,
    base_dir: Option<&Path>,
    hasher: &mut Sha256,
    visited: &mut HashSet<PathBuf>,
) {
    let script_media = SCRIPT_MEDIA.get_or_init(|| {
        Regex::new(r#"(?i)['\"]([^'\"]+\.(?:mp4|m4v|mov|webm|mkv|wav|mp3|m4a|aac|ogg|flac|opus|weba|ttf|otf|woff|woff2))['\"]"#)
            .expect("constant script media literal regex")
    });
    for capture in script_media.captures_iter(source) {
        if let Some(specifier) = capture.get(1) {
            hash_dependency(specifier.as_str(), base_dir, None, false, hasher, visited);
        }
    }
}

fn hash_srcset(
    srcset: &str,
    base_dir: Option<&Path>,
    hasher: &mut Sha256,
    visited: &mut HashSet<PathBuf>,
) {
    if srcset.trim_start().starts_with("data:") {
        return;
    }
    for candidate in srcset.split(',') {
        if let Some(url) = candidate.split_ascii_whitespace().next() {
            hash_dependency(url, base_dir, None, false, hasher, visited);
        }
    }
}

fn hash_css_references(
    css: &str,
    base_dir: Option<&Path>,
    hasher: &mut Sha256,
    visited: &mut HashSet<PathBuf>,
) {
    let url = CSS_URL.get_or_init(|| {
        Regex::new(r#"(?is)url\(\s*(?:['\"]([^'\"]+)['\"]|([^'\")\s]+))\s*\)"#)
            .expect("constant CSS URL regex")
    });
    let import = CSS_IMPORT.get_or_init(|| {
        Regex::new(r#"(?is)@import\s+(?:url\(\s*)?(?:['\"]([^'\"]+)['\"]|([^'\");\s]+))"#)
            .expect("constant CSS import regex")
    });
    for capture in url.captures_iter(css) {
        if let Some(specifier) = capture.get(1).or_else(|| capture.get(2)) {
            hash_css_reference(specifier.as_str(), base_dir, false, hasher, visited);
        }
    }
    for capture in import.captures_iter(css) {
        if let Some(specifier) = capture.get(1).or_else(|| capture.get(2)) {
            hash_css_reference(specifier.as_str(), base_dir, true, hasher, visited);
        }
    }
}

fn hash_css_reference(
    specifier: &str,
    base_dir: Option<&Path>,
    recurse_css: bool,
    hasher: &mut Sha256,
    visited: &mut HashSet<PathBuf>,
) {
    hasher.update(b"\0css-dependency\0");
    hasher.update(specifier.as_bytes());
    let lower = specifier.to_ascii_lowercase();
    if lower.starts_with("http:")
        || lower.starts_with("https:")
        || lower.starts_with("//")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with('#')
    {
        return;
    }
    let clean = specifier
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .replace("%20", " ");
    let path = if let Some(path) = clean.strip_prefix("file://") {
        PathBuf::from(path.strip_prefix('/').unwrap_or(path))
    } else if let Some(base_dir) = base_dir {
        base_dir.join(clean)
    } else {
        PathBuf::from(clean)
    };
    let identity = fs::canonicalize(&path).unwrap_or(path);
    if !visited.insert(identity.clone()) {
        return;
    }
    match fs::read(&identity) {
        Ok(bytes) => {
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(&bytes);
            if recurse_css {
                hash_css_references(
                    &String::from_utf8_lossy(&bytes),
                    identity.parent(),
                    hasher,
                    visited,
                );
            }
        }
        Err(_) => hasher.update(b"\0missing\0"),
    }
}

fn hash_module_imports(
    source: &str,
    base_dir: Option<&Path>,
    import_map: Option<&ModuleImportMap>,
    hasher: &mut Sha256,
    visited: &mut HashSet<PathBuf>,
) {
    static STATIC_IMPORT: OnceLock<Regex> = OnceLock::new();
    static DYNAMIC_IMPORT: OnceLock<Regex> = OnceLock::new();
    let static_import = STATIC_IMPORT.get_or_init(|| {
        Regex::new(r#"(?m)(?:import|export)\s+(?:[^;'\"]*?\s+from\s+)?['\"]([^'\"]+)['\"]"#)
            .expect("constant module import regex")
    });
    let dynamic_import = DYNAMIC_IMPORT.get_or_init(|| {
        Regex::new(r#"(?m)import\s*\(\s*['\"]([^'\"]+)['\"]\s*\)"#)
            .expect("constant dynamic import regex")
    });
    for capture in static_import
        .captures_iter(source)
        .chain(dynamic_import.captures_iter(source))
    {
        if let Some(specifier) = capture.get(1) {
            let specifier = specifier.as_str();
            let is_relative = specifier.starts_with("./")
                || specifier.starts_with("../")
                || specifier.starts_with('/');
            if let Some(mapped) = import_map.filter(|_| !is_relative).and_then(|mappings| {
                mappings.resolve_mapped(base_dir.unwrap_or_else(|| Path::new(".")), specifier)
            }) {
                // Import-map targets are already resolved filesystem paths. Do not send
                // them through URL fragment/query stripping: Windows verbatim paths begin
                // with `\\?\`, and a literal `?` or `#` is valid in a local filename.
                hasher.update(b"\0mapped-dependency\0");
                hasher.update(mapped.to_string_lossy().as_bytes());
                hash_dependency_path(&mapped, import_map, true, hasher, visited);
            } else {
                hash_dependency(specifier, base_dir, import_map, true, hasher, visited);
            }
        }
    }
}

fn hash_dependency(
    specifier: &str,
    base_dir: Option<&Path>,
    import_map: Option<&ModuleImportMap>,
    module: bool,
    hasher: &mut Sha256,
    visited: &mut HashSet<PathBuf>,
) {
    hasher.update(b"\0dependency\0");
    hasher.update(specifier.as_bytes());
    let lower = specifier.to_ascii_lowercase();
    if lower.starts_with("http:")
        || lower.starts_with("https:")
        || lower.starts_with("//")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
    {
        return;
    }
    let clean = specifier
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .replace("%20", " ");
    let path = if let Some(path) = clean.strip_prefix("file://") {
        PathBuf::from(path.strip_prefix('/').unwrap_or(path))
    } else if let Some(base_dir) = base_dir {
        base_dir.join(clean)
    } else {
        PathBuf::from(clean)
    };
    hash_dependency_path(&path, import_map, module, hasher, visited);
}

fn hash_dependency_path(
    path: &Path,
    import_map: Option<&ModuleImportMap>,
    module: bool,
    hasher: &mut Sha256,
    visited: &mut HashSet<PathBuf>,
) {
    let identity = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if !visited.insert(identity.clone()) {
        return;
    }
    let script_literal = module
        || identity
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| matches!(extension, "js" | "mjs" | "cjs"));
    match fs::read(&identity) {
        Ok(bytes) => {
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(&bytes);
            if script_literal {
                let source = String::from_utf8_lossy(&bytes);
                let script_base = identity.parent();
                if module {
                    hash_module_imports(&source, script_base, import_map, hasher, visited);
                }
                hash_script_media(&source, script_base, hasher, visited);
            }
        }
        Err(_) => {
            hasher.update(b"\0missing\0");
        }
    }
}

enum WorkerEvent {
    Frame(u32, Vec<u8>),
    Error(String),
    Cancelled,
}

/// Samples a scripted page in frame order and atomically encodes it to H.264 MP4.
///
/// Each worker owns an independent document. Before every frame the page's optional
/// `globalThis.__rw_set_time(seconds)` hook runs, followed by Rust sampling at the same
/// timestamp. A bounded channel limits read-ahead while the encoder restores global order.
#[allow(clippy::too_many_lines)]
pub fn encode_scripted_web(
    request: WebVideoRequest<'_>,
    destination: &Path,
    encode: &EncodeOptions,
) -> Result<WebVideoReport, EncodeError> {
    if request.progress_file == Some(destination) || request.cancel_file == Some(destination) {
        return Err(EncodeError::FrameSource(
            "progress_file and cancel_file must differ from the output path".to_owned(),
        ));
    }
    if request.progress_file.is_some() && request.progress_file == request.cancel_file {
        return Err(EncodeError::FrameSource(
            "progress_file and cancel_file must be different paths".to_owned(),
        ));
    }
    let control = RunControl::new(request);
    control.begin()?;
    let result = encode_scripted_web_inner(request, destination, encode, &control);
    match &result {
        Ok(report) => control.complete(report),
        Err(error) => control.fail(error),
    }
    result
}

#[allow(clippy::too_many_lines)]
fn encode_scripted_web_inner(
    request: WebVideoRequest<'_>,
    destination: &Path,
    encode: &EncodeOptions,
    control: &RunControl<'_>,
) -> Result<WebVideoReport, EncodeError> {
    control.check_cancel()?;
    if request.fps == 0 {
        return Err(EncodeError::FrameSource("fps must be positive".to_owned()));
    }
    if request.workers == 0 {
        return Err(EncodeError::FrameSource(
            "workers must be positive".to_owned(),
        ));
    }
    if request.chunk_frames == Some(0) {
        return Err(EncodeError::FrameSource(
            "chunk_frames must be positive".to_owned(),
        ));
    }
    let started = Instant::now();
    let checkpoints = Arc::new(FrameCheckpoints::new(request)?);
    // A raw-dependency artifact key is available without executing page script. A stored
    // alias lets warm no-audio and runtime-audio jobs return before DOM initialization;
    // the content-addressed mixed-audio key still protects the canonical cache entry.
    let raw_artifact_cache = ArtifactCache::new(&checkpoints, request, encode)?;
    if let Some(cache) = &raw_artifact_cache
        && cache.load(destination)?
    {
        control.check_cancel()?;
        let bytes = fs::metadata(destination)
            .map_err(|error| EncodeError::FrameSource(error.to_string()))?
            .len();
        return Ok(WebVideoReport {
            encode: EncodeReport {
                frames: request.frames,
                bytes,
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            },
            cache_hits: 0,
            cache_misses: 0,
            artifact_cache_hit: true,
            segments_reused: 0,
            segments_created: 0,
            structured_diagnostics: Vec::new(),
            diagnostics_evaluated: false,
            webgl_adapter_diagnostics: WebGlAdapterDiagnostics::default(),
        });
    }
    // Initialize one probe document, then sample the same __rw_set_time hook used by
    // rendering to compile frame-accurate gain/source/connection changes. Pages without
    // audio nodes or audio-capable scripts keep the single-worker document for rendering.
    let mut probe_document = open_scripted_document(request, &encode.ffmpeg)?;
    let initial_audio_present = !probe_document.runtime_audio_nodes().is_empty();
    let timeline_audio_possible =
        initial_audio_present || checkpoints.might_configure_audio(request.source);
    let mut runtime_audio_frames = Vec::new();
    if timeline_audio_possible {
        control.set_phase("probing_audio");
        let suppress_probe_paint = checkpoints.can_suppress_probe_canvas_paint(request.source);
        if suppress_probe_paint {
            probe_document.set_canvas_paint_suppressed(true);
        }
        for index in 0..request.frames {
            control.check_cancel()?;
            let seconds = f64::from(index) / f64::from(request.fps);
            match probe_document.sample_audio_state_at_time(seconds) {
                Ok(state) => {
                    if suppress_probe_paint && probe_document.canvas_paint_was_observed() {
                        break;
                    }
                    runtime_audio_frames.push(state);
                }
                Err(_error)
                    if suppress_probe_paint && probe_document.canvas_paint_was_observed() =>
                {
                    break;
                }
                Err(error) => {
                    return Err(EncodeError::FrameSource(error.to_string()));
                }
            }
        }
        if suppress_probe_paint && probe_document.canvas_paint_was_observed() {
            // A dynamically constructed Canvas API bypassed the source audit. Discard
            // the speculative document and repeat the complete ordered probe with paint.
            runtime_audio_frames.clear();
            probe_document = open_scripted_document(request, &encode.ffmpeg)?;
            for index in 0..request.frames {
                control.check_cancel()?;
                let seconds = f64::from(index) / f64::from(request.fps);
                runtime_audio_frames.push(
                    probe_document
                        .sample_audio_state_at_time(seconds)
                        .map_err(|error| EncodeError::FrameSource(error.to_string()))?,
                );
            }
        }
    }
    let web_audio_graph = probe_document.web_audio_graph();
    let initial_document = if request.workers == 1 && !timeline_audio_possible {
        Some(probe_document)
    } else {
        drop(probe_document);
        None
    };
    if checkpoints.cache.is_none() && timeline_audio_possible {
        return encode_uncached_with_audio_overlap(
            request,
            destination,
            encode,
            &checkpoints,
            &runtime_audio_frames,
            &web_audio_graph,
            control,
        );
    }
    control.set_phase("preparing_audio");
    control.check_cancel()?;
    let prepared_audio = crate::audio::PreparedAudio::new(
        request,
        &runtime_audio_frames,
        &web_audio_graph,
        encode,
        destination,
    )?;
    control.check_cancel()?;
    let raw_alias_cache = prepared_audio
        .dependency_paths()
        .iter()
        .all(|path| checkpoints.tracks_dependency(path))
        .then_some(raw_artifact_cache.as_ref())
        .flatten();
    let encode = &prepared_audio.options;
    let artifact_cache = ArtifactCache::new(&checkpoints, request, encode)?;
    if let Some(cache) = &artifact_cache
        && cache.load(destination)?
    {
        store_raw_artifact_alias(raw_alias_cache, artifact_cache.as_ref(), destination)?;
        let bytes = fs::metadata(destination)
            .map_err(|error| EncodeError::FrameSource(error.to_string()))?
            .len();
        return Ok(WebVideoReport {
            encode: EncodeReport {
                frames: request.frames,
                bytes,
                elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            },
            cache_hits: 0,
            cache_misses: 0,
            artifact_cache_hit: true,
            segments_reused: 0,
            segments_created: 0,
            structured_diagnostics: Vec::new(),
            diagnostics_evaluated: false,
            webgl_adapter_diagnostics: WebGlAdapterDiagnostics::default(),
        });
    }
    if request.workers == 1 {
        let mut document = initial_document;
        let mut source = |index| {
            render_or_load(
                &mut document,
                index,
                request,
                &checkpoints,
                &encode.ffmpeg,
                control,
            )
        };
        let (encoded, segments_reused, segments_created) =
            if request.chunk_frames.is_some() && artifact_cache.is_some() {
                encode_chunked(
                    request,
                    destination,
                    encode,
                    artifact_cache.as_ref(),
                    control,
                    &mut source,
                )?
            } else {
                (
                    encode_rgba_frames(
                        request.width,
                        request.height,
                        request.fps,
                        1,
                        request.frames,
                        destination,
                        encode,
                        &mut source,
                    )?,
                    0,
                    0,
                )
            };
        if let Some(cache) = &artifact_cache {
            cache.store(destination)?;
        }
        store_raw_artifact_alias(raw_alias_cache, artifact_cache.as_ref(), destination)?;
        let (cache_hits, cache_misses) = checkpoints.counts();
        let diagnostics_evaluated = document.is_some();
        let structured_diagnostics = document
            .as_ref()
            .map(ScriptedWebDocument::structured_diagnostics)
            .unwrap_or_default();
        let webgl_adapter_diagnostics = document
            .as_ref()
            .map(ScriptedWebDocument::webgl_adapter_diagnostics)
            .unwrap_or_default();
        return Ok(WebVideoReport {
            encode: encoded,
            cache_hits,
            cache_misses,
            artifact_cache_hit: false,
            segments_reused,
            segments_created,
            structured_diagnostics,
            diagnostics_evaluated,
            webgl_adapter_diagnostics,
        });
    }

    let worker_count = usize::try_from(request.workers)
        .map_err(|_| EncodeError::FrameSource("worker count is too large".to_owned()))?;
    let worker_diagnostics = Arc::new(Mutex::new(Vec::<WebDiagnostic>::new()));
    let worker_webgl_adapter = Arc::new(Mutex::new(WebGlAdapterDiagnostics::default()));
    let worker_diagnostics_evaluated = Arc::new(AtomicBool::new(false));
    let (encoded, segments_reused, segments_created) =
        std::thread::scope(|scope| -> Result<_, EncodeError> {
            let capacity = worker_count.saturating_mul(2).max(1);
            let (sender, receiver) = mpsc::sync_channel(capacity);
            let ffmpeg = encode.ffmpeg.clone();
            for worker in 0..worker_count {
                let sender = sender.clone();
                let source = request.source;
                let checkpoints = Arc::clone(&checkpoints);
                let ffmpeg = ffmpeg.clone();
                let worker_diagnostics = Arc::clone(&worker_diagnostics);
                let worker_webgl_adapter = Arc::clone(&worker_webgl_adapter);
                let worker_diagnostics_evaluated = Arc::clone(&worker_diagnostics_evaluated);
                scope.spawn(move || {
                    let mut document = None;
                    let request = WebVideoRequest { source, ..request };
                    for index in
                        (worker..usize::try_from(request.frames).unwrap_or(0)).step_by(worker_count)
                    {
                        let Ok(index) = u32::try_from(index) else {
                            return;
                        };
                        match render_or_load(
                            &mut document,
                            index,
                            request,
                            &checkpoints,
                            &ffmpeg,
                            control,
                        ) {
                            Ok(frame) => {
                                if sender.send(WorkerEvent::Frame(index, frame)).is_err() {
                                    return;
                                }
                            }
                            Err(error) => {
                                let _ = sender.send(if matches!(error, EncodeError::Cancelled) {
                                    WorkerEvent::Cancelled
                                } else {
                                    WorkerEvent::Error(error.to_string())
                                });
                                return;
                            }
                        }
                    }
                    record_document_diagnostics(
                        document.as_ref(),
                        &worker_diagnostics,
                        &worker_webgl_adapter,
                        &worker_diagnostics_evaluated,
                    );
                });
            }
            drop(sender);
            let (encoded, segments_reused, segments_created) = encode_ordered_frames(
                request,
                destination,
                encode,
                &receiver,
                artifact_cache.as_ref(),
                control,
            )?;
            if let Some(cache) = &artifact_cache {
                cache.store(destination)?;
            }
            store_raw_artifact_alias(raw_alias_cache, artifact_cache.as_ref(), destination)?;
            Ok((encoded, segments_reused, segments_created))
        })?;
    let (cache_hits, cache_misses) = checkpoints.counts();
    let structured_diagnostics = worker_diagnostics
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let webgl_adapter_diagnostics = worker_webgl_adapter
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    Ok(WebVideoReport {
        encode: encoded,
        cache_hits,
        cache_misses,
        artifact_cache_hit: false,
        segments_reused,
        segments_created,
        structured_diagnostics,
        diagnostics_evaluated: worker_diagnostics_evaluated.load(Ordering::Relaxed),
        webgl_adapter_diagnostics,
    })
}

/// Starts page workers before audio rendering so independent video sampling and
/// Web Audio graph evaluation occupy the same pre-encode interval. Producers block on a
/// bounded channel until `FFmpeg` is ready, so read-ahead memory stays bounded.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn encode_uncached_with_audio_overlap(
    request: WebVideoRequest<'_>,
    destination: &Path,
    encode: &EncodeOptions,
    checkpoints: &Arc<FrameCheckpoints>,
    runtime_audio_frames: &[Vec<(i64, String)>],
    web_audio: &crate::webaudio::WebAudioGraph,
    control: &RunControl<'_>,
) -> Result<WebVideoReport, EncodeError> {
    let worker_count = usize::try_from(request.workers)
        .map_err(|_| EncodeError::FrameSource("worker count is too large".to_owned()))?;
    let frame_bytes = usize::try_from(request.width)
        .ok()
        .and_then(|width| {
            usize::try_from(request.height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|pixels| pixels.checked_mul(4))
        .unwrap_or(usize::MAX);
    // At most 32 MiB of additional frame read-ahead is retained. The existing two-frame
    // per-worker allowance remains the lower bound for large canvases.
    let budget_frames = (32 * 1024 * 1024_usize)
        .checked_div(frame_bytes.max(1))
        .unwrap_or(1)
        .clamp(1, 64);
    let capacity = worker_count.saturating_mul(2).max(budget_frames).max(1);
    let worker_diagnostics = Arc::new(Mutex::new(Vec::<WebDiagnostic>::new()));
    let worker_webgl_adapter = Arc::new(Mutex::new(WebGlAdapterDiagnostics::default()));
    let worker_diagnostics_evaluated = Arc::new(AtomicBool::new(false));
    let encoded = std::thread::scope(|scope| -> Result<_, EncodeError> {
        let (sender, receiver) = mpsc::sync_channel(capacity);
        let ffmpeg = encode.ffmpeg.clone();
        for worker in 0..worker_count {
            let sender = sender.clone();
            let source = request.source;
            let checkpoints = Arc::clone(checkpoints);
            let ffmpeg = ffmpeg.clone();
            let worker_diagnostics = Arc::clone(&worker_diagnostics);
            let worker_webgl_adapter = Arc::clone(&worker_webgl_adapter);
            let worker_diagnostics_evaluated = Arc::clone(&worker_diagnostics_evaluated);
            scope.spawn(move || {
                let mut document = None;
                let request = WebVideoRequest { source, ..request };
                for index in
                    (worker..usize::try_from(request.frames).unwrap_or(0)).step_by(worker_count)
                {
                    let Ok(index) = u32::try_from(index) else {
                        return;
                    };
                    match render_or_load(
                        &mut document,
                        index,
                        request,
                        &checkpoints,
                        &ffmpeg,
                        control,
                    ) {
                        Ok(frame) => {
                            if sender.send(WorkerEvent::Frame(index, frame)).is_err() {
                                return;
                            }
                        }
                        Err(error) => {
                            let _ = sender.send(if matches!(error, EncodeError::Cancelled) {
                                WorkerEvent::Cancelled
                            } else {
                                WorkerEvent::Error(error.to_string())
                            });
                            return;
                        }
                    }
                }
                record_document_diagnostics(
                    document.as_ref(),
                    &worker_diagnostics,
                    &worker_webgl_adapter,
                    &worker_diagnostics_evaluated,
                );
            });
        }
        drop(sender);
        control.set_phase("preparing_audio");
        control.check_cancel()?;
        let prepared = crate::audio::PreparedAudio::new(
            request,
            runtime_audio_frames,
            web_audio,
            encode,
            destination,
        )?;
        control.check_cancel()?;
        let (encoded, _, _) = encode_ordered_frames(
            request,
            destination,
            &prepared.options,
            &receiver,
            None,
            control,
        )?;
        Ok(encoded)
    })?;
    let structured_diagnostics = worker_diagnostics
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let webgl_adapter_diagnostics = worker_webgl_adapter
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    Ok(WebVideoReport {
        encode: encoded,
        cache_hits: 0,
        cache_misses: 0,
        artifact_cache_hit: false,
        segments_reused: 0,
        segments_created: 0,
        structured_diagnostics,
        diagnostics_evaluated: worker_diagnostics_evaluated.load(Ordering::Relaxed),
        webgl_adapter_diagnostics,
    })
}

fn record_document_diagnostics(
    document: Option<&ScriptedWebDocument>,
    diagnostics: &Mutex<Vec<WebDiagnostic>>,
    webgl_adapter: &Mutex<WebGlAdapterDiagnostics>,
    evaluated: &AtomicBool,
) {
    let Some(document) = document else {
        return;
    };
    evaluated.store(true, Ordering::Relaxed);
    let mut collected = diagnostics
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for diagnostic in document.structured_diagnostics() {
        if !collected.contains(&diagnostic) {
            collected.push(diagnostic);
        }
    }
    drop(collected);
    let snapshot = document.webgl_adapter_diagnostics();
    webgl_adapter
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .merge(&snapshot);
}

fn render_or_load(
    document: &mut Option<ScriptedWebDocument>,
    index: u32,
    request: WebVideoRequest<'_>,
    checkpoints: &FrameCheckpoints,
    ffmpeg: &Path,
    control: &RunControl<'_>,
) -> Result<Vec<u8>, EncodeError> {
    control.check_cancel()?;
    if let Some(frame) = checkpoints.load(index, request.width, request.height)? {
        checkpoints.hits.fetch_add(1, Ordering::Relaxed);
        control.advance(1, "rendering");
        return Ok(frame);
    }
    if checkpoints.cache.is_some() {
        checkpoints.misses.fetch_add(1, Ordering::Relaxed);
    }
    if document.is_none() {
        *document = Some(open_scripted_document(request, ffmpeg)?);
    }
    let frame = render_frame(
        document.as_mut().expect("initialized document"),
        index,
        request.fps,
    )?;
    checkpoints.store(index, request.width, request.height, &frame)?;
    control.advance(1, "rendering");
    Ok(frame)
}

fn store_raw_artifact_alias(
    raw: Option<&ArtifactCache>,
    actual: Option<&ArtifactCache>,
    destination: &Path,
) -> Result<(), EncodeError> {
    if let (Some(raw), Some(actual)) = (raw, actual)
        && raw.key != actual.key
    {
        raw.store(destination)?;
    }
    Ok(())
}

fn open_scripted_document(
    request: WebVideoRequest<'_>,
    ffmpeg: &Path,
) -> Result<ScriptedWebDocument, EncodeError> {
    ScriptedWebDocument::new_with_base_dir_and_ffmpeg(
        request.source,
        WebRenderOptions {
            width: request.width,
            height: request.height,
        },
        request.base_dir,
        ffmpeg,
    )
    .map_err(|error| EncodeError::FrameSource(error.to_string()))
}

fn render_frame(
    document: &mut ScriptedWebDocument,
    index: u32,
    fps: u32,
) -> Result<Vec<u8>, EncodeError> {
    let seconds = f64::from(index) / f64::from(fps);
    document
        .sample_at_time(seconds)
        .map(WebFrame::into_pixels)
        .map_err(|error| EncodeError::FrameSource(error.to_string()))
}

fn encode_ordered_frames(
    request: WebVideoRequest<'_>,
    destination: &Path,
    encode: &EncodeOptions,
    receiver: &Receiver<WorkerEvent>,
    artifact_cache: Option<&ArtifactCache>,
    control: &RunControl<'_>,
) -> Result<(EncodeReport, u32, u32), EncodeError> {
    let mut pending = BTreeMap::<u32, Vec<u8>>::new();
    let mut source = |index| {
        control.check_cancel()?;
        loop {
            if let Some(frame) = pending.remove(&index) {
                return Ok(frame);
            }
            match receiver.recv() {
                Ok(WorkerEvent::Frame(frame_index, frame)) => {
                    pending.insert(frame_index, frame);
                }
                Ok(WorkerEvent::Error(error)) => return Err(EncodeError::FrameSource(error)),
                Ok(WorkerEvent::Cancelled) => return Err(EncodeError::Cancelled),
                Err(_) => {
                    return Err(EncodeError::FrameSource(format!(
                        "page workers ended before frame {index}"
                    )));
                }
            }
        }
    };
    if request.chunk_frames.is_some() && artifact_cache.is_some() {
        encode_chunked(
            request,
            destination,
            encode,
            artifact_cache,
            control,
            &mut source,
        )
    } else {
        Ok((
            encode_rgba_frames(
                request.width,
                request.height,
                request.fps,
                1,
                request.frames,
                destination,
                encode,
                &mut source,
            )?,
            0,
            0,
        ))
    }
}

fn encode_chunked<F>(
    request: WebVideoRequest<'_>,
    destination: &Path,
    encode: &EncodeOptions,
    artifact_cache: Option<&ArtifactCache>,
    control: &RunControl<'_>,
    frame_source: &mut F,
) -> Result<(EncodeReport, u32, u32), EncodeError>
where
    F: FnMut(u32) -> Result<Vec<u8>, EncodeError>,
{
    let artifact = artifact_cache.ok_or_else(|| {
        EncodeError::FrameSource("chunked encoding requires cache_dir".to_owned())
    })?;
    let chunk_size = request
        .chunk_frames
        .ok_or_else(|| EncodeError::FrameSource("missing chunk_frames".to_owned()))?;
    let root = artifact.root.join("segments-v1").join(&artifact.key);
    fs::create_dir_all(&root).map_err(|error| {
        EncodeError::FrameSource(format!("cannot create segment cache: {error}"))
    })?;
    let segment_encode = EncodeOptions {
        audio: None,
        ..encode.clone()
    };
    let started = Instant::now();
    let mut segments = Vec::new();
    let mut reused = 0_u32;
    let mut created = 0_u32;
    let mut start = 0_u32;
    while start < request.frames {
        control.check_cancel()?;
        control.set_phase("encoding");
        let count = chunk_size.min(request.frames - start);
        let name = format!("{start:08}-{count:08}.mp4");
        let path = root.join(&name);
        let digest = root.join(format!("{start:08}-{count:08}.sha256"));
        if verified_artifact(&path, &digest) {
            reused = reused.saturating_add(1);
        } else {
            let global_start = start;
            let mut local_source = |local| frame_source(global_start + local);
            encode_rgba_frames(
                request.width,
                request.height,
                request.fps,
                1,
                count,
                &path,
                &segment_encode,
                &mut local_source,
            )?;
            write_digest(&path, &digest)?;
            created = created.saturating_add(1);
        }
        segments.push(name);
        start += count;
    }
    control.check_cancel()?;
    control.set_phase("assembling");
    assemble_segments(&root, &segments, destination, encode)?;
    let bytes = fs::metadata(destination)
        .map_err(|error| EncodeError::FrameSource(error.to_string()))?
        .len();
    Ok((
        EncodeReport {
            frames: request.frames,
            bytes,
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        },
        reused,
        created,
    ))
}

fn verified_artifact(artifact: &Path, digest: &Path) -> bool {
    let Ok(expected) = fs::read_to_string(digest) else {
        return false;
    };
    let Ok(actual) = file_sha256(artifact) else {
        return false;
    };
    let mut header = [0_u8; 8];
    File::open(artifact)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && &header[4..8] == b"ftyp"
        && hex_digest(&actual) == expected.trim()
}

fn write_digest(artifact: &Path, digest_path: &Path) -> Result<(), EncodeError> {
    let digest = file_sha256(artifact)
        .map_err(|error| EncodeError::FrameSource(format!("cannot hash artifact: {error}")))?;
    let temporary = digest_path.with_extension(format!("tmp-{}", std::process::id()));
    fs::write(&temporary, hex_digest(&digest))
        .map_err(|error| EncodeError::FrameSource(error.to_string()))?;
    let _ = fs::remove_file(digest_path);
    fs::rename(&temporary, digest_path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        EncodeError::FrameSource(error.to_string())
    })
}

fn assemble_segments(
    root: &Path,
    segments: &[String],
    destination: &Path,
    encode: &EncodeOptions,
) -> Result<(), EncodeError> {
    let list = root.join("concat.txt");
    let mut contents = String::new();
    for segment in segments {
        let absolute = fs::canonicalize(root.join(segment)).map_err(|error| {
            EncodeError::FrameSource(format!("cannot resolve segment: {error}"))
        })?;
        let normalized = absolute.to_string_lossy().replace('\\', "/");
        contents.push_str("file '");
        contents.push_str(&normalized.replace('\'', "'\\''"));
        contents.push_str("'\n");
    }
    fs::write(&list, contents).map_err(|error| EncodeError::FrameSource(error.to_string()))?;
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = parent.join(format!(".rw-concat-{}-{nonce}.mp4", std::process::id()));
    let video_only = encode
        .audio
        .as_ref()
        .map(|_| parent.join(format!(".rw-video-{}-{nonce}.mp4", std::process::id())));
    let concat_output = video_only.as_ref().unwrap_or(&temporary);
    let mut command = Command::new(&encode.ffmpeg);
    command
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(["-f", "concat", "-safe", "0", "-i"])
        .arg(&list)
        .args([
            "-c:v",
            "copy",
            "-an",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ])
        .arg(concat_output);
    run_ffmpeg(command, &encode.ffmpeg)?;
    if let (Some(audio), Some(video)) = (&encode.audio, &video_only) {
        let mut mux = Command::new(&encode.ffmpeg);
        mux.args(["-hide_banner", "-loglevel", "error", "-y"])
            .arg("-i")
            .arg(video)
            .arg("-i")
            .arg(audio)
            .args([
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-c:v",
                "copy",
                "-c:a",
                "aac",
                "-shortest",
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
            ])
            .arg(&temporary);
        if let Err(error) = run_ffmpeg(mux, &encode.ffmpeg) {
            let _ = fs::remove_file(video);
            return Err(error);
        }
        let _ = fs::remove_file(video);
    }
    publish_file(destination, &temporary)?;
    let _ = fs::remove_file(temporary);
    let _ = fs::remove_file(list);
    Ok(())
}

fn run_ffmpeg(mut command: Command, program: &Path) -> Result<(), EncodeError> {
    let output = command.output().map_err(|source| EncodeError::Spawn {
        program: program.to_owned(),
        source,
    })?;
    if !output.status.success() {
        return Err(EncodeError::FfmpegFailed {
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn artifact_pruning_keeps_protected_entry_and_removes_sidecars() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "renderweave-artifact-prune-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        for (index, key) in ["a", "b", "c", "d"].into_iter().enumerate() {
            let mp4 = root.join(format!("{key}.mp4"));
            fs::write(&mp4, [u8::try_from(index).unwrap(); 10]).unwrap();
            fs::write(root.join(format!("{key}.sha256")), key).unwrap();
            let file = fs::File::options().write(true).open(&mp4).unwrap();
            file.set_times(
                fs::FileTimes::new()
                    .set_modified(UNIX_EPOCH + Duration::from_secs(100 + index as u64)),
            )
            .unwrap();
        }
        let removed = prune_artifact_directory(
            &root,
            ArtifactCacheLimits {
                max_entries: 2,
                max_bytes: 0,
            },
            "a",
        )
        .unwrap();
        assert_eq!(removed, 2);
        assert!(root.join("a.mp4").exists());
        assert!(!root.join("b.mp4").exists());
        assert!(!root.join("b.sha256").exists());
        assert!(!root.join("c.mp4").exists());
        assert!(root.join("d.mp4").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn dependency_digest_tracks_modules_media_and_audio_scripts() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "renderweave-dependency-hash-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("dep.mjs"),
            "import './leaf.js';\nexport const a = 1;",
        )
        .unwrap();
        fs::write(root.join("leaf.js"), "export const leaf = 1;").unwrap();
        fs::write(root.join("image.bin"), [1_u8, 2, 3]).unwrap();
        fs::write(root.join("clip.bin"), [4_u8, 5, 6]).unwrap();
        fs::write(root.join("poster.bin"), [7_u8, 8, 9]).unwrap();
        fs::write(root.join("dynamic.mp4"), [10_u8, 11, 12]).unwrap();
        fs::write(root.join("fallback.mp4"), [13_u8, 14, 15]).unwrap();
        fs::write(root.join("voice.wav"), [40_u8, 41, 42]).unwrap();
        fs::write(root.join("bed.wav"), [43_u8, 44, 45]).unwrap();
        fs::write(root.join("dynamic.mp3"), [46_u8, 47, 48]).unwrap();
        fs::write(root.join("runtime.js"), "const bed='bed.wav';").unwrap();
        fs::write(
            root.join("main.css"),
            "@import 'nested.css'; .hero { background: url(background.bin); }",
        )
        .unwrap();
        fs::write(
            root.join("nested.css"),
            "@font-face { font-family: Test; src: url(font.bin); }",
        )
        .unwrap();
        fs::write(root.join("background.bin"), [20_u8, 21, 22]).unwrap();
        fs::write(root.join("font.bin"), [23_u8, 24, 25]).unwrap();
        fs::write(root.join("inline.png"), [26_u8, 27, 28]).unwrap();
        fs::write(root.join("density.png"), [30_u8, 31, 32]).unwrap();
        fs::write(root.join("picture.png"), [33_u8, 34, 35]).unwrap();
        let source = r#"<link rel="stylesheet" href="main.css"><style>.inline { background-image: url('inline.png'); }</style><script type="module">import './dep.mjs';</script><script src="runtime.js"></script><img src="image.bin" srcset="density.png 1x, density.png 2x"><picture><source srcset="picture.png"></picture><video src="clip.bin" poster="poster.bin"><source src="fallback.mp4"></video><audio src="voice.wav"></audio><script>const nextMedia='dynamic.mp4'; const nextAudio='dynamic.mp3';</script>"#;
        let digest = || {
            let mut hasher = Sha256::new();
            let _ = hash_page_dependencies(source, Some(&root), &mut hasher);
            hasher.finalize()
        };
        let original = digest();
        fs::write(root.join("leaf.js"), "export const leaf = 2;").unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("leaf.js"), "export const leaf = 1;").unwrap();
        assert_eq!(original, digest());
        fs::write(root.join("image.bin"), [1_u8, 2, 4]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("image.bin"), [1_u8, 2, 3]).unwrap();
        fs::write(root.join("clip.bin"), [4_u8, 5, 7]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("clip.bin"), [4_u8, 5, 6]).unwrap();
        fs::write(root.join("poster.bin"), [7_u8, 8, 10]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("poster.bin"), [7_u8, 8, 9]).unwrap();
        fs::write(root.join("dynamic.mp4"), [10_u8, 11, 13]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("dynamic.mp4"), [10_u8, 11, 12]).unwrap();
        fs::write(root.join("fallback.mp4"), [13_u8, 14, 16]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("fallback.mp4"), [13_u8, 14, 15]).unwrap();
        fs::write(
            root.join("nested.css"),
            "@font-face { font-family: Test; src: url(font.bin); color: red; }",
        )
        .unwrap();
        assert_ne!(original, digest());
        fs::write(
            root.join("nested.css"),
            "@font-face { font-family: Test; src: url(font.bin); }",
        )
        .unwrap();
        fs::write(root.join("font.bin"), [23_u8, 24, 26]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("font.bin"), [23_u8, 24, 25]).unwrap();
        fs::write(root.join("background.bin"), [20_u8, 21, 23]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("background.bin"), [20_u8, 21, 22]).unwrap();
        fs::write(root.join("inline.png"), [26_u8, 27, 29]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("inline.png"), [26_u8, 27, 28]).unwrap();
        fs::write(root.join("density.png"), [30_u8, 31, 33]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("density.png"), [30_u8, 31, 32]).unwrap();
        fs::write(root.join("picture.png"), [33_u8, 34, 36]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("picture.png"), [33_u8, 34, 35]).unwrap();
        fs::write(root.join("voice.wav"), [40_u8, 41, 43]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("voice.wav"), [40_u8, 41, 42]).unwrap();
        fs::write(root.join("bed.wav"), [43_u8, 44, 46]).unwrap();
        assert_ne!(original, digest());
        fs::write(root.join("bed.wav"), [43_u8, 44, 45]).unwrap();
        fs::write(root.join("dynamic.mp3"), [46_u8, 47, 49]).unwrap();
        assert_ne!(original, digest());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn dependency_digest_tracks_package_import_map_targets() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "renderweave-package-map-hash-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("scoped")).unwrap();
        fs::create_dir_all(root.join("package")).unwrap();
        for (path, source) in [
            ("mapped-global.mjs", "export const mapped = 'global';"),
            ("scoped/mapped.mjs", "export const mapped = 'scoped';"),
            (
                "scoped/use.mjs",
                "import '#entry'; export const used = true;",
            ),
            ("package/value.mjs", "export const value = 42;"),
        ] {
            fs::write(root.join(path), source).unwrap();
        }
        let source = r##"<script type="importmap">{"imports":{"#entry":"./mapped-global.mjs","#package/":"./package/"},"scopes":{"./scoped/":{"#entry":"./scoped/mapped.mjs"}}}</script><script type="module">import '#entry'; import './scoped/use.mjs'; import '#package/value.mjs';</script>"##;
        let digest = || {
            let mut hasher = Sha256::new();
            let _ = hash_page_dependencies(source, Some(&root), &mut hasher);
            hasher.finalize()
        };
        let original = digest();
        let mut probe = Sha256::new();
        let dependencies = hash_page_dependencies(source, Some(&root), &mut probe);
        for mapped in [
            "mapped-global.mjs",
            "scoped/mapped.mjs",
            "package/value.mjs",
        ] {
            assert!(
                dependencies.contains(&fs::canonicalize(root.join(mapped)).unwrap()),
                "missing mapped dependency {mapped}: {dependencies:?}"
            );
        }
        for (path, replacement, original_source) in [
            (
                "mapped-global.mjs",
                "export const mapped = 'changed';",
                "export const mapped = 'global';",
            ),
            (
                "scoped/mapped.mjs",
                "export const mapped = 'changed';",
                "export const mapped = 'scoped';",
            ),
            (
                "package/value.mjs",
                "export const value = 43;",
                "export const value = 42;",
            ),
        ] {
            fs::write(root.join(path), replacement).unwrap();
            assert_ne!(original, digest(), "{path} must invalidate the digest");
            fs::write(root.join(path), original_source).unwrap();
            assert_eq!(original, digest(), "{path} restoration must be stable");
        }
        let _ = fs::remove_dir_all(root);
    }
}
