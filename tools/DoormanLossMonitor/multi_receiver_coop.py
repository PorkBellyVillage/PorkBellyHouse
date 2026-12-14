"""Multi-receiver cooperative channel planning. Lower scores are better."""

from itertools import combinations, permutations
from statistics import fmean

# Mutable calibration table, indexed by 5 MHz steps.
CHANNEL_DISTANCE_WEIGHTS = {0: 1.0, 1: .15, 2: .03, 3: 0.0}
_CHANNELS = range(16)


def distance_weight(ch_a, ch_b):
    return CHANNEL_DISTANCE_WEIGHTS.get(abs(ch_a - ch_b), 0.0)


def channel_usage_probs(home_mask, active_mask=None):
    """Assume uniform hopping within active home channels, or the whole home."""
    home = home_mask & 0xffff
    used = ((active_mask or 0) & home) or home
    if not used:
        raise ValueError("Empty home mask")
    p = 1.0 / used.bit_count()
    return [p if used & (1 << i) else 0.0 for i in _CHANNELS]


def _overlap(a, b):
    return sum(x * y * distance_weight(i, j)
               for i, x in enumerate(a) if x for j, y in enumerate(b) if y)


class InterferenceMatrix:
    """Directional coupling. Optional priors map (source, destination) to [0, 1]."""

    def __init__(self, serials, priors=None, alpha=.2):
        if not 0 <= alpha <= 1:
            raise ValueError("Invalid EMA weight")
        self.serials = list(serials)
        self.alpha = alpha
        self.observations = []
        priors = priors or {}
        self.matrix = {
            a: {b: None if a == b else max(0., min(1., priors.get((a, b), .5)))
                for b in self.serials} for a in self.serials
        }

    def coeff(self, a, b):
        return self.matrix[a][b]

    def observe(self, prev_masks, new_masks, prev_rx_loss, new_rx_loss, trial_name=""):
        changed = [s for s in self.serials if prev_masks.get(s) != new_masks.get(s)]
        deltas = {s: round(new_rx_loss[s] - prev_rx_loss[s], 2) for s in self.serials
                  if s in prev_rx_loss and s in new_rx_loss}
        self.observations.append(dict(trial=trial_name, changed=changed, deltas=deltas))
        if len(changed) != 1:
            return
        src = changed[0]
        if not prev_masks.get(src) or not new_masks.get(src):
            return
        before = channel_usage_probs(prev_masks[src])
        after = channel_usage_probs(new_masks[src])
        for dst, delta in deltas.items():
            if dst == src or not new_masks.get(dst):
                continue
            peer = channel_usage_probs(new_masks[dst])
            shift = _overlap(after, peer) - _overlap(before, peer)
            if abs(shift) < 1e-9 or not delta:
                continue
            # Matching directions support coupling, opposite directions weaken it.
            old = self.coeff(src, dst)
            self.matrix[src][dst] = old + self.alpha * (float(shift * delta > 0) - old)

    def to_dict(self):
        rows = {a: {b: None if v is None else round(100 * v, 2) for b, v in row.items()}
                for a, row in self.matrix.items()}
        return dict(serials=self.serials.copy(), matrix=rows, observations=self.observations.copy())


def network_conflict_score(masks, active_masks, interference_matrix, sync_states):
    if len(masks) < 2:
        return 0.0
    probs = {s: channel_usage_probs(m, (active_masks or {}).get(s)) for s, m in masks.items()}
    stable = {s for s, state in (sync_states or {}).items()
              if state.get("sync_mode") in (1, 2) and state.get("sync_lost") == 0}
    return _pct(100 * fmean(
        _overlap(probs[a], probs[b]) * interference_matrix.coeff(a, b)
        * (.65 if a in stable and b in stable else 1.)
        for a, b in permutations(masks, 2)))


def _pct(value):
    """Loss, standard deviation and health inputs already use percentage points."""
    return max(0., min(100., value))


def sync_stability_score(sync_states, sync_lost_total=0, sync_unstable=False, active_churn=0):
    """Penalize isolated radios, missing/duplicate leader, losses and mask changes."""
    if len(sync_states) < 2:
        return 0.0
    modes = [state.get("sync_mode") for state in sync_states.values()]
    alone = fmean(mode not in (1, 2) for mode in modes)
    lost = max(sync_lost_total, sum(s.get("sync_lost") or 0 for s in sync_states.values()))
    return _pct(40 * alone + 20 * (modes.count(1) != 1) + 10 * lost
                + 25 * bool(sync_unstable) + 2 * active_churn)


def compute_coop_score(metrics_dict, conflict_score, sync_score):
    """Window metrics plus optional baseline_poll_rate or poll_rate_drop (fraction)."""
    m = metrics_dict
    worst = m["worst_dev"]
    baseline = m.get("baseline_poll_rate")
    drop = (m.get("poll_rate_drop", 0) > .2 or
            (baseline and m["poll_rate"] < .8 * baseline))
    penalties = (5 * m.get("sync_lost", 0) + 3 * (worst > 15)
                 + 5 * (worst > 25) + 5 * bool(drop))
    return (.35 * _pct(m["global_loss"]) + .20 * _pct(worst) + .15 * _pct(m["worst_rx"])
            + .10 * _pct(m["p95"]) + .05 * _pct(m.get("stddev", m.get("std", 0)))
            + .10 * _pct(conflict_score) + .05 * _pct(sync_score) + penalties)


def generate_coop_candidates(targets, fixed_masks, minimum, allowed, spectrum,
                             baseline_metrics, interference_matrix):
    """Return unique target-only plans. Fixed homes contribute to all predictions."""
    targets = list(targets)
    radios = targets + list(fixed_masks)
    n = len(radios)
    if not targets or n < 2:
        return []
    pool = [i for i in _CHANNELS if allowed & (1 << i)]
    if any(len(pool) < minimum[s] for s in targets):
        raise ValueError("Too few allowed channels")
    rf = {}
    for s in targets:
        hops = spectrum[s]["hops"]
        rf[s] = {i: hops[i]["score"] if hops[i].get("valid", True) else 101 for i in pool}
    clean = sorted(pool, key=lambda i: sum(rf[s][i] for s in targets))
    loads = baseline_metrics.get("receivers", {})
    busy = sorted(targets, key=lambda s: -loads.get(s, {}).get("devices", 1))
    plans = {}

    def coupling(pair):
        a, b = pair
        return interference_matrix.coeff(a, b) + interference_matrix.coeff(b, a)

    pairs = sorted((p for p in combinations(radios, 2) if p[0] in targets), key=coupling)

    def add(name, sizes, groups=None, guided=False):
        # Fill in rounds, preferring unused channels before controlled reuse.
        chosen = {s: set((groups or {}).get(s, ())) for s in targets}
        owners = {i: [s for s, mask in fixed_masks.items() if mask & (1 << i)]
                  + [s for s in targets if i in chosen[s]] for i in pool}
        quotas = {s: min(len(pool), max(minimum[s], size)) for s, size in zip(targets, sizes)}

        def cost(i):
            reuse = sum(coupling((s, peer)) for peer in owners[i])
            adjacent = sum(distance_weight(i, j) * coupling((s, peer))
                           for j in pool if j != i for peer in owners[j] if peer != s) if guided else 0
            return bool(owners[i]), reuse, rf[s][i] + 100 * adjacent, i

        for _ in pool:
            for s in targets:
                if len(chosen[s]) < quotas[s]:
                    i = min((i for i in pool if i not in chosen[s]), key=cost)
                    chosen[s].add(i)
                    owners[i].append(s)
        masks = {s: sum(1 << i for i in chosen[s]) for s in targets}
        key = tuple(masks.values())
        if key not in plans:
            conflict = network_conflict_score({**fixed_masks, **masks}, {}, interference_matrix, {})
            noise = fmean(fmean(rf[s][i] for i in chosen[s]) for s in targets)
            plans[key] = (conflict + noise, name, masks)

    def reuse(name, count, size):
        # Seed the weakest pair with its cleanest common channels.
        a, b = pairs[0]
        shared = [i for i in clean if b in targets or fixed_masks[b] & (1 << i)][:count]
        add(name, [size] * n, {a: shared, b: shared}, guided=True)

    if n == 2:
        for k in (8, 6, 5):
            add(f"{k}+{k} split", [k] * n)
        reuse("Light overlap", 1, 5)
        weights = [max(1, loads.get(s, {}).get("devices", 1)) for s in radios]
        first = round(len(pool) * weights[0] / sum(weights))
        if len(targets) == 2:
            # Keep an asymmetric trial even when loads tie or round to 8+8.
            if first * 2 == len(pool):
                first += 1 if weights[0] >= weights[1] else -1
            first = min(first, max(0, len(pool) - minimum[targets[1]]))
            first = max(first, minimum[targets[0]])
        add("Load weighted", [first, len(pool) - first], guided=True)
    elif n == 3:
        add("5+5+5 split", [5] * n)
        add("6+5+5 split", [6 if s == busy[0] else 5 for s in targets])
        reuse("Partial reuse", 2, 5)
        a, b = pairs[-1]
        ends = {a: pool[:5], b: pool[-5:]} if b in targets and not fixed_masks else {}
        add("Strong pair separation", [5] * n, ends, guided=True)
    elif n == 4 and max(minimum[s] for s in targets) <= 4:
        for name, order in (("Interleaved", pool), ("Clean interleaved", clean)):
            add(name, [4] * n, {s: order[j::4] for j, s in enumerate(targets)})
        add("Contiguous", [4] * n, {s: pool[4*j:4*j+4] for j, s in enumerate(targets)})
        if fixed_masks:
            add("Fixed-aware split", [4] * n, guided=True)
    else:
        for count in (1, 2, 3):
            reuse(f"Controlled reuse {count}", count, 5)
    return [(name, masks) for _, name, masks in sorted(plans.values(), key=lambda p: p[0])]
