use super::*;
use crate::{RepeaterView, RpDetail, RpDevice, RpFact, RpPort, RpSlot};
use slint::{ModelRc, SharedString};

const SCENES: [&str; 15] = [
    "Manual link · USB",
    "Independent dongles",
    "One spare dongle",
    "Automatic · wireless power",
    "Automatic · standby",
    "Automatic · weak signal",
    "Manual link · no reply",
    "Main unplugged",
    "Repeater starting",
    "Repeater searching",
    "R1 and R2 occupied",
    "Reading role",
    "Old firmware",
    "Cannot open USB",
    "Link fails at the main",
];

#[derive(Default)]
pub(super) struct State {
    scene: usize,
    host: String,
    inspected: String,
    folds: BTreeSet<String>,
    failure_seen: bool,
    usb_overrides: BTreeMap<String, bool>,
    waiting_wireless: bool,
}

fn action(op: &str, serial: &str, arg: impl ToString) -> SharedString {
    serde_json::to_string(&[op, serial, &arg.to_string()])
        .unwrap()
        .into()
}
fn button(label: String, op: &str, serial: &str, arg: impl ToString, enabled: bool) -> ToolButton {
    ToolButton {
        caption: label.into(),
        action: action(op, serial, arg),
        selected: false,
        available: enabled,
    }
}
fn selection(
    label: String,
    op: &str,
    serial: &str,
    arg: impl ToString,
    chosen: bool,
) -> ToolButton {
    ToolButton {
        selected: chosen,
        ..button(label, op, serial, arg, true)
    }
}
fn fact(label: String, value: String) -> RpFact {
    RpFact {
        name: label.into(),
        value: value.into(),
    }
}
fn usb(u: &Unit) -> bool {
    u.data["rpUsb"] != false
}
fn ready(u: &Unit) -> bool {
    usb(u) && yes(&u.data, "haveRole") && yes(&u.data, "extras") && u.writable()
}
fn wired_to(u: &Unit, host: &Unit, port: usize) -> bool {
    u.serial != host.serial
        && u.repeater()
        && n(&host.data, "base") != 0
        && n(&u.data, "main") == n(&host.data, "base")
        && n(&u.data, "socket") == port as i64
}
fn signal(v: &Value, k: &str) -> String {
    v[k].as_f64()
        .filter(|&v| v < 0.)
        .map_or_else(|| "—".into(), |v| format!("{v:.0} dBm"))
}
fn network(d: &Value, k: &str) -> String {
    d[k].as_u64()
        .filter(|&v| v != 0)
        .map_or_else(|| "—".into(), |v| format!("0x{v:08X}"))
}
fn role(u: &Unit) -> &'static str {
    if u.receiver.denied || yes(&u.data, "rpDenied") {
        "Access denied"
    } else if u.data["fw"]
        .as_i64()
        .is_some_and(|v| v > 0 && !yes(&u.data, "extras"))
    {
        "Old firmware"
    } else if !yes(&u.data, "haveRole") {
        "Reading role"
    } else if u.repeater() {
        "Repeater"
    } else if n(&u.data, "paired") > 0 || n(&u.data, "mask") > 0 {
        "Main dongle"
    } else {
        "Spare dongle"
    }
}
fn device(u: &Unit, l: &Language, chosen: bool) -> RpDevice {
    let role = l.t(role(u));
    let conn = if usb(u) {
        "USB".into()
    } else {
        l.t("Wireless")
    };
    RpDevice {
        serial: u.serial.as_str().into(),
        title: u.label(l).into(),
        second: u.receiver.pcb_art,
        art: if u.receiver.pcb_art { 2 } else { 1 },
        chosen,
        board: format!("{} · {}", u.receiver.board, u.serial).into(),
        tag: format!("{role} · {conn}").into(),
        caption: if u.repeater() {
            format!("{role} · R{} · {conn}", n(&u.data, "socket") + 1)
        } else {
            format!("{role} · {conn}")
        }
        .into(),
        meta: format!(
            "{} {}    ·    {} {}",
            n(&u.data, "joined"),
            l.t("online"),
            n(&u.data, "paired"),
            l.t("paired")
        )
        .into(),
        action: action("rp-inspect", &u.serial, ""),
    }
}

// Replay only constructs telemetry for the explicitly selected simulator source.
// Existing commands and the USB session keep ownership of real receiver state.
pub(super) fn prepare(app: &mut Controller) {
    if app.live || app.route != "repeater" || app.units.len() < 2 {
        return;
    }
    let scene = app.repeater_page.scene;
    let a_id = app.units[0].serial.clone();
    let b_id = app.units[1].serial.clone();
    for u in &mut app.units {
        if let Ok(id) = u32::from_str_radix(&u.serial, 16) {
            u.data["base"] = json!(id);
        }
    }
    let main_base = n(&app.units[1].data, "base");
    let linked = matches!(scene, 0 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10);
    let auto = matches!(scene, 3..=5);
    let weak = scene == 5;
    let lost = matches!(scene, 6 | 8 | 9) || app.repeater_page.waiting_wireless;
    let active = !lost && scene != 4;
    let state_a = app.overrides.get(&a_id).cloned().unwrap_or(Value::Null);
    let state_b = app.overrides.get(&b_id).cloned().unwrap_or(Value::Null);
    let peer = &mut app.units[0];
    let a = &mut peer.data;
    if linked {
        if state_a.get("role").is_none() {
            a["role"] = json!(1);
            a["running"] = json!(1);
            a["main"] = json!(main_base);
            a["socket"] = json!(0);
            a["autoRep"] = json!(auto);
            a["paired"] = json!(0);
            a["joined"] = json!(0);
        }
        a["rpUsb"] = json!(!matches!(scene, 3..=6));
        a["state"] = json!(if scene == 8 || scene == 9 {
            0
        } else if weak {
            3
        } else if active {
            2
        } else {
            1
        });
        a["synced"] = json!(!lost);
        a["rssi"] = json!(if weak {
            -79
        } else if lost {
            0
        } else {
            -52
        });
        a["channel"] = json!(44);
        a["cycles"] = json!(if lost { 0 } else { 233 });
        a["needs"] = json!(if active { 28 } else { 0 });
        a["replies"] = json!(if active { 26 } else { 0 });
        a["heardSlots"] = json!([{"rate":if active{223}else{0},"rssi":if active{-53}else{0}},{"rate":if active{207}else{0},"rssi":if active{-59}else{0}}]);
    }
    if matches!(scene, 2 | 14) {
        a["paired"] = json!(0);
        a["joined"] = json!(0);
        a["slots"] = json!([]);
    }
    if scene == 11 {
        a["haveRole"] = json!(false);
    }
    if scene == 12 {
        a["fw"] = json!(32);
        a["extras"] = json!(false);
    }
    if scene == 13 {
        a["rpDenied"] = json!(true);
        a["haveRole"] = json!(false);
    }
    if let Some(connected) = app.repeater_page.usb_overrides.get(&a_id) {
        a["rpUsb"] = json!(connected);
    }
    peer.write = peer.write && usb(peer) && !yes(&peer.data, "rpDenied");
    let auto = yes(&peer.data, "autoRep");
    let linked_now = peer.repeater() && n(&peer.data, "main") == main_base;
    let socket = n(&peer.data, "socket") as usize;
    let host = &mut app.units[1];
    if let Some(connected) = app
        .repeater_page
        .usb_overrides
        .get(&b_id)
        .copied()
        .or_else(|| (scene == 7).then_some(false))
    {
        host.data["rpUsb"] = json!(connected);
        host.write = host.write && connected;
    }
    let b = &mut host.data;
    if linked_now && socket < 2 {
        if state_b.get("mask").is_none() {
            b["mask"] = json!(1 << socket);
        }
        let on = (n(b, "mask") & (1 << socket)) != 0;
        b["autoMask"] = json!(if auto { 1 << socket } else { 0 });
        b["relaying"] = json!(on && active);
        b["reserve"] = json!(if on { 500 } else { 0 });
        b["sockets"][socket] = json!({"ask":if on&&scene!=4{28}else{0},"reply":if active&&on{26}else{0},
            "accepted":if active&&on{24}else{0},"age":if lost{12800}else if scene==4{9600}else{200},
            "serial":a_id,"in":if weak{-79}else{-55},"out":if weak{-77}else{-57}});
        if scene == 10 {
            b["autoMask"] = json!(2);
            b["mask"] = json!(n(b, "mask") | 2);
            b["sockets"][1] = json!({"age":4500,"ask":0,"reply":0,"state":1});
        }
        if let Some(slots) = b["slots"].as_array_mut() {
            for (i, s) in slots.iter_mut().enumerate().filter(|(_, s)| yes(s, "on")) {
                s["relayed"] = json!(if on && active {
                    if weak {
                        5
                    } else {
                        10 + i * 4
                    }
                } else {
                    0
                });
                s["accepted"] = s["relayed"].clone();
                s["repRssi"] = json!(if on && active {
                    -53 - (i as i32) * 6
                } else {
                    0
                });
            }
        }
    }
}

pub(super) fn act(
    app: &mut Controller,
    _ui: &Workbench,
    _live: &mut Live,
    op: &str,
    serial: &str,
    arg: &str,
) -> bool {
    match op {
        "rp-scene" if !app.live => {
            let Ok(index) = arg.parse::<usize>() else {
                return true;
            };
            if index >= SCENES.len() {
                return true;
            }
            app.repeater_page = State {
                scene: index,
                ..Default::default()
            };
            app.placement = false;
            for v in app.overrides.values_mut().filter_map(Value::as_object_mut) {
                for key in [
                    "role", "running", "main", "socket", "mask", "enabled", "autoRep", "paired",
                    "joined", "spare",
                ] {
                    v.remove(key);
                }
            }
            app.requests
                .retain(|_, r| !matches!(r.op.as_str(), "enabled" | "sockets" | "link" | "unlink"));
            app.comparisons.clear();
            app.slot_means.retain(|(_, _, mode), _| *mode >= 0);
        }
        "rp-usb" if !app.live => {
            app.repeater_page.usb_overrides.insert(serial.into(), true);
        }
        "rp-place-wireless" if !app.live => {
            app.repeater_page.usb_overrides.insert(serial.into(), false);
            app.repeater_page.waiting_wireless = true;
        }
        "rp-hear-wireless" if !app.live => {
            app.repeater_page.waiting_wireless = false;
        }
        "rp-emulate-join" if !app.live => {
            if let Some(main) = main_unit(app) {
                let base = n(&main.data, "base");
                let host_id = main.serial.clone();
                let mask = n(&main.data, "mask");
                if let Some(i) = (0..2).find(|i| {
                    (mask | n(&main.data, "autoMask")) & (1 << i) == 0
                        && !app.units.iter().any(|u| wired_to(u, main, *i))
                }) {
                    let o = app
                        .overrides
                        .entry(serial.into())
                        .or_insert_with(|| json!({}));
                    o["role"] = json!(1);
                    o["running"] = json!(1);
                    o["autoRep"] = json!(true);
                    o["main"] = json!(base);
                    o["socket"] = json!(i);
                    app.overrides.entry(host_id).or_insert_with(|| json!({}))["mask"] =
                        json!(mask | (1 << i));
                    app.repeater_page.usb_overrides.insert(serial.into(), false);
                }
            }
        }
        "rp-emulate-leave" if !app.live => {
            if let Some(host) = main_unit(app) {
                let idx = arg.parse::<usize>().unwrap_or(2);
                if idx < 2 {
                    let host_id = host.serial.clone();
                    let mask = n(&host.data, "mask");
                    app.overrides.entry(host_id).or_insert_with(|| json!({}))["mask"] =
                        json!(mask & !(1 << idx));
                    if !serial.is_empty() {
                        let o = app
                            .overrides
                            .entry(serial.into())
                            .or_insert_with(|| json!({}));
                        o["role"] = json!(0);
                        o["running"] = json!(0);
                        o["autoRep"] = json!(false);
                        o["main"] = json!(0);
                    }
                }
            }
        }
        "rp-host" => app.repeater_page.host = serial.into(),
        "rp-inspect" => app.repeater_page.inspected = serial.into(),
        "rp-fold" => {
            let key = fold_key(app, serial, arg);
            if !app.repeater_page.folds.remove(&key) {
                app.repeater_page.folds.insert(key);
            }
        }
        "link"
            if !app.live
                && app.route == "repeater"
                && app.repeater_page.scene == 14
                && !app.repeater_page.failure_seen =>
        {
            if let (Some(u), Some((host, slot))) = (
                app.units.iter().find(|u| u.serial == serial),
                arg.rsplit_once(':'),
            ) {
                if let Some(h) = app.units.iter().find(|v| v.serial == host) {
                    app.last_demo_id += 1;
                    let value = slot.parse::<i64>().unwrap_or(0);
                    let r = app
                        .overrides
                        .entry(serial.into())
                        .or_insert_with(|| json!({}));
                    r["role"] = json!(1);
                    r["running"] = json!(1);
                    r["socket"] = json!(value);
                    r["main"] = json!(n(&h.data, "base"));
                    app.overrides
                        .entry(host.into())
                        .or_insert_with(|| json!({}))["mask"] = json!(n(&h.data, "mask"));
                    app.requests.insert(serial.into(),Request{op:"link".into(),channel_tab:None,id:app.last_demo_id,gen:u.generation,previous_scan_at:0.,
                        args:json!({"serial":serial,"generation":u.generation,"value":value,"peer":host,"peerGeneration":h.generation}),
                        status:"failed".into(),reason:"partial".into(),since:Instant::now()});
                    app.repeater_page.failure_seen = true;
                }
            }
        }
        _ => return false,
    }
    true
}

fn main_unit(app: &Controller) -> Option<&Unit> {
    let eligible = |u: &&Unit| !u.repeater() && usb(u) && yes(&u.data, "haveRole");
    app.units
        .iter()
        .filter(eligible)
        .find(|u| u.serial == app.repeater_page.host)
        .or_else(|| {
            app.units.iter().filter(eligible).max_by_key(|u| {
                (
                    n(&u.data, "mask") != 0,
                    n(&u.data, "joined"),
                    n(&u.data, "paired"),
                )
            })
        })
}
fn inspect(app: &Controller) -> Option<&Unit> {
    app.units
        .iter()
        .find(|u| u.serial == app.repeater_page.inspected)
        .or_else(|| app.units.first())
}
fn fold_key(app: &Controller, section: &str, arg: &str) -> String {
    let unit = if section == "heard" {
        inspect(app)
    } else {
        main_unit(app)
    };
    format!(
        "{section}/{}/{arg}",
        unit.map(|u| u.serial.as_str()).unwrap_or("")
    )
}
fn peer_candidate<'a>(app: &'a Controller, host: &Unit) -> Option<&'a Unit> {
    app.units
        .iter()
        .filter(|u| {
            u.serial != host.serial
                && !u.repeater()
                && ready(u)
                && yes(&u.data, "enabled")
                && n(&u.data, "paired") == 0
        })
        .max_by_key(|u| u.serial == app.repeater_page.inspected)
}
fn port(app: &Controller, host: &Unit, idx: usize, l: &Language) -> RpPort {
    let d = &host.data;
    let sample = &d["sockets"][idx];
    let wired = app.units.iter().find(|v| wired_to(v, host, idx));
    let mask = n(d, "mask");
    let enabled = mask & (1 << idx) != 0;
    let automatic = n(d, "autoMask") & (1 << idx) != 0;
    let id = sample["serial"].as_str().filter(|s| !s.is_empty());
    let age = sample["age"].as_u64().filter(|&x| x != u32::MAX as u64);
    let occupied = wired.is_some() || automatic || enabled || id.is_some();
    let target = app
        .units
        .iter()
        .find(|v| Some(v.serial.as_str()) == id)
        .or(wired);
    let label = target.map(|v| v.label(l)).unwrap_or_else(|| {
        l.t(if automatic {
            "Wireless repeater"
        } else {
            "Remembered repeater"
        })
    });
    let unhealthy = sample["out"].as_i64().is_some_and(|r| r < -76)
        || wired.is_some_and(|u| n(&u.data, "state") == 3);
    let status = if !enabled && !automatic {
        "Paused"
    } else if f(sample, "reply") > 0. && unhealthy {
        "Weak signal"
    } else if f(sample, "reply") > 0. {
        "Recovering packets"
    } else if f(sample, "ask") > 0. {
        "Waiting for reply"
    } else {
        "Standby"
    };
    let expanded = app
        .repeater_page
        .folds
        .contains(&fold_key(app, "port", &idx.to_string()));
    let readings = format!(
        "{} {}   ·   {} {}/s   ·   {} {}/s   ·   {} {}/s\n{} {}   ·   {} {}",
        l.t("Last reply"),
        age.map_or("—".into(), |v| format!("{:.1} s", v as f64 / 1000.)),
        l.t("Requests"),
        val(sample, "ask", 0),
        l.t("Replies"),
        val(sample, "reply", 0),
        l.t("Accepted"),
        val(sample, "accepted", 0),
        l.t("Host signal"),
        signal(sample, "in"),
        l.t("Repeater signal"),
        signal(sample, "out")
    );
    let candidate = peer_candidate(app, host);
    let mock_leave = if !app.live && automatic && target.is_some() {
        button(
            l.t("Simulate automatic leave"),
            "rp-emulate-leave",
            &target.unwrap().serial,
            idx,
            true,
        )
    } else {
        ToolButton::default()
    };
    let control = if occupied && !automatic {
        button(
            l.t(if enabled {
                "Pause requests"
            } else {
                "Enable requests"
            }),
            "sockets",
            &host.serial,
            mask ^ (1 << idx),
            ready(host),
        )
    } else if !occupied {
        candidate
            .filter(|_| ready(host))
            .map(|v| {
                button(
                    l.t("Link dongle"),
                    "ask-link",
                    &v.serial,
                    format!("{}:{idx}", host.serial),
                    true,
                )
            })
            .unwrap_or_default()
    } else {
        ToolButton::default()
    };
    RpPort {
        queue_key: wired.map(|u| u.serial.clone()).or_else(|| id.map(|id| format!("{}/repeater/{id}", host.serial))).unwrap_or_default().into(),
        name: format!("R{}", idx + 1).into(),
        title: if occupied {
            label
        } else {
            l.t("Free repeater socket")
        }
        .into(),
        occupied,
        status: if occupied { l.t(status) } else { String::new() }.into(),
        tone: if status == "Recovering packets" {
            1
        } else if matches!(status, "Weak signal" | "Waiting for reply") {
            2
        } else {
            0
        },
        subtitle: if occupied {
            format!(
                "{} · {} · {}{}",
                l.t("Repeater"),
                l.t(if automatic {
                    "Automatic association"
                } else {
                    "Manual association"
                }),
                if target.is_some_and(usb) {
                    l.t("USB direct")
                } else {
                    l.t("Wireless")
                },
                target
                    .map(|u| format!("  ·  {}", u.serial))
                    .or_else(|| id.map(|s| format!("  ·  {s}")))
                    .unwrap_or_default()
            )
        } else if candidate.is_some() {
            l.t("Available for a USB dongle")
        } else if let Some(other) = app.units.iter().find(|u| wired_to(u, host, 1 - idx)) {
            l.t("{} is linked to R{}. Connect another receiver to use this socket.")
                .replacen("{}", &other.label(l), 1)
                .replacen("{}", &(2 - idx).to_string(), 1)
        } else {
            l.t("Connect an eligible spare dongle")
        }
        .into(),
        expanded: occupied && expanded,
        readings: readings.into(),
        toggle: action("rp-fold", "port", idx),
        button: control,
        demo: mock_leave,
    }
}

fn data_rows(app: &Controller, host: &Unit, l: &Language) -> Vec<RpSlot> {
    arr(&host.data, "slots")
        .iter()
        .map(|r| {
            let i = n(r, "slot") as usize;
            let online = yes(r, "on");
            let polls = f(r, "polls");
            let loss = r["loss"]
                .as_f64()
                .filter(|v| online && polls > 0. && *v >= 0.);
            let own = loss.map(|v| (v + 100. * f(r, "relayed") / polls).min(100.));
            RpSlot {
                number: format!("{i:02}").into(),
                name: host.name(i).into(),
                signal: if online {
                    signal(r, "rssi")
                } else {
                    l.t("Offline")
                }
                .into(),
                loss: own
                    .zip(loss)
                    .map_or("—".into(), |(a, b)| format!("{a:.1}% → {b:.1}%"))
                    .into(),
                own: own.unwrap_or(-1.) as f32,
                remaining: loss.unwrap_or(-1.) as f32,
                packets: own
                    .map_or("—".into(), |a| {
                        format!("{:.0} / {:.0}", f(r, "accepted"), polls * a / 100.)
                    })
                    .into(),
                remote: if online {
                    signal(r, "repRssi")
                } else {
                    "—".into()
                }
                .into(),
                mean_on: app.mean(host, i, -2, l).into(),
                mean_off: app.mean(host, i, -1, l).into(),
            }
        })
        .collect()
}
fn presentation(app: &Controller, u: &Unit, l: &Language) -> (RpDetail, Vec<RpFact>, Vec<RpFact>) {
    let d = &u.data;
    let mut detail = RpDetail {
        serial:u.serial.clone().into(),
        id_line: format!(
            "{} · {} · {} {}",
            u.receiver.board,
            u.serial,
            l.t("Firmware"),
            val(d, "fw", 0)
        )
        .into(),
        ..Default::default()
    };
    let mut facts = Vec::new();
    let mut heard = Vec::new();
    let linked = u.repeater();
    let s = &u.serial;
    let main = app
        .units
        .iter()
        .find(|v| v.serial != *s && n(&v.data, "base") != 0 && n(&v.data, "base") == n(d, "main"));
    if !usb(u) || !yes(d, "haveRole") || !yes(d, "extras") || u.receiver.denied {
        detail.title = l
            .t(if !usb(u) { "USB disconnected" } else { role(u) })
            .into();
        detail.description = l
            .t(if !usb(u) {
                "Connect USB to read local repeater telemetry"
            } else {
                "Repeater controls unavailable"
            })
            .into();
        if !app.live && !usb(u) {
            detail.demo_button = button(l.t("Simulate USB connection"), "rp-usb", s, "", true);
        }
        return (detail, facts, heard);
    }
    let enabled = yes(d, "enabled");
    detail.permission = format!(
        "{}  {}",
        l.t("Allow repeater role"),
        l.t(if enabled { "Enabled" } else { "Disabled" })
    )
    .into();
    detail.permission_button = button(
        l.t(if enabled { "Disable" } else { "Enable" }),
        "ask-enabled",
        s,
        i32::from(!enabled),
        ready(u),
    );
    detail.title = if linked {
        format!("{} R{}", l.t("Repeater"), n(d, "socket") + 1)
    } else {
        l.t(role(u))
    }
    .into();
    if linked {
        detail.status = l
            .t(match d["state"].as_i64() {
                Some(0) => "Searching",
                Some(3) => "Weak signal",
                _ if yes(d, "synced") => "Following",
                _ => "Standby",
            })
            .into();
        detail.description = format!(
            "{}   {} · {}",
            l.t("Main dongle"),
            main.filter(|m| usb(m))
                .map(|m| m.label(l))
                .unwrap_or_else(|| l.t("Main unplugged")),
            network(d, "main")
        )
        .into();
        facts.push(fact(l.t("Host signal"), signal(d, "rssi")));
        facts.push(fact(l.t("Channel"), val(d, "channel", 0)));
        facts.push(fact(l.t("Cycles/s"), val(d, "cycles", 0)));
        facts.push(fact(
            l.t("Requests / replies"),
            format!("{} / {} /s", val(d, "needs", 0), val(d, "replies", 0)),
        ));
        detail.led=format!("{} {}   ·   {}",l.t("Network"),network(d,"base"),l.t("Steady with a short blink each second: following. Fast blinking at 4 Hz: searching. Short periodic flashes: standalone.")).into();
        for (i, row) in arr(d, "heardSlots").iter().enumerate() {
            let name = main
                .and_then(|m| m.receiver.slots.row_data(i))
                .filter(|s| s.paired)
                .map(|s| s.device.to_string());
            if name.is_none() && f(row, "rate") == 0. {
                continue;
            }
            let pct = if f(d, "cycles") > 0. {
                format!("{:.0}%", 100. * f(row, "rate") / f(d, "cycles"))
            } else {
                "—".into()
            };
            heard.push(fact(
                format!("{i:02}  {}", name.unwrap_or_default()),
                format!(
                    "{pct} · {} / {} Hz · {}",
                    val(row, "rate", 0),
                    val(d, "cycles", 0),
                    signal(row, "rssi")
                ),
            ));
        }
        if n(d, "role") == 1 && !yes(d, "autoRep") {
            detail.role_button = button(
                l.t("Restore standalone dongle"),
                "ask-unlink",
                s,
                n(d, "socket"),
                ready(u),
            );
        }
    } else {
        detail.description = format!(
            "{} {}  ·  {} {}",
            n(d, "paired"),
            l.t("paired"),
            n(d, "joined"),
            l.t("online")
        )
        .into();
        facts.push(fact(l.t("Network"), network(d, "base")));
        facts.push(fact(l.t("Cooldown"), metric(d, "cooldown", "s")));
        facts.push(fact(l.t("Reserved time"), metric(d, "reserve", "µs")));
        facts.push(fact(
            l.t("Relaying"),
            l.t(if yes(d, "relaying") { "On" } else { "Off" }),
        ));
        if let Some(m) = main_unit(app)
            .filter(|m| m.serial != *s && ready(m) && ready(u) && n(d, "paired") == 0 && enabled)
        {
            if let Some(i) = (0..2).find(|i| {
                (n(&m.data, "mask") | n(&m.data, "autoMask")) & (1 << i) == 0
                    && !app.units.iter().any(|peer| wired_to(peer, m, *i))
            }) {
                detail.role_button = button(
                    format!("{} {} · R{}", l.t("Link to"), m.label(l), i + 1),
                    "ask-link",
                    s,
                    format!("{}:{i}", m.serial),
                    true,
                );
                if !app.live
                    && n(&m.data, "joined") > 0
                    && app.units.first().is_some_and(|a| a.serial == u.serial)
                {
                    detail.demo_button = button(
                        l.t("Simulate automatic joining"),
                        "rp-emulate-join",
                        s,
                        "",
                        true,
                    );
                }
            }
        }
        if !app.live && n(d, "paired") > 0 && app.units.len() > 1 {
            detail.demo_button = button(l.t("Preview as spare dongle"), "demo-spare", s, 0, true);
        }
    }
    (detail, facts, heard)
}

fn update<T: Clone + PartialEq + 'static>(
    previous: ModelRc<T>,
    new: Vec<T>,
    set: impl FnOnce(ModelRc<T>),
) {
    if previous.row_count() != new.len() || !previous.iter().eq(new.iter().cloned()) {
        set(model(new));
    }
}

pub(super) fn sync(app: &Controller, ui: &Workbench, l: &Language) {
    let view = ui.global::<RepeaterView>();
    let host = main_unit(app);
    let inspect = inspect(app);
    let two = !app.live && app.units.len() >= 2;
    let online = app.units.iter().filter(|u| usb(u)).count();
    let links: usize = app
        .units
        .iter()
        .filter(|u| !u.repeater() && usb(u))
        .map(|h| {
            (0..2)
                .filter(|i| {
                    (n(&h.data, "mask") | n(&h.data, "autoMask")) & (1 << i) != 0
                        || app.units.iter().any(|u| wired_to(u, h, *i))
                })
                .count()
        })
        .sum();
    view.set_summary(
        format!(
            "{online} {}  ·  {links} {}",
            l.t("USB dongles"),
            l.t("linked repeater sockets")
        )
        .into(),
    );
    view.set_usb_caption(format!("{online} USB").into());
    view.set_show_scenes(two);
    view.set_scene_title(l.t(SCENES[app.repeater_page.scene]).into());
    update(
        view.get_scenes(),
        SCENES
            .iter()
            .enumerate()
            .map(|(i, k)| selection(l.t(k), "rp-scene", "", i, i == app.repeater_page.scene))
            .collect(),
        |v| view.set_scenes(v),
    );
    update(
        view.get_hosts(),
        app.units
            .iter()
            .filter(|u| !u.repeater() && usb(u) && yes(&u.data, "haveRole"))
            .map(|u| {
                selection(
                    u.label(l),
                    "rp-host",
                    &u.serial,
                    "",
                    host.is_some_and(|h| h.serial == u.serial),
                )
            })
            .collect(),
        |v| view.set_hosts(v),
    );
    update(
        view.get_devices(),
        app.units
            .iter()
            .map(|u| device(u, l, inspect.is_some_and(|m| m.serial == u.serial)))
            .collect(),
        |v| view.set_devices(v),
    );
    view.set_host_present(host.is_some());
    view.set_host(host.map(|u| device(u, l, false)).unwrap_or_default());
    view.set_placement(app.placement);
    let place_step = if app.live {
        ToolButton::default()
    } else if app.repeater_page.waiting_wireless {
        button(
            l.t("Simulate wireless reply"),
            "rp-hear-wireless",
            "",
            "",
            true,
        )
    } else if let Some(u) = app.units.iter().find(|u| u.repeater() && usb(u)) {
        button(
            l.t("Simulate unplugging to a charger"),
            "rp-place-wireless",
            &u.serial,
            "",
            true,
        )
    } else {
        ToolButton::default()
    };
    view.set_placement_step(place_step);
    view.set_averages(
        app.repeater_page
            .folds
            .contains(&fold_key(app, "averages", "")),
    );
    view.set_heard_expanded(
        app.repeater_page
            .folds
            .contains(&fold_key(app, "heard", "")),
    );
    let mut ports = vec![];
    let mut rows = vec![];
    if let Some(h) = host {
        ports = (0..2).map(|i| port(app, h, i, l)).collect();
        rows = data_rows(app, h, l);
        view.set_table_caption(format!("{} · {} {}", h.label(l), rows.len(), l.t("paired")).into());
        let reserve = metric(&h.data, "reserve", "µs");
        let share = if f(&h.data, "cycle") > 0. && f(&h.data, "reserve") > 0. {
            format!(
                " · {:.1}%",
                100. * f(&h.data, "reserve") / f(&h.data, "cycle")
            )
        } else {
            String::new()
        };
        view.set_map_meta(
            format!(
                "{} {}     {} {}{}",
                l.t("Main network"),
                network(&h.data, "base"),
                l.t("Reserved time"),
                reserve,
                share
            )
            .into(),
        );
        view.set_reset(button(
            l.t("Reset comparison"),
            "reset-ab",
            &h.serial,
            "",
            true,
        ));
        let avg = |i: usize| {
            app.comparisons
                .get(&h.serial)
                .map(|b| b[i])
                .filter(|s| s.0 > 0)
                .map_or("—".into(), |(n, sum)| {
                    format!("{:.1}% · {n} s", sum / n as f64)
                })
        };
        view.set_comparison(format!("{}   {} / {}", l.t("Average loss"), avg(1), avg(0)).into());
    } else {
        view.set_map_meta(l.t("Main unplugged").into());
    }
    update(view.get_ports(), ports, |v| view.set_ports(v));
    update(view.get_slots(), rows, |v| view.set_slots(v));
    let (info, facts, heard) = inspect.map(|u| presentation(app, u, l)).unwrap_or_default();
    view.set_detail(info);
    update(view.get_facts(), facts, |v| view.set_facts(v));
    update(view.get_heard(), heard, |v| view.set_heard(v));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(serial: &str, letter: &str, pcb: bool) -> Unit {
        let receiver = Receiver {
            online: if pcb { 2 } else { 0 },
            paired: if pcb { 3 } else { 4 },
            pcb_art: pcb,
            ..Default::default()
        };
        Unit {
            serial: serial.into(),
            letter: letter.into(),
            generation: 1,
            write: true,
            data: demo::sample(&receiver, usize::from(pcb), 1, &Value::Null, &json!({})),
            receiver,
        }
    }

    #[test]
    fn simulated_topology_matches_the_selected_scene_and_never_changes_usb_input() {
        let mut app = Controller::new();
        app.route = "repeater".into();
        let units = vec![unit("748DC681", "A", false), unit("9C2F40A7", "B", true)];
        app.units = units.clone();
        app.live = true;
        prepare(&mut app);
        assert_eq!(app.units[0].data, units[0].data);
        app.live = false;
        for (scene, usb_count, ports) in [
            (0, 2, 1),
            (1, 2, 0),
            (2, 2, 0),
            (3, 1, 1),
            (4, 1, 1),
            (5, 1, 1),
            (6, 1, 1),
            (10, 2, 2),
        ] {
            app.units = units.clone();
            app.repeater_page.scene = scene;
            prepare(&mut app);
            let host = main_unit(&app).unwrap();
            assert_eq!(host.serial, "9C2F40A7");
            assert_eq!(app.units.iter().filter(|u| usb(u)).count(), usb_count);
            assert_eq!(
                (0..2)
                    .filter(|&i| port(&app, host, i, &Language(true)).occupied)
                    .count(),
                ports
            );
        }
        app.units = units.clone();
        app.repeater_page.scene = 7;
        prepare(&mut app);
        assert!(main_unit(&app).is_none());
        for scene in [11, 12, 13] {
            app.units = units.clone();
            app.repeater_page.scene = scene;
            prepare(&mut app);
            assert!(!ready(&app.units[0]));
        }
    }
}
