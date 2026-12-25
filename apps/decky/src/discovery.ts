import { t, type GameInstall, type SourceCandidate } from "@patchhub/ui";

export function candidateSource(candidate: SourceCandidate): string {
  const labels: Record<string, string> = { "kagura-cn": t("decky.discovery.kaguraCn"), "kagura-en": t("decky.discovery.kaguraEn"), hgamer: "HGamer" };
  const name = labels[candidate.source_id] || candidate.source_id;
  return `${name}${candidate.source_id === "hgamer" ? t("decky.discovery.fallbackSuffix") : t("decky.discovery.indexSuffix")}`;
}
export function candidateLanguage(candidate: SourceCandidate): string {
  const labels: Record<string, string> = { "zh-CN": t("decky.discovery.simplifiedChinese"), "zh-TW": t("decky.discovery.traditionalChinese"), zh: t("decky.discovery.chinese"), en: t("decky.discovery.english"), ja: t("decky.discovery.japanese") };
  return candidate.languages?.length ? candidate.languages.map(language => labels[language] || language).join(t("decky.shared.listSeparator")) : t("decky.discovery.languageUnknown");
}
function formatRequiredDlc(id: number, game: GameInstall): string {
  const dlcName = game.related_dlc?.find(dlc => dlc.appid === id)?.name?.trim();
  const label = dlcName ? `${dlcName} (${id})` : `${id}`;
  const installed = game.installed_dlc?.includes(id) ?? false;
  return `${label}${installed ? t("decky.discovery.installed") : t("decky.discovery.notInstalled")}`;
}
export function candidateConditions(candidate: SourceCandidate, game?: GameInstall): string {
  const parts: string[] = [];
  const variants: Record<string, string> = { base: t("decky.discovery.base"), dlc: t("decky.discovery.dlc"), demo: t("decky.discovery.demo"), unknown: t("decky.discovery.variantUnknown") };
  parts.push(variants[candidate.variant ?? "unknown"] ?? candidate.variant!);
  if (candidate.requires_dlc?.length) {
    parts.push(
      game
        ? t("decky.discovery.requiresDlc", { dlc: candidate.requires_dlc.map(id => formatRequiredDlc(id, game)).join(t("decky.shared.listSeparator")) })
        : t("decky.discovery.requiresDlcUnconfirmed", { dlc: candidate.requires_dlc.join(t("decky.shared.listSeparator")) }),
    );
  }
  if (candidate.excludes_dlc?.length) parts.push(t("decky.discovery.excludesDlc", { dlc: candidate.excludes_dlc.join(t("decky.shared.listSeparator")) }));
  if (candidate.requires_dlc == null && candidate.excludes_dlc == null) parts.push(t("decky.discovery.dlcUnknown"));
  return parts.join(" · ");
}
export { safeSourceUrl } from "@patchhub/ui";
