//! Deterministic offline Web Audio graph construction and rendering.

use std::collections::{BTreeMap, BTreeSet, HashMap};

pub(crate) const SAMPLE_RATE: u32 = 48_000;
const DESTINATION: u64 = 0;
const GAIN_PARAM: u8 = 0;
const FREQUENCY_PARAM: u8 = 1;
const OFFSET_PARAM: u8 = 2;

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
            NodeKind::Oscillator { stop, .. } | NodeKind::ConstantSource { stop, .. } => {
                *stop = (*stop).min(when);
                true
            }
            _ => false,
        }
    }

    pub(crate) fn connect(&mut self, source: u64, destination: u64) -> bool {
        if source == destination
            || source == DESTINATION
            || !self.nodes.contains_key(&source)
            || !self.nodes.contains_key(&destination)
            || self.path_exists(destination, source)
        {
            return false;
        }
        self.nodes
            .get_mut(&source)
            .expect("validated source")
            .outputs
            .insert(destination);
        true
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

    fn path_exists(&self, from: u64, target: u64) -> bool {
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
                if visited.insert(*next) {
                    pending.push(*next);
                }
            }
        }
        false
    }

    fn parameter(&self, id: u64, which: u8) -> Option<&AudioParam> {
        match (&self.nodes.get(&id)?.kind, which) {
            (NodeKind::Gain { gain }, GAIN_PARAM)
            | (
                NodeKind::Oscillator {
                    frequency: gain, ..
                },
                FREQUENCY_PARAM,
            )
            | (NodeKind::ConstantSource { offset: gain, .. }, OFFSET_PARAM) => Some(gain),
            _ => None,
        }
    }

    fn parameter_mut(&mut self, id: u64, which: u8) -> Option<&mut AudioParam> {
        match (&mut self.nodes.get_mut(&id)?.kind, which) {
            (NodeKind::Gain { gain }, GAIN_PARAM)
            | (
                NodeKind::Oscillator {
                    frequency: gain, ..
                },
                FREQUENCY_PARAM,
            )
            | (NodeKind::ConstantSource { offset: gain, .. }, OFFSET_PARAM) => Some(gain),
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

    fn topological_order(&self) -> Option<Vec<u64>> {
        let mut incoming: HashMap<u64, usize> =
            self.nodes.keys().map(|id| (*id, 0_usize)).collect();
        for node in self.nodes.values() {
            for output in &node.outputs {
                *incoming.get_mut(output)? += 1;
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
                let count = incoming.get_mut(output)?;
                *count = count.checked_sub(1)?;
                if *count == 0 {
                    ready.insert(*output);
                }
            }
        }
        (ordered.len() == self.nodes.len()).then_some(ordered)
    }

    /// Renders interleaved stereo PCM at 48 kHz. Empty output means the graph has no
    /// started source and should not be added to the offline mix.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn render(&self, seconds: f64) -> Result<Vec<f32>, String> {
        if !seconds.is_finite() || seconds <= 0.0 {
            return Err("Web Audio duration must be finite and positive".to_owned());
        }
        let active_source = self.nodes.values().any(|node| match node.kind {
            NodeKind::Oscillator { start, stop, .. }
            | NodeKind::ConstantSource { start, stop, .. } => {
                start.is_some_and(|start| start < stop && start < seconds)
            }
            NodeKind::Gain { .. } | NodeKind::Destination => false,
        });
        if !active_source {
            return Ok(Vec::new());
        }
        let ordered = self
            .topological_order()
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
        let max_id = usize::try_from(self.next_node).map_err(|_| "Web Audio node id overflow")?;
        let samples = (seconds * f64::from(SAMPLE_RATE)).round();
        if !samples.is_finite() || samples <= 0.0 || samples > 2_147_483_648.0 {
            return Err("Web Audio duration is outside the supported sample range".to_owned());
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let sample_count = samples as usize;
        let mut phases = vec![0.0_f64; max_id];
        let mut values = vec![[0.0_f64; 2]; max_id];
        let mut output = Vec::with_capacity(sample_count.saturating_mul(2));
        for index in 0..sample_count {
            #[allow(clippy::cast_precision_loss)]
            let time = index as f64 / f64::from(SAMPLE_RATE);
            for &id in &ordered {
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
                };
                values[slot] = sample;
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

#[cfg(test)]
mod tests {
    use super::{SAMPLE_RATE, WebAudioGraph};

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
}
