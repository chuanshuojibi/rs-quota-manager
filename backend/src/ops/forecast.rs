//! 两个窗口各以一个满额账号为单位。只在原始窗口之间计算消耗。
use super::*;
pub const H: i64 = 3_600_000;
pub const DAY: i64 = 24 * H;
pub const STEP: i64 = 300_000;
pub fn day(at: i64) -> i64 {
    (at + 8 * H) / DAY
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
    pub observed: Option<i64>,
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
    pub rate: [f64; 2],
    pub points: Vec<Projection>,
    pub minimum: [f64; 2],
    pub risk: Option<i64>,
    pub low: Option<i64>,
}
fn rate(samples: &[Point], k: usize, lo: i64, hi: i64) -> Option<f64> {
    let mut sum = 0.;
    let mut duration = 0;
    for p in samples
        .iter()
        .filter(|p| p.at > lo && p.at <= hi && p.coverage >= 0.9 && p.elapsed > 0)
    {
        sum += p.used[k];
        duration += p.elapsed;
    }
    (duration >= H * 3 / 4).then(|| sum * H as f64 / duration as f64)
}
fn rates(samples: &[Point], at: i64, slot: i64, k: usize, history: f64) -> f64 {
    let mut sum = 0.;
    let mut total = 0.;
    let mut add = |r: Option<f64>, w: f64| {
        if let Some(x) = r {
            sum += w * x;
            total += w;
        }
    };
    add(rate(samples, k, at - H, at), 0.5);
    if history >= 6. {
        add(rate(samples, k, at - 6 * H, at), 0.3);
    }
    if history >= 168. {
        let same: Vec<_> = (1..=7)
            .filter_map(|i| rate(samples, k, slot - i * DAY, slot - i * DAY + H))
            .collect();
        if !same.is_empty() {
            add(Some(same.iter().sum::<f64>() / same.len() as f64), 0.2);
        }
    }
    if total > 0. { sum / total } else { 0. }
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
    f.hours = samples
        .iter()
        .rev()
        .take_while(|p| p.elapsed > 0 && p.coverage >= 0.9)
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
    let mut hourly = Vec::new();
    for i in 0..24 {
        hourly.push(std::array::from_fn::<_, 2, _>(|k| {
            rates(samples, at, at + i * H, k, f.hours)
        }))
    }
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
