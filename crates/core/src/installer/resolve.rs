//! Resolve a selected archive URL from the cached source candidate.
use crate::sources::{
    canonical,
    model::{SourceCandidate, SourceRule, Variant},
    registry::SourceRegistry,
    validate,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fmt;

/// Structured resolve failure carrying a stable host error `code`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveError {
    pub code: String,
    pub detail: Option<String>,
}

impl ResolveError {
    pub fn code(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: None,
        }
    }

    pub fn new(code: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: Some(detail.into()),
        }
    }
}

impl fmt::Display for ResolveError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(formatter, "{}: {detail}", self.code),
            None => formatter.write_str(&self.code),
        }
    }
}

impl std::error::Error for ResolveError {}

pub type ResolveResult<T> = std::result::Result<T, ResolveError>;

/// Ordered, explicit candidate binding hashed into the selection id
/// (p1-zip-orchestration §1.1). `mirrors_zip` binds only ZIP mirrors; unrelated
/// EXE mirrors or labels must not invalidate a ZIP selection.
#[derive(Debug, Serialize)]
struct ZipCandidateBinding<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    parser_fingerprint: Option<&'a str>,
    source_id: &'a str,
    source_record_id: &'a str,
    game_appid: u32,
    variant: Variant,
    languages: &'a [String],
    version_identity: &'a str,
    source_page: &'a str,
    requires_dlc: &'a Option<Vec<u32>>,
    excludes_dlc: &'a Option<Vec<u32>>,
    mirrors_zip: Vec<&'a str>,
}

/// ZIP mirrors of a candidate in original order (labels dropped).
fn zip_mirrors(candidate: &SourceCandidate) -> Vec<&str> {
    candidate
        .mirrors
        .iter()
        .filter(|mirror| mirror.format == "zip")
        .map(|mirror| mirror.url.as_str())
        .collect()
}

/// `zip-selection-<hex24>-<appid>`, or `None` when the candidate has no AppID
/// or no ZIP mirror (p1-zip-orchestration §1.1).
pub fn zip_selection_id(candidate: &SourceCandidate) -> Option<String> {
    let appid = candidate.game_appid?;
    let mirrors_zip = zip_mirrors(candidate);
    if mirrors_zip.is_empty() {
        return None;
    }
    let binding = ZipCandidateBinding {
        parser_fingerprint: candidate.parser_fingerprint.as_deref(),
        source_id: &candidate.source_id,
        source_record_id: &candidate.source_record_id,
        game_appid: appid,
        variant: candidate.variant,
        languages: &candidate.languages,
        version_identity: &candidate.version_identity,
        source_page: &candidate.source_page,
        requires_dlc: &candidate.requires_dlc,
        excludes_dlc: &candidate.excludes_dlc,
        mirrors_zip,
    };
    let bytes = canonical::canonical_bytes(&binding).ok()?;
    let digest = format!("{:x}", Sha256::digest(bytes));
    Some(format!("zip-selection-{}-{appid}", &digest[..24]))
}

fn is_lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

/// Parses `^zip-selection-[0-9a-f]{24}-[1-9][0-9]*$` to the AppID.
pub fn parse_zip_selection_id(selection_id: &str) -> Option<u32> {
    parse_selection_id(selection_id, "zip-selection-")
}

pub(crate) fn parse_selection_id(selection_id: &str, prefix: &str) -> Option<u32> {
    let rest = selection_id.strip_prefix(prefix)?;
    let (digest, appid) = rest.rsplit_once('-')?;
    if digest.len() != 24 || !digest.bytes().all(is_lower_hex) {
        return None;
    }
    if appid.is_empty() || appid.starts_with('0') || !appid.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    appid.parse().ok()
}

/// Resolved, source-level candidate ready for the orchestrator
/// (p1-zip-orchestration §2.1).
#[derive(Debug, Clone)]
pub struct ResolvedZipCandidate {
    pub selection_id: String,
    /// Source release id: `patchmoe-<appid>` or `source-<rule-id>-<appid>`.
    pub release_id: String,
    pub appid: u32,
    pub source_id: String,
    pub source_record_id: String,
    pub candidate: SourceCandidate,
    pub rule: SourceRule,
    /// The single distinct, validated ZIP URL.
    pub download_url: String,
    pub language: String,
    /// `candidate.fingerprint` (`sha256` of the candidate minus volatile keys).
    pub candidate_sha256: String,
    pub rule_fingerprint: String,
    pub settings_revision: u64,
}

pub fn source_release_id(rule: &SourceRule, appid: u32) -> String {
    source_release_id_from_source(&rule.id, appid)
}

pub fn source_release_id_from_source(source_id: &str, appid: u32) -> String {
    if source_id == "patchmoe" {
        format!("patchmoe-{appid}")
    } else {
        format!("source-{source_id}-{appid}")
    }
}

/// Shared source readiness facts used by ZIP projection and resolution.
pub fn source_admission_blockers(
    registry: &SourceRegistry,
    candidate: &SourceCandidate,
    appid: u32,
) -> Vec<String> {
    let Some(rule) = registry
        .rules()
        .iter()
        .find(|rule| rule.id == candidate.source_id)
    else {
        return vec!["source_not_enabled".to_string()];
    };
    let mut blockers = Vec::new();
    if !rule.enabled {
        blockers.push("source_not_enabled".to_string());
    }
    if !registry.game_subscribed(appid, &rule.id) {
        blockers.push("source_not_subscribed".to_string());
    }
    blockers
}

pub fn source_admission_blocker(
    registry: &SourceRegistry,
    candidate: &SourceCandidate,
    appid: u32,
) -> Option<String> {
    source_admission_blockers(registry, candidate, appid)
        .into_iter()
        .next()
}

pub(crate) fn choose_language(candidate: &SourceCandidate) -> String {
    if let Some(chinese) = candidate
        .languages
        .iter()
        .find(|language| language.eq_ignore_ascii_case("zh-CN"))
    {
        return chinese.clone();
    }
    candidate.languages.first().cloned().unwrap_or_default()
}

fn normalized_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let authority_and_path = url.split_once("://")?.1;
    let end = authority_and_path
        .find(['/', '?', '#'])
        .unwrap_or(authority_and_path.len());
    let authority = authority_and_path[..end].rsplit('@').next()?;
    let port = authority
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse::<u16>().ok());
    let tail = authority_and_path[end..]
        .split('#')
        .next()
        .unwrap_or_default();
    let tail = if tail
        .split_once('?')
        .is_some_and(|(_, query)| query.is_empty())
    {
        tail.strip_suffix('?').unwrap_or(tail)
    } else {
        tail
    };
    let mut out = format!("{}://{}", parsed.scheme(), parsed.host_str()?);
    if let Some(port) = port {
        out.push_str(&format!(":{port}"));
    }
    out.push_str(tail);
    Some(out)
}

/// Artifact-format profile for the multi-mirror selector (P4 ruling). ZIP and
/// EXE share the selection algorithm but differ in validation and error codes.
#[derive(Clone, Copy)]
pub(crate) enum MirrorKind {
    Zip,
    Exe,
}

impl MirrorKind {
    fn format(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Exe => "exe",
        }
    }

    /// `*_download_unavailable` for the empty-format branch. EXE returns
    /// `None`: a selection id implies at least one EXE mirror, so the branch is
    /// unreachable there and falls through to the existing `invalid_download_url`
    /// instead of introducing a new host code (P4 ruling: keep the code set
    /// stable).
    fn unavailable_code(self) -> Option<&'static str> {
        match self {
            Self::Zip => Some("zip_download_unavailable"),
            Self::Exe => None,
        }
    }

    fn ambiguous_code(self) -> &'static str {
        match self {
            Self::Zip => "zip_download_ambiguous",
            Self::Exe => "exe_download_ambiguous",
        }
    }

    /// Validates one raw mirror under the profile `acquire` enforces: both
    /// kinds use `allowed_url` for the host/HTTPS/port contract and differ only
    /// in whether a fragment is rejected (see `acquire.rs` `ArchiveKind::url`).
    /// Returns `None` when illegal.
    fn validate(self, url: &str, hosts: &[String]) -> Option<String> {
        match self {
            Self::Zip => validate::allowed_url(url, hosts, true).ok(),
            Self::Exe => validate::allowed_url(url, hosts, false).ok(),
        }
    }
}

/// Final URL path segment, lowercased; the content-identity guard for the
/// multi-mirror selector's `*_download_ambiguous` code.
fn url_basename(url: &str) -> String {
    url.split(['?', '#'])
        .next()
        .unwrap_or_default()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

/// Selects the single deterministic download URL of `kind` from a candidate's
/// mirrors (P4 ruling). Legal mirrors are filtered in candidate order and
/// deduplicated by normalized URL; illegal mirrors are skipped rather than
/// failing the whole candidate. Decision order:
/// 1. no mirror of this format at all → `*_download_unavailable`;
/// 2. no legal mirror survives → `invalid_download_url`;
/// 3. legal mirrors span ≥ 2 distinct basenames (suspected cross-artifact) →
///    `*_download_ambiguous`;
/// 4. otherwise the first legal mirror, in original order.
pub(crate) fn select_download_url(
    candidate: &SourceCandidate,
    rule: &SourceRule,
    kind: MirrorKind,
) -> ResolveResult<String> {
    let total = candidate
        .mirrors
        .iter()
        .filter(|mirror| mirror.format == kind.format())
        .count();
    if total == 0 {
        if let Some(code) = kind.unavailable_code() {
            return Err(ResolveError::code(code));
        }
    }
    let mut legal: Vec<String> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    for mirror in candidate
        .mirrors
        .iter()
        .filter(|mirror| mirror.format == kind.format())
    {
        let Some(valid) = kind.validate(&mirror.url, &rule.download_hosts) else {
            continue;
        };
        let key = normalized_url(&valid).unwrap_or_else(|| valid.clone());
        if !keys.contains(&key) {
            keys.push(key);
            legal.push(valid);
        }
    }
    if legal.is_empty() {
        return Err(ResolveError::code("invalid_download_url"));
    }
    let mut basenames: Vec<String> = Vec::new();
    for url in &legal {
        let basename = url_basename(url);
        if !basenames.contains(&basename) {
            basenames.push(basename);
        }
    }
    if basenames.len() >= 2 {
        return Err(ResolveError::code(kind.ambiguous_code()));
    }
    legal
        .into_iter()
        .next()
        .ok_or_else(|| ResolveError::code("invalid_download_url"))
}

/// Whether a source-cache date evidence means "already released"
/// (p1-zip-orchestration §2.1 step 7). No date evidence is treated as released.
pub fn source_released(date: Option<&str>, now_unix: u64) -> bool {
    let Some(date) = date else {
        return true;
    };
    if date.eq_ignore_ascii_case("COMING SOON") {
        return false;
    }
    let parts: Vec<&str> = date.split('/').collect();
    if parts.len() != 3 {
        return true;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        parts[0].parse::<i64>(),
        parts[1].parse::<i64>(),
        parts[2].parse::<i64>(),
    ) else {
        return true;
    };
    let (current_year, current_month, current_day) = civil_from_days((now_unix / 86_400) as i64);
    (year, month, day) <= (current_year, current_month, current_day)
}

/// Howard Hinnant's `civil_from_days` (proleptic Gregorian, days since epoch).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Resolves a dynamic ZIP selection against the registry cache. Does not touch
/// the network and does not trust the client's candidate list: the selection id
/// is recomputed for every cached candidate and must match exactly.
pub fn resolve_zip(
    registry: &SourceRegistry,
    game: &crate::sources::GameQuery,
    selection_id: &str,
) -> ResolveResult<ResolvedZipCandidate> {
    resolve_selection(registry, game, selection_id, MirrorKind::Zip)
}

pub(crate) fn resolve_selection(
    registry: &SourceRegistry,
    game: &crate::sources::GameQuery,
    selection_id: &str,
    kind: MirrorKind,
) -> ResolveResult<ResolvedZipCandidate> {
    let (appid, selection, disabled) = match kind {
        MirrorKind::Zip => (
            parse_zip_selection_id(selection_id),
            zip_selection_id as fn(&SourceCandidate) -> Option<String>,
            "source_not_enabled",
        ),
        MirrorKind::Exe => (
            super::exe_resolve::parse_exe_selection_id(selection_id),
            super::exe_resolve::exe_selection_id as fn(&SourceCandidate) -> Option<String>,
            "exe_source_disabled",
        ),
    };
    let appid = appid.ok_or_else(|| ResolveError::code("invalid_selection_id"))?;
    if appid != game.appid {
        return Err(ResolveError::code("selection_not_found"));
    }
    if let Ok(manual) =
        super::manual_selection::resolve(registry, game, selection_id, kind.format())
    {
        return Ok(manual);
    }
    let candidate = registry
        .dynamic_zip_candidates(game)
        .into_iter()
        .find(|candidate| selection(candidate).as_deref() == Some(selection_id))
        .ok_or_else(|| ResolveError::code("selection_not_found"))?;
    let rule = registry
        .rules()
        .iter()
        .find(|rule| rule.id == candidate.source_id)
        .cloned()
        .ok_or_else(|| ResolveError::code(disabled))?;
    if let Some(code) = source_admission_blocker(registry, &candidate, appid) {
        return Err(ResolveError::code(code));
    }
    let download_url = select_download_url(&candidate, &rule, kind)?;
    // ZIP candidates have no reliable release date; the index excludes unreleased entries.
    let release_id = match kind {
        MirrorKind::Zip => source_release_id(&rule, appid),
        MirrorKind::Exe => String::new(),
    };
    let language = choose_language(&candidate);
    Ok(ResolvedZipCandidate {
        selection_id: selection_id.to_string(),
        release_id,
        appid,
        source_id: rule.id.clone(),
        source_record_id: candidate.source_record_id.clone(),
        candidate_sha256: candidate.fingerprint.clone(),
        rule_fingerprint: crate::sources::Sources::rule_fingerprint(&rule),
        settings_revision: registry.settings_revision(),
        candidate,
        rule,
        download_url,
        language,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::model::{Mirror, SourceCandidate};

    fn mirror(url: &str, format: &str) -> Mirror {
        Mirror {
            url: url.to_string(),
            label: Some("label".to_string()),
            format: format.to_string(),
        }
    }

    fn candidate() -> SourceCandidate {
        let mut candidate = super::super::orchestrator::tests::candidate();
        candidate.source_record_id = "https://kagura.example/p/1".into();
        candidate.game_title = "Game".into();
        candidate.patch_title = "Game patch".into();
        candidate.source_page = candidate.source_record_id.clone();
        candidate.mirrors = vec![mirror("https://dl.example/a.zip", "zip")];
        candidate
    }

    #[test]
    fn selection_id_is_stable_and_field_sensitive() {
        let base = candidate();
        let id = zip_selection_id(&base).unwrap();
        assert_eq!(id, zip_selection_id(&base).unwrap());
        assert!(id.starts_with("zip-selection-"));
        assert!(id.ends_with("-42"));
        assert_eq!(parse_zip_selection_id(&id), Some(42));

        // Variant change.
        let mut variant = base.clone();
        variant.variant = Variant::Dlc;
        assert_ne!(zip_selection_id(&variant).unwrap(), id);

        // Language change.
        let mut language = base.clone();
        language.languages = vec!["en".to_string()];
        assert_ne!(zip_selection_id(&language).unwrap(), id);

        // version_identity change.
        let mut version = base.clone();
        version.version_identity = "2".to_string();
        assert_ne!(zip_selection_id(&version).unwrap(), id);

        // DLC condition change.
        let mut dlc = base.clone();
        dlc.requires_dlc = Some(vec![7]);
        assert_ne!(zip_selection_id(&dlc).unwrap(), id);

        // ZIP mirror change.
        let mut mirror_change = base.clone();
        mirror_change.mirrors = vec![mirror("https://dl.example/b.zip", "zip")];
        assert_ne!(zip_selection_id(&mirror_change).unwrap(), id);

        // Label-only change does not invalidate (labels are dropped).
        let mut labelled = base.clone();
        labelled.mirrors[0].label = Some("other".to_string());
        assert_eq!(zip_selection_id(&labelled).unwrap(), id);

        // A non-ZIP mirror does not count.
        let mut exe_only = base.clone();
        exe_only.mirrors = vec![mirror("https://dl.example/a.exe", "exe")];
        assert!(zip_selection_id(&exe_only).is_none());

        // No AppID → no selection.
        let mut no_appid = base.clone();
        no_appid.game_appid = None;
        assert!(zip_selection_id(&no_appid).is_none());
    }

    #[test]
    fn parse_rejects_hostile_selection_ids() {
        for bad in [
            "zip-selection-abc-42",
            "zip-selection-ABCDEF0123456789abcdef01-42",
            "zip-selection-0123456789abcdef01234567-0",
            "zip-selection-0123456789abcdef01234567-",
            "exe-selection-0123456789abcdef01234567-42",
        ] {
            assert!(parse_zip_selection_id(bad).is_none(), "{bad}");
        }
        assert_eq!(
            parse_zip_selection_id("zip-selection-0123456789abcdef01234567-2303800"),
            Some(2_303_800)
        );
    }

    fn seedable(version: &str) -> SourceCandidate {
        let mut value = candidate();
        value.source_page = "https://kagurafan.com/patches/game".to_string();
        value.source_record_id = value.source_page.clone();
        value.mirrors = vec![mirror("https://kaguraserver.com/a.zip", "zip")];
        value.version_identity = version.to_string();
        value
    }

    fn seed(state: &std::path::Path, candidate: SourceCandidate) {
        let handle = crate::sources::Sources::open(state).unwrap();
        super::super::orchestrator::tests::save_match(&handle, 42, candidate);
    }

    fn seeded_registry(state: &std::path::Path, candidate: &SourceCandidate) -> String {
        let id = zip_selection_id(candidate).unwrap();
        seed(state, candidate.clone());
        id
    }

    #[test]
    fn resolve_filters_hosts_and_requires_homogeneous_zip_mirrors() {
        let cases: &[(&[&str], Result<&str, &str>)] = &[
            (
                &[
                    "https://kaguraserver.com/a.zip",
                    "https://kaguragamespatch.com/a.zip",
                ],
                Ok("https://kaguraserver.com/a.zip"),
            ),
            (
                &[
                    "https://kaguraserver.com/a.zip",
                    "https://kaguragamespatch.com/b.zip",
                ],
                Err("zip_download_ambiguous"),
            ),
            (
                &["https://evil.example.com/a.zip"],
                Err("invalid_download_url"),
            ),
        ];
        for &(urls, expected) in cases {
            let temp = tempfile::tempdir().unwrap();
            let mut candidate = seedable("1");
            candidate.mirrors = urls.iter().map(|url| mirror(url, "zip")).collect();
            let selection_id = seeded_registry(temp.path(), &candidate);
            let sources = crate::sources::Sources::open(temp.path()).unwrap();
            let mut game = super::super::orchestrator::tests::query();
            game.name = "Game".into();
            let result = resolve_zip(sources.registry(), &game, &selection_id);
            assert_eq!(
                result
                    .as_ref()
                    .map(|r| r.download_url.as_str())
                    .map_err(|e| e.code.as_str()),
                expected,
                "{urls:?}"
            );
        }
    }
}
