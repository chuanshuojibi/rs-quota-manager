use super::*;
fn day(t: i64) -> i64 {
    (t + 28800000) / DAY
}
pub fn maintain(db: &Connection, t: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM sessions WHERE expire<=?", [t])?;
    let Some(last) = latest(db)? else {
        return Ok(());
    };
    if t - last.at >= 900000 {
        append(
            db,
            &Alert {
                at: last.at + 900000,
                kind: Kind::Offline,
                level: 3,
                count: 1,
            },
        )?;
    }
    let first: i64 = db.query_row("SELECT min(at) FROM samples", [], |r| r.get(0))?;
    let latest_day: Option<i64> = db.query_row("SELECT max(day) FROM reports", [], |r| r.get(0))?;
    let due = day(t - 9 * 3600000);
    for d in latest_day.map_or(day(first), |x| x + 1).max(due - 180)..due {
        let start = d * DAY - 28800000;
        let mut q = db.prepare("SELECT data FROM samples WHERE at>=? AND at<? ORDER BY at")?;
        let samples: Vec<Snapshot> = q
            .query_map(params![start, start + DAY], |r| r.get::<_, String>(0))?
            .filter_map(|x| serde_json::from_str(&x.ok()?).ok())
            .collect();
        let mut used = [0.; 2];
        let mut min: [Option<(f64, i64)>; 2] = [None, None];
        let mut recovered = 0;
        for s in &samples {
            recovered += s.summary.recovered;
            for i in 0..2 {
                used[i] += s.summary.used[i];
                if s.summary.coverage == 1.
                    && let Some(v) = s.summary.balance[i]
                    && min[i].is_none_or(|m| m.0 > v)
                {
                    min[i] = Some((v, s.at));
                }
            }
        }
        let count = |k: Kind| {
            db.query_row(
                "SELECT count(*) FROM events WHERE at>=? AND at<? AND kind=? AND level>0",
                params![start, start + DAY, serde_json::to_string(&k).unwrap()],
                |r| r.get::<_, usize>(0),
            )
        };
        let report = json!({"at":start,"count":samples.len(),"start":samples.first().map(|x|&x.summary),"end":samples.last().map(|x|&x.summary),"used":used,"min":min,"recovered":recovered,"authorization":count(Kind::Authorization)?,"quality":count(Kind::Quality)?,"pending":samples.last().map(|s|s.alerts.len())});
        db.execute(
            "INSERT OR IGNORE INTO reports VALUES (?,?)",
            params![d, report.to_string()],
        )?;
    }
    for (table, days) in [("samples", 30), ("events", 90)] {
        db.execute(&format!("DELETE FROM {table} WHERE at<?"), [t - days * DAY])?;
    }
    db.execute("DELETE FROM reports WHERE day<?", [due - 180])?;
    Ok(())
}
pub fn feed(db: &Connection, t: i64) -> rusqlite::Result<Value> {
    maintain(db, t)?;
    let snapshot = latest(db)?;
    let stale = snapshot.as_ref().is_none_or(|x| t - x.at >= 900000);
    let mut q = db.prepare("SELECT id,at,kind,level,n FROM events ORDER BY id DESC LIMIT 200")?;
    let events=q.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"at":r.get::<_,i64>(1)?,"kind":serde_json::from_str::<Kind>(&r.get::<_,String>(2)?).ok(),"level":r.get::<_,i64>(3)?,"count":r.get::<_,i64>(4)?})))?.collect::<Result<Vec<_>,_>>()?;
    let mut q = db.prepare("SELECT data FROM reports ORDER BY day DESC LIMIT 30")?;
    let reports: Vec<Value> = q
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|v| serde_json::from_str(&v.ok()?).ok())
        .collect();
    Ok(json!({"version":1,"stale":stale,"snapshot":snapshot,"events":events,"reports":reports}))
}
