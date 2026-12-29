use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::SceneError;

/// Integer microseconds used for every scene and animation timestamp.
#[derive(
    Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct TimeUs(pub u64);

impl TimeUs {
    /// Converts a finite, non-negative number of seconds into rounded microseconds.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn from_seconds(seconds: f64) -> Result<Self, SceneError> {
        if !seconds.is_finite() {
            return Err(SceneError::NonFinite("time"));
        }
        if seconds < 0.0 {
            return Err(SceneError::InvalidTime);
        }
        let micros = (seconds * 1_000_000.0).round();
        // Values above 2^53 microseconds cannot be represented exactly by f64.
        if micros > 9_007_199_254_740_992.0 {
            return Err(SceneError::InvalidTime);
        }
        Ok(Self(micros as u64))
    }
}

/// Exact rational frame rate measured in frames per second.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FrameRate {
    /// Frames per second numerator.
    pub numerator: u32,
    /// Frames per second denominator.
    pub denominator: u32,
}

impl FrameRate {
    /// Constructs a frame rate, rejecting zero numerators and denominators.
    pub fn new(numerator: u32, denominator: u32) -> Result<Self, SceneError> {
        if numerator == 0 || denominator == 0 {
            return Err(SceneError::InvalidRate);
        }
        Ok(Self {
            numerator,
            denominator,
        })
    }

    /// Returns the greatest frame index whose timestamp does not exceed `time`.
    pub fn frame_at(self, time: TimeUs) -> u32 {
        let numerator = u128::from(time.0) * u128::from(self.numerator);
        let denominator = u128::from(self.denominator) * 1_000_000;
        u32::try_from(numerator / denominator).unwrap_or(u32::MAX)
    }

    /// Returns the nearest microsecond timestamp for a frame index.
    pub fn time_of(self, frame: u32) -> TimeUs {
        let numerator = u128::from(frame) * u128::from(self.denominator) * 1_000_000;
        let denominator = u128::from(self.numerator);
        let rounded = (numerator + denominator / 2) / denominator;
        TimeUs(u64::try_from(rounded).unwrap_or(u64::MAX))
    }

    /// Returns the number of frames required to cover a duration.
    pub fn frame_count(self, duration: TimeUs) -> u32 {
        let numerator = u128::from(duration.0) * u128::from(self.numerator);
        let denominator = u128::from(self.denominator) * 1_000_000;
        let count = numerator.div_ceil(denominator);
        u32::try_from(count).unwrap_or(u32::MAX)
    }
}

/// Curve applied to normalized animation progress.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    /// Constant velocity.
    #[default]
    Linear,
    /// Accelerating quadratic curve.
    QuadIn,
    /// Decelerating quadratic curve.
    QuadOut,
    /// Accelerating cubic curve.
    CubicIn,
    /// Decelerating cubic curve.
    CubicOut,
    /// Piecewise decelerating bounce.
    OutBounce,
    /// CSS cubic-bezier control points `[x1, y1, x2, y2]`.
    CubicBezier([f64; 4]),
}

impl Easing {
    /// Returns whether control points satisfy finite-value and CSS x-domain rules.
    pub fn is_valid(self) -> bool {
        match self {
            Self::CubicBezier([x1, y1, x2, y2]) => {
                [x1, y1, x2, y2].iter().all(|value| value.is_finite())
                    && (0.0..=1.0).contains(&x1)
                    && (0.0..=1.0).contains(&x2)
            }
            _ => true,
        }
    }

    /// Samples the easing curve at normalized progress in `[0, 1]`.
    pub fn sample(self, progress: f64) -> f64 {
        let t = progress.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::QuadIn => t * t,
            Self::QuadOut => 1.0 - (1.0 - t).powi(2),
            Self::CubicIn => t * t * t,
            Self::CubicOut => 1.0 - (1.0 - t).powi(3),
            Self::OutBounce => bounce_out(t),
            Self::CubicBezier([x1, y1, x2, y2]) => cubic_bezier(t, x1, y1, x2, y2),
        }
    }
}

fn cubic_bezier(t: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let mut low = 0.0_f64;
    let mut high = 1.0_f64;
    let mut parameter = t;
    for _ in 0..24 {
        let x = bezier_component(parameter, x1, x2);
        let error = x - t;
        if error.abs() < 1e-9 {
            break;
        }
        if error > 0.0 {
            high = parameter;
        } else {
            low = parameter;
        }
        let derivative = 3.0 * (1.0 - parameter).powi(2) * x1
            + 6.0 * (1.0 - parameter) * parameter * (x2 - x1)
            + 3.0 * parameter.powi(2) * (1.0 - x2);
        let next = if derivative.abs() > 1e-8 {
            parameter - error / derivative
        } else {
            low.midpoint(high)
        };
        parameter = if (low..=high).contains(&next) {
            next
        } else {
            low.midpoint(high)
        };
    }
    bezier_component(parameter, y1, y2)
}

fn bezier_component(parameter: f64, first: f64, second: f64) -> f64 {
    let inverse = 1.0 - parameter;
    3.0 * inverse.powi(2) * parameter * first
        + 3.0 * inverse * parameter.powi(2) * second
        + parameter.powi(3)
}

fn bounce_out(t: f64) -> f64 {
    const SCALE: f64 = 7.5625;
    const DIVISOR: f64 = 2.75;
    if t < 1.0 / DIVISOR {
        SCALE * t * t
    } else if t < 2.0 / DIVISOR {
        let shifted = t - 1.5 / DIVISOR;
        SCALE * shifted * shifted + 0.75
    } else if t < 2.5 / DIVISOR {
        let shifted = t - 2.25 / DIVISOR;
        SCALE * shifted * shifted + 0.9375
    } else {
        let shifted = t - 2.625 / DIVISOR;
        SCALE * shifted * shifted + 0.984_375
    }
}

/// Two-dimensional translation animated between two values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TranslateTrack {
    /// Translation at and before `start`, in logical pixels.
    pub from: [f64; 2],
    /// Translation at and after `end`, in logical pixels.
    pub to: [f64; 2],
    /// Inclusive start timestamp.
    pub start: TimeUs,
    /// Inclusive end timestamp.
    pub end: TimeUs,
    /// Curve applied between start and end.
    pub easing: Easing,
}

impl TranslateTrack {
    /// Samples translation at a deterministic integer timestamp.
    pub fn sample(&self, time: TimeUs) -> [f64; 2] {
        let progress = self
            .easing
            .sample(linear_progress(time, self.start, self.end));
        [
            lerp(self.from[0], self.to[0], progress),
            lerp(self.from[1], self.to[1], progress),
        ]
    }
}

/// Opacity animated between two scalar values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OpacityTrack {
    /// Opacity at and before `start`.
    pub from: f64,
    /// Opacity at and after `end`.
    pub to: f64,
    /// Inclusive start timestamp.
    pub start: TimeUs,
    /// Inclusive end timestamp.
    pub end: TimeUs,
    /// Curve applied between start and end.
    pub easing: Easing,
}

impl OpacityTrack {
    /// Samples opacity at a deterministic integer timestamp.
    pub fn sample(&self, time: TimeUs) -> f64 {
        let progress = self
            .easing
            .sample(linear_progress(time, self.start, self.end));
        lerp(self.from, self.to, progress).clamp(0.0, 1.0)
    }
}

#[allow(clippy::cast_precision_loss)]
fn linear_progress(time: TimeUs, start: TimeUs, end: TimeUs) -> f64 {
    if time <= start {
        return 0.0;
    }
    if time >= end {
        return 1.0;
    }
    (time.0 - start.0) as f64 / (end.0 - start.0) as f64
}

fn lerp(from: f64, to: f64, progress: f64) -> f64 {
    from + (to - from) * progress
}
