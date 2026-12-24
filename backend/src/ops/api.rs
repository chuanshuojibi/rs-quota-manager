//! 运维页面只读接口和单账号操作
use super::*;
use gateway_plugin_sdk::{call::management::ManagementRequest, client::TypedCall};
use std::sync::{Arc, Mutex};
const EXPIRIES: &str = "ops/ops/subscription-dates";
const PAGE_SIZE: usize = 100;

// One SDK process serves one instance. Keep only one in-progress read, and
// never consult the page cache for actions, detail requests or maintenance.
struct Pages {
    revision: (u64, i64, usize, usize),
    rows: Arc<Vec<Row>>,
}
static PAGES: Mutex<Option<Pages>> = Mutex::new(None);
pub(super) fn clear_pages() {
    *PAGES.lock().unwrap() = None;
}
async fn page_rows(
    h: &HostClient,
    s: &State,
    version: Option<u64>,
    offset: usize,
) -> Result<Arc<Vec<Row>>, PluginFault> {
    let Some(v) = version else {
        return store::current(h, s).await.map(Arc::new);
    };
    let revision = (v, s.snap.at, s.slot, s.parts);
    let end = offset.saturating_add(PAGE_SIZE);
    {
        let mut cache = PAGES.lock().unwrap();
        if let Some(pages) = cache.as_ref().filter(|p| p.revision == revision) {
            let rows = Arc::clone(&pages.rows);
            if end >= rows.len() {
                *cache = None;
            }
            return Ok(rows);
        }
    }
    let mut rows = store::current(h, s).await?;
    let (dates, _) = load::<BTreeMap<String, i64>>(h, EXPIRIES).await?;
    for row in &mut rows {
        if let Some(at) = dates.get(&row.id) {
            row.expires = Some(*at);
        }
    }
    let rows = Arc::new(rows);
    if rows.len() > end && rows.len() <= 2000 {
        *PAGES.lock().unwrap() = Some(Pages {
            revision,
            rows: Arc::clone(&rows),
        });
    }
    Ok(rows)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Action {
    account_id: String,
    kind: String,
    confirmed: bool,
    request_id: String,
}
pub async fn request(call: &TypedCall<ManagementRequest>) -> Result<Value, PluginFault> {
    let h = &call.host;
    let path = call.request.path.as_str();
    let bad = || fault("无效运维请求");
    let params: BTreeMap<_, _> =
        url::form_urlencoded::parse(call.request.query.trim_start_matches('?').as_bytes())
            .into_owned()
            .collect();
    let (s, version) = load::<State>(h, STATE).await?;
    if path == "api/ops/settings" {
        let (cfg, ver) = load::<Settings>(h, CFG).await?;
        if call.request.method == "GET" {
            return Ok(json!({"value":cfg,"version":ver,"configured":s.configured}));
        }
        let body: Value = serde_json::from_slice(&call.payload).map_err(|_| bad())?;
        let cfg: Settings = serde_json::from_value(body["value"].clone()).map_err(|_| bad())?;
        if body["version"] != json!(ver)
            || cfg.critical <= 0.
            || cfg.critical >= cfg.low
            || cfg.forecast <= 0.
            || cfg.burst == 0
            || !(0.5..=1.).contains(&cfg.coverage)
        {
            return Err(fault("检查阈值或刷新设置版本"));
        }
        if cfg.enabled && !s.configured {
            return Err(fault("请先在宿主配置监控地址和独立写入密钥"));
        }
        let version = save(h, CFG, &cfg, ver).await?;
        return Ok(json!({"value":cfg,"version":version,"configured":s.configured}));
    }
    if path == "api/ops/expiry" && call.request.method == "POST" {
        let body: Value = serde_json::from_slice(&call.payload).map_err(|_| bad())?;
        let id = body["accountId"]
            .as_str()
            .filter(|v| !v.is_empty() && v.len() <= 128)
            .ok_or_else(bad)?;
        let rows = store::current(h, &s).await?;
        if now() - s.snap.at > 3 * STEP || !rows.iter().any(|r| r.id == id && r.reason.is_none()) {
            return Err(bad());
        }
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("accountId", id)
            .finish();
        let response = admin(
            h,
            "GET",
            &format!("/api/admin/accounts/personal-info?{query}"),
            None,
        )
        .await?;
        let expires = source::timestamp(&response["subscription"]["expiresAt"])
            .ok_or_else(|| fault("宿主未返回订阅到期日，保留原记录"))?;
        let (mut dates, ver) = load::<BTreeMap<String, i64>>(h, EXPIRIES).await?;
        let ids: std::collections::BTreeSet<_> = rows.iter().map(|r| r.id.as_str()).collect();
        dates.retain(|k, _| ids.contains(k.as_str()));
        dates.insert(id.to_string(), expires);
        if serde_json::to_vec(&dates).map_err(|_| bad())?.len() > 250000 {
            return Err(fault("到期记录已达到存储上限"));
        }
        save(h, EXPIRIES, &dates, ver).await?;
        clear_pages();
        return Ok(json!({"expires":expires}));
    }
    if path == "api/ops/action" && call.request.method == "POST" {
        let a: Action = serde_json::from_slice(&call.payload).map_err(|_| bad())?;
        return action(h, &s, a).await;
    }
    if call.request.method != "GET" || !call.payload.is_empty() {
        return Err(bad());
    }
    let at = s.snap.at;
    let offset = params
        .get("offset")
        .map_or(Ok(0), |x| x.parse::<usize>())
        .map_err(|_| bad())?;
    if params.get("at").is_some_and(|x| x != &at.to_string()) {
        return Err(fault("快照已更新，请刷新"));
    }
    match path {
        "api/ops/overview" => Ok(
            json!({"version":1,"failedAt":s.failed_at,"at":at,"summary":s.snap.summary,"alerts":s.snap.alerts,"ok":s.ok,"errors":s.errors,"compact":s.compact,"insights":s.insights,"costSummary":s.cost_summary,"synced":s.synced,"retry":s.retry,"attempt":s.attempt}),
        ),
        "api/ops/forecast" => Ok(
            json!({"at":at,"forecast":s.forecast,"history":store::samples(h,at,1).await?.into_iter().filter(|p|p.at>=at-DAY && p.at<=at && p.coverage>0.).collect::<Vec<_>>()}),
        ),
        "api/ops/daily" => {
            let start = params
                .get("start")
                .and_then(|s| s.parse::<i64>().ok())
                .ok_or_else(bad)?;
            let count = params
                .get("count")
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|v| (1..=31).contains(v))
                .ok_or_else(bad)?;
            let today = day(now());
            if !(today - 210..=today).contains(&start) {
                return Err(bad());
            }
            let mut items = Vec::new();
            for d in start.max(today - 179)..(start + count).min(today + 1) {
                let (v, _) = load::<Value>(h, &format!("ops/ops/daily/{}", d % 180)).await?;
                if v["day"] != d {
                    continue;
                }
                let Some(samples) = v["samples"].as_u64().filter(|v| *v > 0) else {
                    continue;
                };
                let Ok(usage) = serde_json::from_value::<[f64; 2]>(v["usage"].clone()) else {
                    continue;
                };
                let valid = v["observations"].as_u64().map_or(samples > 1, |n| n > 0);
                items.push(json!({"day":d,"samples":samples,"usage":valid.then_some(usage),"at":v["at"].as_i64()}));
            }
            Ok(json!({"items":items}))
        }
        "api/ops/events" => {
            let d = day(now()) - offset.min(89) as i64;
            Ok(
                json!({"day":d,"items":store::log(h,d).await?.into_iter().rev().collect::<Vec<_>>()}),
            )
        }
        "api/ops/accounts" | "api/ops/calendar" => {
            let rows = page_rows(h, &s, version, offset).await?;
            let page = rows.iter().skip(offset).take(PAGE_SIZE);
            let items = if path.ends_with("calendar") {
                page.map(|r| json!({"id":r.id,"reset":r.reset,"raw":r.raw,"reason":r.reason}))
                    .collect::<Vec<_>>()
            } else {
                page.map(|r| json!(r)).collect()
            };
            Ok(json!({"at":at,"items":items,"total":rows.len()}))
        }
        "api/ops/account" => {
            let id = params.get("id").ok_or_else(bad)?;
            let row = store::current(h, &s)
                .await?
                .into_iter()
                .find(|r| &r.id == id)
                .ok_or_else(bad)?;
            let mut events = vec![];
            for d in (day(now()) - 6..=day(now())).rev() {
                events.extend(
                    store::log(h, d)
                        .await?
                        .into_iter()
                        .rev()
                        .filter(|e| e["id"] == *id),
                );
            }
            Ok(json!({"row":row,"events":events}))
        }
        _ => Err(bad()),
    }
}
async fn action(h: &HostClient, s: &State, a: Action) -> Result<Value, PluginFault> {
    let id = &a.account_id;
    let bad = || fault("未确认、数据过期或账号不支持此操作");
    if uuid::Uuid::parse_str(&a.request_id).is_err()
        || s.failed_at > 0
        || !a.confirmed
        || now() - s.snap.at > STEP * 3
        || id.is_empty()
        || id.len() > 128
    {
        return Err(bad());
    }
    let row = store::current(h, s)
        .await?
        .into_iter()
        .find(|r| r.id == *id)
        .ok_or_else(bad)?;
    if row.auth["busy"] == true || row.quality["busy"] == true {
        return Err(fault("已有任务进行中"));
    }
    let account = crate::engine::detail(h, id).await?;
    crate::engine::require_non_free(&account)?;
    if account.provider_id != "openai" || account.authentication_kind != "oauth" {
        return Err(bad());
    }
    let (name, label) = match a.kind.as_str() {
        "refresh" if account.enabled => ("", "刷新额度"),
        "quality"
            if account.enabled
                && row.reason.is_none()
                && row.effective().iter().all(|v| v.is_some_and(|n| n > 0.)) =>
        {
            ("modeltrace-health", "提交复检")
        }
        "auth" => ("reauth-manager", "转交授权确认"),
        _ => return Err(bad()),
    };
    let key = format!("ops/ops/action/{id}");
    let (prev, version) = load::<Value>(h, &key).await?;
    if prev["ref"] == a.request_id || now() - prev["at"].as_i64().unwrap_or(0) < 30000 {
        return Err(fault("已提交，请等待结果"));
    }
    let mut audit = json!({"at":now(),"id":id,"ref":a.request_id.to_string(),"label":label});
    save(h, &key, &audit, version).await?;
    let perform = async {
        if name.is_empty() {
            return crate::management::refresh(h, id)
                .await
                .map(|_| json!({"ok":true}));
        }
        let views = admin(h, "GET", source::VIEWS, None).await?;
        let base = source::endpoint(&views, name)?;
        let (latest, _) = source::summary(h, &views, name).await?;
        if latest.get(id).is_some_and(|x| x["busy"] == true) {
            return Err(fault("目标插件已有任务"));
        }
        if a.kind == "auth" {
            admin(
                h,
                "POST",
                &format!("{base}/ops-focus"),
                Some(json!({"id":id})),
            )
            .await?;
            return Ok(json!({"focus":true}));
        }
        let current = source::accounts(h, now())
            .await?
            .into_iter()
            .find(|x| x.id == *id)
            .ok_or_else(bad)?;
        if current.status != "normal"
            || current.reason.is_some()
            || !current
                .effective()
                .iter()
                .all(|x| x.is_some_and(|v| v > 0.))
        {
            return Err(bad());
        }
        let data = admin(
            h,
            "POST",
            &format!("{base}/submit"),
            Some(json!({"accountIds":[id],"requestId":a.request_id.to_string()})),
        )
        .await?;
        if data["submitted"].as_array().is_none_or(Vec::is_empty) {
            return Err(fault("未提交检测任务"));
        }
        Ok(json!({"ok":true}))
    };
    let result = perform.await;
    audit["label"] = json!(format!(
        "{} · {}",
        label,
        if result.is_ok() {
            "成功"
        } else {
            "未确认成功"
        }
    ));
    if store::record(h, now(), &[audit]).await.is_err() {
        return Err(fault(
            "操作已尝试，但记录失败。请先核对目标插件中的任务结果",
        ));
    }
    result
}
