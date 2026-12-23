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
