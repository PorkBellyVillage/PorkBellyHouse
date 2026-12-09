use super::*;
use crate::{TimingCardData, TimingLinkRow, TimingSlice, TimingSummaryRow, TimingSurface};
use slint::SharedString;

const SCENES: [&str; 12] = [
    "Two USB hosts",
    "B as a repeater",
    "B's host is unplugged",
    "B is changing roles",
    "Waiting for B's role",
    "Waiting for B's timing",
    "B's readback is stale",
    "B uses a custom mode",
    "B has an external mode request",
    "B has older firmware",
    "B has no paired devices",
    "No write acknowledgement from B",
];

#[derive(Clone)]
struct Draft {
    generation: u64,
    mode: i64,
    pin: bool,
    original_mode: i64,
    original_pin: i64,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) last_sample: BTreeMap<String, (u64, f64)>,
    drafts: BTreeMap<String, Draft>,
    after_mode: BTreeMap<String, (u64, u64, i64)>,
    updated: BTreeMap<String, (u64, f64, Instant)>,
    notes: BTreeMap<String, String>,
    selected_segment: BTreeMap<String, String>,
    show_stats: BTreeSet<String>,
    paused: BTreeSet<String>,
    cards: Rc<VecModel<TimingCardData>>,
    focused_main: String,
    scene: usize,
    source: Option<bool>,
}

fn cmd(action: &str, s: &str, value: impl ToString) -> SharedString {
    serde_json::to_string(&[action, s, &value.to_string()])
        .unwrap()
        .into()
}
fn offered(mode: i64) -> bool {
    matches!(mode, 1 | 3)
}
fn mode_name(l: &Language, mode: i64) -> String {
    format!(
        "{mode} · {}",
        l.t(match mode {
            1 => "Classic",
            3 => "Adaptive",
            _ => "Custom",
        })
    )
}
fn scene(app: &Controller, u: &Unit) -> usize {
    if !app.live
        && app
            .units
            .get(1)
            .is_some_and(|second| second.serial == u.serial)
    {
        app.timing_ui.scene
    } else {
        0
    }
}
pub(super) fn display_unit(app: &Controller, u: &Unit) -> Unit {
    let mut view = u.clone();
    let d = &mut view.data;
    // The scene selector changes the simulator's timing view only.
    match scene(app, u) {
        1..=3 => {
            d["role"] = json!(1);
            d["running"] = json!(if scene(app, u) == 3 { 0 } else { 1 });
            d["socket"] = json!(0);
            d["main"] = json!(if scene(app, u) == 2 {
                -1
            } else {
                app.units.first().map_or(0, |m| n(&m.data, "base"))
            });
        }
        4 => d["haveRole"] = json!(false),
        5 => d["timing"] = json!(false),
        7 => {
            if app
                .overrides
                .get(&u.serial)
                .and_then(|s| s.get("timing"))
                .is_none()
            {
                d["mode"] = json!(2);
                d["requested"] = json!(2);
            }
        }
        8 => {
            if app
                .overrides
                .get(&u.serial)
                .and_then(|s| s.get("timing"))
                .is_none()
            {
                d["requested"] = json!(0);
            }
        }
        9 => d["extras"] = json!(false),
        10 => {
            d["slots"] = json!([]);
            d["joined"] = json!(0);
            view.receiver.online = 0;
        }
        _ => {}
    }
    view
}
pub(super) fn fresh_age(app: &Controller, u: &Unit) -> u64 {
    if scene(app, u) == 6 {
        return 15;
    }
    app.timing_ui
        .updated
        .get(&u.serial)
        .map_or(0, |(_, _, t)| t.elapsed().as_secs())
}
fn eligible(app: &Controller, u: &Unit) -> bool {
    u.writable()
        && yes(&u.data, "haveRole")
        && yes(&u.data, "extras")
        && yes(&u.data, "timing")
        && !u.repeater()
        && fresh_age(app, u) <= 12
        && !app
            .requests
            .get(&u.serial)
            .is_some_and(|r| r.status == "reading")
}
fn pin(d: &Value) -> i64 {
    d["job"]["pin"]
        .as_i64()
        .filter(|v| offered(*v))
        .unwrap_or(-1)
}
pub(super) fn settle(app: &mut Controller, live: &mut Live) {
    if app.timing_ui.source != Some(app.live) {
        app.timing_ui = State {
            source: Some(app.live),
            ..Default::default()
        };
    }
    app.timing_ui.drafts.retain(|s, d| {
        app.units
            .iter()
            .any(|u| u.serial == *s && u.generation == d.generation)
    });
    app.timing_ui
        .updated
        .retain(|s, _| app.units.iter().any(|u| u.serial == *s));
    if app.route == "timing" {
        for u in &app.units {
            let stamp = f(&u.data, "timingAt");
            if !yes(&u.data, "timing") {
                continue;
            }
            let entry = app.timing_ui.updated.entry(u.serial.clone()).or_insert((
                u.generation,
                stamp,
                Instant::now(),
            ));
            if entry.0 != u.generation || entry.1 != stamp {
                *entry = (u.generation, stamp, Instant::now());
            }
        }
    }
    // The device commits the timing mode before its reconnect preference is changed.
    for (s, (generation, id, wanted)) in app.timing_ui.after_mode.clone() {
        let Some(unit) = app
            .units
            .iter()
            .find(|u| u.serial == s && u.generation == generation)
        else {
            app.timing_ui.after_mode.remove(&s);
            continue;
        };
        let Some(req) = app.requests.get(&s) else {
            app.timing_ui.after_mode.remove(&s);
            continue;
        };
        if req.id != id {
            app.timing_ui.after_mode.remove(&s);
            continue;
        }
        if req.status == "done" && unit.writable() {
            app.timing_ui.after_mode.remove(&s);
            if pin(&unit.data) != wanted {
                app.dispatch(live, &s, "pin", json!({"value":wanted}));
            }
        }
    }
}
pub(super) fn act(
    app: &mut Controller,
    ui: &Workbench,
    live: &mut Live,
    op: &str,
    s: &str,
    arg: &str,
) -> bool {
    if !op.starts_with("tm-") {
        return false;
    }
    let value = arg.parse::<i64>().unwrap_or(0);
    if op == "tm-scene" || op == "tm-reconnect" {
        if app.live {
            return true;
        }
        if let Some(b) = app.units.get(1) {
            let s = b.serial.clone();
            let pinned = pin(&b.data);
            app.timing_ui.drafts.remove(&s);
            app.timing_ui.after_mode.remove(&s);
            app.timing_ui.notes.remove(&s);
            app.timing_ui.selected_segment.remove(&s);
            app.timing_ui.paused.remove(&s);
            app.requests.remove(&s);
            let state = app.overrides.entry(s.clone()).or_insert_with(|| json!({}));
            if let Some(o) = state.as_object_mut() {
                o.remove("timing");
            }
            if op == "tm-scene" {
                app.timing_ui.scene = (value as usize).min(SCENES.len() - 1);
            }
            if offered(pinned) && !matches!(app.timing_ui.scene,1..=5|7..=9|11) {
                state["timing"] = json!(pinned);
            }
            if op == "tm-reconnect" {
                app.timing_ui.notes.insert(s, "USB reconnected".into());
            }
        }
        return true;
    }
    let Some(unit) = app
        .units
        .iter()
        .find(|u| u.serial == s)
        .map(|u| display_unit(app, u))
    else {
        return true;
    };
    let d = &unit.data;
    match op {
        "tm-play" => {
            if !app.timing_ui.paused.remove(s) {
                app.timing_ui.paused.insert(s.into());
            }
        }
        "tm-edit" if eligible(app, &unit) => {
            let mode = n(d, "requested");
            let pinned = pin(d);
            app.timing_ui.drafts.insert(
                s.into(),
                Draft {
                    mode,
                    pin: offered(pinned),
                    generation: unit.generation,
                    original_mode: mode,
                    original_pin: pinned,
                },
            );
            app.timing_ui.notes.remove(s);
        }
        "tm-cancel" => {
            app.timing_ui.drafts.remove(s);
        }
        "tm-mode" if offered(value) => {
            if let Some(d) = app.timing_ui.drafts.get_mut(s) {
                d.mode = value;
            }
        }
        "tm-pin" => {
            if let Some(d) = app.timing_ui.drafts.get_mut(s) {
                if offered(d.mode) || d.pin {
                    d.pin = !d.pin;
                }
            }
        }
        "tm-reset" => {
            if let Some(d) = app.timing_ui.drafts.get_mut(s) {
                d.mode = 3;
                d.pin = false;
            }
        }
        "tm-apply" if eligible(app, &unit) => {
            let Some(edit) = app.timing_ui.drafts.get(s).cloned() else {
                return true;
            };
            let current = n(d, "requested");
            if edit.generation != unit.generation
                || current != edit.original_mode
                || pin(d) != edit.original_pin
            {
                app.timing_ui
                    .notes
                    .insert(s.into(), "Settings changed; reopen the editor".into());
                app.timing_ui.drafts.remove(s);
                return true;
            }
            if scene(app, &unit) == 11 {
                app.timing_ui
                    .notes
                    .insert(s.into(), "No response from the dongle".into());
                return true;
            }
            let wanted_pin = if edit.pin {
                if offered(edit.mode) {
                    edit.mode
                } else {
                    edit.original_pin
                }
            } else {
                -1
            };
            if current != edit.mode && offered(edit.mode) {
                let action = if edit.mode == 3 && wanted_pin == -1 {
                    "defaultTiming"
                } else {
                    "timing"
                };
                app.dispatch(live, s, action, json!({"value":edit.mode}));
                if let Some(req) = app.requests.get(s).filter(|r| r.op == action) {
                    app.timing_ui
                        .after_mode
                        .insert(s.into(), (unit.generation, req.id, wanted_pin));
                }
            } else if wanted_pin != pin(d) {
                app.dispatch(live, s, "pin", json!({"value":wanted_pin}));
            }
            app.timing_ui.drafts.remove(s);
        }
        "tm-retry" => {
            let pending = app.timing_ui.after_mode.get(s).copied();
            app.act(ui, live, "retry", s, "");
            if let (Some((generation, _, wanted)), Some(retried)) = (pending, app.requests.get(s)) {
                if generation == unit.generation
                    && matches!(retried.op.as_str(), "timing" | "defaultTiming")
                {
                    app.timing_ui
                        .after_mode
                        .insert(s.into(), (generation, retried.id, wanted));
                }
            }
        }
        "tm-slice" => {
            app.timing_ui.selected_segment.insert(s.into(), arg.into());
        }
        "tm-stats" => {
            if !app.timing_ui.show_stats.remove(s) {
                app.timing_ui.show_stats.insert(s.into());
            }
        }
        "tm-main" => {
            app.timing_ui.focused_main = arg.into();
        }
        "tm-all" => {
            app.timing_ui.focused_main.clear();
        }
        _ => {}
    }
    true
}

fn mode_state(l: &Language, u: &Unit, mode: i64) -> String {
    let d = &u.data;
    let k = if !yes(d, "extras") {
        "Unsupported"
    } else if !yes(d, "timing") {
        "Reading"
    } else {
        match (n(d, "mode") == mode, n(d, "requested") == mode) {
            (true, true) => "In effect",
            (false, true) => "Switching",
            (true, false) => "Switching out",
            _ => "Standby",
        }
    };
    l.t(k)
}
fn data_text(l: &Language, key: &str, v: impl std::fmt::Display) -> String {
    format!("{} {v}", l.t(key))
}
fn card(app: &Controller, original: &Unit, l: &Language) -> TimingCardData {
    let u = display_unit(app, original);
    let d = &u.data;
    let s = &u.serial;
    let edit = app.timing_ui.drafts.get(s);
    let effective = n(d, "mode");
    let requested = n(d, "requested");
    let ready = yes(d, "timing");
    let actual_pin = pin(d);
    let main = app
        .units
        .iter()
        .find(|m| m.serial != *s && n(d, "main") > 0 && n(&m.data, "base") == n(d, "main"));
    let view = if !yes(d, "extras") && !d.is_null() && n(d, "fw") > 0 {
        2
    } else if !yes(d, "haveRole") {
        1
    } else if n(d, "role") != n(d, "running") {
        3
    } else if u.repeater() {
        4
    } else if !ready {
        5
    } else {
        0
    };
    let draft_mode = edit.map_or(requested, |e| e.mode);
    let draft_pin = edit.map_or(actual_pin, |e| {
        if e.pin {
            if offered(e.mode) {
                e.mode
            } else {
                actual_pin
            }
        } else {
            -1
        }
    });
    let owned_request = app
        .requests
        .get(s)
        .filter(|r| matches!(r.op.as_str(), "timing" | "defaultTiming" | "pin"));
    let mut c = TimingCardData {
        name: u.label(l).into(),
        serial: s.as_str().into(),
        board: u.receiver.board.clone(),
        pcb: u.receiver.pcb_art,
        second: app.units.iter().position(|v| v.serial == *s).unwrap_or(0) % 2 != 0,
        role: l
            .t(match view {
                1 => "Reading role",
                2 => "Older firmware",
                3 => "Switching roles",
                4 => "Repeater",
                _ => "Host",
            })
            .into(),
        view,
        editable: eligible(app, &u),
        editing: edit.is_some(),
        mode: effective as i32,
        draft_mode: draft_mode as i32,
        adaptive_state: mode_state(l, &u, 3).into(),
        classic_state: mode_state(l, &u, 1).into(),
        draft_pin: offered(draft_pin),
        can_pin: offered(draft_mode) || offered(draft_pin),
        can_apply: eligible(app, &u) && (draft_mode != requested || draft_pin != actual_pin),
        can_reset: draft_mode != 3 || draft_pin > 0,
        pin_value: if offered(actual_pin) {
            format!("{} {}", l.t("Pinned"), mode_name(l, actual_pin))
        } else {
            l.t("Use firmware default")
        }
        .into(),
        edit_id: cmd("tm-edit", s, ""),
        cancel_id: cmd("tm-cancel", s, ""),
        apply_id: cmd("tm-apply", s, ""),
        adaptive_id: cmd("tm-mode", s, 3),
        classic_id: cmd("tm-mode", s, 1),
        pin_id: cmd("tm-pin", s, ""),
        reset_id: cmd("tm-reset", s, ""),
        play_id: cmd("tm-play", s, ""),
        stats_id: cmd("tm-stats", s, ""),
        reset_stats_id: cmd("reset-score", s, ""),
        show_stats: app.timing_ui.show_stats.contains(s),
        retry_id: cmd("tm-retry", s, ""),
        can_retry: owned_request
            .is_some_and(|r| r.status == "failed" && r.gen == u.generation && u.writable()),
        return_id: cmd("tm-all", s, ""),
        focused: app.timing_ui.focused_main == *s,
        host_name: main
            .map_or_else(|| l.t("Host not connected"), |m| m.label(l))
            .into(),
        host_sub: main
            .map_or_else(
                || l.t("Timing unavailable"),
                |m| format!("{} · {}", m.serial, mode_name(l, n(&m.data, "mode"))),
            )
            .into(),
        host_id: main.map_or_else(SharedString::default, |m| cmd("tm-main", s, &m.serial)),
        socket: format!("R{}", n(d, "socket") + 1).into(),
        ..Default::default()
    };
    if let Some(note) = app.timing_ui.notes.get(s) {
        c.feedback = l.t(note).into();
    } else if let Some(r) = owned_request {
        c.feedback = l
            .t(match r.status.as_str() {
                "failed" => match r.reason.as_str() {
                    "save" => "Could not save settings",
                    "busy" => "Device busy",
                    "changed" => "Device changed",
                    "unsupported" => "Unsupported",
                    "readback" => "Readback did not match",
                    "write" => "Write failed",
                    _ => "Readback failed",
                },
                "reading" => "Waiting for readback",
                _ => "Verified",
            })
            .into();
    }
    if !offered(effective) || !offered(requested) || effective != requested {
        c.external = format!(
            "{} {}   ·   {} {}",
            l.t("Requested"),
            mode_name(l, requested),
            l.t("In effect"),
            mode_name(l, effective)
        )
        .into();
    }
    if view != 0 {
        return c;
    }
    let slot = f(d, "slotUs");
    let cycle = f(d, "cycle");
    let exchange = f(d, "exchange");
    let max_exchange = f(d, "maxExchange");
    let online = arr(d, "slots").iter().filter(|r| yes(r, "on")).count();
    c.rate = if online > 0 && cycle > 0. {
        format!("{:.0}", 1e6 / cycle)
    } else {
        "—".into()
    }
    .into();
    c.period = if online > 0 && cycle > 0. {
        format!("{:.1}", cycle / 1000.)
    } else {
        "—".into()
    }
    .into();
    c.online = format!(
        "{online} / {} {}{}",
        u.receiver.slots.row_count(),
        l.t("online"),
        if online == 0 {
            format!(" · {}", l.t("Idle"))
        } else {
            String::new()
        }
    )
    .into();
    let age = fresh_age(app, &u);
    c.stale = age > 12;
    c.age = if age > 12 {
        format!("{} · {} s", l.t("Stale readback"), age)
    } else {
        data_text(l, "Last read", format!("{age} s"))
    }
    .into();
    // Fresh timing includes the join window even when all tracking devices are offline.
    c.playable = !c.stale;
    c.playing = c.playable && !app.timing_ui.paused.contains(s);
    let mut pieces = vec![];
    let mut add = |key: String, kind: i32, name: String, us: f64, detail: String| {
        if us > 0. {
            let selected = app
                .timing_ui
                .selected_segment
                .get(s)
                .is_some_and(|val| *val == key);
            pieces.push((
                TimingSlice {
                    name: name.into(),
                    share: us as f32,
                    kind,
                    selected,
                    action: cmd("tm-slice", s, key),
                    average: if kind == 0 && slot > 0. {
                        (exchange / slot).clamp(0., 1.) as f32
                    } else {
                        0.
                    },
                    peak: if kind == 0 && slot > 0. {
                        (max_exchange / slot).clamp(0., 1.) as f32
                    } else {
                        0.
                    },
                },
                detail,
            ));
        }
    };
    for r in arr(d, "slots").iter().filter(|r| yes(r, "on")) {
        let i = n(r, "slot") as usize;
        add(
            format!("slot-{i}"),
            0,
            format!("{} {i:02}", l.t("Slot")),
            slot,
            format!(
                "{} · {} {:.0} µs · {} {:.0} µs · {} {:.0} µs",
                u.name(i),
                l.t("Slot duration"),
                slot,
                l.t("Average exchange"),
                exchange,
                l.t("Longest exchange"),
                max_exchange
            ),
        );
    }
    add(
        "join".into(),
        1,
        l.t("Join"),
        700.,
        format!("{} · 700 µs", l.t("Join window")),
    );
    let reserve = f(d, "reserve");
    add(
        "reserve".into(),
        2,
        l.t("Repeater reserve"),
        reserve,
        format!("{} · {reserve:.0} µs", l.t("Repeater reserve")),
    );
    let used = online as f64 * slot + 700. + reserve;
    let rest = cycle - used;
    add(
        "rest".into(),
        3,
        l.t("Margin"),
        rest,
        format!("{} · {rest:.0} µs", l.t("Cycle margin")),
    );
    if !pieces.iter().any(|(p, _)| p.selected) {
        if let Some((p, _)) = pieces.first_mut() {
            p.selected = true;
        }
    }
    c.segment_detail = pieces
        .iter()
        .find(|(p, _)| p.selected)
        .map_or_else(SharedString::default, |(_, detail)| detail.as_str().into());
    c.total = format!("{:.0} µs", used.max(cycle)).into();
    c.slices = model(pieces.into_iter().map(|(p, _)| p).collect());
    c.meta = format!(
        "{} {}   ·   {} {}   ·   {} {:.0} µs",
        l.t("Reply size"),
        metric(d, "answer", "B"),
        l.t("Saturation"),
        metric(d, "sat", "%"),
        l.t("Cycle readback"),
        cycle
    )
    .into();
    let mut rows = vec![];
    for r in arr(d, "slots") {
        let i = n(r, "slot") as usize;
        let active = yes(r, "on");
        rows.push(TimingLinkRow {
            slot: format!("{i:02}").into(),
            name: u.name(i).into(),
            online: active,
            signal: if active {
                r["rssi"]
                    .as_f64()
                    .filter(|v| *v > -127. && *v < 0.)
                    .map_or_else(|| "—".into(), |v| format!("{v:.0} dBm"))
            } else {
                l.t("Offline")
            }
            .into(),
            loss: if active && r["loss"].as_f64().is_some_and(|v| v >= 0.) {
                metric(r, "loss", "%")
            } else {
                "—".into()
            }
            .into(),
            loss_level: if active {
                (f(r, "loss") / 25.).clamp(0., 1.) as f32
            } else {
                0.
            },
            adaptive: if active {
                app.mean(&u, i, 3, l)
            } else {
                "—".into()
            }
            .into(),
            classic: if active {
                app.mean(&u, i, 1, l)
            } else {
                "—".into()
            }
            .into(),
            extra: if active {
                format!(
                    "{} {} · {} {}",
                    l.t("Frames/s"),
                    val(r, "fps", 1),
                    l.t("Data rate"),
                    metric(r, "rate", "kB/s")
                )
            } else {
                String::new()
            }
            .into(),
        })
    }
    c.links = model(rows);
    c.summary = model(
        [3, 1]
            .into_iter()
            .map(|m| {
                let st = app.scores.get(&(s.clone(), m)).filter(|v| v.count > 0);
                TimingSummaryRow {
                    mode: mode_name(l, m).into(),
                    count: st.map_or(0, |v| v.count).to_string().into(),
                    cycle: st
                        .map_or("—".into(), |v| {
                            format!("{:.0} µs", v.cycle / v.count as f64)
                        })
                        .into(),
                    exchange: st
                        .map_or("—".into(), |v| {
                            format!("{:.0} µs", v.exchange / v.count as f64)
                        })
                        .into(),
                    loss: st
                        .filter(|v| v.loss_n > 0)
                        .map_or("—".into(), |v| {
                            format!("{:.1}%", v.loss / v.loss_n as f64)
                        })
                        .into(),
                }
            })
            .collect(),
    );
    c.extra = format!(
        "{} {}   ·   {} {}   ·   {} {}",
        l.t("Normal reply"),
        metric(d, "normal", "B"),
        l.t("Large answers"),
        l.t(if yes(d, "large") { "On" } else { "Off" }),
        l.t("Repeater reserve"),
        metric(d, "reserve", "µs")
    )
    .into();
    c
}
pub(super) fn sync(app: &Controller, ui: &Workbench, l: &Language) {
    let surface = ui.global::<TimingSurface>();
    let focus = &app.timing_ui.focused_main;
    let filtered = !focus.is_empty() && app.units.iter().any(|u| &u.serial == focus);
    let rows: Vec<_> = app
        .units
        .iter()
        .filter(|u| !filtered || &u.serial == focus)
        .map(|u| card(app, u, l))
        .collect();
    let model_ref = &app.timing_ui.cards;
    let count = rows.len();
    for (i, mut data) in rows.into_iter().enumerate() {
        if let Some(old) = model_ref.row_data(i) {
            if old.slices.iter().eq(data.slices.iter()) {
                data.slices = old.slices.clone();
            }
            if old.links.iter().eq(data.links.iter()) {
                data.links = old.links.clone();
            }
            if old.summary.iter().eq(data.summary.iter()) {
                data.summary = old.summary.clone();
            }
            if old != data {
                model_ref.set_row_data(i, data);
            }
        } else {
            model_ref.push(data);
        }
    }
    while model_ref.row_count() > count {
        model_ref.remove(model_ref.row_count() - 1);
    }
    if surface.get_cards() != model_ref.clone().into() {
        surface.set_cards(model_ref.clone().into());
    }
    surface.set_demo(!app.live);
    surface.set_reconnect(app.units.len() > 1);
    surface.set_scene_name(l.t(SCENES[app.timing_ui.scene]).into());
    let scenes = model(
        SCENES
            .iter()
            .enumerate()
            .map(|(i, key)| crate::ToolButton {
                caption: l.t(key).into(),
                action: cmd("tm-scene", "", i),
                selected: i == app.timing_ui.scene,
                available: true,
            })
            .collect(),
    );
    if !surface.get_scenes().iter().eq(scenes.iter()) {
        surface.set_scenes(scenes);
    }
}

#[cfg(test)]
pub(crate) fn timing_review(ui: &Workbench) {
    let surface = ui.global::<TimingSurface>();
    let read = |i| surface.get_cards().row_data(i).unwrap();
    let action = |op, serial: &str, value: &str| ui.invoke_tool_action(cmd(op, serial, value));
    assert_eq!(surface.get_cards().row_count(), 2);
    let a = read(0).serial.to_string();
    let b = read(1).serial.to_string();
    let original = read(0).mode;
    assert_eq!(read(0).view, 0);
    assert_eq!(read(1).view, 0);
    assert!(!read(0).editing);
    let alternative = if original == 3 { 1 } else { 3 };
    action("tm-edit", &a, "");
    action("tm-mode", &a, &alternative.to_string());
    assert_eq!(read(0).draft_mode, alternative);
    assert_eq!(read(0).mode, original);
    assert!(!read(1).editing);
    action("tm-cancel", &a, "");
    assert_eq!(read(0).draft_mode, original);
    action("tm-edit", &a, "");
    action("tm-mode", &a, &alternative.to_string());
    action("tm-pin", &a, "");
    action("tm-apply", &a, "");
    ui.invoke_refresh_tools();
    assert_eq!(read(0).mode, alternative);
    assert!(read(0).draft_pin);
    assert_eq!(
        read(0).view,
        0,
        "A mode change preserves the timing capability"
    );
    action("tm-edit", &a, "");
    action("tm-reset", &a, "");
    action("tm-apply", &a, "");
    ui.invoke_refresh_tools();
    assert_eq!(read(0).mode, 3);
    assert!(!read(0).draft_pin);
    assert!(read(1).slices.row_count() > 1);
    action("tm-slice", &b, "join");
    assert!(read(1).segment_detail.contains("700"));
    action("tm-scene", "", "1");
    assert_eq!(read(1).view, 4);
    ui.invoke_tool_action(read(1).host_id);
    assert_eq!(surface.get_cards().row_count(), 1);
    assert_eq!(read(0).serial, a.as_str());
    ui.invoke_tool_action(read(0).return_id);
    action("tm-scene", "", "11");
    action("tm-edit", &b, "");
    action("tm-mode", &b, "1");
    action("tm-apply", &b, "");
    assert!(read(1).editing && !read(1).feedback.is_empty());
    assert_eq!(read(1).mode, 3);
    action("tm-scene", "", "0");
    action("dismiss", "", "");
}
