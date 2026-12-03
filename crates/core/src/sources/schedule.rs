//! Automatic source-update scheduling semantics (p1-contract §10).
//!
//! Due means "should attempt an update", never "cache is invalid": a failed
//! attempt does not drop the last successful snapshot.

use super::model::{SettingsFile, SourceRole, SourceSummary};
use crate::projection::ScanReport;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy)]
pub enum AutomaticUpdateTrigger {
    OnOpen,
    Periodic,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct ScheduledSourceUpdate {
    pub source_id: String,
    pub force: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(deny_unknown_fields)]
pub struct AutomaticSourceUpdates {
    pub on_open: Vec<ScheduledSourceUpdate>,
    pub periodic: Vec<ScheduledSourceUpdate>,
}

pub fn automatic_updates(
    summaries: &[SourceSummary],
    now: u64,
    trigger: AutomaticUpdateTrigger,
) -> Vec<ScheduledSourceUpdate> {
    summaries
        .iter()
        .filter(|source| source.rule.enabled && source.rule.role == SourceRole::Publisher)
        .filter_map(|source| {
            let force = match trigger {
                AutomaticUpdateTrigger::OnOpen if source.status == "not_refreshed" => true,
                AutomaticUpdateTrigger::Periodic
                    if source.interval_hours > 0 && is_due(now, source.next_due_at) =>
                {
                    false
                }
                _ => return None,
            };
            Some(ScheduledSourceUpdate {
                source_id: source.rule.id.clone(),
                force,
            })
        })
        .collect()
}

pub fn pending_match_instances(report: &ScanReport) -> Vec<String> {
    let publisher_enabled = match &report.sources {
        Some(sources) => sources
            .iter()
            .any(|source| source.rule.enabled && source.rule.role == SourceRole::Publisher),
        // A host with a configured state directory may scan before the
        // source namespace exists. Its effective rules are the defaults.
        None => {
            report.installs.iter().any(|row| row.discovery.is_some())
                && super::builtin::default_builtins()
                    .iter()
                    .any(|source| source.rule.enabled && source.rule.role == SourceRole::Publisher)
        }
    };
    if !publisher_enabled {
        return Vec::new();
    }
    report
        .installs
        .iter()
        .filter(|row| {
            row.game.availability == "installed"
                && row
                    .discovery
                    .as_ref()
                    .is_none_or(|discovery| discovery.status == "pending")
        })
        .map(|row| row.game.instance_id.clone())
        .collect()
}

pub const SECONDS_PER_HOUR: u64 = 3_600;

/// `checked_at + interval_hours * 3600`, only for a positive interval and a real
/// previous attempt. `None` means the source has no automatic update scheduled.
pub fn next_due_at(interval_hours: u64, last_attempt_at: u64) -> Option<u64> {
    if interval_hours == 0 || last_attempt_at == 0 {
        return None;
    }
    Some(last_attempt_at.saturating_add(interval_hours.saturating_mul(SECONDS_PER_HOUR)))
}

/// Whether a scheduled time has been reached; `None` (disabled/never attempted)
/// is never due.
pub fn is_due(now: u64, next_due_at: Option<u64>) -> bool {
    next_due_at.is_some_and(|due| now >= due)
}

/// Configured interval for one source; missing means automatic updates are off.
pub fn interval_hours(settings: &SettingsFile, source_id: &str) -> u64 {
    settings.intervals.get(source_id).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn automatic_updates_match_the_cross_host_trigger_fixture() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../packages/contracts/fixtures/automatic-source-scheduling.json"
        ))
        .unwrap();
        let rule = super::super::builtin::default_builtins().remove(0).rule;
        let sources: Vec<_> = fixture["sources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                let mut rule = rule.clone();
                rule.id = entry["id"].as_str().unwrap().into();
                rule.role = serde_json::from_value(entry["role"].clone()).unwrap();
                rule.enabled = entry["enabled"].as_bool().unwrap();
                SourceSummary {
                    name: rule.id.clone(),
                    rule,
                    origin: "fixture".into(),
                    status: entry["status"].as_str().unwrap().into(),
                    entry_count: 0,
                    cached_at: None,
                    checked_at: None,
                    revision: 0,
                    complete: false,
                    interval_hours: entry["interval_hours"].as_u64().unwrap(),
                    next_due_at: entry["next_due_at"].as_u64(),
                }
            })
            .collect();
        let now = fixture["now"].as_u64().unwrap();
        for (trigger, expected) in [
            (AutomaticUpdateTrigger::OnOpen, "decky_open"),
            (AutomaticUpdateTrigger::Periodic, "periodic"),
        ] {
            let mut eligible = automatic_updates(&sources, now, trigger);
            let running = eligible.pop().unwrap();
            assert_eq!(running.source_id, "running");
            assert_eq!(serde_json::to_value(eligible).unwrap(), fixture[expected]);
        }
    }

    #[test]
    fn next_due_at_requires_interval_and_attempt() {
        assert_eq!(next_due_at(0, 1_000), None);
        assert_eq!(next_due_at(6, 0), None);
        assert_eq!(next_due_at(6, 1_000), Some(1_000 + 6 * 3_600));
        assert_eq!(
            next_due_at(u64::MAX, u64::MAX),
            Some(u64::MAX),
            "saturates instead of overflowing"
        );
    }

    #[test]
    fn is_due_compares_against_the_scheduled_time() {
        assert!(!is_due(1_000, None));
        assert!(!is_due(999, Some(1_000)));
        assert!(is_due(1_000, Some(1_000)));
        assert!(is_due(1_001, Some(1_000)));
    }

    #[test]
    fn interval_hours_reads_settings_and_defaults_to_off() {
        let settings = SettingsFile {
            script_sources: BTreeMap::new(),
            schema_version: 2,
            revision: 3,
            enabled: BTreeMap::new(),
            added: Vec::new(),
            games: BTreeMap::new(),
            intervals: BTreeMap::from([("patchmoe".to_string(), 24)]),
            names: BTreeMap::new(),
        };
        assert_eq!(interval_hours(&settings, "patchmoe"), 24);
        assert_eq!(interval_hours(&settings, "kagura-cn"), 0);
    }
}
