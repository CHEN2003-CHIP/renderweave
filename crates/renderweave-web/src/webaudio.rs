//! Deterministic offline Web Audio graph construction and rendering.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

pub(crate) const SAMPLE_RATE: u32 = 48_000;
const DESTINATION: u64 = 0;
const GAIN_PARAM: u8 = 0;
const FREQUENCY_PARAM: u8 = 1;
const OFFSET_PARAM: u8 = 2;
const Q_PARAM: u8 = 3;
const DETUNE_PARAM: u8 = 4;
const PLAYBACK_RATE_PARAM: u8 = 5;
const PAN_PARAM: u8 = 6;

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
    MediaElementSource {
        element: i64,
    },
}

#[derive(Clone, Debug)]
struct Node {
    kind: NodeKind,
    outputs: BTreeSet<u64>,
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
        self.nodes.insert(
            DESTINATION,
            Node {
                kind: NodeKind::Destination,
                outputs: BTreeSet::new(),
            },
        );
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
            _ => return None,
        };
        let id = self.next_node;
        self.next_node = self.next_node.checked_add(1)?;
        self.nodes.insert(
            id,
            Node {
                kind,
                outputs: BTreeSet::new(),
            },
        );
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
            Node {
                kind: NodeKind::Delay {
                    delay_time: AudioParam::new(0.0),
                    max_delay_seconds,
                },
                outputs: BTreeSet::new(),
            },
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
        self.nodes.insert(
            id,
            Node {
                kind: NodeKind::MediaElementSource { element },
                outputs: BTreeSet::new(),
            },
        );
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
        if !(1..=2).contains(&channels)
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

    pub(crate) fn connect(&mut self, source: u64, destination: u64) -> bool {
        if source == DESTINATION
            || !self.nodes.contains_key(&source)
            || !self.nodes.contains_key(&destination)
        {
            return false;
        }
        let source_node = self.nodes.get(&source).expect("validated source");
        if source_node.outputs.contains(&destination) {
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
            .insert(destination);
        true
    }

    fn is_delay(&self, id: u64) -> bool {
        self.nodes
            .get(&id)
            .is_some_and(|node| matches!(node.kind, NodeKind::Delay { .. }))
    }

    pub(crate) fn disconnect(&mut self, source: u64, destination: Option<u64>) -> bool {
        let Some(node) = self.nodes.get_mut(&source) else {
            return false;
        };
        if let Some(destination) = destination {
            node.outputs.remove(&destination);
        } else {
            node.outputs.clear();
        }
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
            if node.outputs.contains(&target) {
                return true;
            }
            for next in &node.outputs {
                if !self.is_delay(*next) && visited.insert(*next) {
                    pending.push(*next);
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
            | (NodeKind::StereoPanner { pan: gain }, PAN_PARAM) => Some(gain),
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
            | (NodeKind::StereoPanner { pan: gain }, PAN_PARAM) => Some(gain),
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
                node.outputs
                    .iter()
                    .any(|output| self.path_exists(*output, *id))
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
            if current == target || node.outputs.contains(&target) {
                return true;
            }
            for next in &node.outputs {
                if visited.insert(*next) {
                    pending.push(*next);
                }
            }
        }
        false
    }

    fn topological_order(&self, feedback_delays: &BTreeSet<u64>) -> Option<Vec<u64>> {
        let mut incoming: HashMap<u64, usize> =
            self.nodes.keys().map(|id| (*id, 0_usize)).collect();
        for node in self.nodes.values() {
            for output in &node.outputs {
                if !feedback_delays.contains(output) {
                    *incoming.get_mut(output)? += 1;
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
            for output in &self.nodes.get(&id)?.outputs {
                if feedback_delays.contains(output) {
                    continue;
                }
                let count = incoming.get_mut(output)?;
                *count = count.checked_sub(1)?;
                if *count == 0 {
                    ready.insert(*output);
                }
            }
        }
        (ordered.len() == self.nodes.len()).then_some(ordered)
    }

    /// Propagates the small set of channel-layout producers through nodes that
    /// preserve their input layout. Mono paths remain mono until a stereo source,
    /// media input, or `StereoPanner` produces two channels. This matters because
    /// the `StereoPanner` equal-power law differs for mono and stereo inputs.
    fn stereo_outputs(&self) -> BTreeSet<u64> {
        let mut stereo: BTreeSet<u64> = self
            .nodes
            .iter()
            .filter_map(|(id, node)| {
                matches!(
                    node.kind,
                    NodeKind::BufferSource { ref channels, .. } if channels.len() > 1
                )
                .then_some(*id)
                .or_else(|| matches!(node.kind, NodeKind::StereoPanner { .. }).then_some(*id))
                // Decoded media inputs currently arrive as interleaved stereo PCM.
                .or_else(|| matches!(node.kind, NodeKind::MediaElementSource { .. }).then_some(*id))
            })
            .collect();
        loop {
            let previous = stereo.len();
            let current = stereo.clone();
            for source in current {
                let Some(node) = self.nodes.get(&source) else {
                    continue;
                };
                for output in &node.outputs {
                    if self.nodes.get(output).is_some_and(|node| {
                        matches!(
                            node.kind,
                            NodeKind::Gain { .. }
                                | NodeKind::Delay { .. }
                                | NodeKind::Biquad { .. }
                        )
                    }) {
                        stereo.insert(*output);
                    }
                }
            }
            if stereo.len() == previous {
                return stereo;
            }
        }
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
            | NodeKind::Destination => false,
            NodeKind::MediaElementSource { .. } => true,
        });
        if !active_source {
            return Ok(Vec::new());
        }
        let feedback_delays = self.feedback_delays();
        let ordered = self
            .topological_order(&feedback_delays)
            .ok_or_else(|| "Web Audio graph contains a cycle".to_owned())?;
        let mut incoming: HashMap<u64, Vec<u64>> =
            self.nodes.keys().map(|id| (*id, Vec::new())).collect();
        for (source, node) in &self.nodes {
            for output in &node.outputs {
                incoming
                    .get_mut(output)
                    .ok_or_else(|| "Web Audio connection has no destination".to_owned())?
                    .push(*source);
            }
        }
        let stereo_outputs = self.stereo_outputs();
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
        let mut delay_lines = HashMap::<u64, VecDeque<[f64; 2]>>::new();
        for (id, node) in &self.nodes {
            if let NodeKind::Delay {
                max_delay_seconds, ..
            } = node.kind
            {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let capacity = (max_delay_seconds * f64::from(SAMPLE_RATE)).ceil() as usize + 2;
                delay_lines.insert(*id, VecDeque::from(vec![[0.0; 2]; capacity]));
            }
        }
        let mut biquad_states = HashMap::<u64, [[f64; 2]; 2]>::new();
        let mut values = vec![[0.0_f64; 2]; max_id];
        let mut output = Vec::with_capacity(sample_count.saturating_mul(2));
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
                    delay_time,
                    max_delay_seconds,
                    time,
                    true,
                );
            }
            for &id in &ordered {
                if feedback_delays.contains(&id) {
                    continue;
                }
                #[allow(clippy::cast_possible_truncation)]
                let slot = id as usize;
                let sample = match self.nodes.get(&id).expect("ordered node").kind {
                    NodeKind::Destination => {
                        let mut sum = [0.0_f64; 2];
                        for source in &incoming[&id] {
                            #[allow(clippy::cast_possible_truncation)]
                            let source = *source as usize;
                            sum[0] += values[source][0];
                            sum[1] += values[source][1];
                        }
                        sum
                    }
                    NodeKind::Gain { ref gain } => {
                        let mut sum = [0.0_f64; 2];
                        for source in &incoming[&id] {
                            #[allow(clippy::cast_possible_truncation)]
                            let source = *source as usize;
                            sum[0] += values[source][0];
                            sum[1] += values[source][1];
                        }
                        let gain = gain.value_at(time);
                        [sum[0] * gain, sum[1] * gain]
                    }
                    NodeKind::ConstantSource {
                        ref offset,
                        start,
                        stop,
                    } => {
                        if start.is_some_and(|start| time >= start && time < stop) {
                            let value = offset.value_at(time);
                            [value, value]
                        } else {
                            [0.0, 0.0]
                        }
                    }
                    NodeKind::Oscillator {
                        wave,
                        ref frequency,
                        start,
                        stop,
                    } => {
                        if start.is_some_and(|start| time >= start && time < stop) {
                            let phase = phases[slot];
                            let normalized = phase / std::f64::consts::TAU;
                            let value = match wave {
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
                            phases[slot] = (phase
                                + std::f64::consts::TAU * frequency.value_at(time)
                                    / f64::from(SAMPLE_RATE))
                                % std::f64::consts::TAU;
                            [value, value]
                        } else {
                            [0.0, 0.0]
                        }
                    }
                    NodeKind::BufferSource {
                        ref channels,
                        sample_rate,
                        ref playback_rate,
                        start,
                        stop,
                        offset_seconds,
                        duration_seconds,
                        looped,
                        loop_start_seconds,
                        loop_end_seconds,
                    } => {
                        let active = start.is_some_and(|start| time >= start && time < stop)
                            && duration_seconds
                                .is_none_or(|duration| buffer_consumed[slot] < duration)
                            && !channels.is_empty();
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
                                && loop_end_seconds <= length_seconds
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
                            if looped && position >= end_frame {
                                position = start_frame
                                    + (position - end_frame) % (end_frame - start_frame);
                            }
                            let result = if (0.0..length as f64).contains(&position) {
                                let base = position.floor();
                                let fraction = position - base;
                                let next = if looped && base + 1.0 >= end_frame {
                                    start_frame.floor()
                                } else {
                                    base + 1.0
                                };
                                let sample_channel = |channel: usize| {
                                    let read = |frame: f64| {
                                        usize::try_from(frame as u64)
                                            .ok()
                                            .and_then(|index| channels[channel].get(index))
                                            .copied()
                                            .unwrap_or(0.0)
                                    };
                                    let first = read(base);
                                    first + (read(next) - first) * fraction
                                };
                                let left = sample_channel(0);
                                let right = if channels.len() == 1 {
                                    left
                                } else {
                                    sample_channel(1)
                                };
                                [left, right]
                            } else {
                                [0.0, 0.0]
                            };
                            buffer_positions[slot] = position
                                + playback_rate.value_at(time) * sample_rate
                                    / f64::from(SAMPLE_RATE);
                            buffer_consumed[slot] += 1.0 / f64::from(SAMPLE_RATE);
                            result
                        } else {
                            [0.0, 0.0]
                        }
                    }
                    NodeKind::Delay {
                        ref delay_time,
                        max_delay_seconds,
                    } => {
                        let mut input = [0.0_f64; 2];
                        for source in &incoming[&id] {
                            #[allow(clippy::cast_possible_truncation)]
                            let source = *source as usize;
                            input[0] += values[source][0];
                            input[1] += values[source][1];
                        }
                        let history = delay_lines.get_mut(&id).expect("initialized delay");
                        history.push_front(input);
                        history.pop_back();
                        delayed_sample(history, delay_time, max_delay_seconds, time, false)
                    }
                    NodeKind::Biquad {
                        filter_type,
                        ref frequency,
                        ref q,
                        ref detune,
                    } => {
                        let mut input = [0.0_f64; 2];
                        for source in &incoming[&id] {
                            #[allow(clippy::cast_possible_truncation)]
                            let source = *source as usize;
                            input[0] += values[source][0];
                            input[1] += values[source][1];
                        }
                        let coefficients = biquad_coefficients(
                            filter_type,
                            frequency.value_at(time),
                            q.value_at(time),
                            detune.value_at(time),
                        );
                        let states = biquad_states.entry(id).or_insert([[0.0; 2]; 2]);
                        let mut filtered = [0.0_f64; 2];
                        for channel in 0..2 {
                            let state = &mut states[channel];
                            let output = coefficients[0] * input[channel] + state[0];
                            state[0] = coefficients[1] * input[channel] - coefficients[3] * output
                                + state[1];
                            state[1] = coefficients[2] * input[channel] - coefficients[4] * output;
                            filtered[channel] = output;
                        }
                        filtered
                    }
                    NodeKind::StereoPanner { ref pan } => {
                        let mut input = [0.0_f64; 2];
                        for source in &incoming[&id] {
                            #[allow(clippy::cast_possible_truncation)]
                            let source = *source as usize;
                            input[0] += values[source][0];
                            input[1] += values[source][1];
                        }
                        let pan = pan.value_at(time).clamp(-1.0, 1.0);
                        let stereo_input = incoming[&id]
                            .iter()
                            .any(|source| stereo_outputs.contains(source));
                        if stereo_input {
                            let x = if pan <= 0.0 { pan + 1.0 } else { pan };
                            let angle = x * std::f64::consts::FRAC_PI_2;
                            let gain_left = angle.cos();
                            let gain_right = angle.sin();
                            if pan <= 0.0 {
                                [input[0] + input[1] * gain_left, input[1] * gain_right]
                            } else {
                                [input[0] * gain_left, input[1] + input[0] * gain_right]
                            }
                        } else {
                            let angle = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
                            [input[0] * angle.cos(), input[0] * angle.sin()]
                        }
                    }
                    NodeKind::MediaElementSource { element } => inputs
                        .get(&element)
                        .and_then(|samples| {
                            let offset = index.checked_mul(2)?;
                            Some([
                                f64::from(*samples.get(offset)?),
                                f64::from(*samples.get(offset + 1)?),
                            ])
                        })
                        .unwrap_or([0.0, 0.0]),
                };
                values[slot] = sample;
            }
            for &id in &feedback_delays {
                let mut input = [0.0_f64; 2];
                for source in &incoming[&id] {
                    #[allow(clippy::cast_possible_truncation)]
                    let source = *source as usize;
                    input[0] += values[source][0];
                    input[1] += values[source][1];
                }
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

/// Reads a fractional delay line. A recurrence boundary is read before its
/// current input is stored and has a minimum latency of one sample; this is what
/// makes `DelayNode` feedback defined while a zero-delay feedback cycle remains
/// an algebraic loop.
fn delayed_sample(
    history: &VecDeque<[f64; 2]>,
    delay_time: &AudioParam,
    max_delay_seconds: f64,
    time: f64,
    recurrence_boundary: bool,
) -> [f64; 2] {
    let delay_seconds = delay_time.value_at(time).clamp(0.0, max_delay_seconds);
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
    let first = history.get(first_index).copied().unwrap_or([0.0; 2]);
    let next = history.get(next_index).copied().unwrap_or(first);
    [
        first[0] + (next[0] - first[0]) * fraction,
        first[1] + (next[1] - first[1]) * fraction,
    ]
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
    use super::{BiquadType, SAMPLE_RATE, WebAudioGraph, biquad_coefficients};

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
        assert!(graph.render(0.1).unwrap().is_empty());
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
