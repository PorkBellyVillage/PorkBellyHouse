use pbh_native_reader::Batch;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Observation {
    pub serial: String,
    pub second: i64,
    pub values: [Option<f32>; 3],
}
impl Observation {
    pub fn new(serial: &str, second: i64, v: [f32; 3]) -> Self {
        Self {
            serial: serial.into(),
            second,
            values: v.map(|x| x.is_finite().then_some(x)),
        }
    }
}

pub(super) const DAY: i64 = 86_400;
const MINUTE: i64 = 60;
const MAX_INTERVALS: usize = 360;
// The statistics source polls once a second. Allow for scheduling jitter.
const CURRENT_MAX_AGE_MS: i64 = 1500;

// Missing metrics are independent. A measured zero is retained in every aggregate.
#[derive(Clone, Copy)]
pub(super) struct Reading(pub [f32; 3]);
impl Reading {
    pub const EMPTY: Self = Self([f32::NAN; 3]);
    pub fn new(loss: Option<f32>, signal: Option<f32>, rate: Option<f32>) -> Self {
        let measured = |v: Option<f32>| v.filter(|n| n.is_finite()).unwrap_or(f32::NAN);
        Self([
            measured(loss.filter(|v| *v >= 0.)),
            measured(signal.filter(|v| *v < 0.)),
            measured(rate.filter(|v| *v >= 0.)),
        ])
    }
    pub fn aggregate(slots: impl Iterator<Item = Self>) -> Self {
        let mut result = Self::EMPTY;
        let mut loss_count = 0;
        for Self([loss, signal, rate]) in slots {
            if loss.is_finite() {
                result.0[0] = if loss_count == 0 {
                    loss
                } else {
                    result.0[0] + loss
                };
                loss_count += 1;
            }
            if signal.is_finite() {
                result.0[1] = result.0[1].min(signal);
            }
            if rate.is_finite() {
                result.0[2] = if result.0[2].is_finite() {
                    result.0[2] + rate
                } else {
                    rate
                };
            }
        }
        if loss_count > 1 {
            result.0[0] /= loss_count as f32;
        }
        result
    }
}

struct Minute {
    seconds: [Reading; 60],
    sums: [f64; 3],
    counts: [u8; 3],
}
impl Default for Minute {
    fn default() -> Self {
        Self {
            seconds: [Reading::EMPTY; 60],
            sums: [0.; 3],
            counts: [0; 3],
        }
    }
}
impl Minute {
    fn set(&mut self, offset: usize, value: Reading) {
        let old = std::mem::replace(&mut self.seconds[offset], value);
        for k in 0..3 {
            if old.0[k].is_finite() {
                self.sums[k] -= f64::from(old.0[k]);
                self.counts[k] -= 1;
            }
            if value.0[k].is_finite() {
                self.sums[k] += f64::from(value.0[k]);
                self.counts[k] += 1;
            }
        }
    }
}
#[derive(Default)]
struct Timeline(BTreeMap<i64, Minute>);
impl Timeline {
    fn set(&mut self, at: i64, value: Reading) {
        let key = at.div_euclid(MINUTE);
        if value.0.iter().all(|v| v.is_nan()) && !self.0.contains_key(&key) {
            return;
        }
        self.0
            .entry(key)
            .or_default()
            .set(at.rem_euclid(MINUTE) as usize, value);
    }
    fn reading(&self, at: i64) -> Reading {
        self.0
            .get(&at.div_euclid(MINUTE))
            .map_or(Reading::EMPTY, |m| {
                m.seconds[at.rem_euclid(MINUTE) as usize]
            })
    }
    // A partial minute reads its actual seconds. Full minutes use the running
    // sum/count so a 24-hour view never scans 86,400 samples on a UI refresh.
    fn mean(&self, metric: usize, first: i64, end: i64) -> Option<f64> {
        if end <= first {
            return None;
        }
        if end == first + 1 {
            let v = self.reading(first).0[metric];
            return v.is_finite().then_some(f64::from(v));
        }
        let (mut sum, mut count) = (0., 0_u32);
        for (&index, minute) in self
            .0
            .range(first.div_euclid(MINUTE)..=(end - 1).div_euclid(MINUTE))
        {
            let low = (first - index * MINUTE).clamp(0, MINUTE) as usize;
            let high = (end - index * MINUTE).clamp(0, MINUTE) as usize;
            if low == 0 && high == 60 {
                sum += minute.sums[metric];
                count += u32::from(minute.counts[metric]);
            } else {
                for point in &minute.seconds[low..high] {
                    let value = point.0[metric];
                    if value.is_finite() {
                        sum += f64::from(value);
                        count += 1;
                    }
                }
            }
        }
        (count > 0).then(|| sum / f64::from(count))
    }
    fn expire(&mut self, now: i64) {
        let cutoff = (now - DAY).div_euclid(MINUTE);
        while self
            .0
            .first_key_value()
            .is_some_and(|(key, _)| *key < cutoff)
        {
            self.0.pop_first();
        }
    }
}
#[derive(Default)]
struct SlotSeries {
    pair: String,
    last_ms: Option<i64>,
    data: Timeline,
}
#[derive(Default)]
pub(super) struct DeviceHistory {
    generation: u64,
    slots: BTreeMap<usize, SlotSeries>,
    combined: Timeline,
    membership_changed: bool,
    pub(super) last_second: Option<i64>,
}
impl DeviceHistory {
    pub(super) fn record(
        &mut self,
        index: usize,
        pair: &str,
        ms: i64,
        value: Reading,
    ) -> Option<i64> {
        if pair.is_empty() {
            return None;
        }
        let slot = self.slots.entry(index).or_default();
        if slot.pair != pair {
            self.membership_changed |= slot.last_ms.is_some();
            *slot = SlotSeries {
                pair: pair.into(),
                ..Default::default()
            };
        }
        if slot.last_ms.is_some_and(|last| ms <= last) {
            return None;
        }
        slot.last_ms = Some(ms);
        let second = ms.div_euclid(1000);
        self.last_second = Some(self.last_second.unwrap_or(second).max(second));
        slot.data.set(second, value);
        Some(second)
    }
    pub(super) fn update_combined(&mut self, seconds: &mut Vec<i64>) -> Vec<i64> {
        if self.membership_changed {
            // A replaced pairing must disappear from the receiver-wide view too.
            // Rebuild only on an identity change, over minutes that still contain data.
            self.membership_changed = false;
            self.combined.0.clear();
            let minutes: std::collections::BTreeSet<_> = self
                .slots
                .values()
                .flat_map(|slot| slot.data.0.keys().copied())
                .collect();
            for key in minutes {
                let slots: Vec<_> = self
                    .slots
                    .values()
                    .filter_map(|s| s.data.0.get(&key))
                    .collect();
                for offset in 0..60 {
                    let point = Reading::aggregate(slots.iter().map(|m| m.seconds[offset]));
                    self.combined.set(key * MINUTE + offset as i64, point);
                }
            }
            self.last_second = self
                .slots
                .values()
                .filter_map(|s| s.last_ms)
                .max()
                .map(|ms| ms.div_euclid(1000));
            seconds.sort_unstable();
            seconds.dedup();
            return std::mem::take(seconds);
        }
        seconds.sort_unstable();
        seconds.dedup();
        for &second in seconds.iter() {
            let sample = Reading::aggregate(self.slots.values().map(|s| s.data.reading(second)));
            self.combined.set(second, sample);
        }
        std::mem::take(seconds)
    }
    pub(super) fn retain_slots(&mut self, mut keep: impl FnMut(usize, &str) -> bool) {
        let before = self.slots.len();
        self.slots.retain(|i, s| keep(*i, &s.pair));
        self.membership_changed |= before != self.slots.len();
    }
    pub(super) fn at(&self, index: usize, pair: &str, second: i64) -> Reading {
        self.slots
            .get(&index)
            .filter(|s| s.pair == pair)
            .map_or(Reading::EMPTY, |s| s.data.reading(second))
    }
    pub(super) fn latest(&self, index: usize, pair: &str, clock_ms: i64) -> Reading {
        self.slots
            .get(&index)
            .filter(|s| s.pair == pair)
            .and_then(|s| s.last_ms.map(|ms| (s, ms)))
            .filter(|(_, ms)| clock_ms.saturating_sub(*ms) <= CURRENT_MAX_AGE_MS)
            .map_or(Reading::EMPTY, |(s, ms)| {
                s.data.reading(ms.div_euclid(1000))
            })
    }
    pub(super) fn points(
        &self,
        grid: &Grid,
        metric: usize,
        slot: Option<(usize, &str)>,
    ) -> Vec<Option<f64>> {
        let data = match slot {
            None => Some(&self.combined),
            Some((i, pair)) => self
                .slots
                .get(&i)
                .filter(|s| s.pair == pair)
                .map(|s| &s.data),
        };
        grid.bins()
            .map(|(low, high)| data.and_then(|d| d.mean(metric, low, high)))
            .collect()
    }
}

pub(super) struct Grid {
    first: i64,
    span: usize,
    intervals: usize,
}
impl Grid {
    pub fn new(end: i64, window: usize, step: usize) -> Self {
        let span = window.clamp(1, DAY as usize);
        Self {
            first: end - span as i64,
            span,
            intervals: span.div_ceil(step.max(1)).clamp(1, MAX_INTERVALS),
        }
    }
    pub fn bins(&self) -> impl Iterator<Item = (i64, i64)> + '_ {
        let edge = |i| self.first + (i * self.span / self.intervals) as i64;
        (0..=self.intervals).map(move |i| {
            let from = edge(i);
            (
                from,
                if i == self.intervals {
                    from + 1
                } else {
                    edge(i + 1)
                },
            )
        })
    }
}

#[derive(Default)]
pub(crate) struct History {
    devices: BTreeMap<String, DeviceHistory>,
    pub(super) now: i64,
    expired_minute: Option<i64>,
    reader_clock: Option<(u64, std::time::Instant)>,
}
impl History {
    pub(super) fn first_observation(&self) -> bool {
        self.expired_minute.is_none()
    }
    pub(super) fn advance(&mut self, second: i64) {
        self.now = second;
        let minute = second.div_euclid(MINUTE);
        if self.expired_minute == Some(minute) {
            return;
        }
        self.expired_minute = Some(minute);
        for device in self.devices.values_mut() {
            device.combined.expire(second);
            for slot in device.slots.values_mut() {
                slot.data.expire(second);
            }
        }
    }
    pub(super) fn retain_devices(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.devices.retain(|serial, _| keep(serial));
    }
    pub(super) fn device(&mut self, serial: &str, generation: u64) -> &mut DeviceHistory {
        if !self.devices.contains_key(serial) {
            self.devices.insert(serial.into(), DeviceHistory::default());
        }
        let device = self.devices.get_mut(serial).unwrap();
        if device.generation != generation {
            *device = DeviceHistory {
                generation,
                ..Default::default()
            };
        }
        device
    }
    pub(super) fn get(&self, serial: &str, generation: u64) -> Option<&DeviceHistory> {
        self.devices
            .get(serial)
            .filter(|d| d.generation == generation)
    }
    pub(super) fn clock_ms(&self) -> i64 {
        self.reader_clock.map_or(self.now * 1000, |(ms, received)| {
            ms.saturating_add(received.elapsed().as_millis() as u64) as i64
        })
    }
    pub(super) fn end(&self) -> i64 {
        // GUI refreshes between reader frames can move "now" but cannot create a sample.
        let now = self.clock_ms().div_euclid(1000);
        // The source completes a poll roughly once a second. Align an immediately
        // preceding interval to the right edge, then let stale data age off it.
        self.devices
            .values()
            .filter_map(|d| d.last_second)
            .max()
            .filter(|&last| (now - last).abs() <= 1)
            .unwrap_or(now)
    }
    pub(super) fn observations(
        device: &DeviceHistory,
        serial: &str,
        seconds: &[i64],
    ) -> Vec<Observation> {
        seconds
            .iter()
            .map(|&s| Observation::new(serial, s, device.combined.reading(s).0))
            .collect()
    }
    pub(crate) fn observe(&mut self, batch: &Batch) -> Vec<Observation> {
        let mut observations = Vec::new();
        let Some(clock) = batch.radio_clock_ms else {
            return observations;
        };
        if !self
            .reader_clock
            .is_some_and(|(previous, _)| previous == clock)
        {
            self.reader_clock = Some((clock, std::time::Instant::now()));
        }
        let now = (clock / 1000) as i64;
        self.advance(now);
        self.retain_devices(|id| batch.receivers.iter().any(|r| r.serial == id));
        for r in &batch.receivers {
            let device = self.device(&r.serial, r.generation);
            if !r.ready || !r.error.is_empty() {
                continue;
            }
            device.retain_slots(|i, id| r.slots.get(i).is_some_and(|s| s.paired && s.pair == id));
            let mut changed = Vec::new();
            for (index, slot) in r.slots.iter().enumerate().filter(|(_, s)| s.paired) {
                let Some(sample) = &slot.radio else {
                    continue;
                };
                let second = (sample.at_ms / 1000) as i64;
                if second < now - DAY || second > now + 1 {
                    continue;
                }
                if let Some(t) = device.record(
                    index,
                    &slot.pair,
                    sample.at_ms as i64,
                    Reading::new(sample.loss, sample.signal, sample.rate),
                ) {
                    changed.push(t);
                }
            }
            let changed = device.update_combined(&mut changed);
            observations.extend(Self::observations(device, &r.serial, &changed));
        }
        observations
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn frame(clock: u64, stamp: u64, generation: u64, pair: &str, measured: bool) -> Batch {
        Batch::decode(&serde_json::to_vec(&json!({
            "schema":1,"radio_clock_ms":clock,"driver":"live",
            "maintenance":{"installed":"openhouse","path":"","version":"","processes":[],"error":""},
            "receivers":[{"serial":"receiver","generation":generation,"ready":true,"error":"",
                "slots":[{"online":true,"paired":true,"pair":pair,"radio":{
                    "at_ms":stamp,"loss":measured.then_some(0.),"rate":measured.then_some(2.),"signal":measured.then_some(-100.)}}]}]
        })).unwrap()).unwrap()
    }

    #[test]
    fn ordinary_background_frames_advance_only_on_new_statistics() {
        let mut history = History::default();
        // The ordinary frame has no tuning payload: visual route is immaterial.
        history.observe(&frame(1_100, 1_000, 1, "first", true));
        for clock in [1_300, 1_500, 2_100, 3_300] {
            history.observe(&frame(clock, 1_000, 1, "first", true));
        }
        let device = history.get("receiver", 1).unwrap();
        let grid = Grid::new(history.end(), 3, 1);
        assert_eq!(device.points(&grid, 0, None), [None, Some(0.), None, None]);
        assert_eq!(
            device.points(&grid, 1, None),
            [None, Some(-100.), None, None]
        );
        history.observe(&frame(4_200, 4_000, 1, "first", false));
        history.observe(&frame(5_200, 5_000, 1, "first", true));
        let device = history.get("receiver", 1).unwrap();
        assert_eq!(
            device.points(&Grid::new(5, 4, 1), 2, None),
            [Some(2.), None, None, None, Some(2.)]
        );
        // A stalled helper must not freeze its last reading at the "now" label.
        history.reader_clock = Some((
            5_200,
            std::time::Instant::now() - std::time::Duration::from_secs(4),
        ));
        assert_eq!(history.end(), 9);
        assert!(history.get("receiver", 1).unwrap().at(0, "first", 9).0[2].is_nan());
    }

    #[test]
    fn changing_a_pair_or_receiver_generation_drops_its_previous_history() {
        let mut history = History::default();
        history.observe(&frame(1_005, 1_000, 1, "old", true));
        history.observe(&frame(2_010, 2_000, 1, "new", true));
        let grid = Grid::new(2, 1, 1);
        let unit = history.get("receiver", 1).unwrap();
        assert_eq!(unit.points(&grid, 2, Some((0, "old"))), [None, None]);
        assert_eq!(unit.points(&grid, 2, Some((0, "new"))), [None, Some(2.)]);
        assert_eq!(unit.points(&grid, 2, None), [None, Some(2.)]);
        history.observe(&frame(3_100, 3_000, 2, "new", true));
        assert!(history.get("receiver", 1).is_none());
        let unit = history.get("receiver", 2).unwrap();
        assert_eq!(
            unit.points(&Grid::new(3, 2, 1), 2, None),
            [None, None, Some(2.)]
        );
    }

    #[test]
    fn a_full_day_stays_bounded_and_preserves_second_level_gaps_and_minute_averages() {
        let mut history = History::default();
        let end = DAY + 3_715;
        let mut touched = Vec::with_capacity(2);
        for t in 0..=end {
            history.advance(t);
            let d = history.device("receiver", 1);
            // Long windows cover valid samples, an extended outage, and one missing second.
            let gap = (end - 1_679..=end - 1_200).contains(&t) || t == end - 1;
            let a = if gap {
                Reading::EMPTY
            } else {
                Reading::new(Some(0.), Some(-58.), Some(2.))
            };
            let b = if gap || t % 2 == 0 {
                Reading::EMPTY
            } else {
                Reading::new(Some(10.), Some(-70.), Some(4.))
            };
            touched.extend(d.record(0, "a", t * 1000, a));
            touched.extend(d.record(1, "b", t * 1000, b));
            d.update_combined(&mut touched);
        }
        let unit = history.get("receiver", 1).unwrap();
        assert!(unit.combined.0.len() <= 1_441);
        assert!(unit.slots.values().all(|s| s.data.0.len() <= 1_441));
        assert!(
            unit.combined.mean(0, 0, 60).is_none(),
            "Expired first minute was evicted"
        );
        let day = Grid::new(end, DAY as usize, 1);
        let loss = unit.points(&day, 0, None);
        let rate = unit.points(&day, 2, None);
        assert_eq!(loss.len(), MAX_INTERVALS + 1);
        assert_eq!(loss[0], Some(2.5)); // Mean of simultaneous online slots first, then of valid seconds.
        assert_eq!(rate[0], Some(4.)); // 2 and 6 kB/s on alternate seconds.
        assert!(loss.iter().any(Option::is_none));
        assert_eq!(
            unit.points(&Grid::new(end, 2, 1), 1, None),
            [Some(-70.), None, Some(-70.)]
        );
        assert_eq!(
            unit.points(&Grid::new(end, 2, 1), 0, Some((0, "a"))),
            [Some(0.), None, Some(0.)]
        );
    }

    #[test]
    fn repeated_updates_in_the_same_second_replace_its_contribution_to_a_minute() {
        let mut h = DeviceHistory::default();
        let mut changed = Vec::new();
        changed.extend(h.record(0, "a", 100, Reading::new(Some(1.), None, Some(1.))));
        h.update_combined(&mut changed);
        changed.extend(h.record(0, "a", 800, Reading::new(Some(3.), None, Some(5.))));
        changed.extend(h.record(1, "b", 800, Reading::new(Some(5.), Some(-70.), Some(7.))));
        h.update_combined(&mut changed);
        assert_eq!(h.combined.mean(0, 0, 60), Some(4.));
        assert_eq!(h.combined.mean(2, 0, 60), Some(12.));
    }
}
