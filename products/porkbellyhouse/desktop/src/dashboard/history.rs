use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::thread;

pub const DAY: i64 = 86_400;
pub type Values = [Option<f32>; 3];

pub use crate::tuning::radio_history::Observation;

#[derive(Clone, Copy, Default)]
pub struct Stats {
    pub count: [u32; 3],
    pub sum: [f64; 3],
    pub max: [Option<f32>; 3],
    pub peak_at: Option<i64>,
}
impl Stats {
    fn add(&mut self, second: i64, values: Values) {
        for (i, v) in values.into_iter().enumerate() {
            if let Some(v) = v {
                self.sum[i] += f64::from(v);
                self.count[i] += 1;
                if self.max[i].is_none_or(|old| v > old) {
                    self.max[i] = Some(v);
                    if i == 0 {
                        self.peak_at = Some(second);
                    }
                }
            }
        }
    }
    pub fn merge(&mut self, part: &Self) {
        for i in 0..3 {
            self.count[i] += part.count[i];
            self.sum[i] += part.sum[i];
            if let Some(v) = part.max[i].filter(|&v| self.max[i].is_none_or(|old| v > old)) {
                self.max[i] = Some(v);
                if i == 0 {
                    self.peak_at = part.peak_at;
                }
            }
        }
    }
    pub fn mean(&self, i: usize) -> Option<f32> {
        (self.count[i] != 0).then(|| (self.sum[i] / f64::from(self.count[i])) as f32)
    }
}
#[derive(Clone)]
struct Minute {
    points: [Option<Values>; 60],
    stats: Stats,
}
impl Default for Minute {
    fn default() -> Self {
        Self {
            points: [None; 60],
            stats: Stats::default(),
        }
    }
}

#[derive(Default, Clone)]
pub struct Series(BTreeMap<i64, Arc<Minute>>);
impl Series {
    fn put(&mut self, t: i64, values: Values) -> bool {
        let start = t.div_euclid(60) * 60;
        let slot = (t - start) as usize;
        let entry = self.0.entry(start).or_default();
        if entry.points[slot] == Some(values) {
            return false;
        }
        let m = Arc::make_mut(entry);
        let old = m.points[slot].replace(values);
        if old.is_some() {
            m.stats = Stats::default();
            for (i, v) in m.points.iter().enumerate() {
                if let Some(v) = v {
                    m.stats.add(start + i as i64, *v);
                }
            }
        } else {
            m.stats.add(t, values);
        }
        true
    }
    pub fn point(&self, t: i64) -> Option<Values> {
        self.0.get(&(t.div_euclid(60) * 60))?.points[t.rem_euclid(60) as usize]
    }
    pub fn stats(&self, start: i64, end: i64) -> Stats {
        let mut out = Stats::default();
        for (&base, m) in self.0.range((start.div_euclid(60) * 60)..end) {
            if base >= start && base + 60 <= end {
                out.merge(&m.stats);
            } else {
                for t in start.max(base)..end.min(base + 60) {
                    if let Some(v) = m.points[(t - base) as usize] {
                        out.add(t, v);
                    }
                }
            }
        }
        out
    }
}
#[derive(Default)]
pub struct Archive(pub BTreeMap<(bool, String), Series>);
impl Archive {
    pub fn put(&mut self, live: bool, row: &Observation) -> bool {
        self.0
            .entry((live, row.serial.clone()))
            .or_default()
            .put(row.second, row.values)
    }
    pub fn prune(&mut self, now: i64) {
        self.0.retain(|_, s| {
            s.0.retain(|&t, _| t + 60 > now - DAY);
            !s.0.is_empty()
        });
    }
    pub fn overlay(&mut self, newer: Self) {
        for (key, series) in newer.0 {
            let dst = self.0.entry(key).or_default();
            for (start, m) in series.0 {
                for (i, v) in m.points.iter().enumerate() {
                    if let Some(v) = v {
                        dst.put(start + i as i64, *v);
                    }
                }
            }
        }
    }
}
type Batch = Vec<(bool, Observation)>;
pub enum DiskEvent {
    Loaded(Archive),
    Error(String),
}
pub struct Disk {
    pub events: mpsc::Receiver<DiskEvent>,
    tx: Option<mpsc::Sender<Batch>>,
    thread: Option<thread::JoinHandle<()>>,
}
fn segments(dir: &Path) -> io::Result<Vec<(i64, PathBuf)>> {
    let mut out = Vec::new();
    for file in fs::read_dir(dir)? {
        let path = file?.path();
        if path.extension().is_some_and(|s| s == "jsonl") {
            if let Some(hour) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<i64>().ok())
            {
                out.push((hour, path));
            }
        }
    }
    out.sort();
    Ok(out)
}
fn maintain(dir: &Path, now: i64) -> io::Result<()> {
    for (hour, path) in segments(dir)? {
        if hour < (now - DAY).div_euclid(3600) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}
pub fn restore(dir: &Path, now: i64) -> io::Result<Archive> {
    fs::create_dir_all(dir)?;
    maintain(dir, now)?;
    let mut data = Archive::default();
    for (_, path) in segments(dir)? {
        for line in BufReader::new(File::open(path)?).split(b'\n') {
            if let Ok((live, row)) = serde_json::from_slice::<(bool, Observation)>(&line?) {
                if row.second >= now - DAY && row.second <= now {
                    data.put(live, &row);
                }
            }
        }
    }
    Ok(data)
}
fn append(dir: &Path, rows: &Batch) -> io::Result<()> {
    let mut hours = BTreeMap::<i64, Vec<u8>>::new();
    for row in rows {
        let bytes = hours.entry(row.1.second.div_euclid(3600)).or_default();
        // A torn final record from an interrupted session cannot swallow the next one.
        bytes.push(b'\n');
        serde_json::to_writer(&mut *bytes, row)?;
    }
    for (hour, bytes) in hours {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(format!("{hour}.jsonl")))?
            .write_all(&bytes)?;
    }
    Ok(())
}
impl Disk {
    pub fn open(dir: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel::<Batch>();
        let (reply, events) = mpsc::channel();
        let thread = thread::spawn(move || {
            let now = || chrono::Utc::now().timestamp();
            match restore(&dir, now()) {
                Ok(data) => {
                    let _ = reply.send(DiskEvent::Loaded(data));
                }
                Err(e) => {
                    let _ = reply.send(DiskEvent::Error(e.to_string()));
                }
            }
            let mut last_hour = now().div_euclid(3600);
            loop {
                let batch = rx.recv_timeout(std::time::Duration::from_secs(60));
                let t = now();
                if t.div_euclid(3600) != last_hour {
                    if let Err(e) = maintain(&dir, t) {
                        let _ = reply.send(DiskEvent::Error(e.to_string()));
                    }
                    last_hour = t.div_euclid(3600);
                }
                match batch {
                    Ok(rows) => {
                        if let Err(e) = fs::create_dir_all(&dir).and_then(|_| append(&dir, &rows)) {
                            let _ = reply.send(DiskEvent::Error(e.to_string()));
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        });
        Self {
            events,
            tx: Some(tx),
            thread: Some(thread),
        }
    }
    pub fn send(&self, rows: Batch) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(rows);
        }
    }
}
impl Drop for Disk {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
