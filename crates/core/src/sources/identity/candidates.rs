use super::text::{
    date, find_ci, game_title, language, percent_decode, title_relevant, variant, versions,
    word_bounded_ci,
};
use crate::sources::{canonical, invalid, model::*, validate, Result};
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

// ---- candidate construction ----------------------------------------------

#[derive(Clone, PartialEq, Eq)]
struct GroupKey {
    languages: Vec<String>,
    version: Option<String>,
    filename: Option<String>,
}

/// Port of `discovery.py::_candidate`.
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
    build_candidates_with_download_group(
        rule, title, page, text, ids, aliases, reported, mirrors, query, false,
    )
}

pub(crate) fn build_candidates_from_detail(
    rule: &SourceRule,
    detail: &SourceDetail,
    ids: &[u32],
    query: &QueryContext,
) -> Vec<SourceCandidate> {
    build_candidates_from_detail_with_options(rule, detail, ids, query, None, CacheStatus::Fresh)
}

pub(crate) fn build_candidates_from_detail_with_options(
    rule: &SourceRule,
    detail: &SourceDetail,
    ids: &[u32],
    query: &QueryContext,
    observed_at: Option<String>,
    cache_status: CacheStatus,
) -> Vec<SourceCandidate> {
    if detail.published_at.as_deref() == Some("COMING SOON") {
        return Vec::new();
    }
    build_candidates_inner(
        rule,
        &detail.title,
        &detail.page,
        &detail.text,
        ids,
        &detail.aliases,
        detail.reported_format.as_deref().unwrap_or("unknown"),
        &detail.mirrors,
        query,
        detail.single_download_group,
        &detail.languages,
        detail.published_at.as_deref(),
        detail.upstream_page.as_deref(),
        observed_at.as_deref(),
        cache_status,
    )
}

fn collect_match_targets<'a>(
    names: impl Iterator<Item = &'a str>,
    split_mode: bool,
) -> HashSet<String> {
    let mut targets = HashSet::new();
    for name in names {
        let disc = validate::discovery_normal(name);
        if !disc.is_empty() {
            targets.insert(disc);
        }
        if split_mode {
            let norm = validate::normal(name);
            if !norm.is_empty() {
                targets.insert(norm);
            }
        }
    }
    targets
}

fn candidate_matches_targets(
    title: &str,
    alias_list: &[String],
    targets: &HashSet<String>,
    split_mode: bool,
) -> bool {
    if targets.is_empty() {
        return false;
    }
    std::iter::once(title)
        .chain(alias_list.iter().map(String::as_str))
        .any(|value| {
            let stripped = game_title(value);
            let matched = [value, stripped.as_str()].into_iter().any(|variant| {
                targets.contains(&validate::discovery_normal(variant))
                    || (split_mode
                        && validate::split_names(variant).into_iter().any(|part| {
                            targets.contains(&validate::normal(&part))
                                || targets.contains(&validate::discovery_normal(&part))
                        }))
            });
            matched
        })
}

/// Exact normalized base/DLC title match used to upgrade trusted publisher
/// candidates (`rule.official_title_match` or queries carrying Steam DLC context)
/// from `MatchBasis::Title` to `MatchBasis::OfficialTitle`.
fn matches_trusted_title(
    rule: &SourceRule,
    title: &str,
    alias_list: &[String],
    query: &QueryContext,
) -> bool {
    if !rule.official_title_match && query.related_dlc.is_empty() {
        return false;
    }
    let split_mode = rule.official_title_match;
    let targets = collect_match_targets(
        std::iter::once(query.name.as_str())
            .chain(query.localized_name.as_deref())
            .chain(
                query
                    .related_dlc
                    .iter()
                    .filter_map(|dlc| dlc.name.as_deref()),
            ),
        split_mode,
    );
    candidate_matches_targets(title, alias_list, &targets, split_mode)
}

fn matched_dlc_for_candidate(
    rule: &SourceRule,
    ids: &[u32],
    title: &str,
    alias_list: &[String],
    query: &QueryContext,
) -> Option<u32> {
    if let Some(dlc) = query
        .related_dlc
        .iter()
        .find(|dlc| ids.contains(&dlc.appid))
    {
        return Some(dlc.appid);
    }
    let split_mode = rule.official_title_match;
    let base_targets = collect_match_targets(
        std::iter::once(query.name.as_str()).chain(query.localized_name.as_deref()),
        split_mode,
    );
    if candidate_matches_targets(title, alias_list, &base_targets, split_mode) {
        return None;
    }
    for dlc in &query.related_dlc {
        if let Some(name) = dlc.name.as_deref() {
            let dlc_targets = collect_match_targets(std::iter::once(name), split_mode);
            if candidate_matches_targets(title, alias_list, &dlc_targets, split_mode) {
                return Some(dlc.appid);
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn build_candidates_with_download_group(
    rule: &SourceRule,
    title: &str,
    page: &str,
    text: &str,
    ids: &[u32],
    aliases: &[String],
    reported: &str,
    mirrors: &[Mirror],
    query: &QueryContext,
    single_download_group: bool,
) -> Vec<SourceCandidate> {
    build_candidates_inner(
        rule,
        title,
        page,
        text,
        ids,
        aliases,
        reported,
        mirrors,
        query,
        single_download_group,
        &[],
        None,
        None,
        None,
        CacheStatus::Fresh,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_candidates_inner(
    rule: &SourceRule,
    title: &str,
    page: &str,
    text: &str,
    ids: &[u32],
    aliases: &[String],
    reported: &str,
    mirrors: &[Mirror],
    query: &QueryContext,
    single_download_group: bool,
    explicit_languages: &[String],
    published_at: Option<&str>,
    explicit_upstream_page: Option<&str>,
    observed_at: Option<&str>,
    cache_status: CacheStatus,
) -> Vec<SourceCandidate> {
    let appid = query.appid;
    let mut alias_list: Vec<String> = if aliases.is_empty() {
        vec![game_title(title)]
    } else {
        aliases.to_vec()
    };
    alias_list.retain(|alias| !alias.is_empty());
    let matched_dlc = matched_dlc_for_candidate(rule, ids, title, &alias_list, query);
    let has_ids = ids.contains(&appid) || matched_dlc.is_some_and(|dlc| ids.contains(&dlc));
    let trusted_title = matches_trusted_title(rule, title, &alias_list, query);
    if !has_ids
        && matched_dlc.is_none()
        && !trusted_title
        && !alias_list.iter().any(|alias| title_relevant(alias, query))
    {
        return Vec::new();
    }
    let variant = if matched_dlc.is_some() {
        Variant::Dlc
    } else {
        variant(title)
    };
    let requires_dlc = matched_dlc.map(|dlc| vec![dlc]);
    if variant == Variant::Demo || (!has_ids && gog_only(text)) {
        return Vec::new();
    }
    let platforms: Vec<String> = if has_ids
        || (rule.official_title_match && trusted_title)
        || word_bounded_ci(text, "steam")
    {
        vec!["steam".to_string()]
    } else {
        Vec::new()
    };
    let all_versions = versions(text);

    let mut groups: Vec<(GroupKey, Vec<Mirror>)> = Vec::new();
    for mirror in mirrors {
        let key = if single_download_group {
            GroupKey {
                languages: Vec::new(),
                version: None,
                filename: None,
            }
        } else {
            mirror_key(mirror)
        };
        match groups.iter().position(|entry| entry.0 == key) {
            Some(position) => groups[position].1.push(mirror.clone()),
            None => groups.push((key, vec![mirror.clone()])),
        }
    }
    let unversioned: Vec<GroupKey> = groups
        .iter()
        .filter(|entry| entry.0.version.is_none() && entry.0.filename.is_none())
        .map(|entry| entry.0.clone())
        .collect();
    let versioned_count = groups.len() - unversioned.len();
    if versioned_count == 1 && !unversioned.is_empty() {
        let versioned_key = groups
            .iter()
            .find(|entry| !(entry.0.version.is_none() && entry.0.filename.is_none()))
            .map(|entry| entry.0.clone());
        if let Some(versioned_key) = versioned_key {
            for key in unversioned {
                let position = groups.iter().position(|entry| entry.0 == key);
                if let Some(position) = position {
                    let (_, mut entries) = groups.remove(position);
                    let target = groups.iter().position(|entry| entry.0 == versioned_key);
                    if let Some(target) = target {
                        groups[target].1.append(&mut entries);
                    }
                }
            }
        }
    }
    if groups.is_empty() {
        groups.push((
            GroupKey {
                languages: Vec::new(),
                version: (all_versions.len() == 1).then(|| all_versions[0].clone()),
                filename: None,
            },
            Vec::new(),
        ));
    }

    let mut result = Vec::new();
    for (key, entries) in groups {
        let mut version = key.version.clone();
        if version.is_none() && all_versions.len() == 1 {
            version = Some(all_versions[0].clone());
        }
        let mut group_languages = key.languages.clone();
        if group_languages.is_empty() {
            if !explicit_languages.is_empty() {
                group_languages = explicit_languages.to_vec();
            } else if !single_download_group {
                group_languages = language(text);
            }
        }
        let observed = observed_format(&entries);
        let mut warnings = Vec::new();
        if !matches!(reported, "unknown" | "web")
            && !matches!(observed.as_str(), "unknown" | "web")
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
            (Some(version), Some(filename)) if !filename.is_empty() => {
                format!("{version}:{filename}")
            }
            (Some(version), _) => version.clone(),
            (None, Some(filename)) if !filename.is_empty() => {
                format!("page-unknown:{filename}")
            }
            _ => "page-unknown".to_string(),
        };
        let identity = serde_json::Value::Array(vec![
            serde_json::Value::String(rule.id.clone()),
            serde_json::Value::String(canonical::canonical_page_url(page)),
            serde_json::Value::String(variant_str(variant).to_string()),
            serde_json::Value::Array(
                group_languages
                    .iter()
                    .cloned()
                    .map(serde_json::Value::String)
                    .collect(),
            ),
            serde_json::Value::String(version_identity.clone()),
        ]);
        let candidate_id = canonical::candidate_id(&identity);

        let game_title_value = {
            let value = game_title(title);
            if !value.is_empty() {
                value
            } else if let Some(first) = alias_list.first() {
                first.clone()
            } else {
                title.to_string()
            }
        };
        let (game_appid, parent_appid, match_basis) = if has_ids {
            (
                Some(appid),
                (variant == Variant::Dlc).then_some(appid),
                MatchBasis::Appid,
            )
        } else if trusted_title {
            (
                Some(appid),
                (variant == Variant::Dlc).then_some(appid),
                MatchBasis::OfficialTitle,
            )
        } else {
            (None, None, MatchBasis::Title)
        };
        let mut candidate = SourceCandidate {
            parser_fingerprint: None,
            candidate_id,
            source_id: rule.id.clone(),
            source_record_id: canonical::canonical_page_url(page),
            game_appid,
            parent_appid,
            aliases: alias_list.clone(),
            game_title: game_title_value,
            patch_title: title.to_string(),
            variant,
            requires_dlc: requires_dlc.clone(),
            excludes_dlc: None,
            platforms: platforms.clone(),
            patch_kind: "adult_content".to_string(),
            languages: group_languages.clone(),
            version_raw: version.clone(),
            version_evidence: all_versions.clone(),
            version_identity,
            published_at: published_at.map(str::to_string),
            patch_updated_at: if find_ci(text, "updated").is_some() || text.contains("更新") {
                date(text)
            } else {
                None
            },
            source_page: page.to_string(),
            upstream_page: explicit_upstream_page
                .map(str::to_string)
                .or_else(|| (rule.role != SourceRole::FallbackIndexer).then(|| page.to_string())),
            mirrors: entries.clone(),
            format_reported: parse_format(reported),
            format_observed: parse_format(&observed),
            capability: Capability::DiscoverOnly,
            identity_evidence: if has_ids {
                vec![IdentityEvidence {
                    kind: "steam_appid".to_string(),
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
    let artifact = mirror.format == "zip" || mirror.format == "exe";
    let filename = if artifact {
        let parsed = url::Url::parse(&mirror.url);
        let base = parsed
            .as_ref()
            .ok()
            .and_then(|url| url.path_segments()?.next_back())
            .unwrap_or_default();
        Some(percent_decode(base))
    } else {
        None
    };
    let version = match &filename {
        Some(filename) if !filename.is_empty() => {
            let found = versions(filename);
            if found.len() == 1 {
                Some(found[0].clone())
            } else {
                None
            }
        }
        _ => None,
    };
    GroupKey {
        languages,
        version,
        filename,
    }
}

fn observed_format(entries: &[Mirror]) -> String {
    let mut formats: Vec<String> = Vec::new();
    for entry in entries {
        if entry.format != "web" && !formats.contains(&entry.format) {
            formats.push(entry.format.clone());
        }
    }
    match formats.len() {
        1 => formats[0].clone(),
        count if count > 1 => "mixed".to_string(),
        _ if entries.is_empty() => "unknown".to_string(),
        _ => "web".to_string(),
    }
}

fn parse_format(value: &str) -> ArtifactFormat {
    match value {
        "zip" => ArtifactFormat::Zip,
        "exe" => ArtifactFormat::Exe,
        "web" => ArtifactFormat::Web,
        "mixed" => ArtifactFormat::Mixed,
        _ => ArtifactFormat::Unknown,
    }
}

fn variant_str(variant: Variant) -> &'static str {
    match variant {
        Variant::Base => "base",
        Variant::Dlc => "dlc",
        Variant::Demo => "demo",
        Variant::Unknown => "unknown",
    }
}

fn dlc_conditions_unknown(text: &str) -> bool {
    dlc_line_condition(text, &["没", "沒", "未"])
}

/// Shared `(?:markers).*?(?:购买|購買).*?DLC` matcher (`.*?` stays on one line).
fn dlc_line_condition(text: &str, markers: &[&str]) -> bool {
    for marker in markers {
        let mut search = 0;
        while let Some(position) = text[search..].find(marker) {
            let absolute = search + position;
            let rest = &text[absolute + marker.len()..];
            let line_end = rest.find('\n').unwrap_or(rest.len());
            let line = &rest[..line_end];
            if let Some(buy) = find_buy(line) {
                if find_ci(&line[buy..], "DLC").is_some() {
                    return true;
                }
            }
            search = absolute + marker.len();
        }
    }
    if let Some(position) = find_ci(text, "without") {
        let rest = &text[position..];
        let line_end = rest.find('\n').unwrap_or(rest.len());
        if find_ci(&rest[..line_end], "DLC").is_some() {
            return true;
        }
    }
    false
}

fn find_buy(text: &str) -> Option<usize> {
    text.find("购买").or_else(|| text.find("購買"))
}

fn gog_only(text: &str) -> bool {
    for marker in ["GOG", "Android", "DLsite"] {
        let mut search = 0;
        while let Some(position) = find_ci(&text[search..], marker) {
            let absolute = search + position;
            let rest = &text[absolute + marker.len()..];
            let line_end = rest.find('\n').unwrap_or(rest.len());
            let line = &rest[..line_end];
            if find_ci(line, "only").is_some() || line.contains("专用") || line.contains("專用")
            {
                return true;
            }
            search = absolute + marker.len();
        }
    }
    false
}

// ---- validate / enrich / merge / fallback --------------------------------

/// Port of `discovery.py::validate_candidate` for a single candidate.
pub fn validate_candidate(candidate: &SourceCandidate, rule: &SourceRule) -> Result<()> {
    if !valid_candidate_id(&candidate.candidate_id) {
        return Err(invalid("invalid_discovery_candidate"));
    }
    for value in [
        &candidate.source_id,
        &candidate.source_record_id,
        &candidate.game_title,
        &candidate.patch_title,
        &candidate.version_identity,
    ] {
        if value.is_empty() || value.chars().count() > 2048 {
            return Err(invalid("invalid_discovery_text"));
        }
    }
    for values in [
        &candidate.aliases,
        &candidate.languages,
        &candidate.platforms,
        &candidate.warnings,
        &candidate.version_evidence,
    ] {
        if values.iter().any(|value| value.chars().count() > 1024) {
            return Err(invalid("invalid_discovery_list"));
        }
    }
    for values in [&candidate.requires_dlc, &candidate.excludes_dlc]
        .into_iter()
        .flatten()
    {
        if values.contains(&0) {
            return Err(invalid("invalid_discovery_dlc"));
        }
    }
    if candidate.source_id != rule.id {
        return Err(invalid("invalid_discovery_source"));
    }
    validate::allowed_url(&candidate.source_page, &rule.page_hosts, false)
        .map_err(|_| invalid("invalid_discovery_url"))?;
    if let Some(upstream) = &candidate.upstream_page {
        if !upstream.is_empty() {
            validate::navigation_url(upstream).map_err(|_| invalid("invalid_discovery_url"))?;
        }
    }
    for mirror in &candidate.mirrors {
        if !matches!(mirror.format.as_str(), "zip" | "exe" | "web" | "unknown") {
            return Err(invalid("invalid_discovery_mirror"));
        }
        validate::navigation_url(&mirror.url).map_err(|_| invalid("invalid_discovery_url"))?;
    }
    if candidate.game_appid == Some(0) || candidate.parent_appid == Some(0) {
        return Err(invalid("invalid_discovery_appid"));
    }
    if matched_basis(candidate.match_basis) && candidate.game_appid.is_none() {
        return Err(invalid("invalid_discovery_identity"));
    }
    Ok(())
}

fn valid_candidate_id(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("candidate-") else {
        return false;
    };
    rest.len() == 24
        && rest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A verified upstream identity used to enrich title-only candidates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub appid: u32,
    pub page: String,
    pub aliases: Vec<String>,
}

/// Port of `discovery.py::enrich_candidates`.
pub fn enrich_candidates(
    candidates: &[SourceCandidate],
    identities: &[Identity],
) -> Vec<SourceCandidate> {
    let mut result = Vec::new();
    for original in candidates {
        let mut candidate = original.clone();
        if candidate.game_appid.is_none() {
            for identity in identities {
                let alias_set: HashSet<String> = identity
                    .aliases
                    .iter()
                    .map(|alias| validate::discovery_normal(alias))
                    .collect();
                if alias_set.contains(&validate::discovery_normal(&candidate.game_title)) {
                    candidate.game_appid = Some(identity.appid);
                    candidate.match_basis = MatchBasis::VerifiedAlias;
                    candidate.identity_evidence.push(IdentityEvidence {
                        kind: "verified_alias".to_string(),
                        appid: Some(identity.appid),
                        page: Some(identity.page.clone()),
                    });
                    break;
                }
            }
        }
        result.push(candidate);
    }
    result
}

/// Port of `discovery.py::merge_candidates`: dedupe by `candidate_id`, unioning
/// `provenance`/`identity_evidence`/`warnings` (sorted-JSON dedupe).
pub fn merge_candidates(candidates: &[SourceCandidate]) -> Vec<SourceCandidate> {
    let mut order: Vec<SourceCandidate> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for candidate in candidates {
        if let Some(&position) = index.get(&candidate.candidate_id) {
            let existing = &mut order[position];
            let mut provenance = existing.provenance.clone();
            provenance.extend(candidate.provenance.iter().cloned());
            existing.provenance = dedupe_json(provenance);
            let mut evidence = existing.identity_evidence.clone();
            evidence.extend(candidate.identity_evidence.iter().cloned());
            existing.identity_evidence = dedupe_json(evidence);
            let mut warnings = existing.warnings.clone();
            warnings.extend(candidate.warnings.iter().cloned());
            existing.warnings = dedupe_json(warnings);
        } else {
            index.insert(candidate.candidate_id.clone(), order.len());
            order.push(candidate.clone());
        }
    }
    order
}

fn dedupe_json<T: serde::Serialize + Clone>(items: Vec<T>) -> Vec<T> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let key = canonical::canonical_string(&item).unwrap_or_default();
        if seen.insert(key) {
            out.push(item);
        }
    }
    out
}

fn matched_basis(basis: MatchBasis) -> bool {
    matches!(
        basis,
        MatchBasis::Appid | MatchBasis::VerifiedAlias | MatchBasis::OfficialTitle
    )
}

fn now_iso8601() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    iso8601_utc(seconds)
}

pub(crate) fn iso8601_utc(seconds: u64) -> String {
    let days = seconds / 86_400;
    let remainder = seconds % 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}+00:00",
        year,
        month,
        day,
        remainder / 3600,
        (remainder % 3600) / 60,
        remainder % 60
    )
}

/// Howard Hinnant's `civil_from_days` (days since 1970-01-01).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}
