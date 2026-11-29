/** Shared presentation defaults to the existing Chinese UI for non-Decky hosts. */
export type UiLanguage = "zh" | "en";
let language: UiLanguage = "zh";

export function setUiLanguage(value: unknown): UiLanguage {
  language = value === "zh" ? "zh" : "en";
  return language;
}

export function getUiLanguage(): UiLanguage {
  return language;
}

/** Interpolate only the selected built-in message; dynamic values are opaque. */
export function t(chinese: string, english: string, ...values: unknown[]): string {
  const message = language === "zh" ? chinese : english;
  return values.length ? message.replace(/\{(\d+)\}/g, (placeholder, index: string) =>
    Number(index) < values.length ? String(values[Number(index)]) : placeholder) : message;
}

import type { ActionBlocker, InstallerOutcome, PatchMatch, InstanceProjection, ScanReport, SourceCandidate, SourceSummary } from "../../contracts/generated/protocol";
export type { ManualDownloadInput } from "../../contracts/generated/protocol";
export type { ActionBlockerCode, ActionBlocker, ActionAvailability, PatchActions, SourceCandidate, DiscoveryDiagnostic, GameDiscovery, GameInstall, DiscoveryResult, GameMatch, GameMatchStatus, MatchGamesResult, MatchProgressEvent, MatchUpdateEvent, ProjectInstancesResult, SetSourceIntervalResult, SourceMatch, SourceProgressEvent, SourceRole, SourceStatus, SourceUpdateEvent, SourceUpdateResult, Transaction, InstallerOutcome, CacheInventory, BackupInventory, BackupCleanupResult, CleanupResult, InstallStage, DomainError } from "../../contracts/generated/protocol";
export type { PatchMatch as Patch, InstanceProjection as Install, SourceSummary as SourceSubscription, GameSourceSummary as GameSourceSubscription, PreviewReport as Preview, ProposedChange as Change } from "../../contracts/generated/protocol";
type Patch = PatchMatch;
type Install = InstanceProjection;
// Only host scan lifecycle metadata is added to the generated projection.
export type ScanResult = ScanReport & { generation?: number; scan_progress?: { completed: number; total: number; running: boolean } };
export type DisplayPatch = { kind: "installable"; key: string; patch: Patch; choices: Patch[] } | { kind: "discovery"; key: string; candidate: SourceCandidate };

export function candidateMatched(candidate: SourceCandidate): boolean {
  return ["appid", "verified_alias", "official_title"].includes(candidate.match_basis ?? "");
}
export function displayPatches(row: Install): DisplayPatch[] {
  // A trusted publisher match is the display basis; the fallback indexer's
  // candidates must not be shown next to it (p1-contract §7.1 rule 1).
  const candidates = (row.discovery?.candidates ?? [])
    .filter(candidate => row.discovery?.status !== "publisher_match" || candidate.source_id !== "hgamer");
  const discovery: DisplayPatch[] = [...candidates]
    .filter(candidate => !row.patches.some(patch => patch.candidate_id === candidate.candidate_id))
    .sort((a, b) => Number(a.source_id === "hgamer") - Number(b.source_id === "hgamer"))
    .map(candidate => ({ kind: "discovery", key: candidate.candidate_id, candidate }));
  const patches = row.patches.filter(patch => patch.compatibility === "manual_selection_required" || patch.actions.overwrite.available
    || !row.patches.some(other => other.candidate_id === patch.candidate_id && other.compatibility === "manual_selection_required" && other.actions.overwrite.available)).sort((a, b) => {
    const variant = (p: Patch) => row.discovery?.candidates.find(c => c.candidate_id === p.candidate_id)?.variant;
    const rank = (p: Patch) => variant(p) === "base" ? 0 : variant(p) === "unknown" ? 1 : 2;
    return rank(a) - rank(b);
  });
  const groups = new Map<string, Patch[]>();
  const choicesForDisplay = patches.filter(p => p.compatibility !== "manual_selection_required" || !p.download_url
    || !patches.some(other => other.candidate_id === p.candidate_id && other.compatibility !== "manual_selection_required" && other.actions.overwrite.available && other.download_url === p.download_url));
  for (const patch of choicesForDisplay) {
    const key = patch.candidate_id ? `candidate:${patch.source_id ?? ""}:${patch.candidate_id}` : patch.selection_id ?? patch.release_id;
    const choices = groups.get(key) ?? []; choices.push(patch); groups.set(key, choices);
  }
  return [...Array.from(groups, ([key, choices]) => {
    const patch = choices[0];
    const title = row.discovery?.candidates.find(c => c.candidate_id === patch.candidate_id)?.patch_title;
    return { kind: "installable" as const, key, patch: title ? { ...patch, name: title } : patch, choices };
  }), ...discovery];
}
export function hasMatchedPatch(row: Install): boolean {
  return row.patches.length > 0 || !!row.discovery?.candidates.some(candidateMatched);
}

export function installSummary(row: Install, scanning = false): string {
  if (row.patches.some(p => isManaged(p.detection.status) || isExternal(p.detection.status))) return t("已安装补丁", "Patch installed");
  if (row.patches.some(p => p.actions.overwrite.available && p.detection.status === "partial_or_conflict")) return t("补丁文件不完整，可覆盖安装", "Patch files are incomplete; reinstall to overwrite them");
  if (row.patches.some(p => p.actions.automatic.available)) return t("有可用补丁", "Patch available");
  if (row.patches.length || row.discovery?.candidates.length) return t("找到补丁来源", "Patch source found");
  if (scanning) return t("正在匹配补丁", "Matching patches");
  return t("暂无补丁结果", "No patch results yet");
}

export type Filter = "all" | "matched" | "installed" | "attention";

export function gameDisplayName(game: Install["game"]): string {
  return game.localized_name?.trim() || game.name;
}

export function isManaged(status: string): boolean {
  return status === "installed_managed";
}

export function isExternal(status: string): boolean {
  return status === "installed_external";
}

export function needsAttention(row: Install): boolean {
  return row.game.availability !== "installed" || row.patches.some(p =>
    p.blockers.length > 0 || p.detection.status === "partial_or_conflict"
    || (p.detection.status === "unknown" && p.support_level !== "discover_only")
  );
}

export function filterInstalls(rows: Install[], filter: Filter, query: string): Install[] {
  const search = query.trim().toLocaleLowerCase();
  return rows.filter(row => {
    if (search && !`${row.game.name} ${row.game.localized_name ?? ""} ${row.game.appid}`.toLocaleLowerCase().includes(search)) return false;
    if (filter === "matched") return hasMatchedPatch(row);
    if (filter === "installed") return row.patches.some(p => isManaged(p.detection.status) || isExternal(p.detection.status));
    if (filter === "attention") return needsAttention(row);
    return true;
  });
}

export function reason(code: string): string {
  // Display-only normalization of host exception labels; never used as protocol authority.
  const normalized = code.replace(/^(Error|RuntimeError|ValueError):\s*/, "");
  if (normalized.startsWith("exe_lua_call_unsupported:")) return t("安装器包含暂未支持的执行动作，无法自动安装。", "The installer contains execution actions that are not yet supported. Automatic installation is unavailable.");
  if (normalized.startsWith("exe_lua_control_flow_unsupported:")) return t("安装器包含暂未支持的动态流程，无法自动安装。", "The installer contains dynamic control flow that is not yet supported. Automatic installation is unavailable.");
  if (/^discovery_http_\d{3}$/.test(normalized)) return t("来源网页返回 HTTP {0}，请稍后重试。", "The source page returned HTTP {0}. Please try again later.", normalized.slice(-3));
  const labels: Record<string, string> = {
    source_refreshed: t("已实时查询", "Checked live"),
    source_not_modified: t("官网内容未变化", "Official site content is unchanged"),
    source_offline_cached: t("查询失败，使用上次成功查询的缓存", "Query failed; using the last successful cached result"),
    source_refresh_failed: t("补丁源查询失败，暂无可用缓存", "Patch source query failed; no usable cache is available"),
    source_browser_verification_required: t("站点请求验证尚未完成", "The site's request verification is not yet complete"),
    source_age_verification_required: t("站点要求本人年龄确认，自动更新未完成", "The site requires you to confirm your age; automatic updating is incomplete"),
    source_browser_load_failed: t("来源网页加载失败", "Could not load the source page"),
    source_list_missing: t("未取得来源补丁列表", "Could not retrieve the source's patch list"),
    source_partial: t("仅完成部分来源查询", "Only some sources were queried"),
    cached: t("已缓存，等待实时查询", "Cached; waiting for a live query"),
    not_refreshed: t("尚未查询", "Not queried yet"),
    invalid_source_cache: t("源缓存无效，请重新查询", "Source cache is invalid; query again"),
    source_not_enabled: t("补丁源已停用，请重新订阅后查询", "Patch source is disabled; resubscribe before querying"),
    complete: t("已查询来源", "Source queried"),
    cache_complete: t("已读取成功缓存", "Successful cached result loaded"),
    cache_partial: t("已读取部分缓存", "Partial cached result loaded"),
    not_queried: t("尚未查询，选择游戏后查找", "Not queried yet; select a game and search"),
    partial: t("查询尚未完整完成", "Query is not yet complete"),
    empty: t("已查询的来源未找到补丁", "No patches found in the queried sources"),
    failed: t("来源查询失败，显示上次结果", "Source query failed; showing previous results"),
    stale: t("显示上次结果，等待重新查询", "Showing previous results; waiting for a new query"),
    queued: t("等待查询来源", "Waiting to query sources"),
    // v5 six-state game match (p1-contract §7.1) plus per-source match records.
    pending: t("尚未匹配，请重新匹配", "Not matched yet; match again"),
    publisher_match: t("发行商来源找到补丁", "Patch found in a publisher source"),
    fallback_match: t("补丁索引（HGamer）找到补丁", "Patch found in the HGamer patch index"),
    no_match: t("已启用来源中未找到补丁", "No patches found in enabled sources"),
    incomplete: t("来源覆盖不完整，尚需更新来源", "Source coverage is incomplete; update sources"),
    matched: t("已匹配", "Matched"),
    no_index: t("来源尚无可用索引，请先更新来源", "No usable source index; update sources first"),
    index_incomplete: t("来源索引覆盖不完整，请先更新来源", "Source index coverage is incomplete; update sources first"),
    no_candidate: t("来源索引中未找到候选", "No candidates found in the source index"),
    detail_incomplete: t("来源详情尚未查完", "Source details are not fully queried yet"),
    detail_failed: t("来源详情查询失败", "Source detail query failed"),
    disabled: t("补查来源已关闭", "Fallback source lookup is disabled"),
    not_needed: t("无需补查", "No fallback lookup needed"),
    artifact_format_conflict: t("索引标示与上游文件格式不一致，当前仅提供来源引导。", "The indexed format differs from the upstream file format. Only a source reference is available for now."),
    version_conflict: t("来源中的补丁版本描述不一致，请核对原始说明。", "Patch version descriptions differ between sources. Check the original instructions."),
    dlc_unknown: t("DLC 拥有和安装状态待确认，请按实际版本选择。", "DLC ownership and installation status are unconfirmed. Select the patch for your actual edition."),
    dlc_conditions_unknown: t("DLC 适用条件待确认，请核对发布页说明。", "DLC eligibility conditions are unconfirmed. Check the release-page instructions."),
    outside_japan_only: t("发布页注明仅适用于日本以外地区，请核对原始说明。", "The release page says this applies only outside Japan. Check the original instructions."),
    fresh: t("已实时核查", "Verified live"),
    language_unknown: t("补丁语言待确认，请核对来源说明。", "Patch language is unconfirmed. Check the source instructions."),
    source_access_restricted: t("网站访问受限，可打开来源网页查看。", "Website access is restricted. Open the source page to view it."),
    source_structure_changed: t("网站页面结构已变化，保留上次查询结果。", "The website layout has changed. Previous query results have been retained."),
    discovery_budget_exhausted: t("本次查询时间已用尽，显示已取得的结果。", "The query time limit was reached. Showing the results retrieved so far."),
    discovery_detail_budget_exhausted: t("本次详情查询已达到上限，显示已取得的结果。", "The detail-query limit was reached. Showing the results retrieved so far."),
    discovery_index_incomplete: t("来源目录尚未查完，可重新查找以继续获取。", "The source catalog is not fully queried yet. Search again to continue."),
    discovery_retry_exhausted: t("来源仍暂不可用，显示上次成功结果。", "The source is still temporarily unavailable. Showing the last successful results."),
    discovery_challenge: t("来源网页需要验证码或访问确认，可在浏览器中打开。", "The source page requires a CAPTCHA or access confirmation. Open it in a browser."),
    discovery_compressed_response: t("来源网页的压缩格式暂不支持，保留上次查询结果。", "The source page uses an unsupported compression format. Previous query results have been retained."),
    discovery_pagination_cycle: t("来源网页的分页链接重复，查询已停止。", "Repeated pagination links were detected on the source page. The query has stopped."),
    discovery_request_cycle: t("来源网页的跳转链接重复，查询已停止。", "Repeated redirect links were detected on the source page. The query has stopped."),
    discovery_search_structure_changed: t("来源搜索页面结构已变化，保留上次查询结果。", "The source search-page layout has changed. Previous query results have been retained."),
    discovery_structure_changed: t("来源页面结构已变化，保留上次查询结果。", "The source-page layout has changed. Previous query results have been retained."),
    invalid_source_rule: t("补丁源规则格式不正确", "Invalid patch-source rule format"),
    invalid_source_columns: t("表格列配置不正确", "Invalid table-column configuration"),
    unsupported_source_adapter: t("此网站的解析适配器尚未提供", "A parser for this website is not available yet"),
    source_exists_or_adapter_unavailable: t("源已存在，或解析适配器不可用", "The source already exists, or its parser is unavailable"),
    library_unavailable: t("Steam 库不可访问，请检查磁盘或 SD 卡是否已挂载。", "The Steam library is inaccessible. Check that the drive or SD card is mounted."),
    instance_not_found: t("游戏实例已变化，请重新扫描。", "The game instance has changed. Scan again."),
    release_not_found: t("补丁版本不在当前目录中，请重新扫描。", "This patch version is not in the current catalog. Scan again."),
    version_incompatible: t("游戏版本尚未验证，不能自动安装。", "The game version has not been verified. Automatic installation is unavailable."),

    hash_mismatch: t("导入包哈希与审核记录不符。", "The imported package's hash does not match the reviewed record."),
    file_changed: t("游戏文件已变化，请重新预览。", "Game files have changed. Generate a new preview."),
    recovery_conflict: t("检测到恢复冲突，已保留后续修改。", "A recovery conflict was detected. Later changes have been preserved."),
    unsupported_method: t("当前核心版本尚不支持此操作。", "The current core version does not support this operation yet."),
    no_archive_selected: t("请先选择本地 ZIP 文件。", "Select a local ZIP file first."),
    build_not_verified: t("当前游戏 build 尚未审核，自动安装已禁用。", "The current game build has not been reviewed. Automatic installation is disabled."),
    platform_not_verified: t("当前平台尚未审核，自动安装已禁用。", "The current platform has not been reviewed. Automatic installation is disabled."),
    source_requires_guidance: t("此条目提供补丁来源引导，尚不能自动安装。", "This entry provides a patch-source reference. Automatic installation is not available yet."),
    exe_profile_missing: t("此 EXE 补丁尚未完成安装审核，请查看来源说明。", "Installation review is incomplete for this EXE patch. Check the source instructions."),
    exe_profile_not_reviewed: t("此 EXE 补丁尚未完成安装审核，请查看来源说明。", "Installation review is incomplete for this EXE patch. Check the source instructions."),
    exe_pipeline_unavailable: t("此 EXE 补丁的安全安装流程尚未开放，请查看来源说明。", "The safe installation workflow for this EXE patch is not available yet. Check the source instructions."),
    exe_profile_changed: t("此补丁的审核记录已变化，请重新查询。", "The reviewed record for this patch has changed. Query again."),
    exe_release_invalid: t("补丁选择已失效，请重新查询。", "The patch selection is no longer valid. Query again."),
    exe_candidate_changed: t("补丁信息已变化，请重新查询。", "Patch information has changed. Query again."),
    exe_candidate_stale: t("补丁信息已过期，请重新查询。", "Patch information has expired. Query again."),
    exe_source_changed: t("补丁源规则已变化，请重新查询。", "Patch-source rules have changed. Query again."),
    exe_source_disabled: t("补丁源已停用，暂不能安装。", "The patch source is disabled. Installation is unavailable for now."),
    exe_no_direct_download: t("补丁暂不能直接下载，请查看来源说明。", "A direct download is not available for this patch. Check the source instructions."),
    exe_download_url_invalid: t("下载地址不符合安全要求，请查看来源说明。", "The download URL does not meet safety requirements. Check the source instructions."),
    exe_manual_import_not_supported: t("此 EXE 补丁需要从官方来源自动下载。", "This EXE patch must be downloaded automatically from its official source."),
    exe_prepare_first: t("请先下载并检查 EXE 补丁，生成安装计划。", "Download and check the EXE patch first to generate an installation plan."),
    exe_confirmation_invalid: t("安装状态已失效，请重新安装。", "The installation state is no longer valid. Start installation again."),
    exe_confirmation_changed: t("安装确认已失效，请重新准备安装。", "The installation confirmation is no longer valid. Prepare the installation again."),
    exe_conditions_confirmation_required: t("当前游戏的安装条件未能自动核验。", "This game's installation conditions could not be verified automatically."),
    exe_installer_condition_mismatch: t("当前游戏文件不满足安装器的前置条件，请检查游戏版本与 DLC。", "The current game files do not meet the installer's requirements. Check the game version and DLC."),
    exe_analysis_required: t("需要重新检查官方安装包后才能安装或重装。", "The official package must be checked again before installation or reinstallation."),
    exe_event_order_unsupported: t("安装器事件结构暂未支持。", "The installer's event structure is not supported yet."),
    exe_object_class_unsupported: t("安装器使用了暂未支持的对象类型。", "The installer uses an object type that is not supported yet."),
    exe_project_options_unsupported: t("安装器使用了暂未支持的项目设置。", "The installer uses project settings that are not supported yet."),
    exe_file_actions_or_options_unsupported: t("安装器文件动作或覆盖设置暂未支持。", "The installer's file actions or overwrite settings are not supported yet."),
    exe_user_data_target_unsupported: t("安装包包含存档或用户数据覆盖，已停止安装。", "The package would overwrite saves or user data. Installation has stopped."),
    exe_terms_changed: t("安装包已变化，请重新安装。", "The package has changed. Start installation again."),
    exe_dlc_required: t("此补丁需要指定的 DLC，当前游戏不符合条件。", "This patch requires specific DLC, and the current game does not meet that requirement."),
    exe_dlc_excluded: t("此补丁不适用于当前安装的 DLC。", "This patch does not apply to the currently installed DLC."),
    exe_manifest_unavailable: t("无法读取游戏版本信息，请检查 Steam 游戏安装。", "Could not read game-version information. Check the Steam game installation."),
    exe_manifest_invalid: t("游戏版本信息无效，请检查 Steam 游戏安装。", "Game-version information is invalid. Check the Steam game installation."),
    exe_manifest_duplicate: t("游戏版本信息冲突，请重新扫描。", "Game-version information conflicts. Scan again."),
    exe_baseline_invalid: t("已审核的游戏文件条件无效，暂不能安装。", "The reviewed game-file conditions are invalid. Installation is unavailable for now."),
    exe_game_file_changed: t("游戏原文件已变化，请重新准备安装。", "Original game files have changed. Prepare the installation again."),
    exe_game_facts_changed: t("游戏状态已变化，请重新准备安装。", "The game state has changed. Prepare the installation again."),
    exe_game_identity_changed: t("游戏实例已变化，请重新扫描。", "The game instance has changed. Scan again."),
    exe_linked_game_file: t("游戏文件存在不安全的链接，已停止安装。", "Game files contain an unsafe link. Installation has stopped."),
    exe_game_file_limit: t("游戏文件超出检查限制，暂不能安装。", "Game files exceed the inspection limit. Installation is unavailable for now."),
    exe_state_insufficient_space: t("插件状态目录空间不足，请清理空间后重试。", "The plugin's state directory does not have enough space. Free up space and try again."),
    exe_target_insufficient_space: t("游戏所在磁盘空间不足，请清理空间后重试。", "The game's drive does not have enough space. Free up space and try again."),
    exe_payload_changed: t("安装包内容已变化，请重新查找补丁。", "Package contents have changed. Search for the patch again."),
    exe_extract_failed: t("从安装包提取文件失败，安装未完成。", "Could not extract files from the package. Installation is incomplete."),
    exe_manifest_changed: t("安装包文件清单已变化，请重新安装。", "The package file manifest has changed. Start installation again."),
    exe_worker_evidence_changed: t("安装包检查结果不一致，请重新安装。", "Package inspection results are inconsistent. Start installation again."),
    exe_policy_identity_changed: t("安装计划关联的游戏或补丁已变化，请重新准备。", "The game or patch associated with the installation plan has changed. Prepare it again."),
    exe_policy_invalid: t("安装计划记录无效，请重新准备。", "The installation-plan record is invalid. Prepare it again."),
    exe_policy_unavailable: t("安装计划记录不可用，请重新准备。", "The installation-plan record is unavailable. Prepare it again."),
    exe_existing_state_invalid: t("已有安装记录无法安全读取，请先处理操作记录。", "The existing installation record cannot be read safely. Resolve the operation records first."),
    exe_core_job_invalid: t("安装任务记录无效，请重新准备。", "The installation-task record is invalid. Prepare it again."),
    exe_core_plan_invalid: t("安装计划无效，请重新准备。", "The installation plan is invalid. Prepare it again."),
    invalid_exe_profile: t("补丁审核资料无效，暂不能自动安装。", "Patch review information is invalid. Automatic installation is unavailable for now."),
    exe_profile_mismatch: t("安装包已变化，需要重新审核后才能安装。", "The package has changed and must be reviewed again before installation."),
    exe_registry_changed: t("补丁来源或审核记录已变化，请重新查询。", "The patch source or reviewed record has changed. Query again."),
    zip_wrapped_layout_unsupported: t("无法确认此压缩包的安装目录结构，请查看来源安装说明。", "The archive's installation layout could not be confirmed. Check the source installation instructions."),
    exe_worker_unavailable: t("无法安全检查此安装包，请稍后重试或查看来源说明。", "This package cannot be inspected safely. Try again later or check the source instructions."),
    exe_worker_failed: t("检查安装包失败，未修改游戏文件。", "Package inspection failed. No game files were changed."),
    exe_worker_invalid_response: t("安装包检查结果无效，未修改游戏文件。", "Package inspection results are invalid. No game files were changed."),
    exe_worker_timeout: t("检查安装包超时，请稍后重试。", "Package inspection timed out. Try again later."),
    exe_worker_response_limit: t("安装包检查结果超出安全限制。", "Package inspection results exceed the safety limit."),
    exe_worker_input_output_overlap: t("检查目录不安全，已停止处理安装包。", "The inspection directory is unsafe. Package processing has stopped."),
    exe_worker_path_invalid: t("安装包检查路径无效，已停止处理。", "The package-inspection path is invalid. Processing has stopped."),
    exe_descriptor_limit: t("无法安全限制检查任务，暂不能自动安装。", "The inspection task cannot be safely constrained. Automatic installation is unavailable for now."),
    exe_baseline_mismatch: t("游戏版本或原文件与已审核版本不符，请核对游戏版本。", "The game version or original files do not match the reviewed version. Check the game version."),
    exe_dlc_mismatch: t("当前 DLC 状态不符合此补丁的适用条件。", "The current DLC state does not meet this patch's eligibility conditions."),
    exe_conditions_required: t("请确认游戏版本与 DLC 适用条件。", "Confirm the game version and DLC eligibility conditions."),
    exe_insufficient_space: t("检查或安装此补丁所需空间不足，请清理空间后重试。", "There is not enough space to inspect or install this patch. Free up space and try again."),
    game_not_ready: t("游戏尚未完整安装或库不可访问，请检查 Steam 下载状态。", "The game is not fully installed or its library is inaccessible. Check Steam's download status."),




    plan_has_blockers: t("安装计划存在阻止条件，请先处理列出的问题。", "The installation plan has blockers. Resolve the listed issues first."),
    game_closed_confirmation_required: t("请关闭游戏并暂停 Steam 更新后确认。", "Close the game and pause Steam updates, then confirm."),
    game_changed_or_unavailable: t("游戏版本或库状态已变化，请重新扫描和预检。", "The game version or library state has changed. Scan and run preflight checks again."),
    installer_busy: t("另一项安装或恢复正在执行，请等待完成。", "Another installation or recovery is in progress. Wait for it to finish."),
    game_busy: t("此游戏正在被另一项事务处理，请等待完成。", "Another transaction is processing this game. Wait for it to finish."),
    insufficient_space: t("安装所需磁盘空间不足；请查看所需、可用空间与对应磁盘，清理后重试。", "There is not enough disk space to install. Check the required space, available space and affected drive; free up space and try again."),
    resource_limit: t("ZIP 目录或安装计划的元数据超出当前资源预算，请检查压缩包结构。", "The ZIP directory or installation-plan metadata exceeds the current resource budget. Check the archive structure."),
    zip_metadata_invalid: t("ZIP 目录信息无效，请检查补丁文件是否完整。", "ZIP directory information is invalid. Check that the patch file is complete."),
    download_size_overflow: t("补丁文件尺寸超出系统可表示范围，无法安全下载。", "The patch file size exceeds the system's representable range. It cannot be downloaded safely."),
    zip_size_overflow: t("ZIP 文件尺寸超出系统可表示范围，无法安全安装。", "The ZIP file size exceeds the system's representable range. It cannot be installed safely."),
    managed_install_exists_or_needs_recovery: t("已有托管安装或待恢复事务；请先恢复未完成事务，或使用覆盖安装。", "A managed installation or transaction requiring recovery already exists. Recover the unfinished transaction first, or use overwrite installation."),
    artifact_hash_mismatch: t("安装包与已审核记录不符，请重新核对下载包。", "The package does not match the reviewed record. Check the downloaded package again."),
    artifact_size_mismatch: t("安装包大小与已审核记录不符，请确认下载完整。", "The package size does not match the reviewed record. Confirm that the download is complete."),
    state_overlaps_game: t("状态目录与游戏目录重叠，已阻止写入。", "The state directory overlaps the game directory. Writing has been blocked."),
    backup_missing_or_changed: t("原版备份丢失或已变化，无法安全还原。", "The original backup is missing or has changed. Safe restoration is unavailable."),
    archive_outside_downloads: t("请将 ZIP 放入 Deck 用户的 Downloads 目录再导入。", "Place the ZIP in the Deck user's Downloads directory before importing it."),
    invalid_archive: t("所选文件不是可读取的普通 ZIP。", "The selected file is not a readable regular ZIP file.")
    ,source_not_released: t("来源页面尚未发布此补丁，暂不能下载。", "The source page has not released this patch yet. Download is unavailable.")
    ,publisher_prepare_first: t("请先自动下载并准备安装，获取文件变更计划。", "Use automatic download and prepare the installation first to obtain a file-change plan.")
    ,publisher_state_unavailable: t("本机补丁安装记录不可读取，请检查状态目录。", "The local patch-installation record cannot be read. Check the state directory.")
    ,publisher_existing_transaction: t("已有安装或待恢复记录，请先卸载或修复。", "An installation or recovery record already exists. Uninstall or repair it first.")
    ,publisher_match_changed: t("来源中的游戏匹配已变化，请重新扫描。", "The game's source match has changed. Scan again.")
    ,cancelled: t("安装已取消，没有修改游戏文件。", "Installation was canceled. No game files were changed.")
    ,cancelled_incomplete: t("安装已取消，但已写入的文件未恢复。可重新安装补丁；如需恢复游戏本体，请使用 Steam 验证游戏文件。", "Installation was canceled, but files already written were not restored. You can reinstall the patch. To restore the base game, use Steam's Verify integrity of game files.")
    ,install_incomplete: t("安装未完成，已写入的文件未恢复。可重新安装补丁；如需恢复游戏本体，请使用 Steam 验证游戏文件。", "Installation is incomplete, and files already written were not restored. You can reinstall the patch. To restore the base game, use Steam's Verify integrity of game files.")
    ,game_write_failed: t("写入游戏文件失败，安装未完成。", "Could not write game files. Installation is incomplete.")
    ,game_sync_failed: t("同步游戏文件失败，安装未完成。", "Could not sync game files. Installation is incomplete.")
    ,download_cancelled: t("已取消获取或校验，没有执行安装。", "Download or verification was canceled. No installation was performed.")
    ,download_http_error: t("下载服务返回错误，请稍后重试。", "The download service returned an error. Try again later.")
    ,download_network_error: t("补丁下载网络连接失败，请检查网络后重试。", "The patch download could not connect to the network. Check your connection and try again.")
    ,download_not_zip: t("下载内容不是有效 ZIP，未执行安装。", "The downloaded content is not a valid ZIP. No installation was performed.")
     ,app_update_cancelled: t("已停止当前操作，正在更新应用。", "The current operation has stopped. Updating the app.")
     ,task_cancelled: t("已取消安装，未提交更改。", "Installation was canceled. No changes were committed.")
     ,install_in_progress: t("已有安装任务正在进行，请等待完成。", "An installation task is already running. Wait for it to finish.")
     ,request_id_required: t("安装请求缺少标识，请重试。", "The installation request is missing its identifier. Try again.")
     ,invalid_request_id: t("安装请求标识无效，请重试。", "The installation-request identifier is invalid. Try again.")
     ,request_id_binding_conflict: t("安装请求与当前选择不一致，请重试。", "The installation request does not match the current selection. Try again.")
     ,install_request_in_progress_or_interrupted: t("上一次安装请求未完成，请稍后重试或先恢复。", "The previous installation request did not finish. Try again later or recover it first.")
     ,request_transaction_missing: t("安装结果记录缺失，请重新扫描。", "The installation-result record is missing. Scan again.")
     ,unsupported_protocol: t("核心版本与客户端协议不一致，请更新客户端。", "The core version and client protocol do not match. Update the client.")
     ,invalid_request: t("安装请求格式无效。", "The installation-request format is invalid.")
     ,core_process_failed: t("核心进程未能完成操作，请重试。", "The core process could not complete the operation. Try again.")
     ,core_binary_missing: t("缺少核心程序，请重新安装客户端。", "The core executable is missing. Reinstall the client.")
     ,state_dir_required: t("状态目录不可用，请检查应用数据目录。", "The state directory is unavailable. Check the app data directory.")
     ,capability_mismatch: t("核心能力与客户端要求不一致，请更新客户端或核心后重试。", "The core's capabilities do not match the client's requirements. Update the client or core and try again.")
     ,contract_mismatch: t("客户端与核心的安装契约不一致，请更新客户端。", "The client and core installation contracts do not match. Update the client.")
     ,installer_schema_unsupported: t("安装器数据结构版本不受支持，请更新客户端与核心。", "The installer data-schema version is unsupported. Update the client and core.")
     ,cleanup_failed: t("临时文件清理失败；安装已完成，可稍后重新扫描确认。", "Temporary-file cleanup failed. Installation is complete; scan again later to confirm.")
     ,task_required: t("此操作必须通过安装任务执行，请从安装按钮重新发起。", "This operation must run through an installation task. Start again from the Install button.")
     ,invalid_selection_id: t("补丁选择标识无效，请重新查找来源。", "The patch-selection identifier is invalid. Search sources again.")
     ,selection_not_found: t("补丁选择已不在来源结果中，请重新查找。", "The selected patch is no longer in the source results. Search again.")
     ,discovery_candidate_revalidation_incomplete: t("部分已知补丁尚未完成核验，保留上次候选，请继续查找。", "Some known patches are not fully verified yet. Previous candidates have been retained; continue searching.")
     ,selection_stale: t("补丁来源记录与当前解析版本不兼容，请重新查找来源。", "The patch-source record is incompatible with the current parser version. Search sources again.")

     ,selection_required: t("缺少补丁选择，请重新选择。", "No patch is selected. Select one again.")

     ,zip_download_unavailable: t("此来源未提供可下载的 ZIP，请查看来源说明。", "This source does not provide a downloadable ZIP. Check the source instructions.")
     ,zip_download_ambiguous: t("来源提供了多个 ZIP 下载，无法唯一确定，请查看来源说明。", "The source offers multiple ZIP downloads, so a unique selection could not be made. Check the source instructions.")
     ,exe_candidate_variant_unsupported: t("此补丁的版本类型暂不支持自动安装，请查看来源说明。", "Automatic installation does not yet support this patch variant. Check the source instructions.")
     ,exe_candidate_ambiguous: t("来源为此补丁提供了多个可下载项，无法唯一确定。", "The source offers multiple downloadable items for this patch, so a unique selection could not be made.")
     ,exe_download_ambiguous: t("来源提供了多个 EXE 下载地址，无法唯一确定。", "The source offers multiple EXE download URLs, so a unique selection could not be made.")
     ,exe_conditions_not_satisfied: t("当前游戏不满足安装器的条件，请检查游戏版本与 DLC。", "The current game does not meet the installer's conditions. Check the game version and DLC.")
     ,exe_route_unimplemented: t("此平台暂不支持 EXE 自动安装，请查看来源说明。", "Automatic EXE installation is not yet supported on this platform. Check the source instructions.")
     ,download_hash_mismatch: t("下载文件与来源记录不一致，已停止安装。", "The downloaded file does not match the source record. Installation has stopped.")
     ,download_failed: t("补丁下载失败，请检查网络后重试。", "Patch download failed. Check your connection and try again.")
     ,analysis_failed: t("安装包分析失败，请查看来源说明。", "Package analysis failed. Check the source instructions.")
     ,plan_failed: t("生成安装计划失败，请重试或查看来源说明。", "Could not generate an installation plan. Try again or check the source instructions.")
     ,reinstall_content_identity_changed: t("补丁内容已更新，暂不支持直接叠加安装。", "The patch content has been updated. Direct installation over the existing patch is not supported yet.")
     ,reinstall_unowned_or_incomplete: t("无法确认上次安装记录，暂不能直接重装。", "The previous installation record could not be confirmed. Direct reinstallation is unavailable for now.")
     ,source_not_subscribed: t("尚未订阅此来源，请在来源管理中订阅后重试。", "You have not subscribed to this source. Subscribe in source management and try again.")
  };
  return labels[normalized] ?? normalized;
}

export function workflowState(value: string): string {
  const labels: Record<string, string> = {
    manual_selection_required: t("按所选下载项安装", "Install the selected download"),
    discover_only: t("查看补丁来源", "View patch source"), manual_download: t("手动下载导入", "Download manually and import"), managed_zip: t("审核 ZIP 安装", "Reviewed ZIP installation"), unsupported: t("暂不支持", "Not supported yet"),
    publisher_zip: t("ZIP · 默认解压至游戏根目录", "ZIP · Extract to the game root by default"), publisher_exe: t("EXE · 解压至游戏根目录", "EXE · Extract to the game root"), publisher_default: t("按根目录生成计划，效果待验证", "Plan for the game root; results not yet verified"),
    archive_extraction: t("解压覆盖到目标目录", "Extract and overwrite the target directory"), signed: t("已验证签名", "Signature verified"), unsigned_development: t("未签名开发目录", "Unsigned development catalog"),
    planned: t("已生成计划", "Plan generated"), backing_up: t("正在备份", "Backing up"), backed_up: t("备份完成", "Backup complete"), applying: t("正在写入", "Writing files"), committed: t("安装完成", "Installation complete"),
    failed: t("安装未完成", "Installation incomplete"),
    rolling_back: t("正在回滚", "Rolling back"), rolled_back: t("已回滚", "Rolled back"), uninstalling: t("正在卸载", "Uninstalling"), uninstalled: t("已卸载", "Uninstalled"), needs_recovery: t("需要恢复", "Recovery required"),
    add: t("新增", "Add"), replace: t("替换", "Replace")
  };
  return labels[value] ?? value;
}

export function patchState(status: string): string {
  const labels: Record<string, string> = {
    not_detected: t("未检测到", "Not detected"), installed_managed: t("已安装 / 托管", "Installed / managed"), installed_external: t("已安装 / 外部", "Installed / external"),
    partial_or_conflict: t("部分安装或文件冲突", "Partial installation or file conflict"), unknown: t("状态未知", "Status unknown")
  };
  return labels[status] ?? status;
}


/** Input choice uses authoritative dynamic-selection snapshot facts. */
export function primaryInstallAction(patch: Patch | null | undefined) {
  const primary = patch?.actions.primary;
  const input = primary?.input === "automatic" ? "automatic" : "unavailable";
  const available = !!patch && input === "automatic" && patch.actions.automatic.available;
  return { operation: primary?.operation ?? "overwrite", label: primary?.label ?? "install", input, available };
}
export function installInput(patch: Patch | null | undefined): string | null {
  return patch?.actions.primary.input === "automatic" && patch.actions.automatic.available ? "" : null;
}
export function actionBlockers(patch: Patch | null | undefined): ActionBlocker[] {
  if (!patch) return [];
  const input = patch.actions.primary.input;
  const selected = input === "automatic" ? patch.actions.automatic.blockers : patch.actions.overwrite.blockers;
  const seen = new Set<string>();
  return selected.filter(blocker => { const key = `${blocker.code}\0${blocker.detail ?? ""}`;
    if (seen.has(key)) return false; seen.add(key); return true; });
}
export function progressPercent(done: number, total: number | null | undefined): number | null {
  if (total == null || !Number.isFinite(total) || total <= 0 || !Number.isFinite(done)) return null;
  return Math.min(100, Math.max(0, done / total * 100));
}
export function progressStageLabel(stage: string, substage?: string | null): string {
  const labels: Record<string, string> = { connecting:t("正在连接", "Connecting"), downloading:t("正在下载", "Downloading"), validating:t("正在核对", "Verifying"), reading_archive:t("正在读取归档目录", "Reading archive directory"), extracting:t("正在提取", "Extracting"), planning:t("正在准备", "Preparing"), applying:t("正在写入", "Writing files"), rolling_back:t("正在回滚", "Rolling back"), cleanup:t("正在清理", "Cleaning up"), backing_up:t("正在备份", "Backing up"), writing:t("正在写入", "Writing files"), committing:t("正在提交", "Committing") };
  return labels[substage ?? stage] ?? stage;
}
export function safeSourceUrl(value: string): boolean {
  try { const url = new URL(value);
    if (url.protocol !== "https:" || url.username || url.password || (url.port && url.port !== "443")) return false;
    const host = url.hostname.toLowerCase();
    if (host.endsWith(".")) return false;
    return host.includes(".") && host !== "localhost" && !host.endsWith(".localhost") && !host.endsWith(".local") && !host.includes(":") && !/^\d+\.\d+\.\d+\.\d+$/.test(host);
  } catch { return false; }
}
export function sourceRefreshFailed(status: string | null | undefined): boolean {
  return ["failed", "source_refresh_failed", "source_offline_cached"].includes(status ?? "") || /^discovery_http_\d{3}$/.test(status ?? "");
}
export function sourceQueryComplete(status: string | null | undefined): boolean {
  return ["complete", "empty", "cache_complete", "publisher_match", "fallback_match", "no_match"].includes(status ?? "");
}
/** New invocation outcomes use core disposition; historical transaction display is separate. */
export function installationResult(outcome: InstallerOutcome, overwrite = false): string {
  if (outcome.disposition === "completed") {
    const message = outcome.direct ? t("文件已解压到目标目录", "Files extracted to the target directory") : overwrite ? t("覆盖安装完成", "Overwrite installation complete") : t("安装完成", "Installation complete");
    return outcome.error ? t("{0}。提示：{1}", "{0}. Note: {1}", message, outcome.error) : message;
  }
  if (outcome.recovery?.required) return t("历史安装未完成；旧备份保持只读，可重新安装补丁。", "An earlier installation did not finish. Old backups remain read-only; you can reinstall the patch.");
  if (outcome.disposition === "cancelled") return outcome.cause?.code === "cancelled_incomplete" ? reason("cancelled_incomplete") : t("任务已安全取消。", "Task canceled safely.");
  const failure = outcome.cause?.code ?? outcome.recovery?.code ?? "installation_failed";
  const detail = outcome.cause?.detail ?? outcome.recovery?.detail;
  // Direct EXE installs leave already-written files in place on failure or
  // cancellation; the warning itself is the complete message.
  if (failure === "install_incomplete" || failure === "cancelled_incomplete") {
    return reason(failure);
  }
  return t("安装未完成：{0}{1}", "Installation incomplete: {0}{1}", reason(failure), detail ? ` · ${detail}` : "");
}

export function sourceRefreshSucceeded(status: string | null | undefined): boolean {
  return ["fresh", "source_refreshed", "source_not_modified"].includes(status ?? "");
}

/** Display an untrusted URL filename without letting malformed escapes break rendering. */
export function downloadFileName(value: string): string {
  try {
    const raw = new URL(value).pathname.split("/").pop() || value;
    try { return decodeURIComponent(raw); } catch { return raw; }
  } catch { return value; }
}

// -- v5 game match / source schedule display (shared by both host UIs) ------

export function sourceCoverageComplete(source: Pick<SourceSummary, "complete"> | null | undefined): boolean {
  return source?.complete === true;
}

export function sourceCoverageText(source: Pick<SourceSummary, "complete" | "status"> | null | undefined): string {
  if (!source) return t("来源状态未知", "Source status unknown");
  if (source.complete) return t("索引覆盖完整", "Index coverage complete");
  return t("索引覆盖不完整，尚需更新来源", "Index coverage is incomplete; update sources");
}

export const SOURCE_INTERVAL_PRESETS: { hours: number; label: string }[] = [
  { hours: 0, get label() { return t("关闭", "Off"); } },
  { hours: 6, get label() { return t("6 小时", "6 hours"); } },
  { hours: 12, get label() { return t("12 小时", "12 hours"); } },
  { hours: 24, get label() { return t("24 小时", "24 hours"); } },
  { hours: 72, get label() { return t("3 天", "3 days"); } },
  { hours: 168, get label() { return t("7 天", "7 days"); } },
  { hours: 336, get label() { return t("14 天", "14 days"); } },
];

export function sourceIntervalOptions(): { data: number; label: string }[] {
  return SOURCE_INTERVAL_PRESETS.map(({ hours, label }) => ({ data: hours, label }));
}

export function sourceIntervalLabel(hours: number | null | undefined): string {
  const value = hours ?? 0;
  return SOURCE_INTERVAL_PRESETS.find(preset => preset.hours === value)?.label ?? t("{0} 小时", "{0} hours", value);
}

export function formatUnixSeconds(value: number | null | undefined): string {
  return value == null ? "—" : new Date(value * 1000).toLocaleString();
}

export function sourceLastSuccessText(source: { cached_at?: number | null }): string {
  return source.cached_at == null ? t("尚未成功更新", "No successful update yet") : formatUnixSeconds(source.cached_at);
}

export function sourceLastAttemptText(source: { checked_at?: number | null; status?: string | null }): string {
  if (source.checked_at == null) return t("尚未尝试", "Not attempted yet");
  return `${formatUnixSeconds(source.checked_at)} · ${reason(source.status ?? "")}`;
}

export function sourceNextDueText(
  source: { interval_hours?: number | null; next_due_at?: number | null },
  now = Date.now(),
): string {
  const hours = source.interval_hours ?? 0;
  if (!hours) return t("自动更新已关闭", "Automatic updates are off");
  if (source.next_due_at == null) return t("每 {0}；等待首次成功更新", "Every {0}; waiting for the first successful update", sourceIntervalLabel(hours));
  return source.next_due_at * 1000 <= now
    ? t("已到更新周期（每 {0}）", "Update due (every {0})", sourceIntervalLabel(hours))
    : t("下次 {0}（每 {1}）", "Next: {0} (every {1})", formatUnixSeconds(source.next_due_at), sourceIntervalLabel(hours));
}

/** Task phase for `source_progress` and `match_progress` events. */
export function sourcePhaseLabel(phase: string | null | undefined): string {
  const labels: Record<string, string> = {
    inventory: t("扫描游戏库", "Scanning game library"), index: t("更新来源索引", "Updating source index"), details: t("获取补丁详情", "Fetching patch details"),
    matched: t("匹配游戏", "Matching games"), fallback: t("补查补丁索引", "Checking the fallback patch index"),
      browser_verification: t("等待站点请求验证", "Waiting for site request verification"), browser_collect: t("读取来源列表", "Reading source list"),
  };
  return labels[phase ?? ""] ?? t("准备中", "Preparing");
}
