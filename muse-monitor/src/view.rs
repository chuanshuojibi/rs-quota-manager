use super::*;
pub const LOGIN: &str = r#"<!doctype html><html lang="zh"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Muse · 只读登录</title><body style="font:16px system-ui;background:#f1f6fa;color:#203347"><form method="post" action="/login" style="background:white;border-radius:18px;margin:15vh auto;padding:32px;max-width:320px"><h2>中转站运行监控</h2><label>只读口令<input style="width:100%;margin:16px 0;padding:12px;box-sizing:border-box" type="password" name="password" required autocomplete="current-password"></label><button style="border:0;background:#08795c;color:white;padding:12px 24px;border-radius:8px">登录</button></form></body></html>"#;
fn time(t: &Value) -> String {
    t.as_i64()
        .and_then(|t| t.checked_add(28800000))
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or("未知".into())
}
fn val(x: &Value) -> String {
    if let Some(n) = x.as_i64() {
        n.to_string()
    } else if let Some(n) = x.as_f64() {
        format!("{n:.2}")
    } else {
        "未知".into()
    }
}
fn item(e: &Value) -> String {
    let kind = match e["kind"].as_str() {
        Some("capacity") => "可用额度不足",
        Some("risk") => "容量预警",
        Some("quality") => "确认降智",
        Some("authorization") => "授权异常",
        Some("source") => "插件数据异常",
        Some("coverage") => "快照缺失",
        _ => "数据失联",
    };
    let level = match e["level"].as_u64() {
        Some(0) => "已恢复",
        Some(1) => "提示",
        Some(2) => "警告",
        _ => "严重",
    };
    format!(
        "<li>{} {} · <b>{level} · {kind}</b> · 数量 {}</li>",
        e["id"]
            .as_i64()
            .map(|i| format!("#{i}"))
            .unwrap_or_default(),
        time(&e["at"]),
        val(&e["count"])
    )
}
pub fn render(v: &Value, path: &str) -> String {
    let s = &v["snapshot"];
    let q = &s["summary"];
    let events = v["events"].as_array().unwrap();
    let status = if v["stale"] == true {
        "数据失联 · 以下为历史数据"
    } else if s["alerts"][0].is_object() {
        "存在告警"
    } else {
        "正常"
    };
    let mut html = format!(
        r#"<!doctype html><html lang="zh"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>中转站运行监控</title><style>body{{font:15px/1.75 system-ui;background:#f1f5f9;color:#243953;max-width:960px;margin:4vh auto;padding:16px}}section{{background:white;padding:18px 24px;border-radius:16px;margin:16px 0}}a,button{{color:#007658;background:none;border:0;font:inherit;margin-right:12px;cursor:pointer}}h2{{font-size:17px;margin:0 0 12px}}li{{margin:6px 0}}form{{float:right}}strong{{font-size:22px}}@media(prefers-color-scheme:dark){{body{{background:#151922;color:#d9e4ee}}section{{background:#222b37}}a,button{{color:#83dfbb}}}}</style><form method="post" action="/logout"><button>退出</button></form><nav><a href="/">总览</a><a href="/alerts">告警</a><a href="/reports">日报</a></nav><h1>中转站运行监控</h1><strong>{status}</strong><p>更新于 {} 北京时间 · 最新事件 #{}</p>"#,
        time(&s["at"]),
        events.first().map_or(0, |v| v["id"].as_i64().unwrap_or(0))
    );
    if path == "/" && q.is_object() {
        let alerts = s["alerts"].as_array().unwrap();
        html.push_str(&format!(
            "<section><h2>待关注 · {}</h2><ul>{}</ul></section>",
            alerts.len(),
            alerts.iter().map(item).collect::<String>()
        ));
        html.push_str("<section><h2>运行概况</h2>");
        for (label, k) in [
            ("有效订阅", "eligible"),
            ("当前可用", "ready"),
            ("周限耗尽", "exhausted"),
            ("授权异常", "auth"),
            ("确认降智", "degraded"),
            ("缺失", "missing"),
        ] {
            html.push_str(&format!("{label} <b>{}</b>　", val(&q[k])));
        }
        for (label, k) in [
            ("剩余", "balance"),
            ("质量调整后", "adjusted"),
            ("预计最低", "minimum"),
            ("本次采样消耗", "used"),
        ] {
            html.push_str(&format!(
                "<p>{label}　5h <b>{}</b>　周限 <b>{}</b></p>",
                val(&q[k][0]),
                val(&q[k][1])
            ));
        }
        let r = &q["recovery"];
        let source = |i: usize| {
            if q["sources"][i] == true {
                "正常"
            } else {
                "异常"
            }
        };
        html.push_str(&format!("未来 1 / 6 / 24 小时有窗口恢复的账号数　{} / {} / {}<p>预计风险时间　{}　授权数据 {}　检测数据 {}</p></section>",val(&r[0]),val(&r[1]),val(&r[2]),time(&q["risk"]),source(0),source(1)));
    }
    if path != "/reports" {
        html.push_str("<section><h2>告警与恢复</h2><ol>");
        for e in events.iter().take(if path == "/" { 12 } else { 200 }) {
            html.push_str(&item(e))
        }
        html.push_str("</ol></section>");
    }
    if path != "/alerts" {
        html.push_str("<h2>每日运维报告 · 北京时间 09:00</h2>");
        for r in v["reports"]
            .as_array()
            .unwrap()
            .iter()
            .take(if path == "/" { 1 } else { 30 })
        {
            html.push_str(&format!("<section><h2>{}</h2>采样 {} / 288 次 · 有效订阅 {} → {} · 可用 {} → {}<p>授权告警 {} · 质量告警 {} · 恢复 {} · 待处理 {}</p>",time(&r["at"]),val(&r["count"]),val(&r["start"]["eligible"]),val(&r["end"]["eligible"]),val(&r["start"]["ready"]),val(&r["end"]["ready"]),val(&r["authorization"]),val(&r["quality"]),val(&r["recovered"]),val(&r["pending"])));
            if r["usedChangePct"].is_null() {
                html.push_str("<small>暂无前日对比 · 需要连续两天每天至少 260 次采样</small>");
            }
            for (k, name) in ["5h", "周限"].iter().enumerate() {
                let change = r["usedChangePct"][k]
                    .as_f64()
                    .map(|v| format!(" · 较前日 {v:+.1}%"))
                    .unwrap_or_default();
                html.push_str(&format!(
                    "<p>{name} 消耗 {}{change} · 最低 {} ({}) · 期末 {} · 预计最低 {}</p>",
                    val(&r["used"][k]),
                    val(&r["min"][k][0]),
                    time(&r["min"][k][1]),
                    val(&r["end"]["balance"][k]),
                    val(&r["end"]["minimum"][k])
                ));
            }
            html.push_str("</section>");
        }
    }
    html
}
