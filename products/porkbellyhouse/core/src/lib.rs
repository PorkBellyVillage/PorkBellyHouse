//! Read model shared by the receiver overview and the native adapter.

use std::collections::BTreeMap;

/// Issued once at USB attachment. A serial alone cannot identify a connection
/// after the receiver is unplugged and reattached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiverSession {
    serial: String,
    generation: u64,
}

impl ReceiverSession {
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn serial(&self) -> &str {
        &self.serial
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SlotSnapshot {
    pub paired: bool,
    pub online: bool,
    pub device_name: Option<String>,
    pub packet_loss_percent: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReceiverSnapshot {
    /// One entry per physical slot, including empty slots, indexed from zero.
    pub slots: Vec<SlotSnapshot>,
}

#[derive(Default)]
pub struct ReceiverInventory {
    last_generation: u64,
    receivers: BTreeMap<String, ConnectedReceiver>,
}

struct ConnectedReceiver {
    generation: u64,
    snapshot: Option<ReceiverSnapshot>,
    read_error: Option<ReadError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    PermissionDenied,
    ReadFailed,
}

impl ReceiverInventory {
    /// Called by the discovery owner for each new attachment with a known full serial.
    pub fn attach(&mut self, serial: &str) -> ReceiverSession {
        self.last_generation = self
            .last_generation
            .checked_add(1)
            .expect("session ID exhausted");
        let generation = self.last_generation;
        self.receivers.insert(
            serial.to_owned(),
            ConnectedReceiver {
                generation,
                snapshot: None,
                read_error: None,
            },
        );
        ReceiverSession {
            serial: serial.to_owned(),
            generation,
        }
    }

    /// Apply ordered samples from the discovery owner, discarding old-session results.
    pub fn update(&mut self, source: &ReceiverSession, snapshot: ReceiverSnapshot) -> bool {
        let Some(receiver) = self.receivers.get_mut(source.serial()) else {
            return false;
        };
        if receiver.generation != source.generation {
            return false;
        }
        receiver.snapshot = Some(snapshot);
        receiver.read_error = None;
        true
    }

    pub fn read_failed(&mut self, source: &ReceiverSession, error: ReadError) -> bool {
        let Some(receiver) = self
            .receivers
            .get_mut(source.serial())
            .filter(|r| r.generation == source.generation)
        else {
            return false;
        };
        receiver.snapshot = None;
        receiver.read_error = Some(error);
        true
    }

    pub fn read_error(&self, serial: &str) -> Option<ReadError> {
        self.receivers.get(serial)?.read_error
    }

    pub fn detach(&mut self, source: &ReceiverSession) -> bool {
        if self
            .receivers
            .get(source.serial())
            .is_some_and(|receiver| receiver.generation == source.generation)
        {
            self.receivers.remove(source.serial());
            return true;
        }
        false
    }

    /// Every connected receiver is enumerable even while waiting for its first sample.
    pub fn connected(&self) -> impl Iterator<Item = (&str, Option<&ReceiverSnapshot>)> {
        self.receivers
            .iter()
            .map(|(serial, receiver)| (serial.as_str(), receiver.snapshot.as_ref()))
    }

    pub fn slot(&self, serial: &str, index: usize) -> Option<&SlotSnapshot> {
        self.receivers
            .get(serial)?
            .snapshot
            .as_ref()?
            .slots
            .get(index)
    }
}
