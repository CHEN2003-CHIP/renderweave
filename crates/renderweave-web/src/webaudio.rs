//! Deterministic offline Web Audio graph construction and rendering.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

pub(crate) const SAMPLE_RATE: u32 = 48_000;
const MAX_CHANNELS: usize = 6;
const DESTINATION: u64 = 0;
const GAIN_PARAM: u8 = 0;
const FREQUENCY_PARAM: u8 = 1;
const OFFSET_PARAM: u8 = 2;
const Q_PARAM: u8 = 3;
const DETUNE_PARAM: u8 = 4;
const PLAYBACK_RATE_PARAM: u8 = 5;
const PAN_PARAM: u8 = 6;
const THRESHOLD_PARAM: u8 = 7;
const KNEE_PARAM: u8 = 8;
const RATIO_PARAM: u8 = 9;
const ATTACK_PARAM: u8 = 10;
const RELEASE_PARAM: u8 = 11;

type AudioFrame = [f64; MAX_CHANNELS];

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Connection {
    output: u8,
    destination: u64,
    input: u8,
}

#[derive(Clone, Copy, Debug)]
struct IncomingConnection {
    source: u64,
    output: u8,
    input: u8,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct ParamConnection {
    output: u8,
    target: u64,
    parameter: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ChannelCountMode {
    Max,
    ClampedMax,
    Explicit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ChannelInterpretation {
    Speakers,
    Discrete,
}

const COMPRESSOR_PREDELAY_FRAMES: usize = 288;
const COMPRESSOR_METER_RELEASE_SECONDS: f64 = 0.325;
const COMPRESSOR_SAT_RELEASE_SECONDS: f64 = 0.0025;
const COMPRESSOR_RELEASE_ZONE_1: f64 = 0.09;
const COMPRESSOR_RELEASE_ZONE_2: f64 = 0.16;
const COMPRESSOR_RELEASE_ZONE_3: f64 = 0.42;
const COMPRESSOR_RELEASE_ZONE_4: f64 = 0.98;

fn compressor_db_to_linear(decibels: f64) -> f64 {
    10.0_f64.powf(decibels / 20.0)
}

fn compressor_linear_to_db(linear: f64) -> f64 {
    if linear == 0.0 {
        -1_000.0
    } else {
        20.0 * linear.log10()
    }
}

fn compressor_knee_curve(input: f64, k: f64, linear_threshold: f64) -> f64 {
    if input < linear_threshold {
        input
    } else {
        linear_threshold + (1.0 - (-k * (input - linear_threshold)).exp()) / k
    }
}

fn compressor_k_at_slope(
    desired_slope: f64,
    db_threshold: f64,
    db_knee: f64,
    linear_threshold: f64,
) -> f64 {
    let db_x = db_threshold + db_knee;
    let x = compressor_db_to_linear(db_x);
    let (neighbor_input, neighbor_input_db) = if x < linear_threshold {
        (1.0, 0.0)
    } else {
        let x2 = x * 1.001;
        (x2, compressor_linear_to_db(x2))
    };
    let mut min_k = 0.1_f64;
    let mut max_k = 10_000.0_f64;
    let mut k = 5.0_f64;
    for _ in 0..15 {
        let slope = if x < linear_threshold {
            1.0
        } else {
            let db_y = compressor_linear_to_db(compressor_knee_curve(x, k, linear_threshold));
            let neighbor_output_db =
                compressor_linear_to_db(compressor_knee_curve(neighbor_input, k, linear_threshold));
            (neighbor_output_db - db_y) / (neighbor_input_db - db_x)
        };
        if slope < desired_slope {
            max_k = k;
        } else {
            min_k = k;
        }
        k = (min_k * max_k).sqrt();
    }
    k
}

#[derive(Clone, Copy, Debug)]
struct CompressorCoefficients {
    linear_threshold: f64,
    db_knee_threshold: f64,
    knee_threshold: f64,
    db_y_knee_threshold: f64,
    slope: f64,
    k: f64,
    linear_post_gain: f64,
    attack_frames: f64,
    release_a: f64,
    release_b: f64,
    release_c: f64,
    release_d: f64,
    release_e: f64,
    saturation_release_frames: f64,
}

impl CompressorCoefficients {
    fn new(
        db_threshold: f64,
        db_knee: f64,
        ratio: f64,
        attack_seconds: f64,
        release_seconds: f64,
        sample_rate: f64,
    ) -> Self {
        let linear_threshold = compressor_db_to_linear(db_threshold);
        let k = compressor_k_at_slope(1.0 / ratio, db_threshold, db_knee, linear_threshold);
        let knee_threshold = compressor_db_to_linear(db_threshold + db_knee);
        let slope = 1.0 / ratio;
        let db_y_knee_threshold =
            compressor_linear_to_db(compressor_knee_curve(knee_threshold, k, linear_threshold));
        let full_range = if 1.0 < knee_threshold {
            compressor_knee_curve(1.0, k, linear_threshold)
        } else {
            compressor_db_to_linear(
                db_y_knee_threshold
                    + slope * (compressor_linear_to_db(1.0) - (db_threshold + db_knee)),
            )
        };
        let release_frames = (release_seconds * sample_rate).max(1.0);
        let a_base = 0.999_999_999_999_999_8 * COMPRESSOR_RELEASE_ZONE_1
            + 1.843_221_968_432_392_3e-16 * COMPRESSOR_RELEASE_ZONE_2
            - 1.937_339_435_167_642_3e-16 * COMPRESSOR_RELEASE_ZONE_3
            + 8.824_516_011_816_245e-18 * COMPRESSOR_RELEASE_ZONE_4;
        let b_base = -1.578_832_035_284_588_8 * COMPRESSOR_RELEASE_ZONE_1
            + 2.330_583_703_207_428_6 * COMPRESSOR_RELEASE_ZONE_2
            - 0.914_119_420_484_042_9 * COMPRESSOR_RELEASE_ZONE_3
            + 0.162_367_752_561_203_2 * COMPRESSOR_RELEASE_ZONE_4;
        let c_base = 0.533_414_286_910_642_4 * COMPRESSOR_RELEASE_ZONE_1
            - 1.272_736_789_213_631 * COMPRESSOR_RELEASE_ZONE_2
            + 0.925_885_604_220_751_2 * COMPRESSOR_RELEASE_ZONE_3
            - 0.186_563_101_917_762_26 * COMPRESSOR_RELEASE_ZONE_4;
        let d_base = 0.087_834_631_382_072_34 * COMPRESSOR_RELEASE_ZONE_1
            - 0.169_416_296_792_562_2 * COMPRESSOR_RELEASE_ZONE_2
            + 0.085_880_579_515_952_72 * COMPRESSOR_RELEASE_ZONE_3
            - 0.004_298_914_105_462_83 * COMPRESSOR_RELEASE_ZONE_4;
        let e_base = -0.042_416_883_008_123_074 * COMPRESSOR_RELEASE_ZONE_1
            + 0.111_569_382_798_760_2 * COMPRESSOR_RELEASE_ZONE_2
            - 0.097_646_763_252_658_72 * COMPRESSOR_RELEASE_ZONE_3
            + 0.028_494_263_462_021_576 * COMPRESSOR_RELEASE_ZONE_4;
        Self {
            linear_threshold,
            db_knee_threshold: db_threshold + db_knee,
            knee_threshold,
            db_y_knee_threshold,
            slope,
            k,
            linear_post_gain: (1.0 / full_range).powf(0.6),
            attack_frames: attack_seconds.max(0.001) * sample_rate,
            release_a: release_frames * a_base,
            release_b: release_frames * b_base,
            release_c: release_frames * c_base,
            release_d: release_frames * d_base,
            release_e: release_frames * e_base,
            saturation_release_frames: (COMPRESSOR_SAT_RELEASE_SECONDS * sample_rate).max(1.0),
        }
    }

    fn saturate(&self, input: f64) -> f64 {
        if input < self.knee_threshold {
            compressor_knee_curve(input, self.k, self.linear_threshold)
        } else {
            let db_x = compressor_linear_to_db(input);
            let db_y = self.db_y_knee_threshold + self.slope * (db_x - self.db_knee_threshold);
            compressor_db_to_linear(db_y)
        }
    }
}

#[derive(Clone, Debug)]
struct CompressorState {
    detector_average: f64,
    compressor_gain: f64,
    metering_gain: f64,
    db_max_attack_compression_diff: Option<f64>,
    delay_line: VecDeque<AudioFrame>,
    coefficients: Option<CompressorCoefficients>,
    parameter_block: usize,
    division_index: usize,
    scaled_desired_gain: f64,
    envelope_rate: f64,
    metering_release_k: f64,
}

impl CompressorState {
    fn new() -> Self {
        Self {
            detector_average: 0.0,
            compressor_gain: 1.0,
            metering_gain: 0.0,
            db_max_attack_compression_diff: None,
            delay_line: VecDeque::from(vec![[0.0; MAX_CHANNELS]; COMPRESSOR_PREDELAY_FRAMES]),
            coefficients: None,
            parameter_block: usize::MAX,
            division_index: usize::MAX,
            scaled_desired_gain: 0.0,
            envelope_rate: 0.0,
            metering_release_k: 1.0
                - (-1.0 / (COMPRESSOR_METER_RELEASE_SECONDS * f64::from(SAMPLE_RATE))).exp(),
        }
    }

    fn coefficients(&mut self, block: usize, parameters: [f64; 5]) -> CompressorCoefficients {
        if self.parameter_block != block || self.coefficients.is_none() {
            let [threshold, knee, ratio, attack, release] = parameters;
            self.coefficients = Some(CompressorCoefficients::new(
                threshold.clamp(-100.0, 0.0),
                knee.clamp(0.0, 40.0),
                ratio.clamp(1.0, 20.0),
                attack.clamp(0.0, 1.0),
                release.clamp(0.0, 1.0),
                f64::from(SAMPLE_RATE),
            ));
            self.parameter_block = block;
            self.division_index = usize::MAX;
        }
        self.coefficients
            .expect("compressor coefficients initialized")
    }

    fn update_envelope_target(&mut self, coefficients: CompressorCoefficients) {
        if !self.detector_average.is_finite() {
            self.detector_average = 1.0;
        }
        let desired_gain = self.detector_average.clamp(0.0, 1.0);
        let scaled_desired_gain = desired_gain.asin() / std::f64::consts::FRAC_PI_2;
        self.scaled_desired_gain = scaled_desired_gain;
        let releasing = scaled_desired_gain > self.compressor_gain;
        let compression_difference = if scaled_desired_gain == 0.0 {
            if releasing { -1.0 } else { 1.0 }
        } else {
            compressor_linear_to_db(self.compressor_gain / scaled_desired_gain)
        };
        if releasing {
            self.db_max_attack_compression_diff = None;
            let difference = if compression_difference.is_finite() {
                compression_difference
            } else {
                -1.0
            };
            let x = 0.25 * (difference.clamp(-12.0, 0.0) + 12.0);
            let x2 = x * x;
            let release_frames = coefficients.release_a
                + coefficients.release_b * x
                + coefficients.release_c * x2
                + coefficients.release_d * x2 * x
                + coefficients.release_e * x2 * x2;
            let db_per_frame = 5.0 / release_frames.max(1.0);
            self.envelope_rate = compressor_db_to_linear(db_per_frame);
        } else {
            let difference = if compression_difference.is_finite() {
                compression_difference
            } else {
                1.0
            };
            if self
                .db_max_attack_compression_diff
                .is_none_or(|maximum| maximum < difference)
            {
                self.db_max_attack_compression_diff = Some(difference);
            }
            let effective = self
                .db_max_attack_compression_diff
                .unwrap_or(difference)
                .max(0.5);
            let x = 0.25 / effective;
            self.envelope_rate = 1.0 - x.powf(1.0 / coefficients.attack_frames);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn process(
        &mut self,
        input: AudioFrame,
        channels: usize,
        sample_index: usize,
        parameters: [f64; 5],
    ) -> (AudioFrame, f64) {
        let coefficients = self.coefficients(sample_index / 128, parameters);
        if self.division_index != sample_index / 32 {
            self.division_index = sample_index / 32;
            self.update_envelope_target(coefficients);
        }
        let delayed = self
            .delay_line
            .front()
            .copied()
            .unwrap_or([0.0; MAX_CHANNELS]);
        self.delay_line.pop_front();
        self.delay_line.push_back(input);
        let compressor_input = input
            .iter()
            .take(channels)
            .fold(0.0_f64, |maximum, sample| maximum.max(sample.abs()));
        let shaped_input = coefficients.saturate(compressor_input);
        let attenuation = if compressor_input <= 0.000_1 {
            1.0
        } else {
            shaped_input / compressor_input
        };
        let db_attenuation = (-compressor_linear_to_db(attenuation)).max(2.0);
        let detector_rate =
            compressor_db_to_linear(db_attenuation / coefficients.saturation_release_frames) - 1.0;
        let rate = if attenuation > self.detector_average {
            detector_rate
        } else {
            1.0
        };
        self.detector_average += (attenuation - self.detector_average) * rate;
        self.detector_average = self.detector_average.min(1.0);
        if self.envelope_rate < 1.0 {
            self.compressor_gain +=
                (self.scaled_desired_gain - self.compressor_gain) * self.envelope_rate;
        } else {
            self.compressor_gain = (self.compressor_gain * self.envelope_rate).min(1.0);
        }
        let post_warp_gain = (std::f64::consts::FRAC_PI_2 * self.compressor_gain).sin();
        let total_gain = coefficients.linear_post_gain * post_warp_gain;
        let real_gain_db = compressor_linear_to_db(post_warp_gain);
        if real_gain_db < self.metering_gain {
            self.metering_gain = real_gain_db;
        } else {
            self.metering_gain += (real_gain_db - self.metering_gain) * self.metering_release_k;
        }
        let mut output = [0.0_f64; MAX_CHANNELS];
        for channel in 0..channels {
            output[channel] = delayed[channel] * total_gain;
        }
        (output, self.metering_gain)
    }
}

#[derive(Clone, Copy, Debug)]
struct NodeLayout {
    channel_count: u8,
    mode: ChannelCountMode,
    interpretation: ChannelInterpretation,
}

fn layout_channel_count(layout: NodeLayout, maximum_input: usize) -> usize {
    match layout.mode {
        ChannelCountMode::Max => maximum_input,
        ChannelCountMode::ClampedMax => maximum_input.min(usize::from(layout.channel_count)),
        ChannelCountMode::Explicit => usize::from(layout.channel_count),
    }
}

#[derive(Clone, Copy, Debug)]
enum BiquadType {
    Lowpass,
    Highpass,
    Bandpass,
    Notch,
    Allpass,
}

#[derive(Clone, Copy, Debug)]
enum Wave {
    Sine,
    Square,
    Sawtooth,
    Triangle,
}

#[derive(Clone, Debug)]
enum Automation {
    Set {
        time: f64,
        value: f64,
    },
    Linear {
        time: f64,
        value: f64,
    },
    Exponential {
        time: f64,
        value: f64,
    },
    Target {
        time: f64,
        value: f64,
        time_constant: f64,
    },
}

impl Automation {
    fn time(&self) -> f64 {
        match self {
            Self::Set { time, .. }
            | Self::Linear { time, .. }
            | Self::Exponential { time, .. }
            | Self::Target { time, .. } => *time,
        }
    }
}

#[derive(Clone, Debug)]
struct AudioParam {
    base: f64,
    events: Vec<Automation>,
}

impl AudioParam {
    fn new(base: f64) -> Self {
        Self {
            base,
            events: Vec::new(),
        }
    }

    fn set_base(&mut self, value: f64, now: f64) {
        if self.events.is_empty() {
            self.base = value;
        } else {
            self.push(Automation::Set { time: now, value });
        }
    }

    fn push(&mut self, event: Automation) {
        self.events.push(event);
        self.events.sort_by(|left, right| {
            left.time()
                .partial_cmp(&right.time())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }

    #[allow(clippy::cast_possible_truncation)]
    fn value_at(&self, time: f64) -> f64 {
        let mut value = self.base;
        let mut last_time = 0.0;
        for (index, event) in self.events.iter().enumerate() {
            let next_time = self.events.get(index + 1).map(Automation::time);
            match *event {
                Automation::Set {
                    time: at,
                    value: next,
                } => {
                    if time < at {
                        return value;
                    }
                    value = next;
                    last_time = at;
                }
                Automation::Linear {
                    time: at,
                    value: next,
                } => {
                    if time < at {
                        let span = at - last_time;
                        if span <= f64::EPSILON {
                            return next;
                        }
                        return value
                            + (next - value) * ((time - last_time) / span).clamp(0.0, 1.0);
                    }
                    value = next;
                    last_time = at;
                }
                Automation::Exponential {
                    time: at,
                    value: next,
                } => {
                    if time < at {
                        let span = at - last_time;
                        if span <= f64::EPSILON || value <= 0.0 || next <= 0.0 {
                            return next;
                        }
                        return value * (next / value).powf((time - last_time) / span);
                    }
                    value = next;
                    last_time = at;
                }
                Automation::Target {
                    time: at,
                    value: target,
                    time_constant,
                } => {
                    if time < at {
                        return value;
                    }
                    let horizon = next_time.map_or(time, |next| time.min(next));
                    value = target + (value - target) * (-(horizon - at) / time_constant).exp();
                    last_time = horizon;
                    if next_time.is_none_or(|next| time < next) {
                        return value;
                    }
                }
            }
        }
        let _ = (value, last_time);
        value
    }
}

#[derive(Clone, Debug)]
enum NodeKind {
    Destination,
    Oscillator {
        wave: Wave,
        frequency: AudioParam,
        start: Option<f64>,
        stop: f64,
    },
    Gain {
        gain: AudioParam,
    },
    ConstantSource {
        offset: AudioParam,
        start: Option<f64>,
        stop: f64,
    },
    BufferSource {
        channels: Vec<Vec<f64>>,
        sample_rate: f64,
        playback_rate: AudioParam,
        start: Option<f64>,
        stop: f64,
        offset_seconds: f64,
        duration_seconds: Option<f64>,
        looped: bool,
        loop_start_seconds: f64,
        loop_end_seconds: f64,
    },
    Delay {
        delay_time: AudioParam,
        max_delay_seconds: f64,
    },
    Biquad {
        filter_type: BiquadType,
        frequency: AudioParam,
        q: AudioParam,
        detune: AudioParam,
    },
    StereoPanner {
        pan: AudioParam,
    },
    ChannelSplitter {
        outputs: u8,
    },
    ChannelMerger {
        inputs: u8,
    },
    DynamicsCompressor {
        threshold: AudioParam,
        knee: AudioParam,
        ratio: AudioParam,
        attack: AudioParam,
        release: AudioParam,
    },
    Convolver {
        impulse: Vec<Vec<f64>>,
        impulse_sample_rate: f64,
        normalize: bool,
    },
    WaveShaper {
        curve: Vec<f64>,
        curve_set: bool,
        oversample: u8,
    },
    MediaElementSource {
        element: i64,
    },
}

#[derive(Clone, Debug)]
struct Node {
    kind: NodeKind,
    outputs: BTreeSet<Connection>,
    param_outputs: BTreeSet<ParamConnection>,
    layout: NodeLayout,
    reduction: Cell<f64>,
}

impl Node {
    fn new(kind: NodeKind) -> Self {
        let layout = match &kind {
            NodeKind::Destination => NodeLayout {
                channel_count: 2,
                mode: ChannelCountMode::Explicit,
                interpretation: ChannelInterpretation::Speakers,
            },
            NodeKind::StereoPanner { .. }
            | NodeKind::DynamicsCompressor { .. }
            | NodeKind::Convolver { .. } => NodeLayout {
                channel_count: 2,
                mode: ChannelCountMode::ClampedMax,
                interpretation: ChannelInterpretation::Speakers,
            },
            NodeKind::ChannelSplitter { outputs } => NodeLayout {
                channel_count: *outputs,
                mode: ChannelCountMode::Explicit,
                interpretation: ChannelInterpretation::Discrete,
            },
            NodeKind::ChannelMerger { .. } => NodeLayout {
                channel_count: 1,
                mode: ChannelCountMode::Explicit,
                interpretation: ChannelInterpretation::Speakers,
            },
            _ => NodeLayout {
                channel_count: 2,
                mode: ChannelCountMode::Max,
                interpretation: ChannelInterpretation::Speakers,
            },
        };
        Self {
            kind,
            outputs: BTreeSet::new(),
            param_outputs: BTreeSet::new(),
            layout,
            reduction: Cell::new(0.0),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct WebAudioGraph {
    nodes: BTreeMap<u64, Node>,
    next_node: u64,
    current_time: f64,
}

impl WebAudioGraph {
    pub(crate) fn set_current_time(&mut self, seconds: f64) {
        if seconds.is_finite() && seconds >= 0.0 {
            self.current_time = seconds;
        }
    }

    pub(crate) fn current_time(&self) -> f64 {
        self.current_time
    }

    pub(crate) fn create_context(&mut self) -> bool {
        if !self.nodes.is_empty() {
            return false;
        }
        self.next_node = 1;
        self.nodes
            .insert(DESTINATION, Node::new(NodeKind::Destination));
        true
    }

    pub(crate) fn create_node(&mut self, kind: u8) -> Option<u64> {
        if !self.nodes.contains_key(&DESTINATION) || self.next_node == 0 {
            return None;
        }
        let kind = match kind {
            0 => NodeKind::Oscillator {
                wave: Wave::Sine,
                frequency: AudioParam::new(440.0),
                start: None,
                stop: f64::INFINITY,
            },
            1 => NodeKind::Gain {
                gain: AudioParam::new(1.0),
            },
            2 => NodeKind::ConstantSource {
                offset: AudioParam::new(1.0),
                start: None,
                stop: f64::INFINITY,
            },
            3 => NodeKind::BufferSource {
                channels: Vec::new(),
                sample_rate: 0.0,
                playback_rate: AudioParam::new(1.0),
                start: None,
                stop: f64::INFINITY,
                offset_seconds: 0.0,
                duration_seconds: None,
                looped: false,
                loop_start_seconds: 0.0,
                loop_end_seconds: 0.0,
            },
            4 => NodeKind::StereoPanner {
                pan: AudioParam::new(0.0),
            },
            5 => NodeKind::Biquad {
                filter_type: BiquadType::Lowpass,
                frequency: AudioParam::new(350.0),
                q: AudioParam::new(1.0),
                detune: AudioParam::new(0.0),
            },
            6 => NodeKind::DynamicsCompressor {
                threshold: AudioParam::new(-24.0),
                knee: AudioParam::new(30.0),
                ratio: AudioParam::new(12.0),
                attack: AudioParam::new(0.003),
                release: AudioParam::new(0.250),
            },
            7 => NodeKind::Convolver {
                impulse: Vec::new(),
                impulse_sample_rate: 0.0,
                normalize: true,
            },
            8 => NodeKind::WaveShaper {
                curve: Vec::new(),
                curve_set: false,
                oversample: 0,
            },
            _ => return None,
        };
        let id = self.next_node;
        self.next_node = self.next_node.checked_add(1)?;
        self.nodes.insert(id, Node::new(kind));
        Some(id)
    }

    pub(crate) fn create_delay(&mut self, max_delay_seconds: f64) -> Option<u64> {
        if !max_delay_seconds.is_finite() || max_delay_seconds <= 0.0 || max_delay_seconds > 60.0 {
            return None;
        }
        if !self.nodes.contains_key(&DESTINATION) || self.next_node == 0 {
            return None;
        }
        let id = self.next_node;
        self.next_node = self.next_node.checked_add(1)?;
        self.nodes.insert(
            id,
            Node::new(NodeKind::Delay {
                delay_time: AudioParam::new(0.0),
                max_delay_seconds,
            }),
        );
        Some(id)
    }

    pub(crate) fn create_media_source(&mut self, element: i64) -> Option<u64> {
        if element < 0
            || !self.nodes.contains_key(&DESTINATION)
            || self.nodes.values().any(|node| {
                matches!(
                    node.kind,
                    NodeKind::MediaElementSource { element: current } if current == element
                )
            })
        {
            return None;
        }
        let id = self.next_node;
        self.next_node = self.next_node.checked_add(1)?;
        self.nodes
            .insert(id, Node::new(NodeKind::MediaElementSource { element }));
        Some(id)
    }

    pub(crate) fn create_channel_splitter(&mut self, outputs: u8) -> Option<u64> {
        if !(1..=u8::try_from(MAX_CHANNELS).ok()?).contains(&outputs)
            || !self.nodes.contains_key(&DESTINATION)
            || self.next_node == 0
        {
            return None;
        }
        let id = self.next_node;
        self.next_node = self.next_node.checked_add(1)?;
        self.nodes
            .insert(id, Node::new(NodeKind::ChannelSplitter { outputs }));
        Some(id)
    }

    pub(crate) fn create_channel_merger(&mut self, inputs: u8) -> Option<u64> {
        if !(1..=u8::try_from(MAX_CHANNELS).ok()?).contains(&inputs)
            || !self.nodes.contains_key(&DESTINATION)
            || self.next_node == 0
        {
            return None;
        }
        let id = self.next_node;
        self.next_node = self.next_node.checked_add(1)?;
        self.nodes
            .insert(id, Node::new(NodeKind::ChannelMerger { inputs }));
        Some(id)
    }

    pub(crate) fn media_source_handles(&self) -> BTreeSet<i64> {
        self.nodes
            .values()
            .filter_map(|node| match node.kind {
                NodeKind::MediaElementSource { element } => Some(element),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn channel_count(&self, id: u64) -> u8 {
        self.nodes
            .get(&id)
            .map_or(0, |node| node.layout.channel_count)
    }

    pub(crate) fn channel_count_mode(&self, id: u64) -> &'static str {
        let Some(node) = self.nodes.get(&id) else {
            return "";
        };
        match node.layout.mode {
            ChannelCountMode::Max => "max",
            ChannelCountMode::ClampedMax => "clamped-max",
            ChannelCountMode::Explicit => "explicit",
        }
    }

    pub(crate) fn channel_interpretation(&self, id: u64) -> &'static str {
        let Some(node) = self.nodes.get(&id) else {
            return "";
        };
        match node.layout.interpretation {
            ChannelInterpretation::Speakers => "speakers",
            ChannelInterpretation::Discrete => "discrete",
        }
    }

    pub(crate) fn reduction(&self, id: u64) -> f64 {
        self.nodes.get(&id).map_or(0.0, |node| node.reduction.get())
    }

    pub(crate) fn set_channel_count(&mut self, id: u64, count: u8) -> bool {
        if !(1..=u8::try_from(MAX_CHANNELS).unwrap_or(u8::MAX)).contains(&count) {
            return false;
        }
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let allowed = match node.kind {
            NodeKind::Destination
            | NodeKind::ChannelSplitter { .. }
            | NodeKind::ChannelMerger { .. } => node.layout.channel_count == count,
            NodeKind::StereoPanner { .. }
            | NodeKind::DynamicsCompressor { .. }
            | NodeKind::Convolver { .. } => count <= 2,
            _ => true,
        };
        if allowed {
            node.layout.channel_count = count;
        }
        allowed
    }

    pub(crate) fn set_channel_count_mode(&mut self, id: u64, mode: &str) -> bool {
        let mode = match mode {
            "max" => ChannelCountMode::Max,
            "clamped-max" => ChannelCountMode::ClampedMax,
            "explicit" => ChannelCountMode::Explicit,
            _ => return false,
        };
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let allowed = match node.kind {
            NodeKind::Destination
            | NodeKind::ChannelSplitter { .. }
            | NodeKind::ChannelMerger { .. } => mode == node.layout.mode,
            NodeKind::StereoPanner { .. }
            | NodeKind::DynamicsCompressor { .. }
            | NodeKind::Convolver { .. } => mode != ChannelCountMode::Max,
            _ => true,
        };
        if allowed {
            node.layout.mode = mode;
        }
        allowed
    }

    pub(crate) fn set_channel_interpretation(&mut self, id: u64, interpretation: &str) -> bool {
        let interpretation = match interpretation {
            "speakers" => ChannelInterpretation::Speakers,
            "discrete" => ChannelInterpretation::Discrete,
            _ => return false,
        };
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let allowed = !matches!(node.kind, NodeKind::ChannelSplitter { .. })
            || interpretation == node.layout.interpretation;
        if allowed {
            node.layout.interpretation = interpretation;
        }
        allowed
    }

    pub(crate) fn configure_convolver(
        &mut self,
        id: u64,
        channels: u8,
        length: u32,
        sample_rate: f64,
        normalize: bool,
    ) -> bool {
        if !matches!(channels, 1 | 2 | 4)
            || length == 0
            || length > SAMPLE_RATE * 30
            || !sample_rate.is_finite()
            || (sample_rate - f64::from(SAMPLE_RATE)).abs() > f64::EPSILON
        {
            return false;
        }
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let NodeKind::Convolver {
            impulse,
            impulse_sample_rate,
            normalize: target_normalize,
        } = &mut node.kind
        else {
            return false;
        };
        *impulse = vec![vec![0.0; length as usize]; usize::from(channels)];
        *impulse_sample_rate = sample_rate;
        *target_normalize = normalize;
        true
    }

    pub(crate) fn set_convolver_channel(&mut self, id: u64, channel: u32, samples: &[f64]) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let NodeKind::Convolver { impulse, .. } = &mut node.kind else {
            return false;
        };
        let Some(target) = usize::try_from(channel)
            .ok()
            .and_then(|channel| impulse.get_mut(channel))
        else {
            return false;
        };
        if target.len() != samples.len() || samples.iter().any(|sample| !sample.is_finite()) {
            return false;
        }
        target.copy_from_slice(samples);
        true
    }

    pub(crate) fn clear_convolver(&mut self, id: u64) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let NodeKind::Convolver {
            impulse,
            impulse_sample_rate,
            ..
        } = &mut node.kind
        else {
            return false;
        };
        impulse.clear();
        *impulse_sample_rate = 0.0;
        true
    }

    pub(crate) fn set_waveshaper_curve(&mut self, id: u64, curve: &[f64]) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let NodeKind::WaveShaper {
            curve: target,
            curve_set,
            ..
        } = &mut node.kind
        else {
            return false;
        };
        if curve.is_empty() {
            target.clear();
            return true;
        }
        if *curve_set || curve.len() < 2 || curve.iter().any(|sample| !sample.is_finite()) {
            return false;
        }
        *target = curve.to_vec();
        *curve_set = true;
        true
    }

    pub(crate) fn set_waveshaper_oversample(&mut self, id: u64, oversample: &str) -> bool {
        let oversample = match oversample {
            "none" => 0,
            "2x" => 1,
            "4x" => 2,
            _ => return false,
        };
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let NodeKind::WaveShaper {
            oversample: target, ..
        } = &mut node.kind
        else {
            return false;
        };
        *target = oversample;
        true
    }

    pub(crate) fn set_wave(&mut self, id: u64, wave: &str) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let NodeKind::Oscillator { wave: current, .. } = &mut node.kind else {
            return false;
        };
        *current = match wave {
            "sine" => Wave::Sine,
            "square" => Wave::Square,
            "sawtooth" => Wave::Sawtooth,
            "triangle" => Wave::Triangle,
            _ => return false,
        };
        true
    }

    pub(crate) fn configure_buffer(
        &mut self,
        id: u64,
        channels: u8,
        length: u32,
        sample_rate: f64,
    ) -> bool {
        if !(1..=u8::try_from(MAX_CHANNELS).unwrap_or(u8::MAX)).contains(&channels)
            || length == 0
            || length > 48_000 * 600
            || !sample_rate.is_finite()
            || !(1_000.0..=384_000.0).contains(&sample_rate)
        {
            return false;
        }
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let NodeKind::BufferSource {
            channels: target,
            sample_rate: target_rate,
            ..
        } = &mut node.kind
        else {
            return false;
        };
        *target = vec![vec![0.0; length as usize]; usize::from(channels)];
        *target_rate = sample_rate;
        true
    }

    pub(crate) fn set_buffer_channel(&mut self, id: u64, channel: u32, samples: &[f64]) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let NodeKind::BufferSource {
            channels: target, ..
        } = &mut node.kind
        else {
            return false;
        };
        let Some(target) = usize::try_from(channel)
            .ok()
            .and_then(|index| target.get_mut(index))
        else {
            return false;
        };
        if target.len() != samples.len() || samples.iter().any(|sample| !sample.is_finite()) {
            return false;
        }
        target.copy_from_slice(samples);
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_buffer(
        &mut self,
        id: u64,
        when: Option<f64>,
        offset: f64,
        duration: Option<f64>,
        looped: bool,
        loop_start: f64,
        loop_end: f64,
    ) -> bool {
        let when = when.unwrap_or(self.current_time);
        if !when.is_finite()
            || when < 0.0
            || !offset.is_finite()
            || offset < 0.0
            || duration.is_some_and(|duration| !duration.is_finite() || duration < 0.0)
            || !loop_start.is_finite()
            || !loop_end.is_finite()
            || loop_start < 0.0
            || loop_end < 0.0
        {
            return false;
        }
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let NodeKind::BufferSource {
            channels,
            start,
            offset_seconds,
            duration_seconds,
            looped: looped_target,
            loop_start_seconds,
            loop_end_seconds,
            ..
        } = &mut node.kind
        else {
            return false;
        };
        if channels.is_empty() || start.is_some() {
            return false;
        }
        *start = Some(when);
        *offset_seconds = offset;
        *duration_seconds = duration;
        *looped_target = looped;
        *loop_start_seconds = loop_start;
        *loop_end_seconds = loop_end;
        true
    }

    pub(crate) fn set_biquad_type(&mut self, id: u64, filter_type: &str) -> bool {
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let NodeKind::Biquad {
            filter_type: target,
            ..
        } = &mut node.kind
        else {
            return false;
        };
        *target = match filter_type {
            "lowpass" => BiquadType::Lowpass,
            "highpass" => BiquadType::Highpass,
            "bandpass" => BiquadType::Bandpass,
            "notch" => BiquadType::Notch,
            "allpass" => BiquadType::Allpass,
            _ => return false,
        };
        true
    }

    pub(crate) fn start_node(&mut self, id: u64, when: Option<f64>) -> bool {
        let when = when.unwrap_or(self.current_time);
        if !when.is_finite() || when < 0.0 {
            return false;
        }
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        let (NodeKind::Oscillator { start, .. } | NodeKind::ConstantSource { start, .. }) =
            &mut node.kind
        else {
            return false;
        };
        if start.is_some() {
            return false;
        }
        *start = Some(when);
        true
    }

    pub(crate) fn stop_node(&mut self, id: u64, when: Option<f64>) -> bool {
        let when = when.unwrap_or(self.current_time);
        if !when.is_finite() || when < 0.0 {
            return false;
        }
        let Some(node) = self.nodes.get_mut(&id) else {
            return false;
        };
        match &mut node.kind {
            NodeKind::Oscillator { stop, .. }
            | NodeKind::ConstantSource { stop, .. }
            | NodeKind::BufferSource { stop, .. } => {
                *stop = (*stop).min(when);
                true
            }
            _ => false,
        }
    }

    fn output_count(&self, id: u64) -> usize {
        match self.nodes.get(&id).map(|node| &node.kind) {
            Some(NodeKind::ChannelSplitter { outputs }) => usize::from(*outputs),
            Some(_) => 1,
            None => 0,
        }
    }

    fn input_count(&self, id: u64) -> usize {
        match self.nodes.get(&id).map(|node| &node.kind) {
            Some(NodeKind::ChannelMerger { inputs }) => usize::from(*inputs),
            Some(_) => 1,
            None => 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn connect(&mut self, source: u64, destination: u64) -> bool {
        self.connect_ports(source, destination, 0, 0)
    }

    pub(crate) fn connect_ports(
        &mut self,
        source: u64,
        destination: u64,
        output: u8,
        input: u8,
    ) -> bool {
        if source == DESTINATION
            || !self.nodes.contains_key(&source)
            || !self.nodes.contains_key(&destination)
            || usize::from(output) >= self.output_count(source)
            || usize::from(input) >= self.input_count(destination)
        {
            return false;
        }
        let connection = Connection {
            output,
            destination,
            input,
        };
        let source_node = self.nodes.get(&source).expect("validated source");
        if source_node.outputs.contains(&connection) {
            return true;
        }
        if source == destination {
            if !matches!(source_node.kind, NodeKind::Delay { .. }) {
                return false;
            }
        } else if !self.is_delay(source)
            && !self.is_delay(destination)
            && self.path_without_delay_exists(destination, source)
        {
            // The new edge closes a cycle. Every return path must cross a DelayNode;
            // otherwise a combinational (zero-delay) feedback loop would be created.
            return false;
        }
        self.nodes
            .get_mut(&source)
            .expect("validated source")
            .outputs
            .insert(connection);
        true
    }

    pub(crate) fn connect_param(
        &mut self,
        source: u64,
        target: u64,
        output: u8,
        parameter: u8,
    ) -> bool {
        if source == DESTINATION
            || source == target
            || !self.nodes.contains_key(&source)
            || usize::from(output) >= self.output_count(source)
            || self.parameter(target, parameter).is_none()
        {
            return false;
        }
        let connection = ParamConnection {
            output,
            target,
            parameter,
        };
        let source_node = self.nodes.get(&source).expect("validated source");
        if source_node.param_outputs.contains(&connection) {
            return true;
        }
        if !self.is_delay(source)
            && !self.is_delay(target)
            && self.path_without_delay_exists(target, source)
        {
            return false;
        }
        self.nodes
            .get_mut(&source)
            .expect("validated source")
            .param_outputs
            .insert(connection);
        true
    }

    pub(crate) fn disconnect_param(
        &mut self,
        source: u64,
        target: u64,
        parameter: u8,
        output: Option<u8>,
    ) -> bool {
        if output.is_some_and(|output| usize::from(output) >= self.output_count(source))
            || self.parameter(target, parameter).is_none()
        {
            return false;
        }
        let Some(node) = self.nodes.get_mut(&source) else {
            return false;
        };
        node.param_outputs.retain(|connection| {
            !(connection.target == target
                && connection.parameter == parameter
                && output.is_none_or(|output| connection.output == output))
        });
        true
    }

    fn is_delay(&self, id: u64) -> bool {
        self.nodes
            .get(&id)
            .is_some_and(|node| matches!(node.kind, NodeKind::Delay { .. }))
    }

    pub(crate) fn disconnect(
        &mut self,
        source: u64,
        destination: Option<u64>,
        output: Option<u8>,
        input: Option<u8>,
    ) -> bool {
        if output.is_some_and(|output| usize::from(output) >= self.output_count(source))
            || destination.is_some_and(|destination| {
                !self.nodes.contains_key(&destination)
                    || input
                        .is_some_and(|input| usize::from(input) >= self.input_count(destination))
            })
        {
            return false;
        }
        let Some(node) = self.nodes.get_mut(&source) else {
            return false;
        };
        node.outputs.retain(|connection| {
            !(destination.is_none_or(|destination| connection.destination == destination)
                && output.is_none_or(|output| connection.output == output)
                && input.is_none_or(|input| connection.input == input))
        });
        true
    }

    /// Finds a return path that would close an algebraic loop. Delays may be the
    /// start or end of such a loop; this helper is only called when neither new-edge
    /// endpoint is a delay, so every interior node of the returned path is checked.
    fn path_without_delay_exists(&self, from: u64, target: u64) -> bool {
        let mut pending = vec![from];
        let mut visited = BTreeSet::new();
        while let Some(current) = pending.pop() {
            let Some(node) = self.nodes.get(&current) else {
                continue;
            };
            if node
                .outputs
                .iter()
                .any(|connection| connection.destination == target)
                || node
                    .param_outputs
                    .iter()
                    .any(|connection| connection.target == target)
            {
                return true;
            }
            for connection in &node.outputs {
                if !self.is_delay(connection.destination) && visited.insert(connection.destination)
                {
                    pending.push(connection.destination);
                }
            }
            for connection in &node.param_outputs {
                if !self.is_delay(connection.target) && visited.insert(connection.target) {
                    pending.push(connection.target);
                }
            }
        }
        false
    }

    #[allow(clippy::unnested_or_patterns)]
    fn parameter(&self, id: u64, which: u8) -> Option<&AudioParam> {
        match (&self.nodes.get(&id)?.kind, which) {
            (NodeKind::Gain { gain }, GAIN_PARAM)
            | (
                NodeKind::Oscillator {
                    frequency: gain, ..
                },
                FREQUENCY_PARAM,
            )
            | (NodeKind::ConstantSource { offset: gain, .. }, OFFSET_PARAM)
            | (
                NodeKind::BufferSource {
                    playback_rate: gain,
                    ..
                },
                PLAYBACK_RATE_PARAM,
            )
            | (
                NodeKind::Delay {
                    delay_time: gain, ..
                },
                GAIN_PARAM,
            )
            | (
                NodeKind::Biquad {
                    frequency: gain, ..
                },
                FREQUENCY_PARAM,
            )
            | (NodeKind::Biquad { q: gain, .. }, Q_PARAM)
            | (NodeKind::Biquad { detune: gain, .. }, DETUNE_PARAM)
            | (NodeKind::StereoPanner { pan: gain }, PAN_PARAM)
            | (
                NodeKind::DynamicsCompressor {
                    threshold: gain, ..
                },
                THRESHOLD_PARAM,
            )
            | (NodeKind::DynamicsCompressor { knee: gain, .. }, KNEE_PARAM)
            | (NodeKind::DynamicsCompressor { ratio: gain, .. }, RATIO_PARAM)
            | (NodeKind::DynamicsCompressor { attack: gain, .. }, ATTACK_PARAM)
            | (NodeKind::DynamicsCompressor { release: gain, .. }, RELEASE_PARAM) => Some(gain),
            _ => None,
        }
    }

    #[allow(clippy::unnested_or_patterns)]
    fn parameter_mut(&mut self, id: u64, which: u8) -> Option<&mut AudioParam> {
        match (&mut self.nodes.get_mut(&id)?.kind, which) {
            (NodeKind::Gain { gain }, GAIN_PARAM)
            | (
                NodeKind::Oscillator {
                    frequency: gain, ..
                },
                FREQUENCY_PARAM,
            )
            | (NodeKind::ConstantSource { offset: gain, .. }, OFFSET_PARAM)
            | (
                NodeKind::BufferSource {
                    playback_rate: gain,
                    ..
                },
                PLAYBACK_RATE_PARAM,
            )
            | (
                NodeKind::Delay {
                    delay_time: gain, ..
                },
                GAIN_PARAM,
            )
            | (
                NodeKind::Biquad {
                    frequency: gain, ..
                },
                FREQUENCY_PARAM,
            )
            | (NodeKind::Biquad { q: gain, .. }, Q_PARAM)
            | (NodeKind::Biquad { detune: gain, .. }, DETUNE_PARAM)
            | (NodeKind::StereoPanner { pan: gain }, PAN_PARAM)
            | (
                NodeKind::DynamicsCompressor {
                    threshold: gain, ..
                },
                THRESHOLD_PARAM,
            )
            | (NodeKind::DynamicsCompressor { knee: gain, .. }, KNEE_PARAM)
            | (NodeKind::DynamicsCompressor { ratio: gain, .. }, RATIO_PARAM)
            | (NodeKind::DynamicsCompressor { attack: gain, .. }, ATTACK_PARAM)
            | (NodeKind::DynamicsCompressor { release: gain, .. }, RELEASE_PARAM) => Some(gain),
            _ => None,
        }
    }

    pub(crate) fn param_value(&self, id: u64, which: u8) -> Option<f64> {
        self.parameter(id, which)
            .map(|parameter| parameter.value_at(self.current_time))
    }

    pub(crate) fn set_param_value(&mut self, id: u64, which: u8, value: f64) -> bool {
        if !value.is_finite() {
            return false;
        }
        let now = self.current_time;
        let Some(parameter) = self.parameter_mut(id, which) else {
            return false;
        };
        parameter.set_base(value, now);
        true
    }

    pub(crate) fn schedule_param(
        &mut self,
        id: u64,
        which: u8,
        kind: u8,
        time: f64,
        value: f64,
        time_constant: f64,
    ) -> bool {
        if !time.is_finite()
            || time < 0.0
            || !value.is_finite()
            || !time_constant.is_finite()
            || time_constant <= 0.0
            || (kind == 2 && value <= 0.0)
        {
            return false;
        }
        let event = match kind {
            0 => Automation::Set { time, value },
            1 => Automation::Linear { time, value },
            2 => Automation::Exponential { time, value },
            3 => Automation::Target {
                time,
                value,
                time_constant,
            },
            _ => return false,
        };
        let Some(parameter) = self.parameter_mut(id, which) else {
            return false;
        };
        parameter.push(event);
        true
    }

    pub(crate) fn cancel_scheduled(&mut self, id: u64, which: u8, time: f64) -> bool {
        if !time.is_finite() || time < 0.0 {
            return false;
        }
        let Some(parameter) = self.parameter_mut(id, which) else {
            return false;
        };
        parameter.events.retain(|event| event.time() < time);
        true
    }

    pub(crate) fn cancel_and_hold(&mut self, id: u64, which: u8, time: f64) -> bool {
        if !time.is_finite() || time < 0.0 {
            return false;
        }
        let Some(parameter) = self.parameter_mut(id, which) else {
            return false;
        };
        let held = parameter.value_at(time);
        parameter.events.retain(|event| event.time() < time);
        parameter.push(Automation::Set { time, value: held });
        true
    }

    /// Delays on a cycle are recurrence boundaries. Their output is read from
    /// history before this sample's input is stored, so incoming edges to those
    /// Delays must not participate in the per-sample dependency order.
    fn feedback_delays(&self) -> BTreeSet<u64> {
        self.nodes
            .iter()
            .filter_map(|(id, node)| {
                if !matches!(node.kind, NodeKind::Delay { .. }) {
                    return None;
                }
                (node
                    .outputs
                    .iter()
                    .any(|connection| self.path_exists(connection.destination, *id))
                    || node
                        .param_outputs
                        .iter()
                        .any(|connection| self.path_exists(connection.target, *id)))
                .then_some(*id)
            })
            .collect()
    }

    fn path_exists(&self, from: u64, target: u64) -> bool {
        let mut pending = vec![from];
        let mut visited = BTreeSet::new();
        while let Some(current) = pending.pop() {
            let Some(node) = self.nodes.get(&current) else {
                continue;
            };
            if current == target
                || node
                    .outputs
                    .iter()
                    .any(|connection| connection.destination == target)
                || node
                    .param_outputs
                    .iter()
                    .any(|connection| connection.target == target)
            {
                return true;
            }
            for connection in &node.outputs {
                if visited.insert(connection.destination) {
                    pending.push(connection.destination);
                }
            }
            for connection in &node.param_outputs {
                if visited.insert(connection.target) {
                    pending.push(connection.target);
                }
            }
        }
        false
    }

    fn topological_order(&self, feedback_delays: &BTreeSet<u64>) -> Option<Vec<u64>> {
        let mut incoming: HashMap<u64, usize> =
            self.nodes.keys().map(|id| (*id, 0_usize)).collect();
        for node in self.nodes.values() {
            for connection in &node.outputs {
                if !feedback_delays.contains(&connection.destination) {
                    *incoming.get_mut(&connection.destination)? += 1;
                }
            }
            for connection in &node.param_outputs {
                if !feedback_delays.contains(&connection.target) {
                    *incoming.get_mut(&connection.target)? += 1;
                }
            }
        }
        let mut ready: BTreeSet<u64> = incoming
            .iter()
            .filter_map(|(id, count)| (*count == 0).then_some(*id))
            .collect();
        let mut ordered = Vec::with_capacity(self.nodes.len());
        while let Some(id) = ready.pop_first() {
            ordered.push(id);
            for connection in &self.nodes.get(&id)?.outputs {
                if feedback_delays.contains(&connection.destination) {
                    continue;
                }
                let count = incoming.get_mut(&connection.destination)?;
                *count = count.checked_sub(1)?;
                if *count == 0 {
                    ready.insert(connection.destination);
                }
            }
            for connection in &self.nodes.get(&id)?.param_outputs {
                if feedback_delays.contains(&connection.target) {
                    continue;
                }
                let count = incoming.get_mut(&connection.target)?;
                *count = count.checked_sub(1)?;
                if *count == 0 {
                    ready.insert(connection.target);
                }
            }
        }
        (ordered.len() == self.nodes.len()).then_some(ordered)
    }

    /// Computes each node output's channel count. Layout-preserving processors use
    /// the maximum incoming channel count like Web Audio's "max" mode. The monotone
    /// fixed point also resolves feedback loops that contain a stereo or multichannel
    /// producer.
    fn output_channel_counts(&self) -> Vec<usize> {
        let max_id = usize::try_from(self.next_node).unwrap_or(self.nodes.len().saturating_add(1));
        let mut counts = vec![1_usize; max_id];
        for (id, node) in &self.nodes {
            let Some(slot) = counts.get_mut(usize::try_from(*id).unwrap_or(max_id)) else {
                continue;
            };
            *slot = match &node.kind {
                NodeKind::BufferSource { channels, .. } => channels.len().clamp(1, MAX_CHANNELS),
                NodeKind::StereoPanner { .. }
                | NodeKind::MediaElementSource { .. }
                | NodeKind::Destination => 2,
                NodeKind::ChannelMerger { inputs } => usize::from(*inputs),
                _ => 1,
            };
        }
        loop {
            let mut changed = false;
            for (id, node) in &self.nodes {
                let preserving = matches!(
                    node.kind,
                    NodeKind::Gain { .. }
                        | NodeKind::Delay { .. }
                        | NodeKind::Biquad { .. }
                        | NodeKind::DynamicsCompressor { .. }
                        | NodeKind::WaveShaper { .. }
                );
                let convolver = matches!(node.kind, NodeKind::Convolver { .. });
                if !preserving && !convolver {
                    continue;
                }
                let mut maximum_input = 1_usize;
                for (source, source_node) in &self.nodes {
                    for connection in &source_node.outputs {
                        if connection.destination != *id {
                            continue;
                        }
                        maximum_input = maximum_input.max(self.source_output_channels(
                            *source,
                            connection.output,
                            &counts,
                        ));
                    }
                }
                let computed = layout_channel_count(node.layout, maximum_input);
                let wanted = if let NodeKind::Convolver { impulse, .. } = &node.kind {
                    if impulse.is_empty() || (impulse.len() == 1 && computed == 1) {
                        1
                    } else {
                        2
                    }
                } else {
                    computed
                };
                let slot = usize::try_from(*id).unwrap_or(max_id);
                if slot < counts.len() && counts[slot] < wanted {
                    counts[slot] = wanted;
                    changed = true;
                }
            }
            if !changed {
                return counts;
            }
        }
    }

    fn source_output_channels(&self, source: u64, _output: u8, counts: &[usize]) -> usize {
        if self
            .nodes
            .get(&source)
            .is_some_and(|node| matches!(node.kind, NodeKind::ChannelSplitter { .. }))
        {
            1
        } else {
            usize::try_from(source)
                .ok()
                .and_then(|slot| counts.get(slot).copied())
                .unwrap_or(1)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn connection_frame(
        &self,
        connection: IncomingConnection,
        values: &[AudioFrame],
        splitter_values: &HashMap<u64, AudioFrame>,
        channel_counts: &[usize],
    ) -> (AudioFrame, usize) {
        let slot = usize::try_from(connection.source).unwrap_or(usize::MAX);
        if self
            .nodes
            .get(&connection.source)
            .is_some_and(|node| matches!(node.kind, NodeKind::ChannelSplitter { .. }))
        {
            let mut frame = [0.0_f64; MAX_CHANNELS];
            frame[0] = splitter_values
                .get(&connection.source)
                .and_then(|ports| ports.get(usize::from(connection.output)))
                .copied()
                .unwrap_or(0.0);
            return (frame, 1);
        }
        (
            values.get(slot).copied().unwrap_or([0.0; MAX_CHANNELS]),
            channel_counts.get(slot).copied().unwrap_or(1),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn mixed_input(
        &self,
        node: u64,
        input: Option<u8>,
        target_channels: usize,
        interpretation: ChannelInterpretation,
        incoming: &HashMap<u64, Vec<IncomingConnection>>,
        values: &[AudioFrame],
        splitter_values: &HashMap<u64, AudioFrame>,
        channel_counts: &[usize],
    ) -> AudioFrame {
        let mut mixed = [0.0_f64; MAX_CHANNELS];
        for connection in incoming.get(&node).into_iter().flatten() {
            if input.is_some_and(|input| connection.input != input) {
                continue;
            }
            let (source, source_channels) =
                self.connection_frame(*connection, values, splitter_values, channel_counts);
            mix_into(
                &mut mixed,
                &source,
                source_channels,
                target_channels,
                interpretation,
            );
        }
        mixed
    }

    #[allow(clippy::too_many_arguments)]
    fn modulation_sum(
        &self,
        target: u64,
        parameter: u8,
        incoming: &HashMap<(u64, u8), Vec<IncomingConnection>>,
        values: &[AudioFrame],
        splitter_values: &HashMap<u64, AudioFrame>,
        channel_counts: &[usize],
    ) -> f64 {
        let mut mono = [0.0_f64; MAX_CHANNELS];
        for connection in incoming.get(&(target, parameter)).into_iter().flatten() {
            let (source, channels) =
                self.connection_frame(*connection, values, splitter_values, channel_counts);
            mix_into(
                &mut mono,
                &source,
                channels,
                1,
                ChannelInterpretation::Speakers,
            );
        }
        mono[0]
    }

    /// Renders interleaved stereo PCM at 48 kHz. Empty output means the graph has no
    /// started source and should not be added to the offline mix.
    #[cfg(test)]
    #[allow(
        clippy::too_many_lines,
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub(crate) fn render(&self, seconds: f64) -> Result<Vec<f32>, String> {
        self.render_with_inputs(seconds, &HashMap::new())
    }

    #[allow(
        clippy::too_many_lines,
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub(crate) fn render_with_inputs(
        &self,
        seconds: f64,
        inputs: &HashMap<i64, Vec<f32>>,
    ) -> Result<Vec<f32>, String> {
        if !seconds.is_finite() || seconds <= 0.0 {
            return Err("Web Audio duration must be finite and positive".to_owned());
        }
        let active_source = self.nodes.values().any(|node| match node.kind {
            NodeKind::Oscillator { start, stop, .. }
            | NodeKind::ConstantSource { start, stop, .. }
            | NodeKind::BufferSource { start, stop, .. } => {
                start.is_some_and(|start| start < stop && start < seconds)
            }
            NodeKind::Gain { .. }
            | NodeKind::Delay { .. }
            | NodeKind::Biquad { .. }
            | NodeKind::StereoPanner { .. }
            | NodeKind::ChannelSplitter { .. }
            | NodeKind::ChannelMerger { .. }
            | NodeKind::DynamicsCompressor { .. }
            | NodeKind::Convolver { .. }
            | NodeKind::Destination => false,
            NodeKind::WaveShaper { ref curve, .. } => {
                !curve.is_empty() && waveshaper_curve_value(0.0, curve).abs() > 0.0
            }
            NodeKind::MediaElementSource { .. } => true,
        });
        if !active_source {
            return Ok(Vec::new());
        }
        let feedback_delays = self.feedback_delays();
        let ordered = self
            .topological_order(&feedback_delays)
            .ok_or_else(|| "Web Audio graph contains a cycle".to_owned())?;
        let mut incoming: HashMap<u64, Vec<IncomingConnection>> =
            self.nodes.keys().map(|id| (*id, Vec::new())).collect();
        for (source, node) in &self.nodes {
            for connection in &node.outputs {
                incoming
                    .get_mut(&connection.destination)
                    .ok_or_else(|| "Web Audio connection has no destination".to_owned())?
                    .push(IncomingConnection {
                        source: *source,
                        output: connection.output,
                        input: connection.input,
                    });
            }
        }
        let mut parameter_incoming = HashMap::<(u64, u8), Vec<IncomingConnection>>::new();
        for (source, node) in &self.nodes {
            for connection in &node.param_outputs {
                if feedback_delays.contains(&connection.target) {
                    return Err(
                        "AudioParam modulation of a feedback DelayNode is unsupported".to_owned(),
                    );
                }
                parameter_incoming
                    .entry((connection.target, connection.parameter))
                    .or_default()
                    .push(IncomingConnection {
                        source: *source,
                        output: connection.output,
                        input: 0,
                    });
            }
        }
        let channel_counts = self.output_channel_counts();
        let max_id = usize::try_from(self.next_node).map_err(|_| "Web Audio node id overflow")?;
        let samples = (seconds * f64::from(SAMPLE_RATE)).round();
        if !samples.is_finite() || samples <= 0.0 || samples > 2_147_483_648.0 {
            return Err("Web Audio duration is outside the supported sample range".to_owned());
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let sample_count = samples as usize;
        let mut phases = vec![0.0_f64; max_id];
        let mut buffer_positions = vec![0.0_f64; max_id];
        let mut buffer_consumed = vec![0.0_f64; max_id];
        let mut buffer_started = vec![false; max_id];
        let mut delay_lines = HashMap::<u64, VecDeque<AudioFrame>>::new();
        for (id, node) in &self.nodes {
            if let NodeKind::Delay {
                max_delay_seconds, ..
            } = node.kind
            {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let capacity = (max_delay_seconds * f64::from(SAMPLE_RATE)).ceil() as usize + 2;
                delay_lines.insert(*id, VecDeque::from(vec![[0.0; MAX_CHANNELS]; capacity]));
            }
        }
        let mut biquad_states = HashMap::<u64, [[f64; 2]; MAX_CHANNELS]>::new();
        let mut compressor_states = HashMap::<u64, CompressorState>::new();
        let fft_tables = FftTables::new(CONVOLVER_FFT_SIZE);
        let mut convolver_states = HashMap::<u64, ConvolverState>::new();
        let mut waveshaper_states = HashMap::<u64, Vec<WaveShaperChannelState>>::new();
        for (id, node) in &self.nodes {
            if matches!(node.kind, NodeKind::DynamicsCompressor { .. }) {
                compressor_states.insert(*id, CompressorState::new());
            }
            if let NodeKind::Convolver {
                impulse, normalize, ..
            } = &node.kind
            {
                let maximum_input = incoming[id]
                    .iter()
                    .map(|connection| {
                        self.source_output_channels(
                            connection.source,
                            connection.output,
                            &channel_counts,
                        )
                    })
                    .max()
                    .unwrap_or(1);
                let input_channels = layout_channel_count(node.layout, maximum_input);
                convolver_states.insert(
                    *id,
                    ConvolverState::new(impulse, *normalize, input_channels, &fft_tables),
                );
            }
            if let NodeKind::WaveShaper { oversample, .. } = &node.kind {
                let slot = usize::try_from(*id).unwrap_or(usize::MAX);
                let channels = channel_counts.get(slot).copied().unwrap_or(1);
                waveshaper_states.insert(
                    *id,
                    (0..channels)
                        .map(|_| WaveShaperChannelState::new(*oversample))
                        .collect(),
                );
            }
        }
        let mut values = vec![[0.0_f64; MAX_CHANNELS]; max_id];
        let mut splitter_values = HashMap::<u64, AudioFrame>::new();
        for (id, node) in &self.nodes {
            if matches!(node.kind, NodeKind::ChannelSplitter { .. }) {
                splitter_values.insert(*id, [0.0; MAX_CHANNELS]);
            }
        }
        let mut output = Vec::with_capacity(sample_count.saturating_mul(2));
        let mut k_rate_modulation = HashMap::<(u64, u8), f64>::new();
        for index in 0..sample_count {
            #[allow(clippy::cast_precision_loss)]
            let time = index as f64 / f64::from(SAMPLE_RATE);
            for &id in &feedback_delays {
                #[allow(clippy::cast_possible_truncation)]
                let slot = id as usize;
                let NodeKind::Delay {
                    ref delay_time,
                    max_delay_seconds,
                } = self.nodes.get(&id).expect("feedback delay").kind
                else {
                    unreachable!("feedback delay must be a DelayNode");
                };
                values[slot] = delayed_sample(
                    delay_lines.get(&id).expect("initialized delay"),
                    delay_time.value_at(time),
                    max_delay_seconds,
                    true,
                );
            }
            for &id in &ordered {
                if feedback_delays.contains(&id) {
                    continue;
                }
                #[allow(clippy::cast_possible_truncation)]
                let slot = id as usize;
                let ordered_node = self.nodes.get(&id).expect("ordered node");
                let layout = ordered_node.layout;
                let sample = match &ordered_node.kind {
                    NodeKind::Destination => self.mixed_input(
                        id,
                        None,
                        usize::from(layout.channel_count),
                        layout.interpretation,
                        &incoming,
                        &values,
                        &splitter_values,
                        &channel_counts,
                    ),
                    NodeKind::Gain { gain } => {
                        let channels = channel_counts[slot];
                        let mut frame = self.mixed_input(
                            id,
                            None,
                            channels,
                            layout.interpretation,
                            &incoming,
                            &values,
                            &splitter_values,
                            &channel_counts,
                        );
                        let gain = gain.value_at(time)
                            + self.modulation_sum(
                                id,
                                GAIN_PARAM,
                                &parameter_incoming,
                                &values,
                                &splitter_values,
                                &channel_counts,
                            );
                        for sample in frame.iter_mut().take(channels) {
                            *sample *= gain;
                        }
                        frame
                    }
                    NodeKind::ConstantSource {
                        offset,
                        start,
                        stop,
                    } => {
                        let mut frame = [0.0_f64; MAX_CHANNELS];
                        if start.is_some_and(|start| time >= start && time < *stop) {
                            frame[0] = offset.value_at(time)
                                + self.modulation_sum(
                                    id,
                                    OFFSET_PARAM,
                                    &parameter_incoming,
                                    &values,
                                    &splitter_values,
                                    &channel_counts,
                                );
                        }
                        frame
                    }
                    NodeKind::Oscillator {
                        wave,
                        frequency,
                        start,
                        stop,
                    } => {
                        let mut frame = [0.0_f64; MAX_CHANNELS];
                        if start.is_some_and(|start| time >= start && time < *stop) {
                            let phase = phases[slot];
                            let normalized = phase / std::f64::consts::TAU;
                            frame[0] = match wave {
                                Wave::Sine => phase.sin(),
                                Wave::Square => {
                                    if phase.sin() >= 0.0 {
                                        1.0
                                    } else {
                                        -1.0
                                    }
                                }
                                Wave::Sawtooth => 2.0 * normalized.fract() - 1.0,
                                Wave::Triangle => {
                                    2.0 * (2.0 * normalized.fract() - 1.0).abs() - 1.0
                                }
                            };
                            let frequency = frequency.value_at(time)
                                + self.modulation_sum(
                                    id,
                                    FREQUENCY_PARAM,
                                    &parameter_incoming,
                                    &values,
                                    &splitter_values,
                                    &channel_counts,
                                );
                            phases[slot] = (phase
                                + std::f64::consts::TAU * frequency / f64::from(SAMPLE_RATE))
                                % std::f64::consts::TAU;
                        }
                        frame
                    }
                    NodeKind::BufferSource {
                        channels,
                        sample_rate,
                        playback_rate,
                        start,
                        stop,
                        offset_seconds,
                        duration_seconds,
                        looped,
                        loop_start_seconds,
                        loop_end_seconds,
                    } => {
                        let active = start.is_some_and(|start| time >= start && time < *stop)
                            && duration_seconds
                                .is_none_or(|duration| buffer_consumed[slot] < duration)
                            && !channels.is_empty();
                        let mut frame = [0.0_f64; MAX_CHANNELS];
                        if active {
                            if !buffer_started[slot] {
                                buffer_positions[slot] = offset_seconds * sample_rate;
                                buffer_started[slot] = true;
                            }
                            let length = channels[0].len();
                            let length_seconds = length as f64 / sample_rate;
                            let mut start_frame =
                                loop_start_seconds.clamp(0.0, length_seconds) * sample_rate;
                            let mut end_frame = if loop_end_seconds > loop_start_seconds
                                && *loop_end_seconds <= length_seconds
                            {
                                loop_end_seconds * sample_rate
                            } else {
                                length as f64
                            };
                            if end_frame <= start_frame + 1.0 {
                                start_frame = 0.0;
                                end_frame = length as f64;
                            }
                            let mut position = buffer_positions[slot];
                            if *looped && position >= end_frame {
                                position = start_frame
                                    + (position - end_frame) % (end_frame - start_frame);
                            }
                            if (0.0..length as f64).contains(&position) {
                                let base = position.floor();
                                let fraction = position - base;
                                let next = if *looped && base + 1.0 >= end_frame {
                                    start_frame.floor()
                                } else {
                                    base + 1.0
                                };
                                for (channel, samples) in channels.iter().enumerate() {
                                    let read = |frame: f64| {
                                        usize::try_from(frame as u64)
                                            .ok()
                                            .and_then(|index| samples.get(index))
                                            .copied()
                                            .unwrap_or(0.0)
                                    };
                                    let first = read(base);
                                    frame[channel] = first + (read(next) - first) * fraction;
                                }
                            }
                            let playback_rate = playback_rate.value_at(time)
                                + self.modulation_sum(
                                    id,
                                    PLAYBACK_RATE_PARAM,
                                    &parameter_incoming,
                                    &values,
                                    &splitter_values,
                                    &channel_counts,
                                );
                            buffer_positions[slot] =
                                position + playback_rate * sample_rate / f64::from(SAMPLE_RATE);
                            buffer_consumed[slot] += 1.0 / f64::from(SAMPLE_RATE);
                        }
                        frame
                    }
                    NodeKind::Delay {
                        delay_time,
                        max_delay_seconds,
                    } => {
                        let channels = channel_counts[slot];
                        let input = self.mixed_input(
                            id,
                            None,
                            channels,
                            layout.interpretation,
                            &incoming,
                            &values,
                            &splitter_values,
                            &channel_counts,
                        );
                        let history = delay_lines.get_mut(&id).expect("initialized delay");
                        history.push_front(input);
                        history.pop_back();
                        delayed_sample(
                            history,
                            delay_time.value_at(time)
                                + self.modulation_sum(
                                    id,
                                    0,
                                    &parameter_incoming,
                                    &values,
                                    &splitter_values,
                                    &channel_counts,
                                ),
                            *max_delay_seconds,
                            false,
                        )
                    }
                    NodeKind::Biquad {
                        filter_type,
                        frequency,
                        q,
                        detune,
                    } => {
                        let channels = channel_counts[slot];
                        let input = self.mixed_input(
                            id,
                            None,
                            channels,
                            layout.interpretation,
                            &incoming,
                            &values,
                            &splitter_values,
                            &channel_counts,
                        );
                        let coefficients = biquad_coefficients(
                            *filter_type,
                            frequency.value_at(time)
                                + self.modulation_sum(
                                    id,
                                    FREQUENCY_PARAM,
                                    &parameter_incoming,
                                    &values,
                                    &splitter_values,
                                    &channel_counts,
                                ),
                            q.value_at(time)
                                + self.modulation_sum(
                                    id,
                                    Q_PARAM,
                                    &parameter_incoming,
                                    &values,
                                    &splitter_values,
                                    &channel_counts,
                                ),
                            detune.value_at(time)
                                + self.modulation_sum(
                                    id,
                                    DETUNE_PARAM,
                                    &parameter_incoming,
                                    &values,
                                    &splitter_values,
                                    &channel_counts,
                                ),
                        );
                        let states = biquad_states.entry(id).or_insert([[0.0; 2]; MAX_CHANNELS]);
                        let mut filtered = [0.0_f64; MAX_CHANNELS];
                        for channel in 0..channels {
                            let state = &mut states[channel];
                            let output = coefficients[0] * input[channel] + state[0];
                            state[0] = coefficients[1] * input[channel] - coefficients[3] * output
                                + state[1];
                            state[1] = coefficients[2] * input[channel] - coefficients[4] * output;
                            filtered[channel] = output;
                        }
                        filtered
                    }
                    NodeKind::DynamicsCompressor {
                        threshold,
                        knee,
                        ratio,
                        attack,
                        release,
                    } => {
                        let channels = channel_counts[slot];
                        let input = self.mixed_input(
                            id,
                            None,
                            channels,
                            layout.interpretation,
                            &incoming,
                            &values,
                            &splitter_values,
                            &channel_counts,
                        );
                        #[allow(clippy::cast_precision_loss)]
                        let parameter_time = (index / 128 * 128) as f64 / f64::from(SAMPLE_RATE);
                        let mut effective = |parameter: u8, value: &AudioParam| {
                            let key = (id, parameter);
                            let modulation = if index % 128 == 0 {
                                let modulation = self.modulation_sum(
                                    id,
                                    parameter,
                                    &parameter_incoming,
                                    &values,
                                    &splitter_values,
                                    &channel_counts,
                                );
                                k_rate_modulation.insert(key, modulation);
                                modulation
                            } else {
                                k_rate_modulation.get(&key).copied().unwrap_or(0.0)
                            };
                            value.value_at(parameter_time) + modulation
                        };
                        let parameters = [
                            effective(THRESHOLD_PARAM, threshold),
                            effective(KNEE_PARAM, knee),
                            effective(RATIO_PARAM, ratio),
                            effective(ATTACK_PARAM, attack),
                            effective(RELEASE_PARAM, release),
                        ];
                        let state = compressor_states
                            .get_mut(&id)
                            .expect("initialized compressor");
                        let (output, reduction) = state.process(input, channels, index, parameters);
                        ordered_node.reduction.set(reduction);
                        output
                    }
                    NodeKind::Convolver { .. } => {
                        let state = convolver_states
                            .get_mut(&id)
                            .expect("initialized convolver");
                        let input_channels = state.input_channels;
                        let input = self.mixed_input(
                            id,
                            None,
                            input_channels,
                            layout.interpretation,
                            &incoming,
                            &values,
                            &splitter_values,
                            &channel_counts,
                        );
                        state.process(input, index, &fft_tables)
                    }
                    NodeKind::WaveShaper { curve, .. } => {
                        let channels = channel_counts[slot];
                        let input = self.mixed_input(
                            id,
                            None,
                            channels,
                            layout.interpretation,
                            &incoming,
                            &values,
                            &splitter_values,
                            &channel_counts,
                        );
                        let states = waveshaper_states
                            .get_mut(&id)
                            .expect("initialized wave shaper");
                        let mut output = [0.0_f64; MAX_CHANNELS];
                        for channel in 0..channels {
                            output[channel] = states[channel].process(input[channel], curve);
                        }
                        output
                    }
                    NodeKind::StereoPanner { pan } => {
                        let maximum_input = incoming[&id]
                            .iter()
                            .map(|connection| {
                                self.connection_frame(
                                    *connection,
                                    &values,
                                    &splitter_values,
                                    &channel_counts,
                                )
                                .1
                            })
                            .max()
                            .unwrap_or(1);
                        let input_channels = match layout.mode {
                            ChannelCountMode::ClampedMax => {
                                maximum_input.min(usize::from(layout.channel_count))
                            }
                            ChannelCountMode::Explicit => usize::from(layout.channel_count),
                            ChannelCountMode::Max => maximum_input.min(2),
                        };
                        let input = self.mixed_input(
                            id,
                            None,
                            input_channels,
                            layout.interpretation,
                            &incoming,
                            &values,
                            &splitter_values,
                            &channel_counts,
                        );
                        let pan = (pan.value_at(time)
                            + self.modulation_sum(
                                id,
                                PAN_PARAM,
                                &parameter_incoming,
                                &values,
                                &splitter_values,
                                &channel_counts,
                            ))
                        .clamp(-1.0, 1.0);
                        if input_channels == 2 {
                            let x = if pan <= 0.0 { pan + 1.0 } else { pan };
                            let angle = x * std::f64::consts::FRAC_PI_2;
                            let gain_left = angle.cos();
                            let gain_right = angle.sin();
                            if pan <= 0.0 {
                                [
                                    input[0] + input[1] * gain_left,
                                    input[1] * gain_right,
                                    0.0,
                                    0.0,
                                    0.0,
                                    0.0,
                                ]
                            } else {
                                [
                                    input[0] * gain_left,
                                    input[1] + input[0] * gain_right,
                                    0.0,
                                    0.0,
                                    0.0,
                                    0.0,
                                ]
                            }
                        } else {
                            let angle = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
                            [
                                input[0] * angle.cos(),
                                input[0] * angle.sin(),
                                0.0,
                                0.0,
                                0.0,
                                0.0,
                            ]
                        }
                    }
                    NodeKind::ChannelSplitter { outputs } => {
                        let input = self.mixed_input(
                            id,
                            None,
                            usize::from(*outputs),
                            ChannelInterpretation::Discrete,
                            &incoming,
                            &values,
                            &splitter_values,
                            &channel_counts,
                        );
                        splitter_values.insert(id, input);
                        [0.0; MAX_CHANNELS]
                    }
                    NodeKind::ChannelMerger { inputs } => {
                        let mut merged = [0.0_f64; MAX_CHANNELS];
                        for (input, merged_channel) in
                            merged.iter_mut().take(usize::from(*inputs)).enumerate()
                        {
                            #[allow(clippy::cast_possible_truncation)]
                            let mono = self.mixed_input(
                                id,
                                Some(input as u8),
                                1,
                                layout.interpretation,
                                &incoming,
                                &values,
                                &splitter_values,
                                &channel_counts,
                            );
                            *merged_channel = mono[0];
                        }
                        merged
                    }
                    NodeKind::MediaElementSource { element } => inputs
                        .get(element)
                        .and_then(|samples| {
                            let offset = index.checked_mul(2)?;
                            Some([
                                f64::from(*samples.get(offset)?),
                                f64::from(*samples.get(offset + 1)?),
                                0.0,
                                0.0,
                                0.0,
                                0.0,
                            ])
                        })
                        .unwrap_or([0.0; MAX_CHANNELS]),
                };
                values[slot] = sample;
            }
            for &id in &feedback_delays {
                #[allow(clippy::cast_possible_truncation)]
                let slot = id as usize;
                let layout = self.nodes.get(&id).expect("feedback delay").layout;
                let input = self.mixed_input(
                    id,
                    None,
                    channel_counts[slot],
                    layout.interpretation,
                    &incoming,
                    &values,
                    &splitter_values,
                    &channel_counts,
                );
                let history = delay_lines.get_mut(&id).expect("initialized delay");
                history.push_front(input);
                history.pop_back();
            }
            #[allow(clippy::cast_possible_truncation)]
            let left = values[DESTINATION as usize][0] as f32;
            #[allow(clippy::cast_possible_truncation)]
            let right = values[DESTINATION as usize][1] as f32;
            output.extend_from_slice(&[left, right]);
        }
        Ok(output)
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct FftSample {
    real: f64,
    imag: f64,
}

impl FftSample {
    fn multiply(self, other: Self) -> Self {
        Self {
            real: self.real * other.real - self.imag * other.imag,
            imag: self.real * other.imag + self.imag * other.real,
        }
    }

    fn add_assign(&mut self, other: Self) {
        self.real += other.real;
        self.imag += other.imag;
    }
}

struct FftTables {
    forward_twiddles: Vec<Vec<FftSample>>,
    size: usize,
}

impl FftTables {
    #[allow(clippy::cast_precision_loss)]
    fn new(size: usize) -> Self {
        let mut forward_twiddles = Vec::new();
        let mut length = 2_usize;
        while length <= size {
            let angle = -std::f64::consts::TAU / length as f64;
            forward_twiddles.push(
                (0..length / 2)
                    .map(|index| {
                        let phase = angle * index as f64;
                        FftSample {
                            real: phase.cos(),
                            imag: phase.sin(),
                        }
                    })
                    .collect(),
            );
            length *= 2;
        }
        Self {
            forward_twiddles,
            size,
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn transform(&self, samples: &mut [FftSample], inverse: bool) {
        debug_assert_eq!(samples.len(), self.size);
        let mut destination = 0_usize;
        for source in 1..self.size {
            let mut bit = self.size >> 1;
            while destination & bit != 0 {
                destination ^= bit;
                bit >>= 1;
            }
            destination ^= bit;
            if source < destination {
                samples.swap(source, destination);
            }
        }
        for (stage, twiddles) in self.forward_twiddles.iter().enumerate() {
            let length = 2_usize << stage;
            let half = length / 2;
            for start in (0..self.size).step_by(length) {
                for index in 0..half {
                    let twiddle = twiddles[index];
                    let twiddle = if inverse {
                        FftSample {
                            real: twiddle.real,
                            imag: -twiddle.imag,
                        }
                    } else {
                        twiddle
                    };
                    let even = samples[start + index];
                    let odd = samples[start + index + half].multiply(twiddle);
                    samples[start + index] = FftSample {
                        real: even.real + odd.real,
                        imag: even.imag + odd.imag,
                    };
                    samples[start + index + half] = FftSample {
                        real: even.real - odd.real,
                        imag: even.imag - odd.imag,
                    };
                }
            }
        }
        if inverse {
            let scale = 1.0 / self.size as f64;
            for sample in samples {
                sample.real *= scale;
                sample.imag *= scale;
            }
        }
    }
}

const CONVOLVER_BLOCK_SIZE: usize = 128;
const CONVOLVER_FFT_SIZE: usize = 256;

#[derive(Clone, Copy, Debug)]
struct ConvolverPath {
    input: usize,
    impulse: usize,
    output: usize,
}

#[derive(Clone, Debug)]
struct ConvolverState {
    impulse: Vec<Vec<f64>>,
    input_channels: usize,
    output_channels: usize,
    paths: Vec<ConvolverPath>,
    input_history: Vec<Vec<f64>>,
    input_blocks: Vec<Vec<FftSample>>,
    tail_spectra: Vec<Vec<Vec<FftSample>>>,
    spectrum_queue: Vec<Vec<Vec<FftSample>>>,
    block_output: Vec<Vec<f64>>,
    overlap: Vec<Vec<f64>>,
}

impl ConvolverState {
    #[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
    fn new(
        impulse: &[Vec<f64>],
        normalize: bool,
        input_channels: usize,
        tables: &FftTables,
    ) -> Self {
        if impulse.is_empty() {
            return Self {
                impulse: Vec::new(),
                input_channels,
                output_channels: 0,
                paths: Vec::new(),
                input_history: Vec::new(),
                input_blocks: Vec::new(),
                tail_spectra: Vec::new(),
                spectrum_queue: Vec::new(),
                block_output: Vec::new(),
                overlap: Vec::new(),
            };
        }
        let mut impulse = impulse.to_vec();
        if normalize {
            let length = impulse[0].len();
            let power: f64 = impulse
                .iter()
                .flat_map(|channel| channel.iter())
                .map(|sample| sample * sample)
                .sum();
            let mut power = (power / (impulse.len() * length) as f64).sqrt();
            if !power.is_finite() || power < 0.000_125 {
                power = 0.000_125;
            }
            let mut scale = (1.0 / power) * 0.001_25 * (44_100.0 / f64::from(SAMPLE_RATE));
            if impulse.len() == 4 {
                scale *= 0.5;
            }
            for channel in &mut impulse {
                for sample in channel {
                    *sample *= scale;
                }
            }
        }
        let input_channels = input_channels.clamp(1, 2);
        let impulse_channels = impulse.len();
        let output_channels = if input_channels == 1 && impulse_channels == 1 {
            1
        } else {
            2
        };
        let paths = match impulse_channels {
            1 => (0..input_channels)
                .map(|channel| ConvolverPath {
                    input: channel,
                    impulse: 0,
                    output: channel,
                })
                .collect(),
            2 if input_channels == 1 => vec![
                ConvolverPath {
                    input: 0,
                    impulse: 0,
                    output: 0,
                },
                ConvolverPath {
                    input: 0,
                    impulse: 1,
                    output: 1,
                },
            ],
            2 => vec![
                ConvolverPath {
                    input: 0,
                    impulse: 0,
                    output: 0,
                },
                ConvolverPath {
                    input: 1,
                    impulse: 1,
                    output: 1,
                },
            ],
            4 => {
                let right_input = usize::from(input_channels != 1);
                vec![
                    ConvolverPath {
                        input: 0,
                        impulse: 0,
                        output: 0,
                    },
                    ConvolverPath {
                        input: 0,
                        impulse: 1,
                        output: 1,
                    },
                    ConvolverPath {
                        input: right_input,
                        impulse: 2,
                        output: 0,
                    },
                    ConvolverPath {
                        input: right_input,
                        impulse: 3,
                        output: 1,
                    },
                ]
            }
            _ => Vec::new(),
        };
        let partitions = impulse[0].len().div_ceil(CONVOLVER_BLOCK_SIZE);
        let mut tail_spectra = Vec::with_capacity(impulse_channels);
        for channel in &impulse {
            let mut channel_partitions = Vec::with_capacity(partitions.saturating_sub(1));
            for partition in 1..partitions {
                let mut spectrum = vec![FftSample::default(); CONVOLVER_FFT_SIZE];
                let start = partition * CONVOLVER_BLOCK_SIZE;
                for (coefficient, sample) in channel
                    .iter()
                    .skip(start)
                    .take(CONVOLVER_BLOCK_SIZE)
                    .enumerate()
                {
                    spectrum[coefficient].real = *sample;
                }
                tables.transform(&mut spectrum, false);
                channel_partitions.push(spectrum);
            }
            tail_spectra.push(channel_partitions);
        }
        let queue_length = partitions + 1;
        let spectrum_queue =
            vec![
                vec![vec![FftSample::default(); CONVOLVER_FFT_SIZE]; output_channels];
                queue_length
            ];
        Self {
            impulse,
            input_channels,
            output_channels,
            paths,
            input_history: vec![vec![0.0; CONVOLVER_BLOCK_SIZE]; input_channels],
            input_blocks: vec![vec![FftSample::default(); CONVOLVER_FFT_SIZE]; input_channels],
            tail_spectra,
            spectrum_queue,
            block_output: vec![vec![0.0; CONVOLVER_BLOCK_SIZE]; output_channels],
            overlap: vec![vec![0.0; CONVOLVER_BLOCK_SIZE]; output_channels],
        }
    }

    #[allow(clippy::too_many_lines)]
    fn process(
        &mut self,
        input: AudioFrame,
        sample_index: usize,
        tables: &FftTables,
    ) -> AudioFrame {
        if self.output_channels == 0 {
            return [0.0; MAX_CHANNELS];
        }
        let block_index = sample_index / CONVOLVER_BLOCK_SIZE;
        let offset = sample_index % CONVOLVER_BLOCK_SIZE;
        let queue_length = self.spectrum_queue.len();
        if offset == 0 {
            let queue_index = block_index % queue_length;
            for output in 0..self.output_channels {
                let spectrum = &mut self.spectrum_queue[queue_index][output];
                tables.transform(spectrum, true);
                for sample in 0..CONVOLVER_BLOCK_SIZE {
                    self.block_output[output][sample] =
                        spectrum[sample].real + self.overlap[output][sample];
                    self.overlap[output][sample] = spectrum[sample + CONVOLVER_BLOCK_SIZE].real;
                }
                spectrum.fill(FftSample::default());
            }
        }
        for (input_channel, (history, block)) in self
            .input_history
            .iter_mut()
            .zip(self.input_blocks.iter_mut())
            .enumerate()
        {
            history[offset] = input[input_channel];
            block[offset] = FftSample {
                real: input[input_channel],
                imag: 0.0,
            };
        }
        let mut output = [0.0_f64; MAX_CHANNELS];
        for path in &self.paths {
            let impulse = &self.impulse[path.impulse];
            let history = &self.input_history[path.input];
            let mut direct = 0.0_f64;
            for (coefficient, coefficient_value) in
                impulse.iter().take(CONVOLVER_BLOCK_SIZE).enumerate()
            {
                let history_index =
                    (offset + CONVOLVER_BLOCK_SIZE - coefficient) % CONVOLVER_BLOCK_SIZE;
                direct += history[history_index] * coefficient_value;
            }
            output[path.output] += direct;
        }
        for (output_channel, sample) in output.iter_mut().enumerate().take(self.output_channels) {
            *sample += self.block_output[output_channel][offset];
        }
        if offset == CONVOLVER_BLOCK_SIZE - 1 {
            for spectrum in &mut self.input_blocks {
                tables.transform(spectrum, false);
            }
            let partitions = self.impulse[0].len().div_ceil(CONVOLVER_BLOCK_SIZE);
            for partition in 1..partitions {
                let queue_index = (block_index + partition) % queue_length;
                for path in &self.paths {
                    let input_spectrum = &self.input_blocks[path.input];
                    let impulse_spectrum = &self.tail_spectra[path.impulse][partition - 1];
                    let target = &mut self.spectrum_queue[queue_index][path.output];
                    for bin in 0..CONVOLVER_FFT_SIZE {
                        target[bin].add_assign(input_spectrum[bin].multiply(impulse_spectrum[bin]));
                    }
                }
            }
            for spectrum in &mut self.input_blocks {
                spectrum.fill(FftSample::default());
            }
        }
        output
    }
}

#[allow(clippy::cast_precision_loss)]
fn waveshaper_curve_value(input: f64, curve: &[f64]) -> f64 {
    if curve.is_empty() {
        return input;
    }
    let virtual_index = f64::midpoint(input, 1.0) * (curve.len() - 1) as f64;
    if virtual_index < 0.0 {
        curve[0]
    } else if virtual_index >= (curve.len() - 1) as f64 {
        curve[curve.len() - 1]
    } else {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let lower = virtual_index.floor() as usize;
        let fraction = virtual_index - lower as f64;
        curve[lower] * (1.0 - fraction) + curve[lower + 1] * fraction
    }
}

#[allow(clippy::cast_precision_loss)]
fn design_oversampling_filter(taps: usize, cutoff: f64, gain: f64) -> Vec<f64> {
    let center = (taps - 1) as f64 / 2.0;
    let mut filter = Vec::with_capacity(taps);
    for index in 0..taps {
        let position = index as f64 - center;
        let sinc = if position.abs() < f64::EPSILON {
            2.0 * cutoff
        } else {
            (std::f64::consts::TAU * cutoff * position).sin() / (std::f64::consts::PI * position)
        };
        let phase = std::f64::consts::TAU * index as f64 / (taps - 1) as f64;
        let window = 0.42 - 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos();
        filter.push(sinc * window);
    }
    let sum: f64 = filter.iter().sum();
    if sum != 0.0 {
        for coefficient in &mut filter {
            *coefficient *= gain / sum;
        }
    }
    filter
}

#[derive(Clone, Debug)]
struct WaveShaperChannelState {
    factor: usize,
    up_filter: Vec<f64>,
    down_filter: Vec<f64>,
    up_history: Vec<f64>,
    down_history: Vec<f64>,
}

impl WaveShaperChannelState {
    #[allow(clippy::cast_precision_loss)]
    fn new(oversample: u8) -> Self {
        let factor = match oversample {
            1 => 2,
            2 => 4,
            _ => 1,
        };
        if factor == 1 {
            return Self {
                factor,
                up_filter: Vec::new(),
                down_filter: Vec::new(),
                up_history: Vec::new(),
                down_history: Vec::new(),
            };
        }
        let taps = if factor == 2 { 33 } else { 65 };
        let cutoff = 1.0 / (2.0 * factor as f64);
        let up_filter = design_oversampling_filter(taps, cutoff, factor as f64);
        let down_filter = design_oversampling_filter(taps, cutoff, 1.0);
        Self {
            factor,
            up_history: vec![0.0; taps.div_ceil(factor)],
            down_history: vec![0.0; taps],
            up_filter,
            down_filter,
        }
    }

    fn process(&mut self, input: f64, curve: &[f64]) -> f64 {
        if self.factor == 1 {
            return waveshaper_curve_value(input, curve);
        }
        self.up_history.rotate_right(1);
        self.up_history[0] = input;
        let mut output = 0.0;
        for phase in 0..self.factor {
            let mut upsampled = 0.0_f64;
            for (history_index, history_sample) in self.up_history.iter().enumerate() {
                let coefficient = phase + history_index * self.factor;
                if let Some(tap) = self.up_filter.get(coefficient) {
                    upsampled += history_sample * tap;
                }
            }
            let shaped = waveshaper_curve_value(upsampled, curve);
            self.down_history.rotate_right(1);
            self.down_history[0] = shaped;
            if phase + 1 == self.factor {
                output = self
                    .down_history
                    .iter()
                    .zip(&self.down_filter)
                    .map(|(sample, coefficient)| sample * coefficient)
                    .sum();
            }
        }
        output
    }
}

fn mix_into(
    target: &mut AudioFrame,
    source: &AudioFrame,
    source_channels: usize,
    target_channels: usize,
    interpretation: ChannelInterpretation,
) {
    let direct = |target: &mut AudioFrame| {
        for channel in 0..source_channels.min(target_channels) {
            target[channel] += source[channel];
        }
    };
    if source_channels == target_channels
        || matches!(interpretation, ChannelInterpretation::Discrete)
    {
        direct(target);
        return;
    }
    let root_half = std::f64::consts::FRAC_1_SQRT_2;
    match (source_channels, target_channels) {
        (1, 2 | 4) => {
            target[0] += source[0];
            target[1] += source[0];
        }
        (1, 6) => target[2] += source[0],
        (2, 4 | 6) => {
            target[0] += source[0];
            target[1] += source[1];
        }
        (4, 6) => {
            target[0] += source[0];
            target[1] += source[1];
            target[4] += source[2];
            target[5] += source[3];
        }
        (2, 1) => target[0] += f64::midpoint(source[0], source[1]),
        (4, 1) => target[0] += 0.25 * (source[0] + source[1] + source[2] + source[3]),
        (6, 1) => {
            target[0] += root_half * (source[0] + source[1])
                + source[2]
                + f64::midpoint(source[4], source[5]);
        }
        (4, 2) => {
            target[0] += f64::midpoint(source[0], source[2]);
            target[1] += f64::midpoint(source[1], source[3]);
        }
        (6, 2) => {
            target[0] += source[0] + root_half * (source[2] + source[4]);
            target[1] += source[1] + root_half * (source[2] + source[5]);
        }
        (6, 4) => {
            target[0] += source[0] + root_half * source[2];
            target[1] += source[1] + root_half * source[2];
            target[2] += source[4];
            target[3] += source[5];
        }
        _ => direct(target),
    }
}

/// Reads a fractional delay line. A recurrence boundary is read before its
/// current input is stored and has a minimum latency of one sample; this is what
/// makes `DelayNode` feedback defined while a zero-delay feedback cycle remains
/// an algebraic loop.
fn delayed_sample(
    history: &VecDeque<AudioFrame>,
    delay_seconds: f64,
    max_delay_seconds: f64,
    recurrence_boundary: bool,
) -> AudioFrame {
    let delay_seconds = delay_seconds.clamp(0.0, max_delay_seconds);
    let minimum_frames = if recurrence_boundary { 1.0 } else { 0.0 };
    let frames = (delay_seconds * f64::from(SAMPLE_RATE)).max(minimum_frames);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let base = frames.floor() as usize;
    let fraction = frames.fract();
    let (first_index, next_index) = if recurrence_boundary {
        (base - 1, base)
    } else {
        (base, base + 1)
    };
    let first = history
        .get(first_index)
        .copied()
        .unwrap_or([0.0; MAX_CHANNELS]);
    let next = history.get(next_index).copied().unwrap_or(first);
    std::array::from_fn(|channel| first[channel] + (next[channel] - first[channel]) * fraction)
}

fn biquad_coefficients(filter_type: BiquadType, frequency: f64, q: f64, detune: f64) -> [f64; 5] {
    let effective = frequency * 2.0_f64.powf(detune / 1_200.0);
    let frequency = effective.clamp(1.0, f64::from(SAMPLE_RATE) * 0.49);
    let q = q.abs().clamp(0.000_1, 1_000.0);
    let omega = std::f64::consts::TAU * frequency / f64::from(SAMPLE_RATE);
    let cosine = omega.cos();
    let sine = omega.sin();
    let alpha = sine / (2.0 * q);
    let (b0, b1, b2) = match filter_type {
        BiquadType::Lowpass => {
            let one_minus_cosine = 1.0 - cosine;
            (
                one_minus_cosine / 2.0,
                one_minus_cosine,
                one_minus_cosine / 2.0,
            )
        }
        BiquadType::Highpass => {
            let one_plus_cosine = 1.0 + cosine;
            (
                one_plus_cosine / 2.0,
                -one_plus_cosine,
                one_plus_cosine / 2.0,
            )
        }
        BiquadType::Bandpass => (alpha, 0.0, -alpha),
        BiquadType::Notch => (1.0, -2.0 * cosine, 1.0),
        BiquadType::Allpass => (1.0 - alpha, -2.0 * cosine, 1.0 + alpha),
    };
    let a0 = 1.0 + alpha;
    let a1 = -2.0 * cosine;
    let a2 = 1.0 - alpha;
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}

#[cfg(test)]
mod tests {
    use super::{
        BiquadType, CONVOLVER_FFT_SIZE, CompressorCoefficients, CompressorState, ConvolverState,
        FREQUENCY_PARAM, FftTables, GAIN_PARAM, MAX_CHANNELS, PAN_PARAM, SAMPLE_RATE,
        THRESHOLD_PARAM, WaveShaperChannelState, WebAudioGraph, biquad_coefficients,
        compressor_db_to_linear, compressor_linear_to_db, waveshaper_curve_value,
    };

    #[test]
    fn sine_gain_and_linear_automation_render_deterministically() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let oscillator = graph.create_node(0).unwrap();
        let gain = graph.create_node(1).unwrap();
        assert!(graph.schedule_param(oscillator, 1, 0, 0.0, 440.0, 1.0));
        assert!(graph.start_node(oscillator, Some(0.0)));
        assert!(graph.stop_node(oscillator, Some(0.25)));
        assert!(graph.schedule_param(gain, 0, 0, 0.0, 0.0, 1.0));
        assert!(graph.schedule_param(gain, 0, 1, 0.25, 1.0, 1.0));
        assert!(graph.connect(oscillator, gain));
        assert!(graph.connect(gain, 0));
        let first = graph.render(0.25).unwrap();
        let second = graph.render(0.25).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.len(), SAMPLE_RATE as usize / 2);
        let early = first[1000].abs();
        let late = first[first.len() - 1002].abs();
        assert!(late > early * 10.0, "{early} vs {late}");
    }

    #[test]
    fn rejects_cycles_and_renders_silent_unstarted_sources_as_empty() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let oscillator = graph.create_node(0).unwrap();
        let first_gain = graph.create_node(1).unwrap();
        let second_gain = graph.create_node(1).unwrap();
        assert_eq!(graph.render(0.1).unwrap(), [] as [f32; 0]);
        assert!(graph.connect(oscillator, first_gain));
        assert!(graph.connect(first_gain, second_gain));
        assert!(!graph.connect(second_gain, first_gain));
        assert!(graph.connect(second_gain, 0));
    }

    #[test]
    fn buffer_source_interpolates_stereo_at_fractional_playback_rate() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(3).unwrap();
        assert!(graph.configure_buffer(source, 2, 4, f64::from(SAMPLE_RATE)));
        assert!(graph.set_buffer_channel(source, 0, &[0.2, 0.0, -0.2, 0.0]));
        assert!(graph.set_buffer_channel(source, 1, &[0.1, 0.0, -0.1, 0.0]));
        assert!(graph.set_param_value(source, 5, 0.5));
        assert!(graph.start_buffer(source, Some(0.0), 0.0, None, false, 0.0, 0.0));
        assert!(graph.connect(source, 0));
        let rendered = graph.render(4.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert_eq!(rendered.len(), 8);
        let expected_left = [0.2, 0.1, 0.0, -0.1];
        for (frame, expected) in expected_left.into_iter().enumerate() {
            assert!((f64::from(rendered[frame * 2]) - expected).abs() < 1e-6);
        }
        assert!((rendered[1] - 0.1).abs() < 1e-6);
        assert!((rendered[3] - 0.05).abs() < 1e-6);
    }

    #[test]
    fn stereo_panner_uses_equal_power_for_mono_and_clamps_pan() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(2).unwrap();
        let panner = graph.create_node(4).unwrap();
        assert!(graph.start_node(source, Some(0.0)));
        assert!(graph.connect(source, panner));
        assert!(graph.connect(panner, 0));
        let frame = 1.0 / f64::from(SAMPLE_RATE);
        for (pan, expected) in [
            (-3.0, [1.0, 0.0]),
            (-1.0, [1.0, 0.0]),
            (-0.5, [0.923_879_532_511_286_7, 0.382_683_432_365_089_06]),
            (0.0, [std::f64::consts::FRAC_1_SQRT_2; 2]),
            (0.5, [0.382_683_432_365_089_06, 0.923_879_532_511_286_7]),
            (1.0, [0.0, 1.0]),
            (3.0, [0.0, 1.0]),
        ] {
            assert!(graph.set_param_value(panner, 6, pan));
            let rendered = graph.render(frame).unwrap();
            assert!((f64::from(rendered[0]) - expected[0]).abs() < 1e-7);
            assert!((f64::from(rendered[1]) - expected[1]).abs() < 1e-7);
        }
    }

    #[test]
    fn stereo_panner_preserves_mid_and_crossfeeds_stereo_input_by_spec() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(3).unwrap();
        assert!(graph.configure_buffer(source, 2, 1, f64::from(SAMPLE_RATE)));
        assert!(graph.set_buffer_channel(source, 0, &[0.8]));
        assert!(graph.set_buffer_channel(source, 1, &[0.4]));
        assert!(graph.start_buffer(source, Some(0.0), 0.0, None, false, 0.0, 0.0));
        let panner = graph.create_node(4).unwrap();
        assert!(graph.connect(source, panner));
        assert!(graph.connect(panner, 0));
        let frame = 1.0 / f64::from(SAMPLE_RATE);
        let half_power = std::f64::consts::FRAC_1_SQRT_2;
        for (pan, expected) in [
            (-1.0, [1.2, 0.0]),
            (-0.5, [0.8 + 0.4 * half_power, 0.4 * half_power]),
            (0.0, [0.8, 0.4]),
            (0.5, [0.8 * half_power, 0.4 + 0.8 * half_power]),
            (1.0, [0.0, 1.2]),
        ] {
            assert!(graph.set_param_value(panner, 6, pan));
            let rendered = graph.render(frame).unwrap();
            assert!((f64::from(rendered[0]) - expected[0]).abs() < 1e-7);
            assert!((f64::from(rendered[1]) - expected[1]).abs() < 1e-7);
        }
    }

    #[test]
    fn stereo_panner_automation_is_sample_accurate_and_keeps_mono_power_constant() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(2).unwrap();
        let panner = graph.create_node(4).unwrap();
        assert!(graph.start_node(source, Some(0.0)));
        assert!(graph.set_param_value(panner, 6, -1.0));
        assert!(graph.schedule_param(panner, 6, 1, 4.0 / f64::from(SAMPLE_RATE), 1.0, 1.0));
        assert!(graph.connect(source, panner));
        assert!(graph.connect(panner, 0));
        let rendered = graph.render(5.0 / f64::from(SAMPLE_RATE)).unwrap();
        for (frame, pan) in [-1.0, -0.5, 0.0, 0.5, 1.0].into_iter().enumerate() {
            let angle = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
            let left = f64::from(rendered[frame * 2]);
            let right = f64::from(rendered[frame * 2 + 1]);
            assert!((left - angle.cos()).abs() < 1e-7, "frame {frame}");
            assert!((right - angle.sin()).abs() < 1e-7, "frame {frame}");
            assert!((left * left + right * right - 1.0).abs() < 1e-7);
        }
    }

    #[test]
    fn channel_splitter_exposes_independent_discrete_output_ports() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(3).unwrap();
        assert!(graph.configure_buffer(source, 2, 1, f64::from(SAMPLE_RATE)));
        assert!(graph.set_buffer_channel(source, 0, &[0.8]));
        assert!(graph.set_buffer_channel(source, 1, &[0.4]));
        assert!(graph.start_buffer(source, Some(0.0), 0.0, None, false, 0.0, 0.0));
        let splitter = graph.create_channel_splitter(4).unwrap();
        let merger = graph.create_channel_merger(2).unwrap();
        let left_gain = graph.create_node(1).unwrap();
        let right_gain = graph.create_node(1).unwrap();
        assert!(graph.set_param_value(left_gain, 0, 0.5));
        assert!(graph.set_param_value(right_gain, 0, 2.0));
        assert!(graph.connect(source, splitter));
        assert!(graph.connect_ports(splitter, left_gain, 0, 0));
        assert!(graph.connect_ports(splitter, right_gain, 1, 0));
        assert!(graph.connect_ports(left_gain, merger, 0, 0));
        assert!(graph.connect_ports(right_gain, merger, 0, 1));
        assert!(graph.connect(merger, 0));

        let rendered = graph.render(1.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert!((f64::from(rendered[0]) - 0.4).abs() < 1e-7);
        assert!((f64::from(rendered[1]) - 0.8).abs() < 1e-7);
    }

    #[test]
    fn channel_merger_routes_input_ports_and_downmixes_each_to_mono() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let merger = graph.create_channel_merger(4).unwrap();
        for (port, amplitude) in [(2, 0.8), (0, 0.4), (1, 0.2)] {
            let source = graph.create_node(2).unwrap();
            assert!(graph.set_param_value(source, 2, amplitude));
            assert!(graph.start_node(source, Some(0.0)));
            assert!(graph.connect_ports(source, merger, 0, port));
        }
        let stereo = graph.create_node(3).unwrap();
        assert!(graph.configure_buffer(stereo, 2, 1, f64::from(SAMPLE_RATE)));
        assert!(graph.set_buffer_channel(stereo, 0, &[0.6]));
        assert!(graph.set_buffer_channel(stereo, 1, &[0.2]));
        assert!(graph.start_buffer(stereo, Some(0.0), 0.0, None, false, 0.0, 0.0));
        assert!(graph.connect_ports(stereo, merger, 0, 3));
        assert!(graph.connect(merger, 0));

        let rendered = graph.render(1.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert!((f64::from(rendered[0]) - 0.6).abs() < 1e-7);
        assert!((f64::from(rendered[1]) - 0.3).abs() < 1e-7);
    }

    #[test]
    fn six_channel_audio_survives_gain_and_delay_then_downmixes_to_stereo() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let merger = graph.create_channel_merger(6).unwrap();
        for port in 0..6 {
            let source = graph.create_node(2).unwrap();
            assert!(graph.set_param_value(source, 2, 0.1 * f64::from(port + 1)));
            assert!(graph.start_node(source, Some(0.0)));
            assert!(graph.connect_ports(source, merger, 0, u8::try_from(port).unwrap()));
        }
        let mono = graph.create_node(2).unwrap();
        assert!(graph.set_param_value(mono, 2, 0.2));
        assert!(graph.start_node(mono, Some(0.0)));
        let gain = graph.create_node(1).unwrap();
        let delay = graph.create_delay(0.01).unwrap();
        assert!(graph.set_param_value(gain, 0, 0.5));
        assert!(graph.connect(merger, gain));
        assert!(graph.connect(mono, gain));
        assert!(graph.connect(gain, delay));
        assert!(graph.connect(delay, 0));

        let rendered = graph.render(1.0 / f64::from(SAMPLE_RATE)).unwrap();
        let root_half = std::f64::consts::FRAC_1_SQRT_2;
        let expected_left = 0.05 + root_half * (0.25 + 0.25);
        let expected_right = 0.1 + root_half * (0.25 + 0.3);
        assert!((f64::from(rendered[0]) - expected_left).abs() < 1e-7);
        assert!((f64::from(rendered[1]) - expected_right).abs() < 1e-7);
    }

    #[test]
    fn channel_routing_rejects_out_of_range_ports_and_filters_disconnect() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let splitter = graph.create_channel_splitter(3).unwrap();
        let merger = graph.create_channel_merger(2).unwrap();
        assert!(graph.create_channel_splitter(0).is_none());
        assert!(graph.create_channel_merger(7).is_none());
        assert!(!graph.connect_ports(splitter, merger, 3, 0));
        assert!(!graph.connect_ports(splitter, merger, 1, 2));
        assert!(graph.connect_ports(splitter, merger, 1, 1));
        assert!(graph.connect_ports(splitter, merger, 1, 1));
        assert!(graph.disconnect(splitter, Some(merger), Some(1), Some(1)));
        assert!(!graph.disconnect(splitter, Some(merger), Some(3), None));
    }

    #[test]
    fn audio_param_modulation_adds_and_disconnects_constant_control_signal() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let carrier = graph.create_node(2).unwrap();
        let modulator = graph.create_node(2).unwrap();
        let gain = graph.create_node(1).unwrap();
        assert!(graph.start_node(carrier, Some(0.0)));
        assert!(graph.set_param_value(modulator, 2, 0.25));
        assert!(graph.start_node(modulator, Some(0.0)));
        assert!(graph.set_param_value(gain, 0, 0.5));
        assert!(graph.connect(carrier, gain));
        assert!(graph.connect(gain, 0));
        assert!(graph.connect_param(modulator, gain, 0, GAIN_PARAM));
        assert!(graph.connect_param(modulator, gain, 0, GAIN_PARAM));
        let frame = 1.0 / f64::from(SAMPLE_RATE);
        let modulated = graph.render(frame).unwrap();
        assert!((f64::from(modulated[0]) - 0.75).abs() < 1e-7);
        assert!((f64::from(modulated[1]) - 0.75).abs() < 1e-7);
        assert!(graph.disconnect_param(modulator, gain, GAIN_PARAM, None));
        let dry = graph.render(frame).unwrap();
        assert!((f64::from(dry[0]) - 0.5).abs() < 1e-7);
    }

    #[test]
    fn audio_param_modulation_downmixes_stereo_sources_and_sums_fan_in() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let carrier = graph.create_node(2).unwrap();
        let stereo = graph.create_node(3).unwrap();
        assert!(graph.configure_buffer(stereo, 2, 1, f64::from(SAMPLE_RATE)));
        assert!(graph.set_buffer_channel(stereo, 0, &[0.8]));
        assert!(graph.set_buffer_channel(stereo, 1, &[0.4]));
        assert!(graph.start_buffer(stereo, Some(0.0), 0.0, None, false, 0.0, 0.0));
        let second = graph.create_node(2).unwrap();
        assert!(graph.set_param_value(second, 2, -0.2));
        assert!(graph.start_node(second, Some(0.0)));
        assert!(graph.start_node(carrier, Some(0.0)));
        let gain = graph.create_node(1).unwrap();
        assert!(graph.set_param_value(gain, 0, 0.5));
        assert!(graph.connect(carrier, gain));
        assert!(graph.connect(gain, 0));
        assert!(graph.connect_param(stereo, gain, 0, GAIN_PARAM));
        assert!(graph.connect_param(second, gain, 0, GAIN_PARAM));
        assert!(graph.connect_param(stereo, gain, 0, GAIN_PARAM));

        let rendered = graph.render(1.0 / f64::from(SAMPLE_RATE)).unwrap();
        let expected = 0.5 + f64::midpoint(0.8, 0.4) - 0.2;
        assert!((f64::from(rendered[0]) - expected).abs() < 1e-7);
    }

    #[test]
    fn audio_param_modulation_can_position_panner_and_rejects_zero_delay_cycles() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let carrier = graph.create_node(2).unwrap();
        let pan_control = graph.create_node(2).unwrap();
        let panner = graph.create_node(4).unwrap();
        assert!(graph.start_node(carrier, Some(0.0)));
        assert!(graph.set_param_value(pan_control, 2, 0.5));
        assert!(graph.start_node(pan_control, Some(0.0)));
        assert!(graph.connect(carrier, panner));
        assert!(graph.connect(panner, 0));
        assert!(graph.connect_param(pan_control, panner, 0, PAN_PARAM));
        let frame = 1.0 / f64::from(SAMPLE_RATE);
        let right = graph.render(frame).unwrap();
        assert!((f64::from(right[0]) - 0.382_683_432_365_089_06).abs() < 1e-7);
        assert!((f64::from(right[1]) - 0.923_879_532_511_286_7).abs() < 1e-7);

        let oscillator = graph.create_node(0).unwrap();
        let gain = graph.create_node(1).unwrap();
        assert!(graph.connect(oscillator, gain));
        assert!(!graph.connect_param(gain, oscillator, 0, FREQUENCY_PARAM));
        assert!(!graph.connect_param(gain, gain, 0, GAIN_PARAM));
    }

    #[test]
    fn audio_param_modulation_reaches_k_rate_compressor_threshold() {
        let render_reduction = |threshold_modulation: Option<f64>| {
            let mut graph = WebAudioGraph::default();
            assert!(graph.create_context());
            let source = graph.create_node(2).unwrap();
            let compressor = graph.create_node(6).unwrap();
            assert!(graph.start_node(source, Some(0.0)));
            assert!(graph.connect(source, compressor));
            assert!(graph.connect(compressor, 0));
            if let Some(modulation) = threshold_modulation {
                let control = graph.create_node(2).unwrap();
                assert!(graph.set_param_value(control, 2, modulation));
                assert!(graph.start_node(control, Some(0.0)));
                assert!(graph.connect_param(control, compressor, 0, THRESHOLD_PARAM));
            }
            let _ = graph.render(0.2).unwrap();
            graph.reduction(compressor)
        };
        let baseline = render_reduction(None);
        let modulated = render_reduction(Some(20.0));
        assert!(baseline < -1.0, "baseline {baseline}");
        assert!(modulated > baseline + 1.0, "{modulated} versus {baseline}");
        assert!(modulated <= 0.0, "modulated {modulated}");
    }

    #[test]
    fn fft_convolver_crosses_partition_boundary_without_block_latency() {
        let tables = FftTables::new(CONVOLVER_FFT_SIZE);
        let mut impulse = vec![0.0; 131];
        impulse[130] = 1.0;
        let mut state = ConvolverState::new(&[impulse], false, 1, &tables);
        let mut outputs = Vec::new();
        for sample in 0..132 {
            let mut input = [0.0; MAX_CHANNELS];
            if sample == 0 {
                input[0] = 1.0;
            }
            outputs.push(state.process(input, sample, &tables)[0]);
        }
        for (sample, value) in outputs.iter().enumerate() {
            let expected = if sample == 130 { 1.0 } else { 0.0 };
            assert!(
                (*value - expected).abs() < 1e-10,
                "sample {sample}: {value}"
            );
        }
    }

    #[test]
    fn convolver_matches_time_domain_reference_for_multi_partition_ir() {
        let tables = FftTables::new(CONVOLVER_FFT_SIZE);
        let impulse: Vec<f64> = (0..300)
            .map(|index| {
                0.02 * (f64::from(index) * 0.173).sin() * (-f64::from(index) / 140.0).exp()
            })
            .collect();
        let input: Vec<f64> = (0..700)
            .map(|index| {
                0.4 * (f64::from(index) * 0.071).sin() + 0.1 * (f64::from(index) * 0.31).cos()
            })
            .collect();
        let mut state = ConvolverState::new(std::slice::from_ref(&impulse), false, 1, &tables);
        for (sample, value) in input.iter().enumerate() {
            let mut frame = [0.0; MAX_CHANNELS];
            frame[0] = *value;
            let output = state.process(frame, sample, &tables)[0];
            let expected: f64 = (0..=sample.min(impulse.len() - 1))
                .map(|coefficient| input[sample - coefficient] * impulse[coefficient])
                .sum();
            assert!(
                (output - expected).abs() < 1e-9,
                "sample {sample}: {output} vs {expected}"
            );
        }
    }

    #[test]
    fn convolver_normalization_and_all_mono_stereo_mappings_follow_spec() {
        let tables = FftTables::new(CONVOLVER_FFT_SIZE);
        let normalized = ConvolverState::new(&[vec![1.0, 0.0, 0.0, 0.0]], true, 1, &tables);
        let expected_scale = 2.0 * 0.001_25 * 44_100.0 / 48_000.0;
        assert!((normalized.impulse[0][0] - expected_scale).abs() < 1e-12);
        let four_channel = ConvolverState::new(
            &[vec![1.0], vec![1.0], vec![1.0], vec![1.0]],
            true,
            2,
            &tables,
        );
        let expected_true_stereo_scale = 0.5 * 0.001_25 * 44_100.0 / 48_000.0;
        assert!((four_channel.impulse[0][0] - expected_true_stereo_scale).abs() < 1e-12);

        let stereo_impulse = [vec![1.0], vec![2.0]];
        let mut mono_to_stereo = ConvolverState::new(&stereo_impulse, false, 1, &tables);
        let mut mono = [0.0; MAX_CHANNELS];
        mono[0] = 1.0;
        let output = mono_to_stereo.process(mono, 0, &tables);
        assert!((output[0] - 1.0).abs() < 1e-12);
        assert!((output[1] - 2.0).abs() < 1e-12);

        let mut stereo_to_stereo = ConvolverState::new(&stereo_impulse, false, 2, &tables);
        let mut stereo = [0.0; MAX_CHANNELS];
        stereo[0] = 3.0;
        stereo[1] = 4.0;
        let output = stereo_to_stereo.process(stereo, 0, &tables);
        assert!((output[0] - 3.0).abs() < 1e-12);
        assert!((output[1] - 8.0).abs() < 1e-12);

        let mut stereo_to_mono_ir = ConvolverState::new(&[vec![1.0]], false, 2, &tables);
        let output = stereo_to_mono_ir.process(stereo, 0, &tables);
        assert!((output[0] - 3.0).abs() < 1e-12);
        assert!((output[1] - 4.0).abs() < 1e-12);

        let true_stereo_impulse = [vec![1.0], vec![2.0], vec![3.0], vec![4.0]];
        let mut true_stereo = ConvolverState::new(&true_stereo_impulse, false, 2, &tables);
        let mut input = [0.0; MAX_CHANNELS];
        input[0] = 5.0;
        input[1] = 7.0;
        let output = true_stereo.process(input, 0, &tables);
        assert!((output[0] - 26.0).abs() < 1e-12);
        assert!((output[1] - 38.0).abs() < 1e-12);
        let mut mono_true_stereo = ConvolverState::new(&true_stereo_impulse, false, 1, &tables);
        let mut mono_input = [0.0; MAX_CHANNELS];
        mono_input[0] = 5.0;
        let output = mono_true_stereo.process(mono_input, 0, &tables);
        assert!((output[0] - 20.0).abs() < 1e-12);
        assert!((output[1] - 30.0).abs() < 1e-12);
    }

    #[test]
    fn graph_convolver_renders_tail_after_its_impulse_source_ends() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(3).unwrap();
        assert!(graph.configure_buffer(source, 1, 1, f64::from(SAMPLE_RATE)));
        assert!(graph.set_buffer_channel(source, 0, &[1.0]));
        assert!(graph.start_buffer(source, Some(0.0), 0.0, None, false, 0.0, 0.0));
        let convolver = graph.create_node(7).unwrap();
        assert_eq!(
            (
                graph.channel_count(convolver),
                graph.channel_count_mode(convolver)
            ),
            (2, "clamped-max")
        );
        assert!(!graph.configure_convolver(convolver, 3, 1, 48_000.0, false));
        assert!(!graph.configure_convolver(convolver, 1, 1, 44_100.0, false));
        assert!(graph.configure_convolver(convolver, 1, 256, 48_000.0, false));
        let mut impulse = vec![0.0; 256];
        impulse[200] = 1.0;
        assert!(graph.set_convolver_channel(convolver, 0, &impulse));
        assert!(graph.connect(source, convolver));
        assert!(graph.connect(convolver, 0));
        let rendered = graph.render(300.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert_eq!(rendered.len(), 600);
        assert!(
            rendered[..200 * 2]
                .iter()
                .all(|sample| sample.abs() < 1e-10)
        );
        assert!((rendered[200 * 2] - 1.0).abs() < 1e-9);
        assert!((rendered[200 * 2 + 1] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn waveshaper_curve_interpolates_clamps_and_handles_even_lengths() {
        let odd = [-1.0, -0.5, 0.0, 0.25, 1.0];
        assert!((waveshaper_curve_value(-2.0, &odd) + 1.0).abs() < 1e-12);
        assert!((waveshaper_curve_value(0.0, &odd)).abs() < 1e-12);
        assert!((waveshaper_curve_value(0.25, &odd) - 0.125).abs() < 1e-12);
        assert!((waveshaper_curve_value(0.5, &odd) - 0.25).abs() < 1e-12);
        assert!((waveshaper_curve_value(2.0, &odd) - 1.0).abs() < 1e-12);
        let even = [0.0, 1.0];
        assert!((waveshaper_curve_value(0.0, &even) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn waveshaper_graph_passes_through_locks_curve_and_generates_dc() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(2).unwrap();
        assert!(graph.set_param_value(source, 2, 0.3));
        assert!(graph.start_node(source, Some(0.0)));
        let shaper = graph.create_node(8).unwrap();
        assert_eq!(
            (
                graph.channel_count(shaper),
                graph.channel_count_mode(shaper)
            ),
            (2, "max")
        );
        assert!(graph.connect(source, shaper));
        assert!(graph.connect(shaper, 0));
        let frame = 1.0 / f64::from(SAMPLE_RATE);
        let bypass = graph.render(frame).unwrap();
        assert!((f64::from(bypass[0]) - 0.3).abs() < 1e-7);
        assert!(graph.set_waveshaper_curve(shaper, &[0.0, 1.0]));
        let curved = graph.render(frame).unwrap();
        assert!((f64::from(curved[0]) - 0.65).abs() < 1e-7);
        assert!(graph.set_waveshaper_curve(shaper, &[]));
        let cleared = graph.render(frame).unwrap();
        assert!((f64::from(cleared[0]) - 0.3).abs() < 1e-7);
        assert!(!graph.set_waveshaper_curve(shaper, &[1.0, 0.0]));

        let mut dc_graph = WebAudioGraph::default();
        assert!(dc_graph.create_context());
        let dc_shaper = dc_graph.create_node(8).unwrap();
        assert!(dc_graph.set_waveshaper_curve(dc_shaper, &[-1.0, 0.25, 1.0]));
        assert!(dc_graph.connect(dc_shaper, 0));
        let dc = dc_graph.render(frame).unwrap();
        assert!((f64::from(dc[0]) - 0.25).abs() < 1e-7);
        assert!((f64::from(dc[1]) - 0.25).abs() < 1e-7);
    }

    #[test]
    fn waveshaper_oversampling_reduces_high_frequency_alias() {
        let curve: Vec<f64> = (0..=100)
            .map(|index| {
                let x = -1.0 + f64::from(index) / 50.0;
                (4.0 * x).tanh()
            })
            .collect();
        let total = 20_000;
        let measure = |oversample| {
            let mut state = WaveShaperChannelState::new(oversample);
            let output: Vec<f64> = (0..total)
                .map(|sample| {
                    #[allow(clippy::cast_precision_loss)]
                    let input = 0.8
                        * (std::f64::consts::TAU * 10_000.0 * f64::from(sample) / 48_000.0).sin();
                    state.process(input, &curve)
                })
                .collect();
            let start = 4096;
            let length = 12_000;
            let amplitude = |frequency: f64| {
                let (mut real, mut imag) = (0.0_f64, 0.0_f64);
                for (offset, sample) in output[start..start + length].iter().enumerate() {
                    #[allow(clippy::cast_precision_loss)]
                    let phase = std::f64::consts::TAU * frequency * offset as f64 / 48_000.0;
                    real += sample * phase.cos();
                    imag -= sample * phase.sin();
                }
                2.0 * (real * real + imag * imag).sqrt()
                    / f64::from(u32::try_from(length).expect("test window fits u32"))
            };
            (amplitude(10_000.0), amplitude(2_000.0), amplitude(18_000.0))
        };
        let none = measure(0);
        let twice = measure(1);
        let four_times = measure(2);
        assert!(none.1 > 0.005, "{none:?}");
        assert!(twice.1 < none.1 * 0.25, "{twice:?} vs {none:?}");
        assert!(four_times.1 < none.1 * 0.1, "{four_times:?} vs {none:?}");
        assert!(
            (twice.0 - none.0).abs() < none.0 * 0.1,
            "{twice:?} vs {none:?}"
        );
        assert!(
            (four_times.0 - none.0).abs() < none.0 * 0.1,
            "{four_times:?} vs {none:?}"
        );
    }

    #[test]
    fn four_channel_audio_buffer_source_uses_quad_speaker_downmix() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(3).unwrap();
        assert!(graph.configure_buffer(source, 4, 1, f64::from(SAMPLE_RATE)));
        for (channel, value) in [0.1, 0.2, 0.3, 0.4].into_iter().enumerate() {
            assert!(graph.set_buffer_channel(source, u32::try_from(channel).unwrap(), &[value]));
        }
        assert!(graph.start_buffer(source, Some(0.0), 0.0, None, false, 0.0, 0.0));
        assert!(graph.connect(source, 0));
        let rendered = graph.render(1.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert!((f64::from(rendered[0]) - 0.2).abs() < 1e-7);
        assert!((f64::from(rendered[1]) - 0.3).abs() < 1e-7);
    }

    #[test]
    fn audio_node_layout_defaults_and_constraints_match_node_types() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let gain = graph.create_node(1).unwrap();
        let panner = graph.create_node(4).unwrap();
        let splitter = graph.create_channel_splitter(3).unwrap();
        let merger = graph.create_channel_merger(4).unwrap();
        assert_eq!(
            (graph.channel_count(0), graph.channel_count_mode(0)),
            (2, "explicit")
        );
        assert_eq!(
            (
                graph.channel_count(gain),
                graph.channel_count_mode(gain),
                graph.channel_interpretation(gain)
            ),
            (2, "max", "speakers")
        );
        assert_eq!(graph.channel_count_mode(panner), "clamped-max");
        assert_eq!(graph.channel_count(splitter), 3);
        assert_eq!(graph.channel_count_mode(splitter), "explicit");
        assert_eq!(graph.channel_interpretation(splitter), "discrete");
        assert_eq!(
            (
                graph.channel_count(merger),
                graph.channel_count_mode(merger)
            ),
            (1, "explicit")
        );

        assert!(graph.set_channel_count(gain, 6));
        assert_eq!(graph.channel_count(gain), 6);
        assert!(!graph.set_channel_count(gain, 0));
        assert!(!graph.set_channel_count(gain, 7));
        assert!(!graph.set_channel_count(panner, 3));
        assert!(graph.set_channel_count(panner, 1));
        assert!(!graph.set_channel_count_mode(panner, "max"));
        assert!(graph.set_channel_count_mode(panner, "explicit"));
        assert!(!graph.set_channel_count(splitter, 2));
        assert!(graph.set_channel_count(splitter, 3));
        assert!(!graph.set_channel_count_mode(splitter, "max"));
        assert!(!graph.set_channel_interpretation(splitter, "speakers"));
        assert!(!graph.set_channel_count(merger, 2));
        assert!(!graph.set_channel_count_mode(merger, "clamped-max"));
        assert!(graph.set_channel_interpretation(merger, "discrete"));
        assert!(!graph.set_channel_count(0, 1));
        assert!(!graph.set_channel_count_mode(0, "max"));
    }

    #[test]
    fn gain_layout_modes_control_channel_count_and_mixing_interpretation() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(3).unwrap();
        assert!(graph.configure_buffer(source, 2, 1, f64::from(SAMPLE_RATE)));
        assert!(graph.set_buffer_channel(source, 0, &[0.8]));
        assert!(graph.set_buffer_channel(source, 1, &[0.4]));
        assert!(graph.start_buffer(source, Some(0.0), 0.0, None, false, 0.0, 0.0));
        let gain = graph.create_node(1).unwrap();
        assert!(graph.connect(source, gain));
        assert!(graph.connect(gain, 0));
        let frame = 1.0 / f64::from(SAMPLE_RATE);
        let render = |graph: &WebAudioGraph| graph.render(frame).unwrap();

        assert!(graph.set_channel_count(gain, 1));
        let max_mode = render(&graph);
        assert!((f64::from(max_mode[0]) - 0.8).abs() < 1e-7);
        assert!((f64::from(max_mode[1]) - 0.4).abs() < 1e-7);

        assert!(graph.set_channel_count_mode(gain, "clamped-max"));
        let clamped = render(&graph);
        assert!((f64::from(clamped[0]) - 0.6).abs() < 1e-7);
        assert!((f64::from(clamped[1]) - 0.6).abs() < 1e-7);

        assert!(graph.set_channel_count_mode(gain, "explicit"));
        assert!(graph.set_channel_count(gain, 2));
        let explicit_stereo = render(&graph);
        assert!((f64::from(explicit_stereo[0]) - 0.8).abs() < 1e-7);
        assert!((f64::from(explicit_stereo[1]) - 0.4).abs() < 1e-7);

        assert!(graph.set_channel_count(gain, 1));
        assert!(graph.set_channel_interpretation(gain, "discrete"));
        let explicit_discrete = render(&graph);
        assert!((f64::from(explicit_discrete[0]) - 0.8).abs() < 1e-7);
        assert!((f64::from(explicit_discrete[1]) - 0.8).abs() < 1e-7);
    }

    #[test]
    fn panner_merger_and_destination_layouts_alter_real_mixing() {
        let mut panner_graph = WebAudioGraph::default();
        assert!(panner_graph.create_context());
        let source = panner_graph.create_node(3).unwrap();
        assert!(panner_graph.configure_buffer(source, 2, 1, f64::from(SAMPLE_RATE)));
        assert!(panner_graph.set_buffer_channel(source, 0, &[0.8]));
        assert!(panner_graph.set_buffer_channel(source, 1, &[0.4]));
        assert!(panner_graph.start_buffer(source, Some(0.0), 0.0, None, false, 0.0, 0.0));
        let panner = panner_graph.create_node(4).unwrap();
        assert!(panner_graph.set_param_value(panner, 6, -1.0));
        assert!(panner_graph.connect(source, panner));
        assert!(panner_graph.connect(panner, 0));
        assert!(panner_graph.set_channel_count(panner, 1));
        let mono_pan = panner_graph.render(1.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert!((f64::from(mono_pan[0]) - 0.6).abs() < 1e-7);
        assert!(mono_pan[1].abs() < 1e-7);
        assert!(panner_graph.set_channel_interpretation(panner, "discrete"));
        let discrete_pan = panner_graph.render(1.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert!((f64::from(discrete_pan[0]) - 0.8).abs() < 1e-7);
        assert!(panner_graph.set_channel_count(panner, 2));
        let stereo_pan = panner_graph.render(1.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert!((f64::from(stereo_pan[0]) - 1.2).abs() < 1e-7);

        let mut merger_graph = WebAudioGraph::default();
        assert!(merger_graph.create_context());
        let source = merger_graph.create_node(3).unwrap();
        assert!(merger_graph.configure_buffer(source, 2, 1, f64::from(SAMPLE_RATE)));
        assert!(merger_graph.set_buffer_channel(source, 0, &[0.8]));
        assert!(merger_graph.set_buffer_channel(source, 1, &[0.4]));
        assert!(merger_graph.start_buffer(source, Some(0.0), 0.0, None, false, 0.0, 0.0));
        let merger = merger_graph.create_channel_merger(2).unwrap();
        assert!(merger_graph.connect_ports(source, merger, 0, 0));
        assert!(merger_graph.connect(merger, 0));
        let speakers = merger_graph.render(1.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert!((f64::from(speakers[0]) - 0.6).abs() < 1e-7);
        assert!(merger_graph.set_channel_interpretation(merger, "discrete"));
        let discrete = merger_graph.render(1.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert!((f64::from(discrete[0]) - 0.8).abs() < 1e-7);

        let mut destination_graph = WebAudioGraph::default();
        assert!(destination_graph.create_context());
        let merger = destination_graph.create_channel_merger(4).unwrap();
        for (port, value) in [0.1, 0.2, 0.3, 0.4].into_iter().enumerate() {
            let source = destination_graph.create_node(2).unwrap();
            assert!(destination_graph.set_param_value(source, 2, value));
            assert!(destination_graph.start_node(source, Some(0.0)));
            assert!(destination_graph.connect_ports(
                source,
                merger,
                0,
                u8::try_from(port).unwrap()
            ));
        }
        assert!(destination_graph.connect(merger, 0));
        let speakers = destination_graph
            .render(1.0 / f64::from(SAMPLE_RATE))
            .unwrap();
        assert!((f64::from(speakers[0]) - 0.2).abs() < 1e-7);
        assert!((f64::from(speakers[1]) - 0.3).abs() < 1e-7);
        assert!(destination_graph.set_channel_interpretation(0, "discrete"));
        let discrete = destination_graph
            .render(1.0 / f64::from(SAMPLE_RATE))
            .unwrap();
        assert!((f64::from(discrete[0]) - 0.1).abs() < 1e-7);
        assert!((f64::from(discrete[1]) - 0.2).abs() < 1e-7);
    }

    #[test]
    fn dynamics_compressor_defaults_predelay_and_reduction_are_observable() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let compressor = graph.create_node(6).unwrap();
        assert_eq!(
            (
                graph.channel_count(compressor),
                graph.channel_count_mode(compressor)
            ),
            (2, "clamped-max")
        );
        assert_eq!(graph.param_value(compressor, 7), Some(-24.0));
        assert_eq!(graph.param_value(compressor, 8), Some(30.0));
        assert_eq!(graph.param_value(compressor, 9), Some(12.0));
        assert_eq!(graph.param_value(compressor, 10), Some(0.003));
        assert_eq!(graph.param_value(compressor, 11), Some(0.25));
        assert!(graph.reduction(compressor).abs() < 1e-12);
        assert!(!graph.set_channel_count(compressor, 3));
        assert!(!graph.set_channel_count_mode(compressor, "max"));
        let source = graph.create_node(2).unwrap();
        assert!(graph.set_param_value(source, 2, 0.8));
        assert!(graph.start_node(source, Some(0.0)));
        assert!(graph.connect(source, compressor));
        assert!(graph.connect(compressor, 0));

        let rendered = graph.render(0.2).unwrap();
        assert_eq!(rendered.len(), 9600 * 2);
        assert!(rendered[..288 * 2].iter().all(|sample| *sample == 0.0));
        assert!(rendered[288 * 2].abs() > 0.0);
        assert!(graph.reduction(compressor) < -1.0);
    }

    #[test]
    fn dynamics_compressor_curve_is_continuous_monotonic_and_ratio_correct() {
        let coefficients = CompressorCoefficients::new(-24.0, 30.0, 4.0, 0.003, 0.25, 48_000.0);
        assert!((coefficients.saturate(0.01) - 0.01).abs() < 1e-12);
        let linear_threshold = compressor_db_to_linear(-24.0);
        let knee_end = compressor_db_to_linear(6.0);
        assert!((coefficients.saturate(linear_threshold) - linear_threshold).abs() < 1e-12);
        assert!(
            (coefficients.saturate(knee_end * 0.999) - coefficients.saturate(knee_end * 1.001))
                .abs()
                < 0.001,
            "{} {}",
            coefficients.saturate(knee_end * 0.999),
            coefficients.saturate(knee_end * 1.001)
        );
        let mut previous = 0.0;
        for step in 0..=80 {
            let level = -40.0 + f64::from(step);
            let output = coefficients.saturate(compressor_db_to_linear(level));
            assert!(output > previous, "dB step {step}");
            previous = output;
        }
        let input_10 = compressor_db_to_linear(10.0);
        let input_12 = compressor_db_to_linear(12.0);
        let slope = (compressor_linear_to_db(coefficients.saturate(input_12))
            - compressor_linear_to_db(coefficients.saturate(input_10)))
            / 2.0;
        assert!((slope - 0.25).abs() < 1e-5, "slope {slope}");
        assert!(coefficients.linear_post_gain > 1.0);
    }

    #[test]
    fn dynamics_compressor_state_converges_to_curve_and_links_stereo_gain() {
        let parameters = [-24.0, 30.0, 12.0, 0.003, 0.25];
        let coefficients = CompressorCoefficients::new(
            parameters[0],
            parameters[1],
            parameters[2],
            parameters[3],
            parameters[4],
            48_000.0,
        );
        let mut state = CompressorState::new();
        let mut output = [0.0; MAX_CHANNELS];
        let mut reduction = 0.0;
        for sample in 0..(5 * 48_000) {
            let (frame, meter) =
                state.process([1.0, 0.2, 0.0, 0.0, 0.0, 0.0], 2, sample, parameters);
            if sample < 288 {
                assert!(frame.iter().all(|sample| sample.abs() < 1e-12));
            }
            output = frame;
            reduction = meter;
        }
        let attenuation = coefficients.saturate(1.0);
        let steady_gain = coefficients.linear_post_gain * attenuation;
        assert!((output[0] - steady_gain).abs() < 1e-4);
        assert!((output[1] - steady_gain * 0.2).abs() < 1e-4);
        assert!(
            (reduction - compressor_linear_to_db(attenuation)).abs() < 0.05,
            "reduction {reduction}, expected {}, gain {}",
            compressor_linear_to_db(attenuation),
            state.compressor_gain
        );
    }

    #[test]
    fn dynamics_compressor_attack_and_release_rates_change_envelope_state() {
        let feed = |attack: f64, release: f64| {
            let parameters = [-24.0, 0.0, 20.0, attack, release];
            let mut state = CompressorState::new();
            for sample in 0..4800 {
                let _ = state.process([1.0; MAX_CHANNELS], 2, sample, parameters);
            }
            (state, parameters)
        };
        let (mut fast_attack, fast_parameters) = feed(0.003, 0.01);
        let (mut slow_attack, slow_parameters) = feed(0.05, 0.5);
        let fast_during_attack = fast_attack.compressor_gain;
        let slow_during_attack = slow_attack.compressor_gain;
        assert!(fast_during_attack < slow_during_attack);
        for sample in 4800..9600 {
            let _ = fast_attack.process([0.0; MAX_CHANNELS], 2, sample, fast_parameters);
            let _ = slow_attack.process([0.0; MAX_CHANNELS], 2, sample, slow_parameters);
        }
        assert!(fast_attack.compressor_gain > slow_attack.compressor_gain);
        assert!(fast_attack.metering_gain > slow_attack.metering_gain);
    }

    #[test]
    fn delay_feedback_loop_renders_exponentially_decaying_echoes() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(3).unwrap();
        assert!(graph.configure_buffer(source, 1, 1, f64::from(SAMPLE_RATE)));
        assert!(graph.set_buffer_channel(source, 0, &[1.0]));
        assert!(graph.start_buffer(source, Some(0.0), 0.0, None, false, 0.0, 0.0));
        let delay = graph.create_delay(0.01).unwrap();
        let feedback = graph.create_node(1).unwrap();
        assert!(graph.set_param_value(delay, 0, 4.0 / f64::from(SAMPLE_RATE)));
        assert!(graph.set_param_value(feedback, 0, 0.5));
        assert!(graph.connect(source, delay));
        assert!(graph.connect(delay, feedback));
        assert!(graph.connect(feedback, delay));
        assert!(graph.connect(delay, 0));
        assert!(
            graph.connect(feedback, delay),
            "duplicate connect is idempotent"
        );

        let rendered = graph.render(20.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert_eq!(rendered.len(), 40);
        for (frame, expected) in [(4, 1.0), (8, 0.5), (12, 0.25), (16, 0.125)] {
            for channel in 0..2 {
                assert!((rendered[frame * 2 + channel] - expected).abs() < 1e-7);
            }
        }
    }

    #[test]
    fn feedback_delay_with_zero_requested_time_has_one_sample_latency() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(3).unwrap();
        assert!(graph.configure_buffer(source, 1, 1, f64::from(SAMPLE_RATE)));
        assert!(graph.set_buffer_channel(source, 0, &[1.0]));
        assert!(graph.start_buffer(source, Some(0.0), 0.0, None, false, 0.0, 0.0));
        let delay = graph.create_delay(0.01).unwrap();
        assert!(graph.set_param_value(delay, 0, 0.0));
        assert!(graph.connect(source, delay));
        assert!(graph.connect(delay, delay));
        assert!(graph.connect(delay, 0));
        let rendered = graph.render(5.0 / f64::from(SAMPLE_RATE)).unwrap();
        assert!(rendered[0].abs() < 1e-12);
        assert!(
            rendered[2..]
                .iter()
                .all(|sample| (*sample - 1.0).abs() < 1e-7),
            "{rendered:?}"
        );
    }

    #[test]
    fn two_delay_feedback_cycle_uses_both_histories_as_state_boundaries() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(3).unwrap();
        assert!(graph.configure_buffer(source, 1, 1, f64::from(SAMPLE_RATE)));
        assert!(graph.set_buffer_channel(source, 0, &[1.0]));
        assert!(graph.start_buffer(source, Some(0.0), 0.0, None, false, 0.0, 0.0));
        let first_delay = graph.create_delay(0.01).unwrap();
        let second_delay = graph.create_delay(0.01).unwrap();
        let forward_gain = graph.create_node(1).unwrap();
        let return_gain = graph.create_node(1).unwrap();
        assert!(graph.set_param_value(first_delay, 0, 2.0 / f64::from(SAMPLE_RATE)));
        assert!(graph.set_param_value(second_delay, 0, 3.0 / f64::from(SAMPLE_RATE)));
        assert!(graph.set_param_value(forward_gain, 0, 0.5));
        assert!(graph.set_param_value(return_gain, 0, 0.25));
        assert!(graph.connect(source, first_delay));
        assert!(graph.connect(first_delay, forward_gain));
        assert!(graph.connect(forward_gain, second_delay));
        assert!(graph.connect(second_delay, return_gain));
        assert!(graph.connect(return_gain, first_delay));
        assert!(graph.connect(first_delay, 0));

        let rendered = graph.render(15.0 / f64::from(SAMPLE_RATE)).unwrap();
        for sample in 0..15 {
            let actual = f64::from(rendered[sample * 2]);
            let wanted = match sample {
                2 => 1.0,
                7 => 0.125,
                12 => 0.015_625,
                _ => 0.0,
            };
            assert!(
                (actual - wanted).abs() < 1e-7,
                "frame {sample}: {rendered:?}"
            );
        }
    }

    #[test]
    fn rejects_new_edge_when_any_return_path_avoids_delay() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let first = graph.create_node(1).unwrap();
        let second = graph.create_node(1).unwrap();
        let delay = graph.create_delay(0.1).unwrap();
        assert!(graph.connect(first, second));
        assert!(graph.connect(first, delay));
        assert!(graph.connect(delay, second));
        assert!(!graph.connect(second, first));
    }

    #[test]
    fn delay_shifts_constant_source_and_biquad_dc_gains_match_theory() {
        let mut graph = WebAudioGraph::default();
        assert!(graph.create_context());
        let source = graph.create_node(2).unwrap();
        let delay = graph.create_delay(0.1).unwrap();
        assert!(graph.start_node(source, Some(0.0)));
        assert!(graph.set_param_value(delay, 0, 0.001));
        assert!(graph.connect(source, delay));
        assert!(graph.connect(delay, 0));
        let rendered = graph.render(0.002).unwrap();
        assert!(rendered[0].abs() < 1e-9);
        assert!(rendered[94].abs() < 1e-9);
        assert!((rendered[96] - 1.0).abs() < 1e-6);
        let lowpass = biquad_coefficients(BiquadType::Lowpass, 1_000.0, 0.707, 0.0);
        let highpass = biquad_coefficients(BiquadType::Highpass, 1_000.0, 0.707, 0.0);
        assert!((lowpass[0] + lowpass[1] + lowpass[2]) / (1.0 + lowpass[3] + lowpass[4]) > 0.999);
        assert!((highpass[0] + highpass[1] + highpass[2]).abs() < 1e-12);
    }
}
