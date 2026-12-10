//! Actual JSONL subprocess coverage for the projection adapter (current v4).
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn call(method: &str, params: Value) -> Value {
    let mut process = Command::new(env!("CARGO_BIN_EXE_patchhub-core"))
        .arg("serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let request = json!({"protocol_version":5,"request_id":"projection-smoke","method":method,"params":params});
    writeln!(process.stdin.take().unwrap(), "{request}").unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.len() <= 8 * 1024 * 1024);
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["request_id"], "projection-smoke");
    patchhub_protocol::validate_response(
        &response,
        response["request_id"].as_str().unwrap(),
        Some(serde_json::from_value(json!(method)).unwrap()),
    )
    .unwrap();
    response
}

fn library(base: &Path, name: &str) -> std::path::PathBuf {
    let root = base.join(name);
    fs::create_dir_all(root.join("steamapps/common/测试游戏")).unwrap();
    fs::write(root.join("steamapps/appmanifest_42.acf"),
        "\"AppState\" { \"appid\" \"42\" \"name\" \"Synthetic\" \"installdir\" \"测试游戏\" \"buildid\" \"100\" \"StateFlags\" \"4\" }").unwrap();
    root
}

#[test]
fn scan_and_preview_roundtrip_preserve_instance_identity_and_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let left = library(temp.path(), &format!("Steam {}", "库".repeat(40)));
    let right = library(temp.path(), "第二库");
    fs::write(
        left.join("steamapps/common/测试游戏/patch.dat"),
        b"installed",
    )
    .unwrap();
    let state = temp.path().join("absent-state");
    let params = json!({"host":{"roots":[left,right],"state_dir":state,"platform":if cfg!(windows) {"windows"} else {"steamos"}}});
    let response = call("scan", params.clone());
    assert_eq!(response["ok"], true, "{response}");
    let rows = response["result"]["installs"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|row| row["game"]["instance_id"].as_str().unwrap().len() > 256),
        "complete Steam path identity must survive v4"
    );
    assert_ne!(
        rows[0]["game"]["instance_id"],
        rows[1]["game"]["instance_id"]
    );
    assert!(rows
        .iter()
        .all(|row| row["patches"].as_array().unwrap().is_empty()));
    assert!(response["result"].get("catalog_error").is_none());
    assert!(!state.exists());
}

#[test]
fn corrupt_existing_source_state_is_visible_and_preserved() {
    let temp = tempfile::tempdir().unwrap();
    let root = library(temp.path(), "Steam");
    let state = temp.path().join("state");
    let sources = state.join("sources/rust-v1");
    fs::create_dir_all(&sources).unwrap();
    let settings = sources.join("settings.json");
    fs::write(&settings, b"{corrupt").unwrap();
    let response = call(
        "scan",
        json!({"host":{"roots":[root],"state_dir":state,"platform":if cfg!(windows) {"windows"} else {"steamos"}}}),
    );
    assert_eq!(
        response["ok"], false,
        "corrupt state must not silently disappear: {response}"
    );
    assert_eq!(fs::read(&settings).unwrap(), b"{corrupt");
    assert!(!sources.join("schema.json").exists());
    assert!(!state.join("installer").exists());
}
