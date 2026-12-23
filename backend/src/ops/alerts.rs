//! 账号状态归类与预警去重
use super::*;
pub fn summary(rows: &[Row], sources: [bool; 2], at: i64) -> Summary {
    let mut s = Summary {
        total: rows.len(),
        sources,
        ..Default::default()
    };
    let mut ready = 0;
    let mut degraded = 0;
    for row in rows {
        if row.reason.as_deref() == Some("authorization") {
            s.auth += 1
        }
        if row.degraded() {
            degraded += 1
        }
        if row.quality["verdict"].is_string() {
            s.checked += 1
        }
        if row.reason.is_some() {
            continue;
        }
        s.eligible += 1;
        if row.ready() {
            ready += 1
        }
        let b = row.effective();
        if b[1] == Some(0.) {
            s.exhausted += 1
        }
        if b.contains(&None) {
            s.missing += 1
        }
        for (k, v) in b.into_iter().enumerate() {
            if let Some(x) = v {
                *s.balance[k].get_or_insert(0.) += x;
                if sources[1] {
                    *s.adjusted[k].get_or_insert(0.) += if row.degraded() { 0. } else { x };
                }
            }
            s.used[k] += row.usage[k];
        }
        for (k, hours) in [1, 6, 24].into_iter().enumerate() {
            if row
                .reset
                .iter()
                .flatten()
                .any(|v| *v > at && *v <= at + hours * H)
            {
                s.recovery[k] += 1
            }
        }
    }
    s.coverage = if s.eligible == 0 {
        s.balance = [Some(0.); 2];
        if sources[1] {
            s.adjusted = s.balance;
        }
        1.
    } else {
        1. - s.missing as f64 / s.eligible as f64
    };
    if sources[1] {
        s.ready = Some(ready);
        s.degraded = Some(degraded)
    }
    s
}
pub fn transition(state: &mut State, cfg: &Settings, new_auth: usize) {
    let snap = &mut state.snap;
    let s = &snap.summary;
    let at = snap.at;
    let mut desired = BTreeMap::new();
    let mut add = |kind, level, count| {
        desired.insert(
            kind,
            Alert {
                at,
                kind,
                level,
                count,
            },
        );
    };
    if s.coverage < cfg.coverage {
        add(Kind::Coverage, 1, s.missing);
    }
    let balance = if s.sources[1] { s.adjusted } else { s.balance };
    if s.coverage == 1. {
        let min = balance.into_iter().flatten().fold(f64::MAX, f64::min);
        if min < cfg.low {
            add(
                Kind::Capacity,
                if min < cfg.critical { 3 } else { 2 },
                s.eligible,
            )
        }
    }
    if s.coverage >= 0.9 && s.risk.is_some_and(|r| r <= at + 6 * H) {
        add(Kind::Risk, 2, 1);
    }
    if s.auth > 0 {
        add(
            Kind::Authorization,
            if new_auth >= cfg.burst { 3 } else { 2 },
            s.auth,
        );
    }
    if let Some(n) = s.degraded.filter(|x| *x > 0) {
        add(Kind::Quality, 2, n);
    }
    for k in 0..2 {
        state.fail[k] = if s.sources[k] {
            0
        } else {
            state.fail[k].saturating_add(1)
        };
    }
    let n = state.fail.iter().filter(|x| **x >= 2).count();
    if n > 0 {
        add(Kind::Source, 1, n);
    }
    for old in std::mem::take(&mut snap.alerts) {
        if let Some(current) = desired.get_mut(&old.kind) {
            state.clear.remove(&old.kind);
            if current.level <= old.level
                && (current.count <= old.count
                    || !matches!(old.kind, Kind::Authorization | Kind::Quality))
            {
                current.at = old.at;
            }
        } else if (old.kind == Kind::Quality && !s.sources[1])
            || (old.kind == Kind::Risk && s.minimum.is_none())
            || (matches!(old.kind, Kind::Capacity | Kind::Risk) && s.coverage < 1.)
            || (old.kind == Kind::Source && s.sources.contains(&false))
        {
            // 未知或再次失联会中断连续恢复确认，不能沿用之前的成功样本。
            state.clear.remove(&old.kind);
            desired.insert(old.kind, old);
        } else if state.clear.insert(old.kind, true).is_none() {
            desired.insert(old.kind, old);
        } else {
            state.clear.remove(&old.kind);
            snap.changes.push(Alert {
                at,
                level: 0,
                ..old
            });
        }
    }
    snap.alerts = desired.into_values().collect();
    snap.changes
        .extend(snap.alerts.iter().filter(|a| a.at == at));
    if snap.changes.len() > 256 {
        snap.changes.drain(..snap.changes.len() - 256);
    }
}
pub fn differences(old: &Row, r: &Row) -> Vec<&'static str> {
    let mut out = vec![];
    for (k, label, recovered) in [(0, "5h 耗尽", "5h 恢复"), (1, "周限耗尽", "周限恢复")]
    {
        match (old.effective()[k], r.effective()[k]) {
            (Some(x), Some(0.)) if x > 0. => out.push(label),
            (Some(0.), Some(x)) if x > 0. => out.push(recovered),
            _ => {}
        }
    }
    if old.reason != r.reason {
        out.push(match r.reason.as_deref() {
            Some("authorization") => "授权异常",
            Some("disabled") => "已停用",
            None if old.reason.as_deref() == Some("authorization") => "授权恢复",
            None => "重新纳入统计",
            _ => "已排除",
        })
    }
    if r.quality["verdict"].is_string() && old.quality["verdict"] != r.quality["verdict"] {
        out.push(if r.degraded() {
            "确认降智"
        } else {
            "检测正常"
        })
    }
    if !r.auth.is_null() && old.auth["cycle"] != r.auth["cycle"] {
        out.push("恢复流程变更")
    }
    if !r.auth.is_null() && old.auth["status"] != r.auth["status"] {
        out.push("授权任务更新")
    }
    if r.cards != old.cards && r.cards.is_some() {
        out.push("重置卡库存变化")
    }
    out
}
