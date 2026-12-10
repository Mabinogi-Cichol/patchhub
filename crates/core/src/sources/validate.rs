//! Pure (no IO) validation and URL / host / name primitives.
//!
//! Faithful ports of `sources.py::_validate_rule`, `_validate_entries`,
//! `_validate_candidates`, `_validate_overrides`, `_host`, `_allowed_url`,
//! `_normal` and `_split_names` (design §2.6, §8). Every failure uses the
//! frozen `invalid_*` / `*_source*` error codes.

use super::invalid;
use super::model::*;
use std::collections::HashSet;
use std::io;

// ---- URL / host ----------------------------------------------------------

/// Port of `sources.py::_host`.
pub fn host(value: &str) -> io::Result<String> {
    let valid_chars = value
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-');
    if value.is_empty() || !valid_chars {
        return Err(invalid("invalid_source_host"));
    }
    if !value.contains('.')
        || value.starts_with('.')
        || value.ends_with('.')
        || value.contains("..")
        || value == "localhost"
        || value.ends_with(".localhost")
        || value.ends_with(".local")
    {
        return Err(invalid("invalid_source_host"));
    }
    if is_ip_address(value) {
        return Err(invalid("invalid_source_host"));
    }
    Ok(value.to_string())
}

/// Mirrors `ipaddress.ip_address` for the strings `_host` can reach: the caller's
/// regex already rejects `:`, so only dotted-quad IPv4 matters. A leading-zero
/// dotted quad is not a valid IPv4 address in the stdlib, so it is treated as a
/// hostname (and accepted by [`host`]).
pub(super) fn is_ip_address(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    parts.iter().all(|part| {
        !part.is_empty()
            && part.len() <= 3
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'))
            && part.parse::<u16>().is_ok_and(|octet| octet <= 255)
    })
}

/// Port of `sources.py::_allowed_url`.
///
/// `download` marks a download URL: such a URL must not carry a fragment, whose
/// presence would make the response identity ambiguous. The path extension is
/// not admission evidence; the downloaded bytes are validated as an archive.
pub fn allowed_url(url: &str, hosts: &[String], download: bool) -> io::Result<String> {
    if url.is_empty() || url != url.trim() || url.chars().any(|c| (c as u32) < 33) {
        return Err(invalid("invalid_source_url"));
    }
    let parsed = url::Url::parse(url).map_err(|_| invalid("invalid_source_url"))?;
    let authority = url.split_once("://").map(|(_, rest)| rest).unwrap_or("");
    let has_raw_path = authority
        .find('/')
        .is_some_and(|slash| !authority[..slash].contains(['?', '#']));
    let raw_authority = authority.split(['/', '?', '#']).next().unwrap_or_default();
    let raw_host = raw_authority
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default();
    let hostname_allowed = parsed.host_str().is_some_and(|name| {
        raw_host.eq_ignore_ascii_case(name) && hosts.iter().any(|host| host == name)
    });
    if parsed.scheme() != "https"
        || !hostname_allowed
        || !parsed.username().is_empty()
        || parsed
            .password()
            .is_some_and(|password| !password.is_empty())
        || !matches!(parsed.port(), None | Some(443))
        || !has_raw_path
        || (download
            && parsed
                .fragment()
                .is_some_and(|fragment| !fragment.is_empty()))
    {
        return Err(invalid("invalid_source_url"));
    }
    Ok(url.trim().to_string())
}

/// Port of `sources.py::SourceRegistry._navigation_url`.
pub fn navigation_url(url: &str) -> io::Result<String> {
    let parsed = url::Url::parse(url).map_err(|_| invalid("invalid_source_url"))?;
    let hostname = parsed.host_str().unwrap_or_default();
    let host = host(hostname)?;
    allowed_url(url, &[host], false)
}

// ---- names ---------------------------------------------------------------

use unicode_general_category::{get_general_category, GeneralCategory};
use unicode_normalization::UnicodeNormalization;

/// `unicodedata.normalize("NFKC", text).casefold()`.
fn normal_form(text: &str) -> String {
    let nfkc: String = text.nfkc().collect();
    caseless::default_case_fold_str(&nfkc)
}

fn is_letter_or_number(c: char) -> bool {
    matches!(
        get_general_category(c),
        GeneralCategory::UppercaseLetter
            | GeneralCategory::LowercaseLetter
            | GeneralCategory::TitlecaseLetter
            | GeneralCategory::ModifierLetter
            | GeneralCategory::OtherLetter
            | GeneralCategory::DecimalNumber
            | GeneralCategory::LetterNumber
            | GeneralCategory::OtherNumber
    )
}

/// Port of `sources.py::_normal`: NFKC, casefold, `+` -> `"plus"`, keep only
/// Unicode Letter/Number categories.
pub fn normal(text: &str) -> String {
    normal_form(text)
        .replace('+', "plus")
        .chars()
        .filter(|c| is_letter_or_number(*c))
        .collect()
}

/// Port of `discovery.py::_normal`: NFKC, casefold, keep `+` and Letter/Number.
pub fn discovery_normal(text: &str) -> String {
    normal_form(text)
        .chars()
        .filter(|c| *c == '+' || is_letter_or_number(*c))
        .collect()
}

/// Port of `sources.py::_split_names`.
pub fn split_names(title: &str) -> Vec<String> {
    let mut values = vec![title.to_string()];
    if title.contains(" / ") {
        values.extend(title.split(" / ").map(|part| part.trim().to_string()));
    }
    values.retain(|value| !value.is_empty());
    values
}

// ---- rules ---------------------------------------------------------------

pub(crate) fn valid_source_id(value: &str) -> bool {
    let mut bytes = value.bytes();
    if !matches!(bytes.next(), Some(first) if first.is_ascii_lowercase()) {
        return false;
    }
    value.len() <= 48 && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(crate) fn valid_adapter_id(value: &str) -> bool {
    let mut bytes = value.bytes();
    if !matches!(bytes.next(), Some(first) if first.is_ascii_lowercase()) {
        return false;
    }
    value.len() <= 48 && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub fn generate_source_id(primary_host: &str, existing_ids: &HashSet<String>) -> String {
    let lower = primary_host.trim().to_ascii_lowercase();
    let stripped = lower
        .strip_prefix("www.")
        .filter(|rest| !rest.is_empty())
        .unwrap_or(&lower);
    let mut slug = String::new();
    let mut last_dash = true;
    for byte in stripped.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() {
            slug.push(byte as char);
            last_dash = false;
        } else if !last_dash {
            slug.push('-');
            last_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        slug = "custom".to_string();
    } else if !slug.as_bytes()[0].is_ascii_lowercase() {
        slug.insert_str(0, "s-");
    }
    if slug.len() > 48 {
        slug.truncate(48);
        while slug.ends_with('-') {
            slug.pop();
        }
        if slug.is_empty() {
            slug = "custom".to_string();
        }
    }
    if !existing_ids.contains(&slug) {
        return slug;
    }
    for index in 2_usize.. {
        let suffix = format!("-{index}");
        let max_prefix = 48 - suffix.len();
        let prefix = slug[..slug.len().min(max_prefix)].trim_end_matches('-');
        let prefix = if prefix.is_empty() { "s" } else { prefix };
        let candidate = format!("{prefix}{suffix}");
        if !existing_ids.contains(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

/// Validates script `meta` and builds a canonical [`SourceRule`] alongside the
/// default display name for local `settings.names` initialization.
pub fn build_rule_from_meta(
    id: String,
    adapter: String,
    enabled: bool,
    meta: &ScriptMeta,
    role: SourceRole,
    script: ScriptDescriptor,
) -> io::Result<(SourceRule, String)> {
    if !valid_source_id(&id) {
        return Err(invalid("invalid_source_id"));
    }
    if !valid_adapter_id(&adapter) {
        return Err(invalid("unsupported_source_adapter"));
    }
    let priority = meta.priority.unwrap_or(100);
    if !(0..=1000).contains(&priority) {
        return Err(invalid("invalid_source_rule"));
    }
    if meta.pages.is_empty() {
        return Err(invalid("invalid_source_pages"));
    }
    let page_hosts = match &meta.page_hosts {
        Some(hosts) if !hosts.is_empty() => {
            let mut deduped = Vec::new();
            for value in hosts {
                let valid = host(value)?;
                if !deduped.contains(&valid) {
                    deduped.push(valid);
                }
            }
            deduped
        }
        _ => {
            let mut derived = Vec::new();
            for page in &meta.pages {
                let parsed = url::Url::parse(page).map_err(|_| invalid("invalid_source_url"))?;
                let hostname = parsed
                    .host_str()
                    .ok_or_else(|| invalid("invalid_source_url"))?;
                let valid = host(hostname)?;
                if !derived.contains(&valid) {
                    derived.push(valid);
                }
            }
            if derived.is_empty() {
                return Err(invalid("invalid_source_hosts"));
            }
            derived
        }
    };
    for page in &meta.pages {
        allowed_url(page, &page_hosts, false)?;
    }
    if role == SourceRole::FallbackIndexer
        && (!meta.download_hosts.is_empty() || meta.official_title_match)
    {
        return Err(invalid("invalid_source_rule"));
    }
    let mut download_hosts = Vec::new();
    for value in &meta.download_hosts {
        let valid = host(value)?;
        if !download_hosts.contains(&valid) {
            download_hosts.push(valid);
        }
    }
    let default_name = match &meta.name {
        Some(name) => {
            let trimmed = name.trim();
            if trimmed.is_empty() || name.len() > 128 {
                return Err(invalid("invalid_source_name"));
            }
            trimmed.to_string()
        }
        None => page_hosts[0].clone(),
    };
    Ok((
        SourceRule {
            id,
            adapter,
            role,
            official_title_match: meta.official_title_match,
            priority: priority as u16,
            enabled,
            pages: meta.pages.clone(),
            page_hosts,
            download_hosts,
            script: Some(script),
        },
        default_name,
    ))
}

/// Port of `sources.py::_validate_entries`.
pub fn validate_entries(
    source: &SourceRule,
    entries: &[SourceEntry],
) -> io::Result<Vec<SourceEntry>> {
    if entries.is_empty() {
        return Err(invalid("empty_or_oversized_source"));
    }
    let mut clean = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.title.trim().is_empty() {
            return Err(invalid("invalid_source_entry"));
        }
        // `aliases` is already `Vec<String>`; Python's element type check cannot fail.
        let mut item = entry.clone();
        item.url = allowed_url(&entry.url, &source.download_hosts, true)?;
        item.source_page = allowed_url(&entry.source_page, &source.page_hosts, false)?;
        if entry.language.trim().is_empty() {
            return Err(invalid("invalid_source_language"));
        }
        if entry.appid == Some(0) {
            return Err(invalid("invalid_source_appid"));
        }
        if let Some(date) = &entry.date {
            item.date = Some(normalize_date(date)?);
        }
        clean.push(item);
    }
    Ok(clean)
}

pub(crate) fn normalize_date(raw: &str) -> io::Result<String> {
    let stripped = raw.trim();
    let value = if stripped.to_uppercase() == "COMING SOON" {
        String::from("COMING SOON")
    } else {
        stripped.to_string()
    };
    if value == "COMING SOON" {
        return Ok(value);
    }
    let parts: Vec<&str> = value.split('/').collect();
    if parts.len() != 3
        || !is_digits(parts[0], 4, 4)
        || !is_digits(parts[1], 1, 2)
        || !is_digits(parts[2], 1, 2)
    {
        return Err(invalid("invalid_source_date"));
    }
    let year: u32 = parts[0]
        .parse()
        .map_err(|_| invalid("invalid_source_date"))?;
    let month: u32 = parts[1]
        .parse()
        .map_err(|_| invalid("invalid_source_date"))?;
    let day: u32 = parts[2]
        .parse()
        .map_err(|_| invalid("invalid_source_date"))?;
    if !valid_ymd(year, month, day) {
        return Err(invalid("invalid_source_date"));
    }
    Ok(value)
}

fn is_digits(value: &str, minimum: usize, maximum: usize) -> bool {
    (minimum..=maximum).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn valid_ymd(year: u32, month: u32, day: u32) -> bool {
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return false;
    }
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    day <= days_in_month
}

// ---- candidates ----------------------------------------------------------

fn valid_candidate_id(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("candidate-") else {
        return false;
    };
    rest.len() == 24
        && rest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Port of `sources.py::SourceRegistry._validate_candidates`.
pub fn validate_candidates(
    rule: &SourceRule,
    appid: u32,
    candidates: &[SourceCandidate],
) -> io::Result<Vec<SourceCandidate>> {
    for candidate in candidates {
        if !valid_candidate_id(&candidate.candidate_id)
            || candidate.source_id != rule.id
            || candidate.capability != Capability::DiscoverOnly
        {
            return Err(invalid("invalid_discovery_candidate"));
        }
        if candidate.game_appid.is_some_and(|value| value != appid) {
            return Err(invalid("invalid_discovery_identity"));
        }
        if matches!(
            candidate.match_basis,
            MatchBasis::Appid | MatchBasis::VerifiedAlias | MatchBasis::OfficialTitle
        ) && candidate.game_appid != Some(appid)
        {
            return Err(invalid("invalid_discovery_identity"));
        }
        for title in [&candidate.game_title, &candidate.patch_title] {
            if title.trim().is_empty() || title.len() > 1024 {
                return Err(invalid("invalid_discovery_candidate"));
            }
        }
        for list in [
            &candidate.aliases,
            &candidate.languages,
            &candidate.warnings,
        ] {
            if list.iter().any(|item| item.len() > 1024) {
                return Err(invalid("invalid_discovery_candidate"));
            }
        }
        for list in [&candidate.requires_dlc, &candidate.excludes_dlc] {
            // u32 cannot exceed the Python 9999999999 ceiling, so only zero is invalid.
            if list.as_ref().is_some_and(|values| values.contains(&0)) {
                return Err(invalid("invalid_discovery_candidate"));
            }
        }
        allowed_url(&candidate.source_page, &rule.page_hosts, false)?;
        if let Some(upstream) = &candidate.upstream_page {
            if !upstream.is_empty() {
                navigation_url(upstream)?;
            }
        }
        for mirror in &candidate.mirrors {
            navigation_url(&mirror.url)?;
        }
        for evidence in &candidate.identity_evidence {
            if let Some(page) = &evidence.page {
                if !page.is_empty() {
                    navigation_url(page)?;
                }
            }
        }
        for evidence in &candidate.provenance {
            if !evidence.page.is_empty() {
                navigation_url(&evidence.page)?;
            }
        }
        for evidence in &candidate.related_index_pages {
            if !evidence.page.is_empty() {
                navigation_url(&evidence.page)?;
            }
        }
    }
    Ok(candidates.to_vec())
}

// ---- overrides -----------------------------------------------------------

fn valid_game_appid(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 10
        && value.bytes().all(|b| b.is_ascii_digit())
        && !value.starts_with('0')
}

/// Structural validation of a parsed [`Overrides`] (port of the `sources.py`
/// `_reload` games validation). Cross-rule uniqueness against builtins and
/// enabled-flag merging are enforced by the registry merge (later task).
pub fn validate_overrides(overrides: &Overrides) -> io::Result<()> {
    let mut ids = HashSet::new();
    for rule in &overrides.added {
        if !valid_source_id(&rule.id) || !ids.insert(rule.id.as_str()) {
            return Err(invalid("invalid_source_overrides"));
        }
    }
    for (appid, choices) in &overrides.games {
        if !valid_game_appid(appid) {
            return Err(invalid("invalid_source_overrides"));
        }
        for source_id in choices.keys() {
            if !valid_source_id(source_id) {
                return Err(invalid("invalid_source_overrides"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> ScriptMeta {
        ScriptMeta {
            name: Some("Example".into()),
            role: None,
            pages: vec!["https://example.com/".into()],
            page_hosts: Some(vec!["example.com".into()]),
            download_hosts: vec!["download.example.com".into()],
            priority: None,
            official_title_match: false,
        }
    }
    fn desc() -> ScriptDescriptor {
        ScriptDescriptor {
            api_version: 1,
            sha256: "a".repeat(64),
        }
    }
    fn entry() -> SourceEntry {
        SourceEntry {
            title: "Game".into(),
            aliases: vec![],
            url: "https://download.example.com/patch.zip".into(),
            source_page: "https://example.com/game/".into(),
            language: "en".into(),
            date: Some("2024/1/2".into()),
            appid: Some(42),
        }
    }

    #[test]
    fn meta_building_source_ids_and_builtin_rules() {
        let mut m = meta();
        m.page_hosts = None;
        m.name = None;
        m.pages = vec![
            "https://sub.example.com/list".into(),
            "https://sub.example.com/extra".into(),
            "https://other.example.com/".into(),
        ];
        let (r, def_name) = build_rule_from_meta(
            "sub-example-com".into(),
            "lua".into(),
            true,
            &m,
            SourceRole::Publisher,
            desc(),
        )
        .unwrap();
        assert_eq!(
            (
                r.role,
                r.official_title_match,
                r.priority,
                r.page_hosts.as_slice(),
                def_name.as_str()
            ),
            (
                SourceRole::Publisher,
                false,
                100,
                &[
                    "sub.example.com".to_string(),
                    "other.example.com".to_string()
                ][..],
                "sub.example.com"
            )
        );

        let mut d = meta();
        d.download_hosts.clear();
        let (r, _) = build_rule_from_meta(
            "hgamer".into(),
            "hgamer_html".into(),
            true,
            &d,
            SourceRole::FallbackIndexer,
            desc(),
        )
        .unwrap();
        assert!(r.role == SourceRole::FallbackIndexer && !r.official_title_match);

        for (id, adp, role, mutator, err) in [
            (
                "Bad",
                "lua",
                SourceRole::Publisher,
                None::<fn(&mut ScriptMeta)>,
                "invalid_source_id",
            ),
            (
                "good",
                "bad!",
                SourceRole::Publisher,
                None,
                "unsupported_source_adapter",
            ),
            (
                "fb",
                "lua",
                SourceRole::FallbackIndexer,
                Some(
                    (|m: &mut ScriptMeta| m.download_hosts = vec!["dl.example.com".into()])
                        as fn(&mut ScriptMeta),
                ),
                "invalid_source_rule",
            ),
            (
                "fb",
                "lua",
                SourceRole::FallbackIndexer,
                Some(|m: &mut ScriptMeta| {
                    m.official_title_match = true;
                    m.download_hosts.clear();
                }),
                "invalid_source_rule",
            ),
            (
                "example",
                "lua",
                SourceRole::Publisher,
                Some(|m: &mut ScriptMeta| m.pages.clear()),
                "invalid_source_pages",
            ),
            (
                "example",
                "lua",
                SourceRole::Publisher,
                Some(|m: &mut ScriptMeta| m.name = Some("   ".into())),
                "invalid_source_name",
            ),
        ] {
            let mut m = meta();
            if let Some(f) = mutator {
                f(&mut m);
            }
            assert_eq!(
                build_rule_from_meta(id.into(), adp.into(), true, &m, role, desc())
                    .unwrap_err()
                    .to_string(),
                err
            );
        }

        let mut used = HashSet::new();
        for (h, exp) in [
            ("www.patch.moe", "patch-moe"),
            ("www.patch.moe", "patch-moe-2"),
            ("www.patch.moe", "patch-moe-3"),
            ("123site.example", "s-123site-example"),
        ] {
            let g = generate_source_id(h, &used);
            assert_eq!(g, exp);
            used.insert(g);
        }
        let long_h = format!("{}.example.com", "a".repeat(60));
        let g1 = generate_source_id(&long_h, &used);
        assert!(g1.len() <= 48 && valid_source_id(&g1));
        used.insert(g1);
        let g2 = generate_source_id(&long_h, &used);
        assert!(g2.ends_with("-2") && g2.len() <= 48 && valid_source_id(&g2));

        let builtins =
            crate::sources::builtin::load_rules(crate::sources::DEFAULT_RULES_JSON).unwrap();
        assert_eq!(builtins.len(), 5);
        let pm = builtins.iter().find(|b| b.rule.id == "patchmoe").unwrap();
        let hg = builtins.iter().find(|b| b.rule.id == "hgamer").unwrap();
        assert!(pm.rule.official_title_match && pm.default_name == "Shiravune");
        assert!(
            hg.rule.role == SourceRole::FallbackIndexer
                && !hg.rule.official_title_match
                && hg.rule.download_hosts.is_empty()
        );
    }

    #[test]
    fn hosts_urls_entries_normalization_and_overrides() {
        for ok_h in ["example.com", "999.1.1.1", "01.2.3.4", "1.2.3"] {
            assert!(host(ok_h).is_ok());
        }
        for bad_h in [
            "localhost",
            "example",
            ".example.com",
            "example.com.",
            "a..b.com",
            "Example.com",
            "example_com",
            "1.2.3.4",
            "evil.local",
            "sub.localhost",
            "",
        ] {
            assert!(host(bad_h).is_err(), "{bad_h}");
        }
        let hosts = vec!["example.com".into()];
        assert!(allowed_url("https://example.com/p", &hosts, false).is_ok());
        for bad_u in [
            "http://example.com/p",
            "https://other.example/p",
            "https://user@example.com/p",
            "https://user:pass@example.com/p",
            "https://%65xample.com/p",
            "https://example.com\\other/p",
            "https://example.com:8443/p",
            "https://example.com",
            "https://example.com/p ",
            "https://example.com/p\t",
        ] {
            assert!(allowed_url(bad_u, &hosts, false).is_err(), "{bad_u}");
        }
        for ok_dl in [
            "https://example.com/patch.zip",
            "https://example.com/patch.rar",
            "https://example.com/download?id=7",
        ] {
            assert!(allowed_url(ok_dl, &hosts, true).is_ok());
        }
        assert!(allowed_url("https://example.com/patch.zip#frag", &hosts, true).is_err());

        for ok_nav in [
            "https://mirror.example/page",
            "https://mirror.example/page#x",
        ] {
            assert!(navigation_url(ok_nav).is_ok());
        }
        for bad_nav in [
            "http://mirror.example/page",
            "https://user@mirror.example/page",
            "https://10.0.0.1/page",
            "not a url",
        ] {
            assert!(navigation_url(bad_nav).is_err());
        }

        let rule = build_rule_from_meta(
            "example".into(),
            "lua".into(),
            true,
            &meta(),
            SourceRole::Publisher,
            desc(),
        )
        .unwrap()
        .0;
        assert_eq!(validate_entries(&rule, &[entry()]).unwrap().len(), 1);
        assert_eq!(
            validate_entries(&rule, &[]).unwrap_err().to_string(),
            "empty_or_oversized_source"
        );
        for (f, err) in [
            (
                (|e: &mut SourceEntry| e.date = Some("2024/13/01".into())) as fn(&mut SourceEntry),
                "invalid_source_date",
            ),
            (
                |e: &mut SourceEntry| e.date = Some("2023/2/29".into()),
                "invalid_source_date",
            ),
            (
                |e: &mut SourceEntry| e.appid = Some(0),
                "invalid_source_appid",
            ),
            (
                |e: &mut SourceEntry| e.language = "  ".into(),
                "invalid_source_language",
            ),
            (
                |e: &mut SourceEntry| e.url = "http://download.example.com/patch.rar".into(),
                "invalid_source_url",
            ),
        ] {
            let mut b = entry();
            f(&mut b);
            assert_eq!(validate_entries(&rule, &[b]).unwrap_err().to_string(), err);
        }
        let mut cs = entry();
        cs.date = Some("coming soon".into());
        assert_eq!(
            validate_entries(&rule, &[cs]).unwrap()[0].date.as_deref(),
            Some("COMING SOON")
        );

        assert_eq!(split_names("A / B"), ["A / B", "A", "B"]);
        assert_eq!(split_names("Solo"), ["Solo"]);
        assert!(split_names("").is_empty());
        for (i, n, d) in [
            ("Pokémon + DLC!", "pokémonplusdlc", "pokémon+dlc"),
            ("①", "1", "1"),
            ("ＡＢＣ１２３", "abc123", "abc123"),
            ("Ⅳ", "iv", "iv"),
            ("ß", "ss", "ss"),
            ("Straße", "strasse", "strasse"),
            ("ẞ", "ss", "ss"),
            ("a-b c!?+", "abcplus", "abc+"),
            ("Fate/Extra+", "fateextraplus", "fateextra+"),
        ] {
            assert_eq!((normal(i), discovery_normal(i)), (n.into(), d.into()));
        }

        let mut ov = Overrides::default();
        ov.games
            .insert("42".into(), [("example".into(), true)].into());
        assert!(validate_overrides(&ov).is_ok());
        for (k, sid) in [("0", "example"), ("42", "Bad")] {
            let mut bad = Overrides::default();
            bad.games.insert(k.into(), [(sid.into(), true)].into());
            assert_eq!(
                validate_overrides(&bad).unwrap_err().to_string(),
                "invalid_source_overrides"
            );
        }
    }
}
