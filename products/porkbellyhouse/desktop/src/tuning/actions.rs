use super::*;
impl Controller {
    fn remember(&mut self, s: &str, op: &str, args: &Value, id: Option<u64>, gen: u64) {
        self.requests.insert(
            s.into(),
            Request {
                op: op.into(),
                channel_tab: (self.route == "channels").then_some(self.tab),
                args: args.clone(),
                id: id.unwrap_or(0),
                gen,
                status: if id.is_none() {
                    "failed"
                } else if self.live || op == "scan" {
                    "reading"
                } else {
                    "done"
                }
                .into(),
                reason: if id.is_none() { "busy" } else { "" }.into(),
                since: Instant::now(),
                previous_scan_at: self.units.iter().find(|u| u.serial == s).map_or(0., |u| f(&u.data, "scanAt")),
            },
        );
    }
    pub(super) fn dispatch(&mut self, live: &mut Live, s: &str, op: &str, mut args: Value) {
        let Some(u) = self.units.iter().find(|u| u.serial == s).cloned() else {
            return;
        };
        if !u.writable() || self.requests.get(s).is_some_and(|r| r.status == "reading") {
            self.banner = "Device busy".into();
            return;
        }
        args["serial"] = json!(s);
        args["generation"] = json!(u.generation);
        let v = n(&args, "value");
        let scanning = n(&u.data, "total") > 0;
        let diagnosing = yes(&u.data["diag"], "active");
        if (matches!(op, "scan" | "diag") && (scanning || diagnosing)) || (op == "stopDiag" && !diagnosing) {
            self.banner = "Device busy".into();
            return;
        }
        let id = if self.live {
            live.tune(op, args.clone())
        } else {
            self.last_demo_id += 1;
            let id = self.last_demo_id;
            let state = self.overrides.entry(s.into()).or_insert_with(|| json!({}));
            match op {
                "timing" | "defaultTiming" => {
                    state["timing"] = json!(v);
                    if op == "defaultTiming" {
                        state["job"]["pin"] = json!(-1);
                    } else if n(&u.data["job"], "pin") > 0 {
                        state["job"]["pin"] = json!(v);
                    }
                }
                "pin" => state["job"]["pin"] = json!(v),
                "scan" | "diag" => {
                    state["passes"] = u.data["passes"].clone();
                    state["scanAt"] = u.data["scanAt"].clone();
                    if op == "scan" {
                        state["scanStart"] = json!(self.epoch.elapsed().as_secs());
                        state["scanGoal"] = json!(v);
                        state["scanId"] = json!(id);
                    } else {
                        state.as_object_mut().unwrap().remove("scanStart");
                        state["diag"] = json!({"active":true,"report":false,"mode":v,"start":self.epoch.elapsed().as_secs()});
                    }
                }
                "stopDiag" => {
                    state["passes"] = u.data["passes"].clone();
                    state["scanAt"] = u.data["scanAt"].clone();
                    state["diag"] = u.data["diag"].clone();
                    state["diag"]["active"] = json!(false);
                    state["diag"]["report"] = json!(n(&u.data["diag"], "ticks") > 0 || n(&u.data["diag"], "passes") > 0);
                }
                "clearDiag" => state["diag"] = json!({"active":false,"report":false}),
                "sockets" => state["mask"] = json!(v),
                "enabled" => state["enabled"] = json!(v != 0),
                "adaptive" | "restore" => state["home"] = json!(v),
                "link" | "unlink" => {
                    let link = op == "link";
                    let peer = args["peer"].as_str().unwrap_or("");
                    let base = self
                        .units
                        .iter()
                        .find(|u| u.serial == peer)
                        .map_or(0, |v| n(&v.data, "base"));
                    state["role"] = json!(i32::from(link));
                    state["running"] = state["role"].clone();
                    state["main"] = json!(if link { base } else { 0 });
                    state["socket"] = json!(v);
                    if let Some(main) = self.units.iter().find(|u| u.serial == peer) {
                        let mask = n(&main.data, "mask");
                        self.overrides
                            .entry(peer.into())
                            .or_insert_with(|| json!({}))["mask"] = json!(if link {
                            mask | (1 << v)
                        } else {
                            mask & !(1 << v)
                        });
                    }
                }
                _ => {}
            }
            Some(id)
        };
        self.remember(s, op, &args, id, u.generation);
    }
    fn policy_command(&mut self, live: &mut Live, retry: Option<&str>) {
        let active = json!(self
            .units
            .iter()
            .filter(|u| !u.repeater())
            .map(|u| (u.serial.clone(), u.generation))
            .collect::<BTreeMap<_, _>>());
        let targets = if let Some(s) = retry {
            json!({(s):active[s]})
        } else {
            self.targets.clone()
        };
        if retry.is_none() && (active != targets || self.before != self.policy) {
            self.banner = "Settings changed; reopen the editor".into();
            return;
        }
        let wanted = retry
            .and_then(|s| self.requests.get(s).map(|r| r.args["policy"].clone()))
            .or_else(|| self.draft.clone())
            .unwrap_or_else(|| self.policy.clone());
        if !channels::global_has_minimum(&wanted) {
            self.banner = "Too few allowed channels".into();
            return;
        }
        for u in self
            .units
            .iter()
            .filter(|u| targets.get(&u.serial).is_some())
        {
            if self
                .requests
                .get(&u.serial)
                .is_some_and(|r| r.status == "reading")
            {
                self.banner = "Device busy".into();
                return;
            }
            if allowed(&wanted, &u.serial).count_ones() < floor(&u.data) {
                self.banner = "Too few allowed channels".into();
                return;
            }
            if self.auto.contains_key(&u.serial) {
                self.banner = "Stop dynamic tuning before editing its baseline".into();
                return;
            }
        }
        let args = json!({"targets":targets,"before":self.before,"policy":wanted});
        let id = if self.live {
            live.tune(
                if retry.is_some() {
                    "retryPolicy"
                } else {
                    "policy"
                },
                args.clone(),
            )
        } else {
            self.demo_policy = wanted.clone();
            self.last_demo_id += 1;
            let count = self.units.iter().filter(|u| !u.repeater()).count();
            for (i, u) in self.units.iter().filter(|u| !u.repeater()).enumerate() {
                if !targets
                    .as_object()
                    .is_some_and(|t| t.contains_key(&u.serial))
                {
                    continue;
                }
                let available = allowed(&wanted, &u.serial);
                let split = if count == 2 {
                    if i == 0 {
                        255
                    } else {
                        65280
                    }
                } else {
                    65535
                };
                let home = if wanted["dongles"][&u.serial]["mode"] == "whitelist"
                    || (available & split).count_ones() < floor(&u.data)
                {
                    available
                } else {
                    available & split
                };
                let o = self
                    .overrides
                    .entry(u.serial.clone())
                    .or_insert_with(|| json!({}));
                o["home"] = json!(home);
                let t = &wanted["tuning"];
                o["thresholds"] = json!({"bad":t["badLossDelta"].as_i64().unwrap_or(8),"min":n(t,"minChannels"),
                    "every":t["everywhereLoss"].as_i64().unwrap_or(20),"low":yes(t,"cleanBaseline"),"lock":yes(t,"lockManual")});
            }
            Some(self.last_demo_id)
        };
        for (s, g) in targets.as_object().into_iter().flatten() {
            self.remember(s, "policy", &args, id, g.as_u64().unwrap_or(0));
        }
        if id.is_some() {
            self.draft = None;
            self.banner.clear();
        }
    }
    pub(super) fn act(&mut self, ui: &Workbench, live: &mut Live, op: &str, s: &str, arg: &str) {
        if super::channel_page::act(self, ui, live, op, s, arg)
            || super::timing_page::act(self, ui, live, op, s, arg)
            || super::repeater_page::act(self, ui, live, op, s, arg)
        {
            return;
        }
        let l = Language(ui.get_language_index() == 1);
        let num = arg.parse::<usize>().unwrap_or(0);
        let value = arg.parse::<i64>().unwrap_or(0);
        let unit = self.units.iter().find(|u| u.serial == s).cloned();
        if op.starts_with("ask-") {
            let Some(u) = unit else { return };
            let peer = arg
                .rsplit_once(':')
                .and_then(|(p, _)| self.units.iter().find(|v| v.serial == p));
            self.confirm = Some((
                op[4..].into(),
                s.into(),
                arg.into(),
                u.generation,
                peer.map_or(0, |v| v.generation),
            ));
            ui.set_tool_prompt(
                l.t(match op {
                    "ask-auto" => "Enable dynamic channel tuning?",
                    "ask-link" => "Link this spare dongle?",
                    "ask-unlink" => "Return this repeater to normal?",
                    "ask-enabled" => "Change repeater mode?",
                    _ => "Confirm change?",
                })
                .into(),
            );
            ui.set_tool_target(
                format!(
                    "{}   ·   {}{}",
                    u.label(&l),
                    s,
                    peer.map_or(String::new(), |p| format!(
                        " → {} · R{}",
                        p.serial,
                        num_socket(arg) + 1
                    ))
                )
                .into(),
            );
            ui.set_tool_explanation(
                l.t(match op {
                    "ask-auto" => "Temporary channel exclusions are restored when tuning stops.",
                    "ask-link" => {
                        "The spare takes the repeater role and the main enables its socket."
                    }
                    "ask-unlink" => "The dongle returns to its main role.",
                    _ => "The change will be read back from the dongle.",
                })
                .into(),
            );
            ui.invoke_open_layer("tune-confirm".into());
            return;
        }
        match op {
            "confirm" => {
                if let Some((task, serial, arg, g, pg)) = self.confirm.take() {
                    let valid = self
                        .units
                        .iter()
                        .any(|u| u.serial == serial && u.generation == g && u.writable());
                    let peer_ok = pg == 0
                        || arg.rsplit_once(':').is_some_and(|(p, _)| {
                            self.units
                                .iter()
                                .any(|u| u.serial == p && u.generation == pg)
                        });
                    if valid && peer_ok {
                        self.act(ui, live, &task, &serial, &arg)
                    } else {
                        self.banner = "Device changed".into();
                    }
                }
            }
            "radio-link" => {
                radio_page::pick(self, s, num);
                self.radio_slot = num as i64;
                self.layout = 0;
            }
            "graph-style" => self.graph_style = num.min(2),
            "axis-unit" if num == 3 => {
                self.axis_manual = false;
                self.axis_unit = radio_page::suggested_axis(self.window);
            }
            "axis-unit" if num <= 2 => {
                self.axis_unit = num;
                self.axis_manual = true;
            }
            "radio-slot" => {
                self.radio_slot = value;
                if value >= 0 {
                    radio_page::pick(self, s, value as usize);
                }
            }
            "online-only" => self.online_only = !self.online_only,
            "dismiss" => {
                let (route, tab) = (&self.route, self.tab);
                self.requests.retain(|_, r| r.status == "reading" || !r.visible_on(route, tab));
                self.banner.clear();
            }
            "radio-layout" if self.layout != num.min(2) => {
                self.layout = num.min(2);
                self.radio_slot = -1;
            }
            "metric" => self.metric = num.min(2),
            "window" if (1..=radio_page::MAX_WINDOW).contains(&num) => {
                self.window = num;
                if !self.axis_manual {
                    self.axis_unit = radio_page::suggested_axis(num);
                }
            }
            "focus" => {
                let first = self.units.iter().find(|u| u.serial == s)
                    .and_then(|u| u.receiver.slots.iter().position(|slot| slot.online)).unwrap_or(0);
                radio_page::pick(self, s, first);
                self.radio_slot = -1;
            }
            "tab" => {
                if self.tab != num.min(4) { self.banner.clear(); }
                self.tab = num.min(4);
            }
            "select-hop" => self.hop = num.min(15),
            "freq" => self.freq = (self.freq as i64 + value).clamp(0, 80) as usize,
            "sort" => self.sort = !self.sort,
            "edit" => self.edit(),
            "cancel" => {
                self.draft = None;
                self.banner.clear();
            }
            "include" => {
                if !self.selected.remove(s) {
                    self.selected.insert(s.into());
                }
            }
            "apply" => {
                if self.draft.is_some() {
                    self.policy_command(live, None);
                }
            }
            "mode" | "toggle-hop" | "allow-all" | "bulk" | "four" | "reset-policy" | "flag"
            | "adjust" | "threshold-reset" => {
                let Some(p) = self.draft.as_mut() else { return };
                match op {
                    "mode" if ["auto", "blacklist", "whitelist"].contains(&arg) => {
                        channels::set_mode(p, s, arg, allowed(p, s))
                    }
                    "toggle-hop" if num < 16 => {
                        channels::set_allowed(p, s, allowed(p, s) ^ (1 << num))
                    }
                    "allow-all" => channels::set_allowed(p, s, u16::MAX),
                    "bulk" => {
                        for k in &self.selected {
                            let a = allowed(p, k);
                            channels::set_allowed(
                                p,
                                k,
                                if value == 1 {
                                    a | 1 << self.hop
                                } else {
                                    a & !(1 << self.hop)
                                },
                            );
                        }
                    }
                    "four" => p["fourWaySplit"] = json!(!yes(p, "fourWaySplit")),
                    "reset-policy" => *p = json!({}),
                    "flag" => p["tuning"][s] = json!(!yes(&p["tuning"], s)),
                    "threshold-reset" => p["tuning"] = json!({}),
                    "adjust" => {
                        let (min, max, base) = match s {
                            "minChannels" => (0, 16, 0),
                            "everywhereLoss" => (10, 50, 20),
                            _ => (2, 25, 8),
                        };
                        let mut v =
                            (p["tuning"][s].as_i64().unwrap_or(base) + value).clamp(min, max);
                        if s == "minChannels" && (1..3).contains(&v) {
                            v = if value > 0 { 3 } else { 0 };
                        }
                        p["tuning"][s] = json!(v);
                    }
                    _ => {}
                }
            }
            "propose-clean" | "propose-loss" | "propose-diag" => {
                let Some(u) = unit else { return };
                if !super::channel_page::writable_policy(&u) || self.channel_ui.pending() {
                    return;
                }
                self.edit();
                let p = self.draft.as_mut().unwrap();
                let allowed = allowed(p, s);
                let mask = match op {
                    "propose-clean" => channels::clean_suggestion(&u.data),
                    "propose-loss" => channels::loss_suggestion(
                        &u.data,
                        allowed,
                        p["tuning"]["badLossDelta"].as_f64().unwrap_or(8.),
                    ),
                    _ => channels::recommended(&u.data["diag"], allowed, floor(&u.data).max(6)),
                };
                channels::set_allowed(p, s, mask);
                self.tab = 0;
            }
            "all-scan" | "all-diag" | "all-stopDiag" | "all-stopRf" => {
                let stopping = matches!(op, "all-stopDiag" | "all-stopRf");
                let action = if stopping { "stopDiag" } else { &op[4..] };
                for u in self.units.clone() {
                    if op == "all-stopRf" && (!yes(&u.data["diag"], "active") || n(&u.data["diag"], "mode") != 2) {
                        continue;
                    }
                    let usable = u.writable()
                        && n(&u.data, "total") == 0
                        && (yes(&u.data["diag"], "active") == stopping);
                    if usable {
                        self.dispatch(live, &u.serial, action, json!({"value":value}));
                    } else if !self
                        .requests
                        .get(&u.serial)
                        .is_some_and(|r| r.status == "reading")
                    {
                        self.remember(
                            &u.serial,
                            action,
                            &json!({"value":value}),
                            None,
                            u.generation,
                        );
                    }
                }
            }
            "timing" | "defaultTiming" | "pin" | "scan" | "diag" | "stopDiag" | "clearDiag"
            | "resetStats" | "enabled" | "sockets" => {
                self.dispatch(live, s, op, json!({"value":value}));
            }
            "link" | "unlink" => {
                let Some(u) = unit else { return };
                let peer = if op == "link" {
                    arg.rsplit_once(':')
                        .and_then(|(p, _)| self.units.iter().find(|v| v.serial == p))
                } else {
                    self.units
                        .iter()
                        .find(|v| v.serial != s && n(&v.data, "base") == n(&u.data, "main"))
                };
                self.dispatch(live,s,op,json!({"value":if op=="link"{num_socket(arg)}else{n(&u.data,"socket")},"peer":peer.map_or("",|p|p.serial.as_str()),"peerGeneration":peer.map_or(0,|p|p.generation)}));
            }
            "auto" => {
                if let Some(u) = unit.filter(|u| channel_page::policy_capable(u)) {
                    let baseline = if can_sample_home(&u.data) { n(&u.data, "home") as u16 } else { 0 };
                    let mut algorithm = Adaptive::new(baseline, u.generation);
                    algorithm.skip_cached(&u.data);
                    self.auto.insert(
                        s.into(),
                        Auto {
                            algorithm,
                            last_probe: 0.,
                            last_check: Instant::now(),
                            log: Vec::new(),
                            stopping: false,
                        },
                    );
                }
            }
            "auto-stop" => {
                if let Some(a) = self.auto.get_mut(s) {
                    a.stopping = true;
                }
                self.adjust(live);
            }
            "retry" => {
                if let Some(r) = self
                    .requests
                    .get(s)
                    .cloned()
                    .filter(|r| r.status == "failed")
                {
                    if !unit.is_some_and(|u| u.generation == r.gen) {
                        self.banner = "Device changed".into();
                        return;
                    }
                    if r.op == "policy"
                        && ["save", "conflict", "minimum"].contains(&r.reason.as_str())
                    {
                        self.tab = 0;
                        self.draft = None;
                        self.edit();
                        self.draft = Some(r.args["policy"].clone());
                    } else if r.op == "policy" {
                        self.policy_command(live, Some(s))
                    } else {
                        self.dispatch(live, s, &r.op, r.args);
                    }
                }
            }
            "placement" => self.placement = !self.placement,
            "segment" => {
                self.segment.insert(s.into(), num);
            }
            "demo-spare" if !self.live => {
                let o = self.overrides.entry(s.into()).or_insert_with(|| json!({}));
                o["paired"] = json!(0);
                o["joined"] = json!(0);
                o["spare"] = json!(true);
            }
            "reset-score" => {
                self.scores.retain(|(k, _), _| k != s);
                self.slot_means
                    .retain(|(k, _, mode), _| k != s || *mode < 0);
            }
            "reset-ab" => {
                self.comparisons.remove(s);
                self.slot_means
                    .retain(|(k, _, mode), _| k != s || *mode >= 0);
            }
            _ => {}
        }
    }
    pub(super) fn adjust(&mut self, live: &mut Live) {
        let mut probe: Option<(String, f64)> = None;
        for u in self.units.clone() {
            let s = &u.serial;
            let pending = self.requests.get(s);
            let Some(a) = self.auto.get_mut(s) else {
                continue;
            };
            if u.generation != a.algorithm.generation {
                self.auto.remove(s);
                continue;
            }
            if !u.write {
                a.stopping = true;
            }
            if a.stopping && a.algorithm.baseline == 0 {
                self.auto.remove(s);
                continue;
            }
            if pending.is_some_and(|r| r.status == "reading") || !u.writable() {
                continue;
            }
            let home = n(&u.data, "home") as u16;
            if pending.is_some_and(|r| r.op == "adaptive" && r.status == "failed") {
                a.stopping = true;
            }
            let temporary = &u.data["job"]["temporary"];
            let baseline = a.algorithm.baseline;
            let can_release = yes(&u.data, "haveHome") && !yes(&u.data["job"], "driverOwner")
                && !yes(&u.data["diag"], "active") && n(&u.data, "total") == 0
                && !pending.is_some_and(|r| r.op == "restore" && r.status == "failed");
            if a.stopping {
                if baseline == 0 || home == baseline || (self.live && temporary == false) {
                    self.auto.remove(s);
                } else if can_release {
                    self.dispatch(live, s, "restore", json!({"value":baseline,"expected":home}));
                }
                continue;
            }
            if !can_sample_home(&u.data) {
                if baseline != 0 && (temporary == false || home == baseline) {
                    a.algorithm = Adaptive::new(0, u.generation);
                } else if can_release && yes(&u.data["thresholds"], "lock") && baseline != 0
                    && home == a.algorithm.expected() && home != baseline {
                    // Locking suspends tuning and releases this session's temporary exclusions.
                    self.dispatch(live, s, "restore", json!({"value":baseline,"expected":home}));
                }
                continue;
            }
            if baseline == 0 || home != a.algorithm.expected() {
                // Another owner changed the allocation. Start a new observation period.
                a.algorithm = Adaptive::new(home, u.generation);
                a.algorithm.skip_cached(&u.data);
                a.last_check = Instant::now();
            }
            if a.last_check.elapsed() < Duration::from_secs(2)
                || yes(&u.data["diag"], "active")
                || n(&u.data, "total") != 0
            {
                continue;
            }
            a.last_check = Instant::now();
            let min = floor(&u.data).max(n(&u.data["thresholds"], "min") as u32);
            let permitted = allowed(&self.policy, s);
            if let Some(change) = a.algorithm.evaluate(&u.data, u.receiver.online > 0, permitted, min) {
                let mask = change.mask;
                a.log.insert(0, change);
                a.log.truncate(6);
                self.dispatch(live, s, "adaptive", json!({"value":mask,"expected":home}));
            } else {
                let last = f(&u.data, "scanAt").max(a.last_probe);
                let age = if last > 0. { f(&u.data, "now") - last } else { f64::INFINITY };
                let overdue = age - a.algorithm.scan_interval(f(&u.data, "now"), u.receiver.online > 0);
                if overdue >= 0. && probe.as_ref().is_none_or(|(_, best)| overdue > *best) {
                    probe = Some((s.clone(), overdue));
                }
            }
        }
        // Space background sweeps across receivers; manual scan buttons remain independent.
        if let Some((serial, _)) = probe {
            if self.last_auto_probe.is_none_or(|last| last.elapsed() >= Duration::from_secs(3))
                && !self.requests.values().any(|r| r.op == "scan" && r.status == "reading")
            {
                let now = self.units.iter().find(|u| u.serial == serial).map_or(0., |u| f(&u.data, "now"));
                self.auto.get_mut(&serial).unwrap().last_probe = now;
                self.last_auto_probe = Some(Instant::now());
                self.dispatch(live, &serial, "scan", json!({"value":1}));
            }
        }
        self.auto
            .retain(|s, _| self.units.iter().any(|u| &u.serial == s));
    }
}
fn can_sample_home(data: &Value) -> bool {
    yes(data, "haveHome") && n(data, "home") > 0
        && !yes(&data["job"], "driverOwner") && !yes(&data["thresholds"], "lock")
}
fn num_socket(arg: &str) -> i64 {
    arg.rsplit_once(':')
        .and_then(|(_, i)| i.parse().ok())
        .unwrap_or(-1)
}
