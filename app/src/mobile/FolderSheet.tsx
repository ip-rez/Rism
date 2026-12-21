// Download folder action sheet: open Download/Rism in DocumentsUI or choose a custom folder via SAF OpenDocumentTree.

import { useState } from "react";
import { Icon } from "../design/icons";
import { patchSettings } from "../lib/actions";
import { api } from "../lib/api";
import { t } from "../lib/i18n";
import { useApp } from "../lib/store";
import { attempt, toast } from "../lib/ui";
import { BottomSheet } from "./BottomSheet";
import { haptic } from "./haptics";

const DEFAULT_DIR = "/storage/emulated/0/Download/Rism";

export function FolderSheet({ open, onClose }: { open: boolean; onClose: () => void }) {
  const defaultDir = useApp((s) => s.settings?.downloads.defaultDir || DEFAULT_DIR);
  const [picking, setPicking] = useState(false);

  const handleOpenCurrent = async () => {
    haptic("light");
    const res = await attempt(api.openPath(defaultDir), t("Could not open the folder"));
    if (res !== undefined) onClose();
  };

  const handleChooseSaf = async () => {
    if (picking) return;
    setPicking(true);
    haptic("light");
    try {
      const chosen = await api.mobilePickDownloadFolder();
      if (chosen) {
        await patchSettings({ downloads: { defaultDir: chosen } });
        toast(t("Download folder"), { kind: "success", body: chosen, ms: 2800 });
        onClose();
      }
    } finally {
      setPicking(false);
    }
  };

  const handleReset = async () => {
    haptic("light");
    await patchSettings({ downloads: { defaultDir: DEFAULT_DIR } });
    toast(t("Download folder"), { kind: "success", body: DEFAULT_DIR, ms: 2400 });
    onClose();
  };

  return (
    <BottomSheet open={open} title={t("Download folder")} onClose={onClose}>
      <div className="m-detail-box">
        <div className="m-kv">
          <span className="m-kv__k">{t("Saved to")}</span>
          <span className="m-kv__v m-selectable m-tnum">{defaultDir}</span>
        </div>
      </div>

      <div className="m-card-list" style={{ gap: 10 }}>
        <button
          type="button"
          className="m-btn m-btn--primary m-btn--full"
          onClick={() => void handleOpenCurrent()}
        >
          <Icon name="folder-open" size={18} />
          <span>{t("Open folder")}</span>
        </button>
        <button
          type="button"
          className="m-btn m-btn--tonal m-btn--full"
          disabled={picking}
          onClick={() => void handleChooseSaf()}
        >
          <Icon name="custom-folder" size={18} />
          <span>{t("Save to")}</span>
        </button>
        {defaultDir !== DEFAULT_DIR ? (
          <button
            type="button"
            className="m-btn m-btn--full"
            onClick={() => void handleReset()}
          >
            <Icon name="restore" size={18} />
            <span>{t("Default")}</span>
          </button>
        ) : null}
      </div>
    </BottomSheet>
  );
}