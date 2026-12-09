use crate::{language::Language, FirmwareGuides, GuideTarget, ToolButton, Workbench};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::rc::Rc;

fn rows<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    Rc::new(VecModel::from(items)).into()
}

pub fn operation_title(action: &str) -> Option<&'static str> {
    Some(match action {
        "guide-scan" => "Detect devices",
        "base-install" => "Install base station firmware",
        "base-restore" => "Restore base station firmware",
        "wireless-install" => "Install wireless radio firmware",
        "wireless-restore" => "Restore wireless radio firmware",
        "special-restore" => "Restore signed Index radio firmware",
        "open-guide" => "Install receiver firmware",
        _ => return None,
    })
}

pub fn guidance(action: &str) -> Option<&'static str> {
    Some(match action {
        "base-install" | "base-restore" => "Only use this operation with a Lighthouse 1.0 base station. Keep power connected while writing. The workbench will ask you to reconnect it for readback.",
        "wireless-install" | "wireless-restore" => "Check the selected device and radio model. The device turns off after accepting the transfer. Turn it back on to finish installation.",
        "special-restore" => "The workbench will restore the selected Index radio using the original signed SteamVR package.",
        "open-guide" => "Confirm that the selected board matches the receiver PCB. Keep the receiver connected until readback finishes.",
        _ => return None,
    })
}

fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn view_targets(targets: &[Value], route: &str, scanned: bool, l: Language) -> Vec<GuideTarget> {
    let restore = route == "restore";
    let action_name = if restore { "restore" } else { "install" };
    let note_name = if restore {
        "restoreNote"
    } else {
        "installNote"
    };
    let mut result = Vec::new();
    for group in ["base", "receiver", "wireless"] {
        let mut parents: Vec<(&str, Vec<&Value>)> = vec![];
        for t in targets.iter().filter(|v| {
            field(v, "group") == group && (field(v, "only").is_empty() || field(v, "only") == route)
        }) {
            let parent = field(
                t,
                if field(t, "choice").is_empty() {
                    "key"
                } else {
                    "parent"
                },
            );
            if let Some((_, values)) = parents.iter_mut().find(|(key, _)| *key == parent) {
                values.push(t);
            } else {
                parents.push((parent, vec![t]));
            }
        }
        if scanned && parents.is_empty() {
            result.push(GuideTarget {
                group: group.into(),
                model: l.text("No matching device detected.").into(),
                ..Default::default()
            });
        }
        for (_, variants) in parents {
            let t = variants[0];
            let has_choices = variants.iter().any(|v| !field(v, "choice").is_empty());
            let choices = variants
                .iter()
                .filter(|v| !field(v, "choice").is_empty())
                .map(|v| ToolButton {
                    caption: l.text(field(v, "choice")).into(),
                    action: format!("guide-choice:{}", field(v, "key")).into(),
                    selected: false,
                    available: true,
                })
                .collect();
            let note = if field(t, note_name).is_empty() {
                field(t, "note")
            } else {
                field(t, note_name)
            };
            result.push(GuideTarget {
                group: group.into(),
                model: l.text(field(t, "model")).into(),
                identifier: field(t, "identifier").into(),
                key: if field(t, action_name) == "host-page" {
                    field(t, "host").into()
                } else if has_choices {
                    "".into()
                } else {
                    field(t, "key").into()
                },
                operation: field(t, action_name).into(),
                note: l.text(note).into(),
                choices: rows(choices),
                selected_label: Default::default(),
            });
        }
    }
    result
}

pub fn refresh(ui: &Workbench, state: &Value, l: Language) {
    let route = ui.get_route();
    if !matches!(route.as_str(), "flash" | "restore") {
        return;
    }
    let global = ui.global::<FirmwareGuides>();
    let targets = state["guides"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let scanned = !targets.is_empty()
        || state["jobs"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|j| j["action"] == "guide-scan" && j["phase"] == "done");
    // Routine telemetry updates must preserve manual model selection. A fresh inventory
    // has fresh target generations and intentionally requires a new selection.
    let key = format!(
        "{}|{}|{}|{}|{}",
        ui.get_scenario(),
        route,
        l.code(),
        scanned,
        state["guides"]
    );
    if global.get_cache_key().as_str() == key {
        return;
    }
    global.set_targets(rows(view_targets(targets, route.as_str(), scanned, l)));
    global.set_scanned(scanned);
    global.set_cache_key(key.into());
}

pub fn pick(ui: &Workbench, action: &str) -> bool {
    let Some(key) = action.strip_prefix("guide-choice:") else {
        return false;
    };
    let model = ui.global::<FirmwareGuides>().get_targets();
    for (i, mut target) in model.iter().enumerate() {
        let Some(chosen) = target.choices.iter().find(|c| c.action == action) else {
            continue;
        };
        let choices = target
            .choices
            .iter()
            .map(|mut c| {
                c.selected = c.action == action;
                c
            })
            .collect();
        target.choices = rows(choices);
        target.selected_label = chosen.caption;
        target.key = key.into();
        model.set_row_data(i, target);
        break;
    }
    true
}

pub fn demo_targets() -> Value {
    json!([
        {"key":"base/demo","parent":"Lighthouse demo","kind":"base","group":"base","identifier":"E: · Lighthouse 1.0","model":"Lighthouse 1.0","install":"base-install","restore":"base-restore","generation":1},
        {"key":"wireless/demo","parent":"Watchman demo","kind":"wireless","group":"wireless","model":"VIVE Tracker 3.0","identifier":"RX-DEMO · LHR-DEMO","install":"wireless-install","restore":"wireless-restore","generation":1},
        {"key":"index-stock/demo","parent":"Index demo","kind":"index-stock","group":"receiver","model":"Valve Index","identifier":"INDEX-DEMO-RYB","restore":"special-restore","installNote":"Use the original signed SteamVR package to restore the Index radio.","generation":1},
        {"key":"dfu-port/demo/holyiot","parent":"DFU demo","kind":"dfu-port","group":"receiver","identifier":"COM7 · DEMO","model":"Nordic DFU","choice":"Holyiot 21017","variant":"holyiot","install":"open-guide","only":"flash","generation":1},
        {"key":"dfu-port/demo/pca10059","parent":"DFU demo","kind":"dfu-port","group":"receiver","identifier":"COM7 · DEMO","model":"Nordic DFU","choice":"Nordic PCA10059 Dongle","variant":"pca10059","install":"open-guide","only":"flash","generation":1}
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bootloader_models_require_a_choice_and_restore_only_offers_stock() {
        let demo = demo_targets();
        let data = demo.as_array().unwrap();
        let flash = view_targets(data, "flash", true, Language::English);
        let dfu = flash.iter().find(|t| t.operation == "open-guide").unwrap();
        assert_eq!(dfu.choices.row_count(), 2);
        assert!(dfu.key.is_empty());
        let restore = view_targets(data, "restore", true, Language::English);
        assert!(restore.iter().all(|t| t.operation != "open-guide"));
        assert!(restore.iter().any(|t| t.operation == "special-restore"));
        assert!(restore.iter().any(|t| t.operation == "base-restore"));
    }
}
