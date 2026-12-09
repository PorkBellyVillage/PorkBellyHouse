//! Versioned workbench transport. The native helper owns USB and telemetry for its lifetime.
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::{
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command as ProcessCommand, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Driver {
    Live,
    Stale,
    Offline,
}
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Installation {
    Unknown,
    Missing,
    Lighthouse,
    Openhouse,
}
#[derive(Debug, Deserialize)]
pub struct Maintenance {
    pub installed: Installation,
    pub path: String,
    pub version: String,
    pub processes: Vec<String>,
    pub error: String,
}
#[derive(Debug, Deserialize)]
pub struct RadioSample {
    pub at_ms: u64,
    pub loss: Option<f32>,
    pub signal: Option<f32>,
    pub rate: Option<f32>,
}
#[derive(Debug, Deserialize)]
pub struct Slot {
    pub radio: Option<RadioSample>,
    pub paired: bool,
    pub online: bool,
    pub pair: String,
    #[serde(default)]
    pub device: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub nickname: String,
    #[serde(default)]
    pub serial: String,
    #[serde(default)]
    pub source: String,
    pub signal: Option<i32>,
    pub reverse_signal: Option<i32>,
    pub response_ms: Option<u32>,
    pub rate: Option<f32>,
    pub loss: Option<f32>,
    pub imu_hz: Option<f32>,
    pub light_hz: Option<f32>,
}
#[derive(Debug, Deserialize, Default)]
pub struct ReceiverJob {
    pub phase: String,
    pub action: String,
    pub slot: i32,
    pub reason: String,
}
#[derive(Debug, Deserialize, Default)]
pub struct RepairJob {
    #[serde(default)]
    pub removing: Option<bool>,
    #[serde(default)]
    pub intent: String,
    #[serde(default)]
    pub version: String,
    pub phase: String,
    pub path: String,
    pub reason: String,
    pub detail: String,
    pub processes: Vec<String>,
}
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Operation {
    Receiver {
        serial: String,
        generation: u64,
        slot: i32,
        pair: String,
        action: String,
        value: String,
    },
    Tuning {
        action: String,
        #[serde(flatten)]
        args: serde_json::Value,
    },
    Workspace {
        action: String,
        args: serde_json::Value,
    },
    Repair {
        removing: bool,
        path: String,
        action: String,
    },
}
#[derive(Serialize)]
struct Command {
    id: u64,
    #[serde(flatten)]
    operation: Operation,
}

#[derive(Debug, Deserialize)]
pub struct Receiver {
    #[serde(default)]
    pub bulk_signature: String,
    #[serde(default)]
    pub bulk_count: u32,
    #[serde(default)]
    pub tuning: serde_json::Value,
    #[serde(default)]
    pub pairing: bool,
    #[serde(default)]
    pub pair_target: i32,
    #[serde(default)]
    pub pair_seconds: i32,
    #[serde(default)]
    pub job: Option<ReceiverJob>,
    pub serial: String,
    pub generation: u64,
    pub ready: bool,
    pub error: String,
    #[serde(default)]
    pub board: String,
    pub slots: Vec<Slot>,
    pub board_id: Option<i32>,
    pub firmware: Option<u32>,
    pub uptime_ms: Option<u32>,
    pub rate: Option<f32>,
    pub channels: Option<u32>,
    pub frequency: Option<u32>,
    pub reply: Option<u32>,
    pub cycle_us: Option<u32>,
    pub saturation: Option<u32>,
    pub timing: Option<i32>,
}
#[derive(Debug, Deserialize)]
pub struct Batch {
    schema: u32,
    pub radio_clock_ms: Option<u64>,
    #[serde(default)]
    pub operations: bool,
    #[serde(default)]
    pub last_command: u64,
    #[serde(default)]
    pub repair: RepairJob,
    pub driver: Driver,
    pub receivers: Vec<Receiver>,
    pub maintenance: Maintenance,
    #[serde(default)]
    pub workspace: serde_json::Value,
}
impl Batch {
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        let frame: Self = serde_json::from_slice(bytes)?;
        let mut ids = std::collections::HashSet::new();
        if frame.schema != 1
            || frame.receivers.iter().any(|r| {
                r.serial.is_empty()
                    || !ids.insert(&r.serial)
                    || r.generation == 0
                    || r.slots.len() > 10
                    || (r.ready && r.slots.is_empty())
            })
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid receiver snapshot (v1)",
            ));
        }
        Ok(frame)
    }
}

type Latest = Arc<Mutex<Option<io::Result<Batch>>>>;
struct Control {
    closed: bool,
    child: Option<Child>,
    protected_command: Option<u64>,
    firmware_in_flight: bool,
}
pub struct Reader {
    commands: SyncSender<Command>,
    next: u64,
    latest: Latest,
    control: Arc<Mutex<Control>>,
}
impl Reader {
    pub fn start(path: PathBuf) -> Self {
        let latest = Latest::default();
        let control = Arc::new(Mutex::new(Control {
            closed: false,
            child: None,
            protected_command: None,
            firmware_in_flight: false,
        }));
        let state = control.clone();
        let mailbox = latest.clone();
        let (commands, inbox) = sync_channel::<Command>(32);
        thread::spawn(move || {
            let run = || -> io::Result<()> {
                let mut cmd = ProcessCommand::new(path);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
                let mut stdin = child.stdin.take().unwrap();
                let mut stdout = BufReader::new(child.stdout.take().unwrap());
                {
                    let mut ctl = state.lock().unwrap();
                    if ctl.closed && ctl.protected_command.is_none() {
                        drop(stdin);
                        let _ = child.wait();
                        return Ok(());
                    }
                    ctl.child = Some(child);
                }
                let mut line = Vec::new();
                loop {
                    if {
                        let ctl = state.lock().unwrap();
                        ctl.closed && ctl.protected_command.is_none()
                    } {
                        return Ok(());
                    }
                    if let Ok(cmd) = inbox.try_recv() {
                        serde_json::to_writer(&mut stdin, &cmd)?;
                        stdin.write_all(b"\n")?;
                    } else {
                        stdin.write_all(b"snapshot\n")?;
                    }
                    stdin.flush()?;
                    line.clear();
                    if stdout.read_until(b'\n', &mut line)? == 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::UnexpectedEof,
                            "Reader disconnected",
                        ));
                    }
                    let frame = Batch::decode(&line)?;
                    {
                        let firmware = &frame.workspace["firmware"];
                        let owns_usb = firmware["busy"] == true && firmware["owner"] != "headless";
                        let repairing = matches!(frame.repair.phase.as_str(), "backing_up" | "writing" | "verifying" | "closing");
                        let mut ctl = state.lock().unwrap();
                        // The native scheduler can start the next transfer without another UI command.
                        ctl.firmware_in_flight = owns_usb || firmware["pending"].as_u64().unwrap_or(0) > 0;
                        if !owns_usb && !repairing && ctl.protected_command.is_some_and(|id| frame.last_command >= id) {
                            ctl.protected_command = None;
                        }
                    }
                    // An idle receiver can finish a sweep in about 50 ms.
                    let finite_scan = frame.receivers.iter().any(|r|
                        r.tuning["total"].as_u64().unwrap_or(0) > 0 ||
                        (r.tuning["job"]["action"] == "scan" && r.tuning["job"]["phase"] == "reading"));
                    *mailbox.lock().unwrap() = Some(Ok(frame));
                    thread::sleep(Duration::from_millis(if finite_scan { 40 } else { 200 }));
                }
            };
            if let Err(e) = run() {
                *mailbox.lock().unwrap() = Some(Err(e));
            }
            let child = state.lock().unwrap().child.take();
            if let Some(mut child) = child {
                let _ = child.wait();
            }
        });
        Self {
            latest,
            control,
            commands,
            next: 0,
        }
    }
    pub fn submit(&mut self, operation: Operation) -> Option<u64> {
        let id = self.next.checked_add(1)?;
        let protect = matches!(&operation, Operation::Repair { action, .. } if action == "install" || action == "uninstall" || action == "close")
            || matches!(&operation, Operation::Workspace { action, .. } if action.starts_with("fw."));
        let mut ctl = self.control.lock().unwrap();
        if ctl.closed {
            return None;
        }
        self.commands.try_send(Command { id, operation }).ok()?;
        if protect {
            ctl.protected_command = Some(id);
        }
        self.next = id;
        Some(id)
    }
    pub fn take(&self) -> Option<io::Result<Batch>> {
        self.latest.lock().unwrap().take()
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        let mut ctl = self.control.lock().unwrap();
        ctl.closed = true;
        // The polling worker drops stdin on its next tick. EOF lets the helper
        // restore temporary home masks before its USB manager shuts down.
        if ctl.protected_command.is_none() && !ctl.firmware_in_flight {
            let control = self.control.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(8));
                if let Some(child) = &mut control.lock().unwrap().child {
                    let _ = child.kill();
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn checks_wire_version_and_duplicate_full_serials() {
        let unit = json!({"serial":"OHDG-12345678A","generation":1,"ready":false,"error":"USB","slots":[]});
        let mut frame = json!({"schema":1,"driver":"offline","receivers":[unit.clone()],
            "maintenance":{"installed":"unknown","path":"","version":"","processes":[],"error":""},"extra_field":true});
        let decode = |value: &serde_json::Value| Batch::decode(&serde_json::to_vec(value).unwrap());
        let sample = decode(&frame).unwrap();
        assert!(sample.receivers[0].firmware.is_none());
        frame["receivers"].as_array_mut().unwrap().push(unit);
        assert!(decode(&frame).is_err());
        frame["receivers"][1]["serial"] = "OHDG-12345678B".into();
        assert!(decode(&frame).is_ok());
        frame["schema"] = 2.into();
        assert!(decode(&frame).is_err());
    }
}
