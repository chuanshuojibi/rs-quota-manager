//! 从宿主账号快照提取 CPR 折算等价 USD 消耗，按套餐统计实时推算与满额周限实测基准
use super::*;

pub const SAMPLES_KEY: &str = "ops/ops/cost-samples";
const MIN_USED_RATIO: f64 = 0.10;
const SAMPLE_TTL_MS: i64 = 90 * DAY;
const MAX_SAMPLES_PER_PLAN: usize = 200;

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cost {
    pub window: String,
    pub status: String,
    #[serde(default)]
    pub usd: Option<f64>,
    #[serde(default)]
    pub tokens: Option<u64>,
    #[serde(default)]
    pub requests: Option<u64>,
    #[serde(default)]
    pub unknown_count: u64,
    #[serde(default)]
    pub implied_week_usd: Option<f64>,
    #[serde(default)]
    pub five_tokens: Option<u64>,
    #[serde(default)]
    pub implied_five_usd: Option<f64>,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FullWeekSample {
    pub id: String,
    pub plan: String,
    pub reset_at: i64,
    pub recorded_at: i64,
    pub usd: f64,
    pub tokens: u64,
    pub requests: u64,
}

#[derive(Default, Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
struct Excluded {
    low_usage: usize,
    partial: usize,
    unknown: usize,
    non_weekly: usize,
    expired_window: usize,
    excluded_account: usize,
}

pub fn normalize_plan(raw: Option<&str>) -> String {
    let p = raw.unwrap_or_default().trim().to_ascii_lowercase();
    if p.is_empty() { "unknown".into() } else { p }
}

fn parse_usd(usage: &Value) -> Option<f64> {
    let item = usage["costs"].as_array()?.iter().find(|c| {
        c["currency"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("USD"))
    })?;
    let raw = match &item["estimatedAmount"] {
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        Value::Number(n) => n.as_f64()?,
        _ => return None,
    };
    (raw.is_finite() && raw >= 0.0).then_some(raw)
}

fn five_local_tokens(quota: &Value) -> Option<u64> {
    let mut matches = quota["windows"].as_array()?.iter().filter(|w| {
        w["accountWide"] == true
            && w["windowSeconds"] == 18000
            && w["key"].as_str().is_some_and(|k| {
                k.split(':')
                    .next()
                    .is_some_and(|s| s.eq_ignore_ascii_case("codex"))
            })
    });
    let w = matches.next()?;
    if matches.next().is_some() || w["stale"] == true {
        return None;
    }
    w["localUsage"]["totalTokens"].as_u64()
}

pub fn extract(
    account: &Value,
    excluded: bool,
    raw: [Option<f64>; 2],
    reset: [Option<i64>; 2],
    at: i64,
) -> Option<Cost> {
    let usage = account["usage"].as_object()?;
    let usage_val = &account["usage"];
    let window = usage
        .get("windowKind")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let status = usage
        .get("costEstimateStatus")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .trim()
        .to_ascii_lowercase();
    let usd = parse_usd(usage_val);
    let tokens = usage.get("totalTokens").and_then(Value::as_u64);
    let requests = usage.get("requestCount").and_then(Value::as_u64);
    let unknown_count = usage
        .get("unknownCostCount")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let five_tokens = five_local_tokens(&account["quota"]);

    let week_ok = window == "weekly"
        && status == "known"
        && !excluded
        && reset[1].is_some_and(|t| t > at);
    let implied_week_usd = if week_ok {
        match (usd, raw[1]) {
            (Some(amount), Some(rem)) if amount > 0.0 && (1.0 - rem) >= MIN_USED_RATIO => {
                Some(amount / (1.0 - rem))
            }
            _ => None,
        }
    } else {
        None
    };

    let five_ok = week_ok && reset[0].is_some_and(|t| t > at);
    let implied_five_usd = if five_ok {
        match (usd, tokens, five_tokens, raw[0]) {
            (Some(amount), Some(total_tok), Some(ft), Some(rem))
                if amount > 0.0
                    && total_tok > 0
                    && ft > 0
                    && (ft as f64) <= (total_tok as f64) * 1.05
                    && (1.0 - rem) >= MIN_USED_RATIO =>
            {
                Some((ft as f64 * (amount / total_tok as f64)) / (1.0 - rem))
            }
            _ => None,
        }
    } else {
        None
    };

    if window.is_empty() && usd.is_none() && tokens.is_none() && requests.is_none() {
        return None;
    }

    Some(Cost {
        window,
        status,
        usd,
        tokens,
        requests,
        unknown_count,
        implied_week_usd,
        five_tokens,
        implied_five_usd,
    })
}

pub fn update_samples(samples: &mut Vec<FullWeekSample>, rows: &[Row], at: i64) -> bool {
    let mut changed = false;
    let before_len = samples.len();
    samples.retain(|s| s.recorded_at >= at - SAMPLE_TTL_MS && s.usd.is_finite() && s.usd > 0.0);
    if samples.len() != before_len {
        changed = true;
    }

    for r in rows {
        if r.reason.is_some() || r.raw[1] != Some(0.0) {
            continue;
        }
        let Some(reset_at) = r.reset[1].filter(|t| *t > at) else {
            continue;
        };
        let Some(c) = &r.cost else {
            continue;
        };
        if c.window != "weekly" || c.status != "known" {
            continue;
        }
        let Some(usd) = c.usd.filter(|v| v.is_finite() && *v > 0.0) else {
            continue;
        };
        let tokens = c.tokens.unwrap_or(0);
        let requests = c.requests.unwrap_or(0);
        let plan = normalize_plan(Some(&r.plan));
        if let Some(existing) = samples
            .iter_mut()
            .find(|s| s.id == r.id && s.reset_at == reset_at)
        {
            // 允许晚到达的结算数据抬高本周期已归档值，但不允许回退覆盖。
            if usd > existing.usd + 1e-6 || tokens > existing.tokens || requests > existing.requests
            {
                existing.usd = existing.usd.max(usd);
                existing.tokens = existing.tokens.max(tokens);
                existing.requests = existing.requests.max(requests);
                existing.recorded_at = at;
                existing.plan = plan;
                changed = true;
            }
        } else {
            samples.push(FullWeekSample {
                id: r.id.clone(),
                plan,
                reset_at,
                recorded_at: at,
                usd,
                tokens,
                requests,
            });
            changed = true;
        }
    }

    // 按套餐分别保留最近 MAX_SAMPLES_PER_PLAN 条样本
    let mut by_plan: BTreeMap<String, Vec<FullWeekSample>> = BTreeMap::new();
    for s in std::mem::take(samples) {
        by_plan.entry(s.plan.clone()).or_default().push(s);
    }
    for mut list in by_plan.into_values() {
        list.sort_by_key(|s| (s.recorded_at, s.reset_at));
        if list.len() > MAX_SAMPLES_PER_PLAN {
            list.drain(..list.len() - MAX_SAMPLES_PER_PLAN);
            changed = true;
        }
        samples.extend(list);
    }
    changed
}

fn quantile(sorted: &[f64], q: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let pos = q.clamp(0.0, 1.0) * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        Some(sorted[lo])
    } else {
        Some(sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64))
    }
}

fn choose_week_benchmark(
    exhausted_count: usize,
    exhausted_median: Option<f64>,
    estimated_count: usize,
    estimated_median: Option<f64>,
) -> (Option<&'static str>, usize, Option<f64>) {
    if exhausted_count >= 3 && exhausted_median.is_some() {
        (Some("exhausted"), exhausted_count, exhausted_median)
    } else if estimated_count >= 3 && estimated_median.is_some() {
        (Some("estimated"), estimated_count, estimated_median)
    } else if exhausted_count >= estimated_count && exhausted_count >= 1 && exhausted_median.is_some()
    {
        (Some("exhausted"), exhausted_count, exhausted_median)
    } else if estimated_count >= 1 && estimated_median.is_some() {
        (Some("estimated"), estimated_count, estimated_median)
    } else {
        (None, 0, None)
    }
}

pub fn summarize(rows: &[Row], samples: &[FullWeekSample], quality_online: bool, at: i64) -> Value {
    let mut plan_rows: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
    for r in rows {
        plan_rows
            .entry(normalize_plan(Some(&r.plan)))
            .or_default()
            .push(r);
    }
    let mut plan_samples: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for s in samples {
        plan_samples
            .entry(normalize_plan(Some(&s.plan)))
            .or_default()
            .push(s.usd);
    }

    let mut all_plans: std::collections::BTreeSet<String> = plan_rows.keys().cloned().collect();
    all_plans.extend(plan_samples.keys().cloned());

    let mut unit_week: BTreeMap<String, f64> = BTreeMap::new();
    let mut unit_five: BTreeMap<String, f64> = BTreeMap::new();
    let mut plans_json = Vec::new();
    let mut current_usd_total = 0.0;
    let mut priced_accounts = 0usize;
    let mut partial_accounts = 0usize;
    let mut any_usd = false;

    for plan in all_plans {
        let group = plan_rows.get(&plan).map(Vec::as_slice).unwrap_or(&[]);
        let eligible_count = group.iter().filter(|r| r.reason.is_none()).count();
        let mut windows = std::collections::BTreeSet::new();
        let mut group_usd = 0.0;
        let mut group_has_usd = false;
        let mut group_priced = 0usize;
        let mut group_partial = 0usize;
        let mut group_unknown = 0usize;
        let mut excluded = Excluded::default();
        let mut implied_weeks = Vec::new();
        let mut implied_fives = Vec::new();
        let mut sum_used_usd = 0.0;
        let mut sum_used_ratio = 0.0;

        for r in group {
            if let Some(c) = &r.cost {
                if !c.window.is_empty() {
                    windows.insert(c.window.clone());
                }
                if let Some(u) = c.usd {
                    group_usd += u;
                    group_has_usd = true;
                    group_priced += 1;
                    current_usd_total += u;
                    any_usd = true;
                    priced_accounts += 1;
                }
                if c.status == "partial" {
                    group_partial += 1;
                    partial_accounts += 1;
                } else if c.status == "unknown" || c.usd.is_none() {
                    group_unknown += 1;
                }
                if let Some(v) = c.implied_five_usd {
                    implied_fives.push(v);
                }
            } else {
                group_unknown += 1;
            }

            if r.reason.is_some() {
                excluded.excluded_account += 1;
                continue;
            }
            let Some(c) = &r.cost else {
                excluded.unknown += 1;
                continue;
            };
            if c.window != "weekly" {
                excluded.non_weekly += 1;
                continue;
            }
            if c.status == "partial" {
                excluded.partial += 1;
                continue;
            }
            if c.status != "known" || c.usd.is_none() {
                excluded.unknown += 1;
                continue;
            }
            if !r.reset[1].is_some_and(|t| t > at) {
                excluded.expired_window += 1;
                continue;
            }
            let Some(rem) = r.raw[1] else {
                excluded.expired_window += 1;
                continue;
            };
            let used = 1.0 - rem;
            let usd = c.usd.unwrap_or(0.0);
            if used < MIN_USED_RATIO || usd <= 0.0 {
                excluded.low_usage += 1;
                continue;
            }
            if let Some(implied) = c.implied_week_usd {
                implied_weeks.push(implied);
                sum_used_usd += usd;
                sum_used_ratio += used;
            }
        }

        implied_weeks.sort_by(f64::total_cmp);
        implied_fives.sort_by(f64::total_cmp);
        let est_median = quantile(&implied_weeks, 0.5);
        let est_weighted = (sum_used_ratio > 0.0).then_some(sum_used_usd / sum_used_ratio);
        let est_p25 = quantile(&implied_weeks, 0.25);
        let est_p75 = quantile(&implied_weeks, 0.75);

        let mut exh = plan_samples.remove(&plan).unwrap_or_default();
        exh.sort_by(f64::total_cmp);
        let exh_median = quantile(&exh, 0.5);
        let exh_mean = (!exh.is_empty()).then(|| exh.iter().sum::<f64>() / exh.len() as f64);
        let exh_min = exh.first().copied();
        let exh_max = exh.last().copied();

        let (week_src, week_samples, week_unit) =
            choose_week_benchmark(exh.len(), exh_median, implied_weeks.len(), est_median);
        let five_unit = quantile(&implied_fives, 0.5);
        if let Some(u) = week_unit {
            unit_week.insert(plan.clone(), u);
        }
        if let Some(u) = five_unit {
            unit_five.insert(plan.clone(), u);
        }

        let projected_week_total = week_unit.map(|u| u * eligible_count as f64);
        let projected_five_total = five_unit.map(|u| u * eligible_count as f64);

        plans_json.push(json!({
            "plan": plan,
            "totalAccounts": group.len(),
            "eligibleAccounts": eligible_count,
            "windowKinds": windows.into_iter().collect::<Vec<_>>(),
            "pricedAccounts": group_priced,
            "currentUsdTotal": group_has_usd.then_some(group_usd),
            "partialAccounts": group_partial,
            "unknownAccounts": group_unknown,
            "estimated": {
                "sampleCount": implied_weeks.len(),
                "median": est_median,
                "weightedMean": est_weighted,
                "p25": est_p25,
                "p75": est_p75,
            },
            "exhausted": {
                "sampleCount": exh.len(),
                "median": exh_median,
                "mean": exh_mean,
                "min": exh_min,
                "max": exh_max,
            },
            "unitWeekUsd": week_unit,
            "unitWeekSource": week_src,
            "unitWeekSamples": week_samples,
            "unitFiveUsd": five_unit,
            "unitFiveSamples": implied_fives.len(),
            "projectedWeekTotalUsd": projected_week_total,
            "projectedFiveTotalUsd": projected_five_total,
            "excluded": excluded,
        }));
    }

    // 首页两张主卡片：严格按各账号所属套餐乘对应基准再求和，绝不混用均价
    let mut eligible_total = 0usize;
    let mut covered = [0usize; 2];
    let mut projected_total = [0.0; 2];
    let mut remaining = [0.0; 2];
    let mut adjusted = [0.0; 2];
    let mut has_rem = [false; 2];
    let mut has_adj = [false; 2];

    for r in rows {
        if r.reason.is_some() {
            continue;
        }
        eligible_total += 1;
        let plan = normalize_plan(Some(&r.plan));
        let eff = r.effective();
        let units = [unit_five.get(&plan).copied(), unit_week.get(&plan).copied()];
        for k in 0..2 {
            let Some(u) = units[k] else { continue };
            covered[k] += 1;
            projected_total[k] += u;
            if let Some(v) = eff[k] {
                remaining[k] += v * u;
                has_rem[k] = true;
                if quality_online {
                    has_adj[k] = true;
                    if !r.degraded() {
                        adjusted[k] += v * u;
                    }
                }
            }
        }
    }

    let proj_opt = [0, 1].map(|k| (covered[k] > 0).then_some(projected_total[k]));
    let rem_opt = [0, 1].map(|k| (covered[k] > 0 && has_rem[k]).then_some(remaining[k]));
    let adj_opt = [0, 1].map(|k| (covered[k] > 0 && has_adj[k]).then_some(adjusted[k]));
    let rate_per_acct = [0, 1].map(|k| (covered[k] > 0).then_some(projected_total[k] / covered[k] as f64));

    json!({
        "at": at,
        "overall": {
            "currentUsdTotal": any_usd.then_some(current_usd_total),
            "pricedAccounts": priced_accounts,
            "partialAccounts": partial_accounts,
            "eligibleAccounts": eligible_total,
            "coveredFiveAccounts": covered[0],
            "coveredWeekAccounts": covered[1],
            "projectedTotal": proj_opt,
            "remaining": rem_opt,
            "adjusted": adj_opt,
            "ratePerAccount": rate_per_acct,
        },
        "plans": plans_json,
    })
}
