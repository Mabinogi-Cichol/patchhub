use patchhub_core::{install::Transaction, installer::outcome::*};

fn tx(state: &str, error: Option<&str>) -> Transaction {
    Transaction {
        transaction_id: "t".into(),
        plan_id: "p".into(),
        instance_id: "i".into(),
        release_id: "exe-content-legacy".into(),
        state: state.into(),
        error: error.map(str::to_owned),
        created_at: 10,
        updated_at: 20,
        has_replacements: true,
        selection_id: None,
        content_id: None,
        direct: false,
    }
}

#[test]
fn terminal_states_identity_and_recovery() {
    for (state, error, disposition, cause, recovery) in [
        ("committed", None, Disposition::Completed, None, false),
        (
            "committed",
            Some("cancelled"),
            Disposition::Completed,
            None,
            false,
        ),
        (
            "rolled_back",
            Some("lease_expired"),
            Disposition::Cancelled,
            Some(FailureKind::UserCancelled),
            false,
        ),
        (
            "rolled_back",
            Some("cannot_cancel_write: denied"),
            Disposition::Failed,
            Some(FailureKind::DomainFailure),
            false,
        ),
        (
            "needs_recovery",
            Some("cancelled"),
            Disposition::Failed,
            Some(FailureKind::UserCancelled),
            true,
        ),
        (
            "needs_recovery",
            Some("recovery_conflict"),
            Disposition::Failed,
            Some(FailureKind::DomainFailure),
            true,
        ),
        (
            "planned",
            Some("cancelled"),
            Disposition::Failed,
            Some(FailureKind::UserCancelled),
            false,
        ),
    ] {
        let t = tx(state, error);
        let o = InstallerOutcome::from_transaction(&t, None, None);
        assert_eq!(
            (
                o.disposition,
                o.cause.as_ref().map(|c| c.kind),
                o.recovery.is_some_and(|r| r.required)
            ),
            (disposition, cause, recovery)
        );
        assert_eq!(o.error, t.error);
    }

    let mut t = tx("committed", None);
    let routed = InstallerOutcome::from_transaction(&t, Some("sel"), Some("content"));
    assert_eq!(
        (routed.selection_id.as_deref(), routed.content_id.as_deref()),
        (Some("sel"), Some("content"))
    );
    t.selection_id = Some("durable".into());
    assert_eq!(
        InstallerOutcome::from_transaction(&t, Some("other"), None)
            .selection_id
            .as_deref(),
        Some("durable")
    );
}

#[test]
fn error_codes_wire_shape_cleanup_and_cancel_warnings() {
    let o = InstallerOutcome::from_transaction(
        &tx("rolled_back", Some("plan_has_blockers: baseline_conflict")),
        None,
        None,
    );
    let cause = o.cause.unwrap();
    assert_eq!(
        (cause.code.as_str(), cause.detail.as_deref()),
        ("plan_has_blockers", Some("baseline_conflict"))
    );

    let j = serde_json::to_value(InstallerOutcome::from_transaction(
        &tx("rolled_back", Some("lease_expired")),
        None,
        None,
    ))
    .unwrap();
    assert_eq!(
        (
            j["disposition"].as_str(),
            j["cause"]["kind"].as_str(),
            j["cleanup"]["status"].as_str()
        ),
        (
            Some("cancelled"),
            Some("user_cancelled"),
            Some("not_requested")
        )
    );
    assert!(j["selection_id"].is_null() && j["content_id"].is_null() && j["recovery"].is_null());

    for code in [
        "cancelled",
        "task_cancelled",
        "cancelled_incomplete",
        "lease_expired",
    ] {
        let raw = format!("{code}; cleanup_pending:unsafe_path");
        let o = InstallerOutcome::from_transaction(&tx("rolled_back", Some(&raw)), None, None);
        let cause = o.cause.unwrap();
        assert_eq!(
            (o.disposition, cause.code.as_str(), cause.detail.as_deref()),
            (
                Disposition::Cancelled,
                code,
                Some("cleanup_pending:unsafe_path")
            )
        );
    }
    let mut direct = tx(
        "failed",
        Some("cancelled_incomplete; history_save_failed: read-only"),
    );
    direct.direct = true;
    assert_eq!(
        InstallerOutcome::from_transaction(&direct, None, None).disposition,
        Disposition::Cancelled
    );
    let mut committed = tx("committed", Some("history_save_failed: read-only"));
    committed.direct = true;
    let o = InstallerOutcome::from_transaction(&committed, None, None);
    assert_eq!(o.disposition, Disposition::Completed);
    assert!(o.error.is_some());
}
