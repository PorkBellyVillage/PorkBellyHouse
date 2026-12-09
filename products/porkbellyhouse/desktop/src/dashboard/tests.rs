use super::*;
use crate::{appearance, native_test::TestDisplay};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::WindowEvent;
use slint::{LogicalPosition, PhysicalSize};
use std::cell::Cell;
use std::fs;

#[test]
fn normal_reader_frames_archive_fresh_receiver_aggregates_only() {
    use crate::tuning::radio_history::History;
    use pbh_native_reader::Batch;
    let mut history = History::default();
    let payload = serde_json::json!({"schema":1,"radio_clock_ms":10100,"driver":"live",
        "maintenance":{"installed":"openhouse","path":"","version":"","processes":[],"error":""},
        "receivers":[{"serial":"USB-LIVE","generation":1,"ready":true,"error":"","slots":[
            {"online":true,"paired":true,"pair":"p1","radio":{"at_ms":10000,"loss":0.0,"signal":-71.0,"rate":3.0}},
            {"online":true,"paired":true,"pair":"p2","radio":{"at_ms":10000,"loss":2.0,"signal":-64.0,"rate":5.0}}]}]});
    let batch = Batch::decode(&serde_json::to_vec(&payload).unwrap()).unwrap();
    let first = history.observe(&batch);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].values, [Some(1.), Some(-71.), Some(8.)]);
    assert!(history.observe(&batch).is_empty());
    let rec = Recorder::default();
    rec.ingest(true, 10100, first);
    let data = rec.0.borrow();
    let s = &data.history.0[&(true, "USB-LIVE".into())];
    let end = Utc::now().timestamp();
    assert_eq!(s.stats(end - 3, end + 1).count, [1; 3]);
    assert!(!data.history.0.contains_key(&(false, "USB-LIVE".into())));
}

#[test]
fn full_day_keeps_a_one_second_spike_and_distinguishes_zero_from_missing() {
    let now = Utc::now().timestamp();
    let mut a = Archive::default();
    for t in now - DAY..=now {
        if t == now - 60 {
            continue;
        }
        a.put(
            true,
            &Observation::new(
                "USB-A",
                t,
                [if t == now - 1801 { 13. } else { 0. }, -76., 1.2],
            ),
        );
    }
    let series = a.0.remove(&(true, "USB-A".into())).unwrap();
    let palette = appearance::themes().remove(0);
    let frame = Frame::new(
        now - DAY,
        now,
        vec![Device {
            id: "USB-A".into(),
            name: "A".into(),
            color: palette.one,
            data: series,
        }],
        false,
        false,
        palette,
        Language::English,
        true,
    );
    assert_eq!(frame.summary[0].count[0], DAY as u32);
    assert_eq!(frame.summary[0].peak_at, Some(now - 1801));
    let line = &frame.charts[0].traces[0];
    assert!(line.mean.len() <= 360 && line.peak.iter().copied().fold(0., f32::max) > 0.6);
    assert!(line.mean.iter().copied().fold(0., f32::max) < 0.02);
    assert!(frame.devices[0].data.point(now - 60).is_none());
    assert_eq!(frame.devices[0].data.point(now).unwrap()[0], Some(0.));
    let stamp = |t| time(t, "%Y-%m-%d %H:%M:%S");
    assert_eq!(
        plot::parse_interval(&stamp(now - DAY), &stamp(now), now),
        Some((now - DAY, now))
    );
    assert!(plot::parse_interval(&stamp(now - DAY - 1), &stamp(now), now).is_none());
}
#[test]
fn reopened_workbench_links_cursor_and_exports_only_frozen_selection() {
    let now = Utc::now().timestamp();
    let dir = std::env::temp_dir().join(format!(
        "pbh-link-board-{}-{}",
        std::process::id(),
        Utc::now().timestamp_micros()
    ));
    let review = std::env::var_os("PBH_LINK_REVIEW").map(std::path::PathBuf::from);
    let prefs = dir.join("appearance.json");
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(Duration::from_secs(2)));
    slint::platform::set_platform(Box::new(TestDisplay {
        surface: surface.clone(),
        time: clock.clone(),
    }))
    .unwrap();
    let key = "748DC681";
    let other = "9C2F40A7";
    let config = |ui: &Workbench| {
        ui.set_themes(model(appearance::themes()));
        ui.set_version(env!("PBH_DRIVER_VERSION").into());
        Language::SimplifiedChinese.apply(ui).unwrap();
        ui.set_receivers(crate::demo::Demo::new().receivers.clone().into());
        ui.set_motion(false);
    };
    {
        let ui = Workbench::new().unwrap();
        config(&ui);
        let session = wire_with_picker(&ui, Some(&prefs), |_, _| Ok(None));
        let recorder = session.recorder();
        let mut rows = Vec::new();
        for t in 0..=898 {
            let at = now - 899 + t;
            if !(305..350).contains(&t) {
                rows.push(Observation::new(
                    key,
                    at,
                    [
                        if t == 650 {
                            5.7
                        } else {
                            0.4 + ((t as f32 / 30.).sin() + 1.) * 0.55
                        },
                        -60. + (t as f32 / 14.).sin() * 3.,
                        18. + (t as f32 / 31.).cos() * 2.,
                    ],
                ));
            }
            rows.push(Observation::new(
                other,
                at,
                [
                    0.1 + ((t as f32 / 37.).sin() + 1.) * 0.19,
                    -71. + (t as f32 / 21.).sin() * 6.,
                    8. + (t as f32 / 42.).cos() * 1.5,
                ],
            ));
        }
        recorder.ingest(false, Utc::now().timestamp_millis(), rows);
        recorder.ingest(
            true,
            Utc::now().timestamp_millis(),
            vec![Observation::new("REAL-ONLY", now - 4, [99., -99., 99.])],
        );
    }
    let ui = Workbench::new().unwrap();
    config(&ui);
    let output = dir.clone();
    let session = wire_with_picker(&ui, Some(&prefs), move |_, ext| {
        Ok(Some(output.join(format!("selection.{ext}"))))
    });
    ui.show().unwrap();
    surface.set_size(PhysicalSize::new(1250, 870));
    ui.invoke_navigate("board".into());
    let board = ui.global::<LinkBoard>();
    let tick = || {
        clock.set(clock.get() + Duration::from_millis(500));
        slint::platform::update_timers_and_animations();
    };
    for _ in 0..120 {
        tick();
        if board.get_rows().iter().any(|r| r.maximum == "5.70%") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        board
            .get_rows()
            .iter()
            .any(|r| r.serial == key && r.maximum == "5.70%"),
        "reopened view restores peak"
    );
    assert!(board.get_rows().iter().all(|r| r.serial != "REAL-ONLY"));
    let picture = |filename: &str| {
        if let Some(dir) = &review {
            fs::create_dir_all(dir).unwrap();
            let pix = ui.window().take_snapshot().unwrap();
            let mut out = format!("P6\n{} {}\n255\n", pix.width(), pix.height()).into_bytes();
            for p in pix.as_slice() {
                out.extend([p.r, p.g, p.b]);
            }
            fs::write(dir.join(filename), out).unwrap();
        }
    };
    picture("dashboard-before-input.ppm");
    // At both native and fractional DPI, the header controls, view choices and chart share an edge.
    for scale in [1.0, 1.5] {
        surface.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        surface.set_size(PhysicalSize::new(
            (1250. * scale) as u32,
            (870. * scale) as u32,
        ));
        tick();
        let image = ui.window().take_snapshot().unwrap();
        let width = image.width() as usize;
        let right_edge = |logical_y: f32| {
            let y = (logical_y * scale) as usize;
            let row = &image.as_slice()[y * width..(y + 1) * width];
            row.iter().rposition(|p| p != &row[width - 1]).unwrap()
        };
        let chart_edge = right_edge(310.);
        for y in [29., 104., 162.] {
            assert!(
                right_edge(y).abs_diff(chart_edge) <= 1,
                "board alignment at y={y}, scale={scale}"
            );
        }
        if scale == 1.5 {
            picture("dashboard-150.ppm");
        }
    }
    surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
    surface.set_size(PhysicalSize::new(1250, 870));
    tick();
    // Both panels receive the same cursor, including the primary chart's pointer in the native window.
    ui.window().take_snapshot().unwrap();
    surface.dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(670., 333.),
    });
    assert!(board.get_cursor() >= 0.);
    assert_eq!(board.get_values().row_count(), 3);
    assert!(board.get_values().iter().all(|v| !v.is_empty()));
    picture("dashboard-day.ppm");
    ui.set_theme_index(1);
    board.invoke_act("refresh".into());
    tick();
    picture("dashboard-night.ppm");
    board.invoke_act("separate".into());
    assert_eq!(board.get_losses().row_count(), 2);
    board.invoke_act(format!("peak/{key}").into());
    assert_eq!(
        board.get_cursor_time().as_str(),
        time(now - 249, "%H:%M:%S")
    );
    board.invoke_act(format!("solo/{key}").into());
    let (a, b) = (now - 299, now - 199);
    let stamp = |s| time(s, "%Y-%m-%d %H:%M:%S").into();
    board.invoke_custom(stamp(a), stamp(b));
    assert_eq!(board.get_rows().row_count(), 1);
    board.invoke_act("csv".into());
    board.invoke_act("all".into());
    board.invoke_act("range/21600".into());
    for _ in 0..100 {
        tick();
        if !board.get_exporting() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let csv = fs::read_to_string(dir.join("selection.csv")).unwrap();
    assert_eq!(csv.lines().count(), 102);
    assert!(csv
        .lines()
        .nth(1)
        .unwrap()
        .starts_with(&time(a, "%Y-%m-%dT%H:%M:%S%:z")));
    assert!(csv
        .lines()
        .last()
        .unwrap()
        .starts_with(&time(b, "%Y-%m-%dT%H:%M:%S%:z")));
    assert!(csv.contains(key) && !csv.contains(other) && !csv.contains("REAL-ONLY"));
    board.invoke_act(format!("solo/{key}").into());
    board.invoke_custom(stamp(a), stamp(b));
    let palette = appearance::themes().remove(1);
    let device = Device {
        id: key.into(),
        name: board.get_rows().row_data(0).unwrap().name.to_string(),
        color: palette.one,
        data: session.recorder().0.borrow().history.0[&(false, key.into())].clone(),
    };
    let expected = Frame::new(
        a,
        b,
        vec![device],
        true,
        false,
        palette,
        Language::SimplifiedChinese,
        false,
    );
    board.invoke_act("png".into());
    board.invoke_act("all".into());
    for _ in 0..500 {
        tick();
        if !board.get_exporting() {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    let bytes = fs::read(dir.join("selection.png")).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(
        bytes,
        export::png(&expected).unwrap(),
        "PNG uses the chosen receiver and historical interval even after changing the view"
    );
    if let Some(r) = &review {
        fs::write(r.join("selection.png"), bytes).unwrap();
    }
    surface.set_size(PhysicalSize::new(680, 760));
    board.invoke_act("refresh".into());
    tick();
    picture("dashboard-narrow.ppm");
    if review.is_some() {
        Language::English.apply(&ui).unwrap();
        surface.set_size(PhysicalSize::new(650, 760));
        board.invoke_act("refresh".into());
        tick();
        picture("dashboard-wrapped.ppm");
    }
    ui.hide().unwrap();
    drop(session);
    drop(ui);
    fs::remove_dir_all(dir).unwrap();
}
