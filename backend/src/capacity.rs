//! 从宿主账号快照提取正常订阅账号的两种剩余额度，不请求上游刷新

use crate::host::{admin, fault, now};
use gateway_plugin_sdk::{PluginFault, client::HostClient};
use serde_json::{Value, json};

fn subscribed(account: &Value) -> bool {
    let plan = account["planType"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    account["enabled"] == true
        && account["provider"] == "openai"
        && account["authenticationKind"] == "oauth"
        && account["status"] == "normal"
        && matches!(
            plan.as_str(),
            "go" | "plus"
                | "pro"
                | "prolite"
                | "promax"
                | "team"
                | "business"
                | "self_serve_business_usage_based"
                | "self_serve_business_prolite"
                | "enterprise"
                | "ent26"
                | "hc"
                | "enterprise_cbp_usage_based"
                | "enterprise_cbp_automation"
                | "edu"
                | "education"
                | "edu_plus"
                | "edu_pro"
                | "sci"
                | "sci_plus"
        )
}

fn remaining(quota: &Value, seconds: u64, timestamp: i64) -> Option<f64> {
    let mut matches = quota["windows"].as_array()?.iter().filter(|w| {
        w["accountWide"] == true
            && w["windowSeconds"] == seconds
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
    if let Some(reset) = w["resetAt"].as_str()
        && chrono::DateTime::parse_from_rfc3339(reset)
            .ok()?
            .timestamp_millis()
            <= timestamp
    {
        return None;
    }
    if w["limitReached"] == true {
        return Some(0.0);
    }
    let used = w["usedPercent"].as_f64()?;
    (0.0..=100.0).contains(&used).then_some(100.0 - used)
}

pub async fn page(host: &HostClient, query: &str) -> Result<Value, PluginFault> {
    let page = query
        .trim_start_matches('?')
        .strip_prefix("page=")
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|p| (1..=10000).contains(p))
        .ok_or_else(|| fault("额度分页参数无效"))?;
    let data = admin(
        host,
        "GET",
        &format!("/api/admin/accounts?provider=openai&status=normal&page={page}&pageSize=50"),
        None,
    )
    .await?;
    let items = data["items"]
        .as_array()
        .ok_or_else(|| fault("宿主账号数据无效"))?;
    let total = data["page"]["total"]
        .as_u64()
        .ok_or_else(|| fault("缺少账号总数"))?;
    let offset = u64::from(page - 1) * 50;
    if data["page"]["page"] != page || items.len() as u64 != total.saturating_sub(offset).min(50) {
        return Err(fault("账号分页已变化，请重新读取"));
    }
    let timestamp = now();
    let mut rows = Vec::new();
    for a in items.iter().filter(|a| subscribed(a)) {
        let id = a["id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| fault("账号标识无效"))?;
        rows.push(json!({"id":id,"five":remaining(&a["quota"],18000,timestamp),"week":remaining(&a["quota"],604800,timestamp)}));
    }
    Ok(json!({"rows":rows,"total":total,"more":offset + 50 < total}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_and_plan_are_required() {
        let mut a = json!({"enabled":true,"provider":"openai","authenticationKind":"oauth","status":"normal","planType":" Plus "});
        assert!(subscribed(&a));
        for status in [
            "rate_limited",
            "quota_paused",
            "quota_exhausted",
            "error",
            "unknown",
        ] {
            a["status"] = json!(status);
            assert!(!subscribed(&a));
        }
        a["status"] = json!("normal");
        for plan in ["free", " Free ", "", "unknown", "unrecognized"] {
            a["planType"] = json!(plan);
            assert!(!subscribed(&a));
        }
    }

    #[test]
    fn only_unique_current_account_windows_count() {
        let w = json!({"accountWide":true,"key":"codex:18000s","windowSeconds":18000,"usedPercent":12.5});
        let mut q = json!({"windows":[w,w]});
        assert_eq!(remaining(&q, 18000, 0), None);
        q["windows"][1]["accountWide"] = json!(false);
        assert_eq!(remaining(&q, 18000, 0), Some(87.5));
        assert_eq!(remaining(&q, 604800, 0), None);
        for (key, value) in [
            ("stale", json!(true)),
            ("usedPercent", Value::Null),
            ("usedPercent", json!(-1)),
            ("key", json!("review:18000s")),
            ("resetAt", json!("2020-01-01T00:00:00Z")),
        ] {
            let mut invalid = q.clone();
            invalid["windows"][0][key] = value;
            assert_eq!(remaining(&invalid, 18000, 1800000000000), None);
        }
    }
}
