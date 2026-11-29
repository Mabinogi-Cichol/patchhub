import { DialogButton, PanelSection, PanelSectionRow } from "@decky/ui";
import { t, type UiLanguage } from "@patchhub/ui";
import { useEffect, useRef, useState, type ReactNode } from "react";

/** Do not mount views that start RPCs until the host has received the locale. */
export function LanguageBoundary({ initial, retry, children }: {
  initial: Promise<UiLanguage>;
  retry: () => Promise<UiLanguage>;
  children: ReactNode;
}) {
  const [ready, setReady] = useState(false);
  const [failed, setFailed] = useState(false);
  const mounted = useRef(true);
  const accept = (pending: Promise<UiLanguage>) => {
    setFailed(false);
    void pending.then(() => { if (mounted.current) setReady(true); }, () => {
      if (mounted.current) setFailed(true);
    });
  };
  useEffect(() => {
    mounted.current = true;
    accept(initial);
    return () => { mounted.current = false; };
  }, [initial]);
  if (ready) return <>{children}</>;
  if (!failed) return null;
  return <PanelSection title="PatchHub"><PanelSectionRow>
    <p role="alert">{t("无法与插件同步界面语言，请重试。", "Could not synchronize the interface language with the plugin. Please retry.")}</p>
    <DialogButton onClick={() => accept(retry())}>{t("重试", "Retry")}</DialogButton>
  </PanelSectionRow></PanelSection>;
}
