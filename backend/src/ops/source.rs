//! 按宿主实例路由采集摘要与账户快照
use super::*;
use crate::capacity::{exclusion, expired, remaining};
use std::collections::BTreeSet;
pub const VIEWS: &str = "/api/admin/plugins/extensions";
pub fn endpoint(views: &Value, page: &str) -> Result<String, PluginFault> {
    let bad = || fault("插件未安装、存在多个实例或需要升级");
    let mut found = views.as_array().ok_or_else(bad)?.iter().filter(|v| {
        v["pages"]
            .as_array()
            .is_some_and(|p| p.iter().any(|x| x["id"] == page))
    });
    let v = found.next().ok_or_else(bad)?;
    if found.next().is_some()
        || !v["routes"].as_array().is_some_and(|x| {
            x.iter()
                .any(|r| r["method"] == "GET" && r["path"] == "api/ops-summary")
        })
    {
        return Err(bad());
    }
    let target = &v["target"];
    let segment = |field: &str| {
        target[field]
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && !matches!(*s, "." | "..")
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
            })
            .ok_or_else(bad)
    };
    Ok(format!(
        "{VIEWS}/{}/{}/{}/api/api",
        segment("instanceId")?,
        segment("artifactSha256")?,
        target["revision"].as_u64().ok_or_else(bad)?
    ))
}
#[derive(Default, Serialize, Deserialize)]
pub struct Metrics {
    cpu: Option<f64>,
    rss: Option<u64>,
}
pub async fn summary(
    h: &HostClient,
    views: &Value,
    page: &str,
) -> Result<(BTreeMap<String, Value>, Metrics), PluginFault> {
    let base = endpoint(views, page)?;
    let mut metrics = Metrics::default();
    let mut map = BTreeMap::new();
    let mut count = None;
    loop {
        let path = format!("{base}/ops-summary?offset={}", map.len());
        let data = admin(h, "GET", &path, None).await?;
        let bad = || fault("插件摘要分页异常");
        let total = data["total"].as_u64().ok_or_else(bad)? as usize;
        if total > 10000 || data["version"] != 1 || count.replace(total).is_some_and(|n| n != total)
        {
            return Err(bad());
        }
        if map.is_empty() {
            metrics = serde_json::from_value(data["metrics"].clone()).unwrap_or_default();
        }
        let items = data["items"].as_array().ok_or_else(bad)?;
        for item in items {
            let id = item["id"].as_str().ok_or_else(bad)?;
            if map.insert(id.to_owned(), item.clone()).is_some() {
                return Err(bad());
            }
        }
        if map.len() == total {
            return Ok((map, metrics));
        }
        if items.is_empty() || map.len() > total {
            return Err(bad());
        }
    }
}
pub(super) fn timestamp_str(s: Option<&str>) -> Option<i64> {
    Some(chrono::DateTime::parse_from_rfc3339(s?).ok()?.timestamp_millis())
}
pub(super) fn timestamp(v: &Value) -> Option<i64> {
    timestamp_str(v.as_str())
}
pub fn read(a: &Value, at: i64) -> Row {
    let q = &a["quota"];
    let raw = [18000, 604800].map(|s| remaining(q, s, at).map(|x| x / 100.));
    let reset = [18000, 604800].map(|s| {
        remaining(q, s, at)?;
        let w = q["windows"].as_array()?.iter().find(|w| {
            w["accountWide"] == true
                && w["windowSeconds"] == s
                && w["key"].as_str().is_some_and(|x| {
                    x.split(':')
                        .next()
                        .is_some_and(|p| p.eq_ignore_ascii_case("codex"))
                })
        })?;
        timestamp(&w["resetAt"]).filter(|t| *t > at)
    });
    let expired_five = raw[0].is_none() && raw[1].is_some() && expired(q, 18000, at);
    let reason = exclusion(a).map(str::to_owned);
    let plan = cost::normalize_plan(a["planType"].as_str());
    let cost_info = cost::extract(a, reason.is_some(), raw, reset, at);
    Row {
        id: a["id"].as_str().unwrap_or_default().to_owned(),
        status: a["status"].as_str().unwrap_or("unknown").to_owned(),
        reason,
        raw,
        reset,
        expired_five,
        expires: timestamp(&a["subscription"]["expiresAt"]),
        observed: timestamp(&q["refreshedAt"]),
        plan,
        cost: cost_info,
        groups: a["groups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["name"].as_str().map(str::to_owned))
            .collect(),
        ..Row::default()
    }
}
pub async fn accounts(h: &HostClient, at: i64) -> Result<Vec<Row>, PluginFault> {
    let mut rows = Vec::new();
    let mut ids = BTreeSet::new();
    let mut count = None;
    for page in 1..=200 {
        let data = admin(
            h,
            "GET",
            &format!("/api/admin/accounts?page={page}&pageSize=50"),
            None,
        )
        .await?;
        let bad = || fault("账号分页变化，等待重新采集");
        let total = data["page"]["total"].as_u64().ok_or_else(bad)? as usize;
        let items = data["items"].as_array().ok_or_else(bad)?;
        if data["page"]["page"] != page
            || count.replace(total).is_some_and(|v| v != total)
            || items.len() != total.saturating_sub(ids.len()).min(50)
        {
            return Err(bad());
        }
        for a in items {
            let id = a["id"].as_str().filter(|v| !v.is_empty()).ok_or_else(bad)?;
            if !ids.insert(id.to_owned()) {
                return Err(bad());
            }
            if !crate::model::is_free(a["planType"].as_str()) {
                rows.push(read(a, at));
            }
        }
        if ids.len() == total {
            return Ok(rows);
        }
    }
    Err(fault("账号超出采集上限"))
}
