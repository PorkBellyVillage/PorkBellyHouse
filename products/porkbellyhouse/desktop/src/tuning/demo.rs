use super::*;

/// Replay data is isolated from the USB transport and follows the simulator's current slots.
pub(super) fn sample(
    unit: &Receiver,
    idx: usize,
    t: u64,
    overrides: &Value,
    policy: &Value,
) -> Value {
    let mode = overrides["timing"].as_i64().unwrap_or(3);
    let reference_fixture = !unit.serial.is_empty() && idx < 2;
    let fixture_active = if idx == 0 { 0x4892u64 } else { 0x9555 };
    let fixture_home = fixture_active | if idx == 0 { 0x220 } else { 0x2008 };
    let home = overrides["home"].as_u64().unwrap_or(if reference_fixture {
        fixture_home
    } else if idx == 0 {
        255
    } else {
        65280
    });
    let mut v = json!({"fw":56,"minHome":5,"fourWay":true,"extras":true,"timing":true,"haveRole":true,"haveHome":true,"home":home,"active":if reference_fixture && overrides["home"].is_null(){fixture_active}else{home},
        "freq":if idx==0{2474}else{2444},"role":0,"running":0,"base":100+idx,"socket":0,"main":0,"mask":0,"enabled":true,
        "joined":unit.online,"paired":unit.paired,"mode":mode,"requested":mode,"target":-1,"timingAt":t,"cycle":if idx==0{930}else{3800},
        "slotUs":1350,"answer":if idx==0{250}else{192},"normal":180,"sat":if idx==0{0}else{6},"reserve":0,
        "exchange":920,"maxExchange":1180,"tunable":true,"thresholds":{"bad":8,"min":0,"every":20,"low":false,"lock":false},
        "policy":policy,"job":{"phase":"","pin":-1},"now":t,"scanAt":t,"passes":1,"progress":0,"lossAt":if unit.online>0{t}else{0},"lossWindow":if unit.online>0{24}else{0},
        "diag":{"active":false,"report":false,"ticks":0,"passes":0},"paused":0,"events":0,"sockets":[{},{}]});
    if let Some(o) = overrides.as_object() {
        for (k, val) in o {
            // The selected mode already populated mode/requested above. "timing"
            // on the wire is the availability flag for the timing readback.
            if k != "timing" {
                v[k] = val.clone();
            }
        }
    }
    for (j, row) in unit
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.paired && !yes(overrides, "spare"))
    {
        let rate = row.rate.parse::<f64>().unwrap_or(0.);
        let loss = row.loss.parse::<f64>().unwrap_or(0.);
        let rssi = -57. - (j * 6) as f64;
        let s = json!({"slot":j,"on":row.online,"polls":240,"fps":188,"rate":rate,"air":rate*0.82,"loss":loss,"rssi":rssi,
            "reverse":rssi-3.,"crc":0,"timeout":0.2,"dup":0.1,"resends":0.4,"imu":180,"input":28,"light":14,"missed":1,"devCrc":0,
            "sat":3,"dropped":0,"devDrop":0,"replyDrop":0,"frames":t*188,"drops":2,"min":rssi-4.,"max":rssi+3.});
        if v["slots"].is_null() {
            v["slots"] = json!([]);
        }
        v["slots"].as_array_mut().unwrap().push(s);
    }
    for k in 0..16 {
        let crowded = (k + idx) % 7 == 2;
        let loss = if crowded { 9 } else { 1 };
        for (key, val) in [
            ("loss", loss),
            ("peak", loss + 2),
            ("mean", loss),
            ("samples", if unit.online > 0 { 24 } else { 0 }),
            ("drops", 0),
            ("seconds", 0),
        ] {
            if v[key].is_null() {
                v[key] = json!([]);
            }
            v[key].as_array_mut().unwrap().push(json!(val));
        }
    }
    // Reproduce the two approved workbench RF fixtures using the same twelve
    // sweeps as the prototype. The transport exposes positive RSSI magnitudes.
    let expected = if idx % 2 == 0 {
        [17, 8, 26, 43, 12, 22, 54, 9, 21, 34, 38, 8, 18, 13, 6, 9]
    } else {
        [9, 13, 18, 31, 8, 17, 15, 18, 6, 22, 11, 24, 9, 18, 16, 7]
    };
    let mut passes = overrides["passes"].as_u64().unwrap_or(12).max(1);
    let mut scan_at = overrides["scanAt"].as_u64().unwrap_or(0);
    let diag = &overrides["diag"];
    let elapsed = diag["ended"]
        .as_u64()
        .unwrap_or(t)
        .saturating_sub(diag["start"].as_u64().unwrap_or(t));
    let mode = diag["mode"].as_i64().unwrap_or(1);
    let running = yes(diag, "active");
    let interval = if mode == 1 && unit.online > 0 { 4 } else { 1 };
    let rf_passes = if mode != 0 && elapsed > 0 {
        1 + (elapsed - 1) / interval
    } else {
        0
    };
    if let Some(start) = overrides["scanStart"].as_u64() {
        let target = overrides["scanGoal"].as_u64().unwrap_or(1);
        let completed = t.saturating_sub(start).min(target);
        v["job"]["id"] = overrides["scanId"].clone();
        v["job"]["phase"] = json!(if completed < target {
            "reading"
        } else {
            "done"
        });
        v["total"] = json!(if completed < target { target } else { 0 });
        v["progress"] = json!(if completed < target { completed } else { 0 });
        if completed > 0 {
            passes = completed;
            scan_at = start + completed;
        }
    }
    if running && rf_passes > 0 {
        passes = rf_passes;
        scan_at = diag["start"].as_u64().unwrap_or(t) + 1 + (rf_passes - 1) * interval;
    }
    v["scanAt"] = json!(scan_at);
    let mut peaks = Vec::new();
    let mut means = Vec::new();
    let mut occupancy = Vec::new();
    for i in 0..81i32 {
        let k = ((i - 4) as f64 / 5.).round().clamp(0., 15.) as usize;
        let chance = (expected[k] - 2 * (i - 4 - 5 * k as i32).abs()).clamp(0, 100);
        let mut peak = -100;
        let mut sum = 0_i64;
        let mut occupied = 0_i64;
        // This fixture repeats every 100 sweeps. Account for all elapsed passes
        // without replaying hours of samples when the user reopens the page.
        for n in 1..=passes.min(100) as i32 {
            let repeats = (1 + (passes - n as u64) / 100) as i64;
            let strong = (n * 37 + i * 3) % 100 < chance;
            let level = if strong {
                -74 + (chance as f64 * 0.32).round() as i32
            } else {
                -96 + (chance as f64 * 0.18).round() as i32
            };
            let dbm = level + (2. * ((i + n) as f64).sin()).round() as i32;
            peak = peak.max(dbm);
            sum += i64::from(dbm) * repeats;
            occupied += i64::from(dbm > -75) * repeats;
        }
        peaks.push(-peak);
        means.push((-sum as f64 / passes as f64).round() as i32);
        occupancy.push((100. * occupied as f64 / passes as f64).round() as i32);
    }
    let rf: Vec<_> = (0..16)
        .map(|k| {
            let start = 3 + 5 * k;
            let peak = -*peaks[start..start + 3].iter().min().unwrap();
            let avg = -(means[start..start + 3].iter().sum::<i32>() as f64 / 3.).round() as i32;
            let busy = *occupancy[start..start + 3].iter().max().unwrap();
            let score =
                (60. * ((peak + 95) as f64 / 45.).clamp(0., 1.) + 0.4 * busy as f64).round() as i32;
            let grade = if peak > -60 || busy >= 65 {
                3
            } else if peak > -72 || busy >= 35 {
                2
            } else if peak > -82 || busy >= 15 {
                1
            } else {
                0
            };
            json!({"valid":true,"busy":busy,"score":score,"grade":grade,"peak":peak,"avg":avg})
        })
        .collect();
    v["passes"] = json!(passes);
    v["rf"] = json!(rf);
    v["scan"] = json!(peaks);
    v["avg"] = json!(means);
    v["busy"] = json!(occupancy);
    if running {
        let ticks = if unit.online > 0 { elapsed } else { 0 };
        v["diag"]["elapsed"] = json!(elapsed);
        v["diag"]["ticks"] = json!(ticks);
        v["diag"]["passes"] = json!(rf_passes);
        if rf_passes > 0 {
            for (dst, src) in [("rf", "scan"), ("rfAvg", "avg"), ("busy", "busy")] {
                v["diag"][dst] = v[src].clone();
            }
        }
        if ticks > 0 {
            for (dst, src) in [
                ("avg", "mean"),
                ("peak", "peak"),
                ("drops", "drops"),
                ("sec", "seconds"),
            ] {
                v["diag"][dst] = v[src].clone();
            }
            v["diag"]["count"] = json!((0..16)
                .map(|k| if home & (1 << k) != 0 { ticks } else { 0 })
                .collect::<Vec<_>>());
        }
    }
    v
}

#[cfg(test)]
mod scan_tests {
    use super::*;

    #[test]
    fn finite_and_continuous_scans_publish_real_pass_counts_and_changing_bins() {
        let unit = Receiver {
            online: 1,
            ..Default::default()
        };
        let scan = json!({"scanStart":10,"scanGoal":12,"scanId":7});
        let frame = |t, state: &Value| sample(&unit, 0, t, state, &Value::Null);
        assert_eq!(frame(10, &scan)["progress"], 0);
        let first = frame(11, &scan);
        let second = frame(12, &scan);
        assert_eq!(first["total"], 12);
        assert_ne!(first["scan"], second["scan"]);
        for pass in 1..12 {
            let data = frame(10 + pass, &scan);
            assert_eq!(data["progress"], pass);
            assert_eq!(data["job"]["phase"], "reading");
        }
        let result = frame(22, &scan);
        assert_eq!(result["passes"], 12);
        assert_eq!(result["job"]["phase"], "done");
        assert_eq!(frame(70, &scan)["scanAt"], 22);

        let live = json!({"diag":{"start":100,"active":true,"mode":2}});
        for pass in [1, 2, 12, 13, 135, 3600] {
            let data = frame(100 + pass, &live);
            assert_eq!(data["diag"]["passes"], pass);
            assert_eq!(data["passes"], pass);
            assert_eq!(data["diag"]["rf"], data["scan"]);
            assert_eq!(data["diag"]["busy"], data["busy"]);
        }
        let tracking = frame(131, &json!({"diag":{"active":true,"start":100,"mode":0}}));
        assert_eq!(tracking["diag"]["passes"], 0);
        assert!(tracking["diag"]["rf"].is_null());
        let mixed = frame(113, &json!({"diag":{"active":true,"start":100,"mode":1}}));
        assert_eq!(mixed["diag"]["passes"], 4);
        assert_eq!(mixed["diag"]["ticks"], 13);
    }
}
