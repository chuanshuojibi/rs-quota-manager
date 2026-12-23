//! 按北京时间滚动分片存储运维记录
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use std::io::{Read, Write};

pub fn pack<T: Serialize>(data: &T) -> Result<String, PluginFault> {
    let bad = || fault("运维数据压缩失败");
    let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
    z.write_all(&serde_json::to_vec(data).map_err(|_| bad())?)
        .map_err(|_| bad())?;
    Ok(STANDARD.encode(z.finish().map_err(|_| bad())?))
}
fn unpack<T: serde::de::DeserializeOwned>(data: &str) -> Result<T, PluginFault> {
    let bad = || fault("历史快照格式无效");
    let bytes = STANDARD.decode(data).map_err(|_| bad())?;
    serde_json::from_reader(std::io::BufReader::new(
        ZlibDecoder::new(&bytes[..]).take(32 * 1024 * 1024),
    ))
    .map_err(|_| bad())
}
pub async fn put<T: Serialize>(h: &HostClient, key: &str, v: &T) -> Result<(), PluginFault> {
    let (_, ver) = load::<Value>(h, key).await?;
    save(h, key, v, ver).await?;
    Ok(())
}
pub async fn write_blob(h: &HostClient, key: &str, data: String) -> Result<usize, PluginFault> {
    let mut parts = 0;
    for (i, chunk) in data.as_bytes().chunks(230000).enumerate() {
        put(
            h,
            &format!("{key}/{i}"),
            &json!({"z":std::str::from_utf8(chunk).unwrap()}),
        )
        .await?;
        parts += 1;
    }
    Ok(parts)
}
pub async fn blob<T: serde::de::DeserializeOwned + Default>(
    h: &HostClient,
    key: &str,
    parts: usize,
) -> Result<T, PluginFault> {
    if parts == 0 {
        return Ok(T::default());
    }
    let mut data = String::new();
    for i in 0..parts {
        let (v, _) = load::<Value>(h, &format!("{key}/{i}")).await?;
        data.push_str(v["z"].as_str().ok_or_else(|| fault("快照不完整"))?);
    }
    unpack(&data)
}
pub async fn current(h: &HostClient, s: &State) -> Result<Vec<Row>, PluginFault> {
    blob(h, &format!("ops/ops/rows/{}", s.slot), s.parts).await
}
pub async fn samples(h: &HostClient, at: i64, days: i64) -> Result<Vec<Point>, PluginFault> {
    let mut out = Vec::new();
    for d in day(at) - days..=day(at) {
        let (v, _) = load::<Bucket>(h, &format!("ops/ops/day/{}", d % 30)).await?;
        if v.day == d {
            out.extend(v.points)
        }
    }
    Ok(out)
}
#[derive(Default, Serialize, Deserialize)]
struct Bucket {
    day: i64,
    points: Vec<Point>,
}
pub async fn archive(
    h: &HostClient,
    s: &mut State,
    rows: &[Row],
    points: &[Point],
) -> Result<(), PluginFault> {
    let at = s.snap.at;
    let d = day(at);
    s.slot = 1 - s.slot;
    s.parts = write_blob(h, &format!("ops/ops/rows/{}", s.slot), pack(&rows)?).await?;
    let today: Vec<_> = points.iter().filter(|p| day(p.at) == d).cloned().collect();
    let mut hours = vec![];
    for k in 0..24 {
        let window: Vec<_> = today.iter().filter(|p| (p.at / H + 8) % 24 == k).collect();
        if !window.is_empty() {
            hours.push(json!({"hour":k,"used":([0,1]).map(|i|window.iter().map(|p|p.used[i]).sum::<f64>()),"min":([0,1]).map(|i|window.iter().map(|p|p.balance[i]).fold(f64::MAX,f64::min))}));
        }
    }
    put(
        h,
        &format!("ops/ops/hour/{}", d % 90),
        &json!({"day":d,"hours":hours}),
    )
    .await?;
    put(h,&format!("ops/ops/daily/{}",d%180),&json!({"day":d,"latest":s.snap.summary,"at":at,"observations":today.iter().filter(|p|p.elapsed>0 && p.coverage>0.).count(),"samples":today.len(),"usage":([0,1]).map(|i|today.iter().map(|p|p.used[i]).sum::<f64>())})).await?;
    put(
        h,
        &format!("ops/ops/day/{}", d % 30),
        &Bucket {
            day: d,
            points: today,
        },
    )
    .await?;
    // 7 个循环分区，每个分区至多 288 个时段。容量不足时先降低历史明细精度。
    let slot = (at + 8 * H) % DAY / STEP;
    let key = format!("ops/history{}/{}", d % 7, slot);
    let mut z = pack(&(
        at,
        rows.iter()
            .map(|r| (&r.id, r.raw, r.reset, &r.reason, r.degraded()))
            .collect::<Vec<_>>(),
    ))?;
    if z.len() > 55000 {
        z = pack(&(
            at,
            rows.iter()
                .map(|r| (&r.id, r.raw.map(|v| v.map(|x| (x * 10000.).round() as u16))))
                .collect::<Vec<_>>(),
        ))?;
    }
    s.compact = z.len() > 55000;
    if !s.compact {
        put(h, &key, &json!({"z":z})).await?;
    }
    Ok(())
}
pub async fn record(h: &HostClient, at: i64, events: &[Value]) -> Result<(), PluginFault> {
    if events.is_empty() {
        return Ok(());
    }
    let d = day(at);
    let key = format!("ops/ops/log/{}", d % 90);
    for _ in 0..3 {
        let (mut v, ver) = load::<Value>(h, &key).await?;
        if v["day"] != d {
            v = json!({"day":d,"events":[]});
        }
        let list = v["events"]
            .as_array_mut()
            .ok_or_else(|| fault("事件索引异常"))?;
        list.extend_from_slice(events);
        while list.len() > 800 || serde_json::to_vec(list).unwrap_or_default().len() > 120000 {
            list.drain(..list.len().div_ceil(8));
        }
        if save(h, &key, &v, ver).await.is_ok() {
            return Ok(());
        }
    }
    Err(fault("事件保存冲突"))
}
pub async fn log(h: &HostClient, d: i64) -> Result<Vec<Value>, PluginFault> {
    let (v, _) = load::<Value>(h, &format!("ops/ops/log/{}", d % 90)).await?;
    Ok(if v["day"] == d {
        v["events"].as_array().cloned().unwrap_or_default()
    } else {
        vec![]
    })
}
