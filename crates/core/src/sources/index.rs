//! Source index normalization, revisions and legacy snapshot conversion.
use super::canonical;
use super::model::{
    DiscoveryIndexRecord, Mirror, SourceCache, SourceDetail, SourceIndex, SourceIndexEntry,
    SourceRule,
};
use super::SOURCE_INDEX_SCHEMA_VERSION;

pub fn parser_fingerprint(rule: &SourceRule) -> Option<String> {
    rule.script.as_ref().map(|_| super::rule_fingerprint(rule))
}

/// An old snapshot remains on disk but cannot authorize a new parser.
pub fn compatible(index: &SourceIndex, rule: &SourceRule) -> bool {
    index.source_id == rule.id
        && index.schema_version == SOURCE_INDEX_SCHEMA_VERSION
        && index.parser_fingerprint == parser_fingerprint(rule)
}

pub(crate) fn bind_candidate(rule: &SourceRule, candidate: &mut super::model::SourceCandidate) {
    let Some(fingerprint) = parser_fingerprint(rule) else {
        return;
    };
    if candidate.parser_fingerprint.is_none() {
        candidate.candidate_id =
            canonical::candidate_id(&serde_json::json!([candidate.candidate_id, fingerprint]));
    }
    candidate.parser_fingerprint = Some(fingerprint);
    candidate.fingerprint = canonical::fingerprint(
        &serde_json::to_value(&*candidate).expect("candidate serialization"),
    );
}

/// Ignore timestamps and adapter ordering for content revisions.
pub fn content_revision(
    previous_revision: u64,
    previous: Option<&SourceIndex>,
    next_entries: &[SourceIndexEntry],
    complete: bool,
    pending: &[String],
) -> u64 {
    let Some(previous) = previous else {
        return previous_revision.max(1);
    };
    let unchanged = previous.complete == complete
        && normalize_entries(previous.entries.clone()) == normalize_entries(next_entries.to_vec())
        && pending_key(&previous.pending) == pending_key(pending);
    if unchanged {
        previous_revision
    } else {
        previous_revision.saturating_add(1)
    }
}

/// Canonicalizes `page`, sorts/dedupes aliases and returns a stable,
/// duplicate-free entry list (sorted by page, then the remaining fields).
pub fn normalize_entries(
    entries: impl IntoIterator<Item = SourceIndexEntry>,
) -> Vec<SourceIndexEntry> {
    let mut entries: Vec<SourceIndexEntry> = entries.into_iter().map(normalize_entry).collect();
    entries.sort_by(|left, right| {
        left.page
            .cmp(&right.page)
            .then_with(|| left.title.cmp(&right.title))
            .then_with(|| left.appid.cmp(&right.appid))
            .then_with(|| left.current_step.cmp(&right.current_step))
            .then_with(|| left.total_steps.cmp(&right.total_steps))
            .then_with(|| left.aliases.cmp(&right.aliases))
            .then_with(|| {
                canonical::canonical_string(&left.step_data)
                    .unwrap_or_default()
                    .cmp(&canonical::canonical_string(&right.step_data).unwrap_or_default())
            })
            .then_with(|| {
                canonical::canonical_string(&left.details)
                    .unwrap_or_default()
                    .cmp(&canonical::canonical_string(&right.details).unwrap_or_default())
            })
    });
    entries.dedup();
    entries
}

fn normalize_entry(mut entry: SourceIndexEntry) -> SourceIndexEntry {
    entry.page = canonical::canonical_page_url(&entry.page);
    entry.aliases.sort();
    entry.aliases.dedup();
    for detail in &mut entry.details {
        detail.page = canonical::canonical_page_url(&detail.page);
        detail.aliases.sort();
        detail.aliases.dedup();
    }
    entry
}

fn pending_key(pending: &[String]) -> Vec<String> {
    let mut key = pending.to_vec();
    key.sort();
    key.dedup();
    key
}

/// Converts a v1 table-source cache into a complete or partial index snapshot.
pub fn from_cache(source_id: &str, cache: &SourceCache) -> SourceIndex {
    let entries = normalize_entries(cache.entries.iter().map(|entry| {
        let page = canonical::canonical_url(&entry.source_page);
        SourceIndexEntry {
            title: entry.title.clone(),
            aliases: entry.aliases.clone(),
            page: page.clone(),
            appid: entry.appid,
            current_step: 1,
            total_steps: 1,
            step_data: None,
            details: vec![SourceDetail {
                title: entry.title.clone(),
                page,
                steam_ids: entry.appid.into_iter().collect(),
                aliases: entry.aliases.clone(),
                mirrors: vec![Mirror {
                    url: entry.url.clone(),
                    label: None,
                    format: "zip".to_string(),
                }],
                languages: vec![entry.language.clone()],
                published_at: entry.date.clone(),
                ..SourceDetail::default()
            }],
        }
    }));
    let complete = cache.cached_at.is_some();
    SourceIndex {
        parser_fingerprint: None,
        schema_version: SOURCE_INDEX_SCHEMA_VERSION,
        source_id: source_id.to_string(),
        revision: content_revision(0, None, &entries, complete, &[]),
        complete,
        checked_at: cache.checked_at.or(cache.cached_at).unwrap_or(0),
        updated_at: cache.cached_at.unwrap_or(0),
        etag: cache.etag.clone(),
        modified: cache.modified.clone(),
        entries,
        pending: Vec::new(),
    }
}

/// Converts a v1 shared discovery index (Kagura) into an index snapshot.
/// `pending` is preserved verbatim; a non-empty queue means the snapshot is not
/// complete yet.
pub fn from_discovery_index(source_id: &str, record: &DiscoveryIndexRecord) -> SourceIndex {
    let mut seen = std::collections::BTreeSet::new();
    let mut entries = Vec::with_capacity(record.index.records.len());
    for item in &record.index.records {
        let page = canonical::canonical_url(&item.page);
        if !seen.insert(page.clone()) {
            continue;
        }
        entries.push(SourceIndexEntry {
            title: item.title.clone(),
            aliases: Vec::new(),
            page,
            appid: None,
            current_step: 1,
            total_steps: 2,
            step_data: (item.kind == "category").then(|| serde_json::json!({"kind": "category"})),
            details: Vec::new(),
        });
    }
    let entries = normalize_entries(entries);
    let pending = record.index.pending.clone();
    let complete = pending.is_empty();
    SourceIndex {
        parser_fingerprint: None,
        schema_version: SOURCE_INDEX_SCHEMA_VERSION,
        source_id: source_id.to_string(),
        revision: content_revision(0, None, &entries, complete, &pending),
        complete,
        checked_at: record.checked_at,
        updated_at: record.checked_at,
        etag: None,
        modified: None,
        pending,
        entries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::model::{DiscoveryIndex, IndexRecord, SourceEntry};

    fn entry(title: &str, page: &str) -> SourceIndexEntry {
        SourceIndexEntry {
            title: title.into(),
            aliases: vec![],
            page: page.into(),
            appid: None,
            current_step: 1,
            total_steps: 2,
            step_data: None,
            details: vec![],
        }
    }

    #[test]
    fn revision_cache_and_discovery_index_mapping() {
        let prev = crate::sources::test_fixtures::complete_index(
            "patchmoe",
            None,
            1,
            100,
            vec![entry("A", "https://example.com/a")],
        );
        let mut checked = prev.clone();
        checked.checked_at = 200;
        checked.updated_at = 200;
        let revision = |entries: &[SourceIndexEntry], complete, pending: &[String]| {
            content_revision(7, Some(&checked), entries, complete, pending)
        };
        let mut added = prev.entries.clone();
        added.push(entry("B", "https://example.com/b"));
        assert_eq!(revision(&prev.entries, true, &[]), 7);
        assert_eq!(revision(&added, true, &[]), 8);
        assert_eq!(revision(&prev.entries, false, &[]), 8);
        let pending = ["https://example.com/page/2/".into()];
        assert_eq!(revision(&prev.entries, true, &pending), 8);
        assert_eq!(content_revision(0, None, &prev.entries, true, &[]), 1);

        let cache = SourceCache {
            entries: vec![SourceEntry {
                title: "Game".into(),
                aliases: vec!["Alias".into()],
                url: "https://download.patch.moe/g.zip".into(),
                source_page: "https://www.patch.moe/?lang=en".into(),
                language: "en".into(),
                date: Some("2024/1/2".into()),
                appid: Some(42),
            }],
            etag: Some("etag".into()),
            modified: Some("modified".into()),
            cached_at: Some(300),
            checked_at: Some(310),
        };
        let idx = from_cache("patchmoe", &cache);
        assert_eq!(
            (idx.revision, idx.complete, idx.checked_at, idx.updated_at),
            (1, true, 310, 300)
        );
        assert_eq!(idx.etag, cache.etag);
        assert_eq!(idx.modified, cache.modified);
        assert_eq!(idx.entries.len(), 1);
        let e = &idx.entries[0];
        assert_eq!(e.page, "https://www.patch.moe/");
        assert_eq!(e.appid, Some(42));
        assert_eq!(e.details[0].steam_ids, [42]);
        assert_eq!(e.details[0].mirrors[0].url, cache.entries[0].url);
        let partial = from_cache(
            "patchmoe",
            &SourceCache {
                cached_at: None,
                ..cache
            },
        );
        assert!(!partial.complete && partial.updated_at == 0);

        let multi = SourceCache {
            entries: ["a", "b"]
                .into_iter()
                .map(|k| SourceEntry {
                    title: k.into(),
                    aliases: vec![],
                    url: format!("https://download.patch.moe/{k}.zip"),
                    source_page: "https://www.patch.moe/".into(),
                    language: "en".into(),
                    date: None,
                    appid: None,
                })
                .collect(),
            ..SourceCache::default()
        };
        assert_eq!(from_cache("patchmoe", &multi).entries.len(), 2);

        let mut rec = DiscoveryIndexRecord {
            schema_version: 1,
            checked_at: 500,
            index: DiscoveryIndex {
                parser_version: 2,
                encoding_version: 1,
                checked_at: 490,
                records: vec![
                    IndexRecord {
                        title: "Patch A".into(),
                        page: "https://kagurafan.com/p/1/".into(),
                        kind: "product".into(),
                    },
                    IndexRecord {
                        title: "Patch A dup".into(),
                        page: "https://kagurafan.com/p/1/?utm=x".into(),
                        kind: "product".into(),
                    },
                ],
                pending: vec!["https://kagurafan.com/page/3/".into()],
            },
        };
        let didx = from_discovery_index("kagura-cn", &rec);
        assert_eq!(
            (didx.revision, didx.complete, didx.checked_at),
            (1, false, 500)
        );
        assert_eq!(didx.entries.len(), 1);
        let e = &didx.entries[0];
        assert_eq!(e.title, "Patch A");
        assert_eq!((e.current_step, e.total_steps), (1, 2));
        assert_eq!(didx.pending, rec.index.pending);
        rec.index.pending.clear();
        assert!(from_discovery_index("kagura-cn", &rec).complete);
    }
}
