#![recursion_limit = "256"]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod appearance;
mod demo;
mod diagnostics5;
mod dashboard;
mod firmware5;
mod firmware_guides;
mod spatial5;
mod room_map;
mod language;
mod live;
#[cfg(test)]
mod live_bench;
#[cfg(test)]
mod live_test;
#[cfg(test)]
mod native_test;
mod preferences;
mod queue_inbox;
mod product;
mod launch;
mod release_update;
mod release_ui;
mod update_url;
mod repair_demo;
mod tuning;
slint::include_modules!();

use slint::{ComponentHandle, Timer, TimerMode, VecModel};
use std::{cell::RefCell, rc::Rc, time::Duration};

// Capture every physical slot, including gaps; a reused index cannot silently change the confirmation target.
fn pairing_signature(slots: &slint::ModelRc<SlotRow>) -> String {
    use slint::Model;
    let ids: Vec<String> = slots
        .iter()
        .map(|s| {
            if s.paired {
                s.pair_id.to_string()
            } else {
                String::new()
            }
        })
        .collect();
    serde_json::to_string(&ids).expect("serializing pairing IDs")
}

struct WorkbenchSession {
    ui: Workbench,
    _readings: Timer,
    _tools: Timer,
    _firmware: Timer,
    _diagnostics: Timer,
    _dashboard: dashboard::Session,
    _live_updates: Rc<Timer>,
}
impl WorkbenchSession {
    fn new(settings: Option<std::path::PathBuf>) -> Result<Self, slint::PlatformError> {
        let session = Self::with_motion_preference(settings, appearance::reduced_motion)?;
        if !std::env::args_os().any(|arg| arg == "--demo") {
            session.ui.invoke_set_scenario(5);
        }
        Ok(session)
    }

    fn with_motion_preference(
        settings: Option<std::path::PathBuf>,
        reduced_motion: fn() -> bool,
    ) -> Result<Self, slint::PlatformError> {
        let ui = Workbench::new()?;
        let weak = ui.as_weak();
        ui.global::<RepeaterView>().on_open_firmware(move |key| {
            if let Some(ui) = weak.upgrade() { ui.invoke_show_queue(key); }
        });
        ui.global::<Plots>()
            .on_trace(|samples, width, height, ceiling| {
                use slint::Model;
                use std::fmt::Write;
                let mut path = String::new();
                let start = 60usize.saturating_sub(samples.row_count());
                for (i, sample) in samples.iter().enumerate() {
                    let x = (start + i) as f32 * width / 59.0;
                    let y = (1.0 - (sample / ceiling.max(1.0)).clamp(0.0, 1.0)) * height;
                    write!(
                        &mut path,
                        "{}{x:.1} {y:.1} ",
                        if i == 0 { 'M' } else { 'L' }
                    )
                    .unwrap();
                }
                path.into()
            });
        let dashboard = dashboard::wire(&ui, settings.as_deref());
        let prefs = Rc::new(RefCell::new(preferences::Preferences::load(
            settings.as_deref(),
        )));
        let save = {
            let prefs = prefs.clone();
            Rc::new(move || {
                if let Some(path) = &settings {
                    if let Err(err) = prefs.borrow().save(path) {
                        eprintln!("Saving workbench preferences: {err}");
                    }
                }
            })
        };
        ui.set_language_choices(language::Language::choices());
        prefs
            .borrow()
            .language
            .apply(&ui)
            .map_err(|e| slint::PlatformError::Other(e.to_string()))?;
        ui.set_expand_first(prefs.borrow().expand_first);
        ui.set_slot_empty(prefs.borrow().slot_empty);
        ui.set_overview_empty(prefs.borrow().overview_empty);
        {
            let prefs = prefs.clone();
            ui.on_empty_choice(move |key, slots, _| {
                let p = prefs.borrow();
                if slots {
                    p.empty_slots_by_receiver
                        .get(key.as_str())
                        .copied()
                        .unwrap_or(p.slot_empty)
                } else {
                    p.empty_overview_by_receiver
                        .get(key.as_str())
                        .copied()
                        .unwrap_or(p.overview_empty)
                }
            });
        }
        {
            let (prefs, save, weak) = (prefs.clone(), save.clone(), ui.as_weak());
            ui.on_remember_empty(move |key, slots, shown| {
                let mut p = prefs.borrow_mut();
                let choices = if slots {
                    &mut p.empty_slots_by_receiver
                } else {
                    &mut p.empty_overview_by_receiver
                };
                choices.insert(key.to_string(), shown);
                drop(p);
                if let Some(ui) = weak.upgrade() {
                    ui.set_empty_revision(ui.get_empty_revision().wrapping_add(1));
                }
                save();
            });
        }
        let demo = Rc::new(RefCell::new(demo::Demo::new()));
        demo.borrow_mut().set_preferences(&prefs.borrow());
        ui.set_version(env!("PBH_DRIVER_VERSION").into());
        {
            let weak = ui.as_weak();
            let prefs = prefs.clone();
            let save = save.clone();
            let demo = demo.clone();
            ui.on_choose_language(move |index| {
                let Some(ui) = weak.upgrade() else { return };
                let Some(&language) = language::Language::SUPPORTED.get(index as usize) else {
                    return;
                };
                if let Err(err) = language.apply(&ui) {
                    eprintln!("Selecting language: {err}");
                    return;
                }
                prefs.borrow_mut().language = language;
                demo.borrow_mut().set_preferences(&prefs.borrow());
                save();
            });
        }
        {
            let weak = ui.as_weak();
            let prefs = prefs.clone();
            let save = save.clone();
            ui.on_set_slot_options(move |first, slots, overview| {
                let Some(ui) = weak.upgrade() else { return };
                ui.set_expand_first(first);
                ui.set_slot_empty(slots);
                ui.set_overview_empty(overview);
                let mut p = prefs.borrow_mut();
                p.expand_first = first;
                if p.slot_empty != slots {
                    p.empty_slots_by_receiver.clear();
                }
                if p.overview_empty != overview {
                    p.empty_overview_by_receiver.clear();
                }
                p.slot_empty = slots;
                p.overview_empty = overview;
                drop(p);
                ui.set_empty_revision(ui.get_empty_revision().wrapping_add(1));
                save();
            });
        }
        let choices = appearance::themes();
        let theme_index = choices
            .iter()
            .position(|p| p.id.as_str() == prefs.borrow().theme)
            .unwrap_or(0);
        ui.set_themes(Rc::new(VecModel::from(choices)).into());
        ui.set_theme_index(theme_index as i32);
        ui.set_motion(prefs.borrow().motion);
        ui.set_reduced(reduced_motion());

        ui.set_receivers(demo.borrow().receivers.clone().into());
        let live = Rc::new(RefCell::new(live::Live::default()));
        live.borrow_mut().dashboard = Some(dashboard.recorder());

        {
            let weak = ui.as_weak();
            let prefs = prefs.clone();
            let save = save.clone();
            ui.on_choose_theme(move |index| {
                use slint::Model;
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let Some(theme) = ui.get_themes().row_data(index as usize) else {
                    return;
                };
                ui.invoke_transition_theme(index);
                prefs.borrow_mut().theme = theme.id.into();
                save();
            });
        }
        {
            let weak = ui.as_weak();
            let (prefs, save) = (prefs.clone(), save.clone());
            ui.on_set_motion(move |enabled| {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                ui.set_motion(enabled);
                prefs.borrow_mut().motion = enabled;
                save();
            });
        }
        {
            let weak = ui.as_weak();
            let demo = demo.clone();
            let live = live.clone();
            ui.on_set_scenario(move |scenario| {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                if !(0..=5).contains(&scenario)
                    || (ui.get_scenario() == 5 && (ui.get_work_active() || ui.get_tool_busy() || live.borrow().workspace_busy() || ui.global::<Diagnostics5>().get_exclusive()))
                {
                    return;
                }
                if scenario == 5 || ui.get_scenario() == 5 {
                    ui.set_filter(0);
                    ui.set_operations(false);
                    ui.set_work_active(false);
                    ui.set_workspace_busy(false);
                    ui.set_repair_detail("".into());
                    ui.set_repair_reason("".into());
                    ui.set_repair_percent(-1);
                    if ui.get_route() == "detail" {
                        ui.invoke_go_back();
                    }
                    ui.set_repair_phase(RepairPhase::Idle);
                    let recorder = live.borrow().dashboard.clone();
                    *live.borrow_mut() = live::Live::default();
                    live.borrow_mut().dashboard = recorder;
                }
                if scenario == 5 {
                    let mut source = live.borrow_mut();
                    ui.set_receivers(source.models.clone().into());
                    ui.set_native_state("starting".into());
                    ui.set_live_count(0);
                    ui.set_live_paired(0);
                    ui.set_live_online(0);
                    ui.set_install_kind("".into());
                    ui.set_busy_processes("".into());
                    ui.set_install_path("".into());
                    ui.set_install_version("".into());
                    source.start();
                } else {
                    demo.borrow_mut().connect(scenario);
                    ui.set_receivers(demo.borrow().receivers.clone().into());
                }
                ui.set_scenario(scenario);
                if ui.get_route() == "detail" && !ui.get_detail_connected() {
                    ui.invoke_go_back();
                }
            });
        }
        {
            let demo = demo.clone();
            let live = live.clone();
            let weak = ui.as_weak();
            ui.on_pair_action(move |serial, action, target| {
                let Some(ui) = weak.upgrade() else { return };
                if ui.get_scenario() == 5 {
                    if matches!(action.as_str(), "start" | "stop") {
                        live.borrow_mut().command(
                            &ui,
                            serial.as_str(),
                            action.as_str(),
                            target,
                            "",
                            "",
                        );
                    }
                } else {
                    demo.borrow_mut()
                        .pair_action(serial.as_str(), action.as_str(), target);
                }
            });
        }
        {
            use slint::Model;
            ui.on_alias_byte_count(|value| value.trim().len() as i32);
            let (live, demo, weak) = (live.clone(), demo.clone(), ui.as_weak());
            let (prefs, save) = (prefs.clone(), save.clone());
            ui.on_slot_operation(move |serial, session, slot, pair, action, value| {
                let Some(ui) = weak.upgrade() else { return };
                let real = ui.get_scenario() == 5;
                let Some(receiver) = ui.get_receivers().iter().find(|r| {
                    r.serial == serial
                        && r.session_key == session
                        && r.connected
                        && !r.denied
                        && !r.pending
                        && !r.pairing
                        && !r.command_busy
                }) else {
                    return;
                };
                if real && !ui.get_operations() {
                    return;
                }
                let row = usize::try_from(slot)
                    .ok()
                    .and_then(|i| receiver.slots.row_data(i));
                let target = row
                    .as_ref()
                    .filter(|r| r.paired && !pair.is_empty() && r.pair_id == pair);
                let value = value.trim();
                let command = match action.as_str() {
                    "forget-all"
                        if slot == -1
                            && receiver.bulk_count > 0
                            && !pair.is_empty()
                            && receiver.bulk_signature == pair =>
                    {
                        "forget-all"
                    }
                    "pair-slot"
                        if !receiver.first_free_only && row.as_ref().is_some_and(|r| !r.paired) =>
                    {
                        "start"
                    }
                    "replace" if target.is_some() && !receiver.first_free_only => "replace",
                    "forget" if target.is_some() => "unpair",
                    "alias"
                        if target.is_some()
                            && !value.chars().any(char::is_control)
                            && value.len() <= receiver.alias_byte_limit.max(0) as usize =>
                    {
                        "alias"
                    }
                    "off" if target.is_some_and(|r| r.online) => "power-off",
                    "identify" if target.is_some_and(|r| r.online) => "identify",
                    _ => return,
                };
                if real {
                    live.borrow_mut().command(
                        &ui,
                        serial.as_str(),
                        command,
                        slot,
                        pair.as_str(),
                        value,
                    );
                } else if demo
                    .borrow_mut()
                    .slot_operation(serial.as_str(), command, slot, value)
                    && command == "alias"
                {
                    let mut preferences = prefs.borrow_mut();
                    if value.is_empty() {
                        preferences.demo_aliases.remove(pair.as_str());
                    } else {
                        preferences
                            .demo_aliases
                            .insert(pair.to_string(), value.to_owned());
                    }
                    drop(preferences);
                    save();
                }
            });
        }
        {
            use slint::Model;
            let (live, demo, weak) = (live.clone(), demo.clone(), ui.as_weak());
            ui.on_forget(move |serial, generation, slot, pair| {
                let Some(ui) = weak.upgrade() else { return };
                if slot < 0 || pair.is_empty() {
                    return;
                }
                let Some(unit) = ui.get_receivers().iter().find(|r| {
                    r.serial == serial && r.session_key == generation && r.connected && !r.denied
                }) else {
                    return;
                };
                if !unit
                    .slots
                    .row_data(slot as usize)
                    .is_some_and(|s| s.paired && s.pair_id == pair)
                {
                    return;
                }
                if ui.get_scenario() == 5 {
                    live.borrow_mut().command(
                        &ui,
                        serial.as_str(),
                        "unpair",
                        slot,
                        pair.as_str(),
                        "",
                    );
                } else {
                    demo.borrow_mut()
                        .pair_action(serial.as_str(), "unpair", slot);
                    ui.invoke_go_back();
                }
            });
        }
        {
            let (live, weak) = (live.clone(), ui.as_weak());
            ui.on_advance_repair(move || {
                let Some(ui) = weak.upgrade() else { return };
                if ui.get_scenario() == 5 {
                    live.borrow_mut().repair(&ui, false);
                } else {
                    repair_demo::advance(&ui);
                }
            });
        }
        {
            let (live, weak) = (live.clone(), ui.as_weak());
            ui.on_install_repair(move || {
                let Some(ui) = weak.upgrade() else { return };
                if ui.get_scenario() == 5 {
                    live.borrow_mut().repair(&ui, true);
                } else {
                    repair_demo::install(&ui);
                }
            });
        }
        let weak = ui.as_weak();
        ui.on_prepare_filter(move || {
            use slint::Model;
            let Some(ui) = weak.upgrade() else { return };
            let mut options = vec![MenuChoice {
                value: 0,
                label: ui.invoke_filter_caption(0),
            }];
            for (i, _) in ui
                .get_receivers()
                .iter()
                .enumerate()
                .filter(|(_, r)| r.connected)
            {
                let n = i as i32 + 1;
                options.push(MenuChoice {
                    value: n,
                    label: ui.invoke_filter_caption(n),
                });
            }
            ui.set_live_filter_options(Rc::new(VecModel::from(options)).into());
        });
        spatial5::wire(&ui, live.clone());
        let firmware = firmware5::wire(&ui, live.clone());
        let diagnostics = diagnostics5::wire(&ui, live.clone());
        let (tools, publish_radio_demo) = tuning::wire(&ui, live.clone());
        let readings = Timer::default();
        let weak = ui.as_weak();
        readings.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_reduced(reduced_motion());
                if ui.get_scenario() != 5 {
                    demo.borrow_mut().advance();
                    publish_radio_demo(&ui);
                }
            }
        });
        let live_updates = Rc::new(Timer::default());
        let updates = Rc::downgrade(&live_updates);
        let weak = ui.as_weak();
        live_updates.start(TimerMode::Repeated, Duration::from_millis(200), move || {
            let Some(ui) = weak.upgrade() else { return };
            let live_mode = ui.get_scenario() == 5;
            if let Some(timer) = updates.upgrade() {
                let scan_page = live_mode && ui.get_route() == "channels" && ui.get_tool_busy();
                let interval = Duration::from_millis(if scan_page { 40 } else { 200 });
                if timer.interval() != interval { timer.set_interval(interval); }
            }
            if live_mode {
                let spectrum_changed = live.borrow_mut().tick(&ui);
                ui.set_workspace_busy(live.borrow().workspace_busy());
                if spectrum_changed { ui.invoke_refresh_tools(); }
                if ui.get_route() == "detail" && !ui.get_detail_connected() {
                    ui.invoke_go_back();
                }
            }
            if matches!(ui.get_route().as_str(), "room" | "bases" | "devices") {
                spatial5::refresh(&ui, &live.borrow());
            }
        });
        Ok(Self {
            ui,
            _firmware: firmware,
            _diagnostics: diagnostics,
            _dashboard: dashboard,
            _readings: readings,
            _tools: tools,
            _live_updates: live_updates,
        })
    }
}
fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.iter().any(|a| a=="--version") {println!("PorkBellyHouse {} (driver {})",env!("CARGO_PKG_VERSION"),env!("PBH_DRIVER_VERSION"));return Ok(());}
    if args.iter().any(|a| a=="--help") {println!("PorkBellyHouse [--demo | --overview | --log | --maintenance | --install | --repair | --uninstall | --update | --dongles [--device SERIAL] | --auto | --url LINK]");return Ok(());}
    let target=launch::Request::from_args(&args);
    if !args.is_empty() && target.is_none() && args!=[std::ffi::OsString::from("--demo")]{return Err(slint::PlatformError::Other("Invalid workbench arguments".into()));}
    let settings = preferences::path();
    let dir = settings.as_ref().map(|p| p.with_file_name("firmware-links"));
    let inbox = if args.iter().any(|a| a == "--demo") { None } else if let Some(dir) = &dir {
        match queue_inbox::Inbox::open(dir) {
            Ok(None) => {
                let request=target.as_ref().unwrap_or(&launch::Request::Page("overview")).encode();
                queue_inbox::Inbox::send(dir,&request).map_err(|e|slint::PlatformError::Other(e.to_string()))?;return Ok(());
            }
            Ok(owner) => owner,
            Err(_) => None,
        }
    } else { None };
    #[cfg(windows)]
    {
        use slint::winit_030::winit::{
            platform::windows::{IconExtWindows, WindowAttributesExtWindows},
            window::Icon,
        };
        let taskbar_icon = Icon::from_resource(1, None)
            .map_err(|err| slint::PlatformError::Other(format!("Load taskbar icon: {err}")))?;
        slint::BackendSelector::new()
            .with_winit_window_attributes_hook(move |attrs| {
                attrs.with_taskbar_icon(Some(taskbar_icon.clone()))
            })
            .select()?;
    }
    let session = WorkbenchSession::new(settings)?;
    let (release_timer,restart)=release_ui::wire(&session.ui);
    if let Some(request)=target {open_request(&session.ui,request);}
    let links = Timer::default();
    if let Some(inbox) = inbox {
        let weak = session.ui.as_weak();
        links.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            let Some(ui) = weak.upgrade() else { return };
            if !ui.get_overlay().is_empty() || (ui.get_scenario() != 5 && (ui.get_work_active() || ui.get_tool_busy() || ui.global::<Firmware5>().get_working())) { return; }
            if let Some(request) = inbox.next() {
                if ui.get_scenario() != 5 { ui.invoke_set_scenario(5); }
                open_request(&ui,request);
                ui.window().set_minimized(false);
                let _ = ui.show();
            }
        });
    }
    session.ui.run()?;
    drop(links);drop(release_timer);drop(session);
    if restart.get() {
        let path=std::env::current_exe().ok().and_then(|p|product::root_for_runtime(p.parent()?).map(|root|root.join(product::binary("PorkBellyHouse")))).ok_or_else(||slint::PlatformError::Other("Missing product launcher".into()))?;
        std::process::Command::new(path).spawn().map_err(|e|slint::PlatformError::Other(e.to_string()))?;
    }
    Ok(())
}
fn open_request(ui:&Workbench,request:launch::Request){
    match request {
        launch::Request::Page(route)=>{
            ui.invoke_navigate(route.into());
            if route == "settings" {
                let updates = ui.global::<ProductUpdate>();
                if matches!(updates.get_phase().as_str(), "" | "current" | "error") {
                    updates.invoke_act();
                }
            }
        }
        launch::Request::Queue{serial,automatic}=>{
            ui.invoke_show_queue(serial.clone().into());
            if automatic {ui.global::<Firmware5>().invoke_automatic(serial.into());}
        }
    }
}
