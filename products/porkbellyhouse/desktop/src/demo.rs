use crate::{Fact, MenuChoice, PairNotice, Receiver, SlotRow};
use porkbellyhouse_core::{ReceiverInventory, ReceiverSession, ReceiverSnapshot, SlotSnapshot};
use serde::Deserialize;
use slint::{Model, ModelRc, VecModel};
use std::time::{Duration, Instant};
use std::{
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};

const PAIR_WINDOW: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
struct DeviceFixture {
    letter: String,
    serial: String,
    board: String,
    capacity: usize,
    slots: Vec<Option<DeviceSlot>>,
    facts: Vec<(String, String)>,
    history: Vec<f32>,
}
#[derive(Deserialize)]
struct DeviceSlot {
    name: String,
    #[serde(default)]
    identified: bool,
    #[serde(default)]
    imu: Option<u16>,
    #[serde(default)]
    light: Option<u16>,
    serial: String,
    pair: String,
    online: bool,
    signal: String,
    reverse_signal: String,
    response: String,
    loss: Option<f32>,
    rate: f32,
}
#[derive(Clone, Copy)]
struct Pairing {
    started: Instant,
    target: Option<usize>,
    replacement: bool,
}
struct Unit {
    fixture: DeviceFixture,
    session: Option<ReceiverSession>,
    rows: Rc<VecModel<SlotRow>>,
    history: VecDeque<f32>,
    traffic: VecDeque<f32>,
    pairing: Option<Pairing>,
    notice: Option<(PairNotice, Option<usize>, Instant)>,
    denied: bool,
    slot_result: Option<(&'static str, Instant)>,
}
pub struct Demo {
    inventory: ReceiverInventory,
    units: Vec<Unit>,
    tick: usize,
    next_pair: u64,
    aliases: BTreeMap<String, String>,
    language: crate::language::Language,
    pub receivers: Rc<VecModel<Receiver>>,
}
fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    Rc::new(VecModel::from(rows)).into()
}
fn number(value: Option<f32>) -> slint::SharedString {
    value
        .map(|n| format!("{n:.1}"))
        .unwrap_or_else(|| "—".into())
        .into()
}
impl Demo {
    pub fn new() -> Self {
        let fixtures: Vec<DeviceFixture> =
            serde_json::from_str(include_str!("demo.json")).expect("valid receiver fixtures");
        let units = fixtures
            .into_iter()
            .map(|mut fixture| {
                fixture.slots.resize_with(fixture.capacity, || None);
                Unit {
                    history: VecDeque::new(),
                    traffic: VecDeque::new(),
                    rows: Rc::new(VecModel::default()),
                    fixture,
                    session: None,
                    pairing: None,
                    notice: None,
                    denied: false,
                    slot_result: None,
                }
            })
            .collect();
        let mut demo = Self {
            inventory: ReceiverInventory::default(),
            units,
            tick: 0,
            next_pair: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros() as u64,
            aliases: BTreeMap::new(),
            language: Default::default(),
            receivers: Rc::new(VecModel::default()),
        };
        demo.connect(0);
        demo
    }
    /// 0 = both, 1 = A, 2 = B, 3 = unplugged, 4 = A lacks read permission.
    pub fn connect(&mut self, scenario: i32) {
        for (i, unit) in self.units.iter_mut().enumerate() {
            let wanted = scenario == 0 || scenario == 4 || scenario == i as i32 + 1;
            unit.denied = scenario == 4 && i == 0;
            if unit.denied {
                unit.pairing = None;
                unit.notice = None;
                unit.slot_result = None;
            }
            if wanted && unit.session.is_none() {
                unit.session = Some(self.inventory.attach(&unit.fixture.serial));
                unit.history.clear();
                unit.traffic.clear();
                let active: Vec<_> = unit
                    .fixture
                    .slots
                    .iter()
                    .flatten()
                    .filter(|s| s.online)
                    .collect();
                for t in -59..=0 {
                    let wave = ((self.tick as f32 + t as f32) * 0.35).sin() * 0.5;
                    unit.traffic
                        .push_back(active.iter().map(|s| (s.rate + wave).max(0.)).sum());
                }
                // The replay includes the preceding minute, sampled once per second.
                if !unit.fixture.history.is_empty() {
                    let anchors = &unit.fixture.history;
                    for j in 0..60 {
                        let pos = j as f32 * (anchors.len() - 1) as f32 / 59.0;
                        let left = anchors[pos.floor() as usize];
                        let right = anchors[pos.ceil() as usize];
                        unit.history.push_back(left + (right - left) * pos.fract());
                    }
                }
            } else if !wanted {
                unit.slot_result = None;
                unit.pairing = None;
                unit.notice = None;
                if let Some(previous) = unit.session.take() {
                    self.inventory.detach(&previous);
                }
            }
        }
        self.publish(false);
    }
    pub fn set_preferences(&mut self, prefs: &crate::preferences::Preferences) {
        self.language = prefs.language;
        self.aliases.clone_from(&prefs.demo_aliases);
        self.publish(false);
    }

    pub fn slot_operation(&mut self, serial: &str, action: &str, slot: i32, value: &str) -> bool {
        let Some(unit) = self
            .units
            .iter_mut()
            .find(|u| u.fixture.serial == serial && u.session.is_some() && !u.denied)
        else {
            return false;
        };
        if unit.pairing.is_some() {
            return false;
        }
        if action == "unpair" || action == "start" {
            self.pair_action(serial, action, slot);
            return true;
        }
        let now = Instant::now();
        let rows = &mut unit.fixture.slots;
        let message = if action == "forget-all" {
            if !rows.iter().any(Option::is_some) {
                return false;
            }
            rows.fill_with(|| None);
            "All pairings removed from this dongle."
        } else {
            let Some(device) = usize::try_from(slot)
                .ok()
                .and_then(|i| rows.get_mut(i))
                .and_then(Option::as_mut)
            else {
                return false;
            };
            match action {
                "replace" => {
                    unit.pairing = Some(Pairing {
                        started: now,
                        target: Some(slot as usize),
                        replacement: true,
                    });
                    ""
                }
                "alias" if value.len() <= 59 => {
                    if value.is_empty() {
                        self.aliases.remove(&device.pair);
                        "Original device name restored."
                    } else {
                        self.aliases.insert(device.pair.clone(), value.to_owned());
                        "Device alias saved."
                    }
                }
                "identify" if device.online => {
                    device.identified = true;
                    "Device identified."
                }
                "power-off" if device.online => {
                    device.online = false;
                    "Device powered off. Pairing is retained."
                }
                _ => return false,
            }
        };
        unit.notice = None;
        unit.slot_result = (!message.is_empty()).then_some((message, now));
        self.publish(false);
        true
    }
    pub fn advance(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        self.publish(true);
    }
    pub fn pair_action(&mut self, serial: &str, action: &str, target: i32) {
        let Some(unit) = self
            .units
            .iter_mut()
            .find(|unit| unit.fixture.serial == serial && unit.session.is_some() && !unit.denied)
        else {
            return;
        };
        let now = Instant::now();
        if unit
            .pairing
            .is_some_and(|at| now.duration_since(at.started) >= PAIR_WINDOW)
        {
            self.publish(false);
            return;
        }
        match action {
            "start" if unit.pairing.is_none() => {
                let target = match target {
                    -1 if unit.fixture.slots.iter().any(Option::is_none) => None,
                    n if n >= 0 && matches!(unit.fixture.slots.get(n as usize), Some(None)) => {
                        Some(n as usize)
                    }
                    _ => return,
                };
                unit.pairing = Some(Pairing {
                    started: now,
                    target,
                    replacement: false,
                });
                unit.notice = None;
            }
            "stop" if unit.pairing.take().is_some() => {
                unit.notice = Some((PairNotice::Stopped, None, now));
            }
            "unpair" if unit.pairing.is_none() && target >= 0 => {
                let Some(slot) = unit.fixture.slots.get_mut(target as usize) else {
                    return;
                };
                if slot.take().is_none() {
                    return;
                }
                unit.notice = Some((PairNotice::Unpaired, Some(target as usize), now));
            }
            "respond" => {
                let Some(pairing) = unit.pairing.take() else {
                    return;
                };
                let slot = pairing
                    .target
                    .or_else(|| unit.fixture.slots.iter().position(Option::is_none));
                let Some(slot) = slot.filter(|&n| {
                    unit.fixture
                        .slots
                        .get(n)
                        .is_some_and(|s| s.is_some() == pairing.replacement)
                }) else {
                    unit.notice = Some((PairNotice::Unavailable, None, now));
                    self.publish(false);
                    return;
                };
                unit.fixture.slots[slot] = Some(DeviceSlot {
                    name: "VIVE Tracker 3.0".into(),
                    serial: format!("SIM-{serial}-{:06X}", self.next_pair),
                    pair: format!("F100{:012X}", self.next_pair & 0xffff_ffff_ffff),
                    identified: true,
                    imu: Some(200),
                    light: Some(90),
                    online: true,
                    signal: "−59".into(),
                    reverse_signal: "−62".into(),
                    response: "5 ms".into(),
                    loss: Some(0.0),
                    rate: 10.4,
                });
                self.next_pair += 1;
                unit.notice = Some((PairNotice::Complete, Some(slot), now));
            }
            _ => return,
        }
        unit.slot_result = None;
        self.publish(false);
    }
    fn publish(&mut self, advance: bool) {
        for (i, unit) in self.units.iter_mut().enumerate() {
            let result_expired = unit
                .slot_result
                .is_some_and(|(_, at)| at.elapsed() >= Duration::from_secs(5));
            if result_expired {
                unit.slot_result = None;
            }
            let notice_expired = unit
                .notice
                .as_ref()
                .is_some_and(|(_, _, at)| at.elapsed() >= Duration::from_secs(5));
            if notice_expired {
                unit.notice = None;
            }
            if unit
                .pairing
                .is_some_and(|at| at.started.elapsed() >= PAIR_WINDOW)
            {
                unit.pairing = None;
                unit.notice = Some((PairNotice::Timeout, None, Instant::now()));
            }
            let fixture = &unit.fixture;
            let connected = unit.session.is_some();
            if !connected && self.receivers.row_data(i).is_some_and(|v| !v.connected) {
                continue;
            }
            let wave = (self.tick as f32 * 0.35).sin();
            if advance
                && !result_expired
                && !notice_expired
                && unit.notice.is_none()
                && unit.pairing.is_none()
                && !fixture.slots.iter().flatten().any(|s| s.online)
            {
                continue;
            }
            let samples = (0..fixture.capacity)
                .map(|slot| {
                    let source = fixture.slots.get(slot).and_then(Option::as_ref);
                    SlotSnapshot {
                        paired: source.is_some(),
                        online: source.is_some_and(|s| s.online),
                        device_name: source.map(|s| s.name.clone()),
                        packet_loss_percent: source
                            .and_then(|s| s.loss)
                            .map(|v| (v + wave * 0.1).max(0.0)),
                    }
                })
                .collect();
            if let Some(session) = unit.session.as_ref() {
                if unit.denied {
                    self.inventory
                        .read_failed(session, porkbellyhouse_core::ReadError::PermissionDenied);
                } else {
                    self.inventory
                        .update(session, ReceiverSnapshot { slots: samples });
                }
            }
            let mut rate = 0.;
            let mut loss = 0.;
            let mut online = 0;
            let mut paired = 0;
            let mut first_paired = -1;
            let mut occupancy_changed = false;
            for j in 0..fixture.capacity {
                let current = self.inventory.slot(&fixture.serial, j);
                let meta = fixture
                    .slots
                    .get(j)
                    .and_then(Option::as_ref)
                    .filter(|_| current.is_some());
                let active = current.is_some_and(|s| s.online);
                let value = current
                    .filter(|s| s.online)
                    .and_then(|s| s.packet_loss_percent);
                let speed = meta.filter(|_| active).map(|s| s.rate + wave * 0.5);
                if active {
                    online += 1;
                    loss += value.unwrap_or_default();
                    rate += speed.unwrap_or_default();
                }
                if meta.is_some() {
                    if paired == 0 {
                        first_paired = j as i32;
                    }
                    paired += 1;
                }
                let row = SlotRow {
                    label: format!("{j:02}").into(),
                    model: meta.map_or("", |s| s.name.as_str()).into(),
                    nickname: meta
                        .and_then(|s| self.aliases.get(&s.pair))
                        .map_or("", String::as_str)
                        .into(),
                    imu_hz: meta
                        .filter(|_| active)
                        .and_then(|s| s.imu)
                        .map_or_else(|| "—".to_owned(), |n| n.to_string())
                        .into(),
                    light_hz: meta
                        .filter(|_| active)
                        .and_then(|s| s.light)
                        .map_or_else(|| "—".to_owned(), |n| n.to_string())
                        .into(),
                    device: meta
                        .and_then(|s| self.aliases.get(&s.pair).map(String::as_str))
                        .or_else(|| current.and_then(|s| s.device_name.as_deref()))
                        .unwrap_or_default()
                        .into(),
                    serial: meta.map_or("—", |s| &s.serial).into(),
                    pair_id: meta.map_or("—", |s| &s.pair).into(),
                    signal: meta.filter(|_| active).map_or("—", |s| &s.signal).into(),
                    signal_bars: meta
                        .filter(|_| active)
                        .and_then(|s| s.signal.replace('−', "-").parse::<i32>().ok())
                        .map_or(0, |rssi| match rssi {
                            -54.. => 4,
                            -64..=-55 => 3,
                            -77..=-65 => 2,
                            _ => 1,
                        }),
                    identity_source: meta
                        .map_or("", |s| {
                            if s.identified {
                                "config"
                            } else if active {
                                "driver"
                            } else {
                                "remembered"
                            }
                        })
                        .into(),
                    device_signal: meta
                        .filter(|_| active)
                        .map_or("—", |s| &s.reverse_signal)
                        .into(),
                    response: meta.filter(|_| active).map_or("—", |s| &s.response).into(),
                    online: active,
                    paired: meta.is_some(),
                    loss: number(value),
                    rate: number(speed),
                };
                match unit.rows.row_data(j) {
                    None => {
                        occupancy_changed = true;
                        unit.rows.push(row);
                    }
                    Some(old) if old != row => {
                        occupancy_changed |= old.paired != row.paired;
                        unit.rows.set_row_data(j, row);
                    }
                    _ => {}
                }
            }
            let avg = (online > 0).then(|| loss / online as f32);
            if advance && connected {
                if unit.traffic.len() == 60 {
                    unit.traffic.pop_front();
                }
                unit.traffic.push_back(rate);
                if let Some(avg) = avg {
                    if unit.history.len() == 60 {
                        unit.history.pop_front();
                    }
                    unit.history.push_back(avg);
                }
            }
            let previous = self.receivers.row_data(i);
            let receiver = Receiver {
                letter: fixture.letter.as_str().into(),
                board: fixture.board.as_str().into(),
                serial: fixture.serial.as_str().into(),
                facts: previous
                    .as_ref()
                    .map(|r| r.facts.clone())
                    .unwrap_or_else(|| {
                        model(
                            fixture
                                .facts
                                .iter()
                                .map(|(k, v)| Fact {
                                    kind: k.as_str().into(),
                                    value: v.as_str().into(),
                                })
                                .collect(),
                        )
                    }),
                slots: unit.rows.clone().into(),
                online,
                paired,
                first_paired,
                connected,
                pending: false,
                pcb_art: i == 1,
                denied: self.inventory.read_error(&fixture.serial).is_some(),
                pairing: unit.pairing.is_some(),
                pair_target: unit
                    .pairing
                    .and_then(|p| p.target)
                    .map_or(-1, |target| target as i32),
                session_key: unit
                    .session
                    .as_ref()
                    .map(|session| format!("demo/{}", session.generation()))
                    .unwrap_or_default()
                    .into(),
                bulk_signature: crate::pairing_signature(&unit.rows.clone().into()).into(),
                bulk_count: paired,
                pairing_list: false,
                firmware_alias: true,
                alias_byte_limit: 59,
                slot_notice: unit
                    .slot_result
                    .map(|(key, _)| self.language.text(key))
                    .unwrap_or_default()
                    .into(),
                command_busy: false,
                first_free_only: false,
                pair_choices: previous
                    .as_ref()
                    .filter(|_| !occupancy_changed)
                    .map(|r| r.pair_choices.clone())
                    .unwrap_or_else(|| {
                        let mut choices = vec![MenuChoice {
                            label: Default::default(),
                            value: -1,
                        }];
                        choices.extend(
                            fixture
                                .slots
                                .iter()
                                .enumerate()
                                .filter(|(_, s)| s.is_none())
                                .map(|(n, _)| MenuChoice {
                                    label: format!("{n:02}").into(),
                                    value: n as i32,
                                }),
                        );
                        model(choices)
                    }),
                pair_seconds: unit.pairing.map_or(0, |at| {
                    PAIR_WINDOW
                        .as_secs()
                        .saturating_sub(at.started.elapsed().as_secs()) as i32
                }),
                notice: unit
                    .notice
                    .as_ref()
                    .map_or(PairNotice::None, |(kind, _, _)| *kind),
                notice_slot: unit
                    .notice
                    .as_ref()
                    .and_then(|(_, n, _)| *n)
                    .map(|n| format!("{n:02}"))
                    .unwrap_or_default()
                    .into(),
                rate: number(Some(rate)),
                loss: number(avg),
                loss_ceiling: unit.history.iter().copied().fold(1.0_f32, f32::max).ceil(),
                traffic: model(unit.traffic.iter().copied().collect()),
                traffic_ceiling: unit.traffic.iter().copied().fold(1.0, f32::max).ceil(),
                history: model(unit.history.iter().copied().collect()),
            };
            if previous.is_some() {
                self.receivers.set_row_data(i, receiver);
            } else {
                self.receivers.push(receiver);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn permission_recovery_and_pairing_are_per_receiver() {
        let mut demo = Demo::new();
        demo.connect(4);
        let a = demo.receivers.row_data(0).unwrap();
        assert!(a.denied && a.connected);
        assert_eq!(demo.receivers.row_data(1).unwrap().online, 2);
        demo.pair_action(&a.serial, "start", -1);
        assert!(!demo.receivers.row_data(0).unwrap().pairing);
        demo.connect(0);
        assert_eq!(demo.receivers.row_data(0).unwrap().paired, 4);
        demo.pair_action(&a.serial, "start", -1);
        assert_eq!(demo.receivers.row_data(0).unwrap().pair_seconds, 60);
        demo.pair_action(&a.serial, "stop", -1);
        assert_eq!(
            demo.receivers.row_data(0).unwrap().notice,
            PairNotice::Stopped
        );
        demo.pair_action(&a.serial, "start", -1);
        demo.pair_action(&a.serial, "respond", -1);
        demo.pair_action(&a.serial, "respond", -1);
        assert_eq!(demo.receivers.row_data(0).unwrap().paired, 5);
        assert_eq!(demo.receivers.row_data(1).unwrap().paired, 3);
        demo.pair_action(&a.serial, "start", -1);
        demo.units[0].pairing.as_mut().unwrap().started = Instant::now() - PAIR_WINDOW;
        demo.pair_action(&a.serial, "respond", -1);
        let expired = demo.receivers.row_data(0).unwrap();
        assert_eq!(expired.paired, 5);
        assert_eq!(expired.pair_seconds, 0);
        assert_eq!(expired.notice, PairNotice::Timeout);
    }
    #[test]
    fn pairing_targets_physical_slots_and_never_overwrites_an_occupied_slot() {
        let mut demo = Demo::new();
        let receiver = |demo: &Demo, index| demo.receivers.row_data(index).unwrap();
        let a = receiver(&demo, 0).serial;
        let b = receiver(&demo, 1).serial;
        for invalid in [-2, 0, 10] {
            demo.pair_action(&a, "start", invalid);
            assert!(!receiver(&demo, 0).pairing);
        }
        demo.pair_action(&a, "start", 9);
        demo.pair_action(&a, "start", 5);
        demo.pair_action(&b, "start", 6);
        assert_eq!(receiver(&demo, 0).pair_target, 9);
        demo.pair_action(&b, "stop", -1);
        demo.pair_action(&a, "respond", -1);
        let updated = receiver(&demo, 0);
        assert!(updated.slots.row_data(9).unwrap().online);
        assert_eq!(updated.notice, PairNotice::Complete);
        assert_eq!(updated.notice_slot, "09");
        assert_eq!(
            updated
                .pair_choices
                .iter()
                .map(|c| c.value)
                .collect::<Vec<_>>(),
            [-1, 4, 5, 6, 7, 8]
        );
        assert!(!receiver(&demo, 1).slots.row_data(6).unwrap().paired);
        assert_eq!(receiver(&demo, 1).paired, 3);
        for slot in 4..9 {
            demo.pair_action(&a, "start", -1);
            demo.pair_action(&a, "respond", -1);
            assert!(receiver(&demo, 0).slots.row_data(slot).unwrap().online);
        }
        demo.pair_action(&a, "start", -1);
        assert!(!receiver(&demo, 0).pairing);
        demo.pair_action(&b, "start", 7);
        demo.connect(1);
        demo.connect(0);
        demo.pair_action(&b, "respond", -1);
        assert!(!receiver(&demo, 1).slots.row_data(7).unwrap().paired);
    }
    #[test]
    fn device_rows_survive_updates_and_hotplug() {
        let mut demo = Demo::new();
        let a = demo.receivers.row_data(0).unwrap();
        let b = demo.receivers.row_data(1).unwrap();
        assert_eq!((a.paired, a.online, a.slots.row_count()), (4, 0, 10));
        assert_eq!((b.paired, b.online, b.slots.row_count()), (3, 2, 8));
        assert_eq!(a.history.row_count(), 0);
        assert_eq!(b.history.row_count(), 60);
        let reading = b.slots.row_data(0).unwrap().rate;
        demo.connect(2);
        demo.advance();
        assert!(!demo.receivers.row_data(0).unwrap().connected);
        assert_ne!(b.slots.row_data(0).unwrap().rate, reading);
        demo.connect(3);
        demo.connect(0);
        assert_eq!(
            demo.receivers
                .row_data(0)
                .unwrap()
                .slots
                .row_data(0)
                .unwrap()
                .device,
            "VIVE Tracker 3.0 MV"
        );
    }
}
