use super::*;
use std::io::Cursor;
fn package(dir: &Path, change_manifest: bool) -> (PathBuf, Asset) {
    let version = Version::new(0, 2, 0);
    let path = dir.join("update.tar.gz");
    let stream =
        flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::fast());
    let mut tar = tar::Builder::new(stream);
    let mut append = |name: &str, data: &[u8]| {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o755);
        h.set_cksum();
        tar.append_data(&mut h, name, Cursor::new(data)).unwrap();
    };
    let mut files = BTreeMap::new();
    for name in [
        binary("PorkBellyHouse"),
        binary("pbh-reader"),
        binary("pbh-tool-host"),
        "payload/VERSION.txt".into(),
        format!("payload/apps/{}", binary("pbh-vr-overlay")),
    ] {
        append(&name, b"file");
        files.insert(name, format!("{:x}", Sha256::digest(b"file")));
    }
    let cfg = channel();
    let m = serde_json::json!({"product":cfg.product,"repository":cfg.repository,"platform":platform(),"launcher_abi":if change_manifest{2}else{1},"version":version.to_string(),"files":files});
    append("release.json", &serde_json::to_vec(&m).unwrap());
    tar.into_inner().unwrap().finish().unwrap();
    let asset = Asset {
        version,
        size: fs::metadata(&path).unwrap().len(),
        digest: sha(&path).unwrap(),
        url: String::new(),
    };
    (path, asset)
}
fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("versions/0.1.0")).unwrap();
    fs::write(dir.path().join("active-version"), "0.1.0").unwrap();
    dir
}
#[test]
fn product_updates_switch_only_a_complete_compatible_release() {
    let root = fixture();
    let root = root.path();
    let old = Version::new(0, 1, 0);
    let (path, bad) = package(root, true);
    assert!(install_archive(root, &old, &bad, &path).is_err());
    let (path, asset) = package(root, false);
    let mut corrupt = asset.clone();
    corrupt.digest = "0".repeat(64);
    assert!(install_archive(root, &old, &corrupt, &path).is_err());
    assert_eq!(active_version(root).unwrap(), old);
    assert!(!runtime(root, &asset.version).exists());
    install_archive(root, &old, &asset, &path).unwrap();
    assert_eq!(active_version(root).unwrap(), asset.version);
    assert!(runtime(root, &old).exists());
    assert!(install_archive(root, &old, &asset, &path).is_err());
    // Power loss between rename and pointer commit: accept only the verified tree.
    fs::write(root.join("active-version"), old.to_string()).unwrap();
    let extra = runtime(root, &asset.version).join("unexpected.dll");
    fs::write(&extra, b"fixture").unwrap();
    assert!(install_archive(root, &old, &asset, &path).is_err());
    assert_eq!(active_version(root).unwrap(), old);
    fs::remove_file(extra).unwrap();
    install_archive(root, &old, &asset, &path).unwrap();
    assert_eq!(active_version(root).unwrap(), asset.version);
}
#[test]
fn actual_built_update_installs_and_launches_when_supplied() {
    let Some(path) = std::env::var_os("PBH_RELEASE_ARCHIVE").map(PathBuf::from) else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let old = Version::new(0, 0, 0);
    fs::create_dir(root.join("versions")).unwrap();
    fs::write(root.join("active-version"), "0.0.0").unwrap();
    let version = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    let asset = Asset {
        version: version.clone(),
        url: String::new(),
        size: fs::metadata(&path).unwrap().len(),
        digest: sha(&path).unwrap(),
    };
    install_archive(root, &old, &asset, &path).unwrap();
    let executable = runtime(root, &active_version(root).unwrap()).join(binary("PorkBellyHouse"));
    let out = Command::new(executable).arg("--version").output().unwrap();
    assert!(
        out.status.success()
            && String::from_utf8(out.stdout)
                .unwrap()
                .contains(&version.to_string())
    );
}
#[test]
fn release_feed_selects_the_latest_stable_product_for_this_platform() {
    let cfg = channel();
    let name = format!("PorkBellyHouse-{}-update.tar.gz", platform());
    let mut json = serde_json::json!({"tag_name":"pbh-v0.2.0","draft":false,"prerelease":false,"assets":[{
        "name":name,"browser_download_url":format!("https://github.com/{}/releases/download/pbh-v0.2.0/{name}",cfg.repository),
        "size":581,"digest":format!("sha256:{}","a".repeat(64))}]});
    let parse = |v: serde_json::Value| serde_json::from_value::<Release>(v).unwrap();
    let old = Version::new(0, 1, 0);
    let mut upstream = json.clone();
    upstream["tag_name"] = "v99.0.0".into();
    assert_eq!(
        select(vec![parse(upstream), parse(json.clone())], &old)
            .unwrap()
            .unwrap()
            .version,
        Version::new(0, 2, 0)
    );
    json["assets"][0]["browser_download_url"] = "https://example.com/app".into();
    assert!(select(vec![parse(json.clone())], &old).is_err());
    json["prerelease"] = true.into();
    assert!(select(vec![parse(json)], &old).unwrap().is_none());
}
#[test]
fn paths_cannot_escape_or_alias_a_system_device() {
    for s in [
        "../other",
        "/abs",
        "C:/temp/file",
        "dir/CON.txt",
        "dir/foo:bar",
        "dir/a.",
        "dir/b\\c",
    ] {
        assert!(!safe_file(Path::new(s)), "{s}");
    }
}
