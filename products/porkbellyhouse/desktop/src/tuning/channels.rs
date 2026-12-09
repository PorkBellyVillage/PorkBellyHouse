use super::*;
pub(super) fn set_mode(p: &mut Value, s: &str, mode: &str, allow: u16) {
    if mode == "auto" {
        if let Some(o) = p["dongles"].as_object_mut() {
            o.remove(s);
        }
        return;
    }
    p["dongles"][s] = json!({"mode":mode,"channels":nums(if mode=="whitelist"{allow}else{!allow})});
}
pub(super) fn set_allowed(p: &mut Value, s: &str, allow: u16) {
    if allowed(p, s) == allow {
        return;
    }
    if s.is_empty() {
        p["blacklist"] = nums(!allow);
    } else {
        let mode = if p["dongles"][s]["mode"] == "whitelist" {
            "whitelist"
        } else {
            "blacklist"
        };
        set_mode(p, s, mode, allow);
    }
}
pub(super) fn global_has_minimum(policy: &Value) -> bool {
    (!bits(&policy["blacklist"])).count_ones() >= 5
}

pub(super) fn clean_suggestion(data: &Value) -> u16 {
    let mut mask = 0u16;
    let mut crowded = Vec::new();
    for k in 0..16 {
        let rf = &data["rf"][k];
        if !yes(rf, "valid") || n(rf, "grade") < 2 {
            mask |= 1 << k;
        } else {
            crowded.push((n(rf, "score"), k));
        }
    }
    let missing = floor(data).max(6).saturating_sub(mask.count_ones());
    crowded.sort_unstable();
    for (_, k) in crowded.into_iter().take(missing as usize) {
        mask |= 1 << k;
    }
    mask
}

pub(super) fn loss_suggestion(data: &Value, mut mask: u16, threshold: f64) -> u16 {
    let mut candidates = (0..16)
        .filter_map(|k| {
            let loss = range(data, "mean", k)?;
            (mask & (1 << k) != 0
                && range(data, "samples", k).unwrap_or(0.) >= 3.
                && loss > threshold.max(4.))
            .then_some((k, loss))
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|(_, a), (_, b)| b.total_cmp(a));
    let room = mask.count_ones().saturating_sub(floor(data).max(6));
    for (k, _) in candidates.into_iter().take(room as usize) {
        mask &= !(1 << k);
    }
    mask
}

#[derive(Clone, Copy)]
pub(super) struct RfReading {
    pub peak: f64,
    pub mean: f64,
    pub busy: i32,
    pub grade: usize,
}
fn rf_grade(peak: f64, busy: i32) -> usize {
    if peak > -60. || busy >= 65 {
        3
    } else if peak > -72. || busy >= 35 {
        2
    } else if peak > -82. || busy >= 15 {
        1
    } else {
        0
    }
}
#[derive(Clone, Copy)]
pub(super) struct Assessment {
    pub rf: Option<RfReading>,
    pub score: i32,
    pub grade: i32,
}
fn legacy_rf(d: &Value, k: usize) -> Option<RfReading> {
    let mut peaks = Vec::new();
    let mut means = Vec::new();
    let mut busy = 0;
    for index in (3 + 5 * k)..=(5 + 5 * k) {
        if let Some(x) = range(d, "rf", index).filter(|x| *x >= 0. && *x < 255.) {
            peaks.push(-x);
        }
        if let Some(x) = range(d, "rfAvg", index).filter(|x| *x >= 0. && *x < 255.) {
            means.push(-x);
        }
        if let Some(x) = range(d, "busy", index).filter(|x| *x >= 0. && *x <= 100.) {
            busy = busy.max(x as i32);
        }
    }
    let peak = peaks.into_iter().reduce(f64::max)?;
    let mean = if means.is_empty() {
        peak
    } else {
        (means.iter().sum::<f64>() / means.len() as f64).round()
    };
    Some(RfReading { peak, mean, busy, grade: rf_grade(peak, busy) })
}
pub(super) fn assessment(d: &Value, k: usize) -> Assessment {
    if let Some(v) = d["assessments"].get(k) {
        let r = &v["rf"];
        return Assessment {
            score: if yes(v, "valid") {
                n(v, "score") as i32
            } else {
                -1
            },
            grade: n(v, "grade").clamp(0, 3) as i32,
            rf: yes(r, "valid").then(|| RfReading {
                peak: f(r, "peak"),
                mean: f(r, "avg"),
                busy: n(r, "busy") as i32,
                grade: r["grade"].as_u64().map_or_else(
                    || rf_grade(f(r, "peak"), n(r, "busy") as i32),
                    |grade| grade.min(3) as usize,
                ),
            }),
        };
    }
    // Older bridge versions expose the diagnostic inputs without a combined assessment.
    let rf = legacy_rf(d, k);
    let (rf_score, rf_grade) = rf.map_or((0, 0), |r| {
        let score =
            (((r.peak + 95.) / 45.).clamp(0., 1.) * 60. + f64::from(r.busy) * 0.4).round() as i32;
        (score, r.grade as i32)
    });
    let has_loss = range(d, "count", k).unwrap_or_default() > 0.;
    let drops = range(d, "drops", k).unwrap_or_default();
    let sec = range(d, "sec", k).unwrap_or_default();
    if !has_loss && drops == 0. && sec == 0. {
        return Assessment {
            rf,
            score: if rf.is_some() { rf_score } else { -1 },
            grade: rf_grade,
        };
    }
    let ratio = (sec / f(d, "elapsed").max(1.)).clamp(0., 1.);
    let avg = if has_loss {
        range(d, "avg", k).unwrap_or_default()
    } else {
        0.
    };
    let peak = if has_loss {
        range(d, "peak", k).unwrap_or_default()
    } else {
        0.
    };
    let real = ((avg * 4.).clamp(0., 60.)
        + (peak * 0.5).clamp(0., 15.)
        + (drops * 14. + ratio * 55.).clamp(0., 50.))
    .clamp(0., 100.);
    let score = if rf.is_some() {
        (0.65 * real + 0.35 * f64::from(rf_score))
            .max(0.85 * real)
            .max(0.75 * f64::from(rf_score))
    } else {
        real
    }
    .round() as i32;
    let grade = if score >= 60 || avg >= 14. || drops >= 3. || ratio >= 0.4 {
        3
    } else if score >= 35 || avg >= 7. || drops >= 2. || ratio >= 0.2 || rf_grade == 3 {
        2
    } else if score >= 15 || avg >= 3. || drops >= 1. {
        1
    } else {
        0
    };
    Assessment { rf, score, grade }
}

pub(super) fn score(d: &Value, k: usize) -> i32 {
    assessment(d, k).score
}
pub(super) fn recommended(d: &Value, current: u16, min_keep: u32) -> u16 {
    let summary: Vec<_> = (0..16).map(|k| assessment(d, k)).collect();
    let mut result = 0u16;
    let mut blocked = Vec::new();
    for (k, a) in summary.iter().enumerate() {
        let bit = 1 << k;
        let keep = if a.score < 0 {
            current & bit != 0
        } else {
            a.grade < 2
        };
        if keep {
            result |= bit;
        } else {
            blocked.push((
                if a.score < 0 { 50 } else { a.score },
                current & bit == 0,
                k,
            ));
        }
    }
    blocked.sort_unstable();
    for (_, _, k) in blocked
        .into_iter()
        .take(min_keep.clamp(5, 16).saturating_sub(result.count_ones()) as usize)
    {
        result |= 1 << k;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_keeps_clean_fair_unknown_and_only_tops_up_to_the_floor() {
        let mut rf = vec![json!({"valid":true, "grade":0, "score":3}); 16];
        assert_eq!(clean_suggestion(&json!({"rf":rf,"minHome":5})), u16::MAX);
        for (k, v) in rf.iter_mut().enumerate() {
            *v = json!({"valid":true,"grade":2,"score":90 - k});
        }
        rf[0] = json!({"valid":false});
        rf[1] = json!({"valid":true,"grade":1,"score":25});
        assert_eq!(clean_suggestion(&json!({"rf":rf,"minHome":5})), 0xf003);
        assert_eq!(clean_suggestion(&json!({"rf":rf,"minHome":8})), 0xfc03);
    }

    #[test]
    fn loss_uses_configured_delta_preserves_floor_and_skips_sparse_samples() {
        let data = json!({"minHome":5,"mean":[7.0,8.0,11.2,11.5,16.0,4.0,4.1,0.0],"samples":[3,3,3,4,2,8,3,0]});
        assert_eq!(loss_suggestion(&data, 0xff, 12.), 0xff);
        assert_eq!(loss_suggestion(&data, 0xff, 8.), 0xf3);
        assert_eq!(loss_suggestion(&data, 0xff, 11.2), 0xf7);
        assert_eq!(loss_suggestion(&data, u16::MAX, 2.) & 0x60, 0x20);
    }

    #[test]
    fn recommendation_uses_native_grade_and_preserves_unsampled_frequencies() {
        let mut native = vec![json!({"valid":false}); 16];
        native[0] = json!({"valid":true,"grade":2,"score":34});
        native[1] = json!({"valid":true,"grade":1,"score":25});
        let d = json!({"assessments":native});
        assert_eq!(recommended(&d, 0b11111101, 6), 0b11111110);
        assert_eq!(assessment(&d, 2).score, -1);
    }
    #[test]
    fn legacy_diagnostics_combine_drop_duration_and_samples_from_neighbouring_bins() {
        let mut rf = vec![255; 81];
        rf[5] = 58;
        let d = json!({"rf":rf,"elapsed":10,"sec":[0,5]});
        assert_eq!(assessment(&d, 0).grade, 3);
        assert_eq!(assessment(&d, 1).grade, 3);
        assert_eq!(assessment(&d, 2).score, -1);
    }

    #[test]
    fn global_floor_applies_independently_of_overrides() {
        let mut policy = json!({"blacklist": nums(!0xfu16),"dongles":{"A":{"mode":"whitelist","channels":nums(u16::MAX)}}});
        assert_eq!(allowed(&policy, "A"), u16::MAX);
        assert!(!global_has_minimum(&policy));
        policy["blacklist"] = nums(!0x1fu16);
        assert!(global_has_minimum(&policy));
    }
}
