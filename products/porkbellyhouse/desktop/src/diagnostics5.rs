#[path = "headless5.rs"]
#[allow(dead_code)]
mod headless;
#[path = "diagnostics5_process.rs"]
mod jobs;

use crate::{language::Language, live::Live, DiagEvent5, Diagnostics5, ToolButton, Workbench};
use jobs::{destination, unique, write_result, Launch, Process};
use serde::Serialize;
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, Timer, TimerMode, VecModel};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    fs::OpenOptions,
    io::Write,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_LOGS: usize = 8192;
#[derive(Clone, Serialize)]
struct Event {
    timestamp_utc: u64,
    severity: u8,
    source: String,
    receiver: String,
    message: String,
    #[serde(skip)]
    number: u64,
}
#[derive(Default)]
struct Log {
    events: VecDeque<Event>,
    next: u64,
    instance: u64,
    sequence: u64,
    sources: BTreeMap<String, String>,
    inventory: BTreeMap<String, (i32, i32)>,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn timestamp(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}
fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or("").into()
}
fn dict(ui: &Workbench) -> Language {
    Language::SUPPORTED
        .get(ui.get_language_index() as usize)
        .copied()
        .unwrap_or_default()
}
fn model<T: 'static + Clone>(items: Vec<T>) -> slint::ModelRc<T> {
    Rc::new(VecModel::from(items)).into()
}
impl Log {
    fn push(
        &mut self,
        time: u64,
        level: u8,
        source: &str,
        receiver: &str,
        message: impl Into<String>,
    ) {
        self.next += 1;
        if self.events.len() == MAX_LOGS {
            self.events.pop_front();
        }
        self.events.push_back(Event {
            timestamp_utc: time,
            severity: level,
            source: source.into(),
            receiver: receiver.into(),
            message: message.into(),
            number: self.next,
        });
    }
    fn observe(&mut self, ui: &Workbench, data: &Value) {
        let t = dict(ui);
        let mut inventory = BTreeMap::new();
        let mut owners = BTreeMap::new();
        self.sources.clear();
        for r in ui.get_receivers().iter().filter(|r| r.connected) {
            let serial = r.serial.to_string();
            self.sources.insert(
                serial.clone(),
                format!("{} {} · {}", t.text("Dongle"), r.letter, serial),
            );
            inventory.insert(serial.clone(), (r.online, r.paired));
            for slot in r.slots.iter().filter(|s| s.paired && !s.serial.is_empty()) {
                owners.insert(slot.serial.to_string(), serial.clone());
            }
            if self.inventory.get(&serial) != Some(&(r.online, r.paired)) {
                self.push(
                    now(),
                    1,
                    &serial,
                    &serial,
                    format!(
                        "{} {} · {} {}",
                        r.online,
                        t.text("Online"),
                        r.paired,
                        t.text("Paired")
                    ),
                );
            }
        }
        let removed: Vec<_> = self
            .inventory
            .keys()
            .filter(|s| !inventory.contains_key(*s))
            .cloned()
            .collect();
        for s in removed {
            self.push(now(), 2, &s, &s, t.text("Dongle disconnected"));
        }
        self.inventory = inventory;
        let instance = data["instance"].as_u64().unwrap_or(0);
        if instance != self.instance {
            self.instance = instance;
            self.sequence = 0;
        }
        if let Some(events) = data["events"].as_array() {
            for event in events {
                let seq = event["seq"].as_u64().unwrap_or(0);
                if seq <= self.sequence {
                    continue;
                }
                if seq > self.sequence + 1 {
                    self.push(
                        now(),
                        2,
                        "PorkBellyHouse",
                        "",
                        format!(
                            "{} · {}",
                            t.text("Log buffer overrun"),
                            seq - self.sequence - 1
                        ),
                    );
                }
                self.sequence = seq;
                let source = text(event, "source");
                let recv = owners
                    .get(&source)
                    .cloned()
                    .unwrap_or_else(|| source.split('/').next().unwrap_or("").to_string());
                self.push(
                    event["time"].as_f64().unwrap_or(0.) as u64,
                    event["level"].as_u64().unwrap_or(1) as u8,
                    &source,
                    &recv,
                    text(event, "text"),
                );
            }
        }
    }
    fn matching(
        &self,
        source: &str,
        level: i32,
        query: &str,
        after: u64,
        through: u64,
    ) -> Vec<&Event> {
        let q = query.to_lowercase();
        self.events
            .iter()
            .rev()
            .filter(|e| {
                e.number <= through
                    && e.timestamp_utc >= after
                    && i32::from(e.severity) >= level
                    && (source.is_empty() || e.source == source || e.receiver == source)
                    && (q.is_empty()
                        || e.message.to_lowercase().contains(&q)
                        || e.source.to_lowercase().contains(&q))
            })
            .collect()
    }
}
struct Claim {
    job: Launch,
    token: String,
    start: Instant,
}
#[derive(Default)]
struct Desk {
    real: Option<bool>,
    log: Log,
    source: String,
    paused_at: Option<u64>,
    displayed_through: Option<u64>,
    view_key: String,
    menu_key: String,
    pending: Option<(u64, Instant)>,
    claim: Option<Claim>,
    process: Option<Process>,
    release: Option<(String, Instant)>,
    recording_path: String,
    last_report: String,
    recorded_marks: Option<PathBuf>,
    demo_record: bool,
    demo_helper: String,
    demo_end: Option<Instant>,
}
fn status(ui: &Workbench, key: &str, detail: &str, error: bool) {
    let g = ui.global::<Diagnostics5>();
    let title = dict(ui).text(key);
    g.set_status(
        if detail.is_empty() {
            title
        } else {
            format!("{title} · {detail}")
        }
        .into(),
    );
    g.set_error(error);
}
impl Desk {
    fn refresh(&mut self, ui: &Workbench, live: &Rc<RefCell<Live>>) {
        let real = ui.get_scenario() == 5;
        let g = ui.global::<Diagnostics5>();
        if self.real != Some(real) {
            self.real = Some(real);
            self.log = Log::default();
            self.source.clear();
            self.paused_at = None;
            self.displayed_through = None;
            self.view_key.clear();
            self.menu_key.clear();
            self.demo_record = false;
            self.demo_helper.clear();
            self.demo_end = None;
            self.recording_path.clear();
            self.last_report.clear();
            self.recorded_marks = None;
            g.set_paused(false);
            g.set_offset(0);
            g.set_status("".into());
            g.set_output("".into());
            g.set_input("".into());
            g.set_recording_path("".into());
            g.set_report_path("".into());
        }
        if real {
            {
                let data = live.borrow();
                let info = &data.workspace["diagnostics"];
                self.log.observe(ui, info);
                let fresh = ui.get_native_state() == "live" && info["fresh"] == true;
                g.set_fresh(fresh);
                let s = &info["settings"];
                g.set_recording(fresh && s["recording"] == true);
                g.set_saving(fresh && s["reportBusy"] == true);
                if fresh {
                    let path = text(s, "recordingPath");
                    if !path.is_empty() && path != self.recording_path {
                        self.recording_path = path.clone();
                        self.recorded_marks = None;
                        g.set_recording_path(path.clone().into());
                        g.set_input(path.into());
                    }
                    g.set_report_path(text(&s["report"], "path").into());
                    let err = text(&s["report"], "error");
                    let report = s["report"].to_string();
                    if self.last_report != report && !err.is_empty() {
                        status(ui, "Report failed", &err, true);
                    }
                    self.last_report = report;
                }
                if let Some((id, sent)) = self.pending {
                    if let Some(reply) = info["replies"]
                        .as_array()
                        .and_then(|v| v.iter().find(|r| r["id"] == id))
                    {
                        let ok = reply["ok"] == true;
                        status(
                            ui,
                            if ok {
                                "Driver accepted the request"
                            } else {
                                "Command failed"
                            },
                            &text(reply, "error"),
                            !ok,
                        );
                        self.pending = None;
                    } else if sent.elapsed() > Duration::from_secs(12) {
                        status(
                            ui,
                            "Driver reply was lost; check the current recording state",
                            "",
                            true,
                        );
                        self.pending = None;
                    }
                }
            }
            self.poll_jobs(ui, live);
        } else {
            self.log.observe(ui, &Value::Null);
            if self.demo_end.is_some_and(|at| Instant::now() >= at) {
                self.demo_helper.clear();
                self.demo_end = None;
                status(ui, "Simulation complete", "", false);
            }
            g.set_fresh(true);
            g.set_recording(self.demo_record);
            g.set_saving(false);
        }
        let background = real && headless::active();
        if background {
            g.set_keep_session(true);
        }
        let helper = if real {
            self.process
                .as_ref()
                .map(|p| p.job.kind.as_str())
                .unwrap_or(if background { "session" } else { "" })
        } else {
            self.demo_helper.as_str()
        };
        g.set_helper(helper.into());
        g.set_waiting(
            self.pending.is_some()
                || self.claim.is_some()
                || self.release.is_some()
                || self.process.as_ref().is_some_and(|p| p.stopping),
        );
        g.set_exclusive(g.get_recording() || g.get_waiting() || !helper.is_empty());
        if !matches!(ui.get_route().as_str(), "log" | "reports") {
            return;
        }
        let sources_key = format!(
            "{:?}:{}:{}",
            self.log.sources,
            self.source,
            ui.get_language_index()
        );
        if self.menu_key != sources_key {
            let mut rows = vec![ToolButton {
                action: "diag-ui/source/".into(),
                caption: dict(ui).text("All dongles").into(),
                available: true,
                selected: self.source.is_empty(),
            }];
            let mut sources = self.log.sources.clone();
            if !self.source.is_empty() {
                sources
                    .entry(self.source.clone())
                    .or_insert_with(|| self.source.clone());
            }
            for (s, label) in sources {
                rows.push(ToolButton {
                    caption: label.into(),
                    action: format!("diag-ui/source/{s}").into(),
                    available: true,
                    selected: s == self.source,
                });
            }
            g.set_source_key(self.source.as_str().into());
            g.set_sources(model(rows));
            self.menu_key = sources_key;
        }
        let through = self.paused_at.unwrap_or(self.log.next);
        let key = format!(
            "{}:{}:{}:{}:{}:{}",
            through,
            g.get_query(),
            g.get_level(),
            g.get_offset(),
            self.menu_key,
            self.log.events.front().map_or(0, |e| e.number)
        );
        if self.view_key == key {
            return;
        }
        self.view_key = key;
        let events = self.log.matching(
            &self.source,
            g.get_level(),
            g.get_query().as_str(),
            0,
            through,
        );
        g.set_total(events.len() as i32);
        let offset = (g.get_offset().max(0) as usize).min(events.len().saturating_sub(1) / 30 * 30);
        g.set_offset(offset as i32);
        let names = ["Debug", "Info", "Warning", "Error"].map(|v| dict(ui).text(v));
        let previous = self.displayed_through.replace(through);
        g.set_arrival_key(through.to_string().into());
        g.set_events(model(
            events
                .into_iter()
                .skip(offset)
                .take(30)
                .map(|e| DiagEvent5 {
                    stamp: timestamp(e.timestamp_utc).into(),
                    arriving: previous.is_some_and(|last| e.number > last),
                    source: if e.source.is_empty() {
                        "SteamVR".into()
                    } else {
                        e.source.as_str().into()
                    },
                    level: e.severity.into(),
                    severity: names[usize::from(e.severity.min(3))].as_str().into(),
                    message: e.message.as_str().into(),
                })
                .collect(),
        ));
    }

    fn poll_jobs(&mut self, ui: &Workbench, live: &Rc<RefCell<Live>>) {
        if let Some(claim) = self.claim.take() {
            let lease = live.borrow().workspace["firmware"]["lease"].clone();
            if lease["token"] == claim.token && lease["granted"] == true {
                match Process::start(claim.job, claim.token.clone()) {
                    Ok(p) => {
                        self.process = Some(p);
                        status(ui, "Task running", "", false);
                    }
                    Err(e) => {
                        self.return_lease(live, claim.token);
                        status(ui, "Could not start tool", &e, true);
                    }
                }
            } else if lease["token"] == claim.token
                && lease["error"].as_str().is_some_and(|s| !s.is_empty())
            {
                status(ui, "USB access denied", &text(&lease, "error"), true);
            } else if claim.start.elapsed() > Duration::from_secs(12) {
                self.return_lease(live, claim.token);
                status(ui, "USB handoff timed out", "", true);
            } else {
                self.claim = Some(claim);
            }
        }
        if let Some((token, last)) = &mut self.release {
            let returned = {
                let source = live.borrow();
                let fw = &source.workspace["firmware"];
                fw.is_object() && (fw["lease"]["token"] != *token || fw["busy"] == false)
            };
            if returned {
                self.release = None;
            } else if last.elapsed() >= Duration::from_secs(2) {
                let token = token.clone();
                *last = Instant::now();
                live.borrow_mut()
                    .workspace_command("fw.release", json!({"token":token}));
            }
        }
        if let Some(p) = &mut self.process {
            let done = p.completed();
            let g = ui.global::<Diagnostics5>();
            let out = p.output();
            if out != g.get_output().as_str() {
                g.set_output(out.into());
            }
            if let Some(ok) = done {
                let p = self.process.take().unwrap();
                if p.job.lease {
                    self.return_lease(live, p.token.clone());
                }
                if let Some(path) = &p.job.capture {
                    let manifest = path.with_file_name("session.json");
                    let data = std::fs::read(manifest)
                        .ok()
                        .and_then(|v| serde_json::from_slice::<Value>(&v).ok());
                    let valid = ok
                        && path.is_file()
                        && data.as_ref().is_some_and(|s| s["status"] == "complete");
                    if valid {
                        let path = path.to_string_lossy().to_string();
                        g.set_input(path.clone().into());
                        g.set_recording_path(path.clone().into());
                        status(ui, "Recording saved", &path, false);
                    } else {
                        status(
                            ui,
                            "Capture failed",
                            &data.as_ref().map(|v| text(v, "error")).unwrap_or_default(),
                            true,
                        );
                    }
                } else {
                    status(
                        ui,
                        if ok { "Task completed" } else { "Tool failed" },
                        "",
                        !ok,
                    );
                }
            }
        }
    }
    fn return_lease(&mut self, live: &Rc<RefCell<Live>>, token: String) {
        live.borrow_mut()
            .workspace_command("fw.release", json!({"token":token}));
        self.release = Some((token, Instant::now()));
    }
    fn action(
        &mut self,
        ui: &Workbench,
        live: &Rc<RefCell<Live>>,
        action: &str,
    ) -> Result<(), String> {
        let g = ui.global::<Diagnostics5>();
        let real = ui.get_scenario() == 5;
        if let Some(s) = action.strip_prefix("diag-ui/source/") {
            self.source = s.into();
            g.set_offset(0);
            return Ok(());
        }
        match action {
            "pause" => {
                self.paused_at = if self.paused_at.is_some() {
                    None
                } else {
                    Some(self.log.next)
                };
                g.set_paused(self.paused_at.is_some());
            }
            "previous" => g.set_offset((g.get_offset() - 30).max(0)),
            "next" => g.set_offset(g.get_offset() + 30),
            "clear" => {
                self.log.events.clear();
                self.view_key.clear();
                g.set_offset(0);
            }
            "export" | "copy" | "export-report" => {
                let report = action == "export-report";
                let q = g.get_query();
                let earliest = if report && g.get_period() == 0 {
                    now().saturating_sub(300)
                } else {
                    0
                };
                let events = self.log.matching(
                    &self.source,
                    if report { 0 } else { g.get_level() },
                    if report { "" } else { q.as_str() },
                    earliest,
                    if report {
                        u64::MAX
                    } else {
                        self.paused_at.unwrap_or(u64::MAX)
                    },
                );
                if action == "copy" {
                    let lines = events
                        .iter()
                        .map(|e| {
                            format!(
                                "{} UTC\t{}\t{}\t{}",
                                timestamp(e.timestamp_utc),
                                ["DEBUG", "INFO", "WARN", "ERROR"][usize::from(e.severity.min(3))],
                                e.source,
                                e.message
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    arboard::Clipboard::new()
                        .and_then(|mut c| c.set_text(lines))
                        .map_err(|e| e.to_string())?;
                    status(ui, "Copied", "", false);
                } else {
                    let name = if report { "report" } else { "events" };
                    let path = destination().join(format!("{name}-{}.json", unique()));
                    let receivers:Vec<_>=ui.get_receivers().iter().filter(|r|self.source.is_empty() ||r.serial.as_str()==self.source).map(|r|json!({"serial":r.serial.as_str(),"model":r.board.as_str(),"connected":r.connected,"paired":r.paired,"online":r.online})).collect();
                    let mut data = json!({"source":if real{"live"}else{"simulator"},"created_unix_utc":now(),"filter":self.source,"events":events});
                    if report {
                        data["receivers"] = json!(receivers);
                        data["from_unix_utc"] = json!(earliest);
                    }
                    write_result(
                        &path,
                        &serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?,
                    )
                    .map_err(|e| e.to_string())?;
                    status(ui, "Saved", &path.display().to_string(), false);
                }
            }
            "diag.record" | "diag.stop" | "diag.recent" | "diag.report" => {
                if real {
                    if !g.get_fresh() || self.pending.is_some() {
                        return Err("Driver telemetry is unavailable".into());
                    }
                    let id = live
                        .borrow_mut()
                        .workspace_command(action, json!({}))
                        .ok_or("Driver telemetry is unavailable")?;
                    self.pending = Some((id, Instant::now()));
                    status(ui, "Waiting for a driver reply", "", false);
                } else {
                    if action == "diag.record" {
                        self.demo_record = true;
                    }
                    if action == "diag.stop" {
                        self.demo_record = false;
                    }
                    status(ui, "Simulation complete", "", false);
                }
            }
            "mark" => {
                let raw = g.get_marker();
                let note = raw.trim();
                let note = if note.is_empty() {
                    dict(ui).text("Time marker")
                } else {
                    note.chars().take(500).collect()
                };
                if note.chars().any(char::is_control) {
                    return Err("Enter a single-line marker".into());
                }
                if real {
                    if let Some(p) = self.process.as_mut().filter(|p| p.job.kind == "raw") {
                        p.note(&note)?;
                    } else if g.get_recording() && !self.recording_path.is_empty() {
                        let sidecar =
                            PathBuf::from(&self.recording_path).with_extension("pbh-markers.jsonl");
                        let mut f = OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&sidecar)
                            .map_err(|e| e.to_string())?;
                        writeln!(f,"{}",json!({"unix_time_ms":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,"note":note})).and_then(|_|f.flush()).map_err(|e|e.to_string())?;
                        self.recorded_marks = Some(sidecar);
                    } else {
                        return Err("No active recording".into());
                    }
                }
                self.log.push(now(), 1, "PorkBellyHouse", "", &note);
                g.set_marker("".into());
                status(ui, "Time marker", &note, false);
            }
            "stop" => {
                if real {
                    if let Some(process) = self.process.as_mut() {
                        process.stop()?;
                    } else if headless::active() {
                        headless::stop().map_err(|e| e.to_string())?;
                    } else {
                        return Err("No active task".into());
                    }
                    status(ui, "Stopping task", "", false);
                } else {
                    self.demo_end = None;
                    self.demo_helper.clear();
                    status(ui, "Simulation complete", "", false);
                }
            }
            "viewer" => ui.invoke_navigate("log".into()),
            "session" | "raw" | "analysis" | "visual" | "visual-live" => {
                if g.get_waiting() || !g.get_helper().is_empty() {
                    return Err("Another task is running".into());
                }
                let params = g.get_params();
                let params = if ui.get_route() == "advanced" {
                    params.as_str()
                } else {
                    ""
                };
                if real {
                    let mut job = Launch::new(
                        action,
                        g.get_input().as_str(),
                        params,
                        g.get_raw_seconds().as_str(),
                    )?;
                    job.background = action == "session" && g.get_keep_session();
                    if job.lease {
                        if g.get_recording() {
                            return Err("Stop recording before opening USB devices".into());
                        }
                        let token = format!("diagnostics-{}", unique());
                        live.borrow_mut()
                            .workspace_command("fw.lease", json!({"token":token,"purpose":action}))
                            .ok_or("USB reader is unavailable")?;
                        self.claim = Some(Claim {
                            job,
                            token,
                            start: Instant::now(),
                        });
                        status(ui, "Waiting for USB access", "", false);
                    } else {
                        self.process = Some(Process::start(job, String::new())?);
                        status(ui, "Task running", "", false);
                    }
                } else {
                    let seconds = if action == "raw" {
                        Some(
                            g.get_raw_seconds()
                                .parse::<u64>()
                                .ok()
                                .filter(|v| (1..=86400).contains(v))
                                .ok_or("Enter a duration between 1 and 86400 seconds")?,
                        )
                    } else if action == "analysis" {
                        Some(1)
                    } else {
                        None
                    };
                    self.demo_end = seconds.map(|s| Instant::now() + Duration::from_secs(s));
                    self.demo_helper = action.into();
                    status(ui, "Simulated task running", "", false);
                }
                g.set_output("".into());
            }
            _ => return Err("Unknown diagnostic command".into()),
        }
        Ok(())
    }
}
pub fn wire(ui: &Workbench, live: Rc<RefCell<Live>>) -> Timer {
    let desk = Rc::new(RefCell::new(Desk::default()));
    let weak = ui.as_weak();
    ui.global::<Diagnostics5>().on_act({
        let weak = weak.clone();
        let live = live.clone();
        let desk = desk.clone();
        move |key| {
            if let Some(ui) = weak.upgrade() {
                let mut desk = desk.borrow_mut();
                if let Err(e) = desk.action(&ui, &live, key.as_str()) {
                    status(&ui, "Command failed", &dict(&ui).text(&e), true);
                }
                desk.refresh(&ui, &live);
            }
        }
    });
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(300), move || {
        if let Some(ui) = weak.upgrade() {
            desk.borrow_mut().refresh(&ui, &live);
        }
    });
    timer
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_filter_includes_device_logs_owned_by_the_receiver() {
        let mut log = Log::default();
        log.push(300, 1, "LHR-A", "A", "tracked");
        log.push(301, 2, "B", "B", "late");
        log.push(20, 3, "A", "A", "old");
        let matches = log.matching("A", 0, "", 100, u64::MAX);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].source, "LHR-A");
        assert!(log.matching("A", 2, "", 100, u64::MAX).is_empty());
    }
    #[test]
    fn paused_view_excludes_later_events_even_when_search_changes() {
        let mut log = Log::default();
        log.push(1, 1, "A", "A", "FIRST");
        let at = log.next;
        log.push(2, 1, "B", "B", "second");
        assert_eq!(log.matching("", 0, "first", 0, at).len(), 1);
        assert!(log.matching("", 0, "second", 0, at).is_empty());
    }
}
