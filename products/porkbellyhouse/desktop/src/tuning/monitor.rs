use super::*;
use radio_history::{DeviceHistory, Grid, Reading};

fn sample(slot: &Value, history: &str, key: &str, index: usize, latest: bool) -> Option<f64> {
    // New adapters mark online seconds and distinguish an unmeasured loss from zero loss.
    // Older snapshots encode an offline second as a simultaneous −100 dBm and 0 kB/s.
    let flags = slot["sampleFlags"].get(index).and_then(Value::as_u64);
    if flags.is_some_and(|bits| bits & 1 == 0 || (key == "loss" && bits & 2 == 0)) {
        return None;
    }
    let value = if latest && slot.get("on").is_some() {
        if !yes(slot, "on") {
            return None;
        }
        slot[key].as_f64()
    } else {
        if flags.is_none()
            && range(slot, "signalHistory", index) == Some(-100.)
            && range(slot, "rateHistory", index) == Some(0.)
        {
            return None;
        }
        range(slot, history, index)
    };
    value.filter(|v| v.is_finite() && if key == "rssi" { *v < 0. } else { *v >= 0. })
}

fn source_generation(unit: &Unit) -> u64 {
    unit.receiver
        .session_key
        .strip_prefix("demo/")
        .and_then(|id| id.parse().ok())
        .unwrap_or(unit.generation)
}

fn legacy_rows(unit: &Unit, now: i64, step: i64) -> DeviceHistory {
    let mut device = DeviceHistory::default();
    let mut changed = Vec::new();
    for row in arr(&unit.data, "slots") {
        let index = n(row, "slot") as usize;
        let Some(physical) = unit.receiver.slots.row_data(index) else {
            continue;
        };
        if !radio_page::same_device(row, &physical) {
            continue;
        }
        let pair = physical.pair_id.as_str();
        let len = ["lossHistory", "signalHistory", "rateHistory"]
            .map(|key| arr(row, key).len())
            .into_iter()
            .max()
            .unwrap_or(0);
        for i in 0..len {
            let last = i + 1 == len;
            let value = if last && !physical.online {
                Reading::EMPTY
            } else {
                let read = |history, key| sample(row, history, key, i, last).map(|v| v as f32);
                Reading::new(
                    read("lossHistory", "loss"),
                    read("signalHistory", "rssi"),
                    read("rateHistory", "rate"),
                )
            };
            let at = now - (len - 1 - i) as i64 * step;
            if let Some(t) = device.record(index, pair, at * 1000, value) {
                changed.push(t);
            }
        }
    }
    device.update_combined(&mut changed);
    device
}

pub(super) fn published_reading(row: &crate::SlotRow) -> Reading {
    if !row.online {
        return Reading::EMPTY;
    }
    let number = |label: &str| {
        label
            .parse::<f32>()
            .ok()
            .or_else(|| label.strip_prefix('−')?.parse::<f32>().ok().map(|n| -n))
    };
    Reading::new(number(&row.loss), number(&row.signal), number(&row.rate))
}

pub(super) fn observe_demo(
    app: &Controller,
    receivers: impl Iterator<Item = Receiver>,
    now_ms: i64,
) -> Vec<radio_history::Observation> {
    let mut observations = Vec::new();
    let receivers: Vec<_> = receivers.filter(|r| r.connected).collect();
    let mut history = app.radio_history.borrow_mut();
    let seed = history.first_observation();
    if seed && receivers.is_empty() {
        return observations;
    }
    history.advance(now_ms.div_euclid(1000));
    history.retain_devices(|id| receivers.iter().any(|r| r.serial == id));
    for receiver in receivers {
        let generation = receiver
            .session_key
            .strip_prefix("demo/")
            .and_then(|id| id.parse().ok())
            .unwrap_or(1);
        let device = history.device(receiver.serial.as_str(), generation);
        device.retain_slots(|i, pair| {
            receiver
                .slots
                .row_data(i)
                .is_some_and(|s| s.paired && s.pair_id == pair)
        });
        let mut changed = Vec::new();
        for (index, row) in receiver.slots.iter().enumerate().filter(|(_, s)| s.paired) {
            let pair = row.pair_id.as_str();
            if seed {
                let fixture = &radio_page::capture()[row.serial.as_str()];
                // The recording has 21 six-second positions on a common clock.
                for k in 0..20 {
                    let v = |key| range(fixture, key, k).map(|n| n as f32);
                    let point =
                        Reading::new(v("lossHistory"), v("signalHistory"), v("rateHistory"));
                    if point.0.iter().any(|v| v.is_finite()) {
                        changed.extend(device.record(
                            index,
                            pair,
                            now_ms - (20 - k as i64) * 6000,
                            point,
                        ));
                    }
                }
            }
            changed.extend(device.record(index, pair, now_ms, published_reading(&row)));
        }
        let changed = device.update_combined(&mut changed);
        observations.extend(radio_history::History::observations(device, receiver.serial.as_str(), &changed));
    }
    observations
}

fn plot_points(u: &Unit, app: &Controller, metric: usize) -> (Vec<Option<f64>>, Option<f64>) {
    let history = app.radio_history.borrow();
    let end = history.end();
    let step = n(&u.data, "radioStep").max(1) as usize;
    let grid = Grid::new(end, app.window, step);
    let fallback;
    let stored = history.get(&u.serial, source_generation(u));
    let device = match stored.filter(|d| d.last_second.is_some()) {
        Some(device) => device,
        None => {
            // A legacy helper has no statistics clock. Show its actual rolling
            // history, but never append the same snapshot as a fresh interval.
            fallback = if app.live {
                legacy_rows(u, end, step as i64)
            } else {
                DeviceHistory::default()
            };
            &fallback
        }
    };
    let single = (app.layout == 0 && app.radio_slot >= 0).then_some(app.radio_slot as usize);
    let slot = single.map(|i| {
        (
            i,
            u.receiver
                .slots
                .row_data(i)
                .map(|s| s.pair_id)
                .unwrap_or_default(),
        )
    });
    let mut points = device.points(&grid, metric, slot.as_ref().map(|(i, p)| (*i, p.as_str())));
    // Latest is always an individual observation, even alongside multi-minute bins.
    let clock_ms = history.clock_ms();
    let visible = u
        .receiver
        .slots
        .iter()
        .enumerate()
        .filter(|(i, s)| s.online && s.paired && single.is_none_or(|wanted| wanted == *i))
        .filter_map(|(i, physical)| {
            let current = arr(&u.data, "slots")
                .iter()
                .find(|v| n(v, "slot") == i as i64);
            if current.is_some_and(|v| {
                !radio_page::same_device(v, &physical)
                    || v["on"].as_bool() == Some(false)
                    || v["sampleFlags"]
                        .as_array()
                        .and_then(|a| a.last())
                        .and_then(Value::as_u64)
                        .is_some_and(|bits| bits & 1 == 0 || (metric == 0 && bits & 2 == 0))
            }) {
                return None;
            }
            Some((i, physical.pair_id))
        })
        .collect::<Vec<_>>();
    let aggregate = |latest| {
        let value = Reading::aggregate(visible.iter().map(|(i, pair)| {
            if latest {
                device.latest(*i, pair.as_str(), clock_ms)
            } else {
                device.at(*i, pair.as_str(), end)
            }
        }))
        .0[metric];
        value.is_finite().then_some(f64::from(value))
    };
    *points.last_mut().unwrap() = aggregate(false);
    (points, aggregate(true))
}

fn time_ticks(window: usize, axis_unit: usize) -> (&'static str, [String; 4]) {
    let (divisor, label) = match axis_unit {
        2 => (3600., "h"),
        1 => (60., "min"),
        _ => (1., "s"),
    };
    let spacing = window as f64 / (4. * divisor);
    let digits = 3.max((-spacing.log10()).ceil() as usize);
    let ticks = std::array::from_fn(|tick| {
        let magnitude = spacing * (4 - tick) as f64;
        let formatted = format!("{magnitude:.digits$}");
        format!(
            "−{} {label}",
            formatted.trim_end_matches('0').trim_end_matches('.')
        )
    });
    (label, ticks)
}

pub(super) fn lines(
    block: &mut Block,
    group: &[&Unit],
    history: &str,
    app: &Controller,
    l: &Language,
) {
    let (metric, key, unit) = match history {
        "signalHistory" => (1, "rssi", "dBm"),
        "rateHistory" => (2, "rate", "kB/s"),
        _ => (0, "loss", "%"),
    };
    let mut series = Vec::new();
    for u in group {
        let (points, current) = plot_points(u, app, metric);
        let name = if app.layout == 0 && app.radio_slot >= 0 {
            format!("{} · {} {:02}", u.label(l), l.t("Slot"), app.radio_slot)
        } else {
            u.label(l)
        };
        let color = if u.letter == "A" { 0 } else { 1 };
        series.push((name, points, color, current));
    }
    let values = series
        .iter()
        .flat_map(|(_, points, _, _)| points.iter().flatten().copied());
    let (low, high) = if key == "rssi" {
        (
            values.clone().fold(-95., f64::min).floor(),
            values.clone().fold(-35., f64::max).ceil(),
        )
    } else {
        let peak = values.clone().fold(0., f64::max);
        (
            0.,
            if key == "rate" {
                (peak / 5.).ceil().max(1.) * 5.
            } else {
                peak.ceil().max(1.)
            },
        )
    };
    block.axis = vec![
        high.to_string(),
        ((low + high) / 2.).to_string(),
        low.to_string(),
    ];
    let (label, ticks) = time_ticks(app.window, app.axis_unit);
    block.time_label = label.into();
    block.axis.extend(ticks);
    block.axis.push(l.t("Now"));
    block.chart = true;
    block.style = app.graph_style as i32;
    block.window = app.window as i32;
    block.scale = format!("{low:.0} – {high:.0} {unit}");
    if values.clone().next().is_none() {
        block.note = l.t("No samples in this period");
    }
    for (name, points, color, current) in series {
        let reading = current.map_or_else(
            || l.t("No current sample"),
            |v| format!("{} {unit}", (v * 100.).round() / 100.),
        );
        block.row(vec![reading]);
        block.lines.push((
            name,
            points
                .into_iter()
                .map(|v| v.map_or(-1., |v| ((v - low) / (high - low)).clamp(0., 1.) as f32))
                .collect(),
            color,
        ));
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    fn unit() -> Unit {
        Unit {
            serial: "B".into(),
            generation: 1,
            letter: "B".into(),
            write: false,
            receiver: Receiver {
                connected: true,
                serial: "B".into(),
                session_key: "demo/1".into(),
                slots: model(vec![crate::SlotRow {
                    online: true,
                    paired: true,
                    serial: "LHR-4F2B16C8".into(),
                    pair_id: "X".into(),
                    signal: "−60".into(),
                    rate: "3".into(),
                    loss: "0".into(),
                    ..Default::default()
                }]),
                ..Default::default()
            },
            data: json!({"radioStep":6,"now":0,"slots":[{"slot":0,"pair":"X","on":true,
                "rate":3,"loss":0,"rssi":-60,"rateHistory":[1,2,3],
                "lossHistory":[0,0,0],"signalHistory":[-60,-60,-60]}]}),
        }
    }

    #[test]
    fn simulated_session_seeds_the_recording_once_then_only_appends_observed_times() {
        let mut app = Controller::new();
        app.units.push(unit());
        for ms in [0, 15_000_000] {
            observe_demo(&app, app.units.iter().map(|u| u.receiver.clone()), ms);
        }
        let history = app.radio_history.borrow();
        let device = history.get("B", 1).unwrap();
        assert_eq!(device.at(0, "X", -120).0[2], 10.1);
        assert!(
            device.at(0, "X", 14_994).0[2].is_nan(),
            "No replay behind the fresh reading"
        );
        assert_eq!(device.at(0, "X", 15_000).0[2], 3.);
        drop(history);
        app.window = 86_400;
        let (values, _) = plot_points(&app.units[0], &app, 2);
        assert!(values[..150].iter().all(Option::is_none));
        assert_eq!(values.last(), Some(&Some(3.)));
    }

    #[test]
    fn demo_publications_collect_thirty_seconds_before_a_radio_page_exists() {
        let app = Controller::new();
        let mut source = crate::demo::Demo::new();
        let receiver = source.receivers.row_data(1).unwrap();
        let pair = receiver.slots.row_data(0).unwrap().pair_id;
        let generation = receiver
            .session_key
            .strip_prefix("demo/")
            .unwrap()
            .parse()
            .unwrap();
        let mut rates = Vec::new();
        for second in 0..=30 {
            if second > 0 {
                source.advance();
            }
            let current = receiver.slots.row_data(0).unwrap();
            rates.push(current.rate.parse::<f32>().unwrap());
            observe_demo(&app, source.receivers.iter(), second * 1000);
        }
        assert!(app.units.is_empty(), "The tuning view was never opened");
        assert!(rates.windows(2).any(|w| w[0] != w[1]));
        let history = app.radio_history.borrow();
        let device = history.get(&receiver.serial, generation).unwrap();
        for (second, rate) in rates.into_iter().enumerate() {
            assert_eq!(device.at(0, &pair, second as i64).0[2], rate);
        }
        assert!(device.at(0, &pair, -119).0[2].is_nan());
    }

    #[test]
    fn tick_labels_stay_distinct_for_short_windows_in_hours() {
        assert_eq!(
            time_ticks(5, 2).1,
            ["−0.0014 h", "−0.001 h", "−0.0007 h", "−0.0003 h"]
        );
        for unit in 0..=2 {
            for sec in [
                1, 2, 3, 4, 5, 6, 12, 14, 15, 16, 30, 120, 599, 3600, 86399, 86400,
            ] {
                let ticks = time_ticks(sec, unit).1;
                let values = ticks.map(|s| {
                    s.strip_prefix('−')
                        .unwrap()
                        .split_once(' ')
                        .unwrap()
                        .0
                        .parse::<f64>()
                        .unwrap()
                });
                assert!(
                    values.windows(2).all(|w| w[0] > w[1]) && values[3] > 0.,
                    "{sec} / {unit}"
                );
            }
        }
    }

    #[test]
    fn legend_uses_fresh_individual_timestamps_across_a_second_boundary() {
        let mut app = Controller::new();
        app.live = true;
        let mut a = unit();
        a.serial = "A".into();
        let b = unit();
        let observe = |clock, stamp, rate: Option<f64>| {
            let receiver = |serial, stamp, rate| {
                json!({"serial":serial,"generation":1,"ready":true,"error":"",
                "slots":[{"online":true,"paired":true,"pair":"X","radio":{"at_ms":stamp,"rate":rate}}]})
            };
            let frame = json!({"schema":1,"radio_clock_ms":clock,"driver":"live",
                "maintenance":{"installed":"openhouse","path":"","version":"","processes":[],"error":""},
                "receivers":[receiver("A",stamp,rate),receiver("B",2000,Some(7.))]});
            let batch =
                pbh_native_reader::Batch::decode(&serde_json::to_vec(&frame).unwrap()).unwrap();
            app.radio_history.borrow_mut().observe(&batch);
        };
        observe(2005, 1990, Some(3.));
        let (a_points, a_current) = plot_points(&a, &app, 2);
        assert_eq!(a_points.last(), Some(&None));
        assert_eq!(a_current, Some(3.));
        assert_eq!(plot_points(&b, &app, 2).1, Some(7.));
        observe(2010, 2005, None);
        assert_eq!(
            plot_points(&a, &app, 2).1,
            None,
            "An explicit failure clears the current value"
        );
        observe(4005, 2005, None);
        assert_eq!(
            plot_points(&b, &app, 2).1,
            None,
            "An old observation expires"
        );
    }

    #[test]
    fn an_untimestamped_legacy_snapshot_still_displays_its_original_short_window() {
        let mut app = Controller::new();
        let mut unit = unit();
        unit.data.as_object_mut().unwrap().remove("radioStep");
        app.live = true;
        app.window = 5;
        assert_eq!(
            plot_points(&unit, &app, 2).0,
            [None, None, None, Some(1.), Some(2.), Some(3.)]
        );
        app.window = 86_400;
        let (points, _) = plot_points(&unit, &app, 2);
        assert!(points[..350].iter().all(Option::is_none));
        assert!(app.radio_history.borrow().get("B", 1).is_none());
    }

    #[test]
    fn sample_flags_keep_weak_idle_signal_and_exclude_unmeasured_loss() {
        let slot = json!({
            "lossHistory":[0,0,2], "rateHistory":[0,0,3], "signalHistory":[-100,-100,-61],
            "sampleFlags":[0,1,3], "on":false, "rate":3
        });
        assert_eq!(sample(&slot, "rateHistory", "rate", 0, false), None);
        assert_eq!(
            sample(&slot, "signalHistory", "rssi", 1, false),
            Some(-100.)
        );
        assert_eq!(sample(&slot, "lossHistory", "loss", 1, false), None);
        assert_eq!(sample(&slot, "rateHistory", "rate", 1, false), Some(0.));
        assert_eq!(sample(&slot, "lossHistory", "loss", 2, false), Some(2.));
        assert_eq!(sample(&slot, "rateHistory", "rate", 2, true), None);
    }

    #[test]
    fn old_snapshots_leave_offline_placeholders_blank_on_all_metrics() {
        let slot = json!({"signalHistory":[-60,-100], "rateHistory":[5,0], "lossHistory":[4,0]});
        for (history, key) in [
            ("signalHistory", "rssi"),
            ("rateHistory", "rate"),
            ("lossHistory", "loss"),
        ] {
            assert!(sample(&slot, history, key, 0, false).is_some());
            assert_eq!(sample(&slot, history, key, 1, false), None);
        }
    }
}
