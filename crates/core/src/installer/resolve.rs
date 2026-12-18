//! Resolve a selected archive URL from the cached source candidate.
use crate::sources::{
    canonical,
    model::{SourceCandidate, SourceRule},
    registry::SourceRegistry,
    validate,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub use crate::projection::DomainError as ResolveError;
pub type ResolveResult<T> = std::result::Result<T, ResolveError>;

pub(crate) fn selection_binding(candidate: &SourceCandidate, appid: u32) -> Value {
    let mut binding = json!({
        "source_id": candidate.source_id,
        "source_record_id": candidate.source_record_id,
        "game_appid": appid,
        "variant": candidate.variant,
        "languages": candidate.languages,
        "version_identity": candidate.version_identity,
        "source_page": candidate.source_page,
        "requires_dlc": candidate.requires_dlc,
        "excludes_dlc": candidate.excludes_dlc
    });
    if let Some(parser) = &candidate.parser_fingerprint {
        binding["parser_fingerprint"] = json!(parser);
    }
    binding
}

/// Mirrors of a format in original order (labels dropped).
fn format_mirrors<'a>(candidate: &'a SourceCandidate, format: &str) -> Vec<&'a str> {
    candidate
        .mirrors
        .iter()
        .filter(|mirror| mirror.format == format)
        .map(|mirror| mirror.url.as_str())
        .collect()
}

/// `zip-selection-<hex24>-<appid>`, or `None` when the candidate has no AppID
/// or no ZIP mirror (p1-zip-orchestration §1.1).
pub fn zip_selection_id(candidate: &SourceCandidate) -> Option<String> {
    let appid = candidate.game_appid?;
    let mirrors_zip = format_mirrors(candidate, "zip");
    if mirrors_zip.is_empty() {
        return None;
    }
    // Only ZIP URLs participate in this selection id.
    let mut binding = selection_binding(candidate, appid);
    binding["mirrors_zip"] = json!(mirrors_zip);
    let bytes = canonical::canonical_bytes(&binding).ok()?;
    let digest = format!("{:x}", Sha256::digest(bytes));
    Some(format!("zip-selection-{}-{appid}", &digest[..24]))
}

pub fn sevenz_selection_id(candidate: &SourceCandidate) -> Option<String> {
    let appid = candidate.game_appid?;
    let mirrors = format_mirrors(candidate, "7z");
    if mirrors.is_empty() {
        return None;
    }
    let mut binding = selection_binding(candidate, appid);
    binding["mirrors_7z"] = json!(mirrors);
    let bytes = canonical::canonical_bytes(&binding).ok()?;
    let digest = format!("{:x}", Sha256::digest(bytes));
    Some(format!("7z-selection-{}-{appid}", &digest[..24]))
}

pub fn parse_7z_selection_id(selection_id: &str) -> Option<u32> {
    parse_selection_id(selection_id, "7z-selection-")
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
    SevenZip,
    Exe,
}

impl MirrorKind {
    pub(crate) fn from_format(format: &str) -> Option<Self> {
        match format {
            "zip" => Some(Self::Zip),
            "7z" => Some(Self::SevenZip),
            "exe" => Some(Self::Exe),
            _ => None,
        }
    }

    pub(crate) fn format(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZip => "7z",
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
            Self::SevenZip => Some("7z_download_unavailable"),
            Self::Exe => None,
        }
    }

    fn ambiguous_code(self) -> &'static str {
        match self {
            Self::Zip => "zip_download_ambiguous",
            Self::SevenZip => "7z_download_ambiguous",
            Self::Exe => "exe_download_ambiguous",
        }
    }

    /// Validates one raw mirror under the profile `acquire` enforces: both
    /// kinds use `allowed_url` for the host/HTTPS/port contract and differ only
    /// in whether a fragment is rejected (see `acquire.rs` `ArchiveKind::url`).
    /// Returns `None` when illegal.
    fn validate(self, url: &str, hosts: &[String]) -> Option<String> {
        validate::allowed_url(url, hosts, matches!(self, Self::Zip | Self::SevenZip)).ok()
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
    let mut mirrors = candidate
        .mirrors
        .iter()
        .filter(|mirror| mirror.format == kind.format())
        .peekable();
    if mirrors.peek().is_none() {
        if let Some(code) = kind.unavailable_code() {
            return Err(ResolveError::code(code));
        }
    }
    let mut legal = mirrors.filter_map(|mirror| kind.validate(&mirror.url, &rule.download_hosts));
    let first = legal
        .next()
        .ok_or_else(|| ResolveError::code("invalid_download_url"))?;
    let basename = url_basename(&first);
    let mut keys = vec![normalized_url(&first).unwrap_or_else(|| first.clone())];
    for url in legal {
        let key = normalized_url(&url).unwrap_or_else(|| url.clone());
        if !keys.contains(&key) {
            if url_basename(&url) != basename {
                return Err(ResolveError::code(kind.ambiguous_code()));
            }
            keys.push(key);
        }
    }
    Ok(first)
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

pub fn resolve_7z(
    registry: &SourceRegistry,
    game: &crate::sources::GameQuery,
    selection_id: &str,
) -> ResolveResult<ResolvedZipCandidate> {
    resolve_selection(registry, game, selection_id, MirrorKind::SevenZip)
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
        MirrorKind::SevenZip => (
            parse_7z_selection_id(selection_id),
            sevenz_selection_id as fn(&SourceCandidate) -> Option<String>,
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
        MirrorKind::Zip | MirrorKind::SevenZip => source_release_id(&rule, appid),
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

pub type ResolvedExeCandidate = ResolvedZipCandidate;

pub fn exe_selection_id(candidate: &SourceCandidate) -> Option<String> {
    let appid = candidate.game_appid?;
    if !candidate.mirrors.iter().any(|m| m.format == "exe") {
        return None;
    }
    let mut binding = selection_binding(candidate, appid);
    binding["mirrors"] = json!(candidate.mirrors);
    Some(format!(
        "exe-selection-{}-{appid}",
        &canonical::canonical_sha256(&binding)[..24]
    ))
}

pub fn parse_exe_selection_id(id: &str) -> Option<u32> {
    parse_selection_id(id, "exe-selection-")
}

pub fn resolve_exe(
    registry: &SourceRegistry,
    game: &crate::sources::GameQuery,
    id: &str,
) -> ResolveResult<ResolvedExeCandidate> {
    resolve_selection(registry, game, id, MirrorKind::Exe)
}

pub mod manual_selection {
    use super::{
        choose_language, select_download_url, source_admission_blocker, source_release_id,
        MirrorKind, ResolveError, ResolveResult, ResolvedZipCandidate,
    };
    use crate::sources::{canonical, model::SourceCandidate, registry::SourceRegistry, GameQuery};
    use serde_json::json;

    pub fn selection_id(
        candidate: &SourceCandidate,
        game: &GameQuery,
        mirror: &crate::sources::model::Mirror,
    ) -> Option<String> {
        if MirrorKind::from_format(&mirror.format).is_none()
            || game.instance_id.is_none()
            || candidate.game_appid.is_some_and(|a| a != game.appid)
        {
            return None;
        }
        let binding = json!({
            "manual_selection": true, "instance_id": game.instance_id, "appid": game.appid,
            "candidate": canonical::fingerprint(&serde_json::to_value(candidate).ok()?),
            "candidate_id": candidate.candidate_id, "download": mirror.url, "format": mirror.format
        });
        Some(format!(
            "{}-selection-{}-{}",
            mirror.format,
            &canonical::canonical_sha256(&binding)[..24],
            game.appid
        ))
    }

    pub fn resolve(
        registry: &SourceRegistry,
        game: &GameQuery,
        id: &str,
        format: &str,
    ) -> ResolveResult<ResolvedZipCandidate> {
        for candidate in registry.dynamic_zip_candidates(game) {
            for mirror in &candidate.mirrors {
                if mirror.format != format
                    || selection_id(&candidate, game, mirror).as_deref() != Some(id)
                {
                    continue;
                }
                let rule = registry
                    .rules()
                    .iter()
                    .find(|r| r.id == candidate.source_id)
                    .ok_or_else(|| ResolveError::code("source_not_enabled"))?;
                if let Some(code) = source_admission_blocker(registry, &candidate, game.appid) {
                    return Err(ResolveError::code(code));
                }
                let mut chosen = candidate.clone();
                chosen.mirrors = vec![mirror.clone()];
                let kind = MirrorKind::from_format(format)
                    .ok_or_else(|| ResolveError::code("selection_not_found"))?;
                let download_url = select_download_url(&chosen, rule, kind)?;
                let language = choose_language(&candidate);
                return Ok(ResolvedZipCandidate {
                    selection_id: id.into(),
                    release_id: source_release_id(rule, game.appid),
                    appid: game.appid,
                    source_id: rule.id.clone(),
                    source_record_id: candidate.source_record_id.clone(),
                    candidate_sha256: candidate.fingerprint.clone(),
                    rule_fingerprint: crate::sources::Sources::rule_fingerprint(rule),
                    settings_revision: registry.settings_revision(),
                    candidate,
                    rule: rule.clone(),
                    download_url,
                    language,
                });
            }
        }
        Err(ResolveError::code("selection_not_found"))
    }

    pub(crate) fn resolve_download(
        registry: &SourceRegistry,
        game: &GameQuery,
        input: &super::super::service::ManualDownloadInput,
    ) -> ResolveResult<ResolvedZipCandidate> {
        let candidate = registry
            .dynamic_zip_candidates(game)
            .into_iter()
            .find(|c| c.source_id == input.source_id && c.candidate_id == input.candidate_id)
            .ok_or_else(|| ResolveError::code("selection_not_found"))?;
        if candidate.game_appid.is_some_and(|a| a != game.appid) {
            return Err(ResolveError::code("selection_not_found"));
        }
        if let Some(code) = source_admission_blocker(registry, &candidate, game.appid) {
            return Err(ResolveError::code(code));
        }
        let rule = registry
            .rules()
            .iter()
            .find(|r| r.id == candidate.source_id)
            .ok_or_else(|| ResolveError::code("source_not_enabled"))?;
        let download_url = super::super::acquire::validate_manual_download(&input.url)
            .map_err(|_| ResolveError::code("invalid_download_url"))?;
        let binding = json!({
            "manual_download": true, "instance_id": game.instance_id, "appid": game.appid,
            "candidate": canonical::fingerprint(&serde_json::to_value(&candidate).map_err(|_| ResolveError::code("invalid_candidate"))?),
            "source_id": input.source_id, "candidate_id": input.candidate_id, "url": download_url
        });
        let selection_id = format!(
            "manual-download-{}-{}",
            &canonical::canonical_sha256(&binding)[..24],
            game.appid
        );
        let language = choose_language(&candidate);
        Ok(ResolvedZipCandidate {
            selection_id,
            release_id: source_release_id(rule, game.appid),
            appid: game.appid,
            source_id: rule.id.clone(),
            source_record_id: candidate.source_record_id.clone(),
            candidate_sha256: candidate.fingerprint.clone(),
            rule_fingerprint: crate::sources::Sources::rule_fingerprint(rule),
            settings_revision: registry.settings_revision(),
            candidate,
            rule: rule.clone(),
            download_url,
            language,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::model::{ArtifactFormat, Mirror, SourceCandidate, Variant};

    fn mirror(url: &str, format: &str) -> Mirror {
        Mirror {
            url: url.into(),
            label: Some("label".into()),
            format: format.into(),
        }
    }

    fn candidate(fmt: &str, url: &str) -> SourceCandidate {
        let mut c = super::super::orchestrator::tests::candidate();
        c.source_record_id = "https://kagurafan.com/patches/game".into();
        c.source_page = c.source_record_id.clone();
        c.game_title = "Game".into();
        c.patch_title = "Game patch".into();
        c.mirrors = vec![mirror(url, fmt)];
        if fmt == "exe" {
            c.format_reported = ArtifactFormat::Exe;
            c.format_observed = ArtifactFormat::Exe;
        }
        c
    }

    #[test]
    fn selection_ids_are_stable_strict_and_field_sensitive() {
        let base = candidate("zip", "https://dl.example/a.zip");
        let id = zip_selection_id(&base).unwrap();
        assert_eq!(parse_zip_selection_id(&id), Some(42));
        for mut changed in [base.clone(), base.clone(), base.clone(), base.clone()] {
            changed.variant = Variant::Dlc;
            assert_ne!(zip_selection_id(&changed).unwrap(), id);
        }
        let mut lang = base.clone();
        lang.languages = vec!["en".into()];
        assert_ne!(zip_selection_id(&lang).unwrap(), id);
        let mut ver = base.clone();
        ver.version_identity = "2".into();
        assert_ne!(zip_selection_id(&ver).unwrap(), id);
        let mut dlc = base.clone();
        dlc.requires_dlc = Some(vec![7]);
        assert_ne!(zip_selection_id(&dlc).unwrap(), id);
        let mut label = base.clone();
        label.mirrors[0].label = Some("other".into());
        assert_eq!(zip_selection_id(&label).unwrap(), id);

        let mut exe = candidate("exe", "https://kaguraserver.com/a.exe");
        let eid = exe_selection_id(&exe).unwrap();
        assert_eq!(parse_exe_selection_id(&eid), Some(42));
        let mut exe_lbl = exe.clone();
        exe_lbl.mirrors[0].label = Some("new".into());
        assert_ne!(exe_selection_id(&exe_lbl).unwrap(), eid);
        exe.observed_at = "new".into();
        exe.fingerprint = "a".repeat(64);
        assert_eq!(exe_selection_id(&exe).unwrap(), eid);

        for bad in [
            "zip-selection-abc-42",
            "zip-selection-ABCDEF0123456789abcdef01-42",
            "zip-selection-0123456789abcdef01234567-0",
            "exe-selection-0123456789abcdef01234567-42",
        ] {
            assert!(parse_zip_selection_id(bad).is_none(), "{bad}");
        }
        for bad in [
            "exe-selection-0123456789abcdef01234567-0",
            "zip-selection-0123456789abcdef01234567-42",
            "exe-selection-0123456789ABCDEF01234567-42",
        ] {
            assert!(parse_exe_selection_id(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn resolve_filters_hosts_and_requires_homogeneous_mirrors() {
        let cases: &[(&str, &[&str], Result<&str, &str>)] = &[
            (
                "zip",
                &[
                    "https://kaguraserver.com/a.zip",
                    "https://kaguragamespatch.com/a.zip",
                ],
                Ok("https://kaguraserver.com/a.zip"),
            ),
            (
                "zip",
                &[
                    "https://kaguraserver.com/a.zip",
                    "https://kaguragamespatch.com/b.zip",
                ],
                Err("zip_download_ambiguous"),
            ),
            (
                "zip",
                &["https://evil.example.com/a.zip"],
                Err("invalid_download_url"),
            ),
            (
                "7z",
                &[
                    "https://kaguraserver.com/a.7z",
                    "https://kaguragamespatch.com/a.7z",
                ],
                Ok("https://kaguraserver.com/a.7z"),
            ),
            (
                "7z",
                &[
                    "https://kaguraserver.com/a.7z",
                    "https://kaguragamespatch.com/b.7z",
                ],
                Err("7z_download_ambiguous"),
            ),
            (
                "exe",
                &[
                    "https://kaguraserver.com/a.exe",
                    "https://kaguragamespatch.com/a.exe",
                ],
                Ok("https://kaguraserver.com/a.exe"),
            ),
        ];
        for &(fmt, urls, expected) in cases {
            let temp = tempfile::tempdir().unwrap();
            let mut c = candidate(fmt, urls[0]);
            c.mirrors = urls.iter().map(|u| mirror(u, fmt)).collect();
            let sel = match fmt {
                "zip" => zip_selection_id(&c),
                "7z" => sevenz_selection_id(&c),
                _ => exe_selection_id(&c),
            }
            .unwrap();
            let sources = crate::sources::Sources::open(temp.path()).unwrap();
            super::super::orchestrator::tests::save_match(&sources, 42, c.clone());
            let mut game = super::super::orchestrator::tests::query();
            game.name = "Game".into();
            let res = match fmt {
                "zip" => resolve_zip(sources.registry(), &game, &sel),
                "7z" => {
                    game.instance_id = Some("fixture-instance".into());
                    assert_eq!(parse_7z_selection_id(&sel), Some(42));
                    let manual = manual_selection::selection_id(&c, &game, &c.mirrors[0]).unwrap();
                    assert_eq!(
                        resolve_7z(sources.registry(), &game, &manual)
                            .unwrap()
                            .download_url,
                        urls[0]
                    );
                    resolve_7z(sources.registry(), &game, &sel)
                }
                _ => resolve_exe(sources.registry(), &game, &sel),
            };
            assert_eq!(
                res.as_ref()
                    .map(|r| r.download_url.as_str())
                    .map_err(|e| e.code.as_str()),
                expected,
                "{fmt}:{urls:?}"
            );
        }
    }
}
