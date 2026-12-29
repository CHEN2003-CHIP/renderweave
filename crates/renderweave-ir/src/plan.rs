use serde::{Deserialize, Serialize};

use crate::{Scene, SceneError};

/// Half-open range of frame indices.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct FrameRange {
    /// First affected frame.
    pub start: u32,
    /// Exclusive upper bound.
    pub end: u32,
}

/// Conservative frame-level invalidation plan for an edit.
///
/// A listed frame may produce different pixels after the edit. Spatial occlusion
/// can make individual frames pixel-identical even when their scene state differs.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DirtyPlan {
    /// Whether global program state invalidated every frame.
    pub all_frames: bool,
    /// Sorted, unique affected frame indices.
    pub frames: Vec<u32>,
    /// Maximal contiguous runs of `frames`.
    pub ranges: Vec<FrameRange>,
}

impl Scene {
    /// Computes frames whose sampled scene state differs from `previous`.
    pub fn plan_dirty(&self, previous: &Self) -> Result<DirtyPlan, SceneError> {
        self.validate()?;
        previous.validate()?;

        let frame_count = self.frame_count();
        let global_change = self.schema_version != previous.schema_version
            || self.canvas != previous.canvas
            || self.rate != previous.rate
            || self.duration != previous.duration;

        let frames: Vec<u32> = if global_change {
            (0..frame_count).collect()
        } else {
            (0..frame_count)
                .filter(|frame| {
                    self.sample_nodes_unchecked(*frame) != previous.sample_nodes_unchecked(*frame)
                })
                .collect()
        };
        let ranges = compress_ranges(&frames);
        Ok(DirtyPlan {
            all_frames: global_change,
            frames,
            ranges,
        })
    }
}

fn compress_ranges(frames: &[u32]) -> Vec<FrameRange> {
    let mut ranges = Vec::new();
    let mut iter = frames.iter().copied();
    let Some(first) = iter.next() else {
        return ranges;
    };
    let mut start = first;
    let mut end = first + 1;
    for frame in iter {
        if frame == end {
            end += 1;
        } else {
            ranges.push(FrameRange { start, end });
            start = frame;
            end = frame + 1;
        }
    }
    ranges.push(FrameRange { start, end });
    ranges
}
