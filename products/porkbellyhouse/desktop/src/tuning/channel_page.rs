use super::*;
use crate::{ChannelData, ChannelUnit, HopCell, SpectrumBin};
use slint::{ModelRc, SharedString};

#[derive(Default)]
pub(super) struct ChannelUi {
    draft_auto: BTreeMap<String, bool>,
    diagnostic_modes: BTreeMap<String, i64>,
    pending: Option<Pending>,
    show_loss: bool,
    expanded_history: BTreeSet<String>,
    implicit_rules: BTreeSet<String>,
    frequency_sort: BTreeSet<String>,
    operation_notice_since: Option<Instant>,
    copy_fallback: Option<(String, String)>,
}
struct Pending {
    targets: BTreeMap<String, (u64, bool)>,
    restoring: bool,
    write_policy: bool,
}
impl ChannelUi {
    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }
}
fn action(op: &str, serial: &str, value: impl ToString) -> SharedString {
    serde_json::to_string(&[op, serial, &value.to_string()])
        .unwrap()
        .into()
}
fn button(
    caption: impl Into<SharedString>,
    op: &str,
    s: &str,
    arg: impl ToString,
    selected: bool,
    available: bool,
) -> ToolButton {
    ToolButton {
        caption: caption.into(),
        action: action(op, s, arg),
        selected,
        available,
    }
}
fn row(cells: Vec<String>, heading: bool, command: SharedString) -> ToolRow {
    ToolRow {
        cells: model(cells.into_iter().map(Into::into).collect()),
        heading,
        action: command,
        selected: false,
    }
}
fn same_model<T: Clone + PartialEq + 'static>(old: &ModelRc<T>, v: Vec<T>) -> ModelRc<T> {
    if old.iter().eq(v.iter().cloned()) {
        old.clone()
    } else {
        model(v)
    }
}
fn data_or(v: Option<f64>) -> f32 {
    v.map(|v| v as f32).unwrap_or(-1.)
}
fn value(v: Option<f64>, decimals: usize, unit: &str) -> String {
    v.map(|x| format!("{x:.decimals$}{unit}"))
        .unwrap_or_else(|| "—".into())
}
pub(super) fn policy_capable(u: &Unit) -> bool {
    n(&u.data, "fw") >= 0x2f && !u.repeater() && u.write && !u.receiver.denied
}
pub(super) fn writable_policy(u: &Unit) -> bool {
    policy_capable(u) && u.writable()
}
fn can_edit(app: &Controller) -> bool {
    !app.channel_ui.pending() && app.units.iter().any(writable_policy)
}
fn can_apply(app: &Controller, draft: &Value) -> bool {
    if draft != &app.policy {
        return can_edit(app) && valid_masks(app, draft);
    }
    !app.channel_ui.pending() && app.channel_ui.draft_auto.iter().any(|(serial, on)| {
        *on != app.auto.contains_key(serial)
            && app.units.iter().any(|u| u.serial == *serial && policy_capable(u))
    })
}
fn can_tune_thresholds(app: &Controller) -> bool {
    !app.channel_ui.pending() && app.units.iter().any(|u| writable_policy(u) && n(&u.data, "fw") >= 0x34)
}
fn valid_masks(app: &Controller, p: &Value) -> bool {
    channels::global_has_minimum(p)
        && app
            .units
            .iter()
            .filter(|u| policy_capable(u))
            .all(|u| allowed(p, &u.serial).count_ones() >= floor(&u.data))
}
fn rule_name<'a>(p: &Value, s: &str) -> &'a str {
    match p["dongles"][s]["mode"].as_str() {
        Some("whitelist") => "Manual whitelist",
        Some("blacklist") => "Manual blacklist",
        _ => "Follow global",
    }
}
fn raw_scan(d: &Value, field: &str, index: usize) -> Option<f64> {
    range(d, field, index)
        .filter(|v| *v >= 0. && *v < 255.)
        .map(|v| -v)
}
fn scan_request<'a>(app: &'a Controller, u: &Unit) -> Option<&'a Request> {
    app.requests
        .get(&u.serial)
        .filter(|r| r.op == "scan" && r.gen == u.generation)
}
fn clean_preview_available(app: &Controller, u: &Unit) -> bool {
    writable_policy(u)
        && !app.channel_ui.pending()
        && n(&u.data, "total") == 0
        && !yes(&u.data["diag"], "active")
        && !scan_request(app, u).is_some_and(|r| r.status == "reading" || r.status == "failed")
        && !arr(&u.data, "scan").is_empty()
}

fn scan_progress(d: &Value, request: Option<&Request>, l: &Language) -> Option<String> {
    let goal = request.map_or(n(d, "total"), |r| n(&r.args, "value"));
    if goal == 0 {
        return None;
    }
    let fresh = request.is_none_or(|r| f(d, "scanAt") > r.previous_scan_at);
    let completed = if fresh { n(d, "passes").min(goal) } else { 0 };
    let state = if let Some(r) = request.filter(|r| r.status == "failed") {
        match r.reason.as_str() {
            "write" | "readback" => "Scan interrupted · no receiver response",
            "busy" => "Scan unavailable · receiver busy",
            "changed" => "Scan interrupted · receiver changed",
            _ => "Scan failed",
        }
    } else if n(d, "total") > 0 {
        if n(d, "scanRetry") > 0 {
            "Retrying spectrum read"
        } else {
            "Scanning"
        }
    } else if request.is_some_and(|r| r.status == "done") {
        "Scan complete"
    } else {
        "Waiting for scan readback"
    };
    Some(format!("{}  ·  {completed} / {goal}", l.t(state)))
}

#[cfg(test)]
#[test]
fn interrupted_scan_reports_only_the_current_capture() {
    let l = Language(true);
    let mut r = Request {
        op: "scan".into(),
        channel_tab: Some(2),
        args: json!({"value":12}),
        gen: 1,
        id: 7,
        status: "reading".into(),
        reason: String::new(),
        since: Instant::now(),
        previous_scan_at: 3.,
    };
    let mut d = json!({"scanAt":3.,"passes":58,"total":0});
    let status = |d: &Value, r: &Request| scan_progress(d, Some(r), &l).unwrap();
    assert_eq!(status(&d, &r), "Waiting for scan readback  ·  0 / 12");
    d = json!({"scanAt":4.,"passes":1,"total":12,"scanRetry":1});
    assert_eq!(status(&d, &r), "Retrying spectrum read  ·  1 / 12");
    d["total"] = json!(0);
    r.status = "failed".into();
    r.reason = "write".into();
    assert_eq!(
        status(&d, &r),
        "Scan interrupted · no receiver response  ·  1 / 12"
    );
}
fn report_cells(diag: &Value, k: usize, allow: u16, l: &Language, for_clipboard: bool) -> Vec<String> {
    let assessment = channels::assessment(diag, k);
    let grade = l.t(GRADES[assessment.grade as usize]);
    let count = range(diag, "count", k).unwrap_or_default() as u64;
    let drops = range(diag, "drops", k).unwrap_or_default() as u64;
    let seconds = range(diag, "sec", k).unwrap_or_default() as u64;
    let wifi_channel = wifi(mhz(k));
    let loss = if count > 0 {
        let pair = format!("{} / {}", value(range(diag, "avg", k), 1, "%"), value(range(diag, "peak", k), 0, "%"));
        if for_clipboard { format!("{pair} ({}: {count})", l.t("Loss samples")) } else { pair }
    } else {
        "—".into()
    };
    let recommend_block = diag["assessments"][k]["recommendBlock"].as_bool().unwrap_or(assessment.grade >= 2);
    let judgement = if assessment.score < 0 {
        l.t("No data")
    } else if for_clipboard {
        format!("{grade} · {}", assessment.score)
    } else {
        format!("{grade} · {}", l.t(if recommend_block { "Suggest blocking" } else { "Keep" }))
    };
    let is_allowed = allow & (1 << k) != 0;
    vec![
        format!("{} MHz", mhz(k)),
        if wifi_channel == "—" { "—".into() } else { format!("Wi-Fi {wifi_channel}") },
        assessment.rf.map_or_else(|| "—".into(), |rf| {
            format!("{} · {:.0}/{:.0} dBm · {}%", l.t(GRADES[rf.grade]), rf.peak, rf.mean, rf.busy)
        }),
        loss,
        if drops == 0 && seconds == 0 && !for_clipboard { "—".into() } else { format!("{drops} / {seconds} s") },
        judgement,
        l.t(match (for_clipboard, is_allowed) {
            (true, true) => "Allowed",
            (true, false) => "Blocked",
            (false, true) => "Preview block",
            (false, false) => "Preview allow",
        }),
    ]
}

#[cfg(test)]
#[test]
fn report_distinguishes_rf_congestion_from_loss_and_exports_the_applied_policy() {
    let diag = json!({
        "assessments":[{"valid":true,"score":81,"grade":3,"recommendBlock":true,
            "rf":{"valid":true,"grade":0,"peak":-90,"avg":-95,"busy":2}}],
        "count":[3],"avg":[17.5],"peak":[22.0],"drops":[0],"sec":[0]
    });
    let l = Language(true);
    let screen = report_cells(&diag, 0, 1, &l, false);
    assert_eq!(screen.len(), 7);
    assert!(screen[2].starts_with("Clean ·"));
    assert_eq!(&screen[3..], ["17.5% / 22%", "—", "Crowded · Suggest blocking", "Preview block"]);
    let copied = report_cells(&diag, 0, 1, &l, true);
    assert!(copied[3].contains("Loss samples: 3"));
    assert_eq!(&copied[5..], ["Crowded · 81", "Allowed"]);
    let missing = report_cells(&Value::Null, 0, 0, &l, false);
    assert_eq!(&missing[2..6], ["—", "—", "—", "No data"]);
}

fn unit_data(
    app: &Controller,
    u: &Unit,
    index: usize,
    l: &Language,
    p: &Value,
    old: ChannelUnit,
) -> ChannelUnit {
    let s = &u.serial;
    let d = &u.data;
    let enabled = u.writable() && policy_capable(u);
    let editable = app.draft.is_some() && enabled;
    let active = n(d, "active") as u16;
    let home = n(d, "home") as u16;
    let allow = allowed(p, s);
    let base = allowed(&app.policy, s);
    let frequency = n(d, "freq");
    let mut hops = vec![];
    for k in 0..16 {
        let mask = 1 << k;
        let rf = &d["rf"][k];
        let valid = yes(rf, "valid");
        let busy = if valid { rf["busy"].as_f64() } else { None };
        let (state, tag) = if !yes(d, "haveHome") {
            ("—", "No data")
        } else if frequency == i64::from(mhz(k)) {
            ("◆", "Current frequency")
        } else if active & mask != 0 {
            ("━", "Active")
        } else if home & mask != 0 {
            ("Ⅱ", "Paused")
        } else {
            ("·", "Outside allocation")
        };
        let sampled = range(d, "samples", k).unwrap_or(0.) > 0.;
        let loss_tag = if allow & mask == 0 {
            l.t("Blocked")
        } else if !yes(d, "haveHome") {
            "—".into()
        } else if home & mask == 0 {
            l.t("Outside")
        } else if active & mask == 0 {
            l.t("Paused")
        } else if u.receiver.online == 0 {
            l.t("Idle")
        } else {
            value(range(d, "loss", k).filter(|_| sampled), 1, "%")
        };
        hops.push(HopCell {
            mhz: i32::from(mhz(k)),
            busy: data_or(busy),
            state: state.into(),
            state_name: l.t(tag).into(),
            allowed: allow & mask != 0,
            held: app
                .auto
                .get(s)
                .is_some_and(|a| a.algorithm.baseline & mask != 0 && home & mask == 0),
            changed: (base ^ allow) & mask != 0,
            grade: if valid { n(rf, "grade") as i32 } else { -1 },
            current_loss: data_or(range(d, "loss", k).filter(|_| sampled)),
            loss_tag: loss_tag.into(),
            peak_loss: data_or(range(d, "peak", k).filter(|_| sampled)),
            past_pause: range(d, "drops", k).unwrap_or(0.)>0. || range(d, "seconds", k).unwrap_or(0.)>0.,
            samples: range(d, "samples", k).unwrap_or(0.) as i32,
            pick: action("pick-hop", s, k),
            toggle: action("policy-cell", s, k),
        });
    }
    let k = app.hop.min(15);
    let selected = &hops[k];
    let has_loss_samples = d["lossWindow"].as_u64().map_or_else(|| hops.iter().any(|h| h.samples>0), |s| s>0);
    let mode = rule_name(p, s);
    let auto = app.auto.contains_key(s);
    let desired = app.channel_ui.draft_auto.get(s).copied().unwrap_or(auto);

    let diag = &d["diag"];
    let running = yes(diag, "active");
    let sweeping = n(d, "total") > 0;
    let continuous = running && n(diag, "mode") == 2;
    let request = scan_request(app, u);
    let waiting = request.is_some_and(|r| r.status == "reading");
    let sampled = request.is_none_or(|r| f(d, "scanAt") > r.previous_scan_at);
    let reading = |field, bin| raw_scan(d, field, bin).filter(|_| sampled);
    let idle = u.writable() && !running && !sweeping && !waiting;
    let selected_mode = if running {
        n(diag, "mode")
    } else {
        *app.channel_ui.diagnostic_modes.get(s).unwrap_or(&1)
    };
    let report = yes(diag, "report");
    let bins = (0..81)
        .map(|i| {
            let hop = i >= 4 && (i - 4) % 5 == 0;
            let bit = if hop { 1u16 << ((i - 4) / 5) } else { 0 };
            SpectrumBin {
                peak: reading("scan", i).map_or(-1., |x| ((x + 100.) / 60.).clamp(0., 1.) as f32),
                mean: reading("avg", i).map_or(-1., |x| ((x + 100.) / 60.).clamp(0., 1.) as f32),
                pick: action("pick-bin", s, i),
                hop,
                working: active & bit != 0,
                blocked: hop && allow & bit == 0,
            }
        })
        .collect();
    let mut report_rows = vec![];
    if report || running {
        report_rows.push(row(
            [
                "Frequency",
                "Wi-Fi",
                "RF congestion · peak / mean / busy",
                "Average / peak loss",
                "Automatic pauses",
                "Assessment",
                "Policy action",
            ]
            .map(|key| l.t(key))
            .to_vec(),
            true,
            "".into(),
        ));
        let mut order: Vec<usize> = (0..16).collect();
        if !app.channel_ui.frequency_sort.contains(s) {
            order.sort_by_key(|k| std::cmp::Reverse(channels::score(diag, *k)));
        }
        for k in order {
            report_rows.push(row(
                report_cells(diag, k, allow, l, false),
                false,
                if enabled {
                    action("diag-hop", s, k)
                } else {
                    "".into()
                },
            ));
        }
    }
    let read = &d["thresholds"];
    let thresholds = vec![
        row(
            vec![l.t("Loss threshold above baseline"), format!("+{}", metric(read, "bad", "%"))],
            false,
            "".into(),
        ),
        row(
            vec![
                l.t("Minimum active channels"),
                if n(read, "min") == 0 {
                    l.t("Firmware default")
                } else {
                    n(read, "min").to_string()
                },
            ],
            false,
            "".into(),
        ),
        row(
            vec![l.t("Band-wide loss"), metric(read, "every", "%")],
            false,
            "".into(),
        ),
        row(
            vec![
                l.t("Loss baseline"),
                l.t(if yes(read, "low") { "25th percentile" } else { "Median loss" }),
            ],
            false,
            "".into(),
        ),
        row(
            vec![
                l.t("Automatic exclusion"),
                l.t(if yes(read, "lock") { "Paused" } else { "Enabled" }),
            ],
            false,
            "".into(),
        ),
    ];
    let mut grades = [0; 4];
    for rf in arr(d, "rf").iter().filter(|r| yes(r, "valid")) {
        grades[n(rf, "grade").clamp(0, 3) as usize] += 1;
    }
    let filter_note = if yes(&d["job"], "driverOwner") {
        l.t("SteamVR manages the active channel allocation")
    } else if auto && yes(&d["thresholds"], "lock") {
        l.t("Tuning locked")
    } else if auto && !yes(d, "haveHome") {
        l.t("Waiting for channel readback")
    } else if let Some(a) = app.auto.get(s) {
        if n(d, "total") > 0 || running {
            l.t("Adaptive sampling paused during manual capture")
        } else {
            format!(
                "{} · {} MHz · {} {} · {} {} · {} {}",
                l.t("Recent sample"),
                mhz(k),
                l.t("Channel occupancy"),
                value(
                    adaptive::occupancy(d, k).filter(|_| a.algorithm.last_scan > 0.),
                    0,
                    "%"
                ),
                l.t("Current loss"),
                value(range(d, "loss", k).filter(|v| {
                    u.receiver.online > 0 && selected.samples > 0 && active & (1 << k) != 0
                        && (0.0..=100.0).contains(v) && f(d, "lossAt") > 0.
                        && (0.0..=5.0).contains(&(f(d, "now") - f(d, "lossAt")))
                }), 1, "%"),
                l.t("Temporarily avoided"),
                (a.algorithm.baseline & !home).count_ones()
            )
        }
    } else {
        String::new()
    };
    let ctx = app.freq.min(80);
    ChannelUnit {
        serial: s.as_str().into(),
        title: u.label(l).into(),
        board: u.receiver.board.clone(),
        pcb: u.receiver.pcb_art,
        index: index as i32,
        mode_name: l.t(mode).into(),
        status: format!(
            "{} · {} · {}",
            selected.state_name,
            l.t(mode),
            l.t(if selected.held {
                "Temporarily avoided"
            } else if selected.allowed {
                "Allowed"
            } else {
                "Blocked"
            })
        )
        .into(),
        summary: {
            let mut parts = vec![l.t("Active {active} / allocated {home} · policy allows {allowed} / 16")
                .replace("{active}", &active.count_ones().to_string())
                .replace("{home}", &home.count_ones().to_string())
                .replace("{allowed}", &allow.count_ones().to_string())];
            if u.receiver.online == 0 {
                parts.push(l.t("No online devices for loss samples"));
            } else if let Some(window) = d["lossWindow"].as_u64() {
                parts.push(l.t("Rolling window about {seconds} s").replace("{seconds}", &window.to_string()));
            }
            parts.push(l.t("{paused} automatically paused, {events} times this session")
                .replace("{paused}", &n(d, "paused").to_string())
                .replace("{events}", &n(d, "events").to_string()));
            parts.join(" · ").into()
        },
        selected_loss: format!(
            "{} MHz   ·   {} {}   ·   {} {}   ·   {} {}",
            mhz(k),
            l.t("Current loss"),
            value(range(d, "loss", k).filter(|_| selected.samples > 0), 1, "%"),
            l.t("Average"),
            value(range(d, "mean", k).filter(|_| selected.samples > 0), 1, "%"),
            l.t("Peak"),
            value(range(d, "peak", k).filter(|_| selected.samples > 0), 1, "%")
        )
        .into(),
        mode_controls: same_model(
            &old.mode_controls,
            [
                ("auto", "Follow global"),
                ("blacklist", "Manual blacklist"),
                ("whitelist", "Manual whitelist"),
            ]
            .map(|(id, key)| button(l.t(key), "mode", s, id, key == mode, editable))
            .to_vec(),
        ),
        loss_hint: format!(
            "{} {}% · {} {}",
            l.t("Loss cutoff"),
            p["tuning"]["badLossDelta"].as_i64().unwrap_or(8).max(4),
            l.t("Keep at least"),
            floor(d).max(6)
        ).into(),
        mask_count: if app.draft.is_some() || !auto {
            allow.count_ones()
        } else {
            let held = app.auto.get(s).map_or(0, |a| a.algorithm.baseline & !home);
            (allow & !held).count_ones()
        } as i32,
        include: button(
            u.label(l),
            "include",
            s,
            "",
            app.selected.contains(s),
            editable,
        ),
        adaptive: button(
            l.t("Dynamic tuning"),
            "draft-auto",
            s,
            "",
            desired,
            policy_capable(u) && !app.channel_ui.pending(),
        ),
        active_tuning: auto,
        tuning_state: l.t(if !policy_capable(u) { "Unsupported firmware" } else if !auto {
            "Off"
        } else if yes(&d["job"], "driverOwner") || !yes(d, "haveHome") {
            "Waiting"
        } else if yes(&d["thresholds"], "lock") {
            "Tuning locked"
        } else {
            "Enabled"
        }).into(),
        desired_tuning: desired,
        auto_note: filter_note.into(),
        history_open: app.channel_ui.expanded_history.contains(s),
        auto_history: same_model(
            &old.auto_history,
            app.auto
                .get(s)
                .map(|a| {
                    a.log.iter().map(|x| crate::AdjustmentEntry {
                        frequency: i32::from(mhz(x.index)),
                        reason: l.t(x.reason).into(),
                        allocation: format!("{} → {}", x.before.count_ones(), x.mask.count_ones()).into(),
                        readings: format!("{} {}   ·   {} {}", l.t("Channel occupancy"), value(x.busy, 0, "%"),
                            l.t("Current loss"), value(x.loss, 0, "%")).into(),
                        restoring: x.mask.count_ones() > x.before.count_ones(),
                    }).collect()
                })
                .unwrap_or_default(),
        ),
        overlap: mode == "Manual whitelist"
            && app
                .units
                .iter()
                .any(|v| v.serial != *s && (n(&v.data, "home") as u16 & allow != 0)),
        hops: same_model(&old.hops, hops),
        bins: same_model(&old.bins, bins),
        has_scan: request.is_some() || sweeping || !arr(d, "scan").is_empty(),
        averaged_scan: sampled && n(d, "passes") > 1,
        scan_failed: request.is_some_and(|r| r.status == "failed"),
        has_occupancy: arr(d, "rf").iter().any(|h| yes(h, "valid")),
        scan_controls: same_model(
            &old.scan_controls,
            vec![
                button(l.t("Quick scan"), "scan", s, 1, false, idle),
                button(l.t("Deep scan"), "scan", s, 12, false, idle),
                button(
                    l.t("Preview clean-hop policy"),
                    "propose-clean",
                    s,
                    "",
                    false,
                    clean_preview_available(app, u),
                ),
            ],
        ),
        rf_control: button(
            l.t(if continuous {
                "Stop scanning"
            } else {
                "Continuous scan"
            }),
            if continuous { "stopDiag" } else { "diag" },
            s,
            2,
            continuous,
            if continuous { u.writable() } else { idle },
        ),
        scan_status: if continuous {
            format!(
                "{} · {} s · {} {}",
                l.t("Continuous RF scan"),
                n(diag, "elapsed"),
                n(diag, "passes"),
                l.t("RF sweeps")
            )
        } else if running {
            l.t("End diagnostics to start a band scan")
        } else if let Some(progress) = scan_progress(d, request, l) {
            progress
        } else if !u.writable() {
            l.t("Receiver unavailable for commands")
        } else if f(d, "scanAt") > 0. || n(d, "passes") > 0 {
            l.t("Last scan {age} s ago · {passes} passes")
                .replace("{age}", &format!("{:.0}", (f(d, "now") - f(d, "scanAt")).max(0.)))
                .replace("{passes}", &n(d, "passes").to_string())
        } else {
            l.t("No scan samples")
        }
        .into(),
        selected_scan: if reading("scan", ctx).is_none() {
            format!("{} MHz · {}", 2400 + ctx, l.t("No scan samples"))
        } else if n(d, "passes") == 1 {
            format!("{} MHz · {} {}", 2400 + ctx, l.t("RF noise"), value(reading("scan", ctx), 0, " dBm"))
        } else {format!(
            "{} MHz · {} {} · {} {} · {} {}",
            2400 + ctx,
            l.t("Peak"),
            value(reading("scan", ctx), 0, " dBm"),
            l.t("Average"),
            value(reading("avg", ctx), 0, " dBm"),
            l.t("Occupancy"),
            value(
                range(d, "busy", ctx).filter(|v| sampled && *v < 255.),
                0,
                "%"
            )
        )}
        .into(),
        grades: format!(
            "{} · {}",
            GRADES
                .iter()
                .zip(grades)
                .map(|(key, n)| format!("{} {n}", l.t(key)))
                .collect::<Vec<_>>()
                .join("   "),
            l.t("Automatic selection keeps at least {count} hops.")
                .replace("{count}", &floor(d).max(6).to_string())
        )
        .into(),
        diag_modes: same_model(
            &old.diag_modes,
            [
                (1, "Hybrid · RF and loss"),
                (0, "Tracking loss only"),
                (2, "Continuous RF scan"),
            ]
            .map(|(m, n)| {
                button(
                    l.t(n),
                    "diag-mode",
                    s,
                    m,
                    m == selected_mode,
                    !running && idle,
                )
            })
            .to_vec(),
        ),
        diag_action: button(
            l.t(if running {
                "Stop and summarize"
            } else {
                "Start diagnostics"
            }),
            if running { "stopDiag" } else { "diag" },
            s,
            selected_mode,
            false,
            if running { u.writable() } else { idle },
        ),
        diag_status: if running || report {
            let mode = l.t(match n(diag, "mode") {
                    0 => "Tracking loss only",
                    2 => "Continuous RF scan",
                    _ => "Hybrid · RF and loss",
                });
            l.t("{mode} · {elapsed} s · {passes} RF sweeps · {ticks} tracking samples")
                .replace("{mode}", &mode)
                .replace("{elapsed}", &n(diag, "elapsed").to_string())
                .replace("{passes}", &n(diag, "passes").to_string())
                .replace("{ticks}", &n(diag, "ticks").to_string())
        } else {
            l.t("No diagnostic report")
        }
        .into(),
        diag_breakdown: if report || running {
            let mut totals = [0u32; 5];
            for k in 0..16 {
                let a = channels::assessment(diag, k);
                totals[if a.score < 0 { 4 } else { a.grade as usize }] += 1;
            }
            GRADES
                .into_iter()
                .chain(["No data"])
                .zip(totals)
                .map(|(key, n)| format!("{} {n}", l.t(key)))
                .collect::<Vec<_>>()
                .join("    ")
        } else {
            String::new()
        }
        .into(),
        firmware_label: format!("0x{:04X}", n(d, "fw")).into(),
        threshold_read: yes(d, "tunable"),
        readback_status: l.t(if n(d, "fw") < 0x34 { "Unsupported firmware" }
            else if yes(d, "tunable") { "Read back" } else { "Waiting for readback" }).into(),
        diag_live: running,
        diag_report: report,
        copy_fallback: app.channel_ui.copy_fallback.as_ref().filter(|(serial, _)| serial == s)
            .map_or_else(SharedString::default, |(_, text)| text.as_str().into()),
        diag_note: if sweeping {
            l.t("Wait for the band scan to finish")
        } else if !u.writable() {
            l.t("Receiver unavailable for commands")
        } else if u.receiver.online == 0 && selected_mode != 2 {
            l.t("No online devices for loss samples")
        } else {
            String::new()
        }
        .into(),
        report_actions: same_model(
            &old.report_actions,
            vec![
                button(
                    l.t("Preview recommendations"),
                    "propose-diag",
                    s,
                    "",
                    false,
                    enabled,
                ),
                button(l.t("Copy summary"), "copy", s, "", false, true),
                button(
                    l.t(if app.channel_ui.frequency_sort.contains(s) {
                        "Order: frequency"
                    } else {
                        "Order: worst first"
                    }),
                    "sort-channel",
                    s,
                    "",
                    false,
                    true,
                ),
                button(
                    l.t("Clear report"),
                    "clearDiag",
                    s,
                    "",
                    false,
                    !running && u.writable(),
                ),
            ],
        ),
        report_rows: preserve_rows(&old.report_rows, report_rows),
        readback: preserve_rows(
            &old.readback,
            if yes(d, "tunable") {
                thresholds
            } else {
                vec![row(
                    vec![l.t("Firmware thresholds unavailable")],
                    false,
                    "".into(),
                )]
            },
        ),
        loss_actions: same_model(
            &old.loss_actions,
            vec![
                button(
                    l.t("Reset receiver statistics"),
                    "resetStats",
                    s,
                    0,
                    false,
                    u.writable() && (has_loss_samples || n(d, "events")>0),
                ),
                button(
                    l.t("Block high-loss frequencies"),
                    "propose-loss",
                    s,
                    "",
                    false,
                    enabled && has_loss_samples,
                ),
            ],
        ),
    }
}
const GRADES: [&str; 4] = ["Clean", "Fair", "Busy", "Crowded"];
fn wifi(mhz: u16) -> &'static str {
    match mhz {
        2402..=2422 => "1",
        2427..=2447 => "6",
        2452..=2472 => "11",
        _ => "—",
    }
}
fn preserve_rows(old: &ModelRc<ToolRow>, rows: Vec<ToolRow>) -> ModelRc<ToolRow> {
    if let Some(entries) = old.as_any().downcast_ref::<VecModel<ToolRow>>() {
        if entries.row_count() == rows.len() {
            for (i, row) in rows.into_iter().enumerate() {
                let unchanged = entries.row_data(i).is_some_and(|previous|
                    previous.action == row.action && previous.heading == row.heading
                    && previous.selected == row.selected && previous.cells.iter().eq(row.cells.iter()));
                if !unchanged {
                    entries.set_row_data(i, row);
                }
            }
            return old.clone();
        }
    }
    model(rows)
}
pub(super) fn sync(app: &Controller, ui: &Workbench, l: &Language) {
    let g = ui.global::<ChannelData>();
    let old = g.get_units();
    let edit = app.draft.is_some();
    let p = app.draft.as_ref().unwrap_or(&app.policy);
    let peak = app
        .units
        .iter()
        .flat_map(|u| arr(&u.data, "rf"))
        .filter(|r| yes(r, "valid"))
        .map(|r| f(r, "busy"))
        .fold(0., f64::max);
    let ceiling = (peak / 10.).ceil().max(6.) * 10.;
    let units = app
        .units
        .iter()
        .enumerate()
        .map(|(i, u)| {
            unit_data(
                app,
                u,
                i,
                l,
                p,
                old.iter()
                    .find(|r| r.serial.as_str() == u.serial)
                    .unwrap_or_default(),
            )
        })
        .collect::<Vec<_>>();
    let scope = g.get_global_mask();
    let gmask = allowed(p, "");
    let oldmask = allowed(&app.policy, "");
    let global = (0..16)
        .map(|k| HopCell {
            mhz: mhz(k) as i32,
            pick: action("pick-hop", "", k),
            toggle: action("policy-cell", "", k),
            allowed: gmask & (1 << k) != 0,
            changed: (gmask ^ oldmask) & (1 << k) != 0,
            ..Default::default()
        })
        .collect();
    g.set_global_mask(same_model(&scope, global));
    g.set_tab(app.tab as i32);
    g.set_hop(app.hop as i32);
    g.set_bin(app.freq as i32);
    g.set_busy_max(ceiling as i32);
    g.set_editing(edit);
    g.set_show_loss(app.channel_ui.show_loss);
    g.set_has_auto(!app.auto.is_empty());
    g.set_has_policy_notes(units.iter().any(|u| u.active_tuning || !u.auto_note.is_empty() || u.auto_history.row_count()>0));
    let editable = can_edit(app);
    g.set_editable(editable);
    let tabs = [
        (1, "Frequency comparison"),
        (0, "Channel policy"),
        (2, "Band scan"),
        (3, "Continuous diagnostics"),
        (4, "Hop tuning"),
    ];
    g.set_tabs(same_model(
        &g.get_tabs(),
        tabs.map(|(n, key)| button(l.t(key), "tab", "", n, n == app.tab, true))
            .to_vec(),
    ));
    let auto_changes = app
        .channel_ui
        .draft_auto
        .iter()
        .any(|(s, on)| app.auto.contains_key(s) != *on);
    let dirty = edit && (app.policy != *p || auto_changes);
    let valid = valid_masks(app, p);
    g.set_dirty(dirty);
    let preview = if dirty {
            let changed_hops = app.units.iter().fold(gmask ^ oldmask, |mask, u| {
                mask | (allowed(p, &u.serial) ^ allowed(&app.policy, &u.serial))
            });
            let count = format!(
                "{} · {} {} · {} {}",
                l.t("Pending changes"),
                app.units
                    .iter()
                    .filter(
                        |u| p["dongles"][&u.serial] != app.policy["dongles"][&u.serial]
                            || allowed(p, &u.serial) != allowed(&app.policy, &u.serial)
                            || app
                                .channel_ui
                                .draft_auto
                                .get(&u.serial)
                                .is_some_and(|on| *on != app.auto.contains_key(&u.serial))
                    )
                    .count(),
                l.t("Receivers"),
                changed_hops.count_ones(),
                l.t("Frequencies")
            );
            let mut mode_notes = Vec::new();
            if oldmask != gmask {
                mode_notes.push(l.t("Global defaults"));
            }
            for u in &app.units {
                if rule_name(p, &u.serial) != rule_name(&app.policy, &u.serial) {
                    mode_notes.push(format!("{} → {}", u.label(l), l.t(rule_name(p, &u.serial))));
                }
                if let Some(desired) = app
                    .channel_ui
                    .draft_auto
                    .get(&u.serial)
                    .filter(|v| **v != app.auto.contains_key(&u.serial))
                {
                    mode_notes.push(format!(
                        "{} · {} {}",
                        u.label(l),
                        l.t("Dynamic tuning"),
                        l.t(if *desired { "Enabled" } else { "Off" })
                    ));
                }
            }
            if p["tuning"] != app.policy["tuning"] {
                mode_notes.push(l.t("Hop tuning"));
            }
            if mode_notes.is_empty() {
                count
            } else {
                format!("{count}\n{}", mode_notes.join("    "))
            }
        } else {
            l.t("No pending changes")
        };
    let (preview_title, preview_detail) = preview.split_once('\n').unwrap_or((&preview, ""));
    g.set_preview(preview_title.into());
    g.set_preview_detail(preview_detail.into());
    g.set_overlap(
        if !valid {
            let mut notes = Vec::new();
            if !channels::global_has_minimum(p) {
                notes.push(format!(
                    "{} · {} 5",
                    l.t("Global defaults"),
                    l.t("Minimum active channels")
                ));
            }
            for u in app
                .units
                .iter()
                .filter(|u| policy_capable(u) && allowed(p, &u.serial).count_ones() < floor(&u.data))
            {
                notes.push(format!(
                    "{} · {} {}",
                    u.label(l),
                    l.t("Minimum active channels"),
                    floor(&u.data)
                ));
            }
            notes.join("  ·  ")
        } else if units.iter().any(|u| u.overlap) {
            l.t("Whitelist overlaps another receiver allocation")
        } else {
            String::new()
        }
        .into(),
    );
    g.set_policy_commands(same_model(
        &g.get_policy_commands(),
        if edit {
            vec![
                button(
                    l.t("Cancel editing"),
                    "cancel",
                    "",
                    "",
                    false,
                    !app.channel_ui.pending(),
                ),
                button(
                    l.t("Apply changes"),
                    "channel-apply",
                    "",
                    "",
                    false,
                    dirty && can_apply(app, p),
                ),
            ]
        } else {
            vec![button(l.t("Edit policy"), "edit", "", "", false, editable)]
        },
    ));
    g.set_bulk(same_model(
        &g.get_bulk(),
        vec![
            button(
                format!(
                    "{} ({}/{})",
                    l.t("Select all"),
                    app.units
                        .iter()
                        .filter(|u| policy_capable(u) && app.selected.contains(&u.serial))
                        .count(),
                    app.units.iter().filter(|u| policy_capable(u)).count()
                ),
                "include-all",
                "",
                "",
                !app.selected.is_empty()
                    && app
                        .units
                        .iter()
                        .filter(|u| policy_capable(u))
                        .all(|u| app.selected.contains(&u.serial)),
                edit && editable,
            ),
            button(
                l.t("Allow selection"),
                "bulk",
                "",
                1,
                false,
                edit && !app.selected.is_empty(),
            ),
            button(
                l.t("Block selection"),
                "bulk",
                "",
                0,
                false,
                edit && !app.selected.is_empty(),
            ),
        ],
    ));
    g.set_extra_commands(same_model(
        &g.get_extra_commands(),
        vec![
            button(
                l.t("Four-way split"),
                "four",
                "",
                "",
                yes(p, "fourWaySplit"),
                edit && app.units.iter().all(|u| yes(&u.data, "fourWay")),
            ),
            button(
                l.t("Review selected loss"),
                "batch-loss",
                "",
                "",
                false,
                edit && !app.selected.is_empty(),
            ),
            button(
                l.t("Allow all selected frequencies"),
                "batch-allow-all",
                "",
                "",
                false,
                edit && !app.selected.is_empty(),
            ),
            button(l.t("Reset all rules"), "reset-policy", "", "", false, edit),
        ],
    ));
    let can_scan = app.units.iter().any(|u| {
        u.writable()
            && !yes(&u.data["diag"], "active")
            && n(&u.data, "total") == 0
            && !scan_request(app, u).is_some_and(|r| r.status == "reading")
    });
    let can_stop = app
        .units
        .iter()
        .any(|u| u.writable() && yes(&u.data["diag"], "active"));
    let batch = if app.tab == 2 {
        vec![
            button(l.t("Quick scan all"), "all-scan", "", 1, false, can_scan),
            button(
                l.t("Deep scan all dongles"),
                "all-scan",
                "",
                12,
                false,
                can_scan,
            ),
            button(
                l.t("Preview each receiver's channel selection"),
                "batch-propose-clean",
                "",
                "",
                false,
                app.units
                    .iter()
                    .any(|u| clean_preview_available(app, u)),
            ),
        ]
    } else {
        vec![
            button(
                l.t("Start diagnostics on all"),
                "batch-start-diag",
                "",
                "",
                false,
                can_scan,
            ),
            button(l.t("Stop and summarize all"), "all-stopDiag", "", 0, false, can_stop),
            button(
                l.t("Preview each receiver's recommendations"),
                "batch-propose-diag",
                "",
                "",
                false,
                app.units
                    .iter()
                    .any(|u| policy_capable(u) && yes(&u.data["diag"], "report")),
            ),
        ]
    };
    let rf_live = app
        .units
        .iter()
        .any(|u| u.writable() && yes(&u.data["diag"], "active") && n(&u.data["diag"], "mode") == 2);
    g.set_batch_rf(same_model(
        &g.get_batch_rf(),
        vec![
            button(
                l.t("Continuous scan all"),
                "all-diag",
                "",
                2,
                false,
                can_scan,
            ),
            button(
                l.t("Stop continuous scans"),
                "all-stopRf",
                "",
                0,
                false,
                rf_live,
            ),
        ],
    ));
    g.set_batch(same_model(&g.get_batch(), batch));
    let active_jobs = app.units
                .iter()
                .filter(|u| if app.tab == 2 {
                    n(&u.data, "total") > 0
                        || scan_request(app, u).is_some_and(|r| r.status == "reading")
                        || (yes(&u.data["diag"], "active") && n(&u.data["diag"], "mode") == 2)
                } else {
                    yes(&u.data["diag"], "active")
                })
                .count();
    g.set_operations_state(l.t(if app.tab == 2 { "{count} scanning" } else { "{count} running" })
        .replace("{count}", &active_jobs.to_string()).into());
    let mut feedback = BTreeMap::<&str, Vec<String>>::new();
    if let Some(since) = app.channel_ui.operation_notice_since.filter(|_| matches!(app.tab, 2 | 3)) {
        for u in &app.units {
            let Some(r) = app.requests.get(&u.serial).filter(|r| r.since >= since && r.gen == u.generation) else { continue };
            let result = match (r.op.as_str(), r.status.as_str()) {
                ("scan", "failed") => "Scan failed",
                ("diag" | "stopDiag" | "clearDiag", "failed") => "Command failed",
                ("scan", "done") => "Scan complete",
                ("scan", _) => "Scan requested",
                ("diag", "done") => "Diagnostics started",
                ("diag", _) => "Diagnostics requested",
                ("stopDiag", "done") => "Diagnostics stopped",
                ("stopDiag", _) => "Stopping diagnostics",
                ("clearDiag", "done") => "Report cleared",
                ("clearDiag", _) => "Clearing report",
                _ => continue,
            };
            feedback.entry(result).or_default().push(u.label(l));
        }
    }
    g.set_operation_notice(feedback.into_iter().map(|(key, names)| {
        format!("{} · {}", names.join(", "), l.t(key))
    }).collect::<Vec<_>>().join("   ·   ").into());
    let k = app.hop;
    let wifi_band = wifi(mhz(k));
    let association = if wifi_band == "—" {
        l.t("Outside Wi-Fi 1/6/11")
    } else {
        format!("Wi-Fi {wifi_band}")
    };
    g.set_selected_hop_info(format!("{} #{} · {}", l.t("Hop index"), k, association).into());
    let mut detail = vec![row(
        [
            "Dongle",
            "Operating state",
            "Current loss",
            "Mean / peak",
            "Automatic pauses",
            "Last scan congestion / occupancy",
            "Peak / average RSSI",
        ]
        .map(|n| l.t(n))
        .to_vec(),
        true,
        "".into(),
    )];
    for (u, x) in app.units.iter().zip(&units) {
        let d = &u.data;
        let h = x.hops.row_data(k).unwrap_or_default();
        let rf = &d["rf"][k];
        detail.push(row(
            vec![
                x.title.to_string(),
                h.state_name.to_string(),
                value(range(d, "loss", k).filter(|_| h.samples > 0), 1, "%"),
                if h.samples > 0 {
                    format!("{} / {}", value(range(d, "mean", k), 1, "%"), value(range(d, "peak", k), 0, "%"))
                } else {
                    "—".into()
                },
                l.t("{events} times / {seconds} s")
                    .replace("{events}", &at(d, "drops", k))
                    .replace("{seconds}", &at(d, "seconds", k)),
                if yes(rf, "valid") {
                    format!(
                        "{} / {}%",
                        l.t(GRADES[n(rf, "grade").clamp(0, 3) as usize]),
                        val(rf, "busy", 0)
                    )
                } else {
                    "—".into()
                },
                if yes(rf, "valid") {
                    format!("{} / {} dBm", val(rf, "peak", 0), val(rf, "avg", 0))
                } else {
                    "—".into()
                },
            ],
            false,
            "".into(),
        ));
    }
    g.set_detail_rows(preserve_rows(&g.get_detail_rows(), detail));
    let t = &p["tuning"];
    let lock = yes(t, "lockManual");
    let tunable = can_tune_thresholds(app);
    g.set_can_tune(tunable);
    g.set_simulated(!app.live);
    g.set_threshold_toggles(same_model(
        &g.get_threshold_toggles(),
        vec![
            button(
                l.t("Lock allowed channels and pause automatic exclusion"),
                "flag",
                "lockManual",
                "",
                lock,
                tunable,
            ),
            button(
                l.t("Use a clean-channel baseline (25th percentile, median by default)"),
                "flag",
                "cleanBaseline",
                "",
                yes(t, "cleanBaseline"),
                tunable && !lock,
            ),
        ],
    ));
    let mut threshold = vec![];
    for (id, title, note, lo, hi, default) in [
        ("badLossDelta", "Loss threshold above baseline", "Percentage points above the loss baseline", 2, 25, 8),
        ("minChannels", "Minimum active channels", "Firmware chooses 8 / 4 by default. Choose 3–16 manually.", 2, 16, 0),
        ("everywhereLoss", "Band-wide loss", "Pause exclusions at this threshold to distinguish occlusion from interference.", 10, 50, 20),
    ] {
        let value = t[id].as_i64().unwrap_or(default);
        threshold.push(row(
            vec![
                l.t(title),
                lo.to_string(),
                hi.to_string(),
                value.max(lo).to_string(),
                if id == "minChannels" && value == 0 {
                    l.t("Default 8 / 4")
                } else {
                    if id == "minChannels" { value.to_string() } else { format!("{value}%") }
                },
                l.t(note),
            ],
            false,
            id.into(),
        ));
    }
    g.set_threshold_rows(preserve_rows(&g.get_threshold_rows(), threshold));
    // Keep the outer repeater stable when samples change or controls own keyboard focus.
    if let Some(entries) = old.as_any().downcast_ref::<VecModel<ChannelUnit>>() {
        let len = units.len();
        for (i, u) in units.into_iter().enumerate() {
            if i >= entries.row_count() {
                entries.push(u)
            } else if entries.row_data(i).as_ref() != Some(&u) {
                entries.set_row_data(i, u);
            }
        }
        while entries.row_count() > len {
            entries.remove(entries.row_count() - 1);
        }
    } else {
        g.set_units(model(units));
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
    if app.route != "channels" {
        return false;
    }
    if op == "tuning-help" {
        ui.invoke_open_layer("tuning-help".into());
        return true;
    }
    let idx = arg.parse::<usize>().unwrap_or(0);
    if op == "tab" {
        if app.tab != idx {
            app.channel_ui.operation_notice_since = None;
            app.channel_ui.copy_fallback = None;
        }
    } else if matches!(app.tab, 2 | 3) && matches!(op,
        "scan" | "all-scan" | "diag" | "all-diag" | "batch-start-diag" | "stopDiag" |
        "all-stopDiag" | "all-stopRf" | "clearDiag") {
        app.channel_ui.operation_notice_since = Some(Instant::now());
        app.channel_ui.copy_fallback = None;
    }
    if app.tab == 4 && matches!(op, "set-threshold" | "threshold-reset" | "flag") {
        if !can_tune_thresholds(app) { return true; }
        let locked = yes(&app.draft.as_ref().unwrap_or(&app.policy)["tuning"], "lockManual");
        if locked && (op == "set-threshold" || (op == "flag" && s != "lockManual")) { return true; }
        app.edit();
    }
    match op {
        "copy" => {
            if let Some((unit, device)) = ui
                .global::<ChannelData>()
                .get_units()
                .iter()
                .find(|u| u.serial.as_str() == s && (u.diag_report || u.diag_live))
                .zip(app.units.iter().find(|u| u.serial == s))
            {
                let l = Language(ui.get_language_index() == 1);
                let mut summary = format!("{} · {}\n{}", unit.title, unit.serial, unit.diag_status);
                let headings = ["Frequency", "Wi-Fi", "RF congestion · peak / mean / busy", "Average / peak loss", "Automatic pauses", "Assessment", "Policy"];
                summary.push('\n');
                summary.push_str(&headings.map(|h| l.t(h)).join("\t"));
                for k in 0..16 {
                    summary.push('\n');
                    summary.push_str(&report_cells(&device.data["diag"], k, allowed(&app.policy, s), &l, true).join("\t"));
                }
                app.banner = if arboard::Clipboard::new()
                    .and_then(|mut c| c.set_text(summary.as_str()))
                    .is_ok()
                {
                    app.channel_ui.copy_fallback = None;
                    "Copied"
                } else {
                    app.channel_ui.copy_fallback = Some((s.to_owned(), summary));
                    "Clipboard unavailable"
                }
                .into();
            }
        }
        "toggle-modes" => {
            if !app.channel_ui.expanded_history.remove(s) {
                app.channel_ui.expanded_history.insert(s.into());
            }
        }
        "policy-cell" | "toggle-hop" if idx < 16 && app.draft.is_some() && can_edit(app) => {
            if !s.is_empty()
                && !app
                    .units
                    .iter()
                    .any(|u| u.serial == s && writable_policy(u))
            {
                return true;
            }
            let p = app.draft.as_mut().unwrap();
            let next = allowed(p, s) ^ (1 << idx);
            if !s.is_empty() && rule_name(p, s) == "Follow global" {
                app.channel_ui.implicit_rules.insert(s.into());
            }
            channels::set_allowed(p, s, next);
            if next == allowed(p, "") && app.channel_ui.implicit_rules.remove(s) {
                channels::set_mode(p, s, "auto", next);
            }
            app.hop = idx;
            app.freq = 4 + 5 * idx;
        }
        "bulk" if app.draft.is_some() && can_edit(app) => {
            let p = app.draft.as_mut().unwrap();
            for u in app
                .units
                .iter()
                .filter(|u| writable_policy(u) && app.selected.contains(&u.serial))
            {
                let s = &u.serial;
                let old = allowed(p, s);
                let next = if idx == 1 {
                    old | (1 << app.hop)
                } else {
                    old & !(1 << app.hop)
                };
                if old == next {
                    continue;
                }
                if rule_name(p, s) == "Follow global" {
                    app.channel_ui.implicit_rules.insert(s.clone());
                }
                channels::set_allowed(p, s, next);
                if next == allowed(p, "") && app.channel_ui.implicit_rules.remove(s) {
                    channels::set_mode(p, s, "auto", next);
                }
            }
        }
        "mode" => {
            app.channel_ui.implicit_rules.remove(s);
            return false;
        }
        "sort-channel" => {
            if !app.channel_ui.frequency_sort.remove(s) {
                app.channel_ui.frequency_sort.insert(s.to_string());
            }
        }
        "edit" | "edit-frequency" if !can_edit(app) => {}
        "edit" | "cancel" => {
            app.channel_ui.draft_auto.clear();
            app.channel_ui.implicit_rules.clear();
            return false;
        }
        "edit-frequency" => {
            app.tab = 0;
            app.edit();
        }
        "pick-hop" => {
            app.hop = idx.min(15);
            app.freq = 4 + app.hop * 5;
        }
        "pick-bin" => {
            app.freq = idx.min(80);
        }
        "toggle-loss" => {
            app.channel_ui.show_loss = !app.channel_ui.show_loss;
        }
        "include-all" => {
            let eligible = app
                .units
                .iter()
                .filter(|u| policy_capable(u))
                .map(|u| u.serial.clone())
                .collect::<BTreeSet<_>>();
            if app.selected == eligible {
                app.selected.clear()
            } else {
                app.selected = eligible;
            }
        }
        "diag-hop" if idx < 16 => {
            if app
                .units
                .iter()
                .any(|u| u.serial == s && writable_policy(u))
                && !app.channel_ui.pending()
            {
                app.edit();
                if let Some(policy) = app.draft.as_mut() {
                    let mask = allowed(policy, s) ^ (1 << idx);
                    channels::set_allowed(policy, s, mask);
                }
                app.tab = 0;
                app.hop = idx;
                app.freq = 4 + 5 * idx;
            }
        }
        "diag-mode" => {
            app.channel_ui
                .diagnostic_modes
                .insert(s.into(), (idx as i64).min(2));
        }
        "batch-start-diag" => {
            for u in app.units.clone() {
                if u.writable() && !yes(&u.data["diag"], "active") && n(&u.data, "total") == 0 {
                    let mode = app
                        .channel_ui
                        .diagnostic_modes
                        .get(&u.serial)
                        .copied()
                        .unwrap_or(1);
                    app.act(ui, live, "diag", &u.serial, &mode.to_string());
                }
            }
        }
        "batch-allow-all" | "batch-loss" if app.draft.is_some() => {
            for unit in app.units.clone() {
                if app.selected.contains(&unit.serial) && writable_policy(&unit) {
                    app.act(
                        ui,
                        live,
                        if op == "batch-loss" {
                            "propose-loss"
                        } else {
                            "allow-all"
                        },
                        &unit.serial,
                        "",
                    );
                }
            }
        }
        "batch-propose-clean" | "batch-propose-diag" => {
            let scan = op.ends_with("clean");
            for u in app.units.clone() {
                if policy_capable(&u)
                    && if scan {
                        clean_preview_available(app, &u)
                    } else {
                        yes(&u.data["diag"], "report")
                    }
                {
                    app.act(
                        ui,
                        live,
                        if scan {
                            "propose-clean"
                        } else {
                            "propose-diag"
                        },
                        &u.serial,
                        "",
                    );
                }
            }
        }
        "draft-auto" => {
            if app.channel_ui.pending() || !app.units.iter().any(|u| u.serial==s && policy_capable(u)) {
                return true;
            }
            app.edit();
            let on = app
                .channel_ui
                .draft_auto
                .entry(s.into())
                .or_insert_with(|| app.auto.contains_key(s));
            *on = !*on;
        }
        "set-threshold" if app.draft.is_some() => {
            let q = app.draft.as_mut().unwrap();
            if yes(&q["tuning"], "lockManual") {
                return true;
            }
            let value = match s {
                "badLossDelta" => idx.clamp(2, 25),
                "minChannels" => {
                    if idx <= 2 {
                        0
                    } else {
                        idx.min(16)
                    }
                }
                "everywhereLoss" => idx.clamp(10, 50),
                _ => return true,
            };
            q["tuning"][s] = json!(value);
        }
        "channel-apply" if app.draft.is_some() && !app.channel_ui.pending() => {
            let draft = app.draft.as_ref().unwrap();
            if !can_apply(app, draft) {
                if draft != &app.policy && !valid_masks(app, draft) {
                    app.banner = "Too few allowed channels".into();
                }
                return true;
            }
            let write_policy = app.draft.as_ref() != Some(&app.policy);
            let mut targets = BTreeMap::new();
            for u in &app.units {
                let old = app.auto.contains_key(&u.serial);
                let desired = app
                    .channel_ui
                    .draft_auto
                    .get(&u.serial)
                    .copied()
                    .unwrap_or(old);
                if old || desired {
                    targets.insert(u.serial.clone(), (u.generation, desired));
                }
            }
            if targets.is_empty() {
                app.act(ui, live, "apply", "", "");
                return true;
            }
            for s in targets.keys() {
                if app.auto.contains_key(s) && (write_policy || !targets[s].1) {
                    app.act(ui, live, "auto-stop", s, "");
                }
            }
            app.channel_ui.pending = Some(Pending {
                targets,
                restoring: true,
                write_policy,
            });
            advance(app, ui, live);
        }
        _ => return false,
    }
    true
}
pub(super) fn advance(app: &mut Controller, ui: &Workbench, live: &mut Live) {
    let Some(mut work) = app.channel_ui.pending.take() else {
        return;
    };
    if work.targets.iter().any(|(s, (gen, _))| {
        !app.units
            .iter()
            .any(|u| u.serial == *s && u.generation == *gen)
    }) {
        app.banner = "Device changed".into();
        return;
    }
    if work.restoring {
        if work.targets.keys().any(|s| {
            app.requests
                .get(s)
                .is_some_and(|r| r.op == "restore" && r.status == "failed")
        }) {
            return;
        }
        if work
            .targets
            .iter()
            .any(|(s, (_, desired))| app.auto.contains_key(s) && (work.write_policy || !*desired))
        {
            app.channel_ui.pending = Some(work);
            return;
        }
        if work.write_policy {
            app.act(ui, live, "apply", "", "");
            if app.draft.is_some() {
                return;
            }
        } else {
            app.draft = None;
        }
        work.restoring = false;
    }
    let mut waiting = BTreeMap::new();
    for (s, (gen, desired)) in work.targets {
        if !desired {
            continue;
        }
        if work.write_policy {
            match app
                .requests
                .get(&s)
                .map(|r| (r.op.as_str(), r.status.as_str()))
            {
                Some(("policy", "reading")) => {
                    waiting.insert(s, (gen, true));
                    continue;
                }
                Some(("policy", "done")) => {}
                _ => continue,
            }
        }
        if !app.auto.contains_key(&s) {
            app.act(ui, live, "auto", &s, "");
        }
    }
    if !waiting.is_empty() {
        work.targets = waiting;
        app.channel_ui.pending = Some(work);
    } else {
        app.channel_ui.draft_auto.clear();
    }
}
