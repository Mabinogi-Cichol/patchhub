import { t } from "@patchhub/ui";
import { ButtonItem, Focusable, PanelSection, PanelSectionRow } from "@decky/ui";
import { useRef, useState } from "react";
import type { ScriptSourceDocument } from "../../../packages/contracts/generated/protocol";
import { scriptSourceError } from "./script-source-error";

function CodeInput({ label, value, disabled, placeholder, rows = 11, onChange }: {
  label: string; value: string; disabled: boolean; placeholder?: string; rows?: number; onChange: (v: string) => void;
}) {
  const input = useRef<HTMLTextAreaElement>(null);
  return <Focusable onActivate={() => input.current?.focus()}>
    <label style={{ display: "block", marginBlock: 12 }}>{label}
      <textarea ref={input} aria-label={label} rows={rows} value={value} disabled={disabled} placeholder={placeholder} spellCheck={false}
        onChange={e => onChange(e.target.value)}
        style={{ display: "block", boxSizing: "border-box", width: "100%", marginTop: 8, padding: 12, background: "#1b2838", color: "#fff", border: "1px solid #8b929a", borderRadius: 4, fontFamily: "monospace", fontSize: 16, resize: "vertical" }} />
    </label>
  </Focusable>;
}

const hostList = (hosts?: string[]) => (hosts?.length ? hosts.join(" · ") : t("decky.scriptEditor.none"));

export function ScriptSourceEditor({ document, readOnly = false, onLoadPrompt, onSave, onClose }: {
  document?: ScriptSourceDocument; readOnly?: boolean; onLoadPrompt?: () => Promise<string>;
  onSave: (code: string, sourceId: string | null, apiVersion: number) => Promise<void>; onClose: () => void;
}) {
  const orig = document?.rule, target = document?.source_id ?? orig?.id ?? null, isCreate = target === null && !readOnly;
  const [code, setCode] = useState(document?.code ?? "");
  const [saving, setSaving] = useState(false);
  const [loadingPrompt, setLoadingPrompt] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");

  async function copyPrompt() {
    if (!onLoadPrompt) return;
    setLoadingPrompt(true); setError(""); setNote("");
    try { await navigator.clipboard.writeText(await onLoadPrompt()); setNote(t("decky.scriptEditor.promptCopied")); }
    catch (f) { setError(t("decky.scriptEditor.promptCopyFailed", { detail: scriptSourceError(f) })); }
    finally { setLoadingPrompt(false); }
  }
  async function save() {
    setSaving(true); setError(""); setNote("");
    try { await onSave(code, target, document?.api_version ?? 1); onClose(); }
    catch (f) { setError(scriptSourceError(f)); }
    finally { setSaving(false); }
  }
  async function copyCode() {
    try { await navigator.clipboard.writeText(code); setNote(t("decky.scriptEditor.codeCopied")); }
    catch (f) { setError(t("decky.scriptEditor.copyFailed", { detail: String(f) })); }
  }

  return <PanelSection title={readOnly ? t("decky.scriptEditor.view", { name: String(target) }) : target ? t("decky.scriptEditor.edit", { name: target }) : t("decky.scriptEditor.import")}>
    <PanelSectionRow><p>{readOnly ? t("decky.scriptEditor.readOnly") : isCreate ? t("decky.scriptEditor.importHint") : t("decky.scriptEditor.replaceHint")}</p></PanelSectionRow>
    {isCreate && onLoadPrompt && <PanelSectionRow><ButtonItem layout="below" disabled={saving || loadingPrompt} onClick={copyPrompt}>{loadingPrompt ? t("decky.scriptEditor.readingPrompt") : t("decky.scriptEditor.copyPrompt")}</ButtonItem></PanelSectionRow>}
    {target && <PanelSectionRow><div style={{ padding: 12, background: "rgba(255,255,255,0.04)", borderRadius: 4, fontSize: 14, lineHeight: 1.6 }}>
      <div>{t("decky.scriptEditor.sourceId")}{target}</div><div>{t("decky.scriptEditor.displayName")}{document?.name ?? target ?? ""}</div>
      <div>{t("decky.scriptEditor.sourceType")}{orig?.role === "fallback_indexer" ? t("decky.scriptEditor.fallback") : t("decky.scriptEditor.index")}</div>
      <div>{t("decky.scriptEditor.pageDomains")}{hostList(orig?.page_hosts)}</div><div>{t("decky.scriptEditor.downloadDomains")}{hostList(orig?.download_hosts)}</div>
    </div></PanelSectionRow>}
    <PanelSectionRow><CodeInput label={t("decky.scriptEditor.code")} value={code} disabled={saving || readOnly} placeholder={isCreate ? t("decky.scriptEditor.pasteCode") : undefined} onChange={setCode} /></PanelSectionRow>
    {error && <PanelSectionRow><p role="alert" className="patch-warning" style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}>{error}</p></PanelSectionRow>}
    {readOnly && <PanelSectionRow><ButtonItem layout="below" onClick={copyCode}>{t("decky.scriptEditor.copyCode")}</ButtonItem></PanelSectionRow>}
    {note && <PanelSectionRow><p role="status">{note}</p></PanelSectionRow>}
    {!readOnly && <PanelSectionRow><ButtonItem layout="below" disabled={saving || loadingPrompt} onClick={save}>{saving ? t("decky.scriptEditor.saving") : target ? t("decky.scriptEditor.saveReplace", { id: target }) : t("decky.scriptEditor.saveImport")}</ButtonItem></PanelSectionRow>}
    <PanelSectionRow><ButtonItem layout="below" disabled={saving} onClick={onClose}>{readOnly ? t("decky.scriptEditor.close") : t("decky.scriptEditor.cancel")}</ButtonItem></PanelSectionRow>
  </PanelSection>;
}
