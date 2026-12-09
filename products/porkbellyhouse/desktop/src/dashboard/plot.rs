use super::history::{Series, Stats, DAY};
use crate::language::Language;
use crate::{BoardPlot, BoardTrace, Palette};
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use slint::{Color, ModelRc, VecModel};
use std::fmt::Write;

pub fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    std::rc::Rc::new(VecModel::from(v)).into()
}
pub fn time(t: i64, format: &str) -> String {
    DateTime::from_timestamp(t, 0)
        .map(|d| d.with_timezone(&Local).format(format).to_string())
        .unwrap_or_default()
}
pub fn parse_interval(first: &str, last: &str, now: i64) -> Option<(i64, i64)> {
    let parse = |s: &str| {
        let local = NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%d %H:%M:%S").ok()?;
        Some(Local.from_local_datetime(&local).single()?.timestamp())
    };
    let (a, b) = (parse(first)?, parse(last)?);
    (a >= now - DAY && b <= now && b > a && b - a <= DAY).then_some((a, b))
}
#[derive(Clone)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub color: Color,
    pub data: Series,
}
#[derive(Clone)]
pub struct Trace {
    pub color: Color,
    pub mean: Vec<f32>,
    pub peak: Vec<f32>,
}
#[derive(Clone)]
pub struct Plot {
    pub title: String,
    pub metric: usize,
    pub bounds: [f32; 2],
    pub traces: Vec<Trace>,
    pub empty: bool,
}
#[derive(Clone, Copy)]
pub struct Paint {
    pub bg: Color,
    pub panel: Color,
    pub ink: Color,
    pub muted: Color,
    pub line: Color,
}
impl From<&Palette> for Paint {
    fn from(p: &Palette) -> Self {
        Self {
            bg: p.bg,
            panel: p.panel,
            ink: p.text,
            muted: p.muted,
            line: p.line,
        }
    }
}
pub struct Frame {
    pub start: i64,
    pub end: i64,
    pub devices: Vec<Device>,
    pub summary: Vec<Stats>,
    pub charts: Vec<Plot>,
    pub narrow: bool,
    pub palette: Paint,
    pub lang: Language,
    pub live: bool,
}
impl Frame {
    pub fn new(
        start: i64,
        end: i64,
        devices: Vec<Device>,
        separate: bool,
        narrow: bool,
        palette: Palette,
        lang: Language,
        live: bool,
    ) -> Self {
        let span = end - start + 1;
        let n = span.clamp(1, 360) as usize;
        let mut summary = Vec::new();
        let data = devices
            .iter()
            .map(|d| {
                let mut stats = Stats::default();
                let bins = (0..n)
                    .map(|i| {
                        let a = start + span * i as i64 / n as i64;
                        let b = start + span * (i + 1) as i64 / n as i64;
                        let bin = d.data.stats(a, b);
                        stats.merge(&bin);
                        bin
                    })
                    .collect::<Vec<_>>();
                summary.push(stats);
                bins
            })
            .collect::<Vec<_>>();
        let mut charts = Vec::new();
        for (m, key) in ["Packet loss", "Receiver signal", "Data rate"]
            .iter()
            .enumerate()
        {
            let maximum = summary.iter().filter_map(|s| s.max[m]).fold(0., f32::max);
            let nice = |x: f32| {
                let p = 10f32.powf(x.max(1.).log10().floor());
                [1., 2., 5., 10.]
                    .into_iter()
                    .map(|k| k * p)
                    .find(|&v| v >= x)
                    .unwrap_or(p * 10.)
            };
            let bounds = match m {
                0 => [0., nice(maximum).clamp(1., 100.)],
                1 => [-120., 0.],
                _ => [0., nice(maximum).max(1.)],
            };
            let title = format!("{} · {}", lang.text(key), ["%", "dBm", "kB/s"][m]);
            let make = |indexes: Vec<usize>, title: String| {
                let traces = indexes
                    .iter()
                    .map(|&i| {
                        let normalize = |v: Option<f32>| {
                            v.map_or(-1., |x| {
                                ((x - bounds[0]) / (bounds[1] - bounds[0])).clamp(0., 1.)
                            })
                        };
                        let bins = &data[i];
                        Trace {
                            color: devices[i].color,
                            mean: bins.iter().map(|s| normalize(s.mean(m))).collect(),
                            peak: if m == 0 {
                                bins.iter().map(|s| normalize(s.max[m])).collect()
                            } else {
                                Vec::new()
                            },
                        }
                    })
                    .collect::<Vec<_>>();
                let empty = !indexes.iter().any(|&i| summary[i].count[m] > 0);
                Plot {
                    title,
                    metric: m,
                    bounds,
                    traces,
                    empty,
                }
            };
            if m == 0 && separate && !devices.is_empty() {
                for (i, d) in devices.iter().enumerate() {
                    charts.push(make(vec![i], format!("{}  ·  {title}", d.name)));
                }
            } else {
                charts.push(make((0..devices.len()).collect(), title));
            }
        }
        Self {
            start,
            end,
            devices,
            summary,
            charts,
            narrow,
            palette: Paint::from(&palette),
            lang,
            live,
        }
    }
    pub fn ticks(&self) -> Vec<String> {
        let fmt = if self.end - self.start < 3600 {
            "%H:%M:%S"
        } else {
            "%H:%M"
        };
        [
            self.start,
            self.start + (self.end - self.start) / 2,
            self.end,
        ]
        .map(|s| time(s, fmt))
        .to_vec()
    }
}
impl Plot {
    pub fn labels(&self) -> [String; 3] {
        let [a, b] = self.bounds;
        [b, (a + b) / 2., a].map(|v| format!("{v}"))
    }
    pub fn ui(&self) -> BoardPlot {
        let [top, middle, bottom] = self.labels();
        BoardPlot {
            title: self.title.as_str().into(),
            top: top.into(),
            middle: middle.into(),
            bottom: bottom.into(),
            empty: self.empty,
            metric: self.metric as i32,
            traces: model(
                self.traces
                    .iter()
                    .map(|s| BoardTrace {
                        tone: s.color,
                        mean: model(s.mean.clone()),
                        peak: model(s.peak.clone()),
                    })
                    .collect(),
            ),
        }
    }
}
// Coordinates match the shared cursor; individual samples remain visible next to gaps.
pub fn path(data: &[f32], w: f32, h: f32) -> String {
    let mut result = String::new();
    let mut connected = false;
    for (i, &v) in data.iter().enumerate() {
        if v < 0. {
            connected = false;
            continue;
        }
        let x = i as f32 * w / (data.len().saturating_sub(1).max(1) as f32);
        let y = 1. + (1. - v) * h;
        let _ = write!(result, "{}{x:.2} {y:.2}", if connected { 'L' } else { 'M' });
        if !connected && data.get(i + 1).is_none_or(|&n| n < 0.) {
            let dx = if x >= w { -1.3 } else { 1.3 };
            let _ = write!(result, "l{dx} 0");
        }
        connected = true;
    }
    result
}
