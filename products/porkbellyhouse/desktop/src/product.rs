//! Layout contract for the portable desktop and its in-place, side-by-side upgrades.
use semver::Version;
use serde::Deserialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
pub struct Channel {
    pub product: String,
    pub repository: String,
    pub tag_prefix: String,
    pub launcher_abi: u32,
}
pub fn channel() -> Channel {
    serde_json::from_str(include_str!("../../packaging/product.json"))
        .expect("bundled product channel")
}
pub fn platform() -> &'static str {
    if cfg!(windows) {
        "windows-x64"
    } else {
        "linux-x64"
    }
}
pub fn binary(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}
pub fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
pub fn stable_version(value: &str) -> io::Result<Version> {
    let v = Version::parse(value).map_err(|_| invalid("Invalid product version"))?;
    if !v.pre.is_empty() || !v.build.is_empty() || value != v.to_string() {
        return Err(invalid("Invalid stable version"));
    }
    Ok(v)
}
pub fn active_version(root: &Path) -> io::Result<Version> {
    stable_version(fs::read_to_string(root.join("active-version"))?.trim())
}
pub fn runtime(root: &Path, version: &Version) -> PathBuf {
    root.join("versions").join(version.to_string())
}
pub fn root_for_runtime(dir: &Path) -> Option<&Path> {
    let versions = dir.parent()?;
    if versions.file_name()? != "versions" {
        return None;
    }
    stable_version(dir.file_name()?.to_str()?).ok()?;
    versions
        .parent()
        .filter(|root| root.join("active-version").is_file())
}
