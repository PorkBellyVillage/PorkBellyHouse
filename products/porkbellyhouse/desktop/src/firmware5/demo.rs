use super::*;

pub(super) const SCENES: &[&str] = &[
    "Dual-bank receivers",
    "Legacy devices · HEX and UF2",
    "SoftDevice variant",
    "Valve Index built-in radio",
    "Waiting for board identification",
    "Missing package and unknown variant",
    "Unknown board",
    "Image read or validation failure",
    "Bootloader port or drive timeout",
    "Firmware transfer failure",
    "No response to maintenance command",
];

fn host(r: &crate::Receiver, s: &State) -> Value {
    let second = r.pcb_art;
    let key = r.serial.as_str();
    let mut board = if second { 0 } else { 1 };
    let mut bank = if second { 2 } else { 1 };
    let mut sd = false;
    let mut ver = 56;
    let mut reset = if second { 2 } else { 0 };
    match s.scene {
        1 | 8 | 9 => {
            bank = 0;
            ver = 32;
            sd = second;
            if second && s.scene == 1 {
                reset = 0x10000;
            }
        }
        2 => sd = second,
        3 if second => {
            board = 4;
            bank = 0;
            sd = true;
        }
        4 if !second && !s.demo_read.contains(key) => board = -1,
        5 if second => {
            board = 1;
            sd = true;
        }
        6 => {
            board = if second { 91 } else { 90 };
            if second {
                bank = 0;
            }
        }
        _ => {}
    }
    let variant = match (board, sd) {
        (0, false) => "nosd",
        (0, true) => "sd",
        (1, false) => "holyiot",
        (4, true) => "idx",
        _ => "",
    };
    let route = if board < 0 {
        "wait"
    } else if board == 4 {
        "index"
    } else if variant.is_empty() {
        "unsupported"
    } else if bank > 0 {
        "bank"
    } else if board == 1 {
        "hex"
    } else {
        "uf2"
    };
    let verified = s
        .demo_jobs
        .iter()
        .filter(|j| j["key"] == key && j["phase"] == "done");
    let mut crashes = u32::from(second);
    for j in verified {
        match text(j, "action") {
            "bank" => {
                bank = 3 - bank;
                ver = 56;
                reset = 4;
            }
            "hex" | "uf2" => {
                ver = 56;
                reset = 4;
            }
            "clear" => crashes = 0,
            "restart" => reset = 4,
            _ => {}
        }
    }
    let package_ready = !variant.is_empty() && (s.scene != 5 || s.demo_restored.contains(key));
    let entry = match route {
        "bank" => {
            if bank == 1 {
                "bank-b.bin"
            } else {
                "bank-a.bin"
            }
        }
        "hex" => "install.hex",
        "uf2" => "install.uf2",
        _ => "",
    };
    json!({"key":key,"parent":key,"generation":1,"kind":"host","model":if board==4{"Valve Index"}else if board<0{"—"}else if board>=90{"Unknown board"}else if board==1{"Holyiot 21017"}else{"Pro Micro nRF52840"},"online":true,"board":board,"bank":bank,"firmware":if board<0{0}else{ver},"latest":56,"uptime":if second{24120000}else{73080000},"watchdog":true,"joins":if second{28}else{7},"crashes":crashes,"reset":reset,"crash_type":3,"crash_pc":101060,"route":route,"variant":variant,"package":if variant.is_empty(){String::new()}else{format!("{variant}.zip")},"package_ready":package_ready,"entry":entry,"softdevice":sd,"index_stock_ready":board==4,"index_update_ready":false})
}

fn advance(s: &mut State) {
    let Some(start) = s.demo_started else { return };
    let Some(idx) = s.demo_jobs.iter().position(|j| {
        matches!(
            text(j, "phase"),
            "queued" | "checking" | "bootloader" | "writing" | "verifying"
        )
    }) else {
        s.demo_started = None;
        return;
    };
    let elapsed = start.elapsed().as_secs_f32();
    let key = text(&s.demo_jobs[idx], "key").to_owned();
    let action = text(&s.demo_jobs[idx], "action").to_owned();
    let legacy = matches!(action.as_str(), "uf2" | "hex");
    let phase = if elapsed < 0.45 {
        "checking"
    } else if legacy && elapsed < 0.95 {
        "bootloader"
    } else if matches!(
        action.as_str(),
        "guide-scan" | "inventory" | "restart" | "clear" | "boot"
    ) && elapsed < 2.1
    {
        "checking"
    } else if elapsed < 2.1 {
        "writing"
    } else if elapsed < 2.7 {
        "verifying"
    } else {
        "done"
    };
    let job = &mut s.demo_jobs[idx];
    let fault = match (s.scene, action.as_str()) {
        (7, "bank") if key == s.first_demo_key => Some((0.42, "Cannot read the firmware image.")),
        (7, "bank") => Some((0.44, "Firmware image validation failed.")),
        (8, "hex" | "uf2") => Some((0.93, "Bootloader discovery timed out.")),
        (9, "hex" | "uf2") => Some((1.70, "Firmware transfer failed.")),
        (10, "restart" | "clear" | "boot") => {
            Some((0.44, "The device did not acknowledge the command."))
        }
        _ => None,
    };
    let failed = fault.filter(|(when, _)| {
        elapsed >= *when && !s.demo_faults.contains(&(key.clone(), action.clone()))
    });
    job["phase"] = json!(phase);
    job["progress"] = json!(((elapsed - 0.95) / 1.15).clamp(0., 1.));
    if let Some((_, reason)) = failed {
        s.demo_faults.insert((key, action.clone()));
        job["phase"] = json!("failed");
        job["detail"] = json!(reason);
    } else if phase != "done" {
        return;
    } else {
        match action.as_str() {
            "hex" | "uf2" if job["source"] == "file" => {
                job["phase"] = json!("reconnected");
                job["detail"] = json!("File version unknown");
            }
            "inventory" => s.demo_wired = true,
            "guide-scan" => s.demo_guides = true,
            "tracker" | "controller" => s.demo_role = action,
            "boot" => job["phase"] = json!("dispatched"),
            _ => {}
        }
    }
    s.demo_started = s
        .demo_jobs
        .iter()
        .any(|j| j["phase"] == "queued")
        .then(Instant::now);
}

pub(super) fn snapshot(ui: &Workbench, s: &mut State) -> Value {
    advance(s);
    let mut targets = vec![];
    for r in ui
        .get_receivers()
        .iter()
        .filter(|r| r.connected && !r.denied)
    {
        let key = r.serial.as_str();
        if s.first_demo_key.is_empty() {
            s.first_demo_key = key.into();
        }
        targets.push(host(&r, s));
        for (slot, d) in r.slots.iter().enumerate().filter(|(_, d)| d.paired) {
            targets.push(json!({"key":format!("{key}/slot/{slot}/{}",d.pair_id),"parent":key,"generation":1,"kind":"radio","slot":slot,"model":d.device.as_str(),"serial":d.serial.as_str(),"online":d.online,"firmware":0x6a000027u32,"latest":0x6a000028u32}));
        }
    }
    if s.demo_wired {
        targets.push(json!({"key":"LHR-DEMO-USB","parent":"LHR-DEMO-USB","generation":1,"kind":"wired","role":s.demo_role,"model":"VIVE Tracker 3.0","online":true}));
    }
    for t in &mut targets {
        if let Some(j) = s
            .demo_jobs
            .iter_mut()
            .rev()
            .find(|j| j["key"] == t["key"] && matches!(text(j, "action"), "radio" | "repeater"))
        {
            if j["phase"] == "done" {
                t["firmware"] = t["latest"].clone();
            }
            if j["phase"] == "waiting" && t["online"] == true {
                j["phase"] = json!("queued");
                s.demo_started.get_or_insert_with(Instant::now);
            }
        }
    }
    json!({"targets":targets,"jobs":s.demo_jobs,"guides":if s.demo_guides{crate::firmware_guides::demo_targets()}else{json!([])},"busy":s.demo_started.is_some(),"pending":s.demo_jobs.iter().any(|j|j["phase"]=="queued"||j["phase"]=="waiting") as i32,"owner":"firmware"})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_end_in_the_relevant_phase_and_retry_can_finish() {
        for (scene, action, delay) in [
            (7, "bank", 450),
            (8, "hex", 940),
            (9, "uf2", 1750),
            (10, "restart", 450),
        ] {
            let mut s = State {
                scene,
                first_demo_key: "A".into(),
                ..State::default()
            };
            s.demo_jobs
                .push(json!({"key":"A","action":action,"phase":"checking"}));
            s.demo_started = Some(Instant::now() - Duration::from_millis(delay));
            advance(&mut s);
            assert_eq!(s.demo_jobs[0]["phase"], "failed");
            assert!(!text(&s.demo_jobs[0], "detail").is_empty());
            assert!(s.demo_started.is_none());
            s.demo_jobs
                .push(json!({"key":"A","action":action,"phase":"checking"}));
            s.demo_started = Some(Instant::now() - Duration::from_secs(3));
            advance(&mut s);
            assert_eq!(s.demo_jobs[1]["phase"], "done");
        }
    }
}
