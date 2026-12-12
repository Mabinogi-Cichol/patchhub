use super::text::{
    date, find_ci, game_title, language, percent_decode, title_relevant, variant, versions,
    word_bounded_ci,
};
use crate::sources::{canonical, invalid, model::*, validate, Result};
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, PartialEq, Eq)]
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
        false,
        &[],
        None,
        None,
        None,
        CacheStatus::Fresh,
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
            let matched = [value, stripped.as_str()].into_iter().any(|v| {
                targets.contains(&validate::discovery_normal(v))
                    || (split_mode
                        && validate::split_names(v).into_iter().any(|p| {
                            targets.contains(&validate::normal(&p))
                                || targets.contains(&validate::discovery_normal(&p))
                        }))
            });
            matched
        })
}

fn matches_trusted_title(
    rule: &SourceRule,
    title: &str,
    alias_list: &[String],
    query: &QueryContext,
) -> bool {
    if !rule.official_title_match && query.related_dlc.is_empty() {
        return false;
    }
    let targets = collect_match_targets(
        std::iter::once(query.name.as_str())
            .chain(query.localized_name.as_deref())
            .chain(query.related_dlc.iter().filter_map(|d| d.name.as_deref())),
        rule.official_title_match,
    );
    candidate_matches_targets(title, alias_list, &targets, rule.official_title_match)
}

fn matched_dlc_for_candidate(
    rule: &SourceRule,
    ids: &[u32],
    title: &str,
    alias_list: &[String],
    query: &QueryContext,
) -> Option<u32> {
    if let Some(dlc) = query.related_dlc.iter().find(|d| ids.contains(&d.appid)) {
        return Some(dlc.appid);
    }
    let split = rule.official_title_match;
    let base = collect_match_targets(
        std::iter::once(query.name.as_str()).chain(query.localized_name.as_deref()),
        split,
    );
    if candidate_matches_targets(title, alias_list, &base, split) {
        return None;
    }
    for dlc in &query.related_dlc {
        if let Some(name) = dlc.name.as_deref() {
            let targets = collect_match_targets(std::iter::once(name), split);
            if candidate_matches_targets(title, alias_list, &targets, split) {
                return Some(dlc.appid);
            }
        }
    }
    None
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
    alias_list.retain(|a| !a.is_empty());
    let matched_dlc = matched_dlc_for_candidate(rule, ids, title, &alias_list, query);
    let has_ids = ids.contains(&appid) || matched_dlc.is_some_and(|dlc| ids.contains(&dlc));
    let trusted_title = matches_trusted_title(rule, title, &alias_list, query);
    if !has_ids
        && matched_dlc.is_none()
        && !trusted_title
        && !alias_list.iter().any(|a| title_relevant(a, query))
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
        match groups.iter().position(|e| e.0 == key) {
            Some(pos) => groups[pos].1.push(mirror.clone()),
            None => groups.push((key, vec![mirror.clone()])),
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
    let canon_page = canonical::canonical_page_url(page);
    let game_title_value = {
        let v = game_title(title);
        if !v.is_empty() {
            v
        } else {
            alias_list
                .first()
                .cloned()
                .unwrap_or_else(|| title.to_string())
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
            (Some(v), Some(f)) if !f.is_empty() => format!("{v}:{f}"),
            (Some(v), _) => v.clone(),
            (None, Some(f)) if !f.is_empty() => format!("page-unknown:{f}"),
            _ => "page-unknown".to_string(),
        };
        let identity = serde_json::json!([
            rule.id,
            canon_page,
            variant_str(variant),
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
            game_title: game_title_value.clone(),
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
            published_at: published_at.map(str::to_string),
            patch_updated_at: patch_updated_at.clone(),
            source_page: page.to_string(),
            upstream_page: upstream_page.clone(),
            mirrors: entries,
            format_reported: parse_format(reported),
            format_observed: parse_format(&observed),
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
    let filename = if mirror.format == "zip" || mirror.format == "exe" {
        let base = url::Url::parse(&mirror.url)
            .ok()
            .and_then(|u| u.path_segments()?.next_back().map(str::to_owned))
            .unwrap_or_default();
        Some(percent_decode(&base))
    } else {
        None
    };
    let version = filename.as_deref().filter(|f| !f.is_empty()).and_then(|f| {
        let found = versions(f);
        (found.len() == 1).then(|| found[0].clone())
    });
    GroupKey {
        languages,
        version,
        filename,
    }
}

fn observed_format(entries: &[Mirror]) -> String {
    let mut formats = Vec::new();
    for e in entries {
        if e.format != "web" && !formats.contains(&e.format) {
            formats.push(e.format.clone());
        }
    }
    match formats.len() {
        1 => formats[0].clone(),
        n if n > 1 => "mixed".into(),
        _ if entries.is_empty() => "unknown".into(),
        _ => "web".into(),
    }
}

fn parse_format(v: &str) -> ArtifactFormat {
    match v {
        "zip" => ArtifactFormat::Zip,
        "exe" => ArtifactFormat::Exe,
        "web" => ArtifactFormat::Web,
        "mixed" => ArtifactFormat::Mixed,
        _ => ArtifactFormat::Unknown,
    }
}

fn variant_str(v: Variant) -> &'static str {
    match v {
        Variant::Base => "base",
        Variant::Dlc => "dlc",
        Variant::Demo => "demo",
        Variant::Unknown => "unknown",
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
    for marker in ["GOG", "Android", "DLsite"] {
        let mut search = 0;
        while let Some(pos) = find_ci(&text[search..], marker) {
            let abs = search + pos;
            let rest = &text[abs + marker.len()..];
            let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
            if find_ci(line, "only").is_some() || line.contains("专用") || line.contains("專用")
            {
                return true;
            }
            search = abs + marker.len();
        }
    }
    false
}

pub fn validate_candidate(c: &SourceCandidate, rule: &SourceRule) -> Result<()> {
    if !c.candidate_id.strip_prefix("candidate-").is_some_and(|r| {
        r.len() == 24
            && r.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }) {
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
        if !matches!(m.format.as_str(), "zip" | "exe" | "web" | "unknown") {
            return Err(invalid("invalid_discovery_mirror"));
        }
        validate::navigation_url(&m.url).map_err(|_| invalid("invalid_discovery_url"))?;
    }
    if c.game_appid == Some(0) || c.parent_appid == Some(0) {
        return Err(invalid("invalid_discovery_appid"));
    }
    if matches!(
        c.match_basis,
        MatchBasis::Appid | MatchBasis::VerifiedAlias | MatchBasis::OfficialTitle
    ) && c.game_appid.is_none()
    {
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
    candidates
        .iter()
        .map(|orig| {
            let mut c = orig.clone();
            if c.game_appid.is_none() {
                let norm = validate::discovery_normal(&c.game_title);
                if let Some(id) = identities.iter().find(|i| {
                    i.aliases
                        .iter()
                        .any(|a| validate::discovery_normal(a) == norm)
                }) {
                    c.game_appid = Some(id.appid);
                    c.match_basis = MatchBasis::VerifiedAlias;
                    c.identity_evidence.push(IdentityEvidence {
                        kind: "verified_alias".into(),
                        appid: Some(id.appid),
                        page: Some(id.page.clone()),
                    });
                }
            }
            c
        })
        .collect()
}

pub fn merge_candidates(candidates: &[SourceCandidate]) -> Vec<SourceCandidate> {
    let mut order: Vec<SourceCandidate> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for c in candidates {
        if let Some(&pos) = index.get(&c.candidate_id) {
            let ex = &mut order[pos];
            extend_dedupe_json(&mut ex.provenance, &c.provenance);
            extend_dedupe_json(&mut ex.identity_evidence, &c.identity_evidence);
            extend_dedupe_json(&mut ex.warnings, &c.warnings);
        } else {
            index.insert(c.candidate_id.clone(), order.len());
            order.push(c.clone());
        }
    }
    order
}

fn extend_dedupe_json<T: serde::Serialize + Clone>(target: &mut Vec<T>, extra: &[T]) {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(target.len() + extra.len());
    for item in target.drain(..).chain(extra.iter().cloned()) {
        if seen.insert(canonical::canonical_string(&item).unwrap_or_default()) {
            out.push(item);
        }
    }
    *target = out;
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
