#![allow(missing_docs)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use renderweave_cache::{CacheStatus, FrameCache, RenderSummary, RgbaCache, RgbaCacheLimits};
use renderweave_ir::{
    Canvas, Easing, FrameRate, Node, OpacityTrack, Rect, Scene, TimeUs, TranslateTrack,
};
use renderweave_render::{RgbaFrame, render_frame};

struct TempDirectory(PathBuf);

impl TempDirectory {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "renderweave-cache-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn node() -> Node {
    Node {
        id: "title".to_owned(),
        rect: Rect {
            x: 2.0,
            y: 2.0,
            width: 8.0,
            height: 4.0,
        },
        fill: [255, 80, 20, 255],
        opacity: 1.0,
        translate: None,
        opacity_track: None,
        text: None,
    }
}

fn scene(nodes: Vec<Node>) -> Scene {
    Scene {
        schema_version: 1,
        canvas: Canvas {
            width: 12,
            height: 8,
            background: [8, 12, 24, 255],
        },
        rate: FrameRate::new(10, 1).unwrap(),
        duration: TimeUs(1_000_000),
        nodes,
    }
}

fn render(cache: &FrameCache, scene: &Scene) -> (RenderSummary, Vec<(CacheStatus, RgbaFrame)>) {
    let mut frames = Vec::new();
    let summary = cache
        .render_program(scene, |_, frame, status| {
            frames.push((status, frame.clone()));
        })
        .unwrap();
    (summary, frames)
}

fn count_files(root: &Path) -> usize {
    let mut count = 0;
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            count += count_files(&path);
        } else {
            count += 1;
        }
    }
    count
}

#[test]
fn generic_rgba_cache_verifies_corruption_and_repairs_atomically() {
    let temp = TempDirectory::new("rgba-generic");
    let cache = RgbaCache::open(&temp.0).unwrap();
    let key = "ab".repeat(32);
    let pixels = [1_u8, 2, 3, 255].repeat(4);
    assert_eq!(cache.get(&key, 2, 2).unwrap(), None);
    cache.put(&key, 2, 2, &pixels).unwrap();
    assert_eq!(cache.get(&key, 2, 2).unwrap(), Some(pixels.clone()));
    assert_eq!(cache.get(&key, 3, 2).unwrap(), None);
    let entry = find_rwf(&temp.0).into_iter().next().unwrap();
    let mut corrupt = fs::read(&entry).unwrap();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xFF;
    fs::write(&entry, corrupt).unwrap();
    assert_eq!(cache.get(&key, 2, 2).unwrap(), None);
    cache.put(&key, 2, 2, &pixels).unwrap();
    assert_eq!(cache.get(&key, 2, 2).unwrap(), Some(pixels));
    assert!(cache.get("../escape", 2, 2).is_err());
}

#[test]
fn generic_rgba_cache_evicts_least_recently_used_entries() {
    let temp = TempDirectory::new("rgba-lru");
    let cache = RgbaCache::open_with_limits(
        &temp.0,
        RgbaCacheLimits {
            max_entries: 2,
            max_bytes: 0,
        },
    )
    .unwrap();
    let pixels = [9_u8, 8, 7, 255].repeat(4);
    let key = |byte: u8| format!("{byte:02x}").repeat(32);
    cache.put(&key(0x11), 2, 2, &pixels).unwrap();
    cache.put(&key(0x22), 2, 2, &pixels).unwrap();
    cache.put(&key(0x33), 2, 2, &pixels).unwrap();
    assert_eq!(cache.get(&key(0x11), 2, 2).unwrap(), None);
    assert!(cache.get(&key(0x22), 2, 2).unwrap().is_some());
    cache.put(&key(0x44), 2, 2, &pixels).unwrap();
    assert!(cache.get(&key(0x22), 2, 2).unwrap().is_some());
    assert_eq!(cache.get(&key(0x33), 2, 2).unwrap(), None);
    assert!(cache.get(&key(0x44), 2, 2).unwrap().is_some());
    assert_eq!(count_files(&temp.0), 2);
}

#[test]
fn cold_render_writes_frames_and_warm_render_hits_all_of_them() {
    let temp = TempDirectory::new("warm");
    let cache = FrameCache::open(&temp.0).unwrap();
    let mut moving = node();
    moving.translate = Some(TranslateTrack {
        from: [0.0, 0.0],
        to: [11.0, 0.0],
        start: TimeUs(0),
        end: TimeUs(1_000_000),
        easing: Easing::Linear,
    });
    let scene = scene(vec![moving]);

    let (cold, cold_frames) = render(&cache, &scene);
    assert_eq!(
        cold,
        RenderSummary {
            total: 10,
            hits: 0,
            misses: 10
        }
    );
    assert_eq!(count_files(&temp.0), 10);
    let raw_bytes = 12u64 * 8 * 4;
    for entry in find_rwf(&temp.0) {
        assert!(
            fs::metadata(entry).unwrap().len() < raw_bytes,
            "flat frames should be stored in a compressed representation"
        );
    }
    assert!(
        cold_frames
            .iter()
            .all(|(status, _)| *status == CacheStatus::Miss)
    );

    let (warm, warm_frames) = render(&cache, &scene);
    assert_eq!(
        warm,
        RenderSummary {
            total: 10,
            hits: 10,
            misses: 0
        }
    );
    assert!(
        warm_frames
            .iter()
            .all(|(status, _)| *status == CacheStatus::Hit)
    );
    for index in 0..10 {
        assert_eq!(cold_frames[index].1, warm_frames[index].1);
        assert_eq!(
            warm_frames[index].1,
            render_frame(&scene, u32::try_from(index).unwrap()).unwrap()
        );
    }
}

#[test]
fn an_edit_reuses_the_visually_unchanged_prefix() {
    let temp = TempDirectory::new("incremental");
    let cache = FrameCache::open(&temp.0).unwrap();
    let previous = scene(vec![node()]);
    let mut animated = node();
    animated.opacity_track = Some(OpacityTrack {
        from: 1.0,
        to: 0.25,
        start: TimeUs(500_000),
        end: TimeUs(1_000_000),
        easing: Easing::Linear,
    });
    let next = scene(vec![animated]);

    assert_eq!(render(&cache, &previous).0.misses, 1);
    let (summary, frames) = render(&cache, &next);
    assert_eq!(
        summary,
        RenderSummary {
            total: 10,
            hits: 6,
            misses: 4
        }
    );
    let statuses: Vec<_> = frames.iter().map(|(status, _)| *status).collect();
    assert_eq!(&statuses[..6], &[CacheStatus::Hit; 6]);
    assert_eq!(&statuses[6..], &[CacheStatus::Miss; 4]);
}

#[test]
fn corrupt_frames_are_recomputed_and_repaired() {
    let temp = TempDirectory::new("corrupt");
    let cache = FrameCache::open(&temp.0).unwrap();
    let scene = scene(vec![node()]);
    let expected = render_frame(&scene, 0).unwrap();
    assert_eq!(render(&cache, &scene).0.misses, 1);

    let cached = find_rwf(&temp.0).into_iter().next().unwrap();
    let mut bytes = fs::read(&cached).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    fs::write(&cached, bytes).unwrap();

    let reopened = FrameCache::open(&temp.0).unwrap();
    let mut repaired = None;
    reopened
        .render_program(&scene, |index, frame, status| {
            if index == 0 {
                repaired = Some((frame.clone(), status));
            }
        })
        .unwrap();
    let (repaired_frame, repaired_status) = repaired.unwrap();
    assert_eq!(repaired_status, CacheStatus::Miss);
    assert_eq!(repaired_frame, expected);

    let (summary, _) = render(&reopened, &scene);
    assert_eq!(summary.hits, 10);
}

fn find_rwf(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(find_rwf(&path));
        } else if path.extension().and_then(|value| value.to_str()) == Some("rwf") {
            found.push(path);
        }
    }
    found
}
