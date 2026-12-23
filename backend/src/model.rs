//! 周限判断、重置卡选择与插件持久化数据

use gateway_plugin_sdk::call::data::{QuotaFacts, QuotaWindowFacts};
use serde::{Deserialize, Serialize};

pub fn is_free(plan_type: Option<&str>) -> bool {
    plan_type.is_some_and(|plan| plan.trim().eq_ignore_ascii_case("free"))
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    pub automatic: bool,
    pub check_interval_seconds: u64,
    pub cards_refresh_seconds: u64,
    pub batch_size: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            automatic: false,
            check_interval_seconds: 30,
            cards_refresh_seconds: 3600,
            batch_size: 20,
        }
    }
}

impl Settings {
    pub fn valid(&self) -> bool {
        (30..=3600).contains(&self.check_interval_seconds)
            && (300..=86400).contains(&self.cards_refresh_seconds)
            && (1..=20).contains(&self.batch_size)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cards {
    pub available_count: u64,
    pub credits: Vec<Card>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub id: String,
    pub status: Option<String>,
    pub title: Option<String>,
    pub expires_at: Option<String>,
    pub expires_at_display: Option<String>,
    pub reset_type: Option<String>,
}

impl Card {
    pub fn expiry_ms(&self) -> Option<i64> {
        self.expires_at
            .as_ref()
            .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
            .map(|v| v.timestamp_millis())
    }

    pub fn available(&self, now: i64) -> bool {
        self.status
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("available"))
            && self
                .expires_at
                .as_ref()
                .is_none_or(|_| self.expiry_ms().is_some_and(|v| v > now))
    }

    pub fn resets_weekly(&self) -> bool {
        self.reset_type
            .as_deref()
            .is_some_and(|v| matches!(v, "full" | "weekly"))
            || self.title.as_deref().is_some_and(|v| {
                let v = v.to_lowercase();
                v.contains("weekly") || v.contains("周")
            })
    }
}

pub fn first_expiring_weekly_card(cards: &Cards, now: i64) -> Option<&Card> {
    if cards.available_count == 0 {
        return None;
    }
    cards
        .credits
        .iter()
        .filter(|v| v.available(now) && v.resets_weekly())
        .min_by_key(|v| (v.expiry_ms().unwrap_or(i64::MAX), &v.id))
}

pub fn account_window(quota: &QuotaFacts, seconds: u64) -> Option<&QuotaWindowFacts> {
    let mut windows = quota.windows.iter().filter(|v| {
        v.window_seconds == Some(seconds)
            && v.key
                .split(':')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case("codex"))
    });
    let first = windows.next()?;
    if windows.next().is_some() {
        return None;
    }
    Some(first)
}

pub fn account_weekly(quota: &QuotaFacts) -> Option<&QuotaWindowFacts> {
    account_window(quota, 604800)
}

pub fn quota_window_expired(quota: &QuotaFacts, now: i64) -> bool {
    [18000, 604800]
        .into_iter()
        .filter_map(|s| account_window(quota, s))
        .any(|w| w.reset_at_ms.is_some_and(|t| t <= now))
}

pub fn exhausted(quota: &QuotaFacts, now: i64) -> bool {
    quota
        .observed_at_ms
        .is_some_and(|t| t <= now && now - t <= 120000)
        && account_weekly(quota).is_some_and(|w| {
            w.used_percent.is_some_and(|v| v.is_finite() && v >= 100.0)
                && w.reset_at_ms.is_some_and(|t| t > now)
        })
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub request_id: String,
    pub credit_id: Option<String>,
    pub started_at_ms: i64,
    pub automatic: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub at_ms: i64,
    pub request_id: String,
    pub credit_id: Option<String>,
    pub automatic: bool,
    pub code: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountState {
    pub automatic: bool,
    pub cards: Option<Cards>,
    pub cards_observed_at_ms: Option<i64>,
    pub cards_checked_at_ms: Option<i64>,
    pub error: Option<String>,
    pub pending: Option<Pending>,
    pub awaiting_recovery: bool,
    pub last_attempt_at_ms: Option<i64>,
    pub history: Vec<Event>,
}

impl Default for AccountState {
    fn default() -> Self {
        Self {
            automatic: true,
            cards: None,
            cards_observed_at_ms: None,
            cards_checked_at_ms: None,
            error: None,
            pending: None,
            awaiting_recovery: false,
            last_attempt_at_ms: None,
            history: Vec::new(),
        }
    }
}

impl AccountState {
    pub fn note_recovery(&mut self, quota: &QuotaFacts) {
        if self.awaiting_recovery
            && quota
                .observed_at_ms
                .is_some_and(|t| self.last_attempt_at_ms.is_some_and(|last| t > last))
            && account_weekly(quota).is_some_and(|w| w.used_percent.is_some_and(|v| v < 100.0))
        {
            self.awaiting_recovery = false;
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scan {
    pub cursor: Option<String>,
    pub next_at_ms: i64,
    pub checked_at_ms: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quota(key: &str, seconds: u64, used: f64, observed: i64, reset: i64) -> QuotaFacts {
        QuotaFacts {
            schema_version: 1,
            account_id: "a".into(),
            observed_at_ms: Some(observed),
            windows: vec![QuotaWindowFacts {
                key: key.into(),
                window_seconds: Some(seconds),
                used_percent: Some(used),
                reset_at_ms: Some(reset),
            }],
        }
    }

    #[test]
    fn only_fresh_account_wide_weekly_exhaustion_triggers() {
        assert!(exhausted(
            &quota("codex:604800s", 604800, 100.0, 1000, 200000),
            2000
        ));
        assert!(!exhausted(
            &quota("codex:18000s", 18000, 100.0, 1000, 200000),
            2000
        ));
        assert!(!exhausted(
            &quota("review:604800s", 604800, 100.0, 1000, 200000),
            2000
        ));
        assert!(!exhausted(
            &quota("codex:604800s", 604800, 100.0, 1000, 200000),
            122000
        ));
        assert!(!exhausted(
            &quota("codex:604800s", 604800, 100.0, 1000, 1500),
            2000
        ));
        assert!(!exhausted(
            &quota("codex:604800s", 604800, 99.9, 1000, 200000),
            2000
        ));
    }

    #[test]
    fn picks_earliest_unexpired_weekly_card() {
        let card = |id: &str, expiry: &str, title: &str, status: &str| Card {
            id: id.into(),
            expires_at: Some(expiry.into()),
            title: Some(title.into()),
            status: Some(status.into()),
            expires_at_display: None,
            reset_type: None,
        };
        let cards = Cards {
            available_count: 4,
            credits: vec![
                card(
                    "late",
                    "2026-12-02T00:00:00Z",
                    "Full reset (Weekly + 5 hr)",
                    "available",
                ),
                card(
                    "early",
                    "2026-12-01T00:00:00Z",
                    "Full reset (Weekly + 5 hr)",
                    "available",
                ),
                card("expired", "2025-12-01T00:00:00Z", "Weekly", "available"),
                card("short", "2026-11-01T00:00:00Z", "5 hr reset", "available"),
            ],
        };
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-14T00:00:00Z")
            .unwrap()
            .timestamp_millis();
        assert_eq!(first_expiring_weekly_card(&cards, now).unwrap().id, "early");
    }

    #[test]
    fn recovery_must_postdate_consumption() {
        let mut state = AccountState {
            awaiting_recovery: true,
            last_attempt_at_ms: Some(1000),
            ..Default::default()
        };
        state.note_recovery(&quota("codex:604800s", 604800, 0.0, 999, 99999));
        assert!(state.awaiting_recovery);
        state.note_recovery(&quota("codex:604800s", 604800, 0.0, 1001, 99999));
        assert!(!state.awaiting_recovery);
    }

    #[test]
    fn detects_expired_codex_quota_windows() {
        let now = 1_767_225_600_000_i64;
        assert!(quota_window_expired(
            &quota("codex:18000s", 18000, 10.0, now, now),
            now
        ));
        assert!(quota_window_expired(
            &quota("codex:604800s", 604800, 20.0, now, now - 1000),
            now
        ));
        assert!(!quota_window_expired(
            &quota("codex:18000s", 18000, 10.0, now, now + 1000),
            now
        ));
        assert!(!quota_window_expired(
            &quota("review:18000s", 18000, 10.0, now, now - 1000),
            now
        ));
        let mut dup = quota("codex:18000s", 18000, 10.0, now, now - 1000);
        dup.windows.push(dup.windows[0].clone());
        assert!(!quota_window_expired(&dup, now));
    }
}
