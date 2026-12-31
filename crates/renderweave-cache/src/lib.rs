//! Content-addressed frame cache.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use renderweave_ir::{Scene, SceneError};
use renderweave_render::{RENDERER_ABI, RenderError, RgbaFrame, render_frame};
use sha2::{Digest, Sha256};
use thiserror::Error;

const MAGIC: &[u8; 8] = b"RWFRAME2";
const HEADER_BYTES: usize = 8 + 4 + 4 + 32 + 4;
const MAX_CACHED_FRAME_BYTES: usize = 512 * 1024 * 1024;
const MAX_MEMORY_CACHE_BYTES: usize = 256 * 1024 * 1024;
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// Whether a requested frame was loaded or computed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CacheStatus {
    /// A verified cached frame was reused.
    Hit,
    /// The frame was rendered and stored.
    Miss,
}

/// Deterministic counts for a cached program render.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenderSummary {
    /// Frames scheduled by the scene.
    pub total: u32,
    /// Frames loaded from verified cache entries.
    pub hits: u32,
    /// Frames recomputed because no valid entry existed.
    pub misses: u32,
}

/// Cache I/O, validation or render failure.
#[derive(Debug, Error)]
pub enum CacheError {
    /// A filesystem operation failed.
    #[error("{action} at {path}: {source}")]
    Io {
        /// Operation being attempted.
        action: &'static str,
        /// Path involved in the operation.
        path: PathBuf,
        /// Underlying operating-system error.
        #[source]
        source: std::io::Error,
    },
    /// The scene could not be sampled.
    #[error(transparent)]
    Scene(#[from] SceneError),
    /// The reference renderer failed.
    #[error(transparent)]
    Render(#[from] RenderError),
}

/// Persistent cache partitioned by renderer ABI and sampled frame fingerprint.
#[derive(Clone, Debug)]
pub struct FrameCache {
    root: PathBuf,
    memory: Arc<Mutex<MemoryFrames>>,
}

#[derive(Debug, Default)]
struct MemoryFrames {
    frames: HashMap<String, RgbaFrame>,
    bytes: usize,
}

impl FrameCache {
    /// Opens or creates a cache directory for the current renderer ABI.
    pub fn open(root: &Path) -> Result<Self, CacheError> {
        let root = root.join(RENDERER_ABI);
        fs::create_dir_all(&root).map_err(|source| CacheError::Io {
            action: "create cache directory",
            path: root.clone(),
            source,
        })?;
        Ok(Self {
            root,
            memory: Arc::new(Mutex::new(MemoryFrames::default())),
        })
    }

    /// Renders every frame in order, reusing verified cache entries when available.
    ///
    /// `sink` receives each frame and whether it was a hit. A corrupt entry is treated
    /// as a miss and atomically replaced with a freshly rendered frame.
    pub fn render_program(
        &self,
        scene: &Scene,
        mut sink: impl FnMut(u32, &RgbaFrame, CacheStatus),
    ) -> Result<RenderSummary, CacheError> {
        let total = scene.frame_count();
        let mut hits = 0;
        for index in 0..total {
            let (frame, status) = self.frame(scene, index)?;
            if status == CacheStatus::Hit {
                hits += 1;
            }
            sink(index, &frame, status);
        }
        Ok(RenderSummary {
            total,
            hits,
            misses: total - hits,
        })
    }

    /// Resolves one frame from verified disk cache or renders and stores it.
    pub fn frame(&self, scene: &Scene, index: u32) -> Result<(RgbaFrame, CacheStatus), CacheError> {
        let fingerprint = scene.frame_fingerprint(index)?;
        if let Some(frame) = self
            .memory
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .frames
            .get(&fingerprint)
            .cloned()
        {
            return Ok((frame, CacheStatus::Hit));
        }
        let path = self.entry_path(&fingerprint);
        if let Some(frame) = read_frame(&path)? {
            self.remember(&fingerprint, &frame);
            return Ok((frame, CacheStatus::Hit));
        }
        let frame = render_frame(scene, index)?;
        write_frame(&path, &frame)?;
        self.remember(&fingerprint, &frame);
        Ok((frame, CacheStatus::Miss))
    }

    fn remember(&self, fingerprint: &str, frame: &RgbaFrame) {
        let frame_bytes = frame.pixels().len();
        let mut memory = self
            .memory
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if memory.frames.contains_key(fingerprint)
            || memory.bytes.saturating_add(frame_bytes) > MAX_MEMORY_CACHE_BYTES
        {
            return;
        }
        memory.frames.insert(fingerprint.to_owned(), frame.clone());
        memory.bytes += frame_bytes;
    }

    fn entry_path(&self, fingerprint: &str) -> PathBuf {
        self.root
            .join(&fingerprint[..2])
            .join(format!("{fingerprint}.rwf"))
    }
}

/// Persistent verified RGBA8 frame store addressed by caller-provided SHA-256 keys.
#[derive(Clone, Debug)]
pub struct RgbaCache {
    root: PathBuf,
    limits: RgbaCacheLimits,
    index: Arc<Mutex<RgbaCacheIndex>>,
}

/// Maximum retained entries and compressed bytes for one generic RGBA cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RgbaCacheLimits {
    /// Maximum files retained; zero disables the entry-count limit.
    pub max_entries: usize,
    /// Maximum compressed file bytes retained; zero disables the byte limit.
    pub max_bytes: u64,
}

impl Default for RgbaCacheLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_bytes: 8 * 1024 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Default)]
struct RgbaCacheIndex {
    entries: HashMap<PathBuf, (u64, u64)>,
    bytes: u64,
    clock: u64,
}

impl RgbaCache {
    /// Opens or creates a generic RGBA frame cache with default resource limits.
    pub fn open(root: &Path) -> Result<Self, CacheError> {
        Self::open_with_limits(root, RgbaCacheLimits::default())
    }

    /// Opens a cache, scans existing entries and enforces the supplied limits on writes.
    pub fn open_with_limits(root: &Path, limits: RgbaCacheLimits) -> Result<Self, CacheError> {
        fs::create_dir_all(root).map_err(|source| CacheError::Io {
            action: "create RGBA cache directory",
            path: root.to_owned(),
            source,
        })?;
        let mut index = RgbaCacheIndex::default();
        scan_cache_entries(root, &mut index)?;
        Ok(Self {
            root: root.to_owned(),
            limits,
            index: Arc::new(Mutex::new(index)),
        })
    }

    /// Loads one verified frame, returning `None` for misses or corrupt entries.
    pub fn get(
        &self,
        key: &str,
        expected_width: u32,
        expected_height: u32,
    ) -> Result<Option<Vec<u8>>, CacheError> {
        self.validate_key(key)?;
        let path = self.entry_path(key);
        let Some((width, height, pixels)) = read_pixels(&path)? else {
            return Ok(None);
        };
        let expected = usize::try_from(expected_width)
            .ok()
            .and_then(|width| {
                usize::try_from(expected_height)
                    .ok()
                    .and_then(|height| width.checked_mul(height))
            })
            .and_then(|pixels| pixels.checked_mul(4));
        if width == expected_width && height == expected_height && Some(pixels.len()) == expected {
            self.touch(&path);
            Ok(Some(pixels))
        } else {
            Ok(None)
        }
    }

    /// Atomically stores a complete RGBA8 frame under a 64-character lowercase hex key.
    pub fn put(&self, key: &str, width: u32, height: u32, pixels: &[u8]) -> Result<(), CacheError> {
        self.validate_key(key)?;
        let expected = usize::try_from(width)
            .ok()
            .and_then(|width| {
                usize::try_from(height)
                    .ok()
                    .and_then(|height| width.checked_mul(height))
            })
            .and_then(|pixels| pixels.checked_mul(4));
        if Some(pixels.len()) != expected {
            return Err(CacheError::Io {
                action: "validate cached frame",
                path: self.entry_path(key),
                source: std::io::Error::new(ErrorKind::InvalidInput, "RGBA frame length mismatch"),
            });
        }
        let path = self.entry_path(key);
        write_pixels(&path, width, height, pixels)?;
        self.remember_and_evict(&path);
        Ok(())
    }

    fn entry_path(&self, key: &str) -> PathBuf {
        self.root.join(&key[..2]).join(format!("{key}.rwf"))
    }

    fn validate_key(&self, key: &str) -> Result<(), CacheError> {
        if key.len() == 64 && key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Ok(());
        }
        Err(CacheError::Io {
            action: "validate RGBA cache key",
            path: self.root.clone(),
            source: std::io::Error::new(
                ErrorKind::InvalidInput,
                "key must be 64 hexadecimal characters",
            ),
        })
    }

    fn touch(&self, path: &Path) {
        let mut index = self
            .index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        index.clock = index.clock.wrapping_add(1);
        let clock = index.clock;
        if let Some((_, stamp)) = index.entries.get_mut(path) {
            *stamp = clock;
        }
    }

    fn remember_and_evict(&self, path: &Path) {
        let bytes = fs::metadata(path).map_or(0, |metadata| metadata.len());
        let mut index = self
            .index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        index.clock = index.clock.wrapping_add(1);
        let clock = index.clock;
        let previous_bytes = index.entries.get_mut(path).map(|(old_bytes, stamp)| {
            let previous = *old_bytes;
            *old_bytes = bytes;
            *stamp = clock;
            previous
        });
        if let Some(old_bytes) = previous_bytes {
            index.bytes = index.bytes.saturating_sub(old_bytes).saturating_add(bytes);
        } else {
            let stamp = clock;
            index.entries.insert(path.to_owned(), (bytes, stamp));
            index.bytes = index.bytes.saturating_add(bytes);
        }
        let mut victims = Vec::new();
        loop {
            let over_entries =
                self.limits.max_entries > 0 && index.entries.len() > self.limits.max_entries;
            let over_bytes = self.limits.max_bytes > 0 && index.bytes > self.limits.max_bytes;
            if !over_entries && !over_bytes {
                break;
            }
            let Some(oldest) = index
                .entries
                .iter()
                .min_by_key(|(_, (_, stamp))| *stamp)
                .map(|(path, _)| path.clone())
            else {
                break;
            };
            if let Some((bytes, _)) = index.entries.remove(&oldest) {
                index.bytes = index.bytes.saturating_sub(bytes);
                victims.push(oldest);
            }
        }
        drop(index);
        for victim in victims {
            let _ = fs::remove_file(victim);
        }
    }
}

fn scan_cache_entries(root: &Path, index: &mut RgbaCacheIndex) -> Result<(), CacheError> {
    for shard in fs::read_dir(root).map_err(|source| CacheError::Io {
        action: "scan RGBA cache",
        path: root.to_owned(),
        source,
    })? {
        let shard = shard.map_err(|source| CacheError::Io {
            action: "scan RGBA cache",
            path: root.to_owned(),
            source,
        })?;
        if !shard.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        for entry in fs::read_dir(shard.path()).map_err(|source| CacheError::Io {
            action: "scan RGBA cache shard",
            path: shard.path(),
            source,
        })? {
            let entry = entry.map_err(|source| CacheError::Io {
                action: "scan RGBA cache shard",
                path: shard.path(),
                source,
            })?;
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("rwf") {
                continue;
            }
            let bytes = entry.metadata().map_or(0, |metadata| metadata.len());
            index.clock = index.clock.wrapping_add(1);
            let stamp = index.clock;
            index.entries.insert(path, (bytes, stamp));
            index.bytes = index.bytes.saturating_add(bytes);
        }
    }
    Ok(())
}

fn read_pixels(path: &Path) -> Result<Option<(u32, u32, Vec<u8>)>, CacheError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(source) if source.kind() == ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(CacheError::Io {
                action: "read cached frame",
                path: path.to_owned(),
                source,
            });
        }
    };
    if bytes.len() < HEADER_BYTES || &bytes[..8] != MAGIC {
        return Ok(None);
    }
    let width = u32::from_le_bytes(bytes[8..12].try_into().expect("fixed header slice"));
    let height = u32::from_le_bytes(bytes[12..16].try_into().expect("fixed header slice"));
    let raw_size = u32::from_le_bytes(bytes[48..52].try_into().expect("fixed header slice"));
    let Some(expected_size) = usize::try_from(width)
        .ok()
        .and_then(|width| {
            usize::try_from(height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return Ok(None);
    };
    if expected_size > MAX_CACHED_FRAME_BYTES
        || usize::try_from(raw_size).ok() != Some(expected_size)
    {
        return Ok(None);
    }
    let mut pixels = Vec::new();
    if pixels.try_reserve_exact(expected_size).is_err() {
        return Ok(None);
    }
    pixels.resize(expected_size, 0);
    if lz4_flex::block::decompress_into(&bytes[HEADER_BYTES..], &mut pixels).is_err() {
        return Ok(None);
    }
    let expected = Sha256::digest(&pixels);
    if expected.as_slice() != &bytes[16..48] {
        return Ok(None);
    }
    Ok(Some((width, height, pixels)))
}

fn read_frame(path: &Path) -> Result<Option<RgbaFrame>, CacheError> {
    let Some((width, height, pixels)) = read_pixels(path)? else {
        return Ok(None);
    };
    match RgbaFrame::new(width, height, pixels) {
        Ok(frame) => Ok(Some(frame)),
        Err(RenderError::InvalidPixelLength { .. } | RenderError::AllocationOverflow) => Ok(None),
        Err(error) => Err(CacheError::Render(error)),
    }
}

fn write_pixels(path: &Path, width: u32, height: u32, pixels: &[u8]) -> Result<(), CacheError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| CacheError::Io {
            action: "create cache shard",
            path: parent.to_owned(),
            source,
        })?;
    }
    let unique = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_extension(format!("rwf.{}.{unique}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)
        .map_err(|source| CacheError::Io {
            action: "create temporary frame",
            path: temporary.clone(),
            source,
        })?;
    let result = (|| -> Result<(), std::io::Error> {
        file.write_all(MAGIC)?;
        file.write_all(&width.to_le_bytes())?;
        file.write_all(&height.to_le_bytes())?;
        file.write_all(&Sha256::digest(pixels))?;
        let raw_size = u32::try_from(pixels.len())
            .map_err(|error| std::io::Error::new(ErrorKind::InvalidData, error))?;
        let compressed = lz4_flex::block::compress(pixels);
        file.write_all(&raw_size.to_le_bytes())?;
        file.write_all(&compressed)?;
        file.flush()
    })();
    drop(file);
    if let Err(source) = result {
        let _ = fs::remove_file(&temporary);
        return Err(CacheError::Io {
            action: "write temporary frame",
            path: temporary,
            source,
        });
    }
    if path.exists() {
        fs::remove_file(path).map_err(|source| CacheError::Io {
            action: "replace corrupt frame",
            path: path.to_owned(),
            source,
        })?;
    }
    fs::rename(&temporary, path).map_err(|source| {
        let _ = fs::remove_file(&temporary);
        CacheError::Io {
            action: "publish cached frame",
            path: path.to_owned(),
            source,
        }
    })
}

fn write_frame(path: &Path, frame: &RgbaFrame) -> Result<(), CacheError> {
    write_pixels(path, frame.width(), frame.height(), frame.pixels())
}
