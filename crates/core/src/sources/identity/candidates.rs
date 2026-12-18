use super::text::{
    base_from_clean, date, find_ci, format, game_title, language, percent_decode, variant,
    versions, word_bounded_ci,
};
use crate::sources::{canonical, invalid, model::*, validate, Result};
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default, PartialEq, Eq)]
struct GroupKey {
    languages: Vec<String>,
    version: Option<String>,
    filename: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn build_candidates(
    rule: &SourceRule,
    title: &str,
    page: &str,
    text: &str,
    ids: &[u32],
    aliases: &[String],
    reported: &str,
    mirrors: &[Mirror],
    query: &QueryContext,
) -> Vec<SourceCandidate> {
    let detail = SourceDetail {
        title: title.into(),
        page: page.into(),
        text: text.into(),
        aliases: aliases.to_vec(),
        reported_format: Some(reported.into()),
        mirrors: mirrors.to_vec(),
        ..Default::default()
    };
    build_candidates_from_detail(rule, &detail, ids, query)
}

pub(crate) fn build_candidates_from_detail(
    rule: &SourceRule,
    detail: &SourceDetail,
    ids: &[u32],
    query: &QueryContext,
) -> Vec<SourceCandidate> {
    detail_candidates(rule, detail, ids, query, None, CacheStatus::Fresh, None)
}

pub(crate) struct CandidateNames {
    pub trusted: HashSet<String>,
    pub relevant: HashSet<String>,
    clean: String,
}

impl CandidateNames {
    pub fn new(title: &str, aliases: &[String], split: bool) -> Self {
        let clean = game_title(title);
        let mut trusted = HashSet::new();
        let mut relevant = HashSet::new();
        let mut add = |value: &str| {
            let parts = value
                .split(" / ")
                .filter(|_| split && value.contains(" / "))
                .map(str::trim);
            for part in std::iter::once(value).chain(parts) {
                let key = validate::discovery_normal(part);
                if split && key.contains('+') {
                    trusted.insert(key.replace('+', "plus"));
                }
                trusted.insert(key);
            }
        };
        add(title);
        if clean != title {
            add(&clean);
        }
        let fallback = std::slice::from_ref(&clean);
        let aliases = if aliases.is_empty() {
            fallback
        } else {
            aliases
        };
        for a in aliases.iter().filter(|a| !a.is_empty()) {
            let stripped = if a == title {
                clean.clone()
            } else {
                game_title(a)
            };
            if a != title && a != &clean {
                add(a);
            }
            if stripped != *a && stripped != clean {
                add(&stripped);
            }
            relevant.insert(validate::discovery_normal(&stripped));
            relevant.insert(validate::discovery_normal(&base_from_clean(&stripped)));
        }
        trusted.remove("");
        Self {
            trusted,
            relevant,
            clean,
        }
    }
}

pub(crate) fn detail_candidates(
    rule: &SourceRule,
    detail: &SourceDetail,
    ids: &[u32],
    query: &QueryContext,
    observed_at: Option<&str>,
    cache_status: CacheStatus,
    names: Option<&CandidateNames>,
) -> Vec<SourceCandidate> {
    if detail.published_at.as_deref() == Some("COMING SOON") {
        return Vec::new();
    }
    let title = detail.title.as_str();
    let page = detail.page.as_str();
    let text = detail.text.as_str();
    let aliases = &detail.aliases;
    let reported = detail.reported_format.as_deref().unwrap_or("unknown");
    let single_download_group = detail.single_download_group;
    let explicit_languages = &detail.languages;
    let explicit_upstream_page = detail.upstream_page.as_deref();
    let appid = query.appid;
    let owned;
    let names = if let Some(names) = names {
        names
    } else {
        owned = CandidateNames::new(title, aliases, rule.official_title_match);
        &owned
    };
    let matches = |name: &str| {
        names.trusted.contains(&validate::discovery_normal(name))
            || (rule.official_title_match && names.trusted.contains(&validate::normal(name)))
    };
    let base = matches(&query.name) || query.localized_name.as_deref().is_some_and(matches);
    let dlc = query
        .related_dlc
        .iter()
        .find(|d| d.name.as_deref().is_some_and(matches));
    let matched_dlc = query
        .related_dlc
        .iter()
        .find(|d| ids.contains(&d.appid))
        .or(if base { None } else { dlc })
        .map(|d| d.appid);
    let has_ids = ids.contains(&appid) || matched_dlc.is_some_and(|dlc| ids.contains(&dlc));
    let trusted_title =
        (rule.official_title_match || !query.related_dlc.is_empty()) && (base || dlc.is_some());
    if !has_ids
        && matched_dlc.is_none()
        && !trusted_title
        && !std::iter::once(&query.name)
            .chain(&query.name_hints)
            .any(|n| !n.is_empty() && names.relevant.contains(&validate::discovery_normal(n)))
    {
        return Vec::new();
    }
    let mut alias_list = if aliases.is_empty() {
        vec![names.clean.clone()]
    } else {
        aliases.to_vec()
    };
    alias_list.retain(|a| !a.is_empty());
    let variant = if matched_dlc.is_some() {
        Variant::Dlc
    } else {
        variant(title)
    };
    let requires_dlc = matched_dlc.map(|dlc| vec![dlc]);
    if variant == Variant::Demo || (!has_ids && gog_only(text)) {
        return Vec::new();
    }
    let platforms = if has_ids
        || (rule.official_title_match && trusted_title)
        || word_bounded_ci(text, "steam")
    {
        vec!["steam".to_string()]
    } else {
        Vec::new()
    };
    let all_versions = versions(text);

    let mut groups: Vec<(GroupKey, Vec<Mirror>)> = Vec::new();
    for mut mirror in detail.mirrors.iter().cloned() {
        if mirror.format == "web" && format(&mirror.url) == "7z" {
            mirror.format = "7z".into();
        }
        let key = if single_download_group {
            GroupKey::default()
        } else {
            mirror_key(&mirror)
        };
        match groups.iter().position(|e| e.0 == key) {
            Some(pos) => groups[pos].1.push(mirror),
            None => groups.push((key, vec![mirror])),
        }
    }
    let versioned_count = groups
        .iter()
        .filter(|(key, _)| key.version.is_some() || key.filename.is_some())
        .count();
    if versioned_count == 1 && groups.len() > 1 {
        let target = groups
            .iter()
            .position(|(key, _)| key.version.is_some() || key.filename.is_some())
            .expect("one versioned group");
        let mut versioned = groups.remove(target);
        for (_, mut entries) in groups.drain(..) {
            versioned.1.append(&mut entries);
        }
        groups.push(versioned);
    }
    if groups.is_empty() {
        groups.push((GroupKey::default(), Vec::new()));
    }

    let mut result = Vec::with_capacity(groups.len());
    let canon_page = canonical::canonical_page_url(page);
    let game_title_value = if names.clean.is_empty() {
        alias_list.first().map_or(title, String::as_str)
    } else {
        &names.clean
    };
    let game_appid = (has_ids || trusted_title).then_some(appid);
    let parent_appid = game_appid.filter(|_| variant == Variant::Dlc);
    let match_basis = if has_ids {
        MatchBasis::Appid
    } else if trusted_title {
        MatchBasis::OfficialTitle
    } else {
        MatchBasis::Title
    };
    let patch_updated_at = (find_ci(text, "updated").is_some() || text.contains("更新"))
        .then(|| date(text))
        .flatten();
    let upstream_page = explicit_upstream_page
        .map(str::to_string)
        .or_else(|| (rule.role != SourceRole::FallbackIndexer).then(|| page.to_string()));

    for (key, entries) in groups {
        let version = key
            .version
            .clone()
            .or_else(|| (all_versions.len() == 1).then(|| all_versions[0].clone()));
        let group_languages = if !key.languages.is_empty() {
            key.languages.clone()
        } else if !explicit_languages.is_empty() {
            explicit_languages.to_vec()
        } else if !single_download_group {
            language(text)
        } else {
            Vec::new()
        };
        let observed = observed_format(&entries);
        let mut warnings = Vec::new();
        if !matches!(reported, "unknown" | "web")
            && !matches!(observed, "unknown" | "web")
            && observed != reported
        {
            warnings.push("artifact_format_conflict".to_string());
        }
        if all_versions.len() > 1 && versioned_count <= 1 {
            warnings.push("version_conflict".to_string());
        }
        if (variant == Variant::Dlc && requires_dlc.is_none()) || dlc_conditions_unknown(text) {
            warnings.push("dlc_conditions_unknown".to_string());
        }
        if find_ci(text, "outside of japan").is_some() {
            warnings.push("outside_japan_only".to_string());
        }

        let version_identity = match (&version, &key.filename) {
            (Some(v), Some(f)) if !f.is_empty() => format!("{v}:{f}"),
            (Some(v), _) => v.clone(),
            (None, Some(f)) if !f.is_empty() => format!("page-unknown:{f}"),
            _ => "page-unknown".to_string(),
        };
        let identity = serde_json::json!([
            rule.id,
            canon_page,
            variant,
            group_languages,
            version_identity
        ]);
        let mut candidate = SourceCandidate {
            parser_fingerprint: None,
            candidate_id: canonical::candidate_id(&identity),
            source_id: rule.id.clone(),
            source_record_id: canon_page.clone(),
            game_appid,
            parent_appid,
            aliases: alias_list.clone(),
            game_title: game_title_value.to_owned(),
            patch_title: title.to_string(),
            variant,
            requires_dlc: requires_dlc.clone(),
            excludes_dlc: None,
            platforms: platforms.clone(),
            patch_kind: "adult_content".into(),
            languages: group_languages,
            version_raw: version,
            version_evidence: all_versions.clone(),
            version_identity,
            published_at: detail.published_at.clone(),
            patch_updated_at: patch_updated_at.clone(),
            source_page: page.to_string(),
            upstream_page: upstream_page.clone(),
            format_reported: parse_format(reported),
            format_observed: parse_format(observed),
            mirrors: entries,
            capability: Capability::DiscoverOnly,
            identity_evidence: if has_ids {
                vec![IdentityEvidence {
                    kind: "steam_appid".into(),
                    appid: Some(appid),
                    page: Some(page.to_string()),
                }]
            } else {
                Vec::new()
            },
            provenance: vec![Provenance {
                source_id: rule.id.clone(),
                page: page.to_string(),
            }],
            match_basis,
            observed_at: observed_at.map(str::to_string).unwrap_or_else(now_iso8601),
            cache_status,
            warnings,
            fingerprint: String::new(),
            related_index_pages: Vec::new(),
        };
        if let Ok(value) = serde_json::to_value(&candidate) {
            candidate.fingerprint = canonical::fingerprint(&value);
        }
        result.push(candidate);
    }
    result
}

fn mirror_key(mirror: &Mirror) -> GroupKey {
    let decoded = percent_decode(&mirror.url);
    let languages = language(&decoded);
    let filename = if matches!(mirror.format.as_str(), "zip" | "7z" | "exe") {
        let base = url::Url::parse(&mirror.url)
            .ok()
            .and_then(|u| u.path_segments()?.next_back().map(str::to_owned))
            .unwrap_or_default();
        Some(percent_decode(&base))
    } else {
        None
    };
    let version = filename.as_deref().filter(|f| !f.is_empty()).and_then(|f| {
        let name = f
            .rsplit_once('.')
            .filter(|(_, extension)| mirror.format == "7z" && extension.eq_ignore_ascii_case("7z"))
            .map_or(f, |(stem, _)| stem);
        let found = versions(name);
        (found.len() == 1).then(|| found[0].clone())
    });
    GroupKey {
        languages,
        version,
        filename,
    }
}

fn observed_format(entries: &[Mirror]) -> &str {
    let mut formats = entries
        .iter()
        .map(|m| m.format.as_str())
        .filter(|f| *f != "web");
    match formats.next() {
        Some(first) if formats.any(|f| f != first) => "mixed",
        Some(first) => first,
        None if entries.is_empty() => "unknown",
        None => "web",
    }
}

fn parse_format(v: &str) -> ArtifactFormat {
    match v {
        "zip" => ArtifactFormat::Zip,
        "7z" => ArtifactFormat::SevenZip,
        "exe" => ArtifactFormat::Exe,
        "web" => ArtifactFormat::Web,
        "mixed" => ArtifactFormat::Mixed,
        _ => ArtifactFormat::Unknown,
    }
}

fn dlc_conditions_unknown(text: &str) -> bool {
    for marker in ["没", "沒", "未"] {
        let mut search = 0;
        while let Some(pos) = text[search..].find(marker) {
            let abs = search + pos;
            let rest = &text[abs + marker.len()..];
            let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
            if let Some(buy) = line.find("购买").or_else(|| line.find("購買")) {
                if find_ci(&line[buy..], "DLC").is_some() {
                    return true;
                }
            }
            search = abs + marker.len();
        }
    }
    find_ci(text, "without").is_some_and(|p| {
        let rest = &text[p..];
        find_ci(&rest[..rest.find('\n').unwrap_or(rest.len())], "DLC").is_some()
    })
}

fn gog_only(text: &str) -> bool {
    text.to_ascii_lowercase().split('\n').any(|line| {
        ["gog", "android", "dlsite"].iter().any(|marker| {
            line.split_once(marker).is_some_and(|(_, rest)| {
                rest.contains("only") || rest.contains("专用") || rest.contains("專用")
            })
        })
    })
}

pub fn validate_candidate(c: &SourceCandidate, rule: &SourceRule) -> Result<()> {
    if !validate::valid_candidate_id(&c.candidate_id) {
        return Err(invalid("invalid_discovery_candidate"));
    }
    if [
        &c.source_id,
        &c.source_record_id,
        &c.game_title,
        &c.patch_title,
        &c.version_identity,
    ]
    .iter()
    .any(|v| v.is_empty() || v.chars().count() > 2048)
    {
        return Err(invalid("invalid_discovery_text"));
    }
    if [
        &c.aliases,
        &c.languages,
        &c.platforms,
        &c.warnings,
        &c.version_evidence,
    ]
    .iter()
    .any(|vs| vs.iter().any(|v| v.chars().count() > 1024))
    {
        return Err(invalid("invalid_discovery_list"));
    }
    if [&c.requires_dlc, &c.excludes_dlc]
        .into_iter()
        .flatten()
        .any(|vs| vs.contains(&0))
    {
        return Err(invalid("invalid_discovery_dlc"));
    }
    if c.source_id != rule.id {
        return Err(invalid("invalid_discovery_source"));
    }
    validate::allowed_url(&c.source_page, &rule.page_hosts, false)
        .map_err(|_| invalid("invalid_discovery_url"))?;
    if let Some(u) = c.upstream_page.as_deref().filter(|u| !u.is_empty()) {
        validate::navigation_url(u).map_err(|_| invalid("invalid_discovery_url"))?;
    }
    for m in &c.mirrors {
        if !matches!(m.format.as_str(), "zip" | "7z" | "exe" | "web" | "unknown") {
            return Err(invalid("invalid_discovery_mirror"));
        }
        validate::navigation_url(&m.url).map_err(|_| invalid("invalid_discovery_url"))?;
    }
    if c.game_appid == Some(0) || c.parent_appid == Some(0) {
        return Err(invalid("invalid_discovery_appid"));
    }
    if crate::sources::r#match::candidate_is_credible(c) && c.game_appid.is_none() {
        return Err(invalid("invalid_discovery_identity"));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub appid: u32,
    pub page: String,
    pub aliases: Vec<String>,
}

pub fn enrich_candidates(
    candidates: &[SourceCandidate],
    identities: &[Identity],
) -> Vec<SourceCandidate> {
    let mut aliases = HashMap::new();
    for id in identities {
        for a in &id.aliases {
            aliases.entry(validate::discovery_normal(a)).or_insert(id);
        }
    }
    let mut result = candidates.to_vec();
    for c in result.iter_mut().filter(|c| c.game_appid.is_none()) {
        if let Some(id) = aliases.get(&validate::discovery_normal(&c.game_title)) {
            c.game_appid = Some(id.appid);
            c.match_basis = MatchBasis::VerifiedAlias;
            c.identity_evidence.push(IdentityEvidence {
                kind: "verified_alias".into(),
                appid: Some(id.appid),
                page: Some(id.page.clone()),
            });
        }
    }
    result
}

pub fn merge_candidates(candidates: &[SourceCandidate]) -> Vec<SourceCandidate> {
    merge_owned(candidates.iter().cloned())
}

pub(crate) fn merge_owned(
    candidates: impl IntoIterator<Item = SourceCandidate>,
) -> Vec<SourceCandidate> {
    let mut order: Vec<SourceCandidate> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for c in candidates {
        if let Some(&pos) = index.get(&c.candidate_id) {
            let ex = &mut order[pos];
            extend_unique(&mut ex.provenance, &c.provenance);
            extend_unique(&mut ex.identity_evidence, &c.identity_evidence);
            extend_unique(&mut ex.warnings, &c.warnings);
        } else {
            index.insert(c.candidate_id.clone(), order.len());
            order.push(c);
        }
    }
    order
}

fn extend_unique<T: std::hash::Hash + Eq + Clone>(target: &mut Vec<T>, extra: &[T]) {
    let mut seen = HashSet::new();
    *target = target
        .iter()
        .chain(extra)
        .filter(|item| seen.insert(*item))
        .cloned()
        .collect();
}

fn now_iso8601() -> String {
    iso8601_utc(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    )
}

pub(crate) fn iso8601_utc(seconds: u64) -> String {
    let (days, rem) = (seconds / 86_400, seconds % 86_400);
    let (y, m, d) = civil_from_days(days as i64);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}+00:00",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}
