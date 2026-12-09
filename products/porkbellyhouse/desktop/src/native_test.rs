use super::*;
use slint::platform::{
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    Platform, WindowAdapter, WindowEvent,
};
use slint::{LogicalPosition, Model, PhysicalSize};
use std::cell::Cell;

pub(super) struct TestDisplay {
    pub(super) surface: Rc<MinimalSoftwareWindow>,
    pub(super) time: Rc<Cell<Duration>>,
}
impl Platform for TestDisplay {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.surface.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.time.get()
    }
}

fn save_native_frame(name: &str, pixels: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) {
    if std::env::var_os("PBH_STAGE5_FRAMES").is_some() && !name.starts_with("stage5-") { return; }
    if let Some(dir) = std::env::var_os("PBH_REVIEW_DIR") {
        use std::io::Write;
        let path = std::path::PathBuf::from(dir).join(format!("{name}.ppm"));
        let mut file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
        writeln!(file, "P6\n{} {}\n255", pixels.width(), pixels.height()).unwrap();
        for px in pixels.as_slice() {
            file.write_all(&[px.r, px.g, px.b]).unwrap();
        }
    }
}

#[test]
fn release_handoffs_use_the_existing_window_and_keep_the_firmware_target() {
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(Duration::from_secs(1)));
    slint::platform::set_platform(Box::new(TestDisplay { surface: surface.clone(), time: clock.clone() })).unwrap();
    let session = WorkbenchSession::with_motion_preference(None, || true).unwrap();
    let ui = &session.ui;
    ui.show().unwrap();
    surface.set_size(PhysicalSize::new(1250, 870));
    for (request, page) in [("page/maintenance", "maintenance"), ("page/repair", "repair"), ("page/uninstall", "uninstall"),
                            ("openhouse://update-dongles/?device=LHR-017", "queue"), ("page/log", "log"), ("page/settings", "settings")] {
        open_request(ui, launch::Request::decode(request).unwrap());
        assert_eq!(ui.get_route().as_str(), page);
        if page == "queue" {assert_eq!(ui.get_queue_target().as_str(), "LHR-017");}
    }
    let updates = ui.global::<ProductUpdate>();
    let (_timer, restart) = release_ui::wire(ui);
    updates.set_phase("ready".into());
    ui.set_workspace_busy(true);
    updates.invoke_act();
    assert!(!restart.get());
    ui.set_workspace_busy(false);
    updates.set_phase("current".into());
    clock.set(clock.get() + Duration::from_secs(1));
    slint::platform::update_timers_and_animations();
    save_native_frame("stage6-settings", &ui.window().take_snapshot().unwrap());
}

#[test]
fn channel_controls_open_scans_and_restore_the_same_policy_draft() {
    use slint::platform::PointerEventButton;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(Duration::from_secs(1)));
    slint::platform::set_platform(Box::new(TestDisplay {
        surface: surface.clone(), time: clock.clone(),
    })).unwrap();
    let session = WorkbenchSession::with_motion_preference(None, || false).unwrap();
    let ui = &session.ui;
    let channel = ui.global::<ChannelData>();
    let frame = |ms| {
        clock.set(clock.get() + Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
        ui.window().take_snapshot().unwrap()
    };
    let press = |x, y| {
        let position = LogicalPosition::new(x, y);
        surface.dispatch_event(WindowEvent::PointerMoved { position });
        surface.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
        surface.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        frame(1);
    };
    let tab = |n| ui.invoke_tool_action(serde_json::json!(["tab", "", n]).to_string().into());
    let unit = |i| channel.get_units().row_data(i).unwrap();
    ui.invoke_set_scenario(0);
    ui.show().unwrap();
    surface.set_size(PhysicalSize::new(1250, 870));
    ui.invoke_navigate("channels".into());
    tab("2");
    frame(1);
    save_native_frame("channel-controls-visible", &frame(300));
    press(410., 340.);
    assert!(unit(0).diag_live && !unit(1).diag_live, "direct continuous scan targets receiver A");
    let notice_offset = || if channel.get_operation_notice().is_empty() { 0. } else { 36. };
    frame(260);
    press(1035., 220. + notice_offset());
    assert!(!unit(0).diag_live && !unit(1).diag_live, "stop all continuous scans");
    frame(260);
    press(1035., 220. + notice_offset());
    assert!(unit(0).diag_live && unit(1).diag_live, "start both from the toolbar");
    frame(260);
    press(1035., 220. + notice_offset());
    assert!(!unit(0).diag_live && !unit(1).diag_live);
    tab("0");
    frame(1);
    frame(260);
    press(403., 313.);
    assert!(channel.get_editing() && channel.get_dirty() && unit(0).desired_tuning);
    assert!(!unit(0).active_tuning && !unit(1).desired_tuning);
    frame(260);
    press(530., 317.);
    assert!(!unit(0).desired_tuning && !channel.get_dirty());
    press(530., 317.);
    assert!(unit(0).desired_tuning && channel.get_dirty());
    press(393., 166.);
    assert_eq!(channel.get_tab(), 2, "scan tab at its left-aligned prototype position");
    let first = frame(1);
    let middle = frame(55);
    let last = frame(220);
    save_native_frame("channel-tab-start", &first);
    save_native_frame("channel-tab-middle", &middle);
    save_native_frame("channel-draft-banner", &last);
    let section_pixel = |image: &slint::SharedPixelBuffer<slint::Rgba8Pixel>| {
        image.as_slice()[230 * image.width() as usize + 680]
    };
    assert_ne!(section_pixel(&first), section_pixel(&middle));
    assert_ne!(section_pixel(&middle), section_pixel(&last));
    for destination in ["1", "3", "4", "2"] {
        tab(destination);
        frame(1);
        frame(260);
        press(1165., 232.);
        assert_eq!(channel.get_tab(), 0);
        assert!(channel.get_dirty() && unit(0).desired_tuning);
    }
    tab("2");
    frame(1);
    frame(55);
    ui.invoke_set_motion(false);
    assert_eq!(section_pixel(&frame(1)), section_pixel(&last));
    ui.invoke_set_motion(true);
    assert_eq!(section_pixel(&frame(1)), section_pixel(&last));
    ui.invoke_set_motion(false);
    press(1165., 232.);
    assert_eq!(channel.get_tab(), 0);
    assert!(channel.get_editing() && channel.get_dirty() && unit(0).desired_tuning);
    press(393., 166.);
    assert_eq!(channel.get_tab(), 2);
    assert_eq!(section_pixel(&frame(1)), section_pixel(&frame(260)));
    press(1165., 232.);
    frame(260);
    press(1175., 234.);
    assert!(unit(0).active_tuning && !unit(1).active_tuning && !channel.get_dirty());
    ui.invoke_choose_language(1);
    tab("2");
    surface.set_size(PhysicalSize::new(650, 760));
    frame(1);
    save_native_frame("channel-controls-narrow-en", &frame(260));
    surface.set_size(PhysicalSize::new(1250, 870));
    ui.invoke_choose_language(0);
    tab("0");
    // Measure the straight part of each header through both edges at native pixel scale.
    for (route, top, height) in [("channels", 206., 58.), ("radio", 142., 46.)] {
        ui.invoke_navigate(route.into());
        for theme in [0, 1] {
            ui.invoke_choose_theme(theme);
            for scale in [1., 1.25, 1.5, 2.] {
                surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
                surface.set_size(PhysicalSize::new((1250. * scale) as u32, (870. * scale) as u32));
                frame(1);
                let image = frame(300);
                let x = (620. * scale) as usize;
                let col = |y: usize| image.as_slice()[y * image.width() as usize + x];
                let top = (top * scale).round() as usize;
                let end = (height * scale).round() as usize + top;
                let header = col(top + 12);
                let body = col(end + 2);
                assert_ne!(header, body, "{route} distinct header, theme {theme}, scale {scale}");
                assert!((top+2..top+10).all(|y| col(y) == header), "{route} header has an inner seam at {scale}");
                assert!((end-4..end+2).filter(|&y| col(y) != body && col(y) != header).count() <= 1,
                    "{route} doubled header separator at {scale}");
                if scale == 1.5 {
                    save_native_frame(&format!("channel-controls-{route}-theme{theme}-150"), &image);
                }
            }
        }
    }

}

#[test]
fn tuning_help_and_receiver_controls_in_native_window() {
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(Duration::from_secs(1)));
    slint::platform::set_platform(Box::new(TestDisplay {
        surface: surface.clone(),
        time: clock.clone(),
    }))
    .unwrap();
    let session = WorkbenchSession::with_motion_preference(None, || false).unwrap();
    let ui = &session.ui;
    ui.show().unwrap();
    surface.set_size(PhysicalSize::new(1250, 870));
    ui.invoke_set_scenario(0);
    ui.invoke_choose_language(0);
    let run = |op: &str, serial: &str, value: &str| {
        ui.invoke_tool_action(serde_json::json!([op, serial, value]).to_string().into());
    };
    let frame = |ms| {
        clock.set(clock.get() + Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
        ui.window().take_snapshot().unwrap()
    };
    let capture = |name| {
        frame(1);
        save_native_frame(name, &frame(260));
    };
    ui.invoke_navigate("channels".into());
    run("tab", "", "0");
    let channel = ui.global::<ChannelData>();
    let first = || channel.get_units().row_data(0).unwrap();
    let serial = first().serial;
    capture("policy-help-trigger");
    let click = |x, y| {
        let position = LogicalPosition::new(x, y);
        let button = slint::platform::PointerEventButton::Left;
        surface.dispatch_event(WindowEvent::PointerMoved { position });
        surface.dispatch_event(WindowEvent::PointerPressed { position, button });
        surface.dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    click(468., 313.);
    assert_eq!(ui.get_overlay(), "tuning-help");
    assert_eq!(channel.get_help_owner().as_str(), format!("view/{serial}"));
    capture("tuning-help-day");
    let escape = slint::SharedString::from(slint::platform::Key::Escape);
    surface.dispatch_event(WindowEvent::KeyPressed {
        text: escape.clone(),
    });
    surface.dispatch_event(WindowEvent::KeyReleased { text: escape });
    assert_eq!(ui.get_overlay(), "");
    assert!(!channel.get_editing() && !channel.get_dirty());
    frame(260);
    let enter = slint::SharedString::from(slint::platform::Key::Return);
    surface.dispatch_event(WindowEvent::KeyPressed {
        text: enter.clone(),
    });
    surface.dispatch_event(WindowEvent::KeyReleased { text: enter });
    assert_eq!(
        ui.get_overlay(),
        "tuning-help",
        "closing returns keyboard focus to the help button"
    );
    ui.invoke_close_layer();
    frame(260);
    click(403., 313.);
    assert!(channel.get_dirty() && first().desired_tuning);
    run("tuning-help", "", "");
    ui.invoke_choose_theme(1);
    ui.invoke_choose_language(1);
    surface.set_size(PhysicalSize::new(720, 520));
    capture("tuning-help-night-en");
    ui.invoke_close_layer();
    assert!(channel.get_dirty() && first().desired_tuning);
    ui.invoke_choose_theme(0);
    ui.invoke_choose_language(0);
    surface.set_size(PhysicalSize::new(1250, 870));
    frame(260);
    click(1175., 234.);
    assert!(first().active_tuning);
    run("toggle-modes", &serial, "");
    assert!(first().history_open && first().auto_history.row_count() == 0);
    capture("tuning-history-empty");
    let mut example = first();
    let zh = language::Language::SimplifiedChinese;
    example.auto_history = Rc::new(slint::VecModel::from(vec![
        AdjustmentEntry {
            frequency: 2444,
            reason: zh.text("Restore · clear RF samples").into(),
            allocation: "15 → 16".into(),
            readings: "信道占用率 12%   ·   当前丢包率 —".into(),
            restoring: true,
        },
        AdjustmentEntry {
            frequency: 2444,
            reason: zh.text("Avoid · persistent RF congestion").into(),
            allocation: "16 → 15".into(),
            readings: "信道占用率 76%   ·   当前丢包率 18%".into(),
            restoring: false,
        },
    ]))
    .into();
    channel.get_units().set_row_data(0, example);
    frame(1);
    save_native_frame("tuning-history-records", &frame(230));
    run("toggle-modes", &serial, "");
    assert!(!first().history_open);
    ui.invoke_navigate("radio".into());
    run("metric", "", "2");
    run("radio-layout", "", "2");
    capture("rf-trends-selected");
    // Sample straight edges, clear of the label and corner AA. Both edges of
    // the selected tab must keep their position throughout press and release.
    for (x, top, bottom) in [(392, 484, 519), (1180, 437, 472)] {
        let at = |im: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, y| {
            im.as_slice()[y * im.width() as usize + x]
        };
        let position = LogicalPosition::new(x as f32, (top + 12) as f32);
        let button = slint::platform::PointerEventButton::Left;
        surface.dispatch_event(WindowEvent::PointerMoved { position });
        let resting = frame(200);
        let ink = at(&resting, top);
        surface.dispatch_event(WindowEvent::PointerPressed { position, button });
        let pressed = frame(80);
        surface.dispatch_event(WindowEvent::PointerReleased { position, button });
        let released = frame(90);
        for im in [&resting, &pressed, &released] {
            assert_eq!(at(im, top), ink);
            assert_eq!(at(im, bottom), ink);
            for y in [top - 1, top + 1, bottom - 1, bottom + 1] {
                assert_ne!(at(im, y), ink);
            }
        }
    }
    ui.invoke_navigate("timing".into());
    crate::tuning::timing_review(ui);
    run("tm-edit", &serial, "");
    capture("timing-mode-choices");
    ui.invoke_navigate("repeater".into());
    let repeater = ui.global::<RepeaterView>();
    assert_eq!(repeater.get_ports().row_count(), 2);
    capture("repeater-day");
    run("rp-fold", "port", "0");
    assert!(repeater.get_ports().row_data(0).unwrap().expanded);
    run("rp-fold", "averages", "");
    assert!(repeater.get_averages());
    capture("repeater-expanded");
    ui.invoke_choose_language(1);
    ui.invoke_choose_theme(1);
    surface.set_size(PhysicalSize::new(720, 680));
    capture("repeater-compact-en");
    assert_eq!(repeater.get_scene_title(), "Manual link · USB");
}

#[test]
fn disclosures_paint_intermediate_frames_and_preserve_collapsed_results() {
    type Frame = slint::SharedPixelBuffer<slint::Rgba8Pixel>;
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let time = Rc::new(Cell::new(Duration::from_secs(1)));
    slint::platform::set_platform(Box::new(TestDisplay {
        surface: surface.clone(), time: time.clone(),
    })).unwrap();
    let session = WorkbenchSession::with_motion_preference(None, || false).unwrap();
    let ui = &session.ui;
    ui.show().unwrap();
    surface.set_size(PhysicalSize::new(1250, 1720));
    ui.invoke_set_scenario(0);
    // Keep telemetry constant to measure disclosure frames rather than new samples.
    session._readings.stop();
    session._tools.stop();
    session._live_updates.stop();
    let frame = |ms| {
        time.set(time.get() + Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
        ui.window().take_snapshot().unwrap()
    };
    let run = |op: &str, serial: &str, arg: &str| {
        ui.invoke_tool_action(serde_json::json!([op, serial, arg]).to_string().into());
    };
    let click = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        let button = slint::platform::PointerEventButton::Left;
        surface.dispatch_event(WindowEvent::PointerMoved { position });
        surface.dispatch_event(WindowEvent::PointerPressed { position, button });
        surface.dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    let difference = |a: &Frame, b: &Frame, top: usize, bottom: usize| {
        (top..bottom).step_by(2).map(|y| {
            (205..1210).step_by(3).filter(|x| {
                let i = y * a.width() as usize + x;
                let (p, q) = (a.as_slice()[i], b.as_slice()[i]);
                p.r.abs_diff(q.r).max(p.g.abs_diff(q.g)).max(p.b.abs_diff(q.b)) > 5
            }).count()
        }).sum::<usize>()
    };
    let check = |name: &str, toggle: &dyn Fn(), top, bottom| {
        frame(1);
        let closed = frame(300);
        toggle();
        frame(1);
        let opening = frame(40);
        let opened = frame(240);
        toggle();
        frame(1);
        let closing = frame(33);
        let returned = frame(240);
        for (stage, image) in [("closed", &closed), ("opening", &opening), ("open", &opened), ("closing", &closing)] {
            save_native_frame(&format!("{name}-{stage}"), image);
        }
        let change = |a, b| difference(a, b, top, bottom);
        for (stage, image) in [("opening", &opening), ("closing", &closing)] {
            assert!(change(&closed, image) > 50 && change(&opened, image) > 50,
                "{name} {stage} distances to endpoints: {} / {}", change(&closed, image), change(&opened, image));
        }
        assert!(change(&closed, &returned) < change(&closed, &opened) / 5,
            "{name} should return to the same layout");
    };
    ui.invoke_navigate("channels".into());
    run("tab", "", "0");
    check("channel-hop", &|| run("toggle-loss", "", ""), 800, 1660);

    // Check the colored inner heading right up to the card edge at normal and fractional DPI.
    run("toggle-loss", "", "");
    frame(1);
    for scale in [1.0_f32, 1.5] {
        surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        surface.set_size(PhysicalSize::new((1250. * scale) as u32, (1720. * scale) as u32));
        let image = frame(300);
        let px = |x, y| image.as_slice()[y * image.width() as usize + x];
        let scaled = |v: f32| (v * scale).round() as usize;
        let x = scaled(580.);
        let panel = px(x, scaled(930.));
        let outside = px(scaled(178.), scaled(966.));
        let y = (scaled(940.)..scaled(1030.)).find(|&y| {
            px(x, y) != panel && px(x, y) != outside && px(x, y) == px(x, y + scaled(9.))
        }).expect("per-hop header background");
        let fill = px(x, y);
        let start = (scaled(178.)..scaled(200.)).find(|&left| px(left, y + 3) != outside).unwrap();
        assert_eq!(px(start + 1, y + 3), fill, "white seam inside per-hop frame at {scale}×");
        let line = (y + 10..y + scaled(60.)).find(|&row| px(x, row) != fill).unwrap();
        assert_eq!(px(x, line + 1), panel, "per-hop separator wider than one physical pixel at {scale}×");
    }
    surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1. });
    surface.set_size(PhysicalSize::new(1250, 1720));
    run("toggle-loss", "", "");
    let channel = ui.global::<ChannelData>();
    check("channel-policy-edit", &|| run(if channel.get_editing() { "cancel" } else { "edit" }, "", ""), 215, 850);
    run("tab", "", "3");
    let diagnostic = || channel.get_units().row_data(0).unwrap();
    let choose_type = || {
        let unit = diagnostic();
        let index = usize::from(unit.diag_modes.row_data(0).unwrap().selected);
        ui.invoke_tool_action(unit.diag_modes.row_data(index).unwrap().action);
    };
    check("diagnostic-mode", &choose_type, 258, 435);
    let command = diagnostic().diag_action.action;
    ui.invoke_tool_action(command);
    assert!(diagnostic().diag_live);
    frame(1);
    let starting = frame(40);
    let running = frame(240);
    assert!(difference(&starting, &running, 258, 950) > 50);
    ui.invoke_tool_action(diagnostic().diag_action.action);
    assert!(!diagnostic().diag_live);

    // Use the ordinary result section with deterministic rows and its real header button.
    run("tab", "", "1");
    let rows = ["A", "B"].map(|serial| ToolRow {
        cells: Rc::new(VecModel::from(vec![serial.into(), "RF scan".into()])).into(),
        ..Default::default()
    });
    let display = || ui.set_tool_feedback(Rc::new(VecModel::from(vec![ToolBlock {
        kind: "result".into(), title: "Operation results".into(),
        rows: Rc::new(VecModel::from(Vec::from(rows.clone()))).into(), ..Default::default()
    }])).into());
    frame(1);
    let empty = frame(300);
    display();
    frame(1);
    let loaded = frame(300);
    let result_top = (200..1630).find(|y| {
        let i = y * loaded.width() as usize + 735;
        empty.as_slice()[i] != loaded.as_slice()[i]
    }).expect("result panel visible below the comparison");
    click(1172., result_top as f32 + 30.);
    check("channel-results", &|| click(1172., result_top as f32 + 30.), result_top, 1660);
    assert_eq!(ui.get_tool_feedback().row_data(0).unwrap().rows.row_count(), 2);
    ui.set_tool_feedback(Default::default());
    frame(1);
    frame(200);

    ui.invoke_navigate("timing".into());
    let serial = ui.global::<TimingSurface>().get_cards().row_data(0).unwrap().serial;
    let card = || ui.global::<TimingSurface>().get_cards().row_data(0).unwrap();
    check("timing-editor", &|| run(if card().editing { "tm-cancel" } else { "tm-edit" }, &serial, ""), 210, 510);
    check("timing-comparison", &|| run("tm-stats", &serial, ""), 615, 1540);
    ui.invoke_navigate("repeater".into());
    ui.invoke_choose_theme(1);
    check("repeater-port", &|| run("rp-fold", "port", "0"), 185, 1020);
    let toggle = || run("placement", "", "");
    check("repeater-guide", &toggle, 460, 1510);
    toggle();
    frame(1);
    frame(40);
    toggle();
    frame(1);
    frame(18);
    ui.invoke_set_motion(false);
    let off = frame(1);
    ui.invoke_set_motion(true);
    let on = frame(1);
    assert_eq!(difference(&off, &on, 460, 1510), 0, "re-enabling motion must not replay the interrupted fold");
    ui.invoke_set_motion(false);
    toggle();
    let snapped = frame(1);
    assert_eq!(difference(&snapped, &frame(240), 460, 1510), 0);
    toggle();
    frame(1);
    ui.set_reduced(true);
    ui.invoke_set_motion(true);
    toggle();
    frame(1);
    let reduced = frame(40);
    let settled = frame(220);
    // Reduced motion fixes the page geometry while the guide text fades in.
    let x = 225;
    assert!((800..1330).all(|y| {
        let i = y * reduced.width() as usize + x;
        reduced.as_slice()[i] == settled.as_slice()[i]
    }));
}

#[test]
fn card_edges_and_timing_playheads_at_fractional_scale() {
    use slint::{Rgba8Pixel, SharedPixelBuffer};
    let pixel = |image: &SharedPixelBuffer<Rgba8Pixel>, x: usize, y: usize| {
        image.as_slice()[y * image.width() as usize + x]
    };
    // Probe a horizontal scanline through the glyph or track, away from labels.
    let moved_columns = |a: &SharedPixelBuffer<Rgba8Pixel>, b: &SharedPixelBuffer<Rgba8Pixel>,
                         x: std::ops::Range<usize>, y: usize| {
        x.filter(|&col| pixel(a, col, y) != pixel(b, col, y)).count()
    };
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(Duration::from_secs(1)));
    slint::platform::set_platform(Box::new(TestDisplay {
        surface: surface.clone(), time: clock.clone(),
    })).unwrap();
    let session = WorkbenchSession::with_motion_preference(None, || false).unwrap();
    let ui = &session.ui;
    ui.show().unwrap();
    surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    surface.set_size(PhysicalSize::new(1875, 1395));
    ui.invoke_set_scenario(0);
    let frame = |ms| {
        clock.set(clock.get() + Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
        ui.window().take_snapshot().unwrap()
    };
    let action = |op: &str, serial: &str, value: &str| {
        ui.invoke_tool_action(serde_json::json!([op, serial, value]).to_string().into());
    };
    for theme in [0, 1] {
        ui.invoke_set_motion(false);
        ui.invoke_choose_theme(theme);
        ui.invoke_navigate("overview".into());
        frame(1);
        let overview = frame(300);
        for y in [530, 945] {
            let bg = pixel(&overview, 265, y);
            let rail = pixel(&overview, 315, y);
            let left = (265..300).find(|&x| pixel(&overview, x, y) != bg).unwrap();
            let border = pixel(&overview, left, y);
            assert_ne!(rail, border);
            assert_eq!(pixel(&overview, left+1, y), rail, "metric background meets the outer stroke");
            let split = (615..685).find(|&x| pixel(&overview, x, y) != rail).unwrap();
            assert_eq!(pixel(&overview, split, y), border);
            assert_eq!(pixel(&overview, split+1, y), pixel(&overview, split+4, y), "one physical pixel at the column boundary");
        }
        save_native_frame(&format!("edges-overview-{theme}"), &overview);
        ui.invoke_navigate("timing".into());
        ui.invoke_set_motion(true);
        action("tm-scene", "", "10"); // B still reports the join window with no paired devices.
        frame(1);
        let timing = ui.global::<TimingSurface>();
        let b = timing.get_cards().row_data(1).unwrap();
        assert!(b.playable && b.playing);
        let first = frame(370);
        let second = frame(230);
        for (x, y) in [(301..505, 473), (1090..1295, 473), (301..1021, 780), (1090..1810, 780)] {
            assert_eq!(moved_columns(&first, &second, x, y), 4, "two-pixel cursor leaves and enters at y={y}");
        }
        assert_eq!(moved_columns(&first, &second, 660..1010, 473), 0, "standby glyph stays still");
        save_native_frame(&format!("edges-timing-{theme}"), &first);
        save_native_frame(&format!("cursor-timing-{theme}"), &second);
        ui.invoke_tool_action(b.play_id.clone());
        assert!(!timing.get_cards().row_data(1).unwrap().playing && timing.get_cards().row_data(0).unwrap().playing);
        let frozen = frame(200);
        let next = frame(230);
        assert_eq!(moved_columns(&frozen, &next, 1090..1810, 780), 0);
        assert!(moved_columns(&frozen, &next, 301..1021, 780) > 0);
        ui.invoke_tool_action(b.play_id);
        action("tm-scene", "", "6");
        assert!(!timing.get_cards().row_data(1).unwrap().playing);
        action("tm-scene", "", "0");
        ui.invoke_set_motion(false);
        let off = frame(200);
        assert_eq!(moved_columns(&off, &frame(230), 301..1021, 780), 0);
    }
    ui.invoke_set_motion(false);
    ui.invoke_choose_theme(0);
    surface.set_size(PhysicalSize::new(1875, 2520));
    ui.invoke_navigate("channels".into());
    action("tab", "", "3");
    let serial = ui.global::<ChannelData>().get_units().row_data(0).unwrap().serial;
    action("diag", serial.as_str(), "2");
    std::thread::sleep(Duration::from_millis(1100));
    ui.invoke_refresh_tools();
    action("stopDiag", serial.as_str(), "0");
    assert!(ui.global::<ChannelData>().get_units().row_data(0).unwrap().diag_report);
    for theme in [0, 1] {
        ui.invoke_choose_theme(theme);
        let report = frame(300);
        // Locate the bottom outline after all sixteen rows, independently of text wrapping.
        let bg = pixel(&report, 260, 1900);
        let bottom = (1250..2200).rev().find(|&y| pixel(&report, 700, y) != bg).unwrap();
        assert_eq!(pixel(&report, 700, bottom), pixel(&report, 278, bottom-36));
        for x in [279, 1830] {
            assert_eq!(pixel(&report, x, bottom-1), bg, "last row stays inside the rounded bottom corners");
        }
        save_native_frame(&format!("edges-report-{theme}"), &report);
    }
}

#[test]
fn maintenance_entries_and_driver_restore_in_native_window() {
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let time = Rc::new(Cell::new(Duration::from_secs(1)));
    slint::platform::set_platform(Box::new(TestDisplay { surface: surface.clone(), time: time.clone() })).unwrap();
    let session = WorkbenchSession::with_motion_preference(None, || false).unwrap();
    let ui = &session.ui;
    ui.show().unwrap();
    ui.invoke_set_motion(false);
    surface.set_size(PhysicalSize::new(1250, 870));
    let frame = |ms| {
        time.set(time.get() + Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
        ui.window().take_snapshot().unwrap()
    };
    let click = |x, y| {
        for down in [true, false] {
            let position = LogicalPosition::new(x, y);
            let button = slint::platform::PointerEventButton::Left;
            surface.dispatch_event(if down { WindowEvent::PointerPressed { position, button } }
                                   else { WindowEvent::PointerReleased { position, button } });
        }
        frame(300);
    };
    ui.invoke_navigate("maintenance".into());
    frame(300);
    save_native_frame("maintenance-home", &frame(300));
    // Both visible entry points must choose the same page and highlight.
    for (route, rack_y, menu_y) in [
        ("repair",178.,256.), ("uninstall",250.,291.), ("flash",334.,326.),
        ("restore",406.,361.), ("queue",490.,396.), ("converter",562.,431.),
    ] {
        for (x,y) in [(640.,rack_y),(78.,menu_y)] {
            ui.invoke_navigate("maintenance".into());
            frame(300);
            click(x,y);
            assert_eq!(ui.get_navigation_route().as_str(), route, "entry at {x},{y}");
        }
        let selected = frame(300);
        let theme = ui.get_themes().row_data(0).unwrap();
        let menu_pixel = |x: usize| {
            let p = selected.as_slice()[menu_y as usize * selected.width() as usize + x];
            (p.r, p.g, p.b)
        };
        assert_eq!(menu_pixel(36), (theme.accent.red(), theme.accent.green(), theme.accent.blue()), "{route} marker at the left edge");
        assert!((38..46).all(|x| menu_pixel(x) == (theme.selected.red(), theme.selected.green(), theme.selected.blue())), "{route} marker-to-label gap");
        save_native_frame(&format!("maintenance-{route}"), &selected);
        if route == "queue" {
            assert_eq!(ui.get_page_title().as_str(), "接收器更新队列");
            ui.invoke_choose_language(1);
            assert_eq!(ui.get_page_title().as_str(), "Receiver update queue");
            ui.invoke_choose_language(0);
        }
    }
    ui.invoke_navigate("flash".into());
    frame(300);
    click(430., 240.); // Lighthouse connection guide
    save_native_frame("maintenance-firmware-guide", &frame(300));
    ui.invoke_choose_theme(1);
    surface.set_size(PhysicalSize::new(700, 540));
    ui.invoke_choose_language(1);
    save_native_frame("maintenance-firmware-narrow-en", &frame(350));
    ui.invoke_navigate("converter".into());
    save_native_frame("maintenance-converter-narrow-en", &frame(350));
    surface.set_size(PhysicalSize::new(1250, 870));
    ui.invoke_choose_language(0);
    ui.invoke_choose_theme(0);
    ui.invoke_navigate("uninstall".into());
    frame(1500);
    // If a previous check was still running when the page changed, start its own check.
    if !ui.get_repair_removing() { ui.invoke_advance_repair(); frame(1200); }
    assert!(ui.get_repair_removing());
    assert_eq!(ui.get_repair_phase(), RepairPhase::Blocked);
    ui.invoke_advance_repair();
    frame(1200);
    ui.invoke_advance_repair();
    frame(1200);
    assert_eq!(ui.get_repair_phase(), RepairPhase::Ready);
    ui.invoke_open_layer("confirm".into());
    save_native_frame("maintenance-uninstall-confirm", &frame(300));
    ui.invoke_close_layer();
    assert!(!ui.get_demo_stock());
    ui.invoke_install_repair();
    ui.invoke_navigate("queue".into());
    for _ in 0..24 { frame(400); }
    assert_eq!(ui.get_repair_phase(), RepairPhase::Complete);
    assert!(ui.get_demo_stock());
    ui.invoke_navigate("repair".into());
    frame(1200);
    assert!(!ui.get_repair_removing());
    assert_eq!(ui.get_repair_phase(), RepairPhase::Blocked);
    ui.invoke_navigate("uninstall".into());
    frame(1200);
    assert_eq!(ui.get_repair_reason(), "already_stock");
    assert_eq!(ui.get_repair_phase(), RepairPhase::Complete);
}


#[test]
fn room_orbit_and_workspace_motion_in_native_window() {
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let time = Rc::new(Cell::new(Duration::from_secs(1)));
    slint::platform::set_platform(Box::new(TestDisplay { surface: surface.clone(), time: time.clone() })).unwrap();
    let session = WorkbenchSession::with_motion_preference(None, || false).unwrap();
    let ui = &session.ui;
    ui.show().unwrap();
    surface.set_size(PhysicalSize::new(1250, 870));
    ui.invoke_set_scenario(0);
    ui.invoke_set_motion(true);
    let frame = |ms| {
        time.set(time.get() + Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
        ui.window().take_snapshot().unwrap()
    };
    let visit = |page: &str| {
        ui.invoke_navigate(page.into());
        frame(1); frame(350);
    };
    let button = slint::platform::PointerEventButton::Left;
    let click = |x,y| {
        let position = LogicalPosition::new(x,y);
        surface.dispatch_event(WindowEvent::PointerMoved {position});
        surface.dispatch_event(WindowEvent::PointerPressed {position,button});
        surface.dispatch_event(WindowEvent::PointerReleased {position,button});
    };
    let change = |a: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, b: &slint::SharedPixelBuffer<slint::Rgba8Pixel>,
                  (left,top,right,bottom): (usize,usize,usize,usize)| {
        (top..bottom).map(|y| {
            let from = y * a.width() as usize + left;
            a.as_slice()[from..from+right-left].iter().zip(&b.as_slice()[from..from+right-left]).filter(|(p,q)|p!=q).count()
        }).sum::<usize>()
    };
    let motion = |name: &str, region| {
        let start = frame(1);
        let mid = frame(52);
        let end = frame(260);
        for (stage, image) in [("start",&start),("mid",&mid),("end",&end)] {
            save_native_frame(&format!("motion-{name}-{stage}"), image);
        }
        assert!(change(&start,&mid,region)>12 && change(&mid,&end,region)>12, "{name} needs a visible intermediate frame");
    };
    for page in ["flash", "restore"] {
        visit(page);
        click(265.,239.);
        motion(page,(190,275,1160,485));
    }
    let diag = ui.global::<Diagnostics5>();
    visit("log");
    diag.invoke_act("pause".into());
    motion("log",(190,162,1170,480));
    visit("reports");
    diag.set_period(1);
    motion("reports",(190,165,1160,375));
    visit("capture");
    diag.set_raw(true);
    motion("capture",(190,197,1160,520));
    visit("advanced");
    diag.set_tool("analysis".into());
    motion("advanced",(428,170,1140,480));
    ui.invoke_set_motion(false);
    diag.set_tool("viewer".into());
    let resting = frame(1);
    assert_eq!(change(&resting,&frame(90),(428,170,1140,480)),0);
    visit("room");
    ui.global::<Spatial5>().invoke_poll();
    frame(300);
    let initial = frame(10);
    save_native_frame("room-3d-light",&initial);
    let position = LogicalPosition::new(485.,405.);
    surface.dispatch_event(WindowEvent::PointerMoved {position});
    surface.dispatch_event(WindowEvent::PointerPressed {position,button});
    for step in 1..=16 {
        let t = step as f32 / 16.;
        let position = LogicalPosition::new(485. + 125.*t, 405. + 42.*t);
        surface.dispatch_event(WindowEvent::PointerMoved { position });
        if std::env::var_os("PBH_REVIEW_DIR").is_some() {
            save_native_frame(&format!("room-orbit-{step:02}"), &frame(16));
        }
    }
    let position = LogicalPosition::new(610.,447.);
    surface.dispatch_event(WindowEvent::PointerReleased {position,button});
    let rotated = frame(1);
    assert!(change(&initial,&rotated,(225,236,777,559))>1000);
    save_native_frame("room-3d-orbit",&rotated);
    surface.dispatch_event(WindowEvent::PointerScrolled {position,delta_x:0.,delta_y:80.});
    assert!(change(&rotated,&frame(1),(225,236,777,559))>1000);
    ui.invoke_choose_theme(1);
    save_native_frame("room-3d-dark",&frame(350));
    surface.set_size(PhysicalSize::new(710,690));
    save_native_frame("room-3d-narrow",&frame(300));
}

#[test]
fn workspace_routes_keep_the_same_firmware_job() {
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let time = Rc::new(Cell::new(Duration::from_secs(1)));
    slint::platform::set_platform(Box::new(TestDisplay { surface: surface.clone(), time: time.clone() })).unwrap();
    let session = WorkbenchSession::with_motion_preference(None, || false).unwrap();
    let ui = &session.ui;
    ui.show().unwrap();
    surface.set_size(PhysicalSize::new(1250, 870));
    let frame = |ms| {
        time.set(time.get() + Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
        ui.window().take_snapshot().unwrap()
    };
    let capture = |name: &str| save_native_frame(name, &frame(300));
    let key = |k: slint::platform::Key| {
        let text: slint::SharedString = k.into();
        surface.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        surface.dispatch_event(WindowEvent::KeyReleased { text });
        frame(300);
    };
    // Use real navigation and the same software-rendered surface for the new workspaces.
    for route in ["firmware","queue","flash","restore","converter","devices","bases","room","log","reports","capture","advanced"] {
        ui.invoke_navigate(route.into());
        frame(1);
        frame(300);
        assert_eq!(ui.get_route().as_str(), route);
        assert!(!ui.get_page_title().is_empty());
        if std::env::var_os("PBH_STAGE5_FRAMES").is_some() {
            capture(&format!("stage5-{route}"));
            if matches!(route, "firmware" | "room" | "capture") {
                ui.invoke_choose_theme(1);
                surface.set_size(PhysicalSize::new(820, 740));
                frame(350);
                capture(&format!("stage5-night-{route}"));
                surface.set_size(PhysicalSize::new(1250, 870));
                ui.invoke_choose_theme(0);
                frame(350);
            }
        }
    }
    ui.invoke_navigate("firmware".into());
    frame(300);
    let firmware = ui.global::<crate::Firmware5>();
    assert_eq!(firmware.get_scenes().row_count(), 11);
    for (scene, method_a, method_b) in [(0,"bank","bank"),(1,"hex","uf2"),(2,"bank","bank"),(3,"bank","index"),(4,"wait","bank"),(5,"bank","unsupported"),(6,"unsupported","unsupported"),(7,"bank","bank"),(8,"hex","uf2"),(9,"hex","uf2"),(10,"bank","bank")] {
        firmware.invoke_act(format!("firmware-scene/{scene}").into(), "".into());
        let a=firmware.get_hosts().row_data(0).unwrap();
        let b=firmware.get_hosts().row_data(1).unwrap();
        assert_eq!((a.method.as_str(),b.method.as_str()),(method_a,method_b));
        if scene==1 {
            assert!(!b.can_write);
            firmware.invoke_act("package-image".into(),b.key.clone());
            assert!(firmware.get_hosts().row_data(1).unwrap().can_write);
            firmware.invoke_act("legacy".into(),b.key);
            assert!(ui.get_firmware_confirm_facts().iter().any(|f| f.value.contains("install.uf2")));
            key(slint::platform::Key::Escape);
            if std::env::var_os("PBH_STAGE5_FRAMES").is_some(){capture("stage5-firmware-legacy");}
        }
        if scene==4 {firmware.invoke_act("read".into(),a.key.clone());assert_eq!(firmware.get_hosts().row_data(0).unwrap().method,"bank");}
        if scene==5 {assert!(!a.can_bank); firmware.invoke_act("restore-package".into(),a.key);assert!(firmware.get_hosts().row_data(0).unwrap().can_bank);}
    }
    firmware.invoke_act("firmware-scene/0".into(),"".into());
    firmware.invoke_act("batch".into(),"".into());
    let batch_facts=ui.get_firmware_confirm_facts();
    assert_eq!(batch_facts.row_count(),7);
    assert!(batch_facts.iter().all(|f| f.value.contains("→") && f.value.contains("LHR-")));
    key(slint::platform::Key::Escape);
    let host = firmware.get_hosts().row_data(0).expect("first simulated USB receiver");
    ui.invoke_show_queue(host.parent.clone());
    frame(300);
    assert_eq!(ui.get_route(), "queue");
    assert_eq!(ui.get_queue_target(), host.parent);
    assert!(firmware.invoke_includes_target(firmware.get_targets(), host.parent.clone()));
    assert!(!firmware.invoke_includes_target(firmware.get_targets(), "disconnected-device".into()));
    ui.invoke_navigate("queue".into());
    assert!(ui.get_queue_target().is_empty());
    firmware.invoke_act("bank".into(), host.key.clone());
    assert_eq!(ui.get_overlay().as_str(), "firmware-confirm");
    assert!(firmware.get_confirm_label().contains("56"));
    assert!(ui.get_firmware_confirm_facts().iter().any(|f|f.value.contains("bank-b.bin")));
    if std::env::var_os("PBH_STAGE5_FRAMES").is_some(){capture("stage5-firmware-confirm");}
    key(slint::platform::Key::Escape);
    assert_eq!(firmware.get_jobs().row_count(), 0, "dismissal must not start a write");
    firmware.invoke_act("bank".into(), host.key);
    firmware.invoke_confirm();
    ui.invoke_close_layer();
    frame(300);
    let job = firmware.get_jobs().row_data(0).expect("confirmed simulator job");
    ui.invoke_navigate("room".into());
    frame(300);
    assert!(ui.global::<crate::Spatial5>().get_points().row_count() > 0);
    ui.invoke_navigate("queue".into());
    frame(300);
    assert_eq!(firmware.get_jobs().row_count(), 1);
    assert_eq!(firmware.get_jobs().row_data(0).unwrap().id, job.id);
    let b=firmware.get_hosts().row_data(1).unwrap();
    ui.invoke_show_queue(b.parent);
    frame(300);
    assert_eq!(firmware.get_jobs().row_count(),0,"receiver B's queue must exclude A's work");
    ui.invoke_navigate("queue".into());
    frame(300);
    assert_eq!(firmware.get_jobs().row_data(0).unwrap().id, job.id);
    ui.invoke_navigate("log".into());
    frame(300);
    let diagnostics = ui.global::<crate::Diagnostics5>();
    diagnostics.invoke_act("pause".into());
    frame(300);
    assert!(diagnostics.get_paused());
    diagnostics.invoke_act("pause".into());
    ui.invoke_navigate("overview".into());
    frame(300);
}

#[test]
fn review_paths_with_native_input() {
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let time = Rc::new(Cell::new(Duration::from_secs(1)));
    slint::platform::set_platform(Box::new(TestDisplay {
        surface: surface.clone(),
        time: time.clone(),
    }))
    .unwrap();
    let settings_path = std::env::temp_dir().join(format!(
        "pbh-native-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    thread_local! { static REDUCED: Cell<bool> = const { Cell::new(false) }; }
    let session = WorkbenchSession::with_motion_preference(Some(settings_path.clone()), || {
        REDUCED.with(Cell::get)
    })
    .unwrap();
    let ui = &session.ui;
    ui.show().unwrap();
    surface.set_size(PhysicalSize::new(1250, 870));
    let frame = |ms: u64| {
        time.set(time.get() + Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
        ui.window().take_snapshot().unwrap()
    };
    let save_frame = save_native_frame;
    let capture = |name: &str| {
        frame(1);
        save_frame(name, &frame(260));
        if std::env::var_os("PBH_CHANNEL_COMPARE").is_some()
            && matches!(name, "prototype-channel-hops" | "stage4-channels" | "stage4-channel-edit"
                | "stage4-scan" | "stage4-diagnostics" | "stage4-thresholds")
        {
            let current = ui.get_theme_index();
            ui.invoke_choose_theme(1);
            save_frame(&format!("night-{name}"), &frame(500));
            surface.set_size(PhysicalSize::new(760, 760));
            save_frame(&format!("narrow-{name}"), &frame(300));
            if name == "prototype-channel-hops" {
                surface.dispatch_event(WindowEvent::PointerScrolled {
                    position: LogicalPosition::new(640., 676.), delta_x: 0., delta_y: -550.,
                });
                save_frame("narrow-channel-readout", &frame(300));
                surface.dispatch_event(WindowEvent::PointerScrolled {
                    position: LogicalPosition::new(640., 676.), delta_x: 0., delta_y: 1600.,
                });
                frame(300);
            }
            surface.set_size(PhysicalSize::new(1250, 870));
            ui.invoke_choose_theme(current);
            frame(500);
        }
    };
    let press = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        surface.dispatch_event(WindowEvent::PointerMoved { position });
        surface.dispatch_event(WindowEvent::PointerPressed {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
        surface.dispatch_event(WindowEvent::PointerReleased {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
    };
    let click = |x, y| {
        press(x, y);
        frame(1);
        frame(250);
    };
    let key = |value: slint::platform::Key| {
        let text: slint::SharedString = value.into();
        surface.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        surface.dispatch_event(WindowEvent::KeyReleased { text });
        frame(1);
        frame(250);
    };
    if std::env::var_os("PBH_REVIEW_DIR").is_some() && std::env::var_os("PBH_STAGE5_FRAMES").is_none() {
        // Capture the same two receivers and the same viewport on every route.
        let overview_key: slint::SharedString =
            format!("demo/{}", ui.get_receivers().row_data(0).unwrap().serial).into();
        ui.invoke_remember_empty(overview_key.clone(), false, true);
        for (route, name) in [
            ("overview", "overview"),
            ("slots", "slots"),
            ("radio", "radio"),
            ("channels", "channels"),
            ("timing", "timing"),
            ("repeater", "repeater"),
        ] {
            ui.invoke_navigate(route.into());
            frame(1);
            capture(&format!("review-{name}"));
            if route == "slots" {
                click(1171., 167.);
                capture("review-bulk");
                assert!(
                    !ui.get_overlay().is_empty(),
                    "header must open the unpair-all confirmation"
                );
                key(slint::platform::Key::Escape);
                click(1190., 247.);
                capture("review-more");
                assert!(
                    !ui.get_overlay().is_empty(),
                    "row More must open device actions"
                );
                key(slint::platform::Key::Escape);
            } else if route == "radio" {
                let chart = |op: &str, arg: &str| {
                    ui.invoke_tool_action(serde_json::to_string(&[op, "", arg]).unwrap().into());
                    frame(1);
                };
                chart("graph-style", "1");
                chart("axis-unit", "1");
                capture("review-radio-area");
                chart("radio-layout", "1");
                capture("review-radio-split");
                chart("radio-layout", "2");
                surface.set_size(PhysicalSize::new(650, 700));
                capture("review-radio-narrow");
                surface.set_size(PhysicalSize::new(1250, 870));
                chart("axis-unit", "0");
                chart("graph-style", "0");
            }
        }
        ui.invoke_remember_empty(overview_key, false, false);
        ui.invoke_navigate("overview".into());
        frame(260);
    }
    assert!(!ui.get_expand_first());
    capture("overview");
    ui.invoke_navigate("slots".into());
    capture("slots-default");
    ui.invoke_navigate("overview".into());
    // Exercise the optional expanded-start layout as well as the collapsed default.
    ui.invoke_set_slot_options(true, true, false);
    frame(260);
    let pixel = |x: usize, y: usize| {
        let frame = frame(1);
        let px = frame.as_slice()[y * frame.width() as usize + x];
        (px.r, px.g, px.b)
    };
    // The header is rounded at its outer corners only, even along its left edge.
    assert_eq!(pixel(187, 193), pixel(187, 183));
    surface.dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(75., 163.),
    });
    frame(1);
    frame(260);
    assert_eq!(
        pixel(85, 147),
        pixel(85, 150),
        "selected and hovered rows have equal fill"
    );
    assert_eq!(
        pixel(85, 148),
        pixel(22, 148),
        "first gap pixel exposes sidebar"
    );
    assert_eq!(
        pixel(85, 149),
        pixel(22, 149),
        "second gap pixel exposes sidebar"
    );
    let accent = ui.get_themes().row_data(0).unwrap().accent;
    let sidebar_outline_pixels = || {
        let image = frame(1);
        (112..187)
            .flat_map(|y| (32..146).map(move |x| y * 1250 + x))
            .filter(|index| {
                let px = image.as_slice()[*index];
                (px.r, px.g, px.b) == (accent.red(), accent.green(), accent.blue())
            })
            .count()
    };
    click(75., 132.);
    let mouse_mark = sidebar_outline_pixels();
    key(slint::platform::Key::Tab);
    assert!(
        sidebar_outline_pixels() > mouse_mark + 100,
        "Tab visibly outlines the next item"
    );
    click(75., 132.);
    assert_eq!(
        sidebar_outline_pixels(),
        mouse_mark,
        "mouse selection clears the keyboard ring"
    );

    // Use the top of receiver B as a visible landmark for the expanding A rows.
    let second_card_top = |ms| {
        let image = frame(ms);
        (380..810)
            .find(|y| {
                let px = image.as_slice()[y * 1250 + 197];
                i16::from(px.r) - i16::from(px.g) >= 7 && px.r > 220
            })
            .expect("warm header for receiver B")
    };
    let closed = second_card_top(1);
    press(489., 413.);
    frame(1);
    let opening = second_card_top(70);
    let opened = second_card_top(260);
    assert!(
        closed < opening && opening < opened,
        "empty slots animate open: {closed} {opening} {opened}"
    );
    press(489., 413. + (opened - closed) as f32);
    frame(1);
    let closing = second_card_top(70);
    assert!(
        closed < closing && closing < opened,
        "empty slots animate closed"
    );
    assert_eq!(second_card_top(260), closed);
    ui.set_reduced(true);
    press(489., 413.);
    assert_eq!(
        second_card_top(1),
        opened,
        "reduced motion skips layout travel"
    );
    press(489., 413. + (opened - closed) as f32);
    assert_eq!(second_card_top(1), closed);
    ui.set_reduced(false);
    click(1150., 637.);
    assert_eq!(ui.get_route(), "detail", "receiver B slot zero");
    capture("detail-b");
    click(285., 240.);
    assert_eq!(
        ui.get_route(),
        "detail",
        "select a paired device in the directory"
    );
    key(slint::platform::Key::Escape);
    assert_eq!(ui.get_route(), "overview");
    let shadow_pixel = || {
        let image = frame(1);
        let px = image.as_slice()[180 * 1250 + 1027];
        (px.r, px.g, px.b)
    };
    let unshadowed = shadow_pixel();
    click(1150., 104.);
    assert_eq!(ui.get_overlay(), "filter");
    capture("dropdown");
    assert_ne!(
        shadow_pixel(),
        unshadowed,
        "dropdown casts a shadow outside its border"
    );
    key(slint::platform::Key::DownArrow);
    key(slint::platform::Key::Return);
    assert_eq!(ui.get_filter(), 1);
    assert_eq!(ui.get_overlay(), "");
    assert_eq!(
        shadow_pixel(),
        unshadowed,
        "closing removes the floating layer"
    );
    click(1150., 104.);
    key(slint::platform::Key::UpArrow);
    key(slint::platform::Key::Return);
    assert_eq!(ui.get_filter(), 0);
    click(1145., 282.);
    assert_eq!(ui.get_route(), "detail", "first receiver details");
    capture("detail");
    click(1165., 104.);
    assert_eq!(ui.get_route(), "overview");
    click(70., 163.);
    assert_eq!(ui.get_route(), "board");
    click(1080., 104.);
    assert_eq!(ui.get_overlay(), "tool-options");
    assert!(ui.get_tool_menu_actions().iter().any(|a| a == "range/86400"));
    key(slint::platform::Key::DownArrow);
    key(slint::platform::Key::Return);
    assert!(ui.global::<LinkBoard>().get_ranges().iter().any(|r| r.action == "range/3600" && r.selected));
    click(70., 198.);
    assert_eq!(ui.get_route(), "slots");
    click(1058., 167.);
    assert!(ui.get_receivers().row_data(0).unwrap().pairing);
    assert_eq!(ui.get_receivers().row_data(0).unwrap().pair_target, -1);
    click(1171., 167.);
    click(1104., 167.);
    assert_eq!(ui.get_overlay(), "pair");
    capture("pair-targets");
    key(slint::platform::Key::Return);
    let a = ui.get_receivers().row_data(0).unwrap();
    assert_eq!(a.pair_target, -1);
    assert!(a.pairing && (1..=60).contains(&a.pair_seconds));
    capture("pairing");
    click(1174., 167.);
    let a = ui.get_receivers().row_data(0).unwrap();
    assert!(!a.pairing && a.notice == PairNotice::Stopped);
    // Restore the initial list before checking the detail and keyboard paths.
    ui.invoke_set_scenario(2);
    ui.invoke_set_scenario(0);
    frame(1);
    frame(260);
    click(1145., 282.);
    assert_eq!(ui.get_route(), "detail");
    click(1160., 104.);
    assert_eq!(ui.get_route(), "slots");
    // Returning with the pointer must not paint a focus outline across the first row.
    let row_frame = frame(1);
    let row_edge = (228..272).any(|y| {
        (650..1040).all(|x| {
            let px = row_frame.as_slice()[y * 1250 + x];
            (px.r, px.g, px.b) == (accent.red(), accent.green(), accent.blue())
        })
    });
    assert!(!row_edge, "slot row retained a full-width outline");
    capture("slots");
    click(1040., 30.);
    assert_eq!(ui.get_overlay(), "appearance");
    capture("appearance-day");
    click(1145., 170.);
    assert_eq!(ui.get_theme_index(), 1);
    capture("themes");
    click(1180., 487.);
    assert!(!ui.get_motion());
    click(1190., 103.);
    assert_eq!(ui.get_overlay(), "");
    click(80., 456.);
    click(73., 222.);
    assert_eq!(ui.get_route(), "maintenance");
    capture("maintenance");
    click(660., 165.);
    assert_eq!(ui.get_route(), "repair");
    let wait_for_repair = |phase| {
        for _ in 0..32 {
            if ui.get_repair_phase() == phase {
                return;
            }
            frame(220);
        }
        assert_eq!(ui.get_repair_phase(), phase);
    };
    assert_eq!(ui.get_repair_phase(), RepairPhase::Detecting);
    capture("repair-detecting");
    wait_for_repair(RepairPhase::Blocked);
    capture("repair-blocked");
    click(1150., 507.);
    assert_eq!(ui.get_repair_phase(), RepairPhase::Closing);
    wait_for_repair(RepairPhase::Closed);
    capture("repair-recheck");
    click(1150., 507.);
    assert_eq!(ui.get_repair_phase(), RepairPhase::Rechecking);
    wait_for_repair(RepairPhase::Ready);
    capture("repair-ready");
    click(1150., 507.);
    assert_eq!(ui.get_overlay(), "confirm");
    capture("confirm");
    key(slint::platform::Key::Tab);
    key(slint::platform::Key::Tab);
    key(slint::platform::Key::Return);
    assert_eq!(
        ui.get_overlay(),
        "",
        "tab cycles within the confirmation dialog"
    );
    assert_eq!(ui.get_repair_phase(), RepairPhase::Ready);
    click(1150., 507.);
    key(slint::platform::Key::Escape);
    assert_eq!(ui.get_overlay(), "");
    key(slint::platform::Key::Return);
    assert_eq!(
        ui.get_overlay(),
        "confirm",
        "focus returns to start install"
    );
    click(694., 495.);
    assert_eq!(ui.get_overlay(), "");
    assert_eq!(ui.get_repair_phase(), RepairPhase::Ready);
    click(1150., 507.);
    assert_eq!(ui.get_overlay(), "confirm");
    click(768., 495.);
    assert_eq!(ui.get_repair_phase(), RepairPhase::BackingUp);
    wait_for_repair(RepairPhase::Writing);
    let reported = ui.get_repair_percent();
    assert!((1..100).contains(&reported));
    ui.invoke_choose_theme(0);
    ui.invoke_set_motion(true);
    capture("repair-writing-day");
    assert!(ui.get_repair_percent() >= reported);
    ui.invoke_choose_theme(1);
    ui.invoke_set_motion(false);
    wait_for_repair(RepairPhase::Verifying);
    ui.invoke_navigate("overview".into());
    wait_for_repair(RepairPhase::Complete);
    ui.invoke_navigate("repair".into());
    assert_eq!(
        ui.get_repair_phase(),
        RepairPhase::Complete,
        "returning reveals a background result"
    );
    assert_eq!(ui.get_repair_percent(), 100);
    capture("repair-complete");
    ui.invoke_choose_theme(0);
    surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    surface.set_size(PhysicalSize::new(1875, 1305));
    capture("repair-complete-day-150");
    surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
    surface.set_size(PhysicalSize::new(1250, 870));
    key(slint::platform::Key::Escape);
    assert_eq!(ui.get_route(), "maintenance");
    click(660., 165.);
    assert_eq!(ui.get_route(), "repair");
    assert_eq!(
        ui.get_repair_phase(),
        RepairPhase::Detecting,
        "a completed reinstall can be started again"
    );
    ui.invoke_choose_theme(0);
    wait_for_repair(RepairPhase::Blocked);
    capture("repair-day-zh");
    ui.invoke_navigate("maintenance".into());
    capture("maintenance-day-zh");
    ui.invoke_set_scenario(3);
    ui.invoke_navigate("overview".into());
    capture("empty");
    ui.invoke_set_scenario(0);
    ui.invoke_choose_theme(0);
    // Sample the same unoccluded pixels through the transition, including controls with hover feedback.
    let palette_pixels = |ms| {
        let image = frame(ms);
        [
            (1210, 840),
            (1015, 20),
            (1205, 21),
            (125, 128),
            (650, 250),
            (1144, 164),
        ]
        .map(|(x, y)| {
            let p = image.as_slice()[y * 1250 + x];
            [p.r, p.g, p.b]
        })
    };
    // Keep the appearance picker open, as it is when a user switches themes.
    click(1040., 30.);
    assert_eq!(ui.get_overlay(), "appearance");
    let day_pixels = palette_pixels(260);
    ui.invoke_choose_theme(1);
    let night_pixels = palette_pixels(260);
    ui.invoke_choose_theme(4);
    let pine_pixels = palette_pixels(260);
    ui.invoke_choose_theme(0);
    palette_pixels(260);
    ui.invoke_set_motion(true);
    let assert_blend =
        |start: [[u8; 3]; 6], end: [[u8; 3]; 6], actual: [[u8; 3]; 6], fraction: f32| {
            for (i, (from, to)) in start.iter().zip(end).enumerate() {
                for c in 0..3 {
                    let expected = from[c] as f32 + (to[c] as f32 - from[c] as f32) * fraction;
                    assert!(
                        (actual[i][c] as f32 - expected).abs() < 5.0,
                        "palette sample {i}/{c} at {fraction}: expected {expected}, got {}",
                        actual[i][c]
                    );
                }
            }
        };
    for (target, start, end) in [
        (1, day_pixels, night_pixels),
        (4, night_pixels, pine_pixels),
        (0, pine_pixels, day_pixels),
    ] {
        ui.invoke_choose_theme(target);
        let mut last = 0;
        for ms in [0, 16, 48, 96, 144, 192, 239, 256, 416] {
            assert_blend(
                start,
                end,
                palette_pixels(ms - last),
                (ms as f32 / 240.0).min(1.0),
            );
            last = ms;
        }
    }
    ui.invoke_choose_theme(1);
    let interrupted = palette_pixels(84);
    ui.invoke_choose_theme(0);
    assert_blend(interrupted, day_pixels, palette_pixels(0), 0.0);
    assert_blend(interrupted, day_pixels, palette_pixels(120), 0.5);
    ui.invoke_set_motion(false);
    assert_blend(interrupted, day_pixels, palette_pixels(1), 1.0);
    key(slint::platform::Key::Escape);
    // Sample empty canvas below the cards to check the actual rendered colour.
    let canvas = |ms| {
        let image = frame(ms);
        let px = image.as_slice()[840 * image.width() as usize + 1210];
        (px.r, px.g, px.b)
    };
    let day = canvas(260);
    ui.invoke_set_motion(true);
    ui.set_reduced(false);
    ui.invoke_choose_theme(1);
    frame(1);
    let halfway = canvas(100);
    let night = canvas(180);
    assert_ne!(day, halfway);
    assert_ne!(night, halfway);
    ui.invoke_set_motion(false);
    for index in 0..6 {
        ui.invoke_choose_theme(index);
        let bg = ui.get_themes().row_data(index as usize).unwrap().bg;
        assert_eq!(canvas(1), (bg.red(), bg.green(), bg.blue()));
    }
    ui.invoke_choose_theme(0);
    surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    surface.set_size(PhysicalSize::new(1500, 1050));
    capture("overview-150");
    surface.set_size(PhysicalSize::new(1875, 1305));
    capture("overview-150-full");
    for x in [320, 480, 720] {
        assert_eq!(
            pixel(x, 214),
            pixel(x, 215),
            "no panel-coloured hairline at 150% along the header at {x}"
        );
    }
    surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
    surface.set_size(PhysicalSize::new(700, 540));
    capture("compact");
    click(35., 30.);
    assert_eq!(ui.get_overlay(), "navigation");
    click(84., 193.);
    assert_eq!(ui.get_overlay(), "");
    assert_eq!(ui.get_route(), "slots");
    surface.set_size(PhysicalSize::new(1250, 870));
    frame(260);
    click(1114., 491.);
    let a = ui.get_receivers().row_data(0).unwrap();
    assert!(
        a.pairing && a.pair_target == 7,
        "inline action targets physical slot 07"
    );
    capture("pair-slot-07");
    click(1154., 218.);
    let a = ui.get_receivers().row_data(0).unwrap();
    assert!(a.slots.row_data(7).unwrap().paired && !a.slots.row_data(4).unwrap().paired);
    assert_eq!(a.paired, 5);
    assert_eq!(ui.get_receivers().row_data(1).unwrap().paired, 3);
    click(1104., 167.);
    key(slint::platform::Key::DownArrow);
    key(slint::platform::Key::DownArrow);
    key(slint::platform::Key::Return);
    assert_eq!(ui.get_receivers().row_data(0).unwrap().pair_target, 5);
    click(1174., 167.);
    click(1104., 167.);
    key(slint::platform::Key::Escape);
    assert!(!ui.get_receivers().row_data(0).unwrap().pairing);
    key(slint::platform::Key::Return);
    assert_eq!(
        ui.get_overlay(),
        "pair",
        "dismiss returns keyboard focus to the pairing button"
    );
    ui.invoke_set_scenario(2);
    frame(1);
    assert_eq!(
        ui.get_overlay(),
        "",
        "disconnect dismisses the unavailable receiver's menu"
    );
    ui.invoke_set_scenario(0);
    ui.invoke_pair_action("748DC681".into(), "start".into(), 9);
    let before = ui.get_receivers().row_data(0).unwrap();
    assert_eq!(before.pair_target, 9);
    click(76., 819.);
    assert_eq!(ui.get_route(), "settings");
    assert_eq!(ui.get_page_title(), "设置");
    capture("settings-zh");
    click(1140., 175.);
    assert_eq!(ui.get_overlay(), "language");
    capture("settings-languages");
    key(slint::platform::Key::DownArrow);
    key(slint::platform::Key::Return);
    assert_eq!(ui.get_overlay(), "");
    assert_eq!(ui.get_language_index(), 1);
    assert_eq!(ui.get_page_title(), "Settings");
    capture("settings-en");
    let english_theme_names: Vec<_> = ui
        .get_themes()
        .iter()
        .map(|theme| ui.global::<ThemeWords>().invoke_label(theme.id).to_string())
        .collect();
    assert_eq!(
        english_theme_names,
        [
            "Tidal Blue",
            "Voyager Star",
            "Iris Purple",
            "Almond Yellow",
            "Turquoise Night",
            "Peach Blush"
        ]
    );
    assert!(ui.get_slot_empty() && ui.get_expand_first() && !ui.get_overview_empty());
    click(1184., 301.);
    assert!(!ui.get_expand_first());
    click(1184., 352.);
    assert!(!ui.get_slot_empty());
    click(1184., 407.);
    assert!(ui.get_overview_empty());
    ui.invoke_navigate("slots".into());
    assert_eq!(ui.get_page_title(), "Slots");
    let during = ui.get_receivers().row_data(0).unwrap();
    assert!(
        during.pairing
            && before.pair_target == during.pair_target
            && during.pair_seconds <= before.pair_seconds
    );
    assert_eq!(during.paired, before.paired);
    capture("slots-en");
    ui.invoke_pair_action(during.serial, "respond".into(), -1);
    assert!(
        ui.get_receivers()
            .row_data(0)
            .unwrap()
            .slots
            .row_data(9)
            .unwrap()
            .paired
    );
    ui.invoke_navigate("overview".into());
    assert_eq!(ui.get_page_title(), "Overview");
    capture("overview-en");
    surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    surface.set_size(PhysicalSize::new(1875, 1305));
    capture("overview-en-150");
    surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
    surface.set_size(PhysicalSize::new(1250, 870));
    ui.invoke_open_layer("appearance".into());
    capture("appearance-en");
    ui.invoke_close_layer();
    ui.invoke_navigate("detail".into());
    assert_eq!(ui.get_page_title(), "Device details");
    capture("detail-en");
    ui.invoke_navigate("overview".into());
    ui.invoke_set_scenario(4);
    capture("read-access-en");
    ui.invoke_set_scenario(3);
    capture("disconnected-en");
    ui.invoke_set_scenario(0);
    ui.invoke_navigate("maintenance".into());
    assert_eq!(ui.get_page_title(), "Setup & maintenance");
    capture("maintenance-en");
    ui.invoke_navigate("repair".into());
    wait_for_repair(RepairPhase::Blocked);
    capture("repair-day-en");
    surface.set_size(PhysicalSize::new(700, 540));
    capture("repair-compact-en");
    surface.set_size(PhysicalSize::new(650, 490));
    capture("repair-min-en");
    surface.set_size(PhysicalSize::new(1250, 870));
    ui.invoke_navigate("repair".into());
    // Exercise the shared indicator with a stable job and compare just the left panel.
    ui.set_repair_phase(RepairPhase::Detecting);
    let indicator_pixels = |elapsed| {
        let image = frame(elapsed);
        let mut pixels = Vec::new();
        for y in 270..535 {
            for p in &image.as_slice()[y * 1250 + 225..y * 1250 + 425] {
                pixels.push([p.r, p.g, p.b]);
            }
        }
        pixels
    };
    ui.invoke_set_motion(true);
    frame(450);
    assert!(
        indicator_pixels(1) != indicator_pixels(340),
        "busy signal must sweep"
    );
    ui.invoke_set_motion(false);
    frame(450);
    assert!(
        indicator_pixels(1) == indicator_pixels(340),
        "motion off must hold the indicator still"
    );
    REDUCED.with(|value| value.set(true));
    ui.set_reduced(true);
    ui.invoke_set_motion(true);
    frame(450);
    assert!(
        indicator_pixels(1) == indicator_pixels(340),
        "respect reduced motion"
    );
    REDUCED.with(|value| value.set(false));
    ui.set_reduced(false);
    ui.set_repair_phase(RepairPhase::Failed);
    capture("repair-failed-en");
    ui.invoke_advance_repair();
    wait_for_repair(RepairPhase::Blocked);
    ui.set_repair_phase(RepairPhase::Ready);
    ui.invoke_open_layer("confirm".into());
    capture("confirm-en");
    ui.invoke_close_layer();
    ui.invoke_navigate("settings".into());
    surface.set_size(PhysicalSize::new(700, 540));
    capture("settings-compact-en");
    ui.invoke_navigate("overview".into());
    ui.invoke_choose_language(0);
    assert_eq!(ui.get_page_title(), "接收器总览");
    assert_eq!(
        ui.global::<ThemeWords>().invoke_label("voyager".into()),
        "远航星"
    );
    surface.set_size(PhysicalSize::new(700, 540));
    click(35., 30.);
    click(70., 495.);
    assert_eq!(
        ui.get_route(),
        "settings",
        "settings is reachable in the compact drawer"
    );
    ui.invoke_choose_language(1);
    // Replay the native reader's empty process list after Steam exits. The demo
    // keeps two example rows in this phase and would mask a collapsing card.
    ui.set_scenario(5);
    ui.set_operations(true);
    ui.invoke_choose_language(0);
    ui.set_repair_phase(RepairPhase::Blocked);
    ui.set_repair_path(r"D:\Steam\steamapps\common\SteamVR".into());
    ui.set_install_path(ui.get_repair_path());
    ui.set_install_kind("openhouse".into());
    ui.set_install_version(ui.get_version());
    ui.set_native_state("offline".into());
    ui.invoke_navigate("repair".into());
    surface.set_size(PhysicalSize::new(1250, 870));
    ui.set_repair_processes(
        Rc::new(VecModel::from(vec![
            "steam.exe".into(),
            "steamwebhelper.exe".into(),
        ]))
        .into(),
    );
    let card_bottom = || {
        let image = frame(300);
        let pixel = |y: usize| image.as_slice()[y * image.width() as usize + 390];
        let background = pixel(738);
        (270..738)
            .rev()
            .find(|&y| pixel(y) != background)
            .expect("visible repair card")
    };
    let occupied_height = card_bottom();
    ui.set_repair_processes(Default::default());
    ui.set_repair_phase(RepairPhase::Closed);
    assert_eq!(
        card_bottom(),
        occupied_height,
        "closing the last process keeps the action row in place"
    );
    capture("live-repair-recheck");
    ui.set_repair_phase(RepairPhase::Rechecking);
    assert_eq!(card_bottom(), occupied_height);
    ui.set_repair_phase(RepairPhase::Ready);
    assert_eq!(card_bottom(), occupied_height);
    ui.invoke_open_layer("confirm".into());
    capture("live-repair-confirm");
    // Changing only the drive letter should repaint the start of the dialog's
    // text column. An inline path previously put the drive after the sentence.
    let original = frame(300);
    ui.set_repair_path(r"E:\Steam\steamapps\common\SteamVR".into());
    let changed = frame(1);
    let text_left = (original.width() as usize - 460) / 2 + 24;
    assert!(
        (420..475).any(|y| (text_left..text_left + 9).any(|x| {
            let i = y * original.width() as usize + x;
            original.as_slice()[i] != changed.as_slice()[i]
        })),
        "drive letter starts its own line at the dialog's text inset"
    );
    surface.set_size(PhysicalSize::new(650, 490));
    ui.set_repair_path(
        format!(
            "D:\\{}SteamVR",
            "Steam Library\\VeryLongFolderName\\".repeat(30)
        )
        .into(),
    );
    capture("live-repair-confirm-long");
    key(slint::platform::Key::Escape);
    assert_eq!(ui.get_overlay(), "");
    ui.invoke_choose_language(1);
    surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
    surface.set_size(PhysicalSize::new(1250, 870));
    // Stage 4 review follows the same routes and event handlers as the desktop window.
    ui.invoke_set_scenario(0);
    ui.invoke_choose_language(0);
    ui.invoke_set_slot_options(false, true, false);
    ui.invoke_navigate("overview".into());
    let serial = ui.get_receivers().row_data(0).unwrap().serial;
    let choice: slint::SharedString = format!("demo/{serial}").into();
    ui.invoke_remember_empty(choice.clone(), false, true);
    assert!(ui.invoke_empty_choice(choice.clone(), false, ui.get_empty_revision()));
    frame(260);
    click(1210., 82.);
    capture("stage4-overview-expanded");
    let run = |op: &str, s: &str, arg: &str| {
        ui.invoke_tool_action(serde_json::to_string(&[op, s, arg]).unwrap().into())
    };
    let title = |text: &str| {
        ui.get_tool_blocks()
            .iter()
            .any(|b| b.title.as_str() == text)
    };
    ui.invoke_navigate("radio".into());
    assert!(title("链路趋势"));
    let radio = ui.get_tool_blocks();
    assert_eq!(radio.row_data(0).unwrap().rows.row_count(), 19);
    assert!(radio.iter().any(|b| b.chart && b.traces.row_count() == 2));
    capture("stage4-radio");
    let link_pixels = |image: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, y0, y1| {
        (y0..y1)
            .flat_map(|y| (203..329).map(move |x| image.as_slice()[y * 1250usize + x]))
            .collect::<Vec<_>>()
    };
    let page_top = frame(260);
    click(1245., 160.);
    key(slint::platform::Key::PageDown);
    let page_down = frame(260);
    assert!(
        link_pixels(&page_top, 228, 250) != link_pixels(&page_down, 228, 250),
        "PageDown scrolls the outer page while the toolbar stays in place"
    );
    key(slint::platform::Key::End);
    capture("channel-review-page-scroll-end");
    key(slint::platform::Key::Home);
    let home = frame(260);
    assert!(
        link_pixels(&page_top, 228, 250) == link_pixels(&home, 228, 250),
        "Home restores the first row of the outer page"
    );
    let initial_table = frame(260);
    surface.dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(760., 308.),
        delta_x: 0.,
        delta_y: -94.,
    });
    frame(1);
    let scrolled = frame(250);
    assert!(
        link_pixels(&initial_table, 198usize, 215usize) == link_pixels(&scrolled, 198, 215),
        "the table heading stays visible"
    );
    assert!(
        link_pixels(&initial_table, 228, 250) != link_pixels(&scrolled, 228, 250),
        "mouse wheel moves link rows"
    );
    // Click the end of the track, then drag its thumb to the top.
    click(1217., 393.);
    surface.dispatch_event(WindowEvent::PointerPressed {
        position: LogicalPosition::new(1217., 390.),
        button: slint::platform::PointerEventButton::Left,
    });
    surface.dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(1217., 190.),
    });
    surface.dispatch_event(WindowEvent::PointerReleased {
        position: LogicalPosition::new(1217., 190.),
        button: slint::platform::PointerEventButton::Left,
    });
    frame(1);
    let dragged = frame(250);
    assert!(
        link_pixels(&initial_table, 228, 250) == link_pixels(&dragged, 228, 250),
        "dragging returns to the first links"
    );
    ui.invoke_choose_theme(1);
    frame(1);
    capture("radio-night-selection");
    ui.invoke_choose_theme(0);
    frame(260);
    let type_digits = |digits: &str| {
        for digit in digits.chars() {
            let text: slint::SharedString = digit.to_string().into();
            surface.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            surface.dispatch_event(WindowEvent::KeyReleased { text });
        }
        frame(1);
    };
    run("axis-unit", "", "3");
    frame(260);
    click(1048., 502.);
    assert_eq!(ui.get_overlay(), "radio-range");
    capture("radio-range");
    type_digits("24"); // Initial two minutes make this exceed the 24-hour limit.
    key(slint::platform::Key::Return);
    assert_eq!(ui.get_overlay(), "radio-range");
    key(slint::platform::Key::Tab);
    type_digits("0");
    key(slint::platform::Key::Return);
    assert_eq!(ui.get_overlay(), "");
    assert_eq!(ui.get_tool_blocks().row_data(2).unwrap().window, 86400);
    assert_eq!(
        ui.get_tool_blocks()
            .row_data(2)
            .unwrap()
            .axis
            .row_data(3)
            .unwrap(),
        "−24 h"
    );
    key(slint::platform::Key::Return);
    assert_eq!(
        ui.get_overlay(),
        "radio-range",
        "the range trigger regains focus after Apply"
    );
    type_digits("2");
    key(slint::platform::Key::Tab);
    type_digits("30");
    capture("radio-custom-duration");
    key(slint::platform::Key::Return);
    assert_eq!(ui.get_tool_blocks().row_data(2).unwrap().window, 9000);
    capture("radio-custom-history");
    key(slint::platform::Key::Return);
    key(slint::platform::Key::Escape);
    assert_eq!(ui.get_tool_blocks().row_data(2).unwrap().window, 9000);
    run("window", "", "120");
    run("axis-unit", "", "0");
    let plot_diff = |a: &slint::SharedPixelBuffer<slint::Rgba8Pixel>,
                     b: &slint::SharedPixelBuffer<slint::Rgba8Pixel>| {
        (535..695)
            .flat_map(|y| (202..1204).map(move |x| y * 1250 + x))
            .filter(|&i| {
                let (a, b) = (a.as_slice()[i], b.as_slice()[i]);
                a.r.abs_diff(b.r) > 2 || a.g.abs_diff(b.g) > 2 || a.b.abs_diff(b.b) > 2
            })
            .count()
    };
    let motion_before = frame(260);
    run("metric", "", "1");
    let start = frame(1);
    let early = frame(32);
    let during = frame(33);
    let later = frame(32);
    let settle = frame(32);
    let finish = frame(32);
    let after = frame(120);
    save_frame("radio-motion-32", &early);
    save_frame("radio-motion-97", &later);
    save_frame("radio-motion-129", &settle);
    save_frame("radio-motion-161", &finish);
    save_frame("radio-motion-before", &motion_before);
    save_frame("radio-motion-start", &start);
    save_frame("radio-motion-middle", &during);
    save_frame("radio-motion-end", &after);
    assert!(
        plot_diff(&start, &during) > 35 && plot_diff(&during, &after) > 35,
        "metric transition has visible intermediate frames"
    );
    run("radio-layout", "", "1");
    let _ = frame(1);
    let mid_split = frame(65);
    let split = frame(260);
    assert!(
        plot_diff(&mid_split, &split) > 25,
        "receiver graph layout animates"
    );
    ui.invoke_set_motion(false);
    run("metric", "", "0");
    let instant = frame(1);
    assert_eq!(
        plot_diff(&instant, &frame(250)),
        0,
        "disabled motion settles immediately"
    );
    run("radio-layout", "", "2");
    ui.invoke_set_motion(true);
    frame(260);
    click(920., 502.);
    assert_eq!(
        ui.get_overlay(),
        "tool-options",
        "click the chart style dropdown"
    );
    assert_eq!(ui.get_tool_menu_choices().row_count(), 3);
    key(slint::platform::Key::DownArrow);
    key(slint::platform::Key::Return);
    assert_eq!(ui.get_overlay(), "");
    assert_eq!(
        ui.get_tool_blocks().row_data(2).unwrap().style,
        1,
        "keyboard selects area"
    );
    for _ in 0..2 {
        key(slint::platform::Key::Return);
        assert_eq!(
            ui.get_overlay(),
            "tool-options",
            "return focus to chart style"
        );
        key(slint::platform::Key::Escape);
    }
    run("graph-style", "", "0");
    run("radio-link", &serial, "1");
    assert_eq!(ui.get_tool_blocks().row_data(1).unwrap().art, 0);
    assert!(ui
        .get_tool_blocks()
        .iter()
        .last()
        .unwrap()
        .subtitle
        .contains("01"));
    let other = ui.get_receivers().row_data(1).unwrap().serial;
    run("focus", &other, "");
    assert!(ui
        .get_tool_blocks()
        .iter()
        .last()
        .unwrap()
        .subtitle
        .contains("接收器 B"));
    run("radio-link", &serial, "0");
    run("online-only", "", "");
    let table = ui.get_tool_blocks().row_data(0).unwrap();
    let picked = table
        .rows
        .iter()
        .find(|r| r.selected)
        .expect("an online link is selected");
    assert_eq!(picked.cells.row_data(11).unwrap(), "true");
    let inspector = ui.get_tool_blocks().iter().last().unwrap();
    assert!(inspector
        .subtitle
        .contains(picked.cells.row_data(0).unwrap().as_str()));
    run("online-only", "", "");
    ui.invoke_open_radio_range(1106., 520., 120);
    assert_eq!(ui.get_overlay(), "radio-range");
    ui.invoke_set_scenario(3);
    ui.invoke_refresh_tools();
    frame(260);
    assert_eq!(
        ui.get_overlay(),
        "",
        "unplugging the last dongle dismisses its chart menu"
    );
    capture("channel-review-no-page-scroll");
    ui.invoke_set_scenario(0);
    ui.invoke_refresh_tools();
    ui.invoke_navigate("channels".into());
    let channel = ui.global::<ChannelData>();
    assert_eq!(channel.get_tab(), 1);
    assert_eq!(channel.get_units().row_count(), 2);
    assert_eq!(
        channel.get_units().row_data(0).unwrap().hops.row_count(),
        16
    );
    capture("prototype-channel-hops");
    run("tab", "", "0");
    capture("stage4-channels");
    if std::env::var_os("PBH_CHANNEL_COMPARE").is_some() {
        run("toggle-loss", "", "");
        frame(260);
        surface.dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(1050., 725.), delta_x: 0., delta_y: -604.,
        });
        capture("channel-policy-expanded-loss");
        run("toggle-loss", "", "");
        surface.dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(1050., 725.), delta_x: 0., delta_y: 1350.,
        });
        frame(260);
    }
    run("edit", "", "");
    run("mode", &serial, "blacklist");
    run("toggle-hop", &serial, "3");
    assert!(channel.get_editing() && channel.get_dirty());
    capture("stage4-channel-edit");
    run("cancel", "", "");
    assert!(!channel.get_editing());
    run("edit", "", "");
    run("mode", &serial, "whitelist");
    run("toggle-hop", &serial, "5");
    run("channel-apply", "", "");
    assert!(!channel.get_editing());
    assert!(ui.get_tool_feedback().iter().any(|b| b
        .rows
        .iter()
        .any(|r| r.cells.iter().any(|v| v == "已回读确认"))));
    run("dismiss", "", "");
    run("edit", "", "");
    run("draft-auto", &serial, "");
    run("channel-apply", "", "");
    assert!(channel.get_units().row_data(0).unwrap().active_tuning);
    capture("channel-review-adaptive");
    run("edit", "", "");
    run("draft-auto", &serial, "");
    run("channel-apply", "", "");
    run("dismiss", "", "");
    run("tab", "", "2");
    assert_eq!(
        channel.get_units().row_data(1).unwrap().bins.row_count(),
        81
    );
    run("pick-bin", &serial, "19");
    capture("stage4-scan");
    click(425., 575.);
    let frequency = channel.get_bin();
    key(slint::platform::Key::RightArrow);
    assert_eq!(
        channel.get_bin(),
        frequency + 1,
        "arrow keys inspect adjacent MHz"
    );
    key(slint::platform::Key::End);
    key(slint::platform::Key::RightArrow);
    assert_eq!(
        channel.get_bin(),
        80,
        "spectrum navigation stops at 2480 MHz"
    );
    key(slint::platform::Key::Home);
    assert_eq!(channel.get_bin(), 0);
    // Both screens address the same session. Let at least one real simulator tick
    // be published before stopping; an immediately stopped session can legitimately be empty.
    run("diag", &serial, "2");
    run("diag", &other, "1");
    run("tab", "", "3");
    assert!(channel.get_units().row_data(0).unwrap().diag_live);
    std::thread::sleep(Duration::from_millis(1050));
    ui.invoke_refresh_tools();
    run("tab", "", "2");
    capture("channel-review-continuous");
    run("all-stopRf", "", "");
    assert!(
        channel.get_units().row_data(1).unwrap().diag_live,
        "stop all RF leaves mixed diagnostics active"
    );
    run("tab", "", "3");
    run("stopDiag", &other, "0");
    assert!(!channel.get_units().row_data(0).unwrap().diag_live);
    assert!(channel.get_units().row_data(0).unwrap().diag_report);
    assert_eq!(
        channel
            .get_units()
            .row_data(0)
            .unwrap()
            .report_rows
            .row_count(),
        17
    );
    if std::env::var_os("PBH_CHANNEL_COMPARE").is_some() {
        run("clearDiag", &other, "");
        run("diag", &serial, "1");
        std::thread::sleep(Duration::from_millis(2150));
        ui.invoke_refresh_tools();
        run("stopDiag", &serial, "0");
    }
    capture("stage4-diagnostics");
    run("tab", "", "4");
    assert!(channel.get_threshold_rows().row_count() > 0);
    capture("stage4-thresholds");
    assert_eq!(ui.get_tool_feedback().row_count(), 0, "diagnostic results belong to the diagnostic tab");
    let threshold_value = || channel.get_threshold_rows().row_data(0).unwrap().cells.row_data(3).unwrap();
    let original = threshold_value();
    click(1070., 389.);
    assert!(channel.get_editing() && threshold_value() != original, "the slider at the prototype position stages a change");
    key(slint::platform::Key::Home);
    assert_eq!(threshold_value(), "2");
    click(250., 609.);
    assert_eq!(threshold_value(), "8", "restore defaults is below the third slider");
    run("cancel", "", "");
    assert_eq!(threshold_value(), original);
    ui.invoke_navigate("timing".into());
    capture("stage4-timing");
    assert_ne!(
        pixel(450, 159),
        pixel(170, 159),
        "left timing card spans its column"
    );
    assert_ne!(
        pixel(980, 159),
        pixel(170, 159),
        "right timing card spans its column"
    );
    crate::tuning::timing_review(ui);
    run("tm-edit", &serial, "");
    run("tm-mode", &serial, "1");
    capture("stage4-timing-edit");
    run("tm-cancel", &serial, "");
    ui.invoke_navigate("repeater".into());
    assert_eq!(ui.global::<RepeaterView>().get_ports().row_count(), 2);
    capture("prototype-repeater-default");
    run("placement", "", "");
    capture("stage4-repeater");
    ui.invoke_choose_theme(1);
    ui.invoke_choose_language(1);
    ui.invoke_navigate("channels".into());
    run("tab", "", "0");
    surface.set_size(PhysicalSize::new(720, 620));
    capture("stage4-compact-dark");
    surface.set_size(PhysicalSize::new(1250, 870));
    // Restore the options that this test previously saved, then check both
    // defaults and a conflicting individual override after a full recreation.
    ui.invoke_set_slot_options(false, false, true);
    ui.invoke_remember_empty(choice.clone(), false, false);
    ui.invoke_remember_empty(choice.clone(), true, true);
    ui.hide().unwrap();
    let restored =
        WorkbenchSession::with_motion_preference(Some(settings_path.clone()), || false).unwrap();
    assert!(!restored.ui.invoke_empty_choice(choice.clone(), false, 0));
    assert!(restored.ui.invoke_empty_choice(choice.clone(), true, 0));
    assert!(!restored.ui.invoke_empty_choice("usb/other".into(), true, 0));
    assert!(restored
        .ui
        .invoke_empty_choice("demo/other".into(), false, 0));
    assert_eq!(restored.ui.get_page_title(), "Overview");
    assert_eq!(restored.ui.get_language_index(), 1);
    assert!(
        !restored.ui.get_expand_first()
            && !restored.ui.get_slot_empty()
            && restored.ui.get_overview_empty()
    );
    assert_eq!(restored.ui.get_theme_index(), ui.get_theme_index());
    assert_eq!(restored.ui.get_motion(), ui.get_motion());
    slot_actions_on_two_receivers(&restored.ui, &settings_path);
    crate::live_test::replay(&restored.ui);
    std::fs::remove_file(settings_path).unwrap();
}

fn slot_actions_on_two_receivers(ui: &Workbench, settings_path: &std::path::Path) {
    let receiver = |i| ui.get_receivers().row_data(i).unwrap();
    let row = |u: &Receiver, i| u.slots.row_data(i).unwrap();
    let send = |r: &Receiver, i, guard: slint::SharedString, op: &str, arg: &str| {
        ui.invoke_slot_operation(
            r.serial.clone(),
            r.session_key.clone(),
            i,
            guard,
            op.into(),
            arg.into(),
        );
    };
    let a = receiver(0);
    let b = receiver(1);
    let tracker = row(&b, 0);
    send(&b, 0, tracker.pair_id.clone(), "alias", "   腰部   ");
    assert_eq!(row(&receiver(1), 0).device, "腰部");
    assert_eq!(row(&receiver(1), 0).model, tracker.model);
    assert_eq!(
        preferences::Preferences::load(Some(settings_path))
            .demo_aliases
            .get(tracker.pair_id.as_str())
            .map(String::as_str),
        Some("腰部")
    );
    send(&b, 0, tracker.pair_id.clone(), "alias", &"界".repeat(20));
    assert_eq!(row(&receiver(1), 0).device, "腰部");
    send(&b, 0, tracker.pair_id.clone(), "alias", "");
    assert_eq!(row(&receiver(1), 0).device, tracker.model);
    send(&b, 0, tracker.pair_id.clone(), "identify", "");
    assert_eq!(row(&receiver(1), 0).identity_source, "config");
    send(&b, 0, tracker.pair_id.clone(), "off", "");
    assert!(!row(&receiver(1), 0).online && row(&receiver(1), 0).paired);
    let initial = a.bulk_signature.clone();
    let target = row(&a, 0);
    send(&a, 0, target.pair_id.clone(), "replace", "");
    ui.invoke_pair_action(a.serial.clone(), "stop".into(), -1);
    assert_eq!(row(&receiver(0), 0).pair_id, target.pair_id);
    send(&a, 0, target.pair_id.clone(), "replace", "");
    ui.invoke_pair_action(a.serial.clone(), "respond".into(), -1);
    assert_ne!(row(&receiver(0), 0).pair_id, target.pair_id);
    send(&a, 0, target.pair_id.clone(), "forget", "");
    send(&a, -1, initial, "forget-all", "");
    assert_eq!(
        receiver(0).paired,
        a.paired,
        "stale confirmation must not remove a replacement"
    );
    let current = receiver(0).bulk_signature.clone();
    ui.invoke_set_scenario(2);
    ui.invoke_set_scenario(0);
    send(&a, -1, current.clone(), "forget-all", "");
    assert_eq!(
        receiver(0).paired,
        a.paired,
        "previous USB session cannot clear the current one"
    );
    send(&receiver(0), -1, current, "forget-all", "");
    assert_eq!(receiver(0).paired, 0);
    assert_eq!(receiver(1).paired, b.paired);
    send(&b, 0, tracker.pair_id, "forget", "");
    assert!(!row(&receiver(1), 0).paired);
    assert_eq!(receiver(1).paired, b.paired - 1);
    assert!(row(&receiver(1), 1).paired);
}
