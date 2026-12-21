// Opens a completed download cleanly via Android FileProvider / the system package installer,
// prompting just-in-time for REQUEST_INSTALL_PACKAGES and showing a clean Re-download prompt if missing.
// Every failure the native side can name gets its own message; the generic one is the last resort.

import { api } from "../lib/api";
import { t } from "../lib/i18n";
import { useApp } from "../lib/store";
import type { DownloadItem } from "../lib/types";
import { toast } from "../lib/ui";
import { haptic } from "./haptics";
import { useMobileUi } from "./mobileStore";

export type OpenPromptReason = "installPackages" | "storage" | "notifications";

export async function openDownloadedFile(item: DownloadItem): Promise<boolean> {
  const isApk = /\.(apk|xapk|apks)$/i.test(item.fileName || "") || item.category === "apk";
  if (isApk) {
    const perms = await api.mobileGetPermissionStates().catch(() => null);
    if (perms && perms.installPackages === false) {
      haptic("warning");
      useMobileUi.getState().setPendingInstall(item.id, item.fileName || item.url);
      useMobileUi.getState().openSheet({
        kind: "permissionPrompt",
        permission: "installPackages",
        itemId: item.id,
      });
      return false;
    }
  }
  try {
    await api.openItem(item.id);
    useMobileUi.getState().setPendingInstall(null, null);
    haptic("light");
    return true;
  } catch (e) {
    const code = e instanceof Error ? e.message : String(e);
    if (code === "needs_install_permission") {
      haptic("warning");
      useMobileUi.getState().setPendingInstall(item.id, item.fileName || item.url);
      useMobileUi.getState().openSheet({
        kind: "permissionPrompt",
        permission: "installPackages",
        itemId: item.id,
      });
      return false;
    }
    if (code === "not_found") {
      haptic("warning");
      const name = item.fileName || item.url;
      toast(t("File missing"), {
        kind: "error",
        body: name,
        action: {
          label: t("Download again"),
          run: () => {
            useMobileUi.getState().openSheet({ kind: "addUrl", initialUrl: item.url });
          },
        },
        ms: 6500,
      });
      return false;
    }
    if (code === "no_app") {
      haptic("warning");
      toast(t("No app can open this file"), { kind: "error", body: item.fileName || undefined, ms: 5000 });
      return false;
    }
    haptic("error");
    toast(t("Could not open the file"), { kind: "error", body: item.fileName || undefined, ms: 3200 });
    return false;
  }
}

/**
 * Called when MainActivity resumes or regains window focus after Android "Install unknown apps" settings.
 * Re-checks canRequestPackageInstalls() live and auto-continues into Package Installer when granted.
 */
export async function resumePendingApkInstall(): Promise<boolean> {
  const { pendingInstallItemId, setPendingInstall } = useMobileUi.getState();
  if (!pendingInstallItemId) return false;
  const perms = await api.mobileGetPermissionStates().catch(() => null);
  if (!perms) return false;
  if (perms.installPackages) {
    const item = useApp.getState().items[pendingInstallItemId];
    setPendingInstall(null, null);
    if (useMobileUi.getState().sheet?.kind === "permissionPrompt") {
      useMobileUi.getState().closeSheet();
    }
    if (item) {
      await openDownloadedFile(item);
      return true;
    }
  }
  return false;
}
