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
            id: "kagura-cn".into(),
            adapter: "kagura_wordpress".into(),
            role: SourceRole::Publisher,
            official_title_match: false,
            priority: 10,
            enabled: true,
            pages: vec!["https://kagurafan.com/".into()],
            page_hosts: vec!["kagurafan.com".into()],
            download_hosts: vec!["kaguraserver.com".into()],
        }
    }
    fn query(appid: u32, name: &str) -> QueryContext {
        QueryContext {
            appid,
            name: name.into(),
            localized_name: None,
            related_dlc: vec![],
            name_hints: vec![],
            legacy_match: false,
            force: false,
            source_context: vec![],
            parser_version: 2,
            query_version: 1,
            settings_revision: 1,
            generation: None,
        }
    }
    fn mirror(url: &str, format: &str) -> Mirror {
        Mirror {
            url: url.into(),
            label: None,
            format: format.into(),
        }
    }
    fn sample(id: char, appid: Option<u32>) -> SourceCandidate {
        SourceCandidate {
            parser_fingerprint: None,
            candidate_id: format!("candidate-{}", id.to_string().repeat(24)),
            source_id: "kagura-cn".into(),
            source_record_id: "https://kagurafan.com/game/".into(),
            game_appid: appid,
            parent_appid: None,
            aliases: vec![],
            game_title: "Game".into(),
            patch_title: "Game".into(),
            variant: Variant::Base,
            requires_dlc: None,
            excludes_dlc: None,
            platforms: vec!["steam".into()],
            patch_kind: "adult_content".into(),
            languages: vec!["en".into()],
            version_raw: Some("1".into()),
            version_evidence: vec!["1".into()],
            version_identity: "1".into(),
            published_at: None,
            patch_updated_at: None,
            source_page: "https://kagurafan.com/game/".into(),
            upstream_page: None,
            mirrors: vec![],
            format_reported: ArtifactFormat::Unknown,
            format_observed: ArtifactFormat::Unknown,
            capability: Capability::DiscoverOnly,
            identity_evidence: vec![],
            provenance: vec![Provenance {
                source_id: "kagura-cn".into(),
                page: "https://kagurafan.com/game/".into(),
            }],
            match_basis: appid.map_or(MatchBasis::Title, |_| MatchBasis::Appid),
            observed_at: "2026-01-01T00:00:00+00:00".into(),
            cache_status: CacheStatus::Fresh,
            warnings: vec![],
            fingerprint: "fp".into(),
            related_index_pages: vec![],
        }
    }

    #[test]
    fn text_parsing_conversions_and_primitives() {
        for (s, d, e) in [
            ("游戏", Dictionary::St, "遊戲"),
            ("遊戲", Dictionary::Ts, "游戏"),
            ("没有", Dictionary::St, "沒有"),
        ] {
            assert_eq!(convert(s, d), e);
        }
        assert_eq!(query_terms("遊戲", &[]), ["遊戲", "游戏"]);
        assert_eq!(query_terms("游戏", &[]), ["游戏", "遊戲"]);
        assert_eq!(
            query_terms("遊戲", &["Game".into()]),
            ["遊戲", "Game", "游戏"]
        );
        assert_eq!(query_terms(&"x".repeat(300), &[])[0].chars().count(), 256);
        assert!(query_terms("", &[]).is_empty());

        for (i, e) in [
            ("Game 官方工口补丁", "Game"),
            ("Game patch", "Game"),
            ("Game - 补丁", "Game"),
            ("Game 中文无码补丁包", "Game"),
            ("Game DLC", "Game DLC"),
        ] {
            assert_eq!(game_title(i), e);
        }
        for (i, e) in [
            ("Game + DLC", Variant::Dlc),
            ("Game Demo", Variant::Demo),
            ("Game", Variant::Base),
            ("体験版", Variant::Base),
            ("EXPANSION", Variant::Dlc),
            ("Gameplus", Variant::Base),
            ("DemoGame", Variant::Base),
        ] {
            assert_eq!(variant(i), e);
        }
        for (i, e) in [
            ("Game + DLC", "Game"),
            ("Game Demo", "Game Demo"),
            ("Game – Expansion", "Game"),
            ("Game-Plus", "Game"),
        ] {
            assert_eq!(base_title(i), e);
        }
        for (i, e) in [
            ("ver1.2.3", &["1.2.3"][..]),
            ("v 1.2", &["1.2"]),
            ("提取码: v103", &[]),
            ("sv1.0", &[]),
            ("Ver. 2.0 released", &["2.0"]),
            ("v1.2.3.4.5.6", &["1.2.3.4.5"]),
            ("v1", &["1"]),
        ] {
            assert_eq!(versions(i), e);
        }
        for (i, e) in [
            ("updated 2024.1.2", Some("2024-01-02")),
            ("2024-13-01", None),
            ("2024/02/29", Some("2024-02-29")),
            ("2023/02/29", None),
            ("2024.1.2 and 2025.3.4", Some("2024-01-02")),
        ] {
            assert_eq!(date(i).as_deref(), e);
        }
        for (i, e) in [
            ("/CN/ patch", "zh-CN"),
            ("CN Patch", "zh-CN"),
            ("简体中文", "zh-CN"),
            ("繁體中文", "zh-TW"),
            ("/EN/ English", "en"),
            ("TCN", "zh-TW"),
            ("/JP/ Japanese", "ja"),
        ] {
            assert_eq!(language(i), [e]);
        }
        for (u, e) in [
            ("https://x/a.zip", "zip"),
            ("https://x/a.EXE", "exe"),
            ("https://x/a.html", "web"),
        ] {
            assert_eq!(format(u), e);
        }
        assert_eq!(
            steam_ids(&[
                "https://store.steampowered.com/app/1227890/Game/".into(),
                "https://store.steampowered.com/widget/42/".into(),
                "https://store.steampowered.com/app/1227890/Game/".into(),
                "https://other.example/app/1".into()
            ]),
            [1227890, 42]
        );
        let q = query(42, "Game");
        assert!(
            title_relevant("Game", &q)
                && title_relevant("Game patch", &q)
                && title_relevant("Game + DLC", &q)
                && !title_relevant("Other", &q)
        );
        assert_eq!(
            aliases("Game 官方工口补丁", &["又称：A·B・C".into()]),
            ["Game", "A", "B", "C"]
        );
        assert_eq!(aliases("Game", &["no alias".into()]), ["Game"]);
    }

    #[test]
    fn build_candidates_identity_grouping_warnings_and_dlc() {
        let (r, page, q) = (
            rule(),
            "https://kagurafan.com/game/",
            query(1227890, "Game"),
        );
        let build = |title, text, reported, mirrors: &[Mirror]| {
            build_candidates(
                &r,
                title,
                page,
                text,
                &[1227890],
                &["Game".into()],
                reported,
                mirrors,
                &q,
            )
        };
        let b = build(
            "Game",
            "steam",
            "zip",
            &[mirror("https://kagurafan.com/dl/game_v1.2.3.zip", "zip")],
        );
        assert_eq!(b.len(), 1);
        let c = &b[0];
        assert_eq!(
            (
                c.variant,
                c.game_appid,
                c.match_basis,
                c.version_raw.as_deref(),
                c.version_identity.as_str(),
                c.capability
            ),
            (
                Variant::Base,
                Some(1227890),
                MatchBasis::Appid,
                Some("1.2.3"),
                "1.2.3:game_v1.2.3.zip",
                Capability::DiscoverOnly
            )
        );
        assert_eq!(
            c.fingerprint,
            canonical::fingerprint(&serde_json::to_value(c).unwrap())
        );
        assert!(c.candidate_id.starts_with("candidate-") && c.candidate_id.len() == 34);

        let grouped = build(
            "Game",
            "steam v1.0",
            "zip",
            &[
                mirror("https://a.example/game_v1.0.zip", "zip"),
                mirror("https://b.example/other/game_v1.0.zip", "zip"),
                mirror("https://a.example/page", "web"),
            ],
        );
        assert_eq!(
            (
                grouped.len(),
                grouped[0].mirrors.len(),
                grouped[0].version_raw.as_deref(),
                grouped[0].version_identity.as_str(),
                grouped[0].format_observed
            ),
            (1, 3, Some("1.0"), "1.0:game_v1.0.zip", ArtifactFormat::Zip)
        );

        let warned = build(
            "Game",
            "v1.0 v2.0 outside of Japan",
            "exe",
            &[mirror("https://kagurafan.com/dl/game_v1.0.zip", "zip")],
        );
        for w in [
            "artifact_format_conflict",
            "version_conflict",
            "outside_japan_only",
        ] {
            assert!(warned[0].warnings.iter().any(|x| x == w));
        }

        let exc = build(
            "Game",
            "本作沒有购买DLC",
            "zip",
            &[mirror("https://kagurafan.com/dl/game.zip", "zip")],
        );
        assert!(
            exc[0].excludes_dlc.is_none()
                && exc[0]
                    .warnings
                    .iter()
                    .any(|w| w == "dlc_conditions_unknown")
        );
        let req = build(
            "Game + DLC",
            "已经购买DLC",
            "zip",
            &[mirror("https://kagurafan.com/dl/game.zip", "zip")],
        );
        assert_eq!(
            (req[0].variant, &req[0].requires_dlc),
            (Variant::Dlc, &None)
        );

        assert!(!build_candidates(
            &r,
            "Game",
            page,
            "steam",
            &[42],
            &["Game".into()],
            "unknown",
            &[],
            &query(999, "Game")
        )
        .is_empty());
        assert!(build_candidates(
            &r,
            "Game Demo",
            page,
            "",
            &[999],
            &["Game".into()],
            "unknown",
            &[],
            &query(999, "Game")
        )
        .is_empty());
    }

    #[test]
    fn enrich_merge_validate_and_large_collections() {
        let r = rule();
        let t_only = sample('d', None);
        let orig_id = t_only.candidate_id.clone();
        let enr = enrich_candidates(
            &[t_only],
            &[Identity {
                appid: 2303800,
                page: "https://hgamer.tw/zh-TW/games/x".into(),
                aliases: vec!["Game".into(), "妃神会秘史".into()],
            }],
        );
        assert_eq!(
            (
                enr.len(),
                enr[0].candidate_id.as_str(),
                enr[0].game_appid,
                enr[0].match_basis,
                enr[0].identity_evidence[0].kind.as_str(),
                enr[0].identity_evidence[0].appid
            ),
            (
                1,
                orig_id.as_str(),
                Some(2303800),
                MatchBasis::VerifiedAlias,
                "verified_alias",
                Some(2303800)
            )
        );

        let mut first = sample('b', Some(42));
        first.warnings.push("one".into());
        let mut second = first.clone();
        second.warnings = vec!["two".into()];
        second.provenance = vec![Provenance {
            source_id: "hgamer".into(),
            page: "https://hgamer.tw/zh-CN/patches/x".into(),
        }];
        let merged = merge_candidates(&[first.clone(), second]);
        assert_eq!(
            (
                merged.len(),
                merged[0].warnings.as_slice(),
                merged[0].provenance.len()
            ),
            (1, &["one".to_string(), "two".to_string()][..], 2)
        );

        assert!(
            validate_candidate(&first, &r).is_ok() && first.capability == Capability::DiscoverOnly
        );
        let (mut bad_id, mut no_app) = (first.clone(), first.clone());
        bad_id.candidate_id = "candidate-zz".into();
        no_app.game_appid = None;
        let mut wrong_src = sample('c', Some(42));
        wrong_src.source_id = "hgamer".into();
        for (c, err) in [
            (&bad_id, "invalid_discovery_candidate"),
            (&no_app, "invalid_discovery_identity"),
            (&wrong_src, "invalid_discovery_source"),
        ] {
            assert_eq!(validate_candidate(c, &r).unwrap_err().to_string(), err);
        }

        let mut large = sample('e', Some(1227890));
        large.aliases = (0..70).map(|i| format!("a{i}")).collect();
        large.languages = (0..70).map(|i| format!("l{i}")).collect();
        large.platforms = (0..70).map(|i| format!("p{i}")).collect();
        large.warnings = (0..70).map(|i| format!("w{i}")).collect();
        large.version_evidence = (0..70).map(|i| format!("v{i}")).collect();
        large.requires_dlc = Some((1..=40).collect());
        large.mirrors = (0..70)
            .map(|i| mirror(&format!("https://kagurafan.com/dl/g-{i}.zip"), "zip"))
            .collect();
        assert!(validate_candidate(&large, &r).is_ok());

        let many: Vec<_> = (0..70)
            .map(|i| {
                let mut x = sample('f', Some(1227890));
                x.candidate_id = format!("candidate-{i:024x}");
                x
            })
            .collect();
        let merged_many = merge_candidates(&many);
        assert!(
            merged_many.len() == 70
                && merged_many
                    .iter()
                    .all(|x| validate_candidate(x, &r).is_ok())
        );
    }
}
