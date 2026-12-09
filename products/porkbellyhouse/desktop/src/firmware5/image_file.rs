use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(super) struct Image {
    pub name: String,
    pub source: Value,
    pub identity: Value,
}

pub(super) fn identity(t: &Value) -> Value {
    json!([
        t["key"],
        t["generation"],
        t["route"],
        t["board"],
        t["variant"],
        t["bank"],
        t["firmware"]
    ])
}

pub(super) fn local(path: &Path, method: &str, target: &Value) -> Result<Image, &'static str> {
    use std::io::Read;
    let limit = 8 * 1024 * 1024;
    if !matches!(method, "hex" | "uf2")
        || !path
            .extension()
            .and_then(|v| v.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case(method))
    {
        return Err("The file type does not match the bootloader.");
    }
    let file = std::fs::File::open(path).map_err(|_| "Cannot read the firmware image.")?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Cannot read the firmware image.")?;
    if bytes.is_empty()
        || bytes.len() as u64 > limit
        || !(if method == "hex" {
            valid_hex(&bytes)
        } else {
            valid_uf2(&bytes)
        })
    {
        return Err("Firmware image validation failed.");
    }
    Ok(Image {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        identity: identity(target),
        source: json!({"source":"file","file":path,"size":bytes.len(),"crc32":crc32fast::hash(&bytes)}),
    })
}

fn valid_hex(bytes: &[u8]) -> bool {
    let Ok(input) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut data = false;
    let mut end = false;
    for line in input.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let Some(record) = line.strip_prefix(':') else {
            return false;
        };
        if end || !record.is_ascii() || record.len() < 10 || record.len() % 2 != 0 {
            return false;
        }
        let Ok(raw) = (0..record.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&record[i..i + 2], 16))
            .collect::<Result<Vec<_>, _>>()
        else {
            return false;
        };
        if raw.len() != raw[0] as usize + 5 || raw.iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0
        {
            return false;
        }
        match (raw[3], raw[0]) {
            (0, n) => data |= n > 0,
            (1, 0) if raw[1..3] == [0, 0] => end = true,
            (2 | 4, 2) | (3 | 5, 4) if raw[1..3] == [0, 0] => {}
            _ => return false,
        }
    }
    data && end
}

fn valid_uf2(bytes: &[u8]) -> bool {
    if bytes.is_empty() || bytes.len() % 512 != 0 {
        return false;
    }
    let count = bytes.len() / 512;
    let mut seen = vec![false; count];
    for block in bytes.chunks_exact(512) {
        let field = |i: usize| u32::from_le_bytes(block[i..i + 4].try_into().unwrap());
        let index = field(20) as usize;
        if field(0) != 0x0A324655
            || field(4) != 0x9E5D5157
            || field(508) != 0x0AB16F30
            || !(1..=476).contains(&field(16))
            || field(24) as usize != count
            || index >= count
            || seen[index]
        {
            return false;
        }
        seen[index] = true;
    }
    true
}

#[cfg(windows)]
pub(super) fn select(method: &str) -> Result<Option<PathBuf>, &'static str> {
    use std::{ffi::OsString, mem::size_of, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::UI::{Controls::Dialogs::*, WindowsAndMessaging::GetForegroundWindow};
    let mut file = vec![0u16; 32768];
    let filter: Vec<u16> = format!("{} (*.{})\0*.{}\0\0", method.to_uppercase(), method, method)
        .encode_utf16()
        .collect();
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    dialog.hwndOwner = unsafe { GetForegroundWindow() };
    dialog.lpstrFilter = filter.as_ptr();
    dialog.lpstrFile = file.as_mut_ptr();
    dialog.nMaxFile = file.len() as u32;
    dialog.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(None)
        } else {
            Err("Cannot open the file picker.")
        };
    }
    let len = file.iter().position(|v| *v == 0).unwrap_or(file.len());
    Ok(Some(PathBuf::from(OsString::from_wide(&file[..len]))))
}

#[cfg(not(windows))]
pub(super) fn select(method: &str) -> Result<Option<PathBuf>, &'static str> {
    use std::process::Command;
    let filter = format!("*.{method}");
    for (app, args) in [
        (
            "zenity",
            vec![
                "--file-selection".to_string(),
                format!("--file-filter={filter}"),
            ],
        ),
        (
            "kdialog",
            vec!["--getopenfilename".to_string(), ".".into(), filter],
        ),
    ] {
        match Command::new(app).args(args).output() {
            Ok(out) if out.status.success() => {
                return Ok(Some(PathBuf::from(
                    String::from_utf8(out.stdout)
                        .map_err(|_| "Cannot read the firmware image.")?
                        .trim_end(),
                )))
            }
            Ok(out) if out.status.code() == Some(1) => return Ok(None),
            _ => continue,
        }
    }
    Err("Cannot open the file picker.")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn image_structure_and_checksum() {
        let ok = b":010000002AD5\n:00000001FF\n";
        assert!(valid_hex(ok));
        assert!(!valid_hex(&ok[..14]));
        assert!(!valid_hex(b":010000002AD4\n:00000001FF\n"));
        let mut b = [0u8; 512];
        for (i, n) in [
            (0, 0x0A324655u32),
            (4, 0x9E5D5157),
            (16, 256),
            (24, 1),
            (508, 0x0AB16F30),
        ] {
            b[i..i + 4].copy_from_slice(&n.to_le_bytes());
        }
        assert!(valid_uf2(&b));
        assert!(!valid_uf2(&[b, b].concat()));
        b[508] = 0;
        assert!(!valid_uf2(&b));
    }
}
