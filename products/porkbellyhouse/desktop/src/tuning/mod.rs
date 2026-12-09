mod adaptive;
mod channels;
mod demo;
mod monitor;
pub(crate) mod radio_history;
mod radio_page;
mod repeater_page;
mod timing_page;
#[cfg(test)]
pub(crate) use timing_page::timing_review;
mod channel_page;
mod view;
use crate::{
    live::Live, Receiver, ToolBlock, ToolButton, ToolControls, ToolPlots, ToolRow, ToolTrace,
    Workbench,
};
use adaptive::Adaptive;
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, Timer, TimerMode, VecModel};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::{Duration, Instant},
};
use view::*;
#[derive(Clone)]
struct Unit {
    serial: String,
    generation: u64,
    letter: String,
    receiver: Receiver,
    data: Value,
    write: bool,
}
impl Unit {
    fn name(&self, i: usize) -> String {
        self.receiver
            .slots
            .row_data(i)
            .map(|s| s.device.to_string())
            .unwrap_or_else(|| format!("{i:02}"))
    }
    fn label(&self, l: &Language) -> String {
        format!("{} {}", l.t("Dongle"), self.letter)
    }
    fn writable(&self) -> bool {
        self.write
            && !self.data.is_null()
            && !self.receiver.pairing
            && !self.receiver.command_busy
            && self.data["job"]["phase"] != "reading"
    }
    fn repeater(&self) -> bool {
        n(&self.data, "role") == 1 || n(&self.data, "running") == 1 || yes(&self.data, "autoRep")
    }
}
#[derive(Default)]
struct SlotMean {
    sum: f64,
    count: u64,
}
#[derive(Default)]
struct Score {
    count: u64,
    cycle: f64,
    exchange: f64,
    loss: f64,
    loss_n: u64,
}
struct Auto {
    algorithm: Adaptive,
    last_probe: f64,
    last_check: Instant,
    log: Vec<adaptive::Change>,
    stopping: bool,
}
#[derive(Clone)]
struct Request {
    op: String,
    channel_tab: Option<usize>,
    args: Value,
    gen: u64,
    id: u64,
    status: String,
    reason: String,
    since: Instant,
    previous_scan_at: f64,
}

impl Request {
    fn visible_on(&self, route: &str, tab: usize) -> bool {
        match route {
            "timing" => matches!(self.op.as_str(), "timing" | "defaultTiming" | "pin"),
            "repeater" => matches!(self.op.as_str(), "link" | "unlink" | "sockets" | "enabled"),
            "channels" => self.channel_tab == Some(tab) && (!matches!(tab, 2 | 3) || self.status == "failed"),
            _ => false,
        }
    }
}

struct Controller {
    units: Vec<Unit>,
    channel_ui: channel_page::ChannelUi,
    repeater_page: repeater_page::State,
    timing_ui: timing_page::State,
    policy: Value,
    draft: Option<Value>,
    before: Value,
    targets: Value,
    selected: BTreeSet<String>,
    auto: BTreeMap<String, Auto>,
    last_auto_probe: Option<Instant>,
    requests: BTreeMap<String, Request>,
    scores: BTreeMap<(String, i64), Score>,
    slot_means: BTreeMap<(String, String, i64), SlotMean>,
    placement: bool,
    segment: BTreeMap<String, usize>,
    comparisons: BTreeMap<String, [(u64, f64); 2]>,
    radio_selection: Option<(String, usize)>,
    radio_history: Rc<RefCell<radio_history::History>>,
    route: String,
    live: bool,
    tab: usize,
    layout: usize,
    graph_style: usize,
    axis_unit: usize,
    radio_slot: i64,
    online_only: bool,
    axis_manual: bool,
    metric: usize,
    window: usize,
    focus: String,
    hop: usize,
    freq: usize,
    sort: bool,
    overrides: BTreeMap<String, Value>,
    demo_policy: Value,
    epoch: Instant,
    last_second: u64,
    last_demo_id: u64,
    confirm: Option<(String, String, String, u64, u64)>,
    banner: String,
    last_width: u32,
    last_page_count: usize,
    last_blocks: Vec<Block>,
    blocks: Rc<VecModel<ToolBlock>>,
}
impl Controller {
    fn new() -> Self {
        Self {
            units: vec![],
            channel_ui: Default::default(),
            repeater_page: Default::default(),
            timing_ui: Default::default(),
            policy: json!({}),
            draft: None,
            before: Value::Null,
            targets: Value::Null,
            selected: Default::default(),
            slot_means: Default::default(),
            placement: false,
            segment: Default::default(),
            auto: Default::default(),
            last_auto_probe: None,
            requests: Default::default(),
            scores: Default::default(),
            comparisons: Default::default(),
            radio_selection: None,
            radio_history: Default::default(),
            route: String::new(),
            live: false,
            tab: 1,
            layout: 2,
            graph_style: 0,
            axis_unit: 0,
            radio_slot: -1,
            online_only: false,
            axis_manual: false,
            metric: 0,
            window: 120,
            focus: String::new(),
            hop: 8,
            freq: 44,
            sort: false,
            overrides: Default::default(),
            demo_policy: json!({"dongles":{"9C2F40A7":{"mode":"blacklist","channels":[2439]}}}),
            epoch: Instant::now(),
            last_second: u64::MAX,
            last_demo_id: 0,
            confirm: None,
            banner: String::new(),
            last_width: 0,
            last_page_count: 0,
            last_blocks: vec![],
            blocks: Default::default(),
        }
    }
    fn tool_route(route: &str) -> bool {
        matches!(route, "radio" | "channels" | "timing" | "repeater")
    }

    fn refresh(&mut self, ui: &Workbench, live: &mut Live) {
        let real = ui.get_scenario() == 5;
        let route = ui.get_route().to_string();
        if self.live != real {
            self.channel_ui = Default::default();
            self.repeater_page = Default::default();
            self.timing_ui = Default::default();
            self.requests.clear();
            self.radio_selection = None;
            self.radio_history = if real { live.radio_history.clone() } else { Default::default() };
            self.focus.clear();
            self.radio_slot = -1;
            self.auto.clear();
            self.last_auto_probe = None;
            self.draft = None;
            self.confirm = None;
            self.scores.clear();
            self.slot_means.clear();
            self.comparisons.clear();
            self.live = real;
        }
        if self.route != route {
            self.route = route.clone();
            self.banner.clear();
            self.confirm = None;
        }
        let tools = Self::tool_route(&route);
        let background = self.channel_ui.pending()
            || !self.auto.is_empty()
            || self.requests.values().any(|r| r.status == "reading");
        if real {
            let mut watch = if tools { route.clone() } else { String::new() };
            if background && !watch.contains("channels") {
                watch.push_str(if watch.is_empty() {
                    "channels"
                } else {
                    "+channels"
                });
            }
            live.watch(&watch);
        }
        if !tools && !background {
            return;
        }
        let second = self.epoch.elapsed().as_secs();
        let mut units = vec![];
        for (i, receiver) in ui
            .get_receivers()
            .iter()
            .enumerate()
            .filter(|(_, r)| r.connected)
        {
            let serial = receiver.serial.to_string();
            let (generation, data) = if real {
                live.tuning.get(&serial).cloned().unwrap_or_default()
            } else {
                (
                    1,
                    demo::sample(
                        &receiver,
                        i,
                        second,
                        self.overrides.get(&serial).unwrap_or(&Value::Null),
                        &self.demo_policy,
                    ),
                )
            };
            units.push(Unit {
                serial,
                generation,
                data,
                letter: receiver.letter.to_string(),
                write: (!real || ui.get_operations()) && !receiver.denied && !receiver.pending,
                receiver,
            });
        }
        self.units = units;
        if route == "radio" {
            radio_page::sync_selection(self);
        }
        repeater_page::prepare(self);
        self.policy = self
            .units
            .iter()
            .find_map(|u| u.data.get("policy").cloned())
            .unwrap_or_else(|| json!({}));
        self.update_results();
        timing_page::settle(self, live);
        channel_page::advance(self, ui, live);
        if self.last_second != second {
            self.sample_comparison();
            self.adjust(live);
            self.last_second = second;
        }
        ui.set_tool_busy(
            self.channel_ui.pending()
                || self.requests.values().any(|r| r.status == "reading")
                || !self.auto.is_empty(),
        );
        if tools {
            self.render(ui);
        }
    }
    fn sample_comparison(&mut self) {
        let timing = self.route == "timing";
        if !timing && self.route != "repeater" {
            return;
        }
        for u in &self.units {
            let simulated = (timing && !self.live).then(|| timing_page::display_unit(self, u));
            let u = simulated.as_ref().unwrap_or(u);
            let d = &u.data;
            let relay_active = n(d, "mask") != 0 || yes(d, "relaying");
            let bucket = if timing {
                let mode = n(d, "mode");
                let at = f(d, "timingAt");
                if !yes(d, "haveRole") || u.repeater() || !yes(d, "extras")
                    || !yes(d, "timing") || !matches!(mode, 1 | 3) || at <= 0.
                    || timing_page::fresh_age(self, u) > 12
                    || self.timing_ui.last_sample.get(&u.serial)
                        .is_some_and(|&(generation, last)| generation == u.generation && at <= last)
                {
                    continue;
                }
                self.timing_ui.last_sample.insert(u.serial.clone(), (u.generation, at));
                mode
            } else if relay_active {
                -2
            } else {
                -1
            };
            let mut total = 0.;
            let mut count = 0;
            for slot in arr(d, "slots").iter().filter(|r| yes(r, "on")) {
                let Some(v) = slot["loss"].as_f64().filter(|v| *v >= 0.) else {
                    continue;
                };
                total += v;
                count += 1;
                let Some(idx) = slot["slot"].as_u64() else { continue };
                let Some(row) = u.receiver.slots.row_data(idx as usize) else { continue };
                if !row.paired || row.pair_id.is_empty() {
                    continue;
                }
                let entry = self.slot_means
                    .entry((u.serial.clone(), row.pair_id.to_string(), bucket))
                    .or_default();
                entry.count += 1;
                entry.sum += v;
            }
            let loss = (count > 0).then(|| total / f64::from(count));
            if timing {
                let score = self.scores.entry((u.serial.clone(), bucket)).or_default();
                score.count += 1;
                score.cycle += f(d, "cycle");
                score.exchange += f(d, "exchange");
                if let Some(v) = loss {
                    score.loss += v;
                    score.loss_n += 1;
                }
            } else if let Some(v) = loss {
                let group = &mut self.comparisons.entry(u.serial.clone()).or_default()[usize::from(relay_active)];
                group.0 += 1;
                group.1 += v;
            }
        }
    }
    fn mean(&self, u: &Unit, slot: usize, bucket: i64, language: &Language) -> String {
        let Some(row) = u.receiver.slots.row_data(slot) else {
            return "—".into();
        };
        self.slot_means
            .get(&(u.serial.clone(), row.pair_id.to_string(), bucket))
            .map_or("—".into(), |m| {
                if m.count < 5 {
                    language.t("Sampling {}/5 s").replace("{}", &m.count.to_string())
                } else {
                    format!("{:.1}% · {} s", m.sum / m.count as f64, m.count)
                }
            })
    }
    fn update_results(&mut self) {
        for (s, r) in &mut self.requests {
            if r.status != "reading" {
                continue;
            }
            let Some(u) = self
                .units
                .iter()
                .find(|u| u.serial == *s && u.generation == r.gen)
            else {
                r.status = "failed".into();
                r.reason = "changed".into();
                continue;
            };
            let j = &u.data["job"];
            if j["id"].as_u64() == Some(r.id)
                && matches!(j["phase"].as_str(), Some("done" | "failed"))
            {
                r.status = j["phase"].as_str().unwrap().into();
                r.reason = j["reason"].as_str().unwrap_or("").into();
            } else if r.since.elapsed() > Duration::from_secs(if r.op == "scan" { 98 } else { 20 })
            {
                r.status = "failed".into();
                r.reason = "readback".into();
            }
        }
    }
    fn render(&mut self, ui: &Workbench) {
        let l = Language(ui.get_language_index() == 1);
        let devices = self.units.len();
        let slots: usize = self
            .units
            .iter()
            .map(|u| u.receiver.slots.row_count())
            .sum();
        ui.set_tool_summary(
            match self.route.as_str() {
                "radio" => l
                    .t("{} dongles · {} physical slots")
                    .replacen("{}", &devices.to_string(), 1)
                    .replacen("{}", &slots.to_string(), 1),
                "channels" => format!("2.4 GHz   ·   {}", l.t("16 hop channels")),
                "timing" => l.t("{} USB dongles · cycle and device links").replacen(
                    "{}",
                    &devices.to_string(),
                    1,
                ),
                _ => String::new(),
            }
            .into(),
        );
        match self.route.as_str() {
            "channels" => channel_page::sync(self, ui, &l),
            "timing" => timing_page::sync(self, ui, &l),
            "repeater" => repeater_page::sync(self, ui, &l),
            _ => {}
        }
        let mut all = if self.units.is_empty() {
            vec![Block::new(l.t("No dongles connected"))]
        } else {
            if self.route == "radio" {
                radio_page::page(self, &l)
            } else {
                Vec::new()
            }
        };
        let page_blocks = if self.units.is_empty() { 0 } else { all.len() };
        let relevant = |r: &Request| r.visible_on(&self.route, self.tab);
        if self.requests.values().any(&relevant) || !self.banner.is_empty() {
            let mut b = Block::new(l.t("Operation results"));
            b.kind = "result".into();
            b.note = l.t(&self.banner);
            for (s, r) in self.requests.iter().filter(|(_, r)| relevant(r)) {
                let status = match r.status.as_str() {
                    "failed" => "Failed",
                    "done" => "Verified",
                    _ => "Waiting for readback",
                };
                let reason = match r.reason.as_str() {
                    "partial" => "Partial change; check both dongles",
                    "busy" => "Device busy",
                    "save" => "Could not save settings",
                    "unsupported" => "Unsupported",
                    "changed" => "Device changed",
                    "conflict" => "Settings changed; reopen the editor",
                    "minimum" => "Too few allowed channels",
                    "readback" => "Readback did not match",
                    "write" => "Write failed",
                    _ => "",
                };
                b.row(vec![
                    s.clone(),
                    l.t(action_name(&r.op)),
                    l.t(status),
                    l.t(reason),
                ]);
                if r.status == "failed" {
                    b.controls(
                        vec![btn(
                            format!("{} · {}", l.t("Retry"), s),
                            "retry",
                            s,
                            "",
                            false,
                            self.units
                                .iter()
                                .any(|u| u.serial == *s && u.generation == r.gen && u.writable()),
                        )],
                        1,
                    );
                }
            }
            if !self.banner.is_empty() || self.requests.values().any(|r| relevant(r) && r.status != "reading") {
                b.controls(vec![btn(l.t("Clear finished results"), "dismiss", "", "", false, true)], 1);
            }
            all.insert(page_blocks, b);
        }
        for u in &self.units {
            if u.data.is_null() {
                let mut b = Block::new(u.label(&l));
                b.note = l.t(if u.receiver.denied {
                    "Access denied"
                } else {
                    "Waiting for receiver telemetry"
                });
                all.push(b);
            }
        }
        let w = ui.window().size().width as f32 / ui.window().scale_factor();
        let width =
            (w - if w > 760. {
                (w * 0.125).clamp(146., 185.)
            } else {
                0.
            } - 2. * (w * 0.022).clamp(14., 36.)
                - 50.)
                .max(225.);
        ui.set_tool_has_devices(!self.units.is_empty());
        if self.last_blocks.get(self.last_page_count..) != Some(&all[page_blocks..])
            || self.last_width != width as u32
        {
            ui.set_tool_feedback(model(
                all[page_blocks..].iter().map(|b| b.render(width)).collect(),
            ));
        }
        self.last_page_count = page_blocks;
        let resized = width as u32 != self.last_width;
        self.last_width = width as u32;
        let common = page_blocks.min(self.blocks.row_count());
        for i in 0..common {
            if resized || all[i] != self.last_blocks[i] {
                self.blocks.set_row_data(i, all[i].render(width));
            }
        }
        while self.blocks.row_count() > page_blocks {
            self.blocks.remove(self.blocks.row_count() - 1);
        }
        for b in &all[common..page_blocks] {
            self.blocks.push(b.render(width));
        }
        self.last_blocks = all;
    }
    fn edit(&mut self) {
        if self.draft.is_none() {
            self.draft = Some(self.policy.clone());
            self.before = self.policy.clone();
            self.selected = self
                .units
                .iter()
                .filter(|u| u.writable() && !u.repeater())
                .map(|u| u.serial.clone())
                .collect();
            self.targets = json!(self
                .units
                .iter()
                .filter(|u| !u.repeater())
                .map(|u| (u.serial.clone(), u.generation))
                .collect::<BTreeMap<_, _>>());
        }
    }
}
fn action_name(op: &str) -> &str {
    match op {
        "policy" | "retryPolicy" => "Channel policy",
        "timing" | "defaultTiming" => "Timing",
        "pin" => "Keep this mode",
        "scan" => "Band scan",
        "diag" | "stopDiag" | "clearDiag" => "Diagnostics",
        "resetStats" => "Reset statistics",
        "adaptive" | "restore" => "Dynamic tuning",
        "link" | "unlink" | "enabled" | "sockets" => "Repeater",
        _ => op,
    }
}
pub fn wire(ui: &Workbench, live: Rc<RefCell<Live>>) -> (Timer, impl Fn(&Workbench)) {
    let state = Rc::new(RefCell::new(Controller::new()));
    ui.global::<crate::ToolMenus>().on_selection(|choices| {
        choices
            .iter()
            .find(|b| b.selected)
            .or_else(|| choices.row_data(0))
            .map(|b| b.caption)
            .unwrap_or_default()
    });
    ui.on_parse_radio_duration(|h, m, s| {
        radio_page::parse_duration(&h, &m, &s).unwrap_or(0) as i32
    });
    let weak = ui.as_weak();
    ui.global::<crate::ToolMenus>()
        .on_show(move |choices, right, bottom| {
            let Some(ui) = weak.upgrade() else { return };
            let items: Vec<_> = choices.iter().filter(|b| b.available).collect();
            if items.is_empty() {
                return;
            }
            if let Ok([op, _, arg]) = serde_json::from_str::<[String; 3]>(&items[0].action) {
                if op == "radio-range" {
                    let Ok(seconds) = arg.parse::<i32>() else { return };
                    ui.set_tool_menu_choices(model(radio_page::range_presets(&Language(ui.get_language_index() == 1))));
                    ui.global::<crate::ToolMenus>().set_anchor(items[0].action.clone());
                    ui.invoke_open_radio_range(right, bottom, seconds);
                    return;
                }
            }
            ui.set_tool_menu_current(
                items
                    .iter()
                    .position(|b| b.selected)
                    .map_or(-1, |i| i as i32),
            );
            ui.set_tool_menu_choices(model(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, b)| crate::MenuChoice {
                        value: i as i32,
                        label: b.caption.clone(),
                    })
                    .collect(),
            ));
            ui.set_tool_menu_actions(model(items.iter().map(|b| b.action.clone()).collect()));
            ui.global::<crate::ToolMenus>()
                .set_anchor(choices.row_data(0).unwrap().action);
            ui.invoke_open_tool_menu(right, bottom);
        });
    ui.global::<ToolPlots>().on_line(view::xy);
    ui.set_tool_blocks(state.borrow().blocks.clone().into());
    let s = state.clone();
    let weak = ui.as_weak();
    ui.on_relabel_tools(move || {
        if let Some(ui) = weak.upgrade() {
            s.borrow_mut().render(&ui);
        }
    });
    let s = state.clone();
    let source = live.clone();
    let weak = ui.as_weak();
    ui.on_refresh_tools(move || {
        if let Some(ui) = weak.upgrade() {
            s.borrow_mut().refresh(&ui, &mut source.borrow_mut());
        }
    });
    let s = state.clone();
    let source = live.clone();
    let weak = ui.as_weak();
    ui.on_tool_action(move |id| {
        if let Some(ui) = weak.upgrade() {
            let mut state = s.borrow_mut();
            let mut src = source.borrow_mut();
            if let Ok([op, serial, arg]) = serde_json::from_str::<[String; 3]>(id.as_str()) {
                state.act(&ui, &mut src, &op, &serial, &arg);
            }
            state.refresh(&ui, &mut src);
        }
    });
    let weak = ui.as_weak();
    let timer = Timer::default();
    let demo_state = state.clone();
    let recorder = live.borrow().dashboard.clone();
    let publish_demo = move |ui: &Workbench| {
        let controller = demo_state.borrow();
        if !controller.live && ui.get_scenario() != 5 {
            let clock = controller.epoch.elapsed().as_millis() as i64;
            let mut records = monitor::observe_demo(&controller, ui.get_receivers().iter(), clock);
            if let Some(recorder) = &recorder {
                // The RF preview also seeds a short demo trace. The archive starts at observation time.
                records.retain(|row| row.second == clock.div_euclid(1000));
                recorder.ingest(false, clock, records);
            }
        }
    };
    timer.start(TimerMode::Repeated, Duration::from_millis(500), move || {
        if let Some(ui) = weak.upgrade() {
            state.borrow_mut().refresh(&ui, &mut live.borrow_mut());
        }
    });
    (timer, publish_demo)
}
mod actions;

#[cfg(test)]
mod playback {
    use super::*;

    fn comparison_unit() -> Unit {
        Unit {
            serial: "A".into(),
            generation: 1,
            letter: "A".into(),
            receiver: Receiver {
                slots: model(vec![crate::SlotRow {
                    paired: true,
                    pair_id: "tracked".into(),
                    ..Default::default()
                }]),
                ..Default::default()
            },
            data: json!({
                "haveRole": true, "extras": true, "timing": true, "mode": 3,
                "timingAt": 7, "cycle": 100, "exchange": 80, "mask": 0,
                "slots": [{"slot": 0, "on": true, "loss": 4.0}]
            }),
            write: false,
        }
    }

    #[test]
    fn timing_records_one_sample_per_valid_readback_in_each_generation() {
        let mut app = Controller::new();
        app.route = "timing".into();
        app.live = true;
        app.units.push(comparison_unit());
        app.sample_comparison();
        app.sample_comparison();
        // A mode change alone cannot attribute the previous frame to the new mode.
        app.units[0].data["mode"] = json!(1);
        app.sample_comparison();
        assert!(!app.scores.contains_key(&("A".into(), 1)));
        assert_eq!(app.scores[&("A".into(), 3)].count, 1);
        assert_eq!(app.slot_means[&("A".into(), "tracked".into(), 3)].count, 1);

        app.units[0].data["timingAt"] = json!(8);
        app.units[0].data["slots"][0]["loss"] = json!(2.0);
        app.sample_comparison();
        app.units[0].data["timingAt"] = json!(9);
        app.units[0].data["timing"] = json!(false);
        app.sample_comparison();
        app.units[0].data["timing"] = json!(true);
        app.units[0].data["running"] = json!(1);
        app.sample_comparison();
        app.units[0].data["running"] = json!(0);
        app.units[0].generation += 1;
        app.units[0].data["timingAt"] = json!(1);
        app.sample_comparison();
        let score = &app.scores[&("A".into(), 1)];
        let slot = &app.slot_means[&("A".into(), "tracked".into(), 1)];
        assert_eq!((score.count, score.loss_n, score.loss), (2, 2, 4.));
        assert_eq!((slot.count, slot.sum), (2, 4.));
    }

    #[test]
    fn repeater_slots_and_summary_share_the_active_relay_condition() {
        let mut app = Controller::new();
        app.route = "repeater".into();
        app.units.push(comparison_unit());
        for (mask, relaying, loss) in [(0, false, 8), (0, true, 2), (1, false, 4)] {
            let data = &mut app.units[0].data;
            data["mask"] = json!(mask);
            data["relaying"] = json!(relaying);
            data["slots"][0]["loss"] = json!(loss);
            app.sample_comparison();
        }
        for (group, bucket, expected) in [(0, -1, (1, 8.)), (1, -2, (2, 6.))] {
            let slot = &app.slot_means[&("A".into(), "tracked".into(), bucket)];
            assert_eq!((slot.count, slot.sum), expected);
            assert_eq!(app.comparisons["A"][group], expected);
        }
    }

    #[test]
    fn armed_tuning_waits_for_an_owned_readback_and_can_be_cancelled() {
        let mut controller = Controller::new();
        let mut link = Live::default();
        let source = Receiver::default();
        let data = demo::sample(&source, 0, 1, &Value::Null, &controller.demo_policy);
        controller.units.push(Unit {
            serial: "A".into(), generation: 1, letter: "A".into(),
            receiver: source, data, write: true,
        });
        let session = || Auto {
            algorithm: Adaptive::new(0, 1),
            last_probe: 0., last_check: Instant::now() - Duration::from_secs(5),
            log: vec![], stopping: false,
        };
        controller.auto.insert("A".into(), session());
        for (have_home, owner, locked) in [(false, false, false), (true, true, false), (true, false, true)] {
            let d = &mut controller.units[0].data;
            d["home"] = json!(511);
            d["haveHome"] = json!(have_home);
            d["job"]["driverOwner"] = json!(owner);
            d["thresholds"]["lock"] = json!(locked);
            controller.adjust(&mut link);
            assert_eq!(controller.auto["A"].algorithm.baseline, 0);
            assert!(controller.requests.is_empty());
        }
        controller.auto.get_mut("A").unwrap().stopping = true;
        controller.adjust(&mut link);
        assert!(controller.auto.is_empty() && controller.requests.is_empty());
        controller.units[0].data["thresholds"]["lock"] = json!(false);
        controller.auto.insert("A".into(), session());
        controller.adjust(&mut link);
        assert_eq!(controller.auto["A"].algorithm.baseline, 511);
        assert!(controller.requests.is_empty());
    }

    #[test]
    fn two_receivers_stagger_background_surveys_and_keep_manual_scans_independent() {
        let mut app = Controller::new();
        let mut link = Live::default();
        let check_now = Instant::now() - Duration::from_secs(3);
        for name in ["A", "B"] {
            let source = Receiver::default();
            let data = demo::sample(&source, 0, 40, &Value::Null, &app.demo_policy);
            app.units.push(Unit {
                serial: name.into(), generation: 1, letter: name.into(), receiver: source, data, write: true,
            });
            app.auto.insert(name.into(), Auto {
                algorithm: Adaptive::new(255, 1), last_check: check_now,
                last_probe: 0., log: vec![], stopping: false,
            });
        }
        app.adjust(&mut link);
        assert_eq!(app.requests.len(), 1);
        assert_eq!(app.requests["A"].op, "scan");
        app.requests.get_mut("A").unwrap().status = "done".into();
        app.auto.get_mut("B").unwrap().last_check = check_now;
        app.adjust(&mut link);
        assert!(!app.requests.contains_key("B"), "do not issue two automatic probes together");
        app.last_auto_probe = Some(check_now);
        app.auto.get_mut("B").unwrap().last_check = check_now;
        app.units[1].data["diag"]["active"] = json!(true);
        app.adjust(&mut link);
        assert!(!app.requests.contains_key("B"), "the user's diagnostic has priority");
        app.units[1].data["diag"]["active"] = json!(false);
        app.adjust(&mut link);
        assert_eq!(app.requests["B"].op, "scan");
        assert!(app.auto.values().all(|a| a.algorithm.expected() == 255));
    }

    #[test]
    fn dynamic_session_changes_one_channel_and_restores_the_manual_home() {
        let mut controller = Controller::new();
        let source = Receiver {
            online: 2,
            ..Default::default()
        };
        let start = Instant::now();
        let mut link = Live::default();
        let make_unit = |data| Unit {
            serial: "A".into(),
            generation: 1,
            letter: "A".into(),
            receiver: source.clone(),
            data,
            write: true,
        };
        let policy = controller.demo_policy.clone();
        controller.auto.insert(
            "A".into(),
            Auto {
                algorithm: Adaptive::new(255, 1),
                last_probe: 0.,
                last_check: start,
                log: vec![],
                stopping: false,
            },
        );
        for tick in 1..=3 {
            // Three fresh spectrum captures, not repeated reads of the initial fixture.
            let captured = json!({"scanAt": tick * 2});
            controller.units = vec![make_unit(demo::sample(
                &source,
                0,
                tick * 2,
                &captured,
                &policy,
            ))];
            controller.auto.get_mut("A").unwrap().last_check = start - Duration::from_secs(3);
            controller.adjust(&mut link);
        }
        let effective = controller.overrides["A"]["home"].as_u64().unwrap() as u16;
        assert_eq!(effective.count_ones(), 7);
        assert_eq!(controller.requests["A"].op, "adaptive");
        controller.units = vec![make_unit(demo::sample(
            &source,
            0,
            8,
            &controller.overrides["A"],
            &policy,
        ))];
        controller.auto.get_mut("A").unwrap().stopping = true;
        controller.units[0].data["thresholds"]["lock"] = json!(true);
        controller.adjust(&mut link);
        assert_eq!(controller.requests["A"].op, "restore");
        assert_eq!(controller.overrides["A"]["home"], 255);
        controller.units = vec![make_unit(demo::sample(
            &source,
            0,
            10,
            &controller.overrides["A"],
            &policy,
        ))];
        controller.adjust(&mut link);
        assert!(controller.auto.is_empty());
        assert_eq!(controller.demo_policy, policy);
    }
}
