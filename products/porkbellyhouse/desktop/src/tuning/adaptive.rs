use super::{f, n, range, yes, Value};

const HOPS: usize = 16;
const LOSS_WINDOW: f64 = 12.;
const RF_WINDOW: f64 = 75.;
const COOLDOWN: f64 = 10.;

#[derive(Clone, Copy, Default)]
struct Votes {
    // Chronological observations. Positive is locally bad, negative is clean.
    samples: [(f64, f64); 4],
}

impl Votes {
    fn add(&mut self, at: f64, score: f64) {
        self.samples.rotate_left(1);
        self.samples[3] = (at, score);
    }

    fn recent(&self, now: f64, age: f64) -> Option<f64> {
        let (at, score) = self.samples[3];
        (at > 0. && (0.0..=age).contains(&(now - at))).then_some(score)
    }

    fn persistent(&self, now: f64, age: f64, clean: bool) -> Option<f64> {
        let matches = |score: f64| if clean { score < 0. } else { score > 0. };
        if !self.recent(now, age).is_some_and(matches) {
            return None;
        }
        let mut total = 0.;
        let mut count = 0;
        for &(at, score) in &self.samples {
            if at > 0. && (0.0..=age).contains(&(now - at)) && matches(score) {
                count += 1;
                total += score.abs();
            }
        }
        (count >= if clean { 4 } else { 3 }).then(|| total / f64::from(count))
    }
}

#[derive(Clone, Default)]
struct Hop {
    loss: Votes,
    rf: Votes,
    avoided_at: f64,
    hold: f64,
}

pub(super) struct Change {
    pub reason: &'static str,
    pub before: u16,
    pub index: usize,
    pub mask: u16,
    pub loss: Option<f64>,
    pub busy: Option<f64>,
}

pub(super) struct Adaptive {
    pub baseline: u16,
    pub generation: u64,
    pub last_scan: f64,
    last_loss: f64,
    held: u16,
    last_change: f64,
    hops: [Hop; HOPS],
}

fn percent(v: Option<f64>) -> Option<f64> {
    v.filter(|x| (0.0..=100.0).contains(x))
}

pub(super) fn occupancy(d: &Value, hop: usize) -> Option<f64> {
    // A missed bin carries 0xff in the scan. Its occupancy can still be zero.
    let mut measured = 0;
    let mut worst = 0.0_f64;
    for bin in 3 + 5 * hop..=5 + 5 * hop {
        if range(d, "scan", bin).is_some_and(|v| (0.0..255.0).contains(&v)) {
            if let Some(v) = percent(range(d, "busy", bin)) {
                measured += 1;
                worst = worst.max(v);
            }
        }
    }
    (measured == 3 || worst >= 65.).then_some(worst)
}
fn reference(values: &[Option<f64>; HOPS], mask: u16, lower_quartile: bool) -> Option<f64> {
    let mut sorted = [0.; HOPS];
    let mut count = 0;
    for (i, value) in values.iter().enumerate() {
        if let Some(v) = value.filter(|_| mask & (1 << i) != 0) {
            sorted[count] = v;
            count += 1;
        }
    }
    if count < 3 {
        return None;
    }
    sorted[..count].sort_unstable_by(f64::total_cmp);
    Some(if lower_quartile {
        sorted[(count - 1) / 4]
    } else {
        (sorted[(count - 1) / 2] + sorted[count / 2]) / 2.
    })
}

impl Adaptive {
    pub fn new(baseline: u16, generation: u64) -> Self {
        Self {
            baseline,
            generation,
            held: 0,
            last_scan: 0.,
            last_loss: 0.,
            last_change: 0.,
            hops: Default::default(),
        }
    }

    pub fn expected(&self) -> u16 {
        self.baseline & !self.held
    }

    pub fn skip_cached(&mut self, d: &Value) {
        self.last_scan = f(d, "scanAt");
        self.last_loss = f(d, "lossAt");
    }

    pub fn scan_interval(&self, now: f64, online: bool) -> f64 {
        let suspect = self.hops.iter().any(|hop| {
            hop.loss.recent(now, LOSS_WINDOW).is_some_and(|v| v > 0.)
                || hop.rf.recent(now, RF_WINDOW).is_some_and(|v| v > 0.)
        });
        if self.held != 0 || suspect {
            8.
        } else if online
            && self
                .hops
                .iter()
                .any(|hop| hop.loss.recent(now, LOSS_WINDOW).is_some())
        {
            60.
        } else {
            20.
        }
    }

    pub fn evaluate(
        &mut self,
        d: &Value,
        online: bool,
        permitted: u16,
        min: u32,
    ) -> Option<Change> {
        let now = f(d, "now");
        let home = n(d, "home") as u16;
        let active = n(d, "active") as u16 & home & permitted;
        let scan_at = f(d, "scanAt");
        let loss_at = f(d, "lossAt");
        let fresh = |at: f64, previous: f64| at > previous && (0.0..=5.0).contains(&(now - at));
        let new_rf = fresh(scan_at, self.last_scan);
        let new_loss = online && fresh(loss_at, self.last_loss);
        if !new_rf && !new_loss {
            return None;
        }
        self.last_scan = self.last_scan.max(scan_at);
        self.last_loss = self.last_loss.max(loss_at);

        let busy = std::array::from_fn(|i| if new_rf { occupancy(d, i) } else { None });
        let loss = std::array::from_fn(|i| {
            percent(range(d, "loss", i)).filter(|_| {
                new_loss && active & (1 << i) != 0 && range(d, "samples", i).unwrap_or(0.) > 0.
            })
        });
        let t = &d["thresholds"];
        let delta = t["bad"].as_f64().filter(|x| *x >= 2.).unwrap_or(8.);
        let everywhere = t["every"].as_f64().filter(|x| *x > 0.).unwrap_or(20.);
        let loss_ref = reference(&loss, active, yes(t, "low"));
        let band_bad = reference(&loss, active, false).is_some_and(|v| v >= everywhere);
        let rf_ref = reference(&busy, home & permitted, false);
        let room = (home & permitted).count_ones() > min && (!online || active.count_ones() > min);
        let mut avoid: Option<(bool, f64, usize)> = None;
        let mut restore: Option<(f64, usize)> = None;
        for (i, hop) in self.hops.iter_mut().enumerate() {
            let bit = 1 << i;
            if self.baseline & permitted & bit == 0 {
                continue;
            }
            if let Some(v) = loss[i] {
                let excess = loss_ref.map(|base| v - base).unwrap_or(0.);
                hop.loss.add(
                    loss_at,
                    if !band_bad && excess >= delta {
                        excess
                    } else {
                        0.
                    },
                );
            }
            if let Some(v) = busy[i] {
                let excess = rf_ref.map(|base| v - base).unwrap_or(0.);
                let score = if v >= 65. && excess >= 25. {
                    excess
                } else if v <= 25. {
                    -(101. - v)
                } else {
                    0.
                };
                hop.rf.add(scan_at, score);
            } else if new_rf {
                // An incomplete survey breaks a run of clean readings.
                hop.rf.add(scan_at, 0.);
            }
            if self.held & bit != 0 {
                if busy[i].is_some() && now - hop.avoided_at >= hop.hold {
                    if let Some(score) = hop.rf.persistent(now, RF_WINDOW, true) {
                        if restore.is_none_or(|(best, _)| score > best) {
                            restore = Some((score, i));
                        }
                    }
                }
                continue;
            }
            if !room || (online && active & bit == 0) {
                continue;
            }
            let link = hop.loss.persistent(now, LOSS_WINDOW, false);
            let rf = hop.rf.persistent(now, RF_WINDOW, false);
            let bad_link = loss[i].is_some() && link.is_some();
            let bad_rf = busy[i].is_some()
                && rf.is_some()
                && (!online || hop.loss.recent(now, LOSS_WINDOW).is_none_or(|v| v > 0.));
            if !bad_link && !bad_rf {
                continue;
            }
            let loss_score = if online { link.unwrap_or(0.) } else { 0. };
            let rank = (
                online && link.is_some(),
                loss_score + rf.unwrap_or(0.) * 0.25,
            );
            if avoid.is_none_or(|(confirmed, best, _)| rank > (confirmed, best)) {
                avoid = Some((rank.0, rank.1, i));
            }
        }
        if self.last_change > 0. && now - self.last_change < COOLDOWN {
            return None;
        }
        // Restore diversity first when the allocation is at its floor.
        let (index, reason) = match avoid {
            Some((true, _, i)) => (i, "Avoid · elevated link loss"),
            Some((false, _, i)) => (i, "Avoid · persistent RF congestion"),
            None => (restore?.1, "Restore · clear RF samples"),
        };
        let bit = 1 << index;
        let hop = &mut self.hops[index];
        if self.held & bit == 0 {
            hop.hold = if hop.avoided_at > 0. && now - hop.avoided_at <= 300. {
                (hop.hold * 2.).min(240.)
            } else {
                30.
            };
            hop.avoided_at = now;
        }
        hop.loss = Votes::default();
        hop.rf = Votes::default();
        self.held ^= bit;
        self.last_change = now;
        Some(Change {
            reason,
            before: home,
            index,
            mask: self.expected(),
            loss: loss[index],
            busy: busy[index],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HOME: u16 = 0xff;
    const ALL: u16 = u16::MAX;

    fn frame(at: u32, home: u16, losses: [u8; 16], occupancy: [u8; 16]) -> Value {
        let mut busy = [0; 81];
        for (i, v) in occupancy.iter().enumerate() {
            busy[4 + 5 * i] = *v;
        }
        json!({"now":at,"lossAt":at,"scanAt":at,"home":home,"active":home,
            "loss":losses,"samples":vec![6;16],"busy":busy.to_vec(),"scan":vec![85;81]})
    }

    #[test]
    fn cached_spikes_measured_once_and_missing_windows_expire() {
        let mut a = Adaptive::new(HOME, 1);
        let mut loss = [1; 16];
        loss[2] = 60;
        let mut d = frame(2, HOME, loss, [0; 16]);
        for now in 2..22 {
            d["now"] = json!(now);
            assert!(a.evaluate(&d, true, ALL, 5).is_none());
        }
        for at in [30, 50, 70] {
            assert!(a
                .evaluate(&frame(at, HOME, loss, [0; 16]), true, ALL, 5)
                .is_none());
        }
        for at in [72, 74] {
            assert!(a
                .evaluate(&frame(at, HOME, [1; 16], [0; 16]), true, ALL, 5)
                .is_none());
        }
        assert!(a
            .evaluate(&frame(76, HOME, loss, [0; 16]), true, ALL, 5)
            .is_none());
    }

    #[test]
    fn ranks_persistent_loss_by_severity_and_excludes_only_an_active_allowed_hop() {
        let mut a = Adaptive::new(HOME, 1);
        let mut loss = [1; 16];
        loss[0] = 12;
        loss[4] = 31;
        loss[5] = 75;
        loss[6] = 95;
        let mut picks = vec![];
        let mut home = HOME;
        for at in (2..=16).step_by(2) {
            let mut d = frame(at, home, loss, [0; 16]);
            d["active"] = json!(home & !(1 << 6));
            if let Some(c) = a.evaluate(&d, true, ALL & !(1 << 5), 3) {
                picks.push((at, c.index));
                home = c.mask;
            }
        }
        assert_eq!(picks, [(6, 4), (16, 0)]);
        assert_eq!(home & 0x60, 0x60);
    }

    #[test]
    fn band_wide_loss_and_busy_spectrum_leave_capacity_intact() {
        for online in [true, false] {
            let mut a = Adaptive::new(HOME, 1);
            for at in (2..=100).step_by(2) {
                assert!(a
                    .evaluate(&frame(at, HOME, [35; 16], [100; 16]), online, ALL, 5)
                    .is_none());
            }
        }
        let mut a = Adaptive::new(HOME, 1);
        let mut rf = [0; 16];
        rf[5] = 100;
        for at in (2..=30).step_by(2) {
            assert!(
                a.evaluate(&frame(at, HOME, [1; 16], rf), true, ALL, 5)
                    .is_none(),
                "healthy on-air measurements take precedence over energy detection"
            );
        }
    }

    #[test]
    fn stale_legacy_loss_can_fall_back_to_fresh_rf_and_respects_the_minimum() {
        let mut a = Adaptive::new(HOME, 1);
        let mut rf = [0; 16];
        rf[2] = 70;
        rf[5] = 100;
        let mut mask = HOME;
        let mut picks = vec![];
        for at in (2..=30).step_by(2) {
            let mut d = frame(at, mask, [50; 16], rf);
            d.as_object_mut().unwrap().remove("lossAt");
            if let Some(c) = a.evaluate(&d, true, ALL, 7) {
                picks.push(c.index);
                mask = c.mask;
            }
        }
        assert_eq!(picks, [5]);
        assert_eq!(mask.count_ones(), 7);
    }

    #[test]
    fn recovery_requires_four_complete_surveys_and_relapse_extends_hold() {
        let mut a = Adaptive::new(HOME, 1);
        let mut rf = [0; 16];
        rf[3] = 100;
        for at in [2, 4] {
            assert!(a
                .evaluate(&frame(at, HOME, [0; 16], rf), false, ALL, 5)
                .is_none());
        }
        let mask = a
            .evaluate(&frame(6, HOME, [0; 16], rf), false, ALL, 5)
            .unwrap()
            .mask;
        assert_eq!(mask, HOME & !(1 << 3));
        for at in [14, 22, 30, 38] {
            let mut unknown = frame(at, mask, [0; 16], [5; 16]);
            unknown["scan"][18] = json!(255);
            assert!(a.evaluate(&unknown, false, ALL, 5).is_none());
        }
        for at in [40, 48, 56] {
            assert!(a
                .evaluate(&frame(at, mask, [0; 16], [5; 16]), false, ALL, 5)
                .is_none());
        }
        assert_eq!(
            a.evaluate(&frame(64, mask, [0; 16], [5; 16]), false, ALL, 5)
                .unwrap()
                .mask,
            HOME
        );
        for at in [68, 72] {
            assert!(a
                .evaluate(&frame(at, HOME, [0; 16], rf), false, ALL, 5)
                .is_none());
        }
        assert_eq!(
            a.evaluate(&frame(76, HOME, [0; 16], rf), false, ALL, 5)
                .unwrap()
                .mask,
            mask
        );
        for at in (84..136).step_by(8) {
            assert!(a
                .evaluate(&frame(at, mask, [0; 16], [5; 16]), false, ALL, 5)
                .is_none());
        }
        assert!(a
            .evaluate(
                &frame(136, mask, [0; 16], [5; 16]),
                false,
                ALL & !(1 << 3),
                5
            )
            .is_none());
        assert_eq!(
            a.evaluate(&frame(144, mask, [0; 16], [5; 16]), false, ALL, 5)
                .unwrap()
                .mask,
            HOME
        );
    }
}
