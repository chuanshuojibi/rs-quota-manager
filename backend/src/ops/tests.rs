//! 汇总、预测和监控协议回归测试
use super::*;
fn row(n: usize) -> Row {
    Row {
        id: format!("account-{n:06}"),
        status: "normal".into(),
        raw: [Some(0.8), Some(0.5)],
        ..Row::default()
    }
}
#[test]
fn balances_and_unknowns() {
    let mut a = row(1);
    let mut b = row(2);
    b.quality = json!({"verdict":"degraded"});
    let c = alerts::summary(&[a.clone(), b.clone()], [true, true], 1);
    assert_eq!(c.balance, [Some(1.6), Some(1.)]);
    assert_eq!(c.adjusted, a.raw);
    assert_eq!(c.ready, Some(1));
    a.raw[1] = Some(0.);
    assert_eq!(a.effective(), [Some(0.), Some(0.)]);
    assert!(!a.ready());
    a.raw[1] = None;
    assert_eq!(a.effective(), [None, None]);
    let c = alerts::summary(&[a, b], [true, false], 1);
    assert_eq!(c.adjusted, [None, None]);
    assert_eq!(c.ready, None);
    assert_eq!(c.coverage, 0.5);
}
#[test]
fn no_fake_demand() {
    let a = row(1);
    let mut b = a.clone();
    b.raw = [Some(0.1), Some(1.)];
    b.reset = [Some(900), None];
    b.diff(&a, STEP);
    assert_eq!(b.usage, [0.; 2]);
    b.reset = a.reset;
    b.diff(&a, STEP * 4);
    assert_eq!(b.usage, [0.; 2]);
    b.diff(&a, STEP);
    assert!((b.usage[0] - 0.7).abs() < 1e-7);
}
fn points() -> Vec<Point> {
    (1..=12)
        .map(|i| Point {
            at: i * STEP,
            coverage: 1.,
            elapsed: STEP,
            ..Default::default()
        })
        .collect()
}
#[test]
fn recovery_requires_week() {
    let mut r = row(1);
    r.raw = [Some(0.), Some(0.)];
    r.reset = [Some(H + 1), Some(2 * H)];
    let mut samples = points();
    let cfg = Settings::default();
    let f = predict(&[r.clone()], &samples, &cfg);
    assert_eq!(f.points.len(), 97);
    assert_eq!(f.points[1].balance, [0., 0.]);
    assert_eq!(f.points[4].balance, [1., 1.]);
    assert_eq!(f.threshold, Some(cfg.forecast));
    assert_eq!(f.points[1].recovered, [0., 0.]);
    assert_eq!(f.points[4].recovered, [1., 1.]);
    assert_eq!(f.points[5].recovered, [0., 0.]);
    samples[11].coverage = 0.89;
    assert!(predict(&[r], &samples, &cfg).points.is_empty());
}
#[test]
fn threshold_and_recovery() {
    let mut s = State::default();
    let cfg = Settings::default();
    s.snap.at = STEP;
    s.snap.summary = alerts::summary(&[row(1)], [true, true], STEP);
    alerts::transition(&mut s, &cfg, 0);
    assert_eq!(s.snap.changes.len(), 1);
    s.snap.at += STEP;
    alerts::transition(&mut s, &cfg, 0);
    assert_eq!(s.snap.changes.len(), 1);
    s.snap.summary = alerts::summary(&vec![row(1); 10], [true, true], STEP);
    s.snap.at += STEP;
    alerts::transition(&mut s, &cfg, 0);
    assert_eq!(s.snap.alerts.len(), 1);
    s.snap.at += STEP;
    alerts::transition(&mut s, &cfg, 0);
    assert_eq!(s.snap.changes.last().unwrap().level, 0);
}
#[test]
fn sampling_sizes() {
    for n in [47, 100, 500, 1000] {
        let start = std::time::Instant::now();
        let rows: Vec<_> = (0..n).map(row).collect();
        let sum = alerts::summary(&rows, [true, true], STEP);
        let mut history = points();
        for p in &mut history {
            p.used = [1., 0.5];
        }
        let f = predict(&rows, &history, &Settings::default());
        assert_eq!(sum.ready, Some(n));
        assert_eq!(f.rate, [12., 6.]);
        assert_eq!(f.points.len(), 97);
        let z = store::pack(&rows).unwrap();
        assert!(z.len() < 230000);
        println!("{n} accounts {:?}, {} bytes", start.elapsed(), z.len());
    }
}
#[test]
fn monitor_contract_is_closed() {
    let mut v = json!(Snapshot::default());
    v["summary"]["email"] = json!("demo@example.invalid");
    assert!(serde_json::from_value::<Snapshot>(v).is_err());
    let bad = json!([{"pages":[{"id":"modeltrace-health"}],"routes":[]}]);
    assert!(source::endpoint(&bad, "modeltrace-health").is_err());
}

#[test]
fn empty_and_missing_are_distinct() {
    let empty = alerts::summary(&[], [true, true], 1);
    assert_eq!(empty.balance, [Some(0.); 2]);
    let mut a = row(1);
    a.raw = [None, None];
    let missing = alerts::summary(&[a], [true, true], 1);
    assert_eq!(missing.balance, [None, None]);
    assert_eq!(missing.coverage, 0.);
}
#[test]
fn deadline_uses_beijing_midnight() {
    assert_eq!(day(16 * H - 1), 0);
    assert_eq!(day(16 * H), 1);
}

#[test]
fn recovery_needs_consecutive_valid_samples() {
    let mut s = State::default();
    let cfg = Settings::default();
    for (i, n) in [1, 10, 10, 10, 10].into_iter().enumerate() {
        s.snap.at += STEP;
        s.snap.summary = alerts::summary(&vec![row(1); n], [true, true], s.snap.at);
        if i == 2 {
            s.snap.summary.coverage = 0.95;
        }
        alerts::transition(&mut s, &cfg, 0);
        assert_eq!(
            s.snap.alerts.iter().any(|a| a.kind == Kind::Capacity),
            i < 4,
            "step {i}"
        );
    }
}

#[test]
fn intermittent_failure_does_not_clear_source_alert() {
    let mut s = State::default();
    for (i, ok) in [false, false, true, false, true, true]
        .into_iter()
        .enumerate()
    {
        s.snap.at += STEP;
        s.snap.summary = alerts::summary(&vec![row(1); 10], [true, ok], s.snap.at);
        alerts::transition(&mut s, &Settings::default(), 0);
        assert_eq!(
            s.snap.alerts.iter().any(|a| a.kind == Kind::Source),
            (1..5).contains(&i),
            "step {i}"
        );
    }
}

#[test]
fn insights_do_not_turn_missing_data_into_zero() {
    let mut data = vec![
        Point {
            at: H,
            predicted: Some([1., 4.]),
            ..Default::default()
        },
        Point {
            at: H * 2,
            actual: Some([3., 3.]),
            elapsed: STEP,
            coverage: 1.,
            used: [0.2, 0.3],
            ..Default::default()
        },
    ];
    let stats = statistics(&data, H * 2);
    assert_eq!(stats[0]["mae"], json!([2., 1.]));
    assert_eq!(stats[0]["used"], json!([0.2, 0.3]));
    data[0].at -= STEP;
    assert!(statistics(&data, H * 2)[0]["mae"].is_null());
    assert!(statistics(&[], H)[0]["used"].is_null());
    assert_eq!(
        source::read(
            &json!({"subscription":{"expiresAt":"2026-01-01T08:00:00+08:00"}}),
            0
        )
        .expires,
        Some(1767225600000)
    );
}

#[test]
fn expired_five_hour_window_is_distinguished_from_missing() {
    let at = 1_767_225_600_000_i64; // 2026-01-01T00:00:00Z
    let account = json!({
        "id": "acct-1",
        "status": "normal",
        "enabled": true,
        "provider": "openai",
        "authenticationKind": "oauth",
        "planType": "plus",
        "quota": {
            "windows": [
                {"accountWide": true, "key": "codex:18000s", "windowSeconds": 18000, "usedPercent": 12.0, "resetAt": "2025-12-31T23:59:59Z"},
                {"accountWide": true, "key": "codex:604800s", "windowSeconds": 604800, "usedPercent": 32.0, "resetAt": "2026-01-05T00:00:00Z"}
            ]
        }
    });
    let r = source::read(&account, at);
    assert_eq!(r.raw, [None, Some(0.68)]);
    assert_eq!(r.reset, [None, Some(1_767_571_200_000)]);
    assert!(r.expired_five);

    let mut missing = account.clone();
    missing["quota"]["windows"].as_array_mut().unwrap().remove(0);
    assert!(!source::read(&missing, at).expired_five);

    let mut stale = account.clone();
    stale["quota"]["windows"][0]["stale"] = json!(true);
    assert!(!source::read(&stale, at).expired_five);

    let mut no_week = account.clone();
    no_week["quota"]["windows"].as_array_mut().unwrap().remove(1);
    assert!(!source::read(&no_week, at).expired_five);
}

fn history_points<F>(start: i64, hours: i64, mut used_per_hour: F) -> Vec<Point>
where
    F: FnMut(i64) -> [f64; 2],
{
    let total_steps = hours * 12;
    (1..=total_steps)
        .map(|i| {
            let at = start + i * STEP;
            let u = used_per_hour(at);
            Point {
                at,
                coverage: 1.,
                elapsed: STEP,
                used: [u[0] / 12., u[1] / 12.],
                ..Default::default()
            }
        })
        .collect()
}

fn beijing_hour(at: i64) -> i64 {
    (at + 8 * H).rem_euclid(DAY) / H
}

#[test]
fn diurnal_forecast_respects_night_drop_and_coverage_dip() {
    // End at 2026-01-08 12:00 Beijing time (2026-01-08T04:00:00Z, Thursday).
    let end = 1_767_844_800_000_i64;
    let start = end - 3 * DAY;
    let mut samples = history_points(start, 72, |at| {
        let h = beijing_hour(at);
        let rate = if (1..=6).contains(&h) { 0.1 } else { 1.2 };
        [rate, rate * 0.2]
    });
    // Simulate a brief 5-min coverage dip 2 hours ago; history must not reset.
    let dip = samples.len() - 24;
    samples[dip].coverage = 0.8;

    let rows: Vec<_> = (0..30)
        .map(|i| Row {
            id: format!("a-{i}"),
            status: "normal".into(),
            raw: [Some(1.), Some(1.)],
            ..Row::default()
        })
        .collect();
    let f = predict(&rows, &samples, &Settings::default());
    assert_eq!(f.mode, "diurnal");
    assert_eq!(f.covered_hours, 24);
    assert!(f.hours > 70., "expected preserved history, got {}", f.hours);
    assert!((f.rate[0] - 1.2).abs() < 0.05, "noon rate={}", f.rate[0]);
    assert!((f.day_scale[0] - 1.0).abs() < 0.05);

    // 14..18 hours after 12:00 is 02:00..06:00 Beijing time (nighttime).
    let b_02 = f.points[14 * 4].balance[0];
    let b_06 = f.points[18 * 4].balance[0];
    let night_burn = b_02 - b_06;
    assert!(
        night_burn < 0.6,
        "expected ~0.4 night burn, got {night_burn}"
    );
    // 20..24 hours after 12:00 is 08:00..12:00 Beijing time (morning ramp-up).
    let morning_burn = f.points[20 * 4].balance[0] - f.points[24 * 4].balance[0];
    assert!(
        morning_burn > 4.0,
        "expected ~4.8 morning burn, got {morning_burn}"
    );
}

#[test]
fn diurnal_baseline_resists_outliers_and_separates_weekend() {
    // 2026-01-12T04:00:00Z is Monday 12:00 Beijing time.
    let mon_end = 1_768_190_400_000_i64;
    let start = mon_end - 12 * DAY;
    let samples = history_points(start, 12 * 24, |at| {
        let h = beijing_hour(at);
        let wd = (day(at) + 3).rem_euclid(7);
        let weekend = wd >= 5;
        let d = day(at);
        // Inject one huge outlier spike at 03:00 on a single weekday.
        if h == 3 && d == day(mon_end) - 4 {
            return [6.0, 2.0];
        }
        let r = if h == 3 {
            0.1
        } else if weekend {
            0.25
        } else {
            1.5
        };
        [r, r * 0.3]
    });
    let rows: Vec<_> = (0..40)
        .map(|i| Row {
            id: format!("w-{i}"),
            status: "normal".into(),
            raw: [Some(1.), Some(1.)],
            ..Row::default()
        })
        .collect();
    let f_mon = predict(&rows, &samples, &Settings::default());
    assert_eq!(f_mon.mode, "diurnal");
    // 15..16h after Monday 12:00 is Tuesday 03:00; outlier must not lift it.
    let tue_3am_burn = f_mon.points[15 * 4].balance[0] - f_mon.points[16 * 4].balance[0];
    assert!(
        tue_3am_burn < 0.25,
        "outlier leaked into 03:00 forecast: {tue_3am_burn}"
    );
    // 18..20h after Monday 12:00 is Tuesday 06:00..08:00 (weekday baseline 1.5).
    let tue_morning = f_mon.points[18 * 4].balance[0] - f_mon.points[20 * 4].balance[0];
    assert!(
        tue_morning > 2.6,
        "expected weekday morning ~3.0, got {tue_morning}"
    );

    // Saturday 12:00 Beijing time (2026-01-10T04:00:00Z) uses weekend baseline.
    let sat_end = mon_end - 2 * DAY;
    let sat_samples: Vec<_> = samples.into_iter().filter(|p| p.at <= sat_end).collect();
    let f_sat = predict(&rows, &sat_samples, &Settings::default());
    assert_eq!(f_sat.mode, "diurnal");
    // 18..20h after Saturday 12:00 is Sunday 06:00..08:00 (weekend baseline 0.25).
    let sun_morning = f_sat.points[18 * 4].balance[0] - f_sat.points[20 * 4].balance[0];
    assert!(
        sun_morning < 0.8,
        "expected weekend morning ~0.5, got {sun_morning}"
    );
}

#[test]
fn diurnal_day_scale_is_clamped_and_partial_mode_is_honest() {
    let end = 1_767_844_800_000_i64;
    let start = end - 2 * DAY;
    let mut samples = history_points(start, 48, |_| [0.5, 0.2]);
    // Make the most recent 3 hours 4x higher than baseline.
    let len = samples.len();
    for p in &mut samples[len - 36..] {
        p.used = [2.0 / 12., 0.8 / 12.];
    }
    let rows: Vec<_> = (0..30)
        .map(|i| Row {
            id: format!("s-{i}"),
            status: "normal".into(),
            raw: [Some(1.), Some(1.)],
            ..Row::default()
        })
        .collect();
    let f = predict(&rows, &samples, &Settings::default());
    assert_eq!(f.mode, "diurnal");
    assert_eq!(f.day_scale[0], 1.8);
    assert_eq!(f.day_scale[1], 1.8);

    // 10h of today's history already covers tomorrow's matching 10 clock hours.
    let short = history_points(end - 10 * H, 10, |_| [0.5, 0.2]);
    let f_short = predict(&rows, &short, &Settings::default());
    assert_eq!(f_short.mode, "partial");
    assert_eq!(f_short.covered_hours, 10);

    // Adding 6h from yesterday covers 6 more future hours (16/24 total).
    let partial = history_points(end - DAY + 4 * H, 6, |_| [0.5, 0.2])
        .into_iter()
        .chain(history_points(end - 10 * H, 10, |_| [0.5, 0.2]))
        .collect::<Vec<_>>();
    let f_mid = predict(&rows, &partial, &Settings::default());
    assert_eq!(f_mid.mode, "partial");
    assert_eq!(f_mid.covered_hours, 16);

    // Two 35-min valid segments in separate hours (>= 1h total, no 45-min bucket) fall back to recent.
    let sparse: Vec<_> = (0..7)
        .map(|i| Point {
            at: end - 2 * H + i * STEP,
            coverage: 1.,
            elapsed: STEP,
            used: [0.5 / 12., 0.2 / 12.],
            ..Default::default()
        })
        .chain((0..7).map(|i| Point {
            at: end - 6 * STEP + i * STEP,
            coverage: 1.,
            elapsed: STEP,
            used: [0.5 / 12., 0.2 / 12.],
            ..Default::default()
        }))
        .collect();
    let f_sparse = predict(&rows, &sparse, &Settings::default());
    assert_eq!(f_sparse.mode, "recent");
    assert_eq!(f_sparse.covered_hours, 0);

    // Near-zero baseline (< 0.05) must not amplify day_scale on a quiet-hour burst.
    let mut quiet = history_points(end - 2 * DAY, 48, |_| [0.02, 0.01]);
    let qlen = quiet.len();
    for p in &mut quiet[qlen - 36..] {
        p.used = [0.5 / 12., 0.3 / 12.];
    }
    let f_quiet = predict(&rows, &quiet, &Settings::default());
    assert_eq!(f_quiet.day_scale, [1.0, 1.0]);
}

#[test]
fn cost_extract_and_summarize_keep_plans_and_windows_honest() {
    let at = 1_767_844_800_000_i64;
    let future_reset = "2026-01-12T04:00:00Z";
    let past_reset = "2026-01-01T00:00:00Z";
    let make = |id: &str,
                plan: &str,
                window: &str,
                status: &str,
                usd: Option<&str>,
                week_used: f64,
                five_used: f64,
                reset: &str,
                total_tokens: u64,
                five_tokens: u64,
                excluded_flag: bool| {
        let costs = usd
            .map(|v| json!([{"currency":"USD","estimatedAmount":v}]))
            .unwrap_or_else(|| json!([]));
        let a = json!({
            "id": id,
            "provider": "openai",
            "authenticationKind": "oauth",
            "enabled": !excluded_flag,
            "status": if excluded_flag { "disabled" } else if week_used >= 100.0 { "quota_exhausted" } else { "normal" },
            "planType": plan,
            "quota": {
                "windows": [
                    { "accountWide": true, "key": "codex:18000s", "windowSeconds": 18000, "usedPercent": five_used, "resetAt": future_reset, "localUsage": { "totalTokens": five_tokens } },
                    { "accountWide": true, "key": "codex:604800s", "windowSeconds": 604800, "usedPercent": week_used, "resetAt": reset }
                ]
            },
            "usage": {
                "windowKind": window,
                "costEstimateStatus": status,
                "costs": costs,
                "totalTokens": total_tokens,
                "requestCount": 12,
                "unknownCostCount": if status == "partial" { 2 } else { 0 }
            }
        });
        source::read(&a, at)
    };

    let plus_a = make("p1", "Plus", "weekly", "known", Some("20.00"), 50.0, 50.0, future_reset, 1000, 200, false);
    assert_eq!(plus_a.cost.as_ref().unwrap().implied_week_usd, Some(40.0));
    // five_tokens=200 * ($20/1000) / 0.50 = $8.00
    assert_eq!(plus_a.cost.as_ref().unwrap().implied_five_usd, Some(8.0));

    let plus_b = make("p2", "Plus", "weekly", "known", Some("30.00"), 50.0, 25.0, future_reset, 1000, 100, false);
    assert_eq!(plus_b.cost.as_ref().unwrap().implied_week_usd, Some(60.0));
    assert_eq!(plus_b.cost.as_ref().unwrap().implied_five_usd, Some(12.0));

    let plus_low = make("p3", "Plus", "weekly", "known", Some("1.00"), 5.0, 5.0, future_reset, 50, 50, false);
    assert_eq!(plus_low.cost.as_ref().unwrap().implied_week_usd, None);
    assert_eq!(plus_low.cost.as_ref().unwrap().implied_five_usd, None);

    let plus_partial = make("p4", "Plus", "weekly", "partial", Some("15.00"), 50.0, 50.0, future_reset, 500, 200, false);
    assert_eq!(plus_partial.cost.as_ref().unwrap().implied_week_usd, None);

    let plus_unknown = make("p5", "Plus", "weekly", "unknown", None, 40.0, 40.0, future_reset, 0, 0, false);
    assert_eq!(plus_unknown.cost.as_ref().unwrap().usd, None);

    let plus_monthly = make("p6", "Plus", "monthly", "known", Some("80.00"), 40.0, 40.0, future_reset, 2000, 200, false);
    assert_eq!(plus_monthly.cost.as_ref().unwrap().implied_week_usd, None);

    let plus_expired = make("p7", "Plus", "weekly", "known", Some("25.00"), 50.0, 20.0, past_reset, 1000, 100, false);
    assert_eq!(plus_expired.cost.as_ref().unwrap().implied_week_usd, None);

    let plus_bad = make("p8", "Plus", "weekly", "known", Some("-5.0"), 50.0, 50.0, future_reset, 100, 50, false);
    assert_eq!(plus_bad.cost.as_ref().unwrap().usd, None);

    // Exhausted weekly account (100% used) gets archived into FullWeekSample
    let plus_full = make("p9", "Plus", "weekly", "known", Some("44.00"), 100.0, 20.0, future_reset, 2000, 100, false);
    // Separate Pro plan must never mix with Plus
    let pro_a = make("r1", "Pro", "weekly", "known", Some("100.00"), 50.0, 50.0, future_reset, 5000, 1000, false);
    let rows = vec![
        plus_a, plus_b, plus_low, plus_partial, plus_unknown, plus_monthly, plus_expired, plus_bad, plus_full, pro_a,
    ];

    let mut samples = Vec::new();
    assert!(cost::update_samples(&mut samples, &rows, at));
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].id, "p9");
    assert_eq!(samples[0].usd, 44.0);
    // Idempotent duplicate update does not add another row
    assert!(!cost::update_samples(&mut samples, &rows, at + 1000));
    assert_eq!(samples.len(), 1);
    // Higher late-settled amount updates the same (id, reset_at) entry
    let mut late = rows.clone();
    late[8].cost.as_mut().unwrap().usd = Some(46.0);
    assert!(cost::update_samples(&mut samples, &late, at + 2000));
    assert_eq!(samples[0].usd, 46.0);
    // Old samples expire after 90 days
    assert!(cost::update_samples(&mut samples, &[], at + 91 * DAY));
    assert!(samples.is_empty());

    // Re-seed one exhausted sample and summarize with quality online
    cost::update_samples(&mut samples, &rows, at);
    let sum = cost::summarize(&rows, &samples, true, at);
    let plus = sum["plans"].as_array().unwrap().iter().find(|p| p["plan"] == "plus").unwrap();
    let pro = sum["plans"].as_array().unwrap().iter().find(|p| p["plan"] == "pro").unwrap();
    assert_eq!(plus["estimated"]["sampleCount"], 3); // p1 (40), p2 (60), p9 (44)
    assert_eq!(plus["estimated"]["median"], 44.0);
    assert_eq!(plus["unitWeekSource"], "estimated");
    assert_eq!(plus["unitWeekUsd"], 44.0);
    let plus_five = plus["unitFiveUsd"].as_f64().unwrap();
    assert!((plus_five - 11.0).abs() < 1e-6, "plus_five={plus_five}"); // median of [p1=8.0, p9=11.0, p2=12.0]; p7 excluded (expired week)
    assert_eq!(plus["exhausted"]["sampleCount"], 1);
    assert_eq!(plus["excluded"]["lowUsage"], 1);
    assert_eq!(plus["excluded"]["partial"], 1);
    assert_eq!(plus["excluded"]["unknown"], 2); // p5 + p8
    assert_eq!(plus["excluded"]["nonWeekly"], 1);
    assert_eq!(plus["excluded"]["expiredWindow"], 1);
    assert_eq!(pro["unitWeekUsd"], 200.0);
    assert_eq!(pro["unitFiveUsd"], 40.0);
    // Total projected weekly = 9 eligible Plus * 44 + 1 eligible Pro * 200 = 596
    assert_eq!(sum["overall"]["projectedTotal"][1], 596.0);
    // Quality offline suppresses overall.adjusted
    let sum_offline = cost::summarize(&rows, &samples, false, at);
    assert!(sum_offline["overall"]["adjusted"][0].is_null());
    assert!(sum_offline["overall"]["adjusted"][1].is_null());
}
