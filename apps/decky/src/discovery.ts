import { t } from "@patchhub/ui";
import { type GameInstall, type SourceCandidate } from "@patchhub/ui";

export function candidateSource(candidate: SourceCandidate): string {
  const labels: Record<string, string> = { "kagura-cn": t("Kagura Games 国内", "Kagura Games China"), "kagura-en": t("Kagura Games 海外", "Kagura Games International"), hgamer: "HGamer" };
  const name = labels[candidate.source_id] || candidate.source_id;
  return `${name}${candidate.source_id === "hgamer" ? t(" · 补查源", " · On-demand source") : t(" · 索引源", " · Indexed source")}`;
}
export function candidateLanguage(candidate: SourceCandidate): string {
  const labels: Record<string, string> = { "zh-CN": t("简体中文", "Simplified Chinese"), "zh-TW": t("繁体中文", "Traditional Chinese"), zh: t("中文", "Chinese"), en: t("英文", "English"), ja: t("日文", "Japanese") };
  return candidate.languages?.length ? candidate.languages.map(language => labels[language] || language).join(t("、", ", ")) : t("语言待确认", "Language unconfirmed");
}
function formatRequiredDlc(id: number, game: GameInstall): string {
  const dlcName = game.related_dlc?.find(dlc => dlc.appid === id)?.name?.trim();
  const label = dlcName ? `${dlcName} (${id})` : `${id}`;
  const installed = game.installed_dlc?.includes(id) ?? false;
  return `${label}${installed ? t("（已安装）", " (installed)") : t("（未检测到安装）", " (installation not detected)")}`;
}
export function candidateConditions(candidate: SourceCandidate, game?: GameInstall): string {
  const parts: string[] = [];
  const variants: Record<string, string> = { base: t("本体", "Base game"), dlc: t("扩展 / DLC", "Expansion / DLC"), demo: t("试玩版", "Demo"), unknown: t("版本类型待确认", "Edition unconfirmed") };
  parts.push(variants[candidate.variant ?? "unknown"] ?? candidate.variant!);
  if (candidate.requires_dlc?.length) {
    parts.push(
      game
        ? t("需要 DLC {0}", "Requires DLC {0}", candidate.requires_dlc.map(id => formatRequiredDlc(id, game)).join(t("、", ", ")))
        : t("需要 DLC {0}（拥有及安装状态待确认）", "Requires DLC {0} (ownership and installation unconfirmed)", candidate.requires_dlc.join(t("、", ", "))),
    );
  }
  if (candidate.excludes_dlc?.length) parts.push(t("仅适用于未使用 DLC {0} 的版本", "Only for versions without DLC {0}", candidate.excludes_dlc.join(t("、", ", "))));
  if (candidate.requires_dlc == null && candidate.excludes_dlc == null) parts.push(t("DLC 条件待确认", "DLC requirements unconfirmed"));
  return parts.join(" · ");
}
export { safeSourceUrl } from "@patchhub/ui";
