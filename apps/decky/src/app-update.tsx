import { t } from "@patchhub/ui";
import { callable, toaster } from '@decky/api';
import { DialogButton, Field, PanelSection, PanelSectionRow, Navigation } from '@decky/ui';
import { useEffect, useRef, useState } from 'react';
import { settingsRoutes } from './route';
import { updateProgressLabel, updateExecuting, type UpdateExecution } from './app-update-view';

type Update = { state: string; current?: string; tag?: string; notes?: string; published_at?: string; needs_recovery?: boolean;
  error?: string; skipped?: boolean; execution?: UpdateExecution | null };
const status = callable<[], Update>('get_app_update_status');
const check = callable<[], Update>('check_app_update');
const start = callable<[string, number], Update>('start_app_update');
const restart = callable<[number], Update>('restart_app_update_client');
const recover = callable<[], Update>('recover_app_update');
const claimNotice = callable<[], Update | null>('claim_app_update_notice');

function useUpdateStatus(initial: Update) {
  const [value, setValue] = useState(initial);
  const [error, setError] = useState<string>();
  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    const refresh = async () => {
      try { const next = await status(); if (active) { setValue(next); setError(undefined); } }
      catch (e) { if (active) setError(String(e)); }
      finally { if (active) timer = setTimeout(() => void refresh(), 1000); }
    };
    void refresh();
    return () => { active = false; clearTimeout(timer); };
  }, []);
  return { value, setValue, error };
}

export async function waitForAppUpdate() {
  while (true) {
    const value = await status();
    if (!['preparing', 'applying'].includes(value.execution?.state ?? '')) {
      if (value.needs_recovery) throw new Error(t("应用更新尚需恢复，请在全局设置中恢复更新", "The app update needs recovery. Open Settings to recover the update."));
      return;
    }
    await new Promise(resolve => setTimeout(resolve, 500));
  }
}

export function startAppUpdateNotifications() {
  let active = true;
  let timer: ReturnType<typeof setTimeout>;
  const inspect = async (startup = false) => {
    try {
      // Startup always checks now; the backend still respects GitHub's
      // retry_at and joins any check already in progress.
      if (startup) await check();
      if (!active) return;
      const value = await claimNotice();
      if (!active || !value) return;
      toaster.toast({ title: t("发现新版 {0}", "Version {0}", value.tag), body: t("PatchHub · 点击查看更新", "PatchHub · Open update details"), onClick: () => {
        Navigation.Navigate(settingsRoutes.about); Navigation.CloseSideMenus();
      } });
    } catch (error) { console.warn('app_update_notice_failed', error); }
    finally { if (active) timer = setTimeout(() => void inspect(), 60000); }
  };
  void inspect(true);
  return () => { active = false; clearTimeout(timer); };
}

export function AppUpdatePanel() {
  const { value, setValue, error: statusError } = useUpdateStatus({ state: 'idle' });
  const [busy, setBusy] = useState(false);
  const [starting, setStarting] = useState(false);
  const [clientContext, setClientContext] = useState<number>();
  const inFlight = useRef(false);
  const work = async (action: () => Promise<Update>, installing = false) => {
    if (inFlight.current) return;
    inFlight.current = true; setBusy(true); setStarting(installing);
    try {
      const next = await action(); setValue(next);
      if (next.error) throw new Error(next.error);
      if (next.state === 'up_to_date' && !installing) toaster.toast({ title: t("应用更新", "App updates"), body: t("当前已是最新正式版。", "You have the latest stable release.") });
    } catch (e) { toaster.toast({ title: t("应用更新", "App updates"), body: String(e) }); }
    finally { inFlight.current = false; setBusy(false); setStarting(false); }
  };
  const execution = value.execution;
  const executing = starting || updateExecuting(execution);
  // A new Steam JS context means the previous request must not drive this UI.
  const restarting = execution?.state === 'completed' && execution.restart === 'requested'
    && execution.restart_context === clientContext;
  const restartFailed = execution?.state === 'completed' && execution.restart === 'failed';
  const label = executing ? updateProgressLabel(starting ? { state: 'preparing', percent: 0 } : execution!)
    : restarting ? t("100% · 正在重新加载界面", "100% · Reloading the interface")
    : restartFailed ? t("重新加载界面", "Reload interface")
    : value.needs_recovery ? t("恢复更新", "Recover update")
    : busy ? t("检查中…", "Checking…")
    : execution?.state === 'failed' ? t("更新失败 · 重试", "Update failed · Retry")
    : statusError ? t("读取失败 · 重试", "Could not load · Retry")
    : value.error ? t("检查失败 · 重试", "Check failed · Retry")
    : value.state === 'available' ? t("更新至 {0}", "Update to {0}", value.tag) : t("检查更新", "Check for updates");
  const detail = () => {
    const error = restartFailed ? t("更新已安装，界面重新加载失败：{0}", "The update was installed, but the interface could not reload: {0}", execution?.restart_error)
      : execution?.state === 'failed' ? t("更新未完成：{0}", "Update incomplete: {0}", execution.error) : statusError;
    if (error) toaster.toast({ title: t("应用更新", "App updates"), body: error });
  };
  const act = () => {
    const context = clientContext!;
    if (executing || restarting || busy) return;
    detail();
    if (restartFailed) void work(() => restart(context), true);
    else if (value.needs_recovery) void work(recover, true);
    else if (value.state === 'available') void work(() => start(value.tag!, context), true);
    else void work(check);
  };
  return <PanelSection title={t("应用更新", "App updates")}><PanelSectionRow>
    <Field label={t("当前版本 {0}", "Current version {0}", value.current ?? '…')} childrenLayout="inline" spacingBetweenLabelAndChild="none">
      {/* Field 把行内容按左右两半分配，固定 minWidth 会溢出到行内边距外；铺满右半才与数值列对齐。 */}
      <DialogButton style={{ width: '100%', minWidth: 0, minHeight: 44, whiteSpace: 'nowrap' }}
        ref={(button: HTMLDivElement | null) => { if (button) setClientContext(button.ownerDocument.defaultView!.performance.timeOrigin); }}
        aria-label={executing || restarting ? label : t("{0}，更新完成后自动重新加载界面", "{0}; the interface will reload when the update finishes", label)}
        aria-disabled={busy || executing || restarting} onClick={act}>
        <span role="status" aria-live="polite">{label}</span>
      </DialogButton>
    </Field>
  </PanelSectionRow></PanelSection>;
}
