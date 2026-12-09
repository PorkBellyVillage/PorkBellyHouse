#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#[path = "../product.rs"]
#[allow(dead_code)]
mod product;
use product::{active_version, binary, invalid, runtime};
use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

fn workbench(dir: &Path) -> io::Result<PathBuf> {
    for base in dir.ancestors().take(5) {
        if base.join("active-version").is_file() {
            return Ok(runtime(base, &active_version(base)?).join(binary("PorkBellyHouse")));
        }
    }
    // Also accepts links installed by the previous flat Windows workbench.
    for base in [dir, dir.parent().unwrap_or(dir)] {
        if let Ok(value) = fs::read_to_string(base.join("pbh-workbench-path.txt")) {
            let path = PathBuf::from(value.trim());
            if path.is_absolute()
                && path.file_name() == Some(binary("PorkBellyHouse").as_ref())
                && path.is_file()
            {
                return Ok(path);
            }
        }
    }
    Err(invalid(
        "Cannot locate PorkBellyHouse. Open the complete extracted package.",
    ))
}
fn run() -> io::Result<i32> {
    let this = env::current_exe()?;
    let dir = this
        .parent()
        .ok_or_else(|| invalid("Invalid executable path"))?;
    let name = this
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let mut args: Vec<OsString> = env::args_os().skip(1).collect();
    if name == "openhouse-overlay"
        && args
            .first()
            .is_some_and(|a| a == "--overlay" || a == "--check")
    {
        let mut cmd = Command::new(dir.join(binary("pbh-vr-overlay")));
        cmd.args(args).env("OPENHOUSE_NO_UPDATE_CHECK", "1");
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            return Err(cmd.exec());
        }
        #[cfg(windows)]
        {
            return Ok(cmd.status()?.code().unwrap_or(1));
        }
    }
    if args.is_empty() {
        let mode = match name {
            "openhouse-updater" => "--dongles",
            "openhouse-installer" => "--maintenance",
            "openhouse-viewer" => "--log",
            "doorman-dongle-manager" => "--overview",
            _ => "",
        };
        if !mode.is_empty() {
            args.push(mode.into());
        }
    }
    let path = workbench(dir)?;
    if path == this {
        return Err(invalid("The desktop launcher points to itself"));
    }
    let mut child = Command::new(path);
    child.args(&args);
    if args
        .first()
        .is_some_and(|a| a == "--version" || a == "--help")
    {
        return Ok(child.status()?.code().unwrap_or(1));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // A SteamVR link may need to close the VR session for maintenance.
        if child.creation_flags(0x01000000).spawn().is_ok() {
            return Ok(0);
        }
        child.creation_flags(0);
    }
    child.spawn()?;
    Ok(0)
}
fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("PorkBellyHouse: {e}");
            #[cfg(windows)]
            {
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    MessageBoxW, MB_ICONERROR, MB_OK,
                };
                let text: Vec<u16> = format!("{e}\0").encode_utf16().collect();
                let title: Vec<u16> = "PorkBellyHouse\0".encode_utf16().collect();
                unsafe {
                    MessageBoxW(
                        std::ptr::null_mut(),
                        text.as_ptr(),
                        title.as_ptr(),
                        MB_OK | MB_ICONERROR,
                    );
                }
            }
            std::process::exit(1)
        }
    }
}
