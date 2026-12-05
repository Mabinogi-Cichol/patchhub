use super::{SourceRole, SourceRule};
use std::collections::HashSet;

pub fn source_update_targets(rules: &[SourceRule], active_source_ids: &[String]) -> Vec<String> {
    let active: HashSet<&str> = active_source_ids.iter().map(String::as_str).collect();
    rules
        .iter()
        .filter(|rule| {
            rule.enabled && rule.role == SourceRole::Publisher && !active.contains(rule.id.as_str())
        })
        .map(|rule| rule.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_enabled_publishers_in_rule_order_excluding_active_sources() {
        let mut publisher = super::super::builtin::default_builtins().remove(0).rule;
        publisher.id = "publisher".into();
        publisher.role = SourceRole::Publisher;
        publisher.enabled = true;
        let mut disabled = publisher.clone();
        disabled.id = "disabled".into();
        disabled.enabled = false;
        let mut fallback = publisher.clone();
        fallback.id = "fallback".into();
        fallback.role = SourceRole::FallbackIndexer;
        let mut active = publisher.clone();
        active.id = "active".into();
        let mut last = publisher.clone();
        last.id = "last".into();
        let rules = vec![publisher, disabled, fallback, active, last];
        assert_eq!(
            source_update_targets(&rules, &["active".into(), "unknown".into()]),
            ["publisher", "last"]
        );
        assert_eq!(
            source_update_targets(&rules, &[]),
            ["publisher", "active", "last"]
        );
        assert!(source_update_targets(&[], &[]).is_empty());
    }
}
