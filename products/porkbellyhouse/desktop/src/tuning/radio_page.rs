use super::*;

// The simulated session starts with the prototype's two-minute, six-second capture.
pub(super) fn capture() -> &'static Value {
    static CAPTURE: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    CAPTURE.get_or_init(|| {
        serde_json::from_str(include_str!("radio-replay.json")).expect("valid radio replay")
    })
}

fn radio_replay(units: &mut [Unit]) {
    for unit in units {
        unit.data["radioStep"] = json!(6);
        let Some(slots) = unit.data["slots"].as_array_mut() else {
            continue;
        };
        for slot in slots {
            let Some(row) = unit.receiver.slots.row_data(n(slot, "slot") as usize) else {
                continue;
            };
            if let Some(readings) = capture()[row.serial.as_str()].as_object() {
                // The capture supplies counters missing from the basic simulation.
                // Its history is seeded separately, and the three live RF metrics
                // always follow the receiver's most recently published slot reading.
                for (key, value) in readings {
                    if !key.ends_with("History") && !matches!(key.as_str(), "rate" | "loss" | "rssi") {
                        slot[key] = value.clone();
                    }
                }
            }
            let reading = monitor::published_reading(&row);
            for (index, key) in ["loss", "rssi", "rate"].into_iter().enumerate() {
                slot[key] = json!(reading.0[index]);
            }
        }
    }
}

fn current_stats(v: &Value) -> bool {
    yes(v, "on")
        && v["sampleFlags"].as_array().is_none_or(|flags| {
            flags
                .last()
                .and_then(Value::as_u64)
                .is_some_and(|bits| bits & 1 != 0)
        })
}

pub(super) fn same_device(reading: &Value, physical: &crate::SlotRow) -> bool {
    physical.paired
        && reading["pair"].as_str().is_none_or(|id| {
            id.is_empty()
                || physical.pair_id.is_empty()
                || id.eq_ignore_ascii_case(physical.pair_id.as_str())
        })
}

fn display_reading(v: &Value, key: &str) -> String {
    let reading = match key {
        "resends" => v["resends"].as_f64().map(|n| n + f(v, "dup")),
        _ => v[key].as_f64(),
    };
    reading
        .filter(|&n| match key {
            "rssi" | "reverse" | "min" | "max" => n < 0.,
            "air" => n > 0.,
            _ => n >= 0.,
        })
        .map_or_else(
            || "—".into(),
            |n| {
                let n = (n * 10.).round() / 10.;
                n.to_string().replace('-', "−")
            },
        )
}

// Explicitly inspecting an offline slot also makes its row visible.
pub(super) fn pick(app: &mut Controller, serial: &str, index: usize) {
    if let Some(slot) = app
        .units
        .iter()
        .find(|u| u.serial == serial)
        .and_then(|u| u.receiver.slots.row_data(index))
    {
        app.online_only &= slot.online;
        app.radio_selection = Some((serial.to_owned(), index));
        app.focus = serial.to_owned();
    }
}

// A row, its inspector and its single-dongle plot follow the same physical slot.
pub(super) fn sync_selection(app: &mut Controller) {
    if !app.live {
        radio_replay(&mut app.units);
        if app.radio_history.borrow().first_observation() {
            monitor::observe_demo(
                app,
                app.units.iter().map(|u| u.receiver.clone()),
                app.epoch.elapsed().as_millis() as i64,
            );
        }
    }
    let current = app.radio_selection.as_ref();
    let slots = app.units.iter().flat_map(|unit| {
        unit.receiver
            .slots
            .iter()
            .enumerate()
            .map(move |(i, slot)| (unit, i, slot))
    });
    let selected = slots
        .filter(|(_, _, slot)| !app.online_only || slot.online)
        .min_by_key(|(u, i, s)| {
            (
                !current.is_some_and(|(serial, k)| serial == &u.serial && k == i),
                !s.online,
                !s.paired,
            )
        });
    if let Some((u, i, _)) = selected {
        app.focus.clone_from(&u.serial);
        if app.radio_slot >= 0 {
            app.radio_slot = i as i64;
        }
        app.radio_selection = Some((u.serial.clone(), i));
    } else {
        app.radio_selection = None;
        app.radio_slot = -1;
    }
}

pub(super) const MAX_WINDOW: usize = 24 * 60 * 60;
pub(super) fn suggested_axis(seconds: usize) -> usize {
    if seconds >= 3600 { 2 } else if seconds >= 300 { 1 } else { 0 }
}

const PRESETS: [usize; 9] = [30, 60, 120, 300, 900, 1800, 3600, 21600, MAX_WINDOW];

fn duration_label(seconds: usize, l: &Language) -> String {
    [(seconds / 3600, "{} h"), (seconds / 60 % 60, "{} min"), (seconds % 60, "{} s")]
        .into_iter()
        .filter(|(value, _)| *value > 0)
        .map(|(value, key)| l.t(key).replace("{}", &value.to_string()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn range_caption(seconds: usize, l: &Language) -> String {
    if matches!(seconds, 30 | 60 | 120) {
        l.t("Last {} seconds").replace("{}", &seconds.to_string())
    } else {
        l.t("Last {}").replace("{}", &duration_label(seconds, l))
    }
}

pub(super) fn range_presets(l: &Language) -> Vec<crate::MenuChoice> {
    PRESETS.into_iter().map(|seconds| crate::MenuChoice {
        value: seconds as i32,
        label: duration_label(seconds, l).into(),
    }).collect()
}

pub(super) fn parse_duration(hours: &str, minutes: &str, seconds: &str) -> Option<usize> {
    let component = |text: &str, limit| {
        if text.is_empty() { return Some(0); }
        if text.len() > 2 || !text.bytes().all(|b| b.is_ascii_digit()) { return None; }
        text.parse::<usize>().ok().filter(|&n| n <= limit)
    };
    let total = component(hours, 24)? * 3600 + component(minutes, 59)? * 60 + component(seconds, 59)?;
    (1..=MAX_WINDOW).contains(&total).then_some(total)
}

pub(super) fn page(app: &Controller, l: &Language) -> Vec<Block> {
    let mut slots: Vec<_> = app
        .units
        .iter()
        .flat_map(|u| {
            u.receiver
                .slots
                .iter()
                .enumerate()
                .map(move |(index, slot)| (u, index, slot))
        })
        .collect();
    slots.sort_by_key(|(_, _, slot)| {
        if slot.online {
            0
        } else if slot.paired {
            1
        } else {
            2
        }
    });
    let online = slots.iter().filter(|(_, _, slot)| slot.online).count();
    let selected = app
        .radio_selection
        .as_ref()
        .and_then(|(serial, i)| {
            slots.iter().find(|(u, k, slot)| {
                &u.serial == serial && k == i && (!app.online_only || slot.online)
            })
        })
        .or_else(|| slots.iter().find(|(_, _, s)| !app.online_only || s.online));

    let mut links = Block::new(l.t("Wireless links"));
    links.kind = "radio-links".into();
    links.subtitle = l.t("Online only");
    links.scale = format!("{online} / {}", slots.len());
    links.controls(
        vec![btn(
            links.subtitle.clone(),
            "online-only",
            "",
            "",
            app.online_only,
            true,
        )],
        1,
    );
    links.head(
        l,
        &[
            "Device",
            "Dongle / slot",
            "Status",
            "Polls",
            "Loss",
            "Resends",
            "Data frames",
            "Data",
            "Air rate",
            "RX / device",
        ],
    );
    links.rows[0].0.extend(
        [
            "", "", "", "polls/s", "%", "events/s", "frames/s", "kB/s", "kB/s", "dBm",
        ]
        .iter()
        .map(|unit| l.t(unit)),
    );
    for (u, i, slot) in &slots {
        if app.online_only && !slot.online {
            continue;
        }
        let reading = arr(&u.data, "slots")
            .iter()
            .find(|v| n(v, "slot") == *i as i64 && same_device(v, slot));
        let active = reading.filter(|v| current_stats(v) && slot.online);
        let show = |key| active.map_or_else(|| "—".into(), |v| display_reading(v, key));
        let name = if slot.paired {
            u.name(*i)
        } else {
            l.t("Empty slot")
        };
        let status = l.t(if slot.online {
            "Online"
        } else if slot.paired {
            "Offline"
        } else {
            "Empty slot"
        });
        links.rows.push((
            vec![
                name,
                format!("{} / {i:02}", u.label(l)),
                status,
                show("polls"),
                show("loss"),
                show("resends"),
                show("fps"),
                show("rate"),
                show("air"),
                active.map_or_else(
                    || "—".into(),
                    |v| {
                        format!(
                            "{} / {}",
                            display_reading(v, "rssi"),
                            display_reading(v, "reverse")
                        )
                    },
                ),
                u.letter.clone(),
                slot.online.to_string(),
                slot.paired.to_string(),
            ],
            false,
            btn(String::new(), "radio-link", &u.serial, i, false, true).id,
            selected.is_some_and(|(a, k, _)| a.serial == u.serial && k == i),
        ));
    }
    if links.rows.len() == 1 {
        links.note = l.t("No online slots");
    }

    let mut settings = Block::new(l.t("Link trends"));
    settings.kind = "radio-settings".into();
    for (op, keys, current) in [
        (
            "radio-layout",
            &["Single receiver", "Separate plots", "Overlay comparison"][..],
            app.layout,
        ),
        (
            "metric",
            &["Packet loss", "Receiver signal", "Data rate"][..],
            app.metric,
        ),
        (
            "graph-style",
            &["Line", "Area", "Bars"][..],
            app.graph_style,
        ),
    ] {
        settings.buttons.push(
            keys.iter()
                .enumerate()
                .map(|(i, k)| btn(l.t(k), op, "", i, current == i, true))
                .collect(),
        );
    }
    settings.buttons.push(vec![btn(
        range_caption(app.window, l), "radio-range", "", app.window, true, true,
    )]);
    settings.buttons.push(
        ["Seconds", "Minutes", "Hours", "Auto"]
            .iter()
            .enumerate()
            .map(|(i, k)| btn(l.t(k), "axis-unit", "", i, i == if app.axis_manual { app.axis_unit } else { 3 }, true))
            .collect(),
    );
    let focus = app
        .units
        .iter()
        .find(|u| u.serial == app.focus)
        .or_else(|| selected.map(|(u, _, _)| *u))
        .or_else(|| app.units.first());
    settings.buttons.push(
        app.units
            .iter()
            .map(|u| {
                btn(
                    format!("{} · {}", u.label(l), u.serial),
                    "focus",
                    &u.serial,
                    "",
                    focus.is_some_and(|v| u.serial == v.serial),
                    true,
                )
            })
            .collect(),
    );
    settings.buttons.push(
        focus
            .map(|u| {
                std::iter::once(btn(
                    l.t("All slots"),
                    "radio-slot",
                    &u.serial,
                    -1,
                    app.radio_slot < 0,
                    true,
                ))
                .chain(u.receiver.slots.iter().enumerate().map(|(i, s)| {
                    btn(
                        format!(
                            "{i:02} · {}",
                            if s.paired {
                                u.name(i)
                            } else {
                                l.t("Empty slot")
                            }
                        ),
                        "radio-slot",
                        &u.serial,
                        i,
                        app.radio_slot == i as i64,
                        true,
                    )
                }))
                .collect()
            })
            .unwrap_or_default(),
    );
    settings.art = app.layout as i32;
    settings.note = l.t(if app.layout == 0 && app.radio_slot >= 0 {
        "Selected physical slot"
    } else {
        [
            "Mean of online slot samples",
            "Weakest valid slot signal",
            "Sum of slot data rates",
        ][app.metric]
    });
    settings.note.push_str(" · ");
    settings
        .note
        .push_str(&l.t("Periods without samples are left blank"));
    let metric = ["lossHistory", "signalHistory", "rateHistory"][app.metric];
    let graph_label = format!(
        "{} / {}",
        l.t(["Packet loss", "Receiver signal", "Data rate"][app.metric]),
        ["%", "dBm", "kB/s"][app.metric]
    );
    let mut blocks = vec![links, settings];
    let group: Vec<_> = if app.layout == 0 {
        focus.into_iter().collect()
    } else {
        app.units.iter().collect()
    };
    let mut graph = Block::new(graph_label);
    graph.kind = "radio-plot".into();
    monitor::lines(&mut graph, &group, metric, app, l);
    if app.layout == 1 {
        let readings = std::mem::take(&mut graph.rows);
        for (trace, reading) in std::mem::take(&mut graph.lines).into_iter().zip(readings) {
            let mut single = graph.clone();
            if trace.1.iter().all(|sample| *sample < 0.) {
                single.note = l.t("No samples in this period");
            }
            single.lines.push(trace);
            single.rows.push(reading);
            blocks.push(single);
        }
    } else {
        blocks.push(graph);
    }
    let mut detail = Block::new(l.t("Slot readings"));
    detail.kind = "radio-inspect".into();
    if let Some((u, i, slot)) = selected {
        detail.subtitle = format!(
            "{} · {i:02} · {}",
            u.label(l),
            if slot.paired {
                u.name(*i)
            } else {
                l.t("Empty slot")
            }
        );
        if slot.paired && slot.serial != "—" {
            detail.scale = slot.serial.to_string();
        }
        if slot.online {
            let v = arr(&u.data, "slots")
                .iter()
                .find(|v| n(v, "slot") == *i as i64 && same_device(v, slot) && current_stats(v))
                .unwrap_or(&Value::Null);
            for (label, key, unit) in [
                ("Device signal", "reverse", "dBm"),
                ("Last response", "", ""),
                ("IMU", "imu", "Hz"),
                ("Optical frames", "light", "frames/s"),
                ("Corrupt replies", "crc", "events/s"),
                ("Unanswered polls", "timeout", "events/s"),
                ("Missed device polls", "missed", "events"),
                ("Corrupt device polls", "devCrc", "events"),
                ("Dongle drops", "dropped", "events/s"),
                ("Signal range", "range", "dBm"),
                ("Answer saturation", "sat", "%"),
                ("Device drops", "devDrop", "events/s"),
                ("Dropped replies", "replyDrop", "events/s"),
                ("Compression savings", "compression", "%"),
                ("Total frames", "frames", "frames"),
            ] {
                let value = match key {
                    "" => slot.response.to_string(),
                    "range" if f(v, "min") < 0. && f(v, "max") < 0. => l
                        .t("{} to {}")
                        .replacen("{}", &display_reading(v, "min"), 1)
                        .replacen("{}", &display_reading(v, "max"), 1),
                    "compression" if f(v, "air") > 0. && f(v, "rate") > 0. => {
                        format!("{:.0}", 100. * (1. - f(v, "air") / f(v, "rate")))
                    }
                    _ => display_reading(v, key),
                };
                detail.row(vec![
                    l.t(label),
                    if value == "—" || unit.is_empty() {
                        value
                    } else {
                        format!("{value} {}", l.t(unit))
                    },
                ]);
            }
        } else {
            detail.note = l.t(if slot.paired {
                "Device offline; no current readings"
            } else {
                "Empty slot; no paired device"
            });
        }
    } else {
        detail.note = l.t("No online slots");
    }
    blocks.push(detail);
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_range_checks_units_and_the_full_day_boundary() {
        for (h, m, s, expected) in [
            ("", "", "1", Some(1)), ("2", "30", "", Some(9000)), ("24", "00", "0", Some(86400)),
            ("0", "0", "0", None), ("24", "0", "1", None), ("1", "60", "0", None),
            ("-1", "0", "0", None), ("2", "0.5", "0", None), ("25", "0", "0", None),
        ] {
            assert_eq!(parse_duration(h, m, s), expected);
        }
    }

    fn replay() -> Controller {
        let mut app = Controller::new();
        app.units = crate::demo::Demo::new()
            .receivers
            .iter()
            .enumerate()
            .map(|(index, receiver)| Unit {
                data: demo::sample(&receiver, index, 0, &Value::Null, &Value::Null),
                serial: receiver.serial.to_string(),
                letter: receiver.letter.to_string(),
                generation: 1,
                write: false,
                receiver,
            })
            .collect();
        sync_selection(&mut app);
        app
    }

    #[test]
    fn first_visible_link_inspector_and_overlay_match_the_recorded_receivers() {
        let mut app = replay();
        app.radio_selection = None;
        app.focus = app.units[0].serial.clone();
        sync_selection(&mut app);
        let blocks = page(&app, &Language(true));
        let links = &blocks[0];
        assert_eq!(links.rows.len(), 19);
        assert_eq!(links.scale, "2 / 18");
        assert!(links.rows[1].3);
        assert_eq!(
            &links.rows[1].0[..10],
            [
                "Tundra Tracker",
                "Dongle B / 00",
                "Online",
                "249",
                "0.2",
                "1",
                "210",
                "12.4",
                "8.1",
                "−57 / −60"
            ]
        );
        let graph = &blocks[2];
        assert_eq!(
            graph.axis,
            ["2", "1", "0", "−120 s", "−90 s", "−60 s", "−30 s", "Now"]
        );
        assert_eq!(graph.lines[0].1.len(), 21);
        assert!(graph.lines[0].1[8] > 0. && graph.lines[0].1[9] < 0.);
        assert_eq!(graph.rows[0].0[0], "No current sample");
        assert_eq!(graph.rows[1].0[0], "0.3 %");
        let detail = blocks.last().unwrap();
        assert_eq!(detail.scale, "LHR-4F2B16C8");
        assert_eq!(detail.rows.len(), 15);
        assert_eq!(detail.rows[9].0[1], "−65 to −54 dBm");
        assert_eq!(detail.rows[14].0[1], "53624 frames");
    }

    #[test]
    fn split_plots_share_a_scale_and_show_individual_gaps_after_zooming() {
        let mut app = replay();
        app.layout = 1;
        app.axis_unit = 1;
        app.window = 30;
        app.metric = 2;
        let blocks = page(&app, &Language(true));
        let (a, b) = (&blocks[2], &blocks[3]);
        assert_eq!(a.axis, b.axis);
        assert_eq!(a.axis[3], "−0.5 min");
        assert_eq!(a.axis[6], "−0.125 min");
        assert_eq!(a.note, "No samples in this period");
        assert!(b.note.is_empty());
        assert_eq!(b.rows[0].0[0], "23.2 kB/s");
    }

    #[test]
    fn b_keeps_its_dashed_series_when_a_is_unplugged() {
        let mut app = replay();
        app.units.remove(0);
        app.layout = 0;
        app.radio_slot = 1;
        app.radio_selection = Some((app.units[0].serial.clone(), 1));
        sync_selection(&mut app);
        let blocks = page(&app, &Language(true));
        let trace = &blocks[2].lines[0];
        assert_eq!(trace.2, 1);
        assert_eq!(trace.0, "Dongle B · Slot 01");
        assert_eq!(blocks.last().unwrap().scale, "LHR-3D80AA61");
    }

    #[test]
    fn live_filter_follows_remaining_online_slots_and_clears_after_the_last_disconnect() {
        let mut app = replay();
        app.online_only = true;
        app.layout = 0;
        app.radio_slot = 0;
        sync_selection(&mut app);
        let serial = app.units[1].serial.clone();
        let rows = app.units[1].receiver.slots.clone();
        for index in 0..2 {
            assert_eq!(app.radio_selection, Some((serial.clone(), index)));
            let mut row = rows.row_data(index).unwrap();
            row.online = false;
            rows.set_row_data(index, row);
            sync_selection(&mut app);
        }
        assert_eq!(app.radio_selection, None);
        assert_eq!(app.radio_slot, -1);
        let blocks = page(&app, &Language(true));
        assert_eq!(blocks[0].rows.len(), 1);
        assert_eq!(blocks.last().unwrap().note, "No online slots");
        assert!(blocks.last().unwrap().rows.is_empty());

        // A deliberate offline inspection reveals the corresponding row in the table.
        pick(&mut app, &serial, 0);
        sync_selection(&mut app);
        assert!(!app.online_only);
        assert_eq!(
            page(&app, &Language(true)).last().unwrap().note,
            "Device offline; no current readings"
        );
    }

    #[test]
    fn a_failed_counter_read_leaves_a_gap_without_turning_an_online_device_off() {
        let mut app = replay();
        app.layout = 0;
        app.radio_slot = 0;
        sync_selection(&mut app);
        let slot = &mut app.units[1].data["slots"][0];
        slot["sampleFlags"] = json!([0]);
        let blocks = page(&app, &Language(true));
        assert_eq!(blocks[0].rows[1].0[2], "Online");
        assert_eq!(blocks[0].rows[1].0[3], "—");
        assert_eq!(blocks[2].lines[0].1.last(), Some(&-1.));
        assert_eq!(blocks[2].rows[0].0[0], "No current sample");
        assert_eq!(blocks.last().unwrap().rows[14].0[1], "—");
    }
}
