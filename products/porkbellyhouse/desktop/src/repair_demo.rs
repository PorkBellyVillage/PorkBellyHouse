//! Simulated installer events. The UI only consumes the phase and reported progress.
use crate::{RepairPhase, Workbench};
use slint::{ComponentHandle, Timer};
use std::time::Duration;

fn after(ui: &Workbench, ms: u64, phase: RepairPhase, next: impl FnOnce(Workbench) + 'static) {
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_millis(ms), move || {
        if let Some(ui) = weak.upgrade() {
            if ui.get_scenario() != 5 && ui.get_repair_phase() == phase {
                next(ui);
            }
        }
    });
}

fn transition(ui: &Workbench, phase: RepairPhase, next: RepairPhase) {
    ui.set_repair_phase(phase);
    after(ui, 900, phase, move |ui| ui.set_repair_phase(next));
}

// Write the simulated version record in chunks and read it back. Progress measures bytes
// copied, independently of animation preferences and which page is currently visible.
fn write_chunk(ui: Workbench, package: Vec<u8>, mut installed: Vec<u8>) {
    let end = (installed.len() + package.len().div_ceil(10)).min(package.len());
    installed.extend_from_slice(&package[installed.len()..end]);
    ui.set_repair_percent((100 * end / package.len()) as i32);
    after(&ui, 210, RepairPhase::Writing, move |ui| {
        if installed.len() < package.len() {
            write_chunk(ui, package, installed);
        } else {
            ui.set_repair_phase(RepairPhase::Verifying);
            after(&ui, 900, RepairPhase::Verifying, move |ui| {
                ui.set_repair_phase(if installed == package {
                    ui.set_demo_stock(ui.get_repair_removing());
                    RepairPhase::Complete
                } else {
                    RepairPhase::Failed
                });
            });
        }
    });
}

pub fn advance(ui: &Workbench) {
    if ui.get_scenario() == 5 {
        return;
    }
    let removing = ui.get_route() == "uninstall";
    if ui.get_repair_removing() != removing {
        if ui.get_driver_running() { return; }
        ui.set_repair_removing(removing);
        ui.set_repair_phase(RepairPhase::Idle);
    }
    match ui.get_repair_phase() {
        RepairPhase::Idle | RepairPhase::Failed => {
            ui.set_repair_percent(-1);
            if removing && ui.get_demo_stock() {
                ui.set_repair_reason("already_stock".into());
                transition(ui, RepairPhase::Detecting, RepairPhase::Complete);
            } else {
                ui.set_repair_reason("".into());
                transition(ui, RepairPhase::Detecting, RepairPhase::Blocked);
            }
        }
        RepairPhase::Blocked => transition(&ui, RepairPhase::Closing, RepairPhase::Closed),
        RepairPhase::Closed => transition(&ui, RepairPhase::Rechecking, RepairPhase::Ready),
        _ => {}
    }
}
pub fn install(ui: &Workbench) {
    if ui.get_scenario() == 5 || ui.get_repair_phase() != RepairPhase::Ready {
        return;
    }
    ui.set_repair_phase(RepairPhase::BackingUp);
    after(&ui, 750, RepairPhase::BackingUp, |ui| {
        let package = if ui.get_repair_removing() { "SteamVR Lighthouse".to_string() } else { format!("PorkBellyHouse v{}", ui.get_version()) }.into_bytes();
        ui.set_repair_phase(RepairPhase::Writing);
        write_chunk(ui, package, Vec::new());
    });
}
