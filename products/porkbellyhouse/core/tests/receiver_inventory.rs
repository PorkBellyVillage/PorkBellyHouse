use porkbellyhouse_core::{ReceiverInventory, ReceiverSnapshot, SlotSnapshot};

fn sample(capacity: usize, name: &str, online: bool, loss: Option<f32>) -> ReceiverSnapshot {
    let empty = SlotSnapshot {
        paired: false,
        online: false,
        device_name: None,
        packet_loss_percent: None,
    };
    let mut slots = vec![empty; capacity];
    slots[0] = SlotSnapshot {
        paired: true,
        online,
        device_name: Some(name.into()),
        packet_loss_percent: loss,
    };
    ReceiverSnapshot { slots }
}

#[test]
fn slot_zero_belongs_to_its_receiver() {
    let mut inventory = ReceiverInventory::default();
    let a = inventory.attach("SIM-001A");
    let b = inventory.attach("SIM-001B");
    assert!(inventory.update(&a, sample(10, "Tracker A", false, None)));
    assert!(inventory.update(&b, sample(8, "Tracker B", true, Some(0.0))));

    let a0 = inventory.slot(a.serial(), 0).unwrap();
    let b0 = inventory.slot(b.serial(), 0).unwrap();
    assert_eq!(a0.device_name.as_deref(), Some("Tracker A"));
    assert!(a0.paired && !a0.online);
    assert_eq!(a0.packet_loss_percent, None);
    assert_eq!(b0.device_name.as_deref(), Some("Tracker B"));
    assert_eq!(b0.packet_loss_percent, Some(0.0));
    assert!(!inventory.slot(a.serial(), 9).unwrap().paired);
    assert!(inventory.slot(b.serial(), 8).is_none());
    assert!(inventory.detach(&a));
    assert!(inventory.update(&b, sample(8, "Tracker B", true, Some(0.4))));
    assert_eq!(inventory.connected().count(), 1);
    assert_eq!(
        inventory.slot(b.serial(), 0).unwrap().packet_loss_percent,
        Some(0.4)
    );
}

#[test]
fn reconnect_discards_late_samples_and_disconnects() {
    let mut inventory = ReceiverInventory::default();
    let old = inventory.attach("SIM-001A");
    assert!(inventory.update(&old, sample(10, "First", true, Some(0.0))));
    assert!(inventory.detach(&old));
    assert!(!inventory.update(&old, sample(10, "Late", false, None)));
    let current = inventory.attach(old.serial());
    assert_eq!(inventory.connected().next(), Some((current.serial(), None)));
    assert!(inventory.update(&current, sample(10, "Current", true, Some(0.2))));
    assert!(!inventory.update(&old, sample(10, "Late", false, None)));
    assert!(!inventory.detach(&old));
    assert_eq!(
        inventory
            .slot(current.serial(), 0)
            .unwrap()
            .device_name
            .as_deref(),
        Some("Current")
    );
}
