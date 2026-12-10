//! P1 script-source import, persistence, validation, and replacement contracts.
use patchhub_core::sources::{SourceRole, Sources, SOURCE_SETTINGS_SCHEMA_VERSION};
use serde_json::Value;
use std::fs;
const CODE: &str = r#"-- source
return {meta={name='Custom',pages={'https://example.com/'},download_hosts={'download.example.com'}},collect_index=function() error('must not execute on import') end}"#;
fn settings(s: &Sources) -> Vec<u8> {
    fs::read(s.store().paths().settings()).unwrap()
}
#[test]
fn import_persist_validate_replace_and_snapshot() {
    let t = tempfile::tempdir().unwrap();
    let mut s = Sources::open(t.path()).unwrap();
    let imp = s.import_script_source(None, 1, CODE).unwrap();
    let id = imp.rule.id.clone();
    assert_eq!(id, "example-com");
    assert_eq!(imp.rule.role, SourceRole::Publisher);
    let json: Value = serde_json::from_slice(&settings(&s)).unwrap();
    assert_eq!(json["schema_version"], SOURCE_SETTINGS_SCHEMA_VERSION);
    assert_eq!(json["script_sources"][&id], CODE);
    drop(s);
    let mut s = Sources::open(t.path()).unwrap();
    assert_eq!(s.get_script_source(&id).unwrap().code, CODE);
    let before = settings(&s);
    for (code, expected) in [
        ("return {", "script_source_syntax_error"),
        ("while true do end", "script_source_init_limit_exceeded"),
        (
            "return {meta={pages={'http://example.com/'}},collect_index=function() end}",
            "invalid_source_url",
        ),
    ] {
        let err = s
            .import_script_source(None, 1, code)
            .unwrap_err()
            .to_string();
        assert!(err.contains(expected));
        assert_eq!(settings(&s), before);
    }
    s.registry_mut().set_name(&id, "My label").unwrap();
    s.registry_mut().set_enabled(&id, false).unwrap();
    let replacement = CODE.replace("Custom", "Ignored");
    let out = s.import_script_source(Some(&id), 1, &replacement).unwrap();
    assert_eq!(out.name, "My label");
    assert!(!out.rule.enabled);
    let fallback = r#"return {meta={pages={'https://search.example.com/'}},discover=function() return {details={},complete=true} end}"#;
    let fb = s.import_script_source(None, 1, fallback).unwrap();
    assert_eq!(fb.rule.role, SourceRole::FallbackIndexer);
    assert!(s
        .registry_mut()
        .set_update_interval(&fb.rule.id, 24)
        .is_err());
}
