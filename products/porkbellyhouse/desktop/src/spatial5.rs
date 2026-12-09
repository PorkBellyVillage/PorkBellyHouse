use crate::{
    language::Language, live::Live, Spatial5, SpatialBaseRow, SpatialDeviceRow, SpatialMapPoint,
    Workbench,
};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    time::{Duration, Instant},
};

fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn txt<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn flag(v: &Value, k: &str) -> bool {
    v[k].as_bool().unwrap_or(false)
}
fn number(v: &Value, k: &str) -> i64 {
    v[k].as_i64().unwrap_or_default()
}
fn s(v: impl Into<SharedString>) -> SharedString {
    v.into()
}
fn display(text: &str) -> &str {
    if text.is_empty() {
        "—"
    } else {
        text
    }
}
fn coord(p: &Value) -> Option<[f64; 3]> {
    let point = [p[0].as_f64()?, p[1].as_f64()?, p[2].as_f64()?];
    point.iter().all(|n| n.is_finite()).then_some(point)
}
// A missing orientation from an older reader still has a usable position.
fn orientation(item: &Value) -> [f32; 4] {
    let q = &item["q"];
    let mut result = [0.; 4];
    for (i, dst) in result.iter_mut().enumerate() {
        let Some(v) = q[i].as_f64().filter(|n| n.is_finite()) else {
            return [0.; 4];
        };
        *dst = v as f32;
    }
    result
}
fn model<T: Clone + PartialEq + 'static>(
    previous: &ModelRc<T>,
    data: Vec<T>,
) -> Option<ModelRc<T>> {
    if let Some(vec) = previous.as_any().downcast_ref::<VecModel<T>>() {
        while vec.row_count() > data.len() {
            vec.remove(vec.row_count() - 1);
        }
        for (i, item) in data.into_iter().enumerate() {
            if i >= vec.row_count() {
                vec.push(item);
            } else if vec.row_data(i).as_ref() != Some(&item) {
                vec.set_row_data(i, item);
            }
        }
        None
    } else {
        Some(Rc::new(VecModel::from(data)).into())
    }
}

struct State {
    scenario: i32,
    demo: Value,
    demo_start: Instant,
    current: Value,
    lang: i32,
    last_route: String,
    selection: String,
    base: String,
    marker: String,
    confirmation: Option<(String, Vec<Value>)>,
    pending: BTreeMap<u64, (String, Instant)>,
    message: String,
    error: bool,
    result_errors: Vec<String>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            scenario: -1,
            demo: Value::Null,
            demo_start: Instant::now(),
            current: Value::Null,
            lang: -1,
            last_route: String::new(),
            selection: String::new(),
            base: String::new(),
            marker: String::new(),
            confirmation: None,
            pending: BTreeMap::new(),
            message: String::new(),
            error: false,
            result_errors: Vec::new(),
        }
    }
}

fn demo(scenario: i32) -> Value {
    let ids = ["LHB-38D142A8", "LHB-24E09BC1"];
    let bases = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            json!({"serial":id,"channel":if i==0{"3"}else{"8"},
        "lh2":true,"lit":true,"placed":true,"seen":true,"observations":640,"sigma":0.003,
        "learned":true,"q":if i==0{[0.43,-0.17,-0.86,-0.2]}else{[0.86,-0.2,0.44,0.1]},"p":if i==0{[-1.8,2.1,-1.2]}else{[1.8,2.2,1.2]}})
        })
        .collect::<Vec<_>>();
    let mut devices = vec![];
    if scenario == 0 || scenario == 2 || scenario == 4 {
        for (i, (serial, name, role)) in [
            ("LHR-4F2B16C8", "Tundra Tracker", "tracker"),
            ("LHR-3D80AA61", "VIVE Tracker 3.0", "tracker"),
        ]
        .into_iter()
        .enumerate()
        {
            devices.push(json!({"serial":serial,"model":name,"role":role,"connected":true,"enabled":true,
                "valid":true,"state":"tracking","battery":84-i*5,"p":[i as f64*1.1-0.8,0.82,0.27+i as f64*0.52],
                "q":[1.,0.,0.,0.],"primary":ids[0],"coverage":[{"base":ids[0],"frames":44,"sensors":8.0}]}));
        }
    }
    json!({"fresh":true,"generation":1,"room":{"id":"Room 01","epoch":1,"learned":2,"seen":2,"settled":true},
        "devices":devices,"bases":bases,"management":{"manage":true,"autoPower":false,"sleep":"standby","adapter":true,
        "scanned":true,"stations":ids.map(|id|json!({"serial":id,"ok":true}))},"calibration":{"available":true,"floorY":0.0}})
}

fn with_slots(ui: &Workbench, source: &Value) -> Value {
    let mut snapshot = if source.is_object() {
        source.clone()
    } else {
        json!({})
    };
    let mut paired = vec![];
    let tracked = rows(&source["devices"]);
    for r in ui
        .get_receivers()
        .iter()
        .filter(|r| r.connected && !r.pending && !r.denied)
    {
        for (index, slot) in r.slots.iter().enumerate().filter(|(_, slot)| slot.paired) {
            let hardware = slot.serial.as_str();
            let id = if hardware.is_empty() || hardware == "—" {
                format!("pair/{}/{}", r.serial, slot.pair_id)
            } else {
                hardware.to_string()
            };
            let tracked = tracked.iter().find(|d| txt(d, "serial") == id);
            let mut d = tracked.cloned().unwrap_or_else(|| {
                json!({"serial":id,"model":slot.device.as_str(),
                "name":slot.nickname.as_str(),"connected":slot.online})
            });
            d["tracked"] = json!(tracked.is_some());
            d["hardware"] = json!(hardware);
            d["receiver"] = json!(r.serial.as_str());
            d["letter"] = json!(r.letter.as_str());
            d["slot"] = json!(index);
            d["rf"] = json!([
                slot.signal.as_str(),
                slot.device_signal.as_str(),
                slot.rate.as_str(),
                slot.response.as_str()
            ]);
            if let Some(other) = paired.iter().position(|v: &Value| txt(v, "serial") == id) {
                if slot.online {
                    paired[other] = d;
                }
            } else {
                paired.push(d);
            }
        }
    }
    for d in tracked {
        if !paired.iter().any(|p| p["serial"] == d["serial"]) {
            let mut d = d.clone();
            d["tracked"] = json!(true);
            paired.push(d);
        }
    }
    snapshot["devices"] = json!(paired);
    snapshot
}
fn render(ui: &Workbench, state: &State, data: &Value, lang: Language) {
    let g = ui.global::<Spatial5>();
    let t = |key: &str| lang.text(key);
    let mut devices = Vec::new();
    let mut bases = Vec::new();
    let mut points = Vec::new();
    for d in rows(&data["devices"]) {
        let serial = txt(d, "serial");
        let name = [txt(d, "name"), txt(d, "model"), serial]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or("—");
        let online = flag(d, "connected");
        let valid = online && flag(d, "valid");
        let p = coord(&d["p"]).filter(|_| valid);
        let role = match txt(d, "role") {
            "controller" => t("Controller"),
            "tracker" => t("Tracker"),
            "hmd" => t("Headset"),
            v => v.to_owned(),
        };
        let mut pose = p
            .map(|[x, y, z]| format!("X  {x:.2} m     Y  {y:.2} m     Z  {z:.2} m"))
            .unwrap_or_else(|| t("No valid pose"));
        if let Some([x, y, z]) = coord(&d["v"]).filter(|_| valid) {
            pose.push_str(&format!(
                "     ·     {:.2} m/s",
                (x * x + y * y + z * z).sqrt()
            ));
        }
        let light = rows(&d["coverage"])
            .iter()
            .map(|c| {
                format!(
                    "{} · {} {} · {:.1} {}",
                    txt(c, "base"),
                    number(c, "frames"),
                    t("sweeps"),
                    c["sensors"].as_f64().unwrap_or(0.),
                    t("sensors")
                )
            })
            .collect::<Vec<_>>()
            .join("    /    ");
        devices.push(SpatialDeviceRow {
            serial: s(serial),
            hardware:s(d["hardware"].as_str().unwrap_or(serial)),
            group:s(if let Some(letter)=d["letter"].as_str(){format!("{} {}",t("Dongle"),letter)}else{t("Driver devices")}),
            tracked:flag(d,"tracked"),
            link:s(if let Some(receiver)=d["receiver"].as_str(){
                format!("{} {}   ·   {} {:02}   ·   {}\n{}  {} dBm    /    {} dBm     ·     {} kB/s     ·     {}",
                    t("Dongle"),txt(d,"letter"),t("Slot"),number(d,"slot"),receiver,t("Signal"),
                    d["rf"][0].as_str().unwrap_or("—"),d["rf"][1].as_str().unwrap_or("—"),
                    d["rf"][2].as_str().unwrap_or("—"),d["rf"][3].as_str().unwrap_or("—"))
            }else{String::new()}),
            name: s(name),
            role: s(role.as_str()),
            online,
            valid,
            summary: s(format!(
                "{role}   ·   {}   ·   {}  {}     ·     {}  {}",
                display(txt(d, "model")),
                t("Primary base"),
                display(txt(d, "primary")),t("Battery"),d["battery"].as_i64().map(|b|format!("{b}%")).unwrap_or_else(||"—".into())
            )),
            pose: s(pose),
            coverage: s(light),
            enabled: flag(d, "enabled"),
            imu: !flag(d, "imuDisabled"),
            headset: txt(d, "role") == "hmd",
            tracker: txt(d, "role") == "tracker",
            nickname: s(txt(d, "name")),
            status: s(if !online {
                t("Offline")
            } else if valid {
                t("Tracking")
            } else {
                t("Connected")
            }),
            battery: s(d["battery"]
                .as_i64()
                .map(|b| format!("{b}%{}", if flag(d, "charging") { " ⚡" } else { "" }))
                .unwrap_or_else(|| "—".into())),
        });
        if let Some(p) = p {
            points.push((serial.to_owned(), name.to_owned(), false, p, orientation(d)));
        }
    }
    let manage = &data["management"];
    let stations = rows(&manage["stations"]);
    let reachable = flag(manage, "manage") && flag(manage, "adapter");
    for b in rows(&data["bases"]) {
        let serial = txt(b, "serial");
        let second = flag(b, "lh2");
        let placed = flag(b, "placed") || flag(b, "origin");
        let st = stations.iter().find(|x| txt(x, "serial") == serial);
        let ble = st
            .map(|x| {
                if flag(x, "busy") {
                    t("Sending…")
                } else if x["ok"] == false {
                    format!("{} · {}", t("Failed"), txt(x, "error"))
                } else {
                    txt(x, "action").to_string()
                }
            })
            .unwrap_or_else(|| {
                if flag(manage, "manage") {
                    t("Not found over Bluetooth")
                } else {
                    String::new()
                }
            });
        let channel = txt(b, "channel");
        let observing: Vec<_> = rows(&data["devices"])
            .iter()
            .filter(|d| {
                rows(&d["coverage"])
                    .iter()
                    .any(|c| txt(c, "base") == serial && number(c, "frames") > 0)
            })
            .map(|d| txt(d, "serial"))
            .collect();
        let placement = if flag(b, "origin") {
            t("Origin")
        } else if flag(b, "locked") {
            t("Locked")
        } else if placed {
            t("Learned")
        } else {
            t("Learning")
        };
        let visibility = if observing.is_empty() {
            String::new()
        } else {
            format!("\n{}   {}", t("Visible to"), observing.join("   ·   "))
        };
        bases.push(SpatialBaseRow {
            serial: s(serial),
            second,
            generation: s(if second {
                "Lighthouse 2.0"
            } else {
                "Lighthouse 1.0"
            }),
            channel: s(format!("{}  {}", t("Channel"), display(channel))),
            channel_number: channel.parse().unwrap_or(0),
            status: s(if flag(b, "lit") {
                t("On")
            } else {
                t("No light observed")
            }),
            lit: flag(b, "lit"),
            placed,
            details: s(format!(
                "{placement}     ·     {}  {}     ·     {}  {}     ·     σ  {:.3} m{visibility}",
                t("Observations"),
                number(b, "observations"),
                t("Faults"),
                number(b, "faults"),
                b["sigma"].as_f64().unwrap_or(0.)
            )),
            ble: s(ble),
            reachable: reachable && st.is_some_and(|x| !flag(x, "busy")),
        });
        if let Some(p) = coord(&b["p"]).filter(|_| placed) {
            points.push((
                serial.to_string(),
                serial.to_string(),
                true,
                p,
                orientation(b),
            ));
        }
    }
    let markers: Vec<_> = points
        .into_iter()
        .filter(|_| flag(data, "fresh"))
        .map(
            |(serial, name, base, [x, y, z], [qw, qx, qy, qz])| SpatialMapPoint {
                serial: s(serial),
                name: s(name),
                base,
                x: x as f32,
                y: y as f32,
                z: z as f32,
                qw,
                qx,
                qy,
                qz,
            },
        )
        .collect();
    // Projection depends on the whole model. Publish one coherent pose frame when it changes.
    if !g.get_points().iter().eq(markers.iter().cloned()) {
        g.set_points(Rc::new(VecModel::from(markers)).into());
    }
    if let Some(selected) = devices
        .iter()
        .find(|d| d.serial.as_str() == state.selection)
    {
        g.set_selected(selected.clone());
    }
    if let Some(m) = model(&g.get_devices(), devices) {
        g.set_devices(m);
    }
    if let Some(m) = model(&g.get_bases(), bases) {
        g.set_bases(m);
    }
    g.set_device_id(s(state.selection.as_str()));
    g.set_base_id(s(state.base.as_str()));
    g.set_marker(s(
        if g.get_points()
            .iter()
            .any(|p| p.serial == state.marker.as_str())
        {
            &state.marker
        } else {
            ""
        },
    ));
    g.set_room_key(s(format!(
        "{}/{}/{}/{}",
        state.scenario, data["generation"], data["room"]["id"], data["room"]["epoch"]
    )));
    let floor = data["calibration"]["floorY"]
        .as_f64()
        .filter(|h| h.is_finite())
        .unwrap_or_else(|| g.get_points().iter().map(|p| p.y as f64).fold(0., f64::min));
    g.set_floor_y(floor as f32);
    g.set_fresh(flag(data, "fresh"));
    g.set_room_name(s(display(txt(&data["room"], "id"))));
    g.set_learn(s(if flag(data, "fresh") {
        format!(
            "{}   ·   {} / {}   {}",
            if flag(&data["room"], "settled") {
                t("Ready")
            } else {
                t("Learning")
            },
            number(&data["room"], "learned"),
            number(&data["room"], "seen"),
            t("base stations placed")
        )
    } else {
        "—".into()
    }));
    g.set_steamvr(flag(data, "steamvr"));
    g.set_can_calibrate(flag(&data["calibration"], "available"));
    g.set_floor(s(data["calibration"]["floorY"]
        .as_f64()
        .map(|v| format!("{v:.2} m"))
        .unwrap_or_else(|| "—".into())));
    g.set_adapter(flag(manage, "adapter"));
    g.set_managed(flag(manage, "manage"));
    g.set_automatic(flag(manage, "autoPower"));
    g.set_sleep_off(txt(manage, "sleep") == "off");
    let ble_status = if !txt(manage, "error").is_empty() {
        txt(manage, "error").into()
    } else if !flag(manage, "adapter") {
        t("No Bluetooth adapter found")
    } else if flag(manage, "scanning") {
        t("Scanning...")
    } else {
        format!(
            "{}   ·   {} {}",
            t("Bluetooth adapter ready"),
            stations.len(),
            t("stations discovered")
        )
    };
    g.set_ble_status(s(ble_status));
    g.set_status(s(state.message.as_str()));
    g.set_failed(state.error);
    g.set_pending(!state.pending.is_empty());
    let (title, target) = state
        .confirmation
        .as_ref()
        .map(|(title, requests)| {
            let d = &requests[0];
            let target = match txt(d, "cmd") {
                "resetRoom" => format!(
                    "{}   {}",
                    display(txt(d, "room")),
                    t("All base stations will be learned again.")
                ),
                "calibrate" => format!(
                    "{}   {}",
                    display(txt(d, "room")),
                    t("Put your controllers on the floor")
                ),
                "baseChannel" => {
                    format!("{} · {} {}", txt(d, "serial"), t("Channel"), d["channel"])
                }
                "basePower" => format!(
                    "{} · {}",
                    requests
                        .iter()
                        .map(|v| txt(v, "serial"))
                        .collect::<Vec<_>>()
                        .join(", "),
                    t(match txt(d, "state") {
                        "off" => "Power off",
                        "standby" => "Standby",
                        _ => "Wake",
                    })
                ),
                _ => requests
                    .iter()
                    .map(|v| txt(v, "serial"))
                    .collect::<Vec<_>>()
                    .join("   ·   "),
            };
            (t(title), target)
        })
        .unwrap_or_default();
    g.set_confirm_title(s(title));
    g.set_confirm_target(s(target));
    g.set_floor_armed(
        state
            .confirmation
            .as_ref()
            .is_some_and(|(_, r)| txt(&r[0], "cmd") == "calibrate"),
    );
}
fn simulated(data: &mut Value, cmd: &Value) -> Result<(), &'static str> {
    let id = txt(cmd, "serial");
    let find = |v: &Value| txt(v, "serial") == id;
    match txt(cmd, "cmd") {
        "identify" | "powerOff" | "enable" | "imu" | "renameTracker" => {
            let d = data["devices"]
                .as_array_mut()
                .and_then(|a| a.iter_mut().find(|x| find(x)))
                .ok_or("Device is no longer available")?;
            match txt(cmd, "cmd") {
                "identify" if !flag(d, "connected") => return Err("Device is not connected"),
                "powerOff" => {
                    d["connected"] = json!(false);
                    d["valid"] = json!(false);
                }
                "enable" => d["enabled"] = cmd["enabled"].clone(),
                "imu" => d["imuDisabled"] = json!(!flag(cmd, "enabled")),
                "renameTracker" => {
                    if txt(cmd, "name").len() > 63 {
                        return Err("Tracker name is too long");
                    }
                    d["name"] = cmd["name"].clone();
                }
                _ => {}
            }
        }
        "baseChannel" | "basePower" => {
            let b = data["bases"]
                .as_array_mut()
                .and_then(|a| a.iter_mut().find(|x| find(x)))
                .ok_or("Base station is no longer available")?;
            if txt(cmd, "cmd") == "basePower" {
                b["lit"] = json!(txt(cmd, "state") == "on");
            } else {
                b["channel"] = json!(number(cmd, "channel").to_string());
            }
        }
        "baseScan" => data["management"]["scanned"] = json!(true),
        "baseStations" => {
            for k in ["manage", "autoPower", "sleep"] {
                if let Some(v) = cmd.get(k) {
                    data["management"][k] = v.clone();
                }
            }
        }
        "calibrate" => data["calibration"]["floorY"] = json!(0.0),
        "resetRoom" => {
            data["room"]["epoch"] = json!(number(&data["room"], "epoch") + 1);
            data["room"]["learned"] = json!(0);
            data["room"]["settled"] = json!(false);
            if let Some(bs) = data["bases"].as_array_mut() {
                for b in bs {
                    b["placed"] = json!(false);
                    b["learned"] = json!(false);
                }
            }
            data["calibration"]["available"] = json!(false);
        }
        _ => return Err("Unknown spatial command"),
    }
    Ok(())
}

impl State {
    fn reset_selection(&mut self) {
        self.selection.clear();
        self.base.clear();
        self.marker.clear();
        self.confirmation = None;
    }
    fn update(&mut self, ui: &Workbench, live: &Live, force: bool) {
        let scenario = ui.get_scenario();
        let route = ui.get_route().to_string();
        let lang = ui.get_language_index();
        let language = Language::SUPPORTED
            .get(lang as usize)
            .copied()
            .unwrap_or_default();
        let source_changed = self.scenario != scenario;
        if source_changed {
            self.reset_selection();
            self.pending.clear();
            self.result_errors.clear();
            self.message.clear();
            self.error = false;
            self.demo = if scenario != 5 {
                demo(scenario)
            } else {
                Value::Null
            };
            self.demo_start = Instant::now();
            self.scenario = scenario;
        }
        let data = if scenario == 5 {
            &live.workspace["spatial"]
        } else {
            &self.demo
        };
        let identity_changed = self.current["generation"] != data["generation"]
            || self.current["fresh"] != data["fresh"];
        if identity_changed {
            self.reset_selection();
        }
        if self.last_route != route {
            self.confirmation = None;
        }
        let mut changed = false;
        if !self.pending.is_empty() {
            for r in rows(&live.workspace["spatial_results"]) {
                if let Some((id, _)) = r["id"].as_u64().and_then(|k| self.pending.remove(&k)) {
                    if !flag(r, "ok") {
                        self.result_errors.push(format!(
                            "{}  {}",
                            id,
                            language.text(txt(r, "error"))
                        ));
                    }
                    changed = true;
                }
            }
            let mut lost = Vec::new();
            self.pending.retain(|_, (id, start)| {
                let stale = identity_changed || start.elapsed() > Duration::from_secs(18);
                if stale {
                    lost.push(format!(
                        "{}  {}",
                        id,
                        language.text("Driver did not confirm the command")
                    ));
                }
                !stale
            });
            changed |= !lost.is_empty();
            self.result_errors.extend(lost);
            if self.pending.is_empty() {
                self.error = !self.result_errors.is_empty();
                self.message = if self.error {
                    self.result_errors.join("   ·   ")
                } else {
                    language.text("Driver acknowledged the command")
                };
            }
        }
        if !matches!(route.as_str(), "devices" | "bases" | "room") {
            self.last_route = route;
            return;
        }
        let data = if scenario == 5 {
            &live.workspace["spatial"]
        } else {
            &self.demo
        };
        let mut data = with_slots(ui, data);
        if scenario != 5 && route == "room" {
            let time = self.demo_start.elapsed().as_secs_f64();
            if let Some(devices) = data["devices"].as_array_mut() {
                for (i, d) in devices.iter_mut().enumerate() {
                    if let Some([x, y, z]) =
                        coord(&d["p"]).filter(|_| flag(d, "valid") && flag(d, "connected"))
                    {
                        let phase = time * 0.8 + i as f64;
                        d["p"] = json!([
                            x + phase.sin() * 0.32,
                            y + (phase * 0.7).sin() * 0.14,
                            z + phase.cos() * 0.24
                        ]);
                    }
                }
            }
        }
        if !force
            && !source_changed
            && self.last_route == route
            && self.lang == lang
            && self.current == data
            && !changed
        {
            return;
        }
        let candidates = rows(&data["devices"]);
        if !candidates
            .iter()
            .any(|v| txt(v, "serial") == self.selection)
        {
            self.selection = candidates
                .iter()
                .find(|v| flag(v, "connected"))
                .or_else(|| candidates.first())
                .map(|v| txt(v, "serial").to_string())
                .unwrap_or_default();
        }
        render(ui, self, &data, language);
        self.current = data;
        self.lang = lang;
        self.last_route = route;
    }
    fn requests(&self, op: &str, id: &str, val: &str) -> Vec<Value> {
        let src = &self.current;
        let mut args = json!({"cmd":op,"generation":src["generation"]});
        if !id.is_empty() {
            args["serial"] = json!(id);
        }
        match op {
            "powerOff" | "identify" | "baseScan" => {}
            "enable" | "imu" => args["enabled"] = json!(val == "true"),
            "renameTracker" => args["name"] = json!(val),
            "basePower" => args["state"] = json!(val),
            "baseChannel" => args["channel"] = json!(val.parse::<u8>().unwrap_or(0)),
            "manage" | "autoPower" | "sleep" => {
                args["cmd"] = json!("baseStations");
                args[op] = if op == "sleep" {
                    json!(val)
                } else {
                    json!(val == "true")
                };
            }
            "resetRoom" | "calibrate" => {
                args["room"] = src["room"]["id"].clone();
                args["epoch"] = src["room"]["epoch"].clone();
            }
            "allPower" => {
                let ble = rows(&src["management"]["stations"]);
                return rows(&src["bases"]).iter().filter(|b|
                ble.iter().any(|st|st["serial"]==b["serial"] && !flag(st,"busy"))).map(|b|
                json!({"cmd":"basePower","serial":b["serial"],"state":val,"generation":src["generation"]})).collect();
            }
            _ => return vec![],
        }
        vec![args]
    }
    fn dispatch(&mut self, live: &mut Live, requests: Vec<Value>, lang: Language) {
        self.result_errors.clear();
        for args in requests {
            if self.scenario == 5 {
                if let Some(id) = live.workspace_command("spatial", args.clone()) {
                    self.pending
                        .insert(id, (txt(&args, "serial").into(), Instant::now()));
                } else {
                    self.result_errors
                        .push(lang.text("Driver connection changed"));
                }
            } else if let Err(err) = simulated(&mut self.demo, &args) {
                self.result_errors.push(lang.text(err));
            }
        }
        self.error = !self.result_errors.is_empty();
        self.message = if self.error {
            self.result_errors.join("   ·   ")
        } else if self.scenario != 5 {
            lang.text("Simulation updated")
        } else {
            lang.text("Waiting for driver reply")
        };
    }
    fn action(&mut self, ui: &Workbench, live: &mut Live, op: &str, id: &str, val: &str) {
        // Keep confirmations tied to the snapshot the user saw, including its source, room and session.
        self.update(ui, live, false);
        let language = Language::SUPPORTED
            .get(ui.get_language_index() as usize)
            .copied()
            .unwrap_or_default();
        let select = |selected: &mut String| {
            if selected == id {
                selected.clear();
            } else {
                *selected = id.into();
            }
        };
        match op {
            "select" => self.selection = id.into(),
            "slot" => {
                if let Some(d) = rows(&self.current["devices"])
                    .iter()
                    .find(|d| txt(d, "serial") == id && d["receiver"].is_string())
                {
                    ui.invoke_show_spatial_slot(
                        txt(d, "receiver").into(),
                        number(d, "slot") as i32,
                    );
                }
            }
            "base" => select(&mut self.base),
            "map" => {
                self.marker = id.into();
                ui.invoke_navigate("room".into());
            }
            "marker" => select(&mut self.marker),
            "cancel" => self.confirmation = None,
            "confirm" => {
                if let Some((_, req)) = self.confirmation.take() {
                    self.dispatch(live, req, language);
                }
            }
            _ if self.pending.is_empty() && flag(&self.current, "fresh") => {
                let requests = self.requests(op, id, val);
                if requests.is_empty() {
                    self.error = true;
                    self.message = language.text("No available target");
                } else {
                    let confirm = match op {
                        "resetRoom" => Some("Reset the room?"),
                        "calibrate" => Some("Calibrate floor"),
                        "powerOff" => Some("Power off?"),
                        "basePower" | "allPower" if val != "on" => {
                            Some("Change base station power?")
                        }
                        "baseChannel" => Some("Set channel"),
                        _ => None,
                    };
                    if let Some(title) = confirm {
                        self.confirmation = Some((title.into(), requests));
                    } else {
                        self.dispatch(live, requests, language);
                    }
                }
            }
            _ => {}
        }
        self.update(ui, live, true);
    }
}

pub fn wire(ui: &Workbench, live: Rc<RefCell<Live>>) {
    crate::room_map::wire(ui);
    let state = Rc::new(RefCell::new(State::default()));
    let weak = ui.as_weak();
    let source = live.clone();
    let controller = state.clone();
    ui.global::<Spatial5>().on_poll(move || {
        if let Some(ui) = weak.upgrade() {
            if let Ok(source) = source.try_borrow() {
                controller.borrow_mut().update(&ui, &source, false);
            }
        }
    });
    let weak = ui.as_weak();
    ui.global::<Spatial5>().on_act(move |cmd, id, value| {
        if let Some(ui) = weak.upgrade() {
            if cmd == "log" {
                let serial = rows(&state.borrow().current["devices"])
                    .iter()
                    .find(|d| txt(d, "serial") == id.as_str())
                    .map(|d| txt(d, "receiver").to_owned());
                if let Some(serial) = serial.filter(|s| !s.is_empty()) {
                    ui.invoke_navigate("log".into());
                    ui.global::<crate::Diagnostics5>()
                        .invoke_act(format!("diag-ui/source/{serial}").into());
                }
                return;
            }
            state
                .borrow_mut()
                .action(&ui, &mut live.borrow_mut(), &cmd, &id, &value);
        }
    });
}
pub fn refresh(ui: &Workbench, _: &Live) {
    ui.global::<Spatial5>().invoke_poll();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workbench_selects_by_serial_and_requires_confirmation_for_room_reset() {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        use std::{cell::Cell, io::Write};
        let surface = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let clock = Rc::new(Cell::new(Duration::from_secs(1)));
        slint::platform::set_platform(Box::new(crate::native_test::TestDisplay {
            surface: surface.clone(),
            time: clock.clone(),
        }))
        .unwrap();
        let session = crate::WorkbenchSession::with_motion_preference(None, || false).unwrap();
        let ui = &session.ui;
        ui.invoke_set_scenario(0);
        ui.show().unwrap();
        surface.set_size(slint::PhysicalSize::new(1250, 870));
        let space = ui.global::<Spatial5>();
        let visit = |route: &str| {
            ui.invoke_navigate(route.into());
            space.invoke_poll();
            clock.set(clock.get() + Duration::from_secs(1));
            slint::platform::update_timers_and_animations();
        };
        let capture = |route: &str| {
            if let Some(dir) = std::env::var_os("PBH_REVIEW_DIR") {
                let pixels = ui.window().take_snapshot().unwrap();
                let mut file = std::io::BufWriter::new(
                    std::fs::File::create(
                        std::path::PathBuf::from(dir).join(format!("stage5-{route}.ppm")),
                    )
                    .unwrap(),
                );
                writeln!(file, "P6\n{} {}\n255", pixels.width(), pixels.height()).unwrap();
                for p in pixels.as_slice() {
                    file.write_all(&[p.r, p.g, p.b]).unwrap();
                }
            }
        };
        visit("devices");
        assert_eq!(space.get_devices().row_count(), 7);
        let device = space.get_devices().iter().find(|d| d.online).unwrap();
        space.invoke_act("select".into(), device.serial.clone(), "".into());
        assert_eq!(space.get_device_id(), device.serial);
        visit("devices");
        capture("devices");
        space.invoke_act("log".into(), device.serial.clone(), "".into());
        assert_eq!(ui.get_route(), "log");
        visit("devices");
        space.invoke_act("slot".into(), device.serial.clone(), "".into());
        assert_eq!(ui.get_route(), "slots");
        visit("bases");
        assert_eq!(space.get_bases().row_count(), 2);
        let base = space.get_bases().row_data(1).unwrap();
        assert!(base.reachable);
        space.invoke_act("baseChannel".into(), base.serial.clone(), "12".into());
        assert!(space.get_confirm_target().contains("12"));
        assert!(space.get_confirm_target().contains(base.serial.as_str()));
        space.invoke_act("cancel".into(), "".into(), "".into());
        capture("bases");
        space.invoke_act("map".into(), base.serial.clone(), "".into());
        assert_eq!(ui.get_route(), "room");
        assert_eq!(space.get_marker(), base.serial);
        visit("room");
        capture("room");
        surface.set_size(slint::PhysicalSize::new(760, 760));
        visit("room");
        capture("room-narrow");
        visit("bases");
        capture("bases-narrow");
        surface.set_size(slint::PhysicalSize::new(1250, 870));
        visit("room");
        space.invoke_act("calibrate".into(), "".into(), "".into());
        assert!(space.get_floor_armed());
        space.invoke_act("cancel".into(), "".into(), "".into());
        assert!(!space.get_floor_armed());
        space.invoke_act("resetRoom".into(), "".into(), "".into());
        assert!(!space.get_confirm_title().is_empty());
        assert_eq!(space.get_points().row_count(), 4);
        space.invoke_act("cancel".into(), "".into(), "".into());
        assert!(space.get_confirm_title().is_empty());
        space.invoke_act("resetRoom".into(), "".into(), "".into());
        space.invoke_act("confirm".into(), "".into(), "".into());
        assert_eq!(space.get_points().row_count(), 2);

        // Drive the live path with successive driver snapshots, independent of the simulator.
        ui.set_scenario(5);
        let mut live = Live::default();
        live.workspace = json!({"spatial":demo(0)});
        let mut state = State::default();
        state.update(ui, &live, false);
        let original = space.get_points().iter().find(|p| !p.base).unwrap();
        live.workspace["spatial"]["devices"][0]["p"] = json!([1.25, 2.4, -0.75]);
        state.update(ui, &live, false);
        let moved = space
            .get_points()
            .iter()
            .find(|p| p.serial == original.serial)
            .unwrap();
        assert_eq!((moved.x, moved.y, moved.z), (1.25, 2.4, -0.75));
        assert_eq!(moved.qw, 1.);
        live.workspace["spatial"]["devices"][0]["valid"] = false.into();
        state.update(ui, &live, false);
        assert!(space
            .get_points()
            .iter()
            .all(|p| p.serial != original.serial));
        live.workspace["spatial"]["fresh"] = false.into();
        state.update(ui, &live, false);
        assert_eq!(space.get_points().row_count(), 0);
    }
    #[test]
    fn projection_rejects_missing_coordinates() {
        assert_eq!(coord(&json!([1.0, null, 0])), None);
        assert_eq!(coord(&json!([-1.0, 2.7, 3.0])), Some([-1.0, 2.7, 3.0]));
    }
    #[test]
    fn room_writes_bind_session_and_epoch_and_batch_only_available_targets() {
        let mut st = State::default();
        st.current = demo(0);
        let command = st.requests("resetRoom", "", "").remove(0);
        assert_eq!(command["room"], "Room 01");
        assert_eq!(command["generation"], 1);
        assert_eq!(command["epoch"], 1);
        st.current["management"]["stations"][0]["busy"] = json!(true);
        assert_eq!(st.requests("allPower", "", "off").len(), 1);
    }
    #[test]
    fn simulated_command_uses_serial_and_keeps_real_data_separate() {
        let original = demo(0);
        let mut data = original.clone();
        simulated(
            &mut data,
            &json!({"cmd":"powerOff","serial":"LHR-3D80AA61"}),
        )
        .unwrap();
        assert_eq!(original["devices"][1]["connected"], true);
        assert_eq!(data["devices"][0]["connected"], true);
        assert_eq!(data["devices"][1]["valid"], false);
        assert!(simulated(&mut data, &json!({"cmd":"powerOff","serial":"gone"})).is_err());
    }
}
