//! Opt-in Windows acceptance run with the release reader beside the test binary.
use super::native_test::TestDisplay;
use super::*;
use slint::platform::{
    software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    WindowEvent,
};
use slint::{LogicalPosition, Model, PhysicalSize};
use std::{cell::Cell, time::Instant};

#[test]
#[ignore = "requires two physical receivers and the packaged reader beside the test binary"]
fn both_deep_scan_charts_redraw_between_the_first_and_last_sweep() {
    use std::{
        collections::{hash_map::DefaultHasher, BTreeSet},
        hash::{Hash, Hasher},
    };
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(Duration::from_secs(1)));
    slint::platform::set_platform(Box::new(TestDisplay {
        surface: surface.clone(),
        time: clock.clone(),
    }))
    .unwrap();
    let session = WorkbenchSession::with_motion_preference(None, || false).unwrap();
    let ui = &session.ui;
    ui.invoke_set_scenario(5);
    ui.show().unwrap();
    surface.set_size(PhysicalSize::new(1250, 870));
    ui.invoke_navigate("channels".into());
    let start = Instant::now();
    let tick = || {
        std::thread::sleep(Duration::from_millis(20));
        clock.set(Duration::from_secs(1) + start.elapsed());
        slint::platform::update_timers_and_animations();
    };
    let g = ui.global::<ChannelData>();
    while start.elapsed() < Duration::from_secs(15) {
        tick();
        if g.get_units().row_count() == 2
            && g.get_units()
                .iter()
                .all(|u| u.scan_controls.row_data(1).is_some_and(|b| b.available))
        {
            break;
        }
    }
    assert_eq!(g.get_units().row_count(), 2);
    ui.invoke_tool_action("[\"tab\",\"\",\"2\"]".into());
    let settle = Instant::now();
    while settle.elapsed() < Duration::from_millis(400) {
        tick();
    }
    ui.window().take_snapshot().unwrap();
    for _ in 0..2 {
        // The prototype puts a one-line command acknowledgement above the toolbar.
        let toolbar_offset = if g.get_operation_notice().is_empty() { 0. } else { 36. };
        let position = LogicalPosition::new(919., 219. + toolbar_offset);
        surface.dispatch_event(WindowEvent::PointerMoved { position });
        surface.dispatch_event(WindowEvent::PointerPressed {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
        surface.dispatch_event(WindowEvent::PointerReleased {
            position,
            button: slint::platform::PointerEventButton::Left,
        });
        assert!(
            g.get_units().iter().all(|unit| !unit.scan_controls.row_data(1).unwrap().available),
            "batch button did not start both scans: {}",
            g.get_operations_state()
        );
        let mut plots = [BTreeSet::new(), BTreeSet::new()];
        let until = Instant::now() + Duration::from_secs(95);
        loop {
            tick();
            let image = ui.window().take_snapshot().unwrap();
            for (i, u) in g.get_units().iter().enumerate() {
                assert!(!u.scan_failed, "{}", u.scan_status);
                if !u.bins.iter().any(|b| b.mean >= 0.) {
                    continue;
                }
                let left = if i == 0 { 255 } else { 780 };
                let mut hash = DefaultHasher::new();
                // Only the spectrum bars, excluding titles, elapsed time, and buttons.
                for y in 535..599 {
                    let offset = y * image.width() as usize + left;
                    image.as_bytes()[offset * 4..(offset + 390) * 4].hash(&mut hash);
                }
                plots[i].insert(hash.finish());
            }
            if g.get_units()
                .iter()
                .all(|u| u.scan_status.ends_with("12 / 12") && u.scan_controls.row_data(1).unwrap().available)
            {
                break;
            }
            assert!(
                Instant::now() < until,
                "timed out: {:?}",
                g.get_units()
                    .iter()
                    .map(|u| u.scan_status)
                    .collect::<Vec<_>>()
            );
        }
        assert!(
            plots.iter().all(|set| set.len() >= 2),
            "spectrum pixels did not change"
        );
        eprintln!(
            "Both receivers reached 12 / 12; distinct measured graph frames: {}, {}",
            plots[0].len(),
            plots[1].len()
        );
    }
}

#[test]
#[ignore = "needs two physical Doorman dongles and the packaged pbh-reader"]
fn two_live_dongles_at_150_percent() {
    let surface = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    let clock = Rc::new(Cell::new(Duration::from_secs(1)));
    slint::platform::set_platform(Box::new(TestDisplay {
        surface: surface.clone(),
        time: clock.clone(),
    }))
    .unwrap();
    let session = WorkbenchSession::with_motion_preference(None, || false).unwrap();
    let ui = &session.ui;
    ui.set_expand_first(true);
    ui.invoke_set_scenario(5);
    ui.show().unwrap();
    surface.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
    surface.set_size(PhysicalSize::new(1875, 1305));
    let start = Instant::now();
    let mut next_press = Duration::from_secs(3);
    let mut samples = vec![];
    let mut observed = std::collections::BTreeMap::new();
    let mut previous = Vec::new();
    let mut rendered = vec![slint::Rgb8Pixel::default(); 1875 * 1305];
    let pointer = LogicalPosition::new(1040., 30.);
    let duration = std::env::var("PBH_BENCH_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(600);
    while start.elapsed() < Duration::from_secs(duration) {
        clock.set(Duration::from_secs(1) + start.elapsed());
        slint::platform::update_timers_and_animations();
        let ids: Vec<_> = ui
            .get_receivers()
            .iter()
            .filter(|r| r.connected && !r.pending && !r.denied)
            .map(|r| {
                if let Some((idx, old_rows)) = observed.get(r.serial.as_str()) {
                    assert_eq!(ui.get_receivers().row_data(*idx).unwrap().serial, r.serial);
                    assert_eq!(old_rows, &r.slots, "lost the expanded receiver's row model");
                } else {
                    let i = ui
                        .get_receivers()
                        .iter()
                        .position(|x| x.serial == r.serial)
                        .unwrap();
                    observed.insert(r.serial.to_string(), (i, r.slots.clone()));
                }
                r.serial.to_string()
            })
            .collect();
        if ids != previous {
            println!("{:.1}s  devices {:?}", start.elapsed().as_secs_f32(), ids);
            previous = ids;
        }
        if start.elapsed() >= next_press {
            let t = Instant::now();
            let was_open = ui.get_overlay() == "appearance";
            let pos = if was_open {
                LogicalPosition::new(260., 150.)
            } else {
                pointer
            };
            surface.dispatch_event(WindowEvent::PointerMoved { position: pos });
            for e in [
                WindowEvent::PointerPressed {
                    position: pos,
                    button: slint::platform::PointerEventButton::Left,
                },
                WindowEvent::PointerReleased {
                    position: pos,
                    button: slint::platform::PointerEventButton::Left,
                },
            ] {
                surface.dispatch_event(e);
            }
            assert_ne!(ui.get_overlay() == "appearance", was_open);
            surface.draw_if_needed(|r| {
                r.render(&mut rendered, 1875);
            });
            samples.push(t.elapsed().as_secs_f64() * 1000.);
            next_press += Duration::from_secs(3);
        } else {
            surface.draw_if_needed(|r| {
                r.render(&mut rendered, 1875);
            });
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    samples.sort_by(f64::total_cmp);
    assert!(observed.len() >= 2);
    let p95 = samples[(samples.len() * 95).div_ceil(100) - 1];
    println!(
        "Receivers {}, samples {}, input-to-software-frame P95 {:.2} ms",
        observed.len(),
        samples.len(),
        p95
    );
    assert!(p95 <= 100.0);
}
