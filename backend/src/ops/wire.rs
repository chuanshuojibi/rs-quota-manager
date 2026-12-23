//! 独立服务的唯一数据合同。没有任何自由文本字段。
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Capacity,
    Risk,
    Authorization,
    Quality,
    Coverage,
    Source,
    Offline,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Alert {
    pub at: i64,
    pub kind: Kind,
    pub level: u8,
    pub count: usize,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub total: usize,
    pub eligible: usize,
    pub ready: Option<usize>,
    pub exhausted: usize,
    pub auth: usize,
    pub degraded: Option<usize>,
    pub checked: usize,
    pub missing: usize,
    pub balance: [Option<f64>; 2],
    pub adjusted: [Option<f64>; 2],
    pub coverage: f64,
    pub sources: [bool; 2],
    pub recovery: [usize; 3],
    pub used: [f64; 2],
    pub minimum: Option<[f64; 2]>,
    pub risk: Option<i64>,
    pub recovered: usize,
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub at: i64,
    pub summary: Summary,
    pub alerts: Vec<Alert>,
    pub changes: Vec<Alert>,
}
