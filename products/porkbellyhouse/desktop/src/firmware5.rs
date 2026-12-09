mod demo;
mod image_file;
use crate::{language::Language, live::Live, Firmware5, Firmware5Job, Firmware5Target, Workbench};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::{Duration, Instant},
};

fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    Rc::new(VecModel::from(rows)).into()
}
fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn lang(ui: &Workbench) -> Language {
    Language::SUPPORTED
        .get(ui.get_language_index() as usize)
        .copied()
        .unwrap_or_default()
}
fn stage(key: &str) -> &str {
    match key {
        "queued" => "Queued",
        "checking" => "Checking device",
        "writing" => "Writing firmware",
        "bootloader" => "Entering bootloader",
        "waiting-port" => "Waiting for bootloader port",
        "waiting-drive" => "Waiting for UF2 drive",
        "verifying" => "Verifying readback",
        "done" => "Verified",
        "dispatched" => "Command sent",
        "power-cycle" => "Turn the device on again",
        "reconnected" => "Receiver reconnected",
        "failed" => "Failed",
        "cancelled" => "Cancelled",
        _ => "Waiting for device",
    }
}
fn title(action: &str) -> &str {
    if let Some(name) = crate::firmware_guides::operation_title(action) {
        return name;
    }
    match action {
        "bank" => "USB dual-bank update",
        "boot" => "Enter bootloader",
        "restart" => "Restart receiver",
        "clear" => "Clear crash records",
        "radio" => "Update device radio",
        "repeater" => "Update repeater",
        "tracker" => "Set as tracker",
        "controller" => "Set as controller",
        "inventory" => "Detect USB devices",
        "wired-update" => "Update firmware",
        "wired-restore" => "Restore original firmware",
        "batch" => "Update all available devices",
        "hex" => "Nordic DFU update",
        "uf2" => "UF2 drive update",
        "index" => "Update Index radio",
        "index-restore" => "Restore original radio firmware",
        _ => "Firmware maintenance",
    }
}
fn note(action: &str) -> &str {
    if let Some(note) = crate::firmware_guides::guidance(action) {
        return note;
    }
    match action {
    "controller"|"tracker"=>"The current configuration will be backed up. The new device type is written over USB and read back for verification.",
    "batch"=>"Only the listed devices and firmware versions are queued. Offline devices wait for power. Pending transfers can be cancelled.",
    "boot"=>"The receiver will leave the workbench and enter its bootloader.",
    "restart"=>"Devices connected to this receiver will disconnect briefly.",
    "clear"=>"The stored crash records on this receiver will be cleared.",
    _=>"Keep the device connected until the transfer and verification have finished."
}
}
#[derive(Clone)]
struct Request {
    action: String,
    key: String,
    generation: u64,
    args: Value,
    identity: Option<Value>,
    targets: Vec<Value>,
    live: bool,
}
struct State {
    automatic: Option<String>,
    auto_tried: BTreeSet<(String, u64)>,
    request: Option<Request>,
    demo_jobs: Vec<Value>,
    demo_started: Option<Instant>,
    demo_wired: bool,
    demo_role: String,
    last: Value,
    last_lang: i32,
    last_route: String,
    last_filter: String,
    job_targets: BTreeMap<String, (String, String)>,
    last_source: i32,
    notice: String,
    selected_host: String,
    labels: BTreeMap<String, (String, bool)>,
    choices: BTreeMap<String, image_file::Image>,
    errors: BTreeMap<String, String>,
    scene: usize,
    first_demo_key: String,
    demo_read: BTreeSet<String>,
    demo_restored: BTreeSet<String>,
    demo_faults: BTreeSet<(String, String)>,
    demo_guides: bool,
}
impl Default for State {
    fn default() -> Self {
        Self {
            automatic: None,
            auto_tried: BTreeSet::new(),
            request: None,
            demo_jobs: vec![],
            demo_started: None,
            demo_wired: false,
            demo_role: "tracker".into(),
            last: Value::Null,
            last_lang: -1,
            last_route: String::new(),
            last_filter: String::new(),
            job_targets: BTreeMap::new(),
            last_source: -1,
            notice: String::new(),
            selected_host: String::new(),
            labels: BTreeMap::new(),
            choices: BTreeMap::new(),
            errors: BTreeMap::new(),
            scene: 0,
            first_demo_key: String::new(),
            demo_read: BTreeSet::new(),
            demo_restored: BTreeSet::new(),
            demo_faults: BTreeSet::new(),
            demo_guides: false,
        }
    }
}
fn target(v: &Value, l: Language, s: &State, jobs: &[Value]) -> Firmware5Target {
    let kind = text(v, "kind");
    let serial = text(v, "parent");
    let key = text(v, "key");
    let receiver = s.labels.get(serial);
    let letter = receiver
        .map(|(letter, _)| letter.as_str())
        .unwrap_or(serial);
    let index = letter.bytes().next().unwrap_or(b'A').saturating_sub(b'A') as i32;
    let method = text(v, "route");
    let reporting = method != "wait";
    let firmware = v["firmware"].as_u64().unwrap_or_default();
    let latest = v["latest"].as_u64().unwrap_or_default();
    let bank = match v["bank"].as_u64() {
        Some(1) => "A",
        Some(2) => "B",
        _ => "",
    };
    let other = match bank {
        "A" => "B",
        "B" => "A",
        _ => "",
    };
    let board = text(v, "model");
    let package = text(v, "package");
    let entry = text(v, "entry");
    let ready = v["package_ready"] == true;
    let choice = s
        .choices
        .get(key)
        .filter(|c| c.identity == image_file::identity(v));
    let crashes = v["crashes"].as_u64().unwrap_or(0);
    let reset = v["reset"].as_u64().unwrap_or(0);
    let uptime = v["uptime"].as_u64().unwrap_or(0) / 1000;
    let desc = match method {
        "bank" => "USB dual-bank update",
        "hex" => "Nordic DFU update",
        "uf2" => "UF2 drive update",
        "index" => "Valve Index built-in radio",
        "wait" => "Waiting for board identification",
        _ => "Unknown board",
    };
    let reason = if reset == 0 {
        "power on"
    } else if reset & 1 != 0 {
        "reset pin"
    } else if reset & 4 != 0 {
        "software"
    } else if reset & 2 != 0 {
        "watchdog"
    } else {
        ""
    };
    let value = |value: String| {
        if reporting {
            value.into()
        } else {
            "—".into()
        }
    };
    let job = jobs.iter().rev().find(|j| text(j, "key") == key);
    let diag = job.is_some_and(|j| matches!(text(j, "action"), "restart" | "clear"));
    let error = s.errors.get(key);
    let active = jobs.iter().rev().find(|j| {
        matches!(
            text(j, "phase"),
            "checking" | "bootloader" | "waiting-port" | "waiting-drive" | "writing" | "verifying"
        )
    });
    let waiting =
        active.filter(|j| kind == "host" && !text(j, "key").is_empty() && text(j, "key") != key);
    let result = job
        .map(|j| {
            let mut msg = format!(
                "{} · {}",
                l.text(title(text(j, "action"))),
                l.text(stage(text(j, "phase")))
            );
            let detail = text(j, "detail");
            if !detail.is_empty() {
                msg.push_str(" · ");
                msg.push_str(&l.text(detail));
            }
            if let Some(read) = j["readback"].as_u64() {
                msg.push_str(&format!(" · {} {read}", l.text("Firmware")));
            }
            msg
        })
        .unwrap_or_default();
    let version = if kind == "wired" {
        String::new()
    } else if firmware == 0 || !reporting {
        l.text("Waiting for version")
    } else {
        let version = if kind == "radio" {
            format!("0x{firmware:08X}")
        } else {
            firmware.to_string()
        };
        let mut label = format!("{} {version}", l.text("Firmware"));
        if !bank.is_empty() {
            label.push_str(&format!(" · {} {bank}", l.text("Bank")));
        }
        if v["soft"] == true || v["softdevice"] == true {
            label.push_str(" · SoftDevice");
        }
        label
    };
    let can_bank = method == "bank" && ready && latest > 0 && latest >= firmware;
    Firmware5Target {
        key: key.into(),
        parent: serial.into(),
        kind: kind.into(),
        host_index: index,
        title: match kind {
            "host" => format!("{} {letter}", l.text("Receiver")),
            "radio" => format!(
                "{} {:02} · {board}",
                l.text("Slot"),
                v["slot"].as_u64().unwrap_or(0)
            ),
            "repeater" => format!(
                "{} {}",
                l.text("Repeater"),
                v["slot"].as_u64().unwrap_or(0) + 1
            ),
            _ => l.text(board),
        }
        .into(),
        identifier: if matches!(kind, "host" | "wired") {
            serial
        } else if text(v, "serial").is_empty() {
            text(v, "pair")
        } else {
            text(v, "serial")
        }
        .into(),
        model: l.text(board).into(),
        version: version.into(),
        capacity: if !reporting {
            l.text("Waiting for diagnostic data")
        } else {
            l.text(if v["watchdog"] == true {
                "Watchdog enabled"
            } else {
                "Watchdog off"
            })
        }
        .into(),
        uptime: value(if uptime >= 3600 {
            format!("{} h {} min", uptime / 3600, uptime / 60 % 60)
        } else {
            format!("{} min {} s", uptime / 60, uptime % 60)
        }),
        reason: value(if reason.is_empty() {
            format!("0x{reset:X}")
        } else {
            l.text(reason)
        }),
        reset_code: if reporting {
            format!("{} 0x{reset:X}", l.text("Reset code"))
        } else {
            String::new()
        }
        .into(),
        joins: value(v["joins"].as_u64().unwrap_or(0).to_string()),
        crashes: value(if crashes > 0 {
            crashes.to_string()
        } else {
            l.text("No records")
        }),
        crash_detail: if reporting && crashes > 0 {
            format!(
                "{} {} · 0x{:08X}",
                l.text("Type"),
                v["crash_type"].as_u64().unwrap_or(0),
                v["crash_pc"].as_u64().unwrap_or(0)
            )
        } else {
            String::new()
        }
        .into(),
        bank: bank.into(),
        alternate: other.into(),
        method: method.into(),
        mode: l.text(desc).into(),
        package_name: package.into(),
        image_name: entry.into(),
        file_name: choice.map(|c| c.name.as_str()).unwrap_or("").into(),
        package_warning: if kind != "host" || method == "index" || method == "wait" {
            String::new()
        } else if package.is_empty() {
            l.text("No package matches this board and variant.")
        } else if !ready {
            format!(
                "{} · {package}",
                l.text("Board package is missing or unreadable")
            )
        } else {
            String::new()
        }
        .into(),
        write_label: if method == "bank" {
            l.text(if latest == firmware {
                "Rewrite to bank {}"
            } else {
                "Write to bank {}"
            })
            .replace("{}", other)
        } else if matches!(method, "hex" | "uf2") {
            l.text("Flash selected image")
        } else {
            l.text("Update firmware")
        }
        .into(),
        can_write: can_bank || (matches!(method, "hex" | "uf2") && choice.is_some()),
        has_package: ready,
        source: if method == "wait" {
            l.text("Waiting for the receiver to report its board and bank.")
        } else if matches!(method, "hex" | "uf2") {
            l.text(if choice.is_some() {
                "Image selected"
            } else {
                "Choose an image to continue"
            })
        } else if method == "bank" && !ready {
            l.text("No firmware package available")
        } else if latest > 0 {
            format!(
                "{} {latest}{}",
                l.text("Packaged firmware"),
                if latest == firmware {
                    format!(" · {}", l.text("Same version"))
                } else {
                    String::new()
                }
            )
        } else {
            String::new()
        }
        .into(),
        can_index_restore: v["index_stock_ready"] == true,
        can_index_update: v["index_update_ready"] == true,
        selected_host: s.selected_host == key,
        pcb_art: receiver.is_some_and(|(_, pcb)| *pcb),
        busy_action: active
            .filter(|j| text(j, "key") == key)
            .map(|j| text(j, "action"))
            .unwrap_or("")
            .into(),
        feedback: if let Some(error) = error {
            l.text(error)
        } else if let Some(other) = waiting {
            let id = text(other, "key");
            let host = id.split('/').next().unwrap_or(id);
            let name = s
                .labels
                .get(host)
                .map(|(letter, _)| format!("{} {letter}", l.text("Receiver")))
                .unwrap_or_else(|| id.to_string());
            l.text("Waiting for {} to finish.").replace("{}", &name)
        } else if diag {
            String::new()
        } else {
            result.clone()
        }
        .into(),
        feedback_error: error.is_some()
            || (waiting.is_none() && !diag && job.is_some_and(|j| j["phase"] == "failed")),
        diagnostic_feedback: if diag { result } else { String::new() }.into(),
        diagnostic_error: diag && job.is_some_and(|j| j["phase"] == "failed"),
        progress: job
            .filter(|j| !diag && j["phase"] == "writing")
            .and_then(|j| j["progress"].as_f64())
            .map_or(-1, |v| (v * 100.).round() as i32),
        online: v["online"] == true,
        can_bank,
        has_crashes: reporting && crashes > 0,
        role: text(v, "role").into(),
        role_label: l
            .text(match text(v, "role") {
                "controller" => "Controller",
                "tracker" => "Tracker",
                "headset" => "(headset, not changed here)",
                _ => text(v, "role_error"),
            })
            .into(),
    }
}

fn update_rows<T: PartialEq + Clone + 'static>(
    current: ModelRc<T>,
    rows: Vec<T>,
    replace: impl FnOnce(ModelRc<T>),
) {
    if let Some(m) = current.as_any().downcast_ref::<VecModel<T>>() {
        while m.row_count() > rows.len() {
            m.remove(m.row_count() - 1);
        }
        for (i, row) in rows.into_iter().enumerate() {
            if i == m.row_count() {
                m.push(row)
            } else if m.row_data(i).as_ref() != Some(&row) {
                m.set_row_data(i, row)
            }
        }
    } else {
        replace(model(rows))
    }
}
fn refresh(ui: &Workbench, live: &Live, s: &mut State) {
    let source = ui.get_scenario();
    let route = ui.get_route().to_string();
    if s.last_source != source {
        s.request = None;
        s.notice.clear();
        s.choices.clear();
        s.errors.clear();
        s.labels.clear();
        s.job_targets.clear();
        s.selected_host.clear();
    }
    let relevant = matches!(
        route.as_str(),
        "firmware" | "flash" | "restore" | "queue" | "converter"
    );
    if !relevant && s.demo_started.is_none() {
        s.last_route = route;
        return;
    }
    let v = if source == 5 {
        live.workspace["firmware"].clone()
    } else {
        demo::snapshot(ui, s)
    };
    let filter = if route == "queue" {
        ui.get_queue_target().to_string()
    } else {
        String::new()
    };
    if filter == s.last_filter
        && v == s.last
        && s.last_route == route
        && s.last_lang == ui.get_language_index()
        && s.last_source == source
    {
        return;
    }
    let l = lang(ui);
    let view = ui.global::<Firmware5>();
    let rows = v["targets"].as_array().cloned().unwrap_or_default();
    let job_rows = v["jobs"].as_array().map(Vec::as_slice).unwrap_or_default();
    s.choices.retain(|key, c| {
        rows.iter()
            .any(|d| text(d, "key") == key && c.identity == image_file::identity(d))
    });
    for r in ui.get_receivers().iter() {
        s.labels
            .insert(r.serial.to_string(), (r.letter.to_string(), r.pcb_art));
    }
    let targets = rows
        .iter()
        .map(|d| target(d, l, s, job_rows))
        .collect::<Vec<_>>();
    update_rows(
        view.get_hosts(),
        targets
            .iter()
            .filter(|t| t.kind == "host")
            .cloned()
            .collect(),
        |m| view.set_hosts(m),
    );
    view.set_has_wired(targets.iter().any(|d| d.kind == "wired"));
    view.set_has_convertible(targets.iter().any(|d| d.kind == "wired" && d.role != "bootloader"));
    view.set_inventory_scanned(job_rows.iter().any(|j| j["action"] == "inventory" && j["phase"] == "done"));
    update_rows(view.get_targets(), targets, |m| view.set_targets(m));
    crate::firmware_guides::refresh(ui, &v, l);
    view.set_demo(source != 5);
    view.set_scene_index(s.scene as i32);
    view.set_scene_label(l.text(demo::SCENES[s.scene]).into());
    update_rows(
        view.get_scenes(),
        demo::SCENES
            .iter()
            .enumerate()
            .map(|(i, name)| crate::ToolButton {
                caption: l.text(name).into(),
                action: format!("firmware-scene/{i}").into(),
                available: true,
                selected: i == s.scene,
            })
            .collect(),
        |m| view.set_scenes(m),
    );
    for row in &rows {
        s.job_targets.insert(
            text(row, "key").to_owned(),
            (
                text(row, "parent").to_owned(),
                text(row, "serial").to_owned(),
            ),
        );
    }
    s.job_targets.retain(|key, _| {
        rows.iter().any(|d| text(d, "key") == key) || job_rows.iter().any(|j| text(j, "key") == key)
    });
    let jobs = v["jobs"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .filter(|j| {
            let key = text(j, "key");
            filter.is_empty()
                || key.eq_ignore_ascii_case(&filter)
                || key
                    .split('/')
                    .next()
                    .is_some_and(|p| p.eq_ignore_ascii_case(&filter))
                || s.job_targets.get(key).is_some_and(|(parent, serial)| {
                    parent.eq_ignore_ascii_case(&filter) || serial.eq_ignore_ascii_case(&filter)
                })
        })
        .map(|j| {
            let phase = text(j, "phase");
            let action = text(j, "action");
            let key = text(j, "key");
            let detail = text(j, "detail");
            Firmware5Job {
                id: j["id"].to_string().into(),
                key: if key.is_empty() && action == "batch" {
                    l.text("All receivers, device radios and repeaters").into()
                } else {
                    key.into()
                },
                phase: phase.into(),
                status: l.text(stage(phase)).into(),
                title: l.text(title(action)).into(),
                percent: (j["progress"].as_f64().unwrap_or(0.) * 100.).round() as i32,
                detail: if let Some(version) = j["readback"].as_u64() {
                    format!("{} {version}", l.text("Firmware"))
                } else {
                    l.text(detail)
                }
                .into(),
                retry: phase == "failed"
                    && ((key.is_empty() && matches!(action, "inventory" | "guide-scan"))
                        || find_target(&v, key).is_some()),
            }
        })
        .collect();
    update_rows(view.get_jobs(), jobs, |m| view.set_jobs(m));
    view.set_working(v["busy"] == true);
    view.set_has_updates(rows.iter().any(updatable));
    view.set_pending(v["pending"].as_u64().unwrap_or(0) > 0);
    view.set_driver(v["driver"] == true);
    let notice = if !s.notice.is_empty() {
        s.notice.as_str()
    } else if v.is_null() && source == 5 {
        "Waiting for firmware service."
    } else if v["owner"] == "diagnostics" || v["owner"] == "headless" {
        "USB access is held by a diagnostic tool."
    } else {
        ""
    };
    view.set_notice(l.text(notice).into());
    s.last = v;
    s.last_route = route;
    s.last_filter = filter;
    s.last_source = source;
    s.last_lang = ui.get_language_index();
}
fn updatable(t: &Value) -> bool {
    let old = t["firmware"].as_u64().unwrap_or(0);
    old > 0
        && t["latest"].as_u64().unwrap_or(0) > old
        && match text(t, "kind") {
            "host" => t["route"] == "bank" && t["package_ready"] == true,
            "radio" | "repeater" => true,
            _ => false,
        }
}
fn find_target<'a>(snapshot: &'a Value, key: &str) -> Option<&'a Value> {
    ["targets", "guides"]
        .iter()
        .filter_map(|field| snapshot[*field].as_array())
        .flatten()
        .find(|t| text(t, "key") == key)
}
fn automatic_targets(snapshot: &Value, scope: &str, tried: &BTreeSet<(String, u64)>) -> Vec<Value> {
    snapshot["targets"].as_array().into_iter().flatten().filter(|target| {
        let matches = scope.is_empty() || ["key", "parent", "serial"].iter()
            .any(|field| text(target, field).eq_ignore_ascii_case(scope));
        updatable(target) && matches && !tried.contains(&update_identity(target))
    }).take(96).cloned().collect()
}

fn update_identity(target: &Value) -> (String, u64) {
    (text(target, "key").to_owned(), target["latest"].as_u64().unwrap_or_default())
}
#[cfg(test)]
mod automatic_tests {
    use super::*;
    #[test]
    fn scopes_and_deduplicates_old_firmware_by_identity_and_version() {
        let a = json!({"kind":"radio","parent":"OHDG-A","serial":"LHR-X","key":"A/0/pair1","firmware":1,"latest":3});
        let b = json!({"kind":"radio","parent":"OHDG-B","serial":"LHR-Y","key":"B/0/pair2","firmware":2,"latest":3});
        let fresh = json!({"kind":"radio","parent":"OHDG-A","serial":"LHR-Z","key":"A/1/pair3","firmware":3,"latest":3});
        let snapshot = json!({"targets":[a,b,fresh]});
        let mut tried = BTreeSet::new();
        assert_eq!(automatic_targets(&snapshot,"ohdg-a",&tried), vec![a.clone()]);
        assert_eq!(automatic_targets(&snapshot,"lhr-y",&tried), vec![b.clone()]);
        tried.insert(update_identity(&a));
        assert_eq!(automatic_targets(&snapshot,"",&tried), vec![b]);
    }
}

fn execute(ui: &Workbench, live: &mut Live, s: &mut State, r: Request) {
    if (ui.get_scenario() == 5) != r.live {
        return;
    }
    let op = r.action.as_str();
    let snapshot = if r.live {
        &live.workspace["firmware"]
    } else {
        &s.last
    };
    if let Some(expected) = &r.identity {
        if find_target(snapshot, &r.key)
            .map(image_file::identity)
            .as_ref()
            != Some(expected)
        {
            s.notice = "The selected device changed. Refresh and retry.".into();
            s.last_lang = -1;
            refresh(ui, live, s);
            return;
        }
    }
    s.notice.clear();
    s.errors.remove(&r.key);
    if r.live {
        let mut args = r.args;
        args["key"] = json!(r.key);
        args["generation"] = json!(r.generation);
        args["targets"] = json!(r.targets);
        if live.workspace_command(&format!("fw.{op}"), args).is_none() {
            s.notice = "Firmware service is unavailable.".into();
        }
    } else if op == "cancel-pending" {
        for j in &mut s.demo_jobs {
            if j["phase"] == "waiting" || j["phase"] == "queued" {
                j["phase"] = json!("cancelled");
            }
        }
    } else if s.demo_started.is_none() {
        let id = s
            .demo_jobs
            .last()
            .and_then(|j| j["id"].as_u64())
            .unwrap_or(0)
            + 1;
        if r.action == "batch" && !r.targets.is_empty() {
            for (n, t) in r.targets.iter().enumerate() {
                s.demo_jobs.push(json!({"id":id+n as u64,"action":if t["kind"]=="host"{"bank"}else{text(t,"kind")},
                "key":t["key"],"phase":if t["online"]==true{"queued"}else{"waiting"},"progress":0}));
            }
        } else {
            s.demo_jobs.push(
                json!({"id":id,"action":r.action,"key":r.key,"source":r.args["source"],"phase":"checking","progress":0}),
            );
        }
        if s.demo_jobs.len() > 64 {
            s.demo_jobs.remove(0);
        }
        s.demo_started = s
            .demo_jobs
            .iter()
            .any(|j| j["phase"] == "queued" || j["phase"] == "checking")
            .then(Instant::now);
    }
    s.last = Value::Null;
    s.last_lang = -1;
    refresh(ui, live, s);
}
fn handle_action(
    ui: &Workbench,
    cache: &RefCell<State>,
    link: &RefCell<Live>,
    action: SharedString,
    key: SharedString,
) {
    if crate::firmware_guides::pick(ui, action.as_str()) {
        return;
    }
    if action == "navigate" {
        ui.invoke_navigate(key);
        return;
    }
    if action == "queue" {
        ui.invoke_show_queue(key);
        return;
    }
    let mut s = cache.borrow_mut();
    if action=="cancel-pending" {s.automatic=None;}
    let l = lang(ui);
    let mut action = action.to_string();
    let mut key = key.to_string();
    if action == "maintain" {
        s.selected_host = key;
        s.last_lang = -1;
        drop(s);
        ui.invoke_navigate("firmware".into());
        return;
    }
    if let Some(index) = action
        .strip_prefix("firmware-scene/")
        .and_then(|v| v.parse::<usize>().ok())
    {
        if ui.get_scenario() != 5
            && index < demo::SCENES.len()
            && index != s.scene
            && s.demo_started.is_none()
            && s.request.is_none()
        {
            let old_source = s.last_source;
            *s = State {
                scene: index,
                last_source: old_source,
                ..State::default()
            };
            refresh(ui, &link.borrow(), &mut s);
        }
        return;
    }
    if action == "retry" {
        let Some(j) = s.last["jobs"]
            .as_array()
            .and_then(|v| v.iter().find(|j| j["id"].to_string() == key))
        else {
            return;
        };
        action = text(j, "action").to_owned();
        key = text(j, "key").to_owned();
    }
    let selected: Vec<Value> = if action == "batch" {
        s.last["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|t| updatable(t))
            .cloned()
            .collect()
    } else {
        vec![]
    };
    if action == "batch" && selected.is_empty() {
        return;
    }
    let d = find_target(&s.last, &key).cloned().unwrap_or(Value::Null);
    let method = text(&d, "route").to_owned();
    if action == "pick-image" {
        if !matches!(method.as_str(), "hex" | "uf2") {
            return;
        }
        let saved_source = ui.get_scenario();
        drop(s);
        let picked = image_file::select(&method)
            .and_then(|p| p.map(|p| image_file::local(&p, &method, &d)).transpose());
        let mut s = cache.borrow_mut();
        if saved_source != ui.get_scenario()
            || find_target(&s.last, &key).map(image_file::identity)
                != Some(image_file::identity(&d))
        {
            return;
        }
        match picked {
            Ok(None) => return,
            Ok(Some(choice)) => {
                s.errors.remove(&key);
                s.choices.insert(key, choice);
            }
            Err(e) => {
                s.choices.remove(&key);
                s.errors.insert(key, e.into());
            }
        }
        s.last_lang = -1;
        refresh(ui, &link.borrow(), &mut s);
        return;
    }
    if action == "package-image" {
        if matches!(method.as_str(), "hex" | "uf2") && d["package_ready"] == true {
            let image = image_file::Image {
                name: format!("{} / {}", text(&d, "package"), text(&d, "entry")),
                identity: image_file::identity(&d),
                source: json!({"source":"package"}),
            };
            s.errors.remove(&key);
            s.choices.insert(key, image);
            s.last_lang = -1;
            refresh(ui, &link.borrow(), &mut s);
        }
        return;
    }
    if matches!(action.as_str(), "read" | "restore-package") {
        if ui.get_scenario() != 5 && !d.is_null() {
            if action == "read" {
                s.demo_read.insert(key);
            } else {
                s.demo_restored.insert(key);
            }
            s.last_lang = -1;
            refresh(ui, &link.borrow(), &mut s);
        }
        return;
    }
    if action == "legacy" {
        action = method.clone();
    }
    if d.is_null()
        && !matches!(
            action.as_str(),
            "inventory" | "guide-scan" | "cancel-pending" | "batch"
        )
    {
        return;
    }
    let mut args = json!({});
    for (src, dst) in [
        ("firmware", "expected_version"),
        ("bank", "expected_bank"),
        ("latest", "expected_latest"),
        ("variant", "variant"),
    ] {
        if !d[src].is_null() {
            args[dst] = d[src].clone();
        }
    }
    if matches!(action.as_str(), "hex" | "uf2") {
        let Some(image) = s
            .choices
            .get(&key)
            .filter(|i| i.identity == image_file::identity(&d))
        else {
            s.errors.insert(
                key.clone(),
                "Select the image again before retrying.".into(),
            );
            s.selected_host = key;
            s.last_lang = -1;
            drop(s);
            ui.invoke_navigate("firmware".into());
            return;
        };
        if method != action {
            return;
        }
        args.as_object_mut()
            .unwrap()
            .extend(image.source.as_object().unwrap().clone());
    }
    if action == "bank"
        && (method != "bank"
            || d["package_ready"] != true
            || d["latest"].as_u64().unwrap_or(0) == 0
            || d["latest"].as_u64() < d["firmware"].as_u64())
    {
        return;
    }
    if action == "index" || action == "index-restore" {
        if d[if action == "index" {
            "index_update_ready"
        } else {
            "index_stock_ready"
        }] != true
        {
            return;
        }
        args["confirm_index"] = json!(true);
    }
    if action == "special-restore" {
        args["confirm_index"] = json!(true);
    }
    let summary = if action == "batch" {
        if selected.is_empty() {
            l.text("No matching firmware updates.")
        } else {
            [
                ("host", "Receiver"),
                ("radio", "Device radio"),
                ("repeater", "Repeater"),
            ]
            .iter()
            .filter_map(|(kind, label)| {
                let count = selected.iter().filter(|t| text(t, "kind") == *kind).count();
                (count > 0).then(|| format!("{} × {count}", l.text(label)))
            })
            .collect::<Vec<_>>()
            .join("   ·   ")
        }
    } else if key.is_empty() {
        l.text(title(&action))
    } else {
        let id = [text(&d, "identifier"), text(&d, "serial"), key.as_str()]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or_default();
        format!("{} · {}", l.text(text(&d, "model")), id)
            .trim_start_matches(" · ")
            .to_owned()
    };
    let same = action == "bank" && d["firmware"] == d["latest"];
    let prompt = if same {
        l.text("Rewrite the same firmware version?")
    } else {
        l.text(title(&action))
    };
    let primary = if same {
        format!("{} {}", l.text("Rewrite firmware"), d["latest"])
    } else {
        l.text(title(&action))
    };
    let mut facts = Vec::new();
    let mut add = |name: &str, value: String| {
        facts.push(crate::Fact {
            kind: l.text(name).into(),
            value: value.into(),
        })
    };
    let mut explanation = l.text(note(&action));
    if action == "batch" {
        for t in &selected {
            let id = if text(t, "serial").is_empty() {
                text(t, "key")
            } else {
                text(t, "serial")
            };
            let status = l.text(if t["online"] == true {
                "Online"
            } else {
                "Waiting for device"
            });
            let version = |n: &Value| {
                if t["kind"] == "radio" {
                    format!("0x{:08X}", n.as_u64().unwrap_or(0))
                } else {
                    n.to_string()
                }
            };
            add(
                text(t, "model"),
                format!(
                    "{id} · {status}\n{} → {}",
                    version(&t["firmware"]),
                    version(&t["latest"])
                ),
            );
        }
    }
    if matches!(action.as_str(), "bank" | "hex" | "uf2") {
        let destination = if args["source"] == "file" {
            l.text("File version unknown")
        } else {
            d["latest"].to_string()
        };
        add(
            "Firmware version",
            format!("{} → {destination}", d["firmware"]),
        );
        add("Update method", l.text(title(&action)));
        if action == "bank" {
            add(
                "Target bank",
                if d["bank"] == 1 {
                    "B".into()
                } else {
                    "A".into()
                },
            );
        }
        let source = s
            .choices
            .get(&key)
            .filter(|_| action != "bank")
            .map(|c| c.name.clone())
            .unwrap_or_else(|| format!("{} / {}", text(&d, "package"), text(&d, "entry")));
        add("Image to write", source);
    }
    if matches!(action.as_str(), "restart" | "bank" | "hex" | "uf2") {
        if let Some(r) = ui.get_receivers().iter().find(|r| r.serial == key.as_str()) {
            explanation = format!(
                "{} {}",
                l.text("Devices connected to this receiver will disconnect briefly."),
                l.text("{} devices online.")
                    .replace("{}", &r.online.to_string())
            );
        }
    } else if action == "clear" {
        add("Crash records", d["crashes"].to_string());
    }
    if matches!(action.as_str(), "tracker" | "controller") {
        let role = if action == "tracker" { ("Controller", "Tracker") } else { ("Tracker", "Controller") };
        add("Device type", format!("{} → {}", l.text(role.0), l.text(role.1)));
    }
    if let Some(choice) = d["choice"].as_str().filter(|v| !v.is_empty()) {
        add("Selected model", l.text(choice));
    }
    ui.set_firmware_confirm_facts(model(facts));
    let r = Request {
        key: key.clone(),
        generation: d["generation"].as_u64().unwrap_or(0),
        args,
        identity: (!d.is_null()).then(|| image_file::identity(&d)),
        targets: selected,
        action: action.clone(),
        live: ui.get_scenario() == 5,
    };
    if matches!(
        action.as_str(),
        "inventory" | "guide-scan" | "cancel-pending"
    ) {
        execute(ui, &mut link.borrow_mut(), &mut s, r);
        return;
    }
    let g = ui.global::<Firmware5>();
    g.set_prompt(prompt.into());
    g.set_confirm_label(primary.into());
    g.set_target(summary.into());
    g.set_explanation(explanation.into());
    s.request = Some(r);
    ui.invoke_open_layer(SharedString::from("firmware-confirm"));
}

pub fn wire(ui: &Workbench, live: Rc<RefCell<Live>>) -> Timer {
    let matches = |d: &Firmware5Target, key: &str| {
        d.kind != "wired"
            && (key.is_empty()
                || [d.key.as_str(), d.parent.as_str(), d.identifier.as_str()]
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(key)))
    };
    ui.global::<Firmware5>()
        .on_matches_target(move |d, key| matches(&d, key.as_str()));
    ui.global::<Firmware5>()
        .on_includes_target(move |rows, key| rows.iter().any(|d| matches(&d, key.as_str())));
    let state = Rc::new(RefCell::new(State::default()));
    let auto=state.clone();
    ui.global::<Firmware5>().on_automatic(move |serial|auto.borrow_mut().automatic=Some(serial.to_string()));
    let (weak, cache, link) = (ui.as_weak(), state.clone(), live.clone());
    ui.global::<Firmware5>().on_act(move |action, key| {
        if let Some(ui) = weak.upgrade() {
            handle_action(&ui, &cache, &link, action, key);
        }
    });
    let (weak, cache, link) = (ui.as_weak(), state.clone(), live.clone());
    ui.global::<Firmware5>().on_confirm(move || {
        if let Some(ui) = weak.upgrade() {
            let mut s = cache.borrow_mut();
            if let Some(r) = s.request.take() {
                execute(&ui, &mut link.borrow_mut(), &mut s, r);
            }
        }
    });
    let cache = state.clone();
    ui.global::<Firmware5>()
        .on_cancel(move || cache.borrow_mut().request = None);
    let timer = Timer::default();
    let weak = ui.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_millis(170), move || {
        if let Some(ui) = weak.upgrade() {
            let mut s=state.borrow_mut();
            let mut l=live.borrow_mut();
            if ui.get_scenario()!=5 {s.automatic=None;s.auto_tried.clear();}
            if let Some(serial)=&s.automatic {
                let fw=&l.workspace["firmware"];
                if ui.get_operations() && !ui.get_work_active() && !ui.get_tool_busy() && !l.workspace_busy() &&
                   ui.get_overlay().is_empty() && fw["busy"]==false && fw["pending"]==0 && !ui.global::<crate::Diagnostics5>().get_exclusive() {
                    let targets = automatic_targets(fw, serial, &s.auto_tried);
                    if !targets.is_empty() && l.workspace_command("fw.batch",json!({"targets":targets})).is_some(){
                        s.auto_tried.extend(targets.iter().map(update_identity));
                    }
                }
            }
            refresh(&ui, &l, &mut s);
        }
    });
    timer
}
