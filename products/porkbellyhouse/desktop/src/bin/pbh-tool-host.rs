//! Runs one upstream console tool in its own console. The desktop can send a
//! marker or the original Ctrl+C without interrupting SteamVR or the workbench.
#[path = "../headless5.rs"]
#[allow(dead_code)]
mod headless;
use std::{
    env,
    io::{self, BufRead, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

#[cfg(windows)]
fn interrupt(_: &Child) -> io::Result<()> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> i32;
    }
    if unsafe { GenerateConsoleCtrlEvent(0, 0) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
#[cfg(windows)]
fn shelter_host() -> io::Result<()> {
    unsafe extern "system" fn handler(code: u32) -> i32 {
        i32::from(code == 0 || code == 1)
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(
            cb: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }
    if unsafe { SetConsoleCtrlHandler(Some(handler), 1) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
#[cfg(unix)]
fn interrupt(child: &Child) -> io::Result<()> {
    extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    if unsafe { kill(child.id() as i32, 2) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
#[cfg(unix)]
fn shelter_host() -> io::Result<()> {
    Ok(())
}
#[cfg(windows)]
fn close_viewer(child: &Child) -> io::Result<()> {
    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(f: unsafe extern "system" fn(isize, isize) -> i32, data: isize) -> i32;
        fn GetWindowThreadProcessId(window: isize, pid: *mut u32) -> u32;
        fn PostMessageW(window: isize, message: u32, w: usize, l: isize) -> i32;
    }
    unsafe extern "system" fn close(window: isize, target: isize) -> i32 {
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        if pid == target as u32 {
            PostMessageW(window, 0x10, 0, 0);
        } // WM_CLOSE
        1
    }
    unsafe {
        EnumWindows(close, child.id() as isize);
    }
    Ok(())
}
#[cfg(unix)]
fn close_viewer(child: &Child) -> io::Result<()> {
    interrupt(child)
}

struct Alias(PathBuf);
impl Drop for Alias {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join("input.lhraw"));
        let _ = std::fs::remove_dir(&self.0);
    }
}
// Some upstream Windows binaries read the narrow main() argv. A filename outside
// the active code page can make them abort. Keep the source read-only and resolve
// the basename against the child's wide working directory.
fn legacy_input(
    command: &mut Command,
    args: &mut [std::ffi::OsString],
    rx: &mpsc::Receiver<String>,
) -> io::Result<Option<Alias>> {
    let path = PathBuf::from(&args[1]);
    if !cfg!(windows) || path.as_os_str().to_string_lossy().is_ascii() {
        return Ok(None);
    }
    if let Some(name) = path.file_name().filter(|n| n.to_string_lossy().is_ascii()) {
        command.current_dir(path.parent().unwrap());
        args[1] = name.to_owned();
        return Ok(None);
    }
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = env::temp_dir().join(format!("pbh-replay-{}-{suffix}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let alias = Alias(dir);
    let input = alias.0.join("input.lhraw");
    if std::fs::hard_link(&path, &input).is_err() {
        let mut source = std::fs::File::open(&path)?;
        let mut dest = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&input)?;
        let mut buf = vec![0u8; 1024 * 1024];
        loop {
            if !matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Replay preparation stopped",
                ));
            }
            let n = source.read(&mut buf)?;
            if n == 0 {
                break;
            }
            dest.write_all(&buf[..n])?;
        }
    }
    command.current_dir(&alias.0);
    args[1] = "input.lhraw".into();
    Ok(Some(alias))
}

fn run() -> io::Result<i32> {
    let mut args = env::args_os().skip(1);
    let first = args.next().unwrap_or_default();
    let background = first == "--background";
    let kind = if background {
        args.next().unwrap_or_default()
    } else {
        first
    };
    if background && kind != "lhsession" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Only a headless session can run independently",
        ));
    }
    if kind != "lhcapture" && kind != "lhsession" && kind != "lhviz" && kind != "lhtool" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unknown capture tool",
        ));
    }
    let folder = env::current_exe()?.parent().unwrap().join("payload/apps");
    let exe = folder
        .join(PathBuf::from(&kind))
        .with_extension(if cfg!(windows) { "exe" } else { "" });
    shelter_host()?;
    let owner = if background {
        Some(headless::Owner::acquire()?)
    } else {
        None
    };
    let (tx, rx) = mpsc::sync_channel(32);
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut args: Vec<_> = args.collect();
    let mut command = Command::new(exe);
    let replay =
        args.len() >= 2 && (kind == "lhtool" || (kind == "lhviz" && args[0] == "--replay"));
    let _alias = if replay {
        legacy_input(&mut command, &mut args, &rx)?
    } else {
        None
    };
    if kind == "lhcapture" && cfg!(windows) {
        if let Some(path) = args.first().map(PathBuf::from).filter(|p| p.is_absolute()) {
            if let (Some(dir), Some(name)) = (path.parent(), path.file_name()) {
                std::fs::create_dir_all(dir)?;
                command.current_dir(dir);
                args[0] = name.to_owned();
            }
        }
    }
    let mut child = command.args(args).stdin(Stdio::piped()).spawn()?;
    let mut input = child.stdin.take().unwrap();
    let mut stopping = None;
    loop {
        if let Some(code) = child.try_wait()? {
            return Ok(code.code().unwrap_or(1));
        }
        if let Some(start) = stopping {
            if Instant::now().saturating_duration_since(start) > Duration::from_secs(12) {
                child.kill()?;
                child.wait()?;
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Tool did not stop gracefully; inspect the recording",
                ));
            }
            if kind == "lhviz" {
                let _ = close_viewer(&child);
            }
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        if let Some(owner) = &owner {
            if owner.stopping() {
                interrupt(&child)?;
                stopping = Some(Instant::now());
            }
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) if line.starts_with("MARK ") && kind == "lhcapture" => {
                writeln!(input, "{}", &line[5..])?;
                input.flush()?;
            }
            Ok(line) if line != "STOP" => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            _ => {
                let result = if kind == "lhviz" {
                    close_viewer(&child)
                } else {
                    interrupt(&child)
                };
                if let Err(e) = result {
                    eprintln!("Could not interrupt capture: {e}");
                }
                stopping = Some(Instant::now());
            }
        }
    }
}
fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
    }
}
