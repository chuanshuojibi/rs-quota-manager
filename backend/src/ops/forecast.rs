//! 两个窗口各以一个满额账号为单位。只在原始窗口之间计算消耗。
use super::*;
pub const H: i64 = 3_600_000;
pub const DAY: i64 = 24 * H;
pub const STEP: i64 = 300_000;
pub fn day(at: i64) -> i64 {
    (at + 8 * H) / DAY
}
#[derive(Default, Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grace_ends_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_active: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_delinquent: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delinquent_since: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub will_renew: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing_period: Option<String>,
}
#[derive(Default, Clone, Serialize, Deserialize, Debug)]
pub struct Row {
    pub id: String,
    pub status: String,
    pub reason: Option<String>,
    pub raw: [Option<f64>; 2],
    pub reset: [Option<i64>; 2],
    #[serde(default, rename = "expiredFive")]
    pub expired_five: bool,
    pub auth: Value,
    pub quality: Value,
    pub cards: Option<u64>,
    pub groups: Vec<String>,
    #[serde(default)]
    pub expires: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription: Option<SubscriptionInfo>,
    pub observed: Option<i64>,
    #[serde(default)]
    pub plan: String,
    #[serde(default)]
    pub cost: Option<cost::Cost>,
    pub usage: [f64; 2],
    pub weights: [f64; 2],
}
impl Row {
    pub fn effective(&self) -> [Option<f64>; 2] {
        let [five, week] = self.raw;
        [
            match week {
                None => None,
                Some(0.) => Some(0.),
                Some(_) => five,
            },
            week,
        ]
    }
    pub fn degraded(&self) -> bool {
        self.quality["verdict"] == "degraded"
    }
    pub fn ready(&self) -> bool {
        self.reason.is_none()
            && self.status == "normal"
            && !self.degraded()
            && self.effective().iter().all(|v| v.is_some_and(|x| x > 0.))
    }
    pub fn diff(&mut self, prev: &Row, dt: i64) {
        if self.reason.is_some() || prev.reason.is_some() || !(1..=STEP * 3).contains(&dt) {
            return;
        }
        for k in 0..2 {
            if self.reset[k] == prev.reset[k]
                && let (Some(a), Some(b)) = (prev.raw[k], self.raw[k])
            {
                self.usage[k] = (a - b).max(0.);
            }
        }
    }
}
#[derive(Default, Clone, Serialize, Deserialize, Debug)]
pub struct Point {
    pub at: i64,
    pub balance: [f64; 2],
    pub used: [f64; 2],
    pub coverage: f64,
    pub elapsed: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicted: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual: Option<[f64; 2]>,
}
#[derive(Default, Clone, Serialize, Deserialize, Debug)]
pub struct Projection {
    pub at: i64,
    pub balance: [f64; 2],
    #[serde(default)]
    pub recovered: [f64; 2],
    pub unmet: [f64; 2],
}
#[derive(Default, Serialize, Deserialize)]
pub struct Forecast {
    #[serde(default)]
    pub threshold: Option<f64>,
    pub hours: f64,
    #[serde(default)]
    pub mode: String,
    #[serde(default, rename = "coveredHours")]
    pub covered_hours: usize,
    #[serde(default, rename = "dayScale")]
    pub day_scale: [f64; 2],
    pub rate: [f64; 2],
    pub points: Vec<Projection>,
    pub minimum: [f64; 2],
    pub risk: Option<i64>,
    pub low: Option<i64>,
}
const LOOKBACK_DAYS: i64 = 14;
const RECENCY_DECAY: f64 = 0.85;
const MIN_SCALE_BASE: f64 = 0.05;
const SCALE_DAMPING: f64 = 0.5;
const SCALE_MIN: f64 = 0.5;
const SCALE_MAX: f64 = 1.8;

fn is_weekend(at: i64) -> bool {
    // 1970-01-01 (day 0) was Thursday: (d + 3) % 7 maps Mon..Sun to 0..6.
    (day(at) + 3).rem_euclid(7) >= 5
}

fn rate(samples: &[&Point], k: usize, lo: i64, hi: i64) -> Option<f64> {
    let start = samples.partition_point(|p| p.at <= lo);
    let end = samples.partition_point(|p| p.at <= hi);
    let mut sum = 0.;
    let mut duration = 0;
    for p in &samples[start..end] {
        if p.coverage >= 0.9 && p.elapsed > 0 {
            sum += p.used[k];
            duration += p.elapsed;
        }
    }
    (duration >= H * 3 / 4).then(|| sum * H as f64 / duration as f64)
}

fn weighted_median(mut values: Vec<(f64, f64)>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = values.iter().map(|(_, w)| *w).sum::<f64>() * 0.5;
    let mut acc = 0.;
    for (v, w) in values {
        acc += w;
        if acc >= half {
            return Some(v);
        }
    }
    None
}

fn baseline(samples: &[&Point], k: usize, slot: i64) -> Option<f64> {
    let weekend = is_weekend(slot);
    let mut same_type = Vec::new();
    let mut all_days = Vec::new();
    for i in 1..=LOOKBACK_DAYS {
        let lo = slot - i * DAY;
        if let Some(v) = rate(samples, k, lo, lo + H) {
            let w = RECENCY_DECAY.powi((i - 1) as i32);
            if is_weekend(lo) == weekend {
                same_type.push((v, w));
            }
            all_days.push((v, w));
        }
    }
    if same_type.len() >= 2 {
        weighted_median(same_type)
    } else {
        weighted_median(all_days)
    }
}

fn recent_rate(samples: &[&Point], at: i64, k: usize) -> f64 {
    let mut sum = 0.;
    let mut total = 0.;
    for (hours, weight) in [(1, 0.6), (6, 0.4)] {
        if let Some(v) = rate(samples, k, at - hours * H, at) {
            sum += weight * v;
            total += weight;
        }
    }
    if total > 0. {
        sum / total
    } else {
        rate(samples, k, at - DAY, at).unwrap_or(0.)
    }
}

fn day_scale(samples: &[&Point], at: i64, k: usize) -> f64 {
    let mut actual_sum = 0.;
    let mut base_sum = 0.;
    let mut matched = 0usize;
    for i in 1..=3 {
        let lo = at - i * H;
        if let (Some(actual), Some(base)) = (rate(samples, k, lo, lo + H), baseline(samples, k, lo))
        {
            actual_sum += actual;
            base_sum += base;
            matched += 1;
        }
    }
    if matched == 0 {
        return 1.;
    }
    let avg_base = base_sum / matched as f64;
    if avg_base < MIN_SCALE_BASE {
        return 1.;
    }
    let ratio = (actual_sum / matched as f64) / avg_base;
    (1. + SCALE_DAMPING * (ratio - 1.)).clamp(SCALE_MIN, SCALE_MAX)
}
// 两个窗口按同一批可用账号消耗，任一窗口用完后，将未满足的需求重新分配。
fn spend(rows: &mut [Row], mut demand: [f64; 2]) -> [f64; 2] {
    for _ in 0..=rows.len() {
        if demand.iter().all(|d| *d < 1e-9) {
            break;
        }
        let eligible = |r: &&Row| r.raw.iter().all(|b| b.is_some_and(|x| x > 1e-10));
        let n = rows.iter().filter(eligible).count();
        if n == 0 {
            break;
        }
        let weights: [f64; 2] =
            std::array::from_fn(|k| rows.iter().filter(eligible).map(|r| r.weights[k]).sum());
        let mut spent = [0.; 2];
        for r in rows.iter_mut().filter(|r| eligible(&&**r)) {
            let part: [f64; 2] = std::array::from_fn(|k| {
                demand[k]
                    * if weights[k] > 0. {
                        r.weights[k] / weights[k]
                    } else {
                        1. / n as f64
                    }
            });
            let ratio = (0..2)
                .filter(|&k| part[k] > 0.)
                .map(|k| r.raw[k].unwrap() / part[k])
                .fold(1., f64::min);
            for k in 0..2 {
                let x = part[k] * ratio;
                spent[k] += x;
                r.raw[k] = Some((r.raw[k].unwrap() - x).max(0.));
            }
        }
        for k in 0..2 {
            demand[k] = (demand[k] - spent[k]).max(0.)
        }
    }
    demand
}
pub fn predict(rows: &[Row], samples: &[Point], cfg: &Settings) -> Forecast {
    let mut f = Forecast::default();
    let Some(last) = samples.last() else { return f };
    let at = last.at;
    let mut ordered: Vec<&Point> = samples.iter().filter(|p| p.at <= at).collect();
    ordered.sort_by_key(|p| p.at);
    // Count total valid observed hours in lookback instead of requiring an unbroken streak.
    f.hours = ordered
        .iter()
        .filter(|p| p.at >= at - LOOKBACK_DAYS * DAY && p.elapsed > 0 && p.coverage >= 0.9)
        .map(|p| p.elapsed)
        .sum::<i64>() as f64
        / H as f64;
    if f.hours < 1. || last.coverage < 0.9 {
        return f;
    }
    let mut pool: Vec<_> = rows
        .iter()
        .filter(|r| r.reason.is_none() && !r.degraded())
        .cloned()
        .collect();
    let recent: [f64; 2] = std::array::from_fn(|k| recent_rate(&ordered, at, k));
    let scale: [f64; 2] = std::array::from_fn(|k| day_scale(&ordered, at, k));
    let mut hourly = Vec::with_capacity(24);
    let mut covered = [0usize; 2];
    for i in 0..24 {
        let slot = at + i * H;
        let pair = std::array::from_fn::<_, 2, _>(|k| {
            let Some(base) = baseline(&ordered, k, slot) else {
                return recent[k];
            };
            covered[k] += 1;
            let diurnal = base * scale[k];
            match i {
                0 => 0.65 * recent[k] + 0.35 * diurnal,
                1 => 0.35 * recent[k] + 0.65 * diurnal,
                _ => diurnal,
            }
        });
        hourly.push(pair);
    }
    let covered_hours = covered[0].min(covered[1]);
    f.covered_hours = covered_hours;
    f.day_scale = scale;
    f.mode = if covered_hours == 24 {
        "diurnal"
    } else if covered_hours > 0 {
        "partial"
    } else {
        "recent"
    }
    .into();
    f.threshold = Some(cfg.forecast);
    f.rate = hourly[0];
    f.minimum = [f64::MAX; 2];
    let mut unmet = [0.; 2];
    for i in 0..=96 {
        let t = at + i * H / 4;
        let mut recovered = [0.; 2];
        if i > 0 {
            let demand = hourly[((i - 1) / 4) as usize].map(|x| x / 4.);
            let missing = spend(&mut pool, demand);
            for k in 0..2 {
                unmet[k] += missing[k];
            }
            for r in &mut pool {
                let before = r.effective();
                for k in 0..2 {
                    if r.reset[k].is_some_and(|v| v > t - H / 4 && v <= t) {
                        r.raw[k] = Some(1.);
                    }
                }
                for (k, (a, b)) in before.into_iter().zip(r.effective()).enumerate() {
                    if let (Some(a), Some(b)) = (a, b) {
                        recovered[k] += (b - a).max(0.);
                    }
                }
            }
        }
        let balance =
            std::array::from_fn(|k| pool.iter().filter_map(|r| r.effective()[k]).sum::<f64>());
        for (k, b) in balance.iter().enumerate() {
            f.minimum[k] = f.minimum[k].min(*b);
        }
        if balance.iter().any(|b| *b < cfg.forecast) || unmet.iter().any(|v| *v > 1e-7) {
            f.risk.get_or_insert(t);
        }
        if balance.iter().any(|b| *b < cfg.low) {
            f.low.get_or_insert(t);
        }
        f.points.push(Projection {
            at: t,
            balance,
            recovered,
            unmet,
        });
    }
    f
}

// Compare the forecast saved one hour earlier with the closest observed
// adjusted balance. A missing sample must not become a zero error.
pub fn statistics(points: &[Point], at: i64) -> [Value; 4] {
    [1,6,24,168].map(|hours|{
        let start=at-hours*H;
        let mut used=[0.;2];
        let mut elapsed=0;
        let mut errors=[0.;2];
        let mut n=0;
        for p in points.iter().filter(|p|p.at>start && p.at<=at) {
            if p.coverage>0. && p.elapsed>0 {
                elapsed+=p.elapsed.min(p.at-start);
                for (v,u) in used.iter_mut().zip(p.used){*v+=u}
            }
            let Some(actual)=p.actual else {continue};
            let target=p.at-H;
            let i=points.partition_point(|x|x.at<target);
            let predicted=points[i.saturating_sub(1)..(i+1).min(points.len())].iter()
                .min_by_key(|x|x.at.abs_diff(target))
                .filter(|x|x.at.abs_diff(target)<=STEP as u64/2)
                .and_then(|x|x.predicted);
            if let Some(v)=predicted{
                n+=1;
                for k in 0..2{errors[k]+=(actual[k]-v[k]).abs();}
            }
        }
        json!({"hours":hours,"used":(elapsed>0).then_some(used),"duration":elapsed,"samples":n,"mae":(n>0).then(||errors.map(|v|v/n as f64))})
    })
}
