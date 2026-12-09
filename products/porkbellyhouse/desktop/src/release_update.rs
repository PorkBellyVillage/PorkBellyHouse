use crate::product::*;
use flate2::read::GzDecoder;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    process::Command,
};

const LIMIT: u64 = 512 * 1024 * 1024;
#[cfg(test)]
mod tests;
#[derive(Clone, Debug)]
pub struct Asset {
    pub version: Version,
    url: String,
    size: u64,
    digest: String,
}
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<FileAsset>,
}
#[derive(Deserialize)]
struct FileAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}
fn select(releases: Vec<Release>, current: &Version) -> io::Result<Option<Asset>> {
    let cfg = channel();
    let latest = releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let v = stable_version(r.tag_name.strip_prefix(&cfg.tag_prefix)?).ok()?;
            (v > *current).then_some((v, r))
        })
        .max_by(|a, b| a.0.cmp(&b.0));
    let Some((version, r)) = latest else {
        return Ok(None);
    };
    let name = format!("{}-{}-update.tar.gz", cfg.product, platform());
    let expected = format!(
        "https://github.com/{}/releases/download/{}/{}",
        cfg.repository, r.tag_name, name
    );
    let asset = r
        .assets
        .into_iter()
        .find(|a| {
            a.name == name && a.browser_download_url == expected && a.size > 0 && a.size <= LIMIT
        })
        .ok_or_else(|| invalid("No matching update package in the product release"))?;
    let hash = asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| invalid("Missing release SHA-256"))?;
    Ok(Some(Asset {
        version,
        url: expected,
        size: asset.size,
        digest: hash.to_ascii_lowercase(),
    }))
}
fn curl() -> Command {
    #[cfg(windows)]
    let path =
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32/curl.exe");
    #[cfg(not(windows))]
    let path = "/usr/bin/curl";
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.args([
        "--disable",
        "--silent",
        "--show-error",
        "--fail",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "12",
        "--user-agent",
        "PorkBellyHouse-release",
    ]);
    cmd
}
pub fn check(current: &Version) -> io::Result<Option<Asset>> {
    let mut all = Vec::new();
    for page in 1..=20 {
        let url = format!(
            "https://api.github.com/repos/{}/releases?per_page=25&page={page}",
            channel().repository
        );
        let out = curl()
            .args(["--max-time", "30", "--max-filesize", "8388608", &url])
            .output()?;
        if !out.status.success() {
            return Err(invalid("Cannot reach the product release service"));
        }
        let mut rows: Vec<Release> = serde_json::from_slice(&out.stdout)?;
        let last = rows.len() < 25;
        all.append(&mut rows);
        if last {
            return select(all, current);
        }
    }
    Err(invalid("Too many releases to check reliably"))
}
fn sha(path: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}
pub fn download(root: &Path, current: &Version, asset: &Asset) -> io::Result<()> {
    let cfg = tempfile::Builder::new().prefix("pbh-download-").tempdir()?;
    let path = cfg.path().join("package.tar.gz");
    let status = curl()
        .args([
            "--max-time",
            "600",
            "--max-filesize",
            &asset.size.to_string(),
            "--output",
        ])
        .arg(&path)
        .arg(&asset.url)
        .status()?;
    if !status.success() {
        return Err(invalid("Update download failed"));
    }
    install_archive(root, current, asset, &path)
}
#[derive(Deserialize)]
struct Manifest {
    product: String,
    version: String,
    platform: String,
    launcher_abi: u32,
    repository: String,
    files: BTreeMap<String, String>,
}
fn safe_file(path: &Path) -> bool {
    path.components().all(|c| matches!(c, Component::Normal(_)))
        && path.to_str().is_some_and(|s| {
            !s.is_empty()
                && s.split('/').all(|part| {
                    let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
                    !part.is_empty()
                        && part != "."
                        && part != ".."
                        && !part.ends_with(['.', ' '])
                        && !part.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
                        && !part.bytes().any(|b| b < 32)
                        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                        && !(stem.len() == 4
                            && (stem.starts_with("COM") || stem.starts_with("LPT"))
                            && stem.as_bytes()[3].is_ascii_digit())
                })
        })
}
pub fn install_archive(
    root: &Path,
    current: &Version,
    asset: &Asset,
    path: &Path,
) -> io::Result<()> {
    if asset.version <= *current
        || fs::metadata(path)?.len() != asset.size
        || sha(path)? != asset.digest
    {
        return Err(invalid("Update version, size or checksum mismatch"));
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join(".update.lock"))?;
    lock.try_lock()
        .map_err(|_| invalid("Another product update is running"))?;
    if active_version(root)? != *current {
        return Err(invalid("The active version changed; restart the workbench"));
    }
    let versions = root.join("versions");
    let staging = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(&versions)?;
    let mut seen = HashSet::new();
    let mut files = BTreeMap::new();
    let mut total = 0;
    for entry in tar::Archive::new(GzDecoder::new(File::open(path)?)).entries()? {
        let mut entry = entry?;
        let raw = entry.path_bytes();
        let rel =
            PathBuf::from(std::str::from_utf8(&raw).map_err(|_| invalid("Invalid package path"))?);
        if !entry.header().entry_type().is_file()
            || !safe_file(&rel)
            || seen.len() >= 8192
            || entry.size() > LIMIT - total
        {
            return Err(invalid("Invalid update entry"));
        }
        let key = rel
            .to_str()
            .ok_or_else(|| invalid("Invalid package path"))?
            .replace(std::path::MAIN_SEPARATOR, "/");
        if !seen.insert(key.to_ascii_lowercase()) {
            return Err(invalid("Duplicate package file"));
        }
        total += entry.size();
        let dst = staging.path().join(&rel);
        fs::create_dir_all(dst.parent().unwrap())?;
        let mut out = File::create_new(&dst)?;
        if io::copy(&mut entry, &mut out)? != entry.size() {
            return Err(invalid("Truncated update file"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            out.set_permissions(fs::Permissions::from_mode(
                if entry.header().mode()? & 0o111 != 0 {
                    0o755
                } else {
                    0o644
                },
            ))?;
        }
        if key != "release.json" {
            files.insert(key, sha(&dst)?);
        }
    }
    let cfg = channel();
    let manifest: Manifest = serde_json::from_reader(
        File::open(staging.path().join("release.json"))?.take(4 * 1024 * 1024),
    )?;
    if manifest.product != cfg.product
        || manifest.version != asset.version.to_string()
        || manifest.platform != platform()
        || manifest.launcher_abi != cfg.launcher_abi
        || manifest.repository != cfg.repository
        || manifest.files != files
    {
        return Err(invalid("The package does not match this workbench"));
    }
    for required in [
        binary("PorkBellyHouse"),
        binary("pbh-reader"),
        binary("pbh-tool-host"),
        "payload/VERSION.txt".into(),
        format!("payload/apps/{}", binary("pbh-vr-overlay")),
    ] {
        if !files.contains_key(&required) {
            return Err(invalid("The product package is incomplete"));
        }
    }
    let dest = runtime(root, &asset.version);
    if dest.exists() {
        // A previous launch may have stopped after installing files but before switching the pointer.
        verify_existing(&dest, &files)?;
        if fs::read(dest.join("release.json"))? != fs::read(staging.path().join("release.json"))? {
            return Err(invalid("Conflicting staged manifest"));
        }
    } else {
        fs::rename(staging.path(), &dest)?;
    }
    let mut pointer = tempfile::NamedTempFile::new_in(root)?;
    writeln!(pointer, "{}", asset.version)?;
    pointer.as_file().sync_all()?;
    pointer.persist(root.join("active-version"))?;
    Ok(())
}
fn verify_existing(root: &Path, files: &BTreeMap<String, String>) -> io::Result<()> {
    if !root.symlink_metadata()?.is_dir() {
        return Err(invalid("Invalid staged directory"));
    }
    let mut pending = vec![root.to_path_buf()];
    let mut count = 0;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
                continue;
            }
            if !kind.is_file() {
                return Err(invalid("Unexpected staged link"));
            }
            let path = entry.path();
            let key = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            if key == "release.json" {
                continue;
            }
            if files.get(&key) != Some(&sha(&path)?) {
                return Err(invalid("The staged version contains conflicting files"));
            }
            count += 1;
        }
    }
    if count != files.len() {
        return Err(invalid("The staged version is incomplete"));
    }
    Ok(())
}
