import { t } from "@patchhub/ui";
import { callable, toaster } from '@decky/api';
import { DialogButton, Field, PanelSection, PanelSectionRow, Navigation } from '@decky/ui';
import { useEffect, useRef, useState } from 'react';
import { settingsRoutes } from './route';
import { updateProgressLabel, updateExecuting, type UpdateExecution } from './app-update-view';

type Update = { state: string; current?: string; tag?: string; notes?: string; published_at?: string; needs_recovery?: boolean; error?: string; skipped?: boolean; execution?: UpdateExecution | null };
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
    let active = true, timer: ReturnType<typeof setTimeout>;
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
    const v = await status();
    if (!['preparing', 'applying'].includes(v.execution?.state ?? '')) {
      if (v.needs_recovery) throw new Error(t("decky.update.recoveryRequired"));
      return;
    }
    await new Promise(r => setTimeout(r, 500));
  }
}

export function startAppUpdateNotifications() {
  let active = true, timer: ReturnType<typeof setTimeout>;
  const inspect = async (startup = false) => {
    try {
      if (startup) await check();
      if (!active) return;
      const v = await claimNotice();
      if (!active || !v) return;
      toaster.toast({ title: t("decky.update.newVersion", { version: String(v.tag) }), body: t("decky.update.viewUpdate"), onClick: () => { Navigation.Navigate(settingsRoutes.about); Navigation.CloseSideMenus(); } });
    } catch (e) { console.warn('app_update_notice_failed', e); }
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
      if (next.state === 'up_to_date' && !installing) toaster.toast({ title: t("decky.update.title"), body: t("decky.update.upToDate") });
    } catch (e) { toaster.toast({ title: t("decky.update.title"), body: String(e) }); }
    finally { inFlight.current = false; setBusy(false); setStarting(false); }
  };
  const ex = value.execution, executing = starting || updateExecuting(ex);
  const restarting = ex?.state === 'completed' && ex.restart === 'requested' && ex.restart_context === clientContext;
  const restartFailed = ex?.state === 'completed' && ex.restart === 'failed';
  const label = executing ? updateProgressLabel(starting ? { state: 'preparing', percent: 0 } : ex!)
    : restarting ? t("decky.update.restarting") : restartFailed ? t("decky.update.reload") : value.needs_recovery ? t("decky.update.recover")
    : busy ? t("decky.update.checking") : ex?.state === 'failed' ? t("decky.update.retryUpdate") : statusError ? t("decky.update.retryRead")
    : value.error ? t("decky.update.retryCheck") : value.state === 'available' ? t("decky.update.updateTo", { version: String(value.tag) }) : t("decky.update.check");
  const act = () => {
    if (executing || restarting || busy) return;
    const err = restartFailed ? t("decky.update.reloadFailed", { detail: String(ex.restart_error) }) : ex?.state === 'failed' ? t("decky.update.incomplete", { detail: String(ex.error) }) : statusError;
    if (err) toaster.toast({ title: t("decky.update.title"), body: err });
    if (restartFailed) void work(() => restart(clientContext!), true);
    else if (value.needs_recovery) void work(recover, true);
    else if (value.state === 'available') void work(() => start(value.tag!, clientContext!), true);
    else void work(check);
  };
  return <PanelSection title={t("decky.update.title")}><PanelSectionRow>
    <Field label={t("decky.update.currentVersion", { version: value.current ?? '…' })} childrenLayout="inline" spacingBetweenLabelAndChild="none">
      <DialogButton style={{ width: '100%', minWidth: 0, minHeight: 44, whiteSpace: 'nowrap' }}
        ref={(b: HTMLDivElement | null) => { if (b) setClientContext(b.ownerDocument.defaultView!.performance.timeOrigin); }}
        aria-label={executing || restarting ? label : t("decky.update.reloadHint", { action: label })}
        aria-disabled={busy || executing || restarting} onClick={act}>
        <span role="status" aria-live="polite">{label}</span>
      </DialogButton>
    </Field>
  </PanelSectionRow></PanelSection>;
}
