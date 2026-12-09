//! Stable view models for read-only samples. Indexes are reserved by full USB serial
//! for one live session, so removal or reordering cannot move focus to another receiver.
use crate::{Fact, MenuChoice, PairNotice, Receiver, RepairPhase, SlotRow, Workbench};
use pbh_native_reader::{Batch, Driver, Installation, Reader, Receiver as Sample, Slot};
use porkbellyhouse_core::{ReceiverInventory, ReceiverSession, ReceiverSnapshot, SlotSnapshot};
use slint::{Model, SharedString, VecModel};
use std::{
    collections::VecDeque,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Unit {
    serial: String,
    generation: u64,
    session: Option<ReceiverSession>,
    slots: Rc<VecModel<SlotRow>>,
    history: VecDeque<f32>,
    history_model: Rc<VecModel<f32>>,
    facts: Rc<VecModel<Fact>>,
    last_point: Option<Instant>,
    traffic: VecDeque<f32>,
    traffic_model: Rc<VecModel<f32>>,
    last_rate: Option<Instant>,
    pending_command: u64,
}
#[derive(Default)]
pub struct Live {
    pub(crate) dashboard: Option<crate::dashboard::Recorder>,
    pub workspace: serde_json::Value,
    pending_workspace: u64,
    pub tuning: std::collections::BTreeMap<String, (u64, serde_json::Value)>,
    pub(crate) radio_history: Rc<std::cell::RefCell<crate::tuning::radio_history::History>>,
    watch: String,
    pub models: Rc<VecModel<Receiver>>,
    units: Vec<Unit>,
    inventory: ReceiverInventory,
    reader: Option<Reader>,
    last_sample: Option<Instant>,
    pending_repair: u64,
}
fn value<T: std::fmt::Display>(v: Option<T>, suffix: &str) -> SharedString {
    v.map(|v| format!("{v}{suffix}"))
        .unwrap_or_else(|| "—".into())
        .into()
}
fn decimal(v: Option<f32>) -> SharedString {
    v.map(|v| format!("{v:.1}"))
        .unwrap_or_else(|| "—".into())
        .into()
}
fn row(i: usize, s: &Slot, state: &SlotSnapshot) -> SlotRow {
    SlotRow {
        label: format!("{i:02}").into(),
        serial: value((!s.serial.is_empty()).then_some(&s.serial), ""),
        device: value(
            state
                .device_name
                .as_deref()
                .or_else(|| (!s.serial.is_empty()).then_some(s.serial.as_str())),
            "",
        ),
        identity_source: s.source.as_str().into(),
        model: value(
            (!s.model.is_empty())
                .then_some(&s.model)
                .or_else(|| (s.nickname.is_empty() && !s.device.is_empty()).then_some(&s.device)),
            "",
        ),
        nickname: s.nickname.as_str().into(),
        imu_hz: value(s.imu_hz.filter(|_| state.online).map(f32::round), ""),
        light_hz: value(s.light_hz.filter(|_| state.online).map(f32::round), ""),
        pair_id: s.pair.as_str().into(),
        paired: state.paired,
        online: state.online,
        signal: value(s.signal, ""),
        device_signal: value(s.reverse_signal, ""),
        signal_bars: s.signal.map_or(0, |s| {
            if s >= -60 {
                4
            } else if s >= -70 {
                3
            } else if s >= -80 {
                2
            } else {
                1
            }
        }),
        rate: decimal(s.rate),
        loss: decimal(state.packet_loss_percent),
        response: value(s.response_ms, " ms"),
    }
}
fn facts(s: &Sample) -> Vec<Fact> {
    let uptime = s
        .uptime_ms
        .map(|ms| format!("{} h {} min", ms / 3600000, ms / 60000 % 60));
    [
        ("channels", value(s.channels, " / 16")),
        ("frequency", value(s.frequency, " MHz")),
        ("reply", value(s.reply, " B")),
        (
            "cycle",
            value(
                s.cycle_us.map(|v| format!("{:.1}", v as f64 / 1000.0)),
                " ms",
            ),
        ),
        ("saturation", value(s.saturation, "%")),
        ("timing", value(s.timing, "")),
        ("firmware", value(s.firmware, "")),
        ("uptime", value(uptime, "")),
    ]
    .map(|(kind, value)| Fact {
        kind: kind.into(),
        value,
    })
    .to_vec()
}

impl Live {
    pub fn watch(&mut self, page: &str) {
        if self.watch != page
            && self
                .tune("watch", serde_json::json!({"page":page}))
                .is_some()
        {
            self.watch = page.to_owned();
        }
    }
    pub fn tune(&mut self, action: &str, args: serde_json::Value) -> Option<u64> {
        self.reader
            .as_mut()?
            .submit(pbh_native_reader::Operation::Tuning {
                action: action.into(),
                args,
            })
    }
    pub fn workspace_command(&mut self, action: &str, args: serde_json::Value) -> Option<u64> {
        let id = self.reader.as_mut()?.submit(pbh_native_reader::Operation::Workspace {
            action: action.to_owned(), args,
        })?;
        if action.starts_with("fw.") { self.pending_workspace = id; }
        Some(id)
    }
    pub fn workspace_busy(&self) -> bool {
        let firmware = &self.workspace["firmware"];
        self.pending_workspace != 0 || firmware["busy"] == true || firmware["pending"].as_u64().unwrap_or(0) > 0
    }
    pub fn start(&mut self) {
        self.reader = std::env::current_exe().ok().map(|exe| {
            Reader::start(exe.with_file_name(format!("pbh-reader{}", std::env::consts::EXE_SUFFIX)))
        });
        self.last_sample = Some(Instant::now());
    }
    pub fn command(
        &mut self,
        ui: &Workbench,
        serial: &str,
        action: &str,
        slot: i32,
        pair: &str,
        value: &str,
    ) {
        if !ui.get_operations() {
            return;
        }
        let Some((index, u)) = self
            .units
            .iter_mut()
            .enumerate()
            .find(|(_, u)| u.serial == serial && u.session.is_some())
        else {
            return;
        };
        let Some(mut row) = self.models.row_data(index) else {
            return;
        };
        if u.pending_command != 0 || row.command_busy || row.denied || row.pending {
            return;
        }
        let valid = match action {
            "stop" => row.pairing,
            "start" => {
                !row.pairing
                    && (slot == -1 && row.paired < row.slots.row_count() as i32
                        || slot >= 0
                            && !row.first_free_only
                            && row.slots.row_data(slot as usize).is_some_and(|s| !s.paired))
            }
            "forget-all" => {
                !row.pairing
                    && slot == -1
                    && row.bulk_count > 0
                    && !pair.is_empty()
                    && pair == row.bulk_signature.as_str()
            }
            "unpair" | "replace" | "identify" | "power-off" | "alias" => {
                !row.pairing
                    && slot >= 0
                    && !pair.is_empty()
                    && row.slots.row_data(slot as usize).is_some_and(|s| {
                        s.paired
                            && s.pair_id.as_str() == pair
                            && (action != "replace" || !row.first_free_only)
                            && (!matches!(action, "identify" | "power-off") || s.online)
                            && (action != "alias"
                                || (!value.contains('\0')
                                    && value.len() <= row.alias_byte_limit as usize))
                    })
            }
            _ => false,
        };
        if !valid {
            return;
        }
        let Some(reader) = &mut self.reader else {
            return;
        };
        if let Some(id) = reader.submit(pbh_native_reader::Operation::Receiver {
            serial: serial.into(),
            generation: u.generation,
            slot,
            pair: pair.into(),
            action: action.into(),
            value: value.into(),
        }) {
            u.pending_command = id;
            row.command_busy = true;
            self.models.set_row_data(index, row);
            ui.set_work_active(true);
        }
    }
    pub fn repair(&mut self, ui: &Workbench, confirm: bool) {
        if !ui.get_operations() || self.pending_repair != 0 {
            return;
        }
        let route = ui.get_route();
        let removing = route == "uninstall";
        if (!removing && route != "repair") || (removing && !ui.get_supports_uninstall()) {
            return;
        }
        let switching = removing != ui.get_repair_removing();
        if switching && (confirm || ui.get_driver_running()) {
            return;
        }
        let phase = if switching { RepairPhase::Idle } else { ui.get_repair_phase() };
        let op = match (confirm, phase) {
            (true, RepairPhase::Ready) if removing => "uninstall",
            (true, RepairPhase::Ready) => "install",
            (
                false,
                RepairPhase::Idle
                | RepairPhase::Complete
                | RepairPhase::Closed
                | RepairPhase::Failed,
            ) => "check",
            (false, RepairPhase::Blocked) => "close",
            _ => return,
        };
        let Some(reader) = &mut self.reader else {
            return;
        };
        if let Some(id) = reader.submit(pbh_native_reader::Operation::Repair {
            action: op.into(),
            removing,
            path: ui.get_repair_path().to_string(),
        }) {
            self.pending_repair = id;
            ui.set_repair_removing(removing);
            ui.set_work_active(true);
            ui.set_repair_phase(match op {
                "install" | "uninstall" => RepairPhase::BackingUp,
                "close" => RepairPhase::Closing,
                _ => RepairPhase::Detecting,
            });
        }
    }
    /// Return true when there is a new spectrum pass for the visible channel page.
    pub fn tick(&mut self, ui: &Workbench) -> bool {
        if let Some(result) = self.reader.as_ref().and_then(Reader::take) {
            match result {
                Ok(batch) => {
                    self.last_sample = Some(Instant::now());
                    let spectrum_changed = ui.get_route() == "channels" && batch.receivers.iter().any(|r| {
                        self.tuning.get(&r.serial).is_some_and(|(_, previous)| {
                            let next = &r.tuning;
                            previous["scanAt"] != next["scanAt"] || previous["total"] != next["total"]
                                || previous["scanRetry"] != next["scanRetry"] || previous["job"]["phase"] != next["job"]["phase"]
                                || previous["diag"]["active"] != next["diag"]["active"]
                        })
                    });
                    self.apply(ui, batch);
                    return spectrum_changed;
                }
                Err(e) => {
                    eprintln!("Native receiver reader: {e}");
                    self.failed(ui);
                }
            }
        } else if self
            .last_sample
            .is_some_and(|t| t.elapsed() > Duration::from_secs(7))
        {
            self.failed(ui);
        }
        false
    }
    fn failed(&mut self, ui: &Workbench) {
        self.reader.take();
        self.workspace = serde_json::Value::Null;
        self.pending_workspace = 0;
        *self.radio_history.borrow_mut() = Default::default();
        self.tuning.clear();
        self.watch.clear();
        self.last_sample = None;
        self.disconnect_missing(&[]);
        ui.set_native_state("error".into());
        ui.set_operations(false);
        ui.set_work_active(false);
        self.pending_repair = 0;
        ui.set_install_path("".into());
        ui.set_install_kind("unknown".into());
        ui.set_install_version("".into());
        ui.set_busy_processes("".into());
        ui.set_live_count(0);
        ui.set_live_paired(0);
        ui.set_live_online(0);
    }
    fn disconnect_missing(&mut self, present: &[&str]) {
        for (i, u) in self.units.iter_mut().enumerate() {
            if present.contains(&u.serial.as_str()) {
                continue;
            }
            if let Some(session) = u.session.take() {
                self.inventory.detach(&session);
                u.history.clear();
                u.last_point = None;
                u.traffic.clear();
                u.traffic_model.set_vec(Vec::new());
                u.last_rate = None;
                u.slots.set_vec(Vec::new());
                let mut model = self.models.row_data(i).unwrap();
                model.connected = false;
                self.models.set_row_data(i, model);
            }
        }
    }
    pub(crate) fn apply(&mut self, ui: &Workbench, b: Batch) {
        let records = self.radio_history.borrow_mut().observe(&b);
        if let (Some(clock), Some(recorder)) = (b.radio_clock_ms, &self.dashboard) {
            recorder.ingest(true, clock as i64, records);
        }
        self.workspace = b.workspace;
        if b.last_command >= self.pending_workspace { self.pending_workspace = 0; }
        ui.set_native_state(
            match b.driver {
                Driver::Live => "live",
                Driver::Stale => "stale",
                Driver::Offline => "offline",
            }
            .into(),
        );
        ui.set_operations(b.operations);
        if self.pending_repair <= b.last_command {
            self.pending_repair = 0;
        }
        let repair = &b.repair;
        ui.set_supports_uninstall(repair.removing.is_some());
        if self.pending_repair == 0 && b.operations {
            let phase = match repair.phase.as_str() {
                "detecting" => RepairPhase::Detecting,
                "blocked" => RepairPhase::Blocked,
                "closing" => RepairPhase::Closing,
                "closed" => RepairPhase::Closed,
                "rechecking" => RepairPhase::Rechecking,
                "ready" => RepairPhase::Ready,
                "backing_up" => RepairPhase::BackingUp,
                "writing" => RepairPhase::Writing,
                "verifying" => RepairPhase::Verifying,
                "complete" => RepairPhase::Complete,
                "failed" => RepairPhase::Failed,
                _ => RepairPhase::Idle,
            };
            ui.set_repair_removing(repair.removing.unwrap_or(false));
            ui.set_repair_intent(repair.intent.as_str().into());
            ui.set_checked_version(repair.version.as_str().into());
            ui.set_repair_phase(phase);
            ui.set_repair_reason(repair.reason.as_str().into());
            ui.set_repair_detail(repair.detail.as_str().into());
            ui.set_repair_path(repair.path.as_str().into());
            if ui
                .get_repair_processes()
                .iter()
                .map(|s| s.to_string())
                .ne(repair.processes.iter().cloned())
            {
                ui.set_repair_processes(
                    Rc::new(VecModel::from(
                        repair
                            .processes
                            .iter()
                            .map(|s| SharedString::from(s.as_str()))
                            .collect::<Vec<_>>(),
                    ))
                    .into(),
                );
            }
            let route = ui.get_route();
            if matches!(route.as_str(), "repair" | "uninstall") && !ui.get_driver_running()
                && (phase == RepairPhase::Idle || (route == "uninstall") != ui.get_repair_removing())
                && !self.workspace_busy() {
                self.repair(ui, false);
            }
        }
        let mut busy = self.pending_repair != 0
            || matches!(
                ui.get_repair_phase(),
                RepairPhase::Detecting
                    | RepairPhase::Closing
                    | RepairPhase::BackingUp
                    | RepairPhase::Writing
                    | RepairPhase::Verifying
                    | RepairPhase::Rechecking
            );
        let m = b.maintenance;
        ui.set_install_path(m.path.into());
        ui.set_install_version(m.version.into());
        ui.set_busy_processes(m.processes.join("   ·   ").into());
        ui.set_install_kind(
            if !m.error.is_empty() {
                "error"
            } else {
                match m.installed {
                    Installation::Openhouse => "openhouse",
                    Installation::Lighthouse => "lighthouse",
                    Installation::Unknown => "unknown",
                    Installation::Missing => "missing",
                }
            }
            .into(),
        );
        ui.set_live_count(b.receivers.len() as i32);
        self.disconnect_missing(
            &b.receivers
                .iter()
                .map(|r| r.serial.as_str())
                .collect::<Vec<_>>(),
        );
        let (mut paired, mut online) = (0, 0);
        self.tuning
            .retain(|s, _| b.receivers.iter().any(|r| &r.serial == s));
        for mut sample in b.receivers {
            self.tuning.insert(
                sample.serial.clone(),
                (sample.generation, sample.tuning.take()),
            );
            let i = self
                .units
                .iter()
                .position(|u| u.serial == sample.serial)
                .unwrap_or_else(|| {
                    self.units.push(Unit {
                        serial: sample.serial.clone(),
                        ..Unit::default()
                    });
                    self.units.len() - 1
                });
            let u = &mut self.units[i];
            if u.generation != sample.generation || u.session.is_none() {
                u.session = Some(self.inventory.attach(&u.serial));
                u.generation = sample.generation;
                u.history.clear();
                u.last_point = None;
                u.traffic.clear();
                u.traffic_model.set_vec(Vec::new());
                u.last_rate = None;
                u.slots.set_vec(Vec::new());
            }
            let session = u.session.as_ref().unwrap();
            let error = !sample.error.is_empty();
            if error {
                self.inventory
                    .read_failed(session, porkbellyhouse_core::ReadError::ReadFailed);
            } else if sample.ready {
                self.inventory.update(
                    session,
                    ReceiverSnapshot {
                        slots: sample
                            .slots
                            .iter()
                            .map(|s| SlotSnapshot {
                                paired: s.paired,
                                online: s.online,
                                device_name: (!s.device.is_empty()).then(|| s.device.clone()),
                                packet_loss_percent: s.loss,
                            })
                            .collect(),
                    },
                );
            }
            while u.slots.row_count() > sample.slots.len() {
                u.slots.remove(u.slots.row_count() - 1);
            }
            let (mut sum, mut n) = (0.0, 0);
            for (j, s) in sample.slots.iter().enumerate() {
                let Some(state) = self.inventory.slot(&u.serial, j) else {
                    continue;
                };
                if let Some(loss) = state.packet_loss_percent.filter(|_| state.online) {
                    sum += loss;
                    n += 1;
                }
                let next = row(j, s, state);
                match u.slots.row_data(j) {
                    None => u.slots.push(next),
                    Some(old) if old != next => u.slots.set_row_data(j, next),
                    _ => {}
                }
            }
            let loss = (n > 0).then(|| sum / n as f32);
            if let Some(v) = loss {
                if u.last_point
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
                {
                    if u.history.len() == 60 {
                        u.history.pop_front();
                    }
                    u.history.push_back(v);
                    u.last_point = Some(Instant::now());
                }
            } else {
                u.history.clear();
                u.last_point = None;
            }
            if let Some(rate) = sample
                .rate
                .filter(|v| sample.ready && !error && v.is_finite())
            {
                if u.last_rate
                    .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
                {
                    if u.traffic.len() == 60 {
                        u.traffic.pop_front();
                    }
                    u.traffic.push_back(rate);
                    u.traffic_model
                        .set_vec(u.traffic.iter().copied().collect::<Vec<_>>());
                    u.last_rate = Some(Instant::now());
                }
            } else if !u.traffic.is_empty() {
                u.traffic.clear();
                u.traffic_model.set_vec(Vec::new());
                u.last_rate = None;
            }
            let fields = facts(&sample);
            if u.facts.iter().ne(fields.iter().cloned()) {
                u.facts.set_vec(fields);
            }
            if u.history_model.iter().ne(u.history.iter().copied()) {
                u.history_model
                    .set_vec(u.history.iter().copied().collect::<Vec<_>>());
            }
            if u.pending_command <= b.last_command {
                u.pending_command = 0;
            }
            let job = sample.job.as_ref();
            let phase = job.map_or("", |j| j.phase.as_str());
            let command_busy = u.pending_command != 0
                || phase == "queued"
                || (phase == "waiting"
                    && job.is_some_and(|j| !matches!(j.action.as_str(), "start" | "replace")));
            busy |= command_busy || sample.pairing || phase == "waiting";
            let notice = match phase {
                "unpaired" => PairNotice::Unpaired,
                "stopped" => PairNotice::Stopped,
                "complete" => PairNotice::Complete,
                "timeout" => PairNotice::Timeout,
                "failed" if job.is_some_and(|j| j.reason == "changed") => PairNotice::Unavailable,
                "failed" => PairNotice::Failed,
                _ => PairNotice::None,
            };
            let first_only = sample.firmware.is_some_and(|f| f < 4);
            let message = match phase {
                "unpaired-all" => "All pairings removed from this dongle.",
                "alias-saved" => "Device alias saved.",
                "alias-cleared" => "Original device name restored.",
                "identified" => "Device identified.",
                "powered-off" => "Device powered off. Pairing is retained.",
                _ => "",
            };
            let slot_notice = crate::language::Language::SUPPORTED
                .get(ui.get_language_index() as usize)
                .copied()
                .unwrap_or_default()
                .text(message);
            let free = std::iter::once(-1).chain(
                sample
                    .slots
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| !first_only && !s.paired)
                    .map(|(i, _)| i as i32),
            );
            let choices = if let Some(old) = self
                .models
                .row_data(i)
                .filter(|v| v.pair_choices.iter().map(|c| c.value).eq(free.clone()))
            {
                old.pair_choices
            } else {
                Rc::new(VecModel::from(
                    free.map(|n| MenuChoice {
                        value: n,
                        label: format!("{n:02}").into(),
                    })
                    .collect::<Vec<_>>(),
                ))
                .into()
            };
            let model = Receiver {
                session_key: sample.generation.to_string().into(),
                command_busy,
                first_free_only: first_only,
                firmware_alias: sample.firmware.is_some_and(|f| f >= 37),
                pairing_list: sample.firmware.is_some_and(|f| f >= 59),
                bulk_count: sample.bulk_count as i32,
                bulk_signature: sample.bulk_signature.as_str().into(),
                alias_byte_limit: match sample.firmware {
                    Some(59..) => 43,
                    Some(37..) => 59,
                    _ => 63,
                },
                slot_notice: slot_notice.into(),
                pairing: sample.pairing,
                pair_seconds: sample.pair_seconds,
                pair_target: sample.pair_target,
                pair_choices: choices,
                notice,
                notice_slot: job
                    .filter(|j| j.slot >= 0)
                    .map(|j| format!("{:02}", j.slot))
                    .unwrap_or_default()
                    .into(),
                letter: if i < 26 {
                    char::from(b'A' + i as u8).to_string()
                } else {
                    (i + 1).to_string()
                }
                .into(),
                pcb_art: sample.board_id == Some(0),
                connected: true,
                denied: error,
                pending: !sample.ready && !error,
                serial: u.serial.as_str().into(),
                board: sample.board.as_str().into(),
                slots: u.slots.clone().into(),
                facts: u.facts.clone().into(),
                rate: decimal(sample.rate),
                loss: decimal(loss),
                online: sample.slots.iter().filter(|s| s.online).count() as i32,
                paired: sample.slots.iter().filter(|s| s.paired).count() as i32,
                first_paired: sample
                    .slots
                    .iter()
                    .position(|s| s.paired)
                    .map_or(-1, |n| n as i32),
                traffic: u.traffic_model.clone().into(),
                traffic_ceiling: u.traffic.iter().copied().fold(1.0, f32::max).ceil(),
                history: u.history_model.clone().into(),
                loss_ceiling: u.history.iter().copied().fold(1.0_f32, f32::max).ceil(),
                ..Default::default()
            };
            paired += model.paired;
            online += model.online;
            if i == self.models.row_count() {
                self.models.push(model);
            } else if self.models.row_data(i).as_ref() != Some(&model) {
                self.models.set_row_data(i, model);
            }
        }
        ui.set_work_active(busy);
        ui.set_live_paired(paired);
        ui.set_live_online(online);
    }
}
