use super::Transaction;

/// Journals written before `selection_id`/`content_id` existed must still
/// deserialize: `#[serde(default)]` fills both with `None`.
#[test]
fn legacy_transaction_document_loads_without_binding_fields() {
    let legacy = r#"{
        "transaction_id":"t","plan_id":"p","instance_id":"i","release_id":"r",
        "state":"committed","error":null,"created_at":1,"updated_at":2,
        "has_replacements":false
    }"#;
    let transaction: Transaction = serde_json::from_str(legacy).unwrap();
    assert_eq!(transaction.selection_id, None);
    assert_eq!(transaction.content_id, None);
}

/// `list_transactions` returns the struct verbatim, so both binding fields
/// are part of its serialized output.
#[test]
fn transaction_binding_fields_are_serialized() {
    let transaction = Transaction {
        transaction_id: "t".into(),
        plan_id: "p".into(),
        instance_id: "i".into(),
        release_id: "r".into(),
        state: "planned".into(),
        error: None,
        created_at: 1,
        updated_at: 2,
        has_replacements: false,
        selection_id: Some("zip-selection-000000000000000000000000-42".into()),
        content_id: Some("exe-content-abc".into()),
        direct: false,
    };
    let value = serde_json::to_value(&transaction).unwrap();
    assert_eq!(
        value["selection_id"],
        "zip-selection-000000000000000000000000-42"
    );
    assert_eq!(value["content_id"], "exe-content-abc");
}

/// Journals written before the local plan TTL was removed still contain
/// `plan.expires_at`. It must load read-only instead of failing as
/// `journal_invalid` (design D01 legacy compat), and must not be written
/// again by the new code.
#[test]
fn legacy_plan_document_with_expiry_loads_read_only() {
    let legacy = r#"{
        "plan": {
            "operation":"install","recipe_sha256":null,
            "plan_id":"11111111-1111-1111-1111-111111111111",
            "instance_id":"42|/lib|/lib/game","release_id":"rel",
            "catalog_revision":1,"created_at":10,"expires_at":910,
            "install":{"instance_id":"42|/lib|/lib/game","appid":42,"name":"N","localized_name":null,"name_language":null,"library_path":"/lib","install_path":"/lib/game","buildid":null,"availability":"installed","kind":"game"},
            "changes":[],"disk_requirement":0,"space_budget":null,"blockers":[],"preconditions":[]
        },
        "transaction":{"transaction_id":"t","plan_id":"11111111-1111-1111-1111-111111111111","instance_id":"42|/lib|/lib/game","release_id":"rel","state":"committed","error":null,"created_at":1,"updated_at":2,"has_replacements":false},
        "progress":[],"created_dirs":[],"uninstall_requested":false,"transient_recovery":false
    }"#;
    let job: super::Job = serde_json::from_str(legacy).unwrap();
    assert_eq!(job.plan.expires_at, Some(910));
    let value = serde_json::to_value(&job.plan).unwrap();
    assert!(value.get("expires_at").is_none());
}
