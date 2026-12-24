//! 后台增量采样与可选监控同步
mod alerts;
mod api;
mod cost;
mod forecast;
mod source;
mod store;
mod wire;
use crate::host::{admin, fault, load, now, save};
pub use api::request;
use forecast::*;
use gateway_plugin_sdk::{PluginFault, client::HostClient};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use wire::*;
const STATE: &str = "ops/ops/status";
const CFG: &str = "ops/ops/config";
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    enabled: bool,
    critical: f64,
    low: f64,
    forecast: f64,
    burst: usize,
    coverage: f64,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            critical: 1.,
            low: 3.,
            forecast: 2.,
            burst: 3,
            coverage: 0.9,
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    insights: Value,
    #[serde(default)]
    cost_summary: Value,
    snap: Snapshot,
    forecast: Forecast,
    slot: usize,
    weight_parts: usize,
    parts: usize,
    compact: bool,
    ok: [i64; 2],
    fail: [u32; 2],
    clear: BTreeMap<Kind, bool>,
    recent: Vec<i64>,
    synced: i64,
    retry: i64,
    attempt: u32,
    configured: bool,
    #[serde(default)]
    failed_at: i64,
    errors: [String; 2],
}
async fn send(h: &HostClient, cfg: &Value, snapshot: &Snapshot) -> Result<(), PluginFault> {
    use gateway_plugin_sdk::call::host::HttpRequest;
    let bad = || fault("监控服务同步失败");
    let url = url::Url::parse(cfg["monitorUrl"].as_str().ok_or_else(bad)?).map_err(|_| bad())?;
    if url.scheme() != "https"
        || url.password().is_some()
        || !url.username().is_empty()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(bad());
    }
    let token = cfg["monitorToken"]
        .as_str()
        .filter(|x| x.len() >= 32)
        .ok_or_else(bad)?;
    let req = HttpRequest {
        method: "POST".into(),
        url: url
            .join("/api/v1/snapshots")
            .map_err(|_| bad())?
            .to_string(),
        headers: vec![
            ("content-type".into(), b"application/json".to_vec()),
            (
                "authorization".into(),
                format!("Bearer {token}").into_bytes(),
            ),
        ],
    };
    let mut res = h
        .http(req, serde_json::to_vec(snapshot).map_err(|_| bad())?)
        .await?;
    res.body.close().await?;
    if !(200..300).contains(&res.status) {
        return Err(bad());
    }
    Ok(())
}
async fn collect(
    h: &HostClient,
    s: &mut State,
    cfg: &Settings,
    at: i64,
) -> Result<(), PluginFault> {
    let started = std::time::Instant::now();
    let old = store::current(h, s).await?;
    let index: BTreeMap<_, _> = old.iter().map(|r| (&r.id, r)).collect();
    let mut rows = source::accounts(h, at).await?;
    let views = admin(h, "GET", source::VIEWS, None)
        .await
        .unwrap_or_default();
    let mut resources = [crate::metrics::sample(), Value::Null, Value::Null];
    let mut sources = [false; 2];
    for (k, page) in ["reauth-manager", "modeltrace-health"]
        .into_iter()
        .enumerate()
    {
        match tokio::time::timeout(
            std::time::Duration::from_secs(6),
            source::summary(h, &views, page),
        )
        .await
        {
            Ok(Ok((mut map, metrics))) => {
                resources[k + 1] = json!(metrics);
                sources[k] = true;
                s.ok[k] = at;
                s.errors[k].clear();
                for r in &mut rows {
                    let item = map.remove(&r.id).unwrap_or_default();
                    if k == 0 {
                        r.auth = item
                    } else {
                        r.quality = item
                    }
                }
            }
            _ => s.errors[k] = "不可用，请检查是否安装、版本和实例数量".into(),
        }
    }
    let elapsed = at - s.snap.at;
    let mut events = vec![];
    let mut recovered = 0;
    let mut weights: BTreeMap<String, Vec<[f64; 2]>> =
        store::blob(h, &format!("ops/ops/weights/{}", s.slot), s.weight_parts).await?;
    if elapsed > 3 * STEP {
        s.clear.clear();
        weights.clear()
    }
    let mut next = BTreeMap::new();
    let (inventory, _) = load::<Value>(h, "ops/ops/inventory").await?;
    for r in &mut rows {
        let prior = index.get(&r.id);
        r.cards = inventory[&r.id].as_u64();
        if let Some(prev) = prior {
            r.diff(prev, elapsed);
            for label in alerts::differences(prev, r) {
                if label == "授权异常" {
                    s.recent.push(at)
                }
                if label.ends_with("恢复") {
                    recovered += 1
                }
                events.push(json!({"at":at,"id":r.id,"label":label}));
            }
        }
        let mut usage = weights.remove(&r.id).unwrap_or_default();
        usage.push(r.usage);
        if usage.len() > 72 {
            usage.drain(..usage.len() - 72);
        }
        r.weights = [0, 1].map(|i| usage.iter().map(|x| x[i]).sum());
        next.insert(r.id.clone(), usage);
    }
    s.recent.retain(|t| at - *t <= 600000);
    s.snap.at = at;
    s.snap.summary = alerts::summary(&rows, sources, at);
    let sum = &mut s.snap.summary;
    sum.recovered = recovered;
    let mut points = store::samples(h, at, 14).await?;
    points.retain(|p| p.at < at);
    points.push(Point {
        at,
        balance: sum.balance.map(|v| v.unwrap_or_default()),
        used: sum.used,
        coverage: sum.coverage,
        predicted: None,
        actual: if sources[1] && sum.coverage == 1. && sum.eligible > 0 {
            sum.adjusted[0].zip(sum.adjusted[1]).map(|(a, b)| [a, b])
        } else {
            None
        },
        elapsed: if elapsed <= 3 * STEP { elapsed } else { 0 },
    });
    s.forecast = predict(&rows, &points, cfg);
    if let Some(last) = points.last_mut()
        && last.actual.is_some()
    {
        last.predicted = s
            .forecast
            .points
            .get(4)
            .filter(|p| p.at == at + H)
            .map(|p| p.balance);
    }
    s.insights = json!({"resources":resources,"windows":statistics(&points,at)});
    let (mut cost_samples, cost_ver) = load::<Vec<cost::FullWeekSample>>(h, cost::SAMPLES_KEY).await?;
    if cost::update_samples(&mut cost_samples, &rows, at) {
        save(h, cost::SAMPLES_KEY, &cost_samples, cost_ver).await?;
    }
    s.cost_summary = cost::summarize(&rows, &cost_samples, sources[1], at);
    sum.minimum = s.forecast.points.first().map(|_| s.forecast.minimum);
    sum.risk = s.forecast.risk;
    alerts::transition(s, cfg, s.recent.len());
    store::record(h, at, &events).await?;
    store::archive(h, s, &rows, &points).await?;
    s.weight_parts = store::write_blob(
        h,
        &format!("ops/ops/weights/{}", s.slot),
        store::pack(&next)?,
    )
    .await?;
    s.insights["ms"] = json!(started.elapsed().as_millis());
    Ok(())
}
pub async fn note_failure(h: &HostClient) -> Result<(), PluginFault> {
    let (mut state, ver) = load::<State>(h, STATE).await?;
    state.clear.clear();
    state.failed_at = now();
    save(h, STATE, &state, ver).await?;
    Ok(())
}
pub async fn tick(h: &HostClient, config: &Value) -> Result<(), PluginFault> {
    let (mut s, ver) = load::<State>(h, STATE).await?;
    let at = now();
    let due = at - s.snap.at >= STEP;
    let (cfg, _) = load::<Settings>(h, CFG).await?;
    s.configured = config["monitorToken"]
        .as_str()
        .is_some_and(|t| t.len() >= 32)
        && config["monitorUrl"]
            .as_str()
            .is_some_and(|u| u.starts_with("https://"));
    let mut version = ver;
    if due {
        api::clear_pages();
        collect(h, &mut s, &cfg, at).await?;
        s.failed_at = 0;
        version = Some(save(h, STATE, &s, ver).await?);
    }
    if cfg.enabled
        && s.configured
        && at >= s.retry
        && s.snap.at > s.synced
        && load::<Settings>(h, CFG).await?.0.enabled
    {
        let result =
            tokio::time::timeout(std::time::Duration::from_secs(5), send(h, config, &s.snap)).await;
        if matches!(result, Ok(Ok(()))) {
            s.synced = s.snap.at;
            s.attempt = 0;
            s.retry = 0;
            s.snap.changes.clear();
        } else {
            s.attempt = (s.attempt + 1).min(6);
            s.retry = at + 15000 * (1 << s.attempt);
        }
        save(h, STATE, &s, version).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
