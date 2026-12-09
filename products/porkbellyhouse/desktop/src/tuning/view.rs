use super::*;
use slint::{ModelRc, VecModel};
use std::rc::Rc;

pub(super) fn model<T: 'static + Clone>(v: Vec<T>) -> ModelRc<T> {
    Rc::new(VecModel::from(v)).into()
}
pub(super) struct Language(pub bool);
impl Language {
    pub fn t(&self, key: &str) -> String {
        let language = if self.0 { crate::language::Language::English } else { crate::language::Language::SimplifiedChinese };
        language.text(key)
    }
}
#[derive(Clone, PartialEq)]
pub(super) struct Button {
    pub label: String,
    pub id: String,
    pub selected: bool,
    pub enabled: bool,
}
pub(super) fn btn(
    label: String,
    cmd: &str,
    serial: &str,
    arg: impl ToString,
    selected: bool,
    enabled: bool,
) -> Button {
    Button {
        label,
        id: serde_json::to_string(&[cmd, serial, &arg.to_string()]).unwrap(),
        selected,
        enabled,
    }
}
#[derive(Clone, PartialEq, Default)]
pub(super) struct Block {
    pub kind: String,
    pub style: i32,
    pub art: i32,
    pub segments: Vec<(String, i64)>,
    pub play: bool,
    pub title: String,
    pub subtitle: String,
    pub note: String,
    pub alert: bool,
    pub buttons: Vec<Vec<Button>>,
    pub rows: Vec<(Vec<String>, bool, String, bool)>,
    pub lines: Vec<(String, Vec<f32>, i32)>,
    pub chart: bool,
    pub scale: String,
    pub axis: Vec<String>,
    pub time_label: String,
    pub window: i32,
}
impl Block {
    pub fn new(title: String) -> Self {
        Self {
            title,
            ..Default::default()
        }
    }
    pub fn row(&mut self, cells: Vec<String>) {
        self.rows.push((cells, false, String::new(), false));
    }
    pub fn head(&mut self, l: &Language, cols: &[&str]) {
        self.rows.push((
            cols.iter()
                .map(|key| match key.strip_suffix(" (%)") {
                    Some(label) => format!("{} (%)", l.t(label)),
                    None => l.t(key),
                })
                .collect(),
            true,
            String::new(),
            false,
        ));
    }
    pub fn controls(&mut self, buttons: Vec<Button>, cols: usize) {
        self.buttons
            .extend(buttons.chunks(cols.max(1)).map(|s| s.to_vec()));
    }
    // Preserve two rows of eight on a frequency grid. Pack other controls to
    // the available desktop width, including longer labels in English.
    fn control_rows(&self, width: f32) -> Vec<Vec<&Button>> {
        if self.kind == "radio-settings" {
            return self
                .buttons
                .iter()
                .map(|row| row.iter().collect())
                .collect();
        }
        let mut rows: Vec<Vec<&Button>> = Vec::new();
        let mut used = 0.;
        let mut previous_grid = false;
        for group in &self.buttons {
            let grid = group.iter().any(|b| {
                b.id.starts_with("[\"toggle-hop\"") || b.id.starts_with("[\"select-hop\"")
            });
            if rows.is_empty() || grid || previous_grid {
                rows.push(Vec::new());
                used = 0.;
            }
            for button in group {
                let size = button
                    .label
                    .chars()
                    .map(|c| if c.is_ascii() { 8.4 } else { 14. })
                    .sum::<f32>()
                    + 32.;
                if used > 0. && used + size > width {
                    rows.push(Vec::new());
                    used = 0.;
                }
                rows.last_mut().unwrap().push(button);
                used += size;
            }
            previous_grid = grid;
        }
        rows
    }
    pub fn render(&self, width: f32) -> ToolBlock {
        ToolBlock {
            kind: self.kind.as_str().into(),
            style: self.style,
            art: self.art,
            play: self.play,
            segments: model(
                self.segments
                    .iter()
                    .map(|(name, v)| crate::CyclePart {
                        name: name.as_str().into(),
                        share: *v as f32
                            / self.segments.iter().map(|(_, v)| v).sum::<i64>().max(1) as f32,
                    })
                    .collect(),
            ),
            title: self.title.as_str().into(),
            subtitle: self.subtitle.as_str().into(),
            note: self.note.as_str().into(),
            alert: self.alert,
            controls: model(
                self.control_rows(width)
                    .iter()
                    .map(|row| ToolControls {
                        compact: true,
                        buttons: model(
                            row.iter()
                                .map(|b| ToolButton {
                                    caption: b.label.as_str().into(),
                                    action: b.id.as_str().into(),
                                    selected: b.selected,
                                    available: b.enabled,
                                })
                                .collect(),
                        ),
                    })
                    .collect(),
            ),
            rows: model(
                self.rows
                    .iter()
                    .map(|(cells, heading, id, selected)| ToolRow {
                        cells: model(cells.iter().map(|s| s.as_str().into()).collect()),
                        heading: *heading,
                        action: id.as_str().into(),
                        selected: *selected,
                    })
                    .collect(),
            ),
            traces: model(
                self.lines
                    .iter()
                    .map(|(name, vs, idx)| ToolTrace {
                        name: name.as_str().into(),
                        values: model(vs.clone()),
                        color_index: *idx,
                    })
                    .collect(),
            ),
            chart: self.chart,
            scale: self.scale.as_str().into(),
            axis: model(self.axis.iter().map(|s| s.as_str().into()).collect()),
            time_label: self.time_label.as_str().into(),
            window: self.window,
        }
    }
}
pub(super) fn n(v: &Value, key: &str) -> i64 {
    v[key].as_i64().unwrap_or_default()
}
pub(super) fn f(v: &Value, key: &str) -> f64 {
    v[key].as_f64().unwrap_or_default()
}
pub(super) fn yes(v: &Value, key: &str) -> bool {
    v[key].as_bool().unwrap_or(false)
}
pub(super) fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map(Vec::as_slice).unwrap_or_default()
}
pub(super) fn val(v: &Value, key: &str, digits: usize) -> String {
    v[key]
        .as_f64()
        .map(|n| format!("{n:.digits$}"))
        .unwrap_or_else(|| "—".into())
}
pub(super) fn metric(v: &Value, key: &str, unit: &str) -> String {
    if v[key].is_number() {
        format!(
            "{} {unit}",
            val(v, key, if v[key].is_f64() { 1 } else { 0 })
        )
    } else {
        "—".into()
    }
}
pub(super) fn mhz(k: usize) -> u16 {
    2404 + k as u16 * 5
}
pub(super) fn nums(mask: u16) -> Value {
    json!((0..16)
        .filter(|i| mask & (1 << i) != 0)
        .map(mhz)
        .collect::<Vec<_>>())
}
pub(super) fn bits(v: &Value) -> u16 {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_u64())
        .filter(|&x| (2404..=2479).contains(&x) && (x - 2404) % 5 == 0)
        .fold(0, |m, x| m | 1 << ((x - 2404) / 5))
}
pub(super) fn allowed(p: &Value, s: &str) -> u16 {
    let r = &p["dongles"][s];
    match r["mode"].as_str() {
        Some("whitelist") => bits(&r["channels"]),
        Some("blacklist") => !bits(&r["channels"]),
        _ => !bits(&p["blacklist"]),
    }
}
pub(super) fn floor(d: &Value) -> u32 {
    d["minHome"]
        .as_u64()
        .map(|n| n as u32)
        .unwrap_or_else(|| minimum(n(d, "fw")))
}
pub(super) fn minimum(fw: i64) -> u32 {
    if fw < 0x30 {
        8
    } else if fw < 0x3a {
        5
    } else {
        4
    }
}
pub(super) fn range(v: &Value, key: &str, index: usize) -> Option<f64> {
    v[key].get(index)?.as_f64()
}
pub(super) fn at(v: &Value, key: &str, index: usize) -> String {
    range(v, key, index)
        .map(|x| format!("{x:.0}"))
        .unwrap_or_else(|| "—".into())
}
pub(super) fn xy(
    values: slint::ModelRc<f32>,
    span: i32,
    w: f32,
    h: f32,
    style: i32,
) -> slint::SharedString {
    use std::fmt::Write;
    let mut path = String::new();
    let mut first = None;
    let mut last = 0.;
    let mut previous: Option<(f32, f32)> = None;
    let mut dash_distance = 0.0_f64;
    let offset = (span as usize).saturating_sub(values.row_count());
    for (i, v) in values.iter().chain(std::iter::once(-1.)).enumerate() {
        if !v.is_finite() || v < 0. {
            previous = None;
            dash_distance = 0.0;
            if let Some(x0) = first.take() {
                if style == 1 {
                    let _ = write!(path, "L{last:.1} {h:.1} L{x0:.1} {h:.1} Z ");
                }
            }
            continue;
        }
        let x = (i + offset) as f32 * w / (span - 1).max(1) as f32;
        let y = (1. - v.clamp(0., 1.)) * h;
        last = x;
        if style == 3 {
            if let Some((px, py)) = previous {
                let length = f64::from((x - px).hypot(y - py));
                // Clip each seven-pixel dash to the segment. Keep the phase
                // across vertices so a change in slope never restarts a dash.
                let mut start = -dash_distance;
                while start < length {
                    let end = (start + 7.).min(length);
                    if end > start.max(0.) {
                        let at = |d| {
                            let k = (d / length) as f32;
                            (px + (x - px) * k, py + (y - py) * k)
                        };
                        let (sx, sy) = at(start.max(0.));
                        let (ex, ey) = at(end);
                        let _ = write!(path, "M{sx:.1} {sy:.1} L{ex:.1} {ey:.1} ");
                    }
                    start += 10.;
                }
                dash_distance = (dash_distance + length) % 10.;
            }
            previous = Some((x, y));
            continue;
        }
        if style == 2 {
            let _ = write!(path, "M{x:.1} {h:.1} L{x:.1} {y:.1} ");
            continue;
        }
        let _ = write!(
            path,
            "{}{x:.1} {y:.1} ",
            if first.is_some() { 'L' } else { 'M' }
        );
        if first.is_none() {
            first = Some(x);
        }
    }
    path.into()
}
