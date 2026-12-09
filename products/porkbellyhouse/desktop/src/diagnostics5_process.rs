#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::{
    collections::VecDeque,
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) fn destination() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .or_else(|| env::var_os("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|v| PathBuf::from(v).join(".local/share")))
        .unwrap_or_else(env::temp_dir)
        .join("PorkBellyHouse/diagnostics")
}
pub(super) fn unique() -> String {
    format!(
        "{}-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id()
    )
}
pub(super) fn write_result(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?
    }
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?;
    f.write_all(data)?;
    f.sync_all()
}
fn recording(input: &str) -> Result<PathBuf, String> {
    let path = Path::new(input.trim())
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !path.is_file()
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("lhraw"))
    {
        return Err("Select a .lhraw recording".into());
    }
    Ok(path)
}
#[derive(Clone, Debug)]
pub(super) struct Launch {
    pub kind: String,
    pub args: Vec<std::ffi::OsString>,
    pub capture: Option<PathBuf>,
    pub lease: bool,
    pub background: bool,
}
impl Launch {
    pub fn new(kind: &str, input: &str, params: &str, seconds: &str) -> Result<Self, String> {
        let mut job = Self {
            kind: kind.into(),
            args: vec![],
            capture: None,
            lease: matches!(kind, "raw" | "session" | "visual-live"),
            background: false,
        };
        match kind {
            "raw" => {
                let n = seconds
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|v| (1..=86400).contains(v))
                    .ok_or("Enter a duration between 1 and 86400 seconds")?;
                let folder = destination().join(format!("capture-{}", unique()));
                job.capture = Some(folder.join("input.lhraw"));
                job.args = vec![
                    folder.into_os_string(),
                    "--seconds".into(),
                    n.to_string().into(),
                ];
            }
            "session" => match params.trim() {
                "" => {}
                "--power-off" => job.args.push("--power-off".into()),
                _ => return Err("Use --power-off or leave this field empty".into()),
            },
            "visual" | "visual-live" => {
                if kind == "visual" {
                    job.args = vec!["--replay".into(), recording(input)?.into_os_string()];
                }
                if !params.trim().is_empty() {
                    job.args.extend(["--select".into(), params.trim().into()]);
                }
            }
            "analysis" => {
                let mode = match params.trim() {
                    "" | "stats" => "stats",
                    "track" => "track",
                    "session" => "session",
                    _ => return Err("Select stats, track or session".into()),
                };
                job.args = vec![mode.into(), recording(input)?.into_os_string()];
            }
            _ => return Err("Unknown diagnostic command".into()),
        }
        Ok(job)
    }
    fn executable(&self) -> Result<&str, String> {
        match self.kind.as_str() {
            "raw" => Ok("lhcapture"),
            "session" => Ok("lhsession"),
            "visual" | "visual-live" => Ok("lhviz"),
            "analysis" => Ok("lhtool"),
            _ => Err("Unknown diagnostic command".into()),
        }
    }
}
const OUTPUT_LIMIT: usize = 4096;
fn drain(
    stream: impl Read + Send + 'static,
    output: Arc<Mutex<VecDeque<u8>>>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut stream = stream;
        let mut buffer = [0; 512];
        while let Ok(n) = stream.read(&mut buffer) {
            if n == 0 {
                break;
            }
            let mut out = output.lock().unwrap();
            out.extend(&buffer[..n]);
            while out.len() > OUTPUT_LIMIT {
                out.pop_front();
            }
        }
    })
}
pub(super) struct Process {
    pub job: Launch,
    pub token: String,
    pub stopping: bool,
    child: Child,
    output: Arc<Mutex<VecDeque<u8>>>,
    drains: Vec<thread::JoinHandle<()>>,
}
impl Process {
    pub fn start(job: Launch, token: String) -> Result<Self, String> {
        let dir = env::current_exe()
            .map_err(|e| e.to_string())?
            .parent()
            .ok_or("Tool folder is unavailable")?
            .to_owned();
        let name = job.executable()?;
        let helper = dir
            .join("payload/apps")
            .join(format!("{name}{}", env::consts::EXE_SUFFIX));
        if !helper.is_file() {
            return Err(format!("{}: {}", name, io::ErrorKind::NotFound));
        }
        let mut command = Command::new(dir.join(format!("pbh-tool-host{}", env::consts::EXE_SUFFIX)));
        if job.background {
            command.arg("--background");
        }
        command.arg(name);
        #[cfg(windows)]
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        command.args(&job.args);
        if job.background {
            // The console host stays independent even if the desktop process exits.
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
        } else {
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
        }
        let mut child = command.spawn().map_err(|e| format!("{name}: {e}"))?;
        let output = Arc::new(Mutex::new(VecDeque::new()));
        let mut drains = vec![];
        if let Some(stream) = child.stdout.take() {
            drains.push(drain(stream, output.clone()));
        }
        if let Some(stream) = child.stderr.take() {
            drains.push(drain(stream, output.clone()));
        }
        Ok(Self {
            job,
            token,
            stopping: false,
            child,
            output,
            drains,
        })
    }
    pub fn output(&self) -> String {
        let bytes: Vec<u8> = self.output.lock().unwrap().iter().copied().collect();
        let text = String::from_utf8_lossy(&bytes);
        let lines = text.lines().collect::<Vec<_>>();
        lines[lines.len().saturating_sub(12)..].join("\n")
    }
    pub fn note(&mut self, note: &str) -> Result<(), String> {
        if self.job.kind != "raw" || self.stopping {
            return Err("No active raw capture".into());
        }
        let input = self
            .child
            .stdin
            .as_mut()
            .ok_or("Capture input is unavailable")?;
        writeln!(input, "MARK {note}")
            .and_then(|_| input.flush())
            .map_err(|e| e.to_string())
    }
    pub fn stop(&mut self) -> Result<(), String> {
        if self.stopping {
            return Ok(());
        }
        if self.job.background {
            super::headless::stop().map_err(|e| e.to_string())?;
        } else {
            let input = self
                .child
                .stdin
                .as_mut()
                .ok_or("Capture input is unavailable")?;
            writeln!(input, "STOP")
                .and_then(|_| input.flush())
                .map_err(|e| e.to_string())?;
        }
        self.stopping = true;
        Ok(())
    }
    pub fn completed(&mut self) -> Option<bool> {
        let status = self.child.try_wait().ok()??;
        for handle in self.drains.drain(..) {
            let _ = handle.join();
        }
        Some(status.success() || (!self.job.lease && self.stopping))
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        if self.job.background {
            return;
        }
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        let _ = self.stop();
        self.child.stdin.take(); // EOF also requests a clean shutdown from the supervisor
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(14) {
            if self.child.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_arguments_before_requesting_a_usb_lease() {
        assert!(Launch::new("raw", "", "", "0").is_err());
        assert!(Launch::new("raw", "", "", "86401").is_err());
        assert!(Launch::new("raw", "", "", "180").unwrap().lease);
        assert!(Launch::new("session", "", "--other", "1").is_err());
        assert!(Launch::new("viewer", "", "", "1").is_err());
    }
    #[test]
    fn offline_replay_passes_unicode_and_spaces_as_a_single_argument() {
        let path = env::temp_dir().join(format!("设备 capture {}.lhraw", unique()));
        write_result(&path, b"LHRAW001").unwrap();
        let job = Launch::new("visual", path.to_str().unwrap(), "LHR-123", "1").unwrap();
        assert_eq!(job.args[1], path.canonicalize().unwrap().as_os_str());
        assert_eq!(job.args[3], "LHR-123");
        assert!(!job.lease);
        fs::remove_file(path).unwrap();
    }
}
