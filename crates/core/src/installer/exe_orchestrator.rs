//! Static EXE member extraction into the selected target directory.
use super::{acquire, orchestrator as common};
use crate::{install, operation};
use patchhub_installer_worker::{production::WorkerRuntime, sf::Member, WorkerError};
use serde_json::json;
pub type Error = common::ZipTaskError;
type Result<T> = std::result::Result<T, Error>;
fn error(error: impl std::fmt::Display) -> Error {
    Error::new("exe_extract_failed", error.to_string())
}

fn worker_error(error: WorkerError) -> Error {
    if error.stage == "cancelled"
        || matches!(error.message.as_str(), "cancelled" | "task_cancelled")
    {
        return Error::code("cancelled");
    }
    Error::new(
        if error.stage == "extract" {
            "game_write_failed"
        } else {
            "exe_extract_failed"
        },
        error.to_string(),
    )
}

pub(crate) fn extract_exe(
    inputs: &common::ArchiveInstallInputs<'_>,
    deps: &common::ZipInstallDeps<'_>,
    binding: &super::requests::RequestBinding,
    acquired: acquire::AcquiredArchive,
    warnings: Vec<String>,
    runtime: &WorkerRuntime,
) -> Result<(install::DirectPlan, install::Transaction, String)> {
    let common::ArchiveInstallInputs {
        game,
        selection,
        operation,
        request_id,
    } = *inputs;
    let session = runtime
        .open_session(&acquired.path, &acquired.sha256, acquired.size, deps.cancel)
        .map_err(worker_error)?;
    let descriptor =
        json!({"action":"list_members", "exe_sha256":acquired.sha256,"exe_size":acquired.size});
    let response = session
        .list_members(
            &serde_json::to_vec(&descriptor).map_err(error)?,
            deps.cancel,
        )
        .map_err(worker_error)?
        .response;
    let members: Vec<Member> = serde_json::from_value(
        response
            .get("members")
            .cloned()
            .ok_or_else(|| error("missing archive members"))?,
    )
    .map_err(error)?;
    if members.is_empty() {
        return Err(error("empty_archive"));
    }
    let files: Vec<(String, u64)> = members
        .iter()
        .map(|member| (member.path.clone(), member.size))
        .collect();
    let total = members.iter().try_fold(0u64, |sum, m| {
        sum.checked_add(m.size)
            .ok_or_else(|| error("archive_size_overflow"))
    })?;
    // Input identity describes history only; it never binds game facts or scripts.
    let content = format!("exe-content-{}", acquired.sha256);
    common::boundary(deps, common::ArchiveKind::Exe(runtime))?;
    let mut plan = install::begin_direct_at(
        deps.paths.root(),
        game,
        &content,
        selection.map(|s| s.selection_id.as_str()),
        Some(&content),
        operation,
        &files,
        None,
    )
    .map_err(common::map_plan_error)?;
    for warning in warnings {
        plan.warning(warning);
    }
    if let Err(error) =
        common::record_plan(deps.paths, request_id, binding, &plan.plan_id, &content)
    {
        plan.warning(format!("request_history_failed: {error}"));
    }
    let mut writer = super::direct::DirectWriter::new(&members, &plan.targets);
    let mut wrote = false;
    let outcome: Result<Vec<(String, String)>> = (|| {
        common::boundary(deps, common::ArchiveKind::Exe(runtime))?;
        operation::stage("extracting", Some(total), Some(files.len()));
        let descriptor = json!({"action":"extract_members", "exe_sha256":acquired.sha256,"exe_size":acquired.size});
        let result = session.extract(
            &serde_json::to_vec(&descriptor).map_err(error)?,
            deps.cancel,
            &mut |chunk| writer.feed(chunk),
        );
        wrote = writer.opened_any();
        result.map_err(worker_error)?;
        writer.finish().map_err(worker_error)
    })();
    let transaction = common::finish_extraction(
        &mut plan,
        outcome,
        wrote,
        deps,
        common::ArchiveKind::Exe(runtime),
    )?;
    Ok((plan, transaction, content))
}
