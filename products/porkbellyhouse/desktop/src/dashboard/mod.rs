mod export;
pub(crate) mod history;
mod plot;
#[cfg(test)]
mod tests;
use crate::{language::Language, BoardRow, LinkBoard, ToolButton, Workbench};
use chrono::Utc;
use history::{Archive, Disk, DiskEvent, Observation, DAY};
use plot::{model, time, Device, Frame};
use slint::{ComponentHandle, Model, Timer, TimerMode};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::Duration;

#[derive(Default)]
struct Data {
    history: Archive,
    disk: Option<Disk>,
    loaded: bool,
    error: String,
    clock: [Option<(i64, i64)>; 2],
    last_prune: i64,
    revision: u64,
}
#[derive(Clone, Default)]
pub(crate) struct Recorder(Rc<RefCell<Data>>);
impl Recorder {
    pub fn ingest(&self, live: bool, source_ms: i64, rows: Vec<Observation>) {
        if rows.is_empty() {
            return;
        }
        let epoch_ms = Utc::now().timestamp_millis();
        let now = epoch_ms.div_euclid(1000);
        let mut data = self.0.borrow_mut();
        let slot = &mut data.clock[live as usize];
        let offset = match *slot {
            Some((prior, offset))
                if source_ms >= prior && (source_ms + offset - epoch_ms).abs() < 2000 =>
            {
                offset
            }
            _ => epoch_ms - source_ms,
        };
        *slot = Some((source_ms, offset));
        let mut changed = Vec::new();
        for mut row in rows {
            row.second = (row.second * 1000 + offset).div_euclid(1000).min(now);
            if row.second >= now - DAY && data.history.put(live, &row) {
                changed.push((live, row));
            }
        }
        if !changed.is_empty() {
            data.revision = data.revision.wrapping_add(1);
            if let Some(disk) = &data.disk {
                disk.send(changed);
            }
        }
    }
    fn poll(&self, now: i64) {
        let mut d = self.0.borrow_mut();
        while let Some(event) = d.disk.as_ref().and_then(|disk| disk.events.try_recv().ok()) {
            match event {
                DiskEvent::Loaded(mut history) => {
                    history.overlay(std::mem::take(&mut d.history));
                    d.history = history;
                    d.loaded = true;
                }
                DiskEvent::Error(s) => {
                    d.error = s;
                    d.loaded = true;
                }
            }
            d.revision = d.revision.wrapping_add(1);
        }
        if d.last_prune != now.div_euclid(60) {
            d.history.prune(now);
            d.last_prune = now.div_euclid(60);
        }
    }
}
const PRESETS: [(i64, &str); 4] = [
    (900, "Last 15 minutes"),
    (3600, "Last hour"),
    (21600, "Last 6 hours"),
    (86400, "Last 24 hours"),
];
struct ExportTask {
    result: mpsc::Receiver<Result<String, String>>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Drop for ExportTask {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
struct State {
    recorder: Recorder,
    live: Option<bool>,
    selected: BTreeSet<String>,
    known: Vec<String>,
    seconds: i64,
    fixed: Option<(i64, i64)>,
    separate: bool,
    hover: Option<f32>,
    hover_owner: String,
    pin: Option<i64>,
    frame: Option<Arc<Frame>>,
    export: Option<ExportTask>,
    stamp: Option<(i64, u64, i32, i32, bool)>,
}
fn button(label: String, action: String, selected: bool) -> ToolButton {
    ToolButton {
        caption: label.into(),
        action: action.into(),
        selected,
        available: true,
    }
}
fn language(ui: &Workbench) -> Language {
    if ui.get_language_index() == 1 {
        Language::English
    } else {
        Language::SimplifiedChinese
    }
}
fn percent(v: Option<f32>) -> String {
    v.map_or_else(|| "—".into(), |x| format!("{x:.2}%"))
}
fn duration(sec: u32) -> String {
    format!("{:02}:{:02}:{:02}", sec / 3600, sec / 60 % 60, sec % 60)
}
impl State {
    fn render(&mut self, ui: &Workbench, force: bool) {
        let now = Utc::now().timestamp();
        self.recorder.poll(now);
        let g = ui.global::<LinkBoard>();
        if let Some(result) = self
            .export
            .as_ref()
            .and_then(|job| match job.result.try_recv() {
                Ok(v) => Some(v),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("Export worker stopped".into())),
                _ => None,
            })
        {
            self.export = None;
            g.set_exporting(false);
            let lang = language(ui);
            let (label, value) = match result {
                Ok(path) => ("Export saved", path),
                Err(s) => ("Export failed", s),
            };
            g.set_notice(format!("{} · {value}", lang.text(label)).into());
        }
        if ui.get_route() != "board" {
            return;
        }
        let real = ui.get_scenario() == 5;
        let source_changed = self.live != Some(real);
        if source_changed {
            self.live = Some(real);
            self.selected.clear();
            self.pin = None;
            self.hover = None;
            g.set_notice("".into());
            g.set_editing(false);
        }
        let narrow = ui.get_board_narrow();
        let data = self.recorder.0.borrow();
        let stamp = (
            now,
            data.revision,
            ui.get_theme_index(),
            ui.get_language_index(),
            narrow,
        );
        if !force && !source_changed && self.stamp == Some(stamp) {
            return;
        }
        self.stamp = Some(stamp);
        let l = language(ui);
        let tr = |s| l.text(s);
        let Some(p) = ui.get_themes().row_data(ui.get_theme_index() as usize) else {
            return;
        };
        let mut units = BTreeMap::new();
        let mut colors = BTreeMap::new();
        for ((source, id), s) in &data.history.0 {
            if *source == real {
                units.insert(id.clone(), (id.clone(), s.clone()));
            }
        }
        for (i, r) in ui.get_receivers().iter().enumerate() {
            let id = r.serial.to_string();
            if id.is_empty() || (!r.connected && !units.contains_key(&id)) {
                continue;
            }
            let entry = units.entry(id.clone()).or_default();
            entry.0 = format!("{} {}", tr("Receiver"), r.letter);
            colors.insert(id, i);
        }
        self.known = units.keys().cloned().collect();
        self.selected.retain(|id| units.contains_key(id));
        let mut choices = vec![button(
            tr("All receivers"),
            "all".into(),
            self.selected.is_empty(),
        )];
        let tones = [p.one, p.two, p.accent, p.danger, p.online, p.muted];
        let mut devices = Vec::new();
        for (i, (id, (name, series))) in units.into_iter().enumerate() {
            let chosen = self.selected.contains(&id);
            let caption = if name == id {
                id.clone()
            } else {
                format!("{name} · {id}")
            };
            choices.push(button(
                format!("{}{caption}", if chosen { "✓  " } else { "" }),
                format!("toggle/{id}"),
                false,
            ));
            if self.selected.is_empty() || chosen {
                devices.push(Device {
                    id: id.clone(),
                    name,
                    color: tones[colors.get(&id).copied().unwrap_or(i) % tones.len()],
                    data: series,
                });
            }
        }
        let filter = if self.selected.is_empty() {
            tr("All receivers")
        } else if devices.len() == 1 {
            devices[0].name.clone()
        } else {
            format!("{} · {}", tr("Receivers selected"), devices.len())
        };
        g.set_filter(filter.into());
        g.set_devices(model(choices));
        g.set_separate(self.separate);
        let (start, end) = self.fixed.unwrap_or((now - self.seconds, now));
        let start_day = time(start, "%Y-%m-%d");
        let last_format = if start_day == time(end, "%Y-%m-%d") {
            "%H:%M:%S"
        } else {
            "%Y-%m-%d %H:%M:%S"
        };
        g.set_interval(
            format!(
                "{} – {}",
                time(start, "%Y-%m-%d %H:%M:%S"),
                time(end, last_format)
            )
            .into(),
        );
        let range_name = PRESETS
            .iter()
            .find(|(s, _)| *s == self.seconds)
            .map_or("Custom interval", |v| v.1);
        g.set_range_name(
            tr(if self.fixed.is_some() {
                "Custom interval"
            } else {
                range_name
            })
            .into(),
        );
        let mut ranges = PRESETS
            .iter()
            .map(|(s, k)| {
                button(
                    tr(k),
                    format!("range/{s}"),
                    self.fixed.is_none() && *s == self.seconds,
                )
            })
            .collect::<Vec<_>>();
        ranges.push(button(
            tr("Custom interval"),
            "custom".into(),
            self.fixed.is_some(),
        ));
        g.set_ranges(model(ranges));
        g.set_formats(model(if data.loaded {
            vec![
                button(tr("Export CSV data"), "csv".into(), false),
                button(tr("Export PNG chart"), "png".into(), false),
            ]
        } else {
            Vec::new()
        }));
        g.set_disk_error(
            if !data.error.is_empty() {
                format!("{} · {}", tr("History storage unavailable"), data.error)
            } else if !data.loaded {
                tr("Loading history…")
            } else {
                String::new()
            }
            .into(),
        );
        let f = Arc::new(Frame::new(
            start,
            end,
            devices,
            self.separate,
            narrow,
            p,
            l,
            real,
        ));
        let secondary = f.charts.len() - 2;
        g.set_losses(model(
            f.charts[..secondary].iter().map(|p| p.ui()).collect(),
        ));
        g.set_signal(f.charts[secondary].ui());
        g.set_rate(f.charts[secondary + 1].ui());
        g.set_ticks(model(f.ticks().into_iter().map(Into::into).collect()));
        g.set_rows(model(
            f.devices
                .iter()
                .zip(&f.summary)
                .map(|(d, s)| BoardRow {
                    serial: d.id.as_str().into(),
                    name: d.name.as_str().into(),
                    tone: d.color,
                    average: percent(s.mean(0)).into(),
                    maximum: percent(s.max[0]).into(),
                    has_peak: s.peak_at.is_some(),
                    when: s
                        .peak_at
                        .map_or_else(|| "—".into(), |t| time(t, "%H:%M:%S"))
                        .into(),
                    // Both endpoints are selectable samples, but coverage cannot exceed elapsed time.
                    coverage: duration(s.count[0].min((end - start) as u32)).into(),
                })
                .collect(),
        ));
        self.frame = Some(f);
        drop(data);
        self.cursor(ui);
    }
    fn cursor(&self, ui: &Workbench) {
        let Some(f) = &self.frame else { return };
        let g = ui.global::<LinkBoard>();
        let span = f.end - f.start;
        let t = self
            .hover
            .map(|x| f.start + (x * span as f32).round() as i64)
            .or(self.pin)
            .filter(|t| *t >= f.start && *t <= f.end);
        let Some(t) = t else {
            g.set_cursor(-1.);
            return;
        };
        g.set_cursor((t - f.start) as f32 / span.max(1) as f32);
        g.set_cursor_time(time(t, "%H:%M:%S").into());
        g.set_values(model(
            (0..3)
                .map(|m| {
                    f.devices
                        .iter()
                        .map(|d| {
                            let v = d.data.point(t).unwrap_or_default()[m];
                            let text = match m {
                                0 => percent(v),
                                1 => v.map_or_else(|| "—".into(), |n| format!("{n:.0} dBm")),
                                _ => v.map_or_else(|| "—".into(), |n| format!("{n:.1} kB/s")),
                            };
                            format!("{}  {text}", d.name)
                        })
                        .collect::<Vec<_>>()
                        .join("    ·    ")
                        .into()
                })
                .collect(),
        ));
    }
    fn action(&mut self, ui: &Workbench, id: &str) {
        let g = ui.global::<LinkBoard>();
        let (op, arg) = id.split_once('/').unwrap_or((id, ""));
        match op {
            "range" => {
                if let Some((s, _)) = PRESETS.iter().find(|(s, _)| arg.parse() == Ok(*s)) {
                    self.seconds = *s;
                    self.fixed = None;
                    g.set_editing(false);
                }
            }
            "custom" => {
                if let Some(f) = &self.frame {
                    g.set_start_text(time(f.start, "%Y-%m-%d %H:%M:%S").into());
                    g.set_end_text(time(f.end, "%Y-%m-%d %H:%M:%S").into());
                }
                g.set_problem("".into());
                g.set_editing(true);
            }
            "cancel" => g.set_editing(false),
            "separate" => self.separate = true,
            "overlay" => self.separate = false,
            "all" => self.selected.clear(),
            "toggle" | "solo" if self.known.iter().any(|id| id == arg) => {
                if op == "solo" {
                    let reset = self.selected.len() == 1 && self.selected.contains(arg);
                    self.selected.clear();
                    if !reset {
                        self.selected.insert(arg.into());
                    }
                } else if !self.selected.remove(arg) {
                    self.selected.insert(arg.into());
                }
                if self.selected.len() == self.known.len() {
                    self.selected.clear();
                }
            }
            "peak" => {
                if let Some(f) = &self.frame {
                    self.pin = f
                        .devices
                        .iter()
                        .zip(&f.summary)
                        .find(|(d, _)| d.id == arg)
                        .and_then(|(_, s)| s.peak_at);
                    self.hover = None;
                    self.cursor(ui);
                }
                return;
            }
            _ => {}
        }
        self.pin = None;
        self.hover = None;
        self.render(ui, true);
    }
}
pub struct Session {
    recorder: Recorder,
    _timer: Timer,
}
impl Session {
    pub fn recorder(&self) -> Recorder {
        self.recorder.clone()
    }
}
pub fn wire(ui: &Workbench, prefs: Option<&Path>) -> Session {
    wire_with_picker(ui, prefs, export::choose)
}
fn wire_with_picker(
    ui: &Workbench,
    prefs: Option<&Path>,
    choose: impl Fn(&str, &str) -> std::io::Result<Option<std::path::PathBuf>> + 'static,
) -> Session {
    let recorder = Recorder::default();
    {
        let mut d = recorder.0.borrow_mut();
        d.disk = prefs.map(|p| Disk::open(p.with_file_name("link-history-v1")));
        d.loaded = d.disk.is_none();
    }
    let state = Rc::new(RefCell::new(State {
        recorder: recorder.clone(),
        live: None,
        selected: BTreeSet::new(),
        known: vec![],
        seconds: 900,
        fixed: None,
        separate: false,
        hover: None,
        hover_owner: String::new(),
        pin: None,
        frame: None,
        export: None,
        stamp: None,
    }));
    let g = ui.global::<LinkBoard>();
    g.on_trace(|v, w, h| plot::path(&v.iter().collect::<Vec<_>>(), w, h).into());
    let weak = ui.as_weak();
    let s = state.clone();
    g.on_inspect(move |owner, x| {
        if let Some(ui) = weak.upgrade() {
            let Ok(mut state) = s.try_borrow_mut() else {
                return;
            };
            if x < 0. && state.hover_owner != owner.as_str() {
                return;
            }
            state.hover_owner = owner.to_string();
            state.hover = (x >= 0.).then_some(x.clamp(0., 1.));
            state.cursor(&ui);
        }
    });
    let weak = ui.as_weak();
    let s = state.clone();
    g.on_custom(move|start,end|if let Some(ui)=weak.upgrade(){
        let g=ui.global::<LinkBoard>();
        if let Some(range)=plot::parse_interval(&start,&end,Utc::now().timestamp()){
            g.set_editing(false);g.set_problem("".into());let mut state=s.borrow_mut();state.fixed=Some(range);state.pin=None;state.hover=None;state.render(&ui,true);
        }else{g.set_problem(language(&ui).text("Choose two valid local times, at most 24 hours apart and within the last day.").into());}
    });
    let weak = ui.as_weak();
    let s = state.clone();
    g.on_act(move |action| {
        if let Some(ui) = weak.upgrade() {
            let id = action.as_str();
            if matches!(id, "csv" | "png") {
                let g = ui.global::<LinkBoard>();
                let f = {
                    let state = s.borrow();
                    if state.export.is_some() || !state.recorder.0.borrow().loaded {
                        return;
                    }
                    state.frame.clone()
                };
                let Some(frame) = f else { return };
                let name = format!(
                    "PorkBellyHouse-{}-{}.{}",
                    if frame.live { "live" } else { "demo" },
                    time(frame.end, "%Y%m%d-%H%M%S"),
                    id
                );
                let path = match choose(&name, id) {
                    Ok(Some(path)) => path,
                    Ok(None) => return,
                    Err(e) => {
                        g.set_notice(
                            format!("{} · {e}", language(&ui).text("Export failed")).into(),
                        );
                        return;
                    }
                };
                let (tx, rx) = mpsc::channel();
                g.set_exporting(true);
                g.set_notice("".into());
                let format = id.to_owned();
                let worker = std::thread::spawn(move || {
                    let result = export::save(&frame, &path, &format)
                        .map(|()| path.display().to_string())
                        .map_err(|e| e.to_string());
                    let _ = tx.send(result);
                });
                s.borrow_mut().export = Some(ExportTask {
                    result: rx,
                    worker: Some(worker),
                });
            } else {
                s.borrow_mut().action(&ui, id);
            }
        }
    });
    let weak = ui.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(450), move || {
        if let Some(ui) = weak.upgrade() {
            state.borrow_mut().render(&ui, false);
        }
    });
    Session {
        recorder,
        _timer: timer,
    }
}
