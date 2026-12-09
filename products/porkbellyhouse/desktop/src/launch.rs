use crate::update_url::queue_target;
use std::ffi::OsString;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Page(&'static str),
    Queue { serial: String, automatic: bool },
}
fn queue(serial: &str, automatic: bool) -> Option<Request> {
    if !serial.is_empty() {
        queue_target(&format!("openhouse://update-dongles?device={serial}"))?;
    }
    Some(Request::Queue {
        serial: serial.into(),
        automatic,
    })
}
impl Request {
    pub fn from_args(args: &[OsString]) -> Option<Self> {
        let words = args
            .iter()
            .map(|a| a.to_str())
            .collect::<Option<Vec<_>>>()?;
        match words.as_slice() {
            ["--url", url] => queue(queue_target(url)?, false),
            ["--install" | "--repair"] => Some(Self::Page("repair")),
            ["--uninstall"] => Some(Self::Page("uninstall")),
            ["--update"] => Some(Self::Page("settings")),
            ["--maintenance"] => Some(Self::Page("maintenance")),
            ["--overview"] => Some(Self::Page("overview")),
            ["--log"] => Some(Self::Page("log")),
            ["--dongles"] => queue("", false),
            ["--auto"] => queue("", true),
            ["--dongles", "--device" | "--dongle", id] | ["--device" | "--dongle", id] => {
                queue(id, false)
            }
            ["--auto", "--dongle" | "--device", id] | ["--dongle" | "--device", id, "--auto"] => {
                queue(id, true)
            }
            _ => None,
        }
    }
    pub fn encode(&self) -> String {
        match self {
            Self::Page(route) => format!("page/{route}"),
            Self::Queue { serial, automatic } => {
                format!("{}/{serial}", if *automatic { "auto" } else { "queue" })
            }
        }
    }
    pub fn decode(s: &str) -> Option<Self> {
        if let Some(serial) = queue_target(s) {
            return queue(serial, false);
        }
        match s.split_once('/')? {
            ("queue", id) => queue(id, false),
            ("auto", id) => queue(id, true),
            ("page", route) => ["overview", "settings", "repair", "uninstall", "maintenance", "log"]
                .into_iter()
                .find(|r| *r == route)
                .map(Self::Page),
            _ => None,
        }
    }
}
