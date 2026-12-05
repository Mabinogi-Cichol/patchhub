//! Title parsing and source candidate identity.

mod candidates;
mod text;

pub use candidates::{
    build_candidates, enrich_candidates, merge_candidates, validate_candidate, Identity,
};
pub(crate) use candidates::{
    build_candidates_from_detail, build_candidates_from_detail_with_options, iso8601_utc,
};
pub use text::{
    aliases, base_title, convert, date, format, game_title, language, query_terms, steam_ids,
    title_relevant, variant, versions, Dictionary,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::{canonical, model::*};

    fn rule() -> SourceRule {
        SourceRule {
            script: None,
            id: "kagura-cn".to_string(),
            adapter: "kagura_wordpress".to_string(),
            role: SourceRole::Publisher,
            official_title_match: false,
            priority: 10,
            enabled: true,
            pages: vec!["https://kagurafan.com/".to_string()],
            page_hosts: vec!["kagurafan.com".to_string()],
            download_hosts: vec!["kaguraserver.com".to_string()],
        }
    }

    fn query(appid: u32, name: &str) -> QueryContext {
        QueryContext {
            appid,
            name: name.to_string(),
            localized_name: None,
            related_dlc: Vec::new(),
            name_hints: Vec::new(),

            legacy_match: false,
            force: false,
            source_context: Vec::new(),
            parser_version: 2,
            query_version: 1,
            settings_revision: 1,
            generation: None,
        }
    }

    fn mirror(url: &str, format: &str) -> Mirror {
        Mirror {
            url: url.to_string(),
            label: None,
            format: format.to_string(),
        }
    }

    fn sample(
        id: char,
        source_id: &str,
        appid: Option<u32>,
        basis: MatchBasis,
        variant: Variant,
        warnings: Vec<String>,
    ) -> SourceCandidate {
        SourceCandidate {
            parser_fingerprint: None,
            candidate_id: format!("candidate-{}", id.to_string().repeat(24)),
            source_id: source_id.to_string(),
            source_record_id: "https://kagurafan.com/game/".to_string(),
            game_appid: appid,
            parent_appid: None,
            aliases: Vec::new(),
            game_title: "Game".to_string(),
            patch_title: "Game".to_string(),
            variant,
            requires_dlc: None,
            excludes_dlc: None,
            platforms: vec!["steam".to_string()],
            patch_kind: "adult_content".to_string(),
            languages: vec!["en".to_string()],
            version_raw: Some("1".to_string()),
            version_evidence: vec!["1".to_string()],
            version_identity: "1".to_string(),
            published_at: None,
            patch_updated_at: None,
            source_page: "https://kagurafan.com/game/".to_string(),
            upstream_page: None,
            mirrors: Vec::new(),
            format_reported: ArtifactFormat::Unknown,
            format_observed: ArtifactFormat::Unknown,
            capability: Capability::DiscoverOnly,
            identity_evidence: Vec::new(),
            provenance: vec![Provenance {
                source_id: source_id.to_string(),
                page: "https://kagurafan.com/game/".to_string(),
            }],
            match_basis: basis,
            observed_at: "2026-01-01T00:00:00+00:00".to_string(),
            cache_status: CacheStatus::Fresh,
            warnings,
            fingerprint: "fp".to_string(),
            related_index_pages: Vec::new(),
        }
    }

    #[test]
    fn script_conversion_and_query_terms() {
        assert_eq!(convert("游戏", Dictionary::St), "遊戲");
        assert_eq!(convert("遊戲", Dictionary::Ts), "游戏");
        assert_eq!(convert("没有", Dictionary::St), "沒有");

        assert_eq!(query_terms("遊戲", &[]), vec!["遊戲", "游戏"]);
        assert_eq!(query_terms("游戏", &[]), vec!["游戏", "遊戲"]);
        assert_eq!(
            query_terms("遊戲", &["Game".to_string()]),
            vec!["遊戲", "Game", "游戏"]
        );
        let long = "x".repeat(300);
        assert_eq!(query_terms(&long, &[])[0].chars().count(), 256);
        assert!(query_terms("", &[]).is_empty());
    }

    #[test]
    fn title_variant_and_base_title_match_python() {
        assert_eq!(game_title("Game 官方工口补丁"), "Game");
        assert_eq!(game_title("Game patch"), "Game");
        assert_eq!(game_title("Game - 补丁"), "Game");
        assert_eq!(game_title("Game 中文无码补丁包"), "Game");
        assert_eq!(game_title("Game DLC"), "Game DLC");

        assert_eq!(variant("Game + DLC"), Variant::Dlc);
        assert_eq!(variant("Game Demo"), Variant::Demo);
        assert_eq!(variant("Game"), Variant::Base);
        // Japanese 験 is not in 体[验驗]版, so Python keeps it base.
        assert_eq!(variant("体験版"), Variant::Base);
        assert_eq!(variant("EXPANSION"), Variant::Dlc);
        assert_eq!(variant("Gameplus"), Variant::Base);
        assert_eq!(variant("DemoGame"), Variant::Base);

        assert_eq!(base_title("Game + DLC"), "Game");
        assert_eq!(base_title("Game Demo"), "Game Demo");
        assert_eq!(base_title("Game – Expansion"), "Game");
        assert_eq!(base_title("Game-Plus"), "Game");
    }

    #[test]
    fn versions_dates_and_languages_match_python() {
        assert_eq!(versions("ver1.2.3"), vec!["1.2.3"]);
        assert_eq!(versions("v 1.2"), vec!["1.2"]);
        assert_eq!(versions("提取码: v103"), Vec::<String>::new());
        assert_eq!(versions("sv1.0"), Vec::<String>::new());
        assert_eq!(versions("Ver. 2.0 released"), vec!["2.0"]);
        assert_eq!(versions("v1.2.3.4.5.6"), vec!["1.2.3.4.5"]);
        assert_eq!(versions("v1"), vec!["1"]);

        assert_eq!(date("updated 2024.1.2").as_deref(), Some("2024-01-02"));
        assert_eq!(date("2024-13-01"), None);
        assert_eq!(date("2024/02/29").as_deref(), Some("2024-02-29"));
        assert_eq!(date("2023/02/29"), None);
        assert_eq!(date("2024.1.2 and 2025.3.4").as_deref(), Some("2024-01-02"));

        assert_eq!(language("/CN/ patch"), vec!["zh-CN"]);
        assert_eq!(language("CN Patch"), vec!["zh-CN"]);
        assert_eq!(language("简体中文"), vec!["zh-CN"]);
        assert_eq!(language("繁體中文"), vec!["zh-TW"]);
        assert_eq!(language("/EN/ English"), vec!["en"]);
        assert_eq!(language("TCN"), vec!["zh-TW"]);
        assert_eq!(language("/JP/ Japanese"), vec!["ja"]);

        assert_eq!(format("https://x/a.zip"), "zip");
        assert_eq!(format("https://x/a.EXE"), "exe");
        assert_eq!(format("https://x/a.html"), "web");
        assert_eq!(
            steam_ids(&[
                "https://store.steampowered.com/app/1227890/Game/".to_string(),
                "https://store.steampowered.com/widget/42/".to_string(),
                "https://store.steampowered.com/app/1227890/Game/".to_string(),
                "https://other.example/app/1".to_string(),
            ]),
            vec![1227890, 42]
        );
    }

    #[test]
    fn title_relevant_and_aliases() {
        let q = query(42, "Game");
        assert!(title_relevant("Game", &q));
        assert!(title_relevant("Game patch", &q));
        assert!(title_relevant("Game + DLC", &q));
        assert!(!title_relevant("Other", &q));

        assert_eq!(
            aliases("Game 官方工口补丁", &["又称：A·B・C".to_string()]),
            vec!["Game", "A", "B", "C"]
        );
        assert_eq!(aliases("Game", &["no alias".to_string()]), vec!["Game"]);
    }

    #[test]
    fn build_candidates_identity_and_fingerprint() {
        let rule = rule();
        let page = "https://kagurafan.com/game/";
        let mirror = mirror("https://kagurafan.com/dl/game_v1.2.3.zip", "zip");
        let built = build_candidates(
            &rule,
            "Game",
            page,
            "steam",
            &[1227890],
            &["Game".to_string()],
            "zip",
            &[mirror],
            &query(1227890, "Game"),
        );
        assert_eq!(built.len(), 1);
        let candidate = &built[0];
        assert_eq!(candidate.variant, Variant::Base);
        assert_eq!(candidate.game_appid, Some(1227890));
        assert_eq!(candidate.match_basis, MatchBasis::Appid);
        assert_eq!(candidate.version_raw.as_deref(), Some("1.2.3"));
        assert_eq!(candidate.version_identity, "1.2.3:game_v1.2.3.zip");
        assert_eq!(candidate.capability, Capability::DiscoverOnly);
        assert_eq!(candidate.fingerprint, {
            let value = serde_json::to_value(candidate).unwrap();
            canonical::fingerprint(&value)
        });
        assert!(candidate.candidate_id.starts_with("candidate-"));
        assert_eq!(candidate.candidate_id.len(), 10 + 24);
    }

    #[test]
    fn build_candidates_groups_artifacts_and_attaches_web_mirrors() {
        let rule = rule();
        let built = build_candidates(
            &rule,
            "Game",
            "https://kagurafan.com/game/",
            "steam v1.0",
            &[1227890],
            &["Game".to_string()],
            "zip",
            &[
                mirror("https://a.example/game_v1.0.zip", "zip"),
                mirror("https://b.example/other/game_v1.0.zip", "zip"),
                mirror("https://a.example/page", "web"),
            ],
            &query(1227890, "Game"),
        );
        assert_eq!(built.len(), 1);
        assert_eq!(built[0].mirrors.len(), 3);
        assert_eq!(built[0].version_raw.as_deref(), Some("1.0"));
        assert_eq!(built[0].version_identity, "1.0:game_v1.0.zip");
        assert_eq!(built[0].format_observed, ArtifactFormat::Zip);
    }

    #[test]
    fn build_candidates_warnings() {
        let rule = rule();
        let built = build_candidates(
            &rule,
            "Game",
            "https://kagurafan.com/game/",
            "v1.0 v2.0 outside of Japan",
            &[1227890],
            &["Game".to_string()],
            "exe",
            &[mirror("https://kagurafan.com/dl/game_v1.0.zip", "zip")],
            &query(1227890, "Game"),
        );
        assert_eq!(built.len(), 1);
        let warnings = &built[0].warnings;
        assert!(warnings.iter().any(|w| w == "artifact_format_conflict"));
        assert!(warnings.iter().any(|w| w == "version_conflict"));
        assert!(warnings.iter().any(|w| w == "outside_japan_only"));
    }

    #[test]
    fn build_candidates_exposes_dlc_advice_without_game_specific_constraints() {
        let rule = rule();
        let excludes = build_candidates(
            &rule,
            "Game",
            "https://kagurafan.com/game/",
            "本作沒有购买DLC",
            &[1227890],
            &["Game".to_string()],
            "zip",
            &[mirror("https://kagurafan.com/dl/game.zip", "zip")],
            &query(1227890, "Game"),
        );
        assert_eq!(excludes[0].excludes_dlc, None);
        assert!(excludes[0]
            .warnings
            .iter()
            .any(|w| w == "dlc_conditions_unknown"));

        let requires = build_candidates(
            &rule,
            "Game + DLC",
            "https://kagurafan.com/game/",
            "已经购买DLC",
            &[1227890],
            &["Game".to_string()],
            "zip",
            &[mirror("https://kagurafan.com/dl/game.zip", "zip")],
            &query(1227890, "Game"),
        );
        assert_eq!(requires[0].variant, Variant::Dlc);
        assert_eq!(requires[0].requires_dlc, None);
    }

    #[test]
    fn build_candidates_uses_title_when_appid_is_unconfirmed_and_rejects_demo() {
        let rule = rule();
        assert!(!build_candidates(
            &rule,
            "Game",
            "https://kagurafan.com/game/",
            "steam",
            &[42],
            &["Game".to_string()],
            "unknown",
            &[],
            &query(999, "Game"),
        )
        .is_empty());
        assert!(build_candidates(
            &rule,
            "Game Demo",
            "https://kagurafan.com/game/",
            "",
            &[999],
            &["Game".to_string()],
            "unknown",
            &[],
            &query(999, "Game"),
        )
        .is_empty());
    }

    #[test]
    fn enrich_merge_and_validate_candidate() {
        let rule = rule();
        let title_only = sample(
            'a',
            "kagura-cn",
            None,
            MatchBasis::Title,
            Variant::Base,
            Vec::new(),
        );
        let enriched = enrich_candidates(
            &[title_only],
            &[Identity {
                appid: 42,
                page: "https://kagurafan.com/game/".to_string(),
                aliases: vec!["Game".to_string()],
            }],
        );
        assert_eq!(enriched[0].game_appid, Some(42));
        assert_eq!(enriched[0].match_basis, MatchBasis::VerifiedAlias);
        assert_eq!(enriched[0].identity_evidence.len(), 1);

        let first = sample(
            'b',
            "kagura-cn",
            Some(42),
            MatchBasis::Appid,
            Variant::Base,
            vec!["one".to_string()],
        );
        let mut second = first.clone();
        second.warnings = vec!["two".to_string()];
        second.provenance = vec![Provenance {
            source_id: "hgamer".to_string(),
            page: "https://hgamer.tw/zh-CN/patches/x".to_string(),
        }];
        let merged = merge_candidates(&[first.clone(), second]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].warnings, vec!["one", "two"]);
        assert_eq!(merged[0].provenance.len(), 2);

        assert!(validate_candidate(&first, &rule).is_ok());
        let mut invalid = first.clone();
        invalid.candidate_id = "candidate-zz".to_string();
        assert_eq!(
            validate_candidate(&invalid, &rule).unwrap_err().to_string(),
            "invalid_discovery_candidate"
        );
        let mut no_appid = first.clone();
        no_appid.game_appid = None;
        assert_eq!(
            validate_candidate(&no_appid, &rule)
                .unwrap_err()
                .to_string(),
            "invalid_discovery_identity"
        );
        let wrong_source = sample(
            'c',
            "hgamer",
            Some(42),
            MatchBasis::Appid,
            Variant::Base,
            Vec::new(),
        );
        assert_eq!(
            validate_candidate(&wrong_source, &rule)
                .unwrap_err()
                .to_string(),
            "invalid_discovery_source"
        );
        // Capability is always discover_only: candidates never grant installability.
        assert_eq!(first.capability, Capability::DiscoverOnly);
    }

    #[test]
    fn hgamer_identity_upgrades_kagura_candidate_without_changing_id() {
        let kagura = sample(
            'd',
            "kagura-cn",
            None,
            MatchBasis::Title,
            Variant::Base,
            Vec::new(),
        );
        let original_id = kagura.candidate_id.clone();
        let enriched = enrich_candidates(
            &[kagura],
            &[Identity {
                appid: 2303800,
                page: "https://hgamer.tw/zh-TW/games/my-life-as-a-cult-leader".to_string(),
                aliases: vec!["Game".to_string(), "妃神会秘史".to_string()],
            }],
        );
        assert_eq!(enriched.len(), 1);
        // Enrichment must never rewrite the artifact identity.
        assert_eq!(enriched[0].candidate_id, original_id);
        assert_eq!(enriched[0].game_appid, Some(2303800));
        assert_eq!(enriched[0].match_basis, MatchBasis::VerifiedAlias);
        assert_eq!(enriched[0].identity_evidence.len(), 1);
        assert_eq!(enriched[0].identity_evidence[0].kind, "verified_alias");
        assert_eq!(enriched[0].identity_evidence[0].appid, Some(2303800));
        assert_eq!(
            enriched[0].identity_evidence[0].page.as_deref(),
            Some("https://hgamer.tw/zh-TW/games/my-life-as-a-cult-leader")
        );
    }

    #[test]
    fn candidates_above_former_count_caps_merge_and_validate() {
        let rule = rule();
        // Exceeds the removed 64-item list / 32-entry DLC / 64-mirror ceilings.
        let mut candidate = sample(
            'e',
            "kagura-cn",
            Some(1227890),
            MatchBasis::Appid,
            Variant::Base,
            Vec::new(),
        );
        candidate.aliases = (0..70).map(|i| format!("alias {i}")).collect();
        candidate.languages = (0..70).map(|i| format!("l{i}")).collect();
        candidate.platforms = (0..70).map(|i| format!("p{i}")).collect();
        candidate.warnings = (0..70).map(|i| format!("w{i}")).collect();
        candidate.version_evidence = (0..70).map(|i| format!("v{i}")).collect();
        candidate.requires_dlc = Some((1..=40).collect());
        candidate.mirrors = (0..70)
            .map(|i| mirror(&format!("https://kagurafan.com/dl/game-{i}.zip"), "zip"))
            .collect();
        assert!(validate_candidate(&candidate, &rule).is_ok());

        // More than 64 distinct candidates merge without loss.
        let many: Vec<SourceCandidate> = (0..70)
            .map(|i| {
                let mut item = sample(
                    'f',
                    "kagura-cn",
                    Some(1227890),
                    MatchBasis::Appid,
                    Variant::Base,
                    Vec::new(),
                );
                item.candidate_id = format!("candidate-{i:024x}");
                item
            })
            .collect();
        let merged = merge_candidates(&many);
        assert_eq!(merged.len(), 70);
        assert!(merged
            .iter()
            .all(|item| validate_candidate(item, &rule).is_ok()));
    }
}
