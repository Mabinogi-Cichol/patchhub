import { definePlugin, routerHook } from "@decky/api";
import { Focusable, Navigation, SidebarNavigation, useParams } from "@decky/ui";
import { useEffect, useSyncExternalStore } from "react";
import brandLogo from "../../../docs/images/branding/logo.png";
import { startAppUpdateNotifications } from './app-update';
import { decodeInstance, settingsPage, settingsRoutes } from "./route";
import { tasks } from "./tasks";
import { initLocale, useI18n } from "./i18n";

import { GameManager } from "./game_manager";
import { GlobalAbout, GlobalCache, GlobalRemote, GlobalSources } from "./global_settings";
import { QuickAccess } from "./quick_access";
import { hideTask } from "./task_modal";
import { Action, Status, css, route, session, sourceRoute, useInstallationPolling } from "./ui_shared";
function Manager() {
  const { t } = useI18n();
  useInstallationPolling();
  const { instance, panel } = useParams<{ instance: string; panel?: string }>();
  const { report, installationReadError } = useSyncExternalStore(session.subscribe, session.getSnapshot);
  useEffect(() => {
    return session.startSourcePolling();
  }, []);
  const target = instance === sourceRoute ? instance : decodeInstance(instance ?? "");
  const item = report?.installs.find(i => i.game.instance_id === target);
  return <Focusable className="patch-full" onCancel={() => Navigation.NavigateBack()}><style>{css}</style>
    {instance === sourceRoute ? <SidebarNavigation showTitle disableRouteReporting title={<div className="patch-nav-header"><span className="patch-nav-tool">PatchHub</span><span className="patch-nav-game">{t("decky.navigation.settings")}</span></div>} page={settingsPage(panel)} pages={[
      { identifier: settingsRoutes.sources, route: settingsRoutes.sources, title: t("decky.navigation.sources"), hideTitle: true, visible: true, content: <GlobalSources /> },
      "separator",
      { identifier: settingsRoutes.cache, route: settingsRoutes.cache, title: t("decky.navigation.cache"), hideTitle: true, visible: true, content: <GlobalCache /> },
      { identifier: settingsRoutes.remote, route: settingsRoutes.remote, title: "Remote", hideTitle: true, visible: true, content: <GlobalRemote /> },
      { identifier: settingsRoutes.about, route: settingsRoutes.about, title: t("decky.navigation.about"), hideTitle: true, visible: true, content: <GlobalAbout /> },
    ]} />
      : item ? <GameManager key={instance} item={item} seg={instance!} panel={panel} />
        : <div className="patch-page"><h2>PatchHub</h2><Status>{report ? t("decky.navigation.gameMissing") : t("decky.navigation.loadingGames")}</Status>{installationReadError && <Status warning>{installationReadError}</Status>}<Action onClick={() => Navigation.NavigateBack()}>{t("decky.navigation.backToGames")}</Action></div>}
  </Focusable>;
}
export default definePlugin(() => {
  void initLocale().catch(error => console.error("PatchHub: get_settings", error));
  const stopUpdateNotifications = startAppUpdateNotifications();
  routerHook.addRoute(route, Manager);
  return { name: "PatchHub", titleView: <div>PatchHub</div>, content: <QuickAccess />, icon: <img src={brandLogo} alt="" width={24} height={24} style={{ objectFit: "contain" }} />,
    onDismount() { stopUpdateNotifications(); tasks.dismount(); hideTask(); routerHook.removeRoute(route); },
  };
});
