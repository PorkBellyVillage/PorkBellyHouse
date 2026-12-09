use super::*;
use pbh_native_reader::Batch;
use serde_json::{json, Value};
use slint::Model;

fn unit(serial: &str, generation: u64, size: usize) -> Value {
    let mut rows = vec![json!({"paired":false,"online":false,"pair":""}); size];
    rows[0] = json!({"paired":true,"online":true,"pair":serial,"device":"Tracker","serial":"LHR-test","source":"driver","loss":0.0});
    json!({"serial":serial,"generation":generation,"ready":true,"error":"","board":"Holyiot 21017","slots":rows})
}
fn batch(driver: &str, receivers: Vec<Value>) -> Batch {
    Batch::decode(&serde_json::to_vec(&json!({"schema":1,"driver":driver,"receivers":receivers,
        "maintenance":{"installed":"openhouse","path":"X:/SteamVR","version":"1.0","processes":["steam.exe"],"error":""},
        "future_field":42})).unwrap()).unwrap()
}

// Runs on the same headless Slint window as the rest of the review path.
pub(super) fn replay(ui: &Workbench) {
    let (a, b, c) = ("OHDG-12345678A", "OHDG-12345678B", "OHDG-third");
    let mut live = live::Live::default();
    ui.set_scenario(5);
    ui.set_receivers(live.models.clone().into());
    live.apply(
        ui,
        batch("live", vec![unit(a, 1, 10), unit(b, 2, 8), unit(c, 3, 8)]),
    );
    assert_eq!((ui.get_live_count(), ui.get_live_online()), (3, 3));
    let r = live.models.row_data(1).unwrap();
    assert_eq!(r.slots.row_count(), 8);
    assert_eq!(r.slots.row_data(0).unwrap().loss, "0.0");
    assert_eq!(r.slots.row_data(0).unwrap().signal, "—");
    ui.invoke_prepare_filter();
    assert_eq!(ui.get_live_filter_options().row_count(), 4);
    ui.invoke_pair_action(r.serial.clone(), "start".into(), 1);
    assert!(!live.models.row_data(1).unwrap().pairing);
    live.apply(ui, batch("stale", vec![unit(c, 3, 8), unit(b, 2, 8)]));
    assert!(!live.models.row_data(0).unwrap().connected);
    assert_eq!(live.models.row_data(1).unwrap().slots, r.slots);
    assert_eq!(ui.get_native_state(), "stale");
    let mut denied = unit(a, 4, 10);
    denied["ready"] = false.into();
    denied["error"] = "USB".into();
    denied["slots"] = json!([]);
    live.apply(ui, batch("offline", vec![unit(b, 2, 8), denied]));
    assert!(live.models.row_data(0).unwrap().denied);
    assert_eq!(live.models.row_data(1).unwrap().slots, r.slots);
    assert_eq!(ui.get_install_path(), "X:/SteamVR");
    ui.set_repair_phase(RepairPhase::Idle);
    ui.invoke_advance_repair();
    ui.invoke_install_repair();
    assert_eq!(ui.get_repair_phase(), RepairPhase::Idle);
    live.apply(ui, batch("offline", vec![]));
    assert_eq!(ui.get_live_count(), 0);
    assert_eq!(ui.get_install_version(), "1.0");

    let mut active = unit(a, 6, 10);
    active["firmware"] = 56.into();
    active["pairing"] = true.into();
    active["pair_target"] = 3.into();
    active["pair_seconds"] = 42.into();
    active["job"] = json!({"phase":"waiting","action":"start","slot":3,"reason":""});
    let mut legacy = unit(b, 2, 8);
    legacy["firmware"] = 3.into();
    let mut frame = batch("offline", vec![active, legacy]);
    frame.operations = true;
    frame.repair = serde_json::from_value(json!({"phase":"blocked","reason":"","detail":"","path":"X:/SteamVR","processes":["steam.exe"]})).unwrap();
    live.apply(ui, frame);
    let selected = live.models.row_data(0).unwrap();
    assert!(ui.get_operations() && ui.get_work_active() && selected.pairing);
    assert_eq!((selected.pair_target, selected.pair_seconds), (3, 42));
    assert_eq!(
        selected
            .pair_choices
            .iter()
            .map(|c| c.value)
            .collect::<Vec<_>>(),
        vec![-1, 1, 2, 3, 4, 5, 6, 7, 8, 9]
    );
    let other = live.models.row_data(1).unwrap();
    assert!(other.first_free_only && !other.pairing);
    assert_eq!(other.pair_choices.row_count(), 1);
    assert_eq!(ui.get_repair_phase(), RepairPhase::Blocked);
    assert_eq!(ui.get_repair_processes().row_data(0).unwrap(), "steam.exe");
    let mut finished = unit(a, 6, 10);
    finished["slots"][3] = json!({"paired":true,"online":true,"pair":"new-device"});
    finished["job"] = json!({"phase":"complete","action":"start","slot":3,"reason":""});
    let mut frame = batch("offline", vec![finished, unit(b, 2, 8)]);
    frame.operations = true;
    frame.repair = serde_json::from_value(
        json!({"phase":"failed","reason":"verify","detail":"","path":"X:/SteamVR","processes":[]}),
    )
    .unwrap();
    live.apply(ui, frame);
    let selected = live.models.row_data(0).unwrap();
    assert_eq!(selected.notice, PairNotice::Complete);
    assert_eq!(selected.notice_slot, "03");
    assert_eq!(selected.paired, 2);
    assert_eq!(live.models.row_data(1).unwrap().paired, 1);
    assert_eq!(ui.get_repair_phase(), RepairPhase::Failed);
    assert_eq!(ui.get_repair_reason(), "verify");
    assert!(!ui.get_work_active());
}
