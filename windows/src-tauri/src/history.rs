//! Recognition history: %APPDATA%\TapSay\history.json (newest first).

use chrono::{Duration, Local, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const TIME_FMT: &str = "%Y-%m-%d %H:%M:%S";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryItem {
    pub text: String,
    /// Original unpolished ASR text when this item was processed by AI polish.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_text: Option<String>,
    /// Preset id used for AI polish ("daily" | "formal" | "bullets" | "custom").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_preset: Option<String>,
    /// Local time, "2026-12-13 14:05:31"
    pub at: String,
    /// "pc" | "pc-ai" | "phone"
    pub source: String,
    /// Recording length in milliseconds
    pub ms: u64,
}

fn path() -> PathBuf {
    crate::config::data_dir().join("history.json")
}

pub fn load() -> Vec<HistoryItem> {
    match std::fs::read_to_string(path()) {
        Ok(s) => serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

fn save(items: &[HistoryItem]) {
    if let Ok(text) = serde_json::to_string(items) {
        let p = path();
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

fn prune_with_now(
    items: &mut Vec<HistoryItem>,
    limit: usize,
    retention_days: u32,
    now: NaiveDateTime,
) -> bool {
    let before = items.len();
    if retention_days > 0 {
        let cutoff = now - Duration::days(retention_days as i64);
        items.retain(|item| {
            NaiveDateTime::parse_from_str(item.at.trim(), TIME_FMT)
                .map(|ts| ts >= cutoff)
                .unwrap_or(true)
        });
    }
    let limit = limit.max(20);
    if items.len() > limit {
        items.truncate(limit);
    }
    items.len() != before
}

/// Drops entries older than `retention_days` (when > 0) and enforces `limit`.
/// Persists the file if anything was removed.
pub fn prune(items: &mut Vec<HistoryItem>, limit: usize, retention_days: u32) -> bool {
    let changed = prune_with_now(items, limit, retention_days, Local::now().naive_local());
    if changed {
        save(items);
    }
    changed
}

pub fn push(
    items: &mut Vec<HistoryItem>,
    item: HistoryItem,
    limit: usize,
    retention_days: u32,
) {
    items.insert(0, item);
    prune_with_now(items, limit, retention_days, Local::now().naive_local());
    save(items);
}

pub fn clear(items: &mut Vec<HistoryItem>) {
    items.clear();
    save(items);
}

/// Updates an existing history entry with a newly polished result while always preserving
/// its original unpolished text, then persists to disk.
pub fn update_polished(
    items: &mut [HistoryItem],
    index: usize,
    raw_text: String,
    polished_text: String,
    preset: String,
) -> bool {
    let Some(entry) = items.get_mut(index) else {
        return false;
    };
    entry.raw_text = Some(raw_text);
    entry.text = polished_text;
    entry.ai_preset = Some(preset);
    entry.source = "pc-ai".to_string();
    save(items);
    true
}

/// Merges imported history entries into `items`, de-duplicating by `(at, text, source, ms)`,
/// sorting newest first, applying retention/limit pruning, and persisting.
pub fn merge(
    items: &mut Vec<HistoryItem>,
    incoming: Vec<HistoryItem>,
    limit: usize,
    retention_days: u32,
) -> usize {
    let mut added = 0usize;
    for entry in incoming {
        let exists = items.iter().any(|existing| {
            existing.at == entry.at
                && existing.text == entry.text
                && existing.source == entry.source
                && existing.ms == entry.ms
        });
        if !exists {
            items.push(entry);
            added += 1;
        }
    }
    items.sort_by(|a, b| b.at.cmp(&a.at));
    prune_with_now(items, limit, retention_days, Local::now().naive_local());
    save(items);
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(at: &str) -> HistoryItem {
        HistoryItem {
            text: "hi".into(),
            raw_text: None,
            ai_preset: None,
            at: at.into(),
            source: "pc".into(),
            ms: 1000,
        }
    }

    #[test]
    fn prune_removes_entries_older_than_retention_days() {
        let now = NaiveDateTime::parse_from_str("2026-12-25 12:00:00", TIME_FMT).unwrap();
        let mut items = vec![
            item("2026-12-25 10:00:00"),
            item("2026-12-19 00:00:00"),
            item("2026-12-17 23:59:59"), // > 7 days old
        ];
        assert!(prune_with_now(&mut items, 200, 7, now));
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].at, "2026-12-25 10:00:00");
        assert_eq!(items[1].at, "2026-12-19 00:00:00");
    }

    #[test]
    fn prune_keeps_all_when_retention_is_unlimited() {
        let now = NaiveDateTime::parse_from_str("2026-12-25 12:00:00", TIME_FMT).unwrap();
        let mut items = vec![item("2025-01-01 00:00:00"), item("2026-12-25 10:00:00")];
        assert!(!prune_with_now(&mut items, 200, 0, now));
        assert_eq!(items.len(), 2);
    }
}
