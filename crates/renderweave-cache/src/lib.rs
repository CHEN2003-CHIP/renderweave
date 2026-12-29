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

fn read_frame(path: &Path) -> Result<Option<RgbaFrame>, CacheError> {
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
    match RgbaFrame::new(width, height, pixels) {
        Ok(frame) => Ok(Some(frame)),
        Err(RenderError::InvalidPixelLength { .. } | RenderError::AllocationOverflow) => Ok(None),
        Err(error) => Err(CacheError::Render(error)),
    }
}

fn write_frame(path: &Path, frame: &RgbaFrame) -> Result<(), CacheError> {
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
        file.write_all(&frame.width().to_le_bytes())?;
        file.write_all(&frame.height().to_le_bytes())?;
        file.write_all(&Sha256::digest(frame.pixels()))?;
        let raw_size = u32::try_from(frame.pixels().len())
            .map_err(|error| std::io::Error::new(ErrorKind::InvalidData, error))?;
        let compressed = lz4_flex::block::compress(frame.pixels());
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
