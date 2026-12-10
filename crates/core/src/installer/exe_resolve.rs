//! EXE selections bind authoritative source candidates, never download permission.
use super::resolve::{MirrorKind, ResolveResult};
use crate::sources::{canonical, model::SourceCandidate, registry::SourceRegistry};
use serde_json::json;
pub type ResolvedExeCandidate = super::resolve::ResolvedZipCandidate;
pub fn exe_selection_id(candidate: &SourceCandidate) -> Option<String> {
    let appid = candidate.game_appid?;
    if !candidate.mirrors.iter().any(|m| m.format == "exe") {
        return None;
    }
    let mut binding = json!({"source_id":candidate.source_id,"source_record_id":candidate.source_record_id,
        "game_appid":appid,"languages":candidate.languages,"variant":candidate.variant,
        "version_identity":candidate.version_identity,"source_page":candidate.source_page,
        "requires_dlc":candidate.requires_dlc,"excludes_dlc":candidate.excludes_dlc,"mirrors":candidate.mirrors});
    if let Some(parser) = &candidate.parser_fingerprint {
        binding["parser_fingerprint"] = json!(parser);
    }
    Some(format!(
        "exe-selection-{}-{appid}",
        &canonical::canonical_sha256(&binding)[..24]
    ))
}
pub fn parse_exe_selection_id(id: &str) -> Option<u32> {
    super::resolve::parse_selection_id(id, "exe-selection-")
}
pub fn resolve_exe(
    registry: &SourceRegistry,
    game: &crate::sources::GameQuery,
    id: &str,
) -> ResolveResult<ResolvedExeCandidate> {
    super::resolve::resolve_selection(registry, game, id, MirrorKind::Exe)
}

#[cfg(test)]
mod tests {
    use super::super::orchestrator::tests::save_match;
    use super::*;
    use crate::sources::Sources;

    #[test]
    fn selection_binds_all_mirrors_and_conditions_but_not_observation() {
        let mut c = super::super::orchestrator::tests::candidate();
        c.mirrors[0].format = "exe".into();
        c.mirrors[0].url = "https://kaguraserver.com/a.exe".into();
        let id = exe_selection_id(&c).unwrap();
        assert_eq!(parse_exe_selection_id(&id), c.game_appid);
        let mut changed = c.clone();
        changed.mirrors[0].label = Some("new label".into());
        assert_ne!(exe_selection_id(&changed).unwrap(), id);
        let mut changed = c.clone();
        changed.requires_dlc = Some(vec![99]);
        assert_ne!(exe_selection_id(&changed).unwrap(), id);
        let mut changed = c.clone();
        changed.languages = vec!["en".into()];
        assert_ne!(exe_selection_id(&changed).unwrap(), id);
        c.observed_at = "new date".into();
        c.fingerprint = "a".repeat(64);
        assert_eq!(exe_selection_id(&c).unwrap(), id);
    }
    #[test]
    fn id_parser_is_strict() {
        assert_eq!(
            parse_exe_selection_id("exe-selection-0123456789abcdef01234567-42"),
            Some(42)
        );
        for id in [
            "exe-selection-0123456789abcdef01234567-0",
            "zip-selection-0123456789abcdef01234567-42",
            "exe-selection-0123456789ABCDEF01234567-42",
        ] {
            assert!(parse_exe_selection_id(id).is_none());
        }
    }

    #[test]
    fn resolve_exe_selects_first_of_homogeneous_mirrors() {
        use crate::sources::model::ArtifactFormat;
        let temp = tempfile::tempdir().unwrap();
        let mut candidate = super::super::orchestrator::tests::candidate();
        candidate.mirrors[0].format = "exe".into();
        candidate.mirrors[0].url = "https://kaguraserver.com/a.exe".into();
        let mut second = candidate.mirrors[0].clone();
        second.url = "https://kaguragamespatch.com/a.exe".into();
        candidate.mirrors.push(second);
        candidate.format_reported = ArtifactFormat::Exe;
        candidate.format_observed = ArtifactFormat::Exe;
        let selection = exe_selection_id(&candidate).unwrap();
        let sources = Sources::open(temp.path()).unwrap();
        save_match(&sources, candidate.game_appid.unwrap(), candidate);
        let resolved = resolve_exe(
            sources.registry(),
            &super::super::orchestrator::tests::query(),
            &selection,
        )
        .unwrap();
        assert_eq!(resolved.download_url, "https://kaguraserver.com/a.exe");
    }
}
