use super::*;
pub(super) fn day(t: i64) -> i64 {
    (t + 28800000) / DAY
}
pub fn maintain(db: &Connection, t: i64) -> rusqlite::Result<()> {
    db.execute("DELETE FROM sessions WHERE expire<=?", [t])?;
    refresh(db, t)?;
    for (table, days) in [("samples", 30), ("events", 90)] {
        db.execute(&format!("DELETE FROM {table} WHERE at<?"), [t - days * DAY])?;
    }
    db.execute(
        "DELETE FROM reports WHERE day<?",
        [day(t - 9 * 3600000) - 180],
    )?;
    Ok(())
}

fn refresh(db: &Connection, t: i64) -> rusqlite::Result<()> {
    let last: Option<i64> = db.query_row("SELECT max(at) FROM samples", [], |r| r.get(0))?;
    let Some(last) = last else { return Ok(()) };
    if t - last >= 900000
        && !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE at=? AND kind=?)",
            params![
                last + 900000,
                serde_json::to_string(&Kind::Offline).unwrap()
            ],
            |r| r.get::<_, bool>(0),
        )?
    {
        append(
            db,
            &Alert {
                at: last + 900000,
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
        let mut samples = q.query(params![start, start + DAY])?;
        let mut n = 0usize;
        let mut first = None;
        let mut last = None;
        let mut pending = None;
        let mut used = [0.; 2];
        let mut min: [Option<(f64, i64)>; 2] = [None, None];
        let mut recovered = 0;
        while let Some(row) = samples.next()? {
            let raw = row.get_ref(0)?.as_str()?;
            // Preserve availability if an older sample cannot be decoded.
            let Ok(s) = serde_json::from_str::<Snapshot>(raw) else {
                continue;
            };
            n += 1;
            if first.is_none() {
                first = Some(s.summary.clone());
            }
            pending = Some(s.alerts.len());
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
            last = Some(s.summary);
        }
        let count = |k: Kind| {
            db.query_row(
                "SELECT count(*) FROM events WHERE at>=? AND at<? AND kind=? AND level>0",
                params![start, start + DAY, serde_json::to_string(&k).unwrap()],
                |r| r.get::<_, usize>(0),
            )
        };
        let report = json!({"at":start,"count":n,"start":first,"end":last,"used":used,"min":min,"recovered":recovered,"authorization":count(Kind::Authorization)?,"quality":count(Kind::Quality)?,"pending":pending});
        db.execute(
            "INSERT OR IGNORE INTO reports VALUES (?,?)",
            params![d, report.to_string()],
        )?;
    }
    Ok(())
}
pub fn feed(db: &Connection, t: i64) -> rusqlite::Result<Value> {
    page_data(db, t, "/api/v1/feed")
}
fn compare(reports: &mut [Value]) {
    for i in 1..reports.len() {
        let (recent, older) = reports.split_at_mut(i);
        let today = &mut recent[i - 1];
        let prev = &older[0];
        let enough = |r: &Value| r["count"].as_u64().unwrap_or(0) >= 260;
        if !enough(today)
            || !enough(prev)
            || today["at"]
                .as_i64()
                .zip(prev["at"].as_i64())
                .is_none_or(|(t, p)| t.checked_sub(p) != Some(DAY))
        {
            continue;
        }
        let changes = [0usize, 1].map(|k| {
            let before = prev["used"][k].as_f64()?;
            let after = today["used"][k].as_f64()?;
            (before > 0.).then(|| 100. * (after - before) / before)
        });
        today["usedChangePct"] = json!(changes);
    }
}
pub fn page_data(db: &Connection, t: i64, path: &str) -> rusqlite::Result<Value> {
    refresh(db, t)?;
    let (event_limit, report_limit) = match path {
        "/" => (12, 1),
        "/alerts" => (200, 0),
        "/reports" => (1, 30),
        _ => (200, 30),
    };
    let snapshot = latest(db)?;
    let stale = snapshot.as_ref().is_none_or(|x| t - x.at >= 900000);
    let mut q = db.prepare("SELECT id,at,kind,level,n FROM events ORDER BY id DESC LIMIT ?")?;
    let events=q.query_map([event_limit],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"at":r.get::<_,i64>(1)?,"kind":serde_json::from_str::<Kind>(&r.get::<_,String>(2)?).ok(),"level":r.get::<_,i64>(3)?,"count":r.get::<_,i64>(4)?})))?.collect::<Result<Vec<_>,_>>()?;
    let mut q = db.prepare("SELECT data FROM reports ORDER BY day DESC LIMIT ?")?;
    let mut reports: Vec<Value> = q
        .query_map(
            [if report_limit > 0 {
                report_limit + 1
            } else {
                0
            }],
            |r| r.get::<_, String>(0),
        )?
        .filter_map(|v| serde_json::from_str(&v.ok()?).ok())
        .collect();
    compare(&mut reports);
    reports.truncate(report_limit);
    Ok(json!({"version":1,"stale":stale,"snapshot":snapshot,"events":events,"reports":reports}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_change_needs_two_observed_days() {
        let mut data = [
            json!({"at":DAY,"used":[3.,1.],"count":288}),
            json!({"at":0,"used":[2.,0.],"count":259}),
        ];
        compare(&mut data);
        assert!(data[0]["usedChangePct"].is_null());
        data[1]["count"] = json!(260);
        compare(&mut data);
        assert_eq!(data[0]["usedChangePct"], json!([50., null]));
    }
    #[test]
    #[ignore = "local benchmark"]
    fn monitor_load() {
        let app = setup(
            Connection::open_in_memory().unwrap(),
            String::new(),
            String::new(),
        );
        let db = app.db.lock().unwrap();
        let start = 22000 * DAY - 28800000;
        let mut s = Snapshot::default();
        s.summary.coverage = 1.;
        s.summary.balance = [Some(12.), Some(9.)];
        s.alerts = vec![
            Alert {
                at: start,
                kind: Kind::Quality,
                count: 2,
                level: 1
            };
            7
        ];
        let mut stmt = db.prepare("INSERT INTO samples VALUES(?,?)").unwrap();
        for i in 0..8640 {
            s.at = start + i * 300000;
            stmt.execute(params![s.at, serde_json::to_string(&s).unwrap()])
                .unwrap();
        }
        let t = s.at + 1;
        let begin = std::time::Instant::now();
        maintain(&db, t).unwrap();
        let backfill = begin.elapsed();
        let begin = std::time::Instant::now();
        for _ in 0..500 {
            std::hint::black_box(page_data(&db, t, "/").unwrap());
        }
        eprintln!("backfill={backfill:?} reads={:?}", begin.elapsed());
    }

    #[test]
    fn pages_match_full_feed() {
        let app = setup(
            Connection::open_in_memory().unwrap(),
            String::new(),
            String::new(),
        );
        let mut db = app.db.lock().unwrap();
        let t = 22000 * DAY;
        for i in 0..32 {
            let at = t - (31 - i) * DAY;
            let s = Snapshot {
                at,
                alerts: vec![Alert {
                    at,
                    kind: Kind::Quality,
                    count: 1,
                    level: 1,
                }],
                ..Default::default()
            };
            insert(&mut db, s, at).unwrap();
        }
        let full = feed(&db, t).unwrap();
        assert_eq!(full["reports"].as_array().unwrap().len(), 30);
        for (path, events, reports) in [("/", 12, 1), ("/alerts", 94, 0), ("/reports", 1, 30)] {
            let page = page_data(&db, t, path).unwrap();
            assert_eq!(page["events"].as_array().unwrap().len(), events);
            assert_eq!(page["reports"].as_array().unwrap().len(), reports);
            assert_eq!(view::render(&page, path), view::render(&full, path));
        }
    }

    #[test]
    fn late_sample_amends_previous_report() {
        let app = setup(
            Connection::open_in_memory().unwrap(),
            String::new(),
            String::new(),
        );
        let mut db = app.db.lock().unwrap();
        let midnight = 22000 * DAY - 28800000;
        let t = midnight + 9 * 3600000;
        for i in 1..=2 {
            let s = Snapshot {
                at: midnight - 3600000 + i,
                ..Default::default()
            };
            insert(&mut db, s, t).unwrap();
            assert_eq!(feed(&db, t).unwrap()["reports"][0]["count"], i);
        }
    }
}
