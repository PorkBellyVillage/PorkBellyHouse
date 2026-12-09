use crate::launch::Request;
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Only the live workbench that holds this lock accepts links sent by another process.
pub struct Inbox {
    dir: PathBuf,
    _owner: File,
}

impl Inbox {
    pub fn open(dir: &Path) -> io::Result<Option<Self>> {
        fs::create_dir_all(dir)?;
        let owner = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("listener.lock"))?;
        match owner.try_lock() {
            Ok(()) => Ok(Some(Self {
                dir: dir.into(),
                _owner: owner,
            })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(e),
        }
    }

    pub fn send(dir: &Path, link: &str) -> io::Result<()> {
        use io::Write;
        if Request::decode(link).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid firmware link",
            ));
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let file = dir.join(format!("update-{stamp}-{}.tmp", std::process::id()));
        let mut out = File::create_new(&file)?;
        out.write_all(link.as_bytes())?;
        drop(out);
        fs::rename(&file, file.with_extension("pending"))
    }

    pub fn next(&self) -> Option<Request> {
        let mut paths: Vec<_> = fs::read_dir(&self.dir)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|x| x == "pending")
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("update-"))
            })
            .collect();
        paths.sort();
        for path in paths {
            let recent = fs::symlink_metadata(&path).ok().is_some_and(|m| {
                m.is_file()
                    && m.len() <= 256
                    && m.modified()
                        .ok()
                        .and_then(|d| d.elapsed().ok())
                        .is_some_and(|age| age < Duration::from_secs(120))
            });
            let link = recent.then(|| fs::read_to_string(&path).ok()).flatten();
            if fs::remove_file(&path).is_err() {
                continue;
            }
            if let Some(target) = link.as_deref().and_then(Request::decode) {
                return Some(target);
            }
        }
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_existing_workbench_receives_the_exact_target_once() {
        let dir = std::env::temp_dir().join(format!(
            "pbh-queue-inbox-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let first = Inbox::open(&dir).unwrap().unwrap();
        assert!(Inbox::open(&dir).unwrap().is_none());
        Inbox::send(&dir, "openhouse://update-dongles?device=LHR-012").unwrap();
        assert_eq!(first.next(), Request::decode("queue/LHR-012"));
        assert!(first.next().is_none());
        drop(first);
        assert!(Inbox::open(&dir).unwrap().is_some());
        fs::remove_dir_all(dir).unwrap();
    }
}
