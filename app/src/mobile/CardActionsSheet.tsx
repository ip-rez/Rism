// Direct quick-actions bottom sheet for a download card (Pause/Resume, Details, Copy link, explicit Delete — no Trash).

import { Icon } from "../design/icons";
import { api } from "../lib/api";
import { t } from "../lib/i18n";
import { canPause, canResume } from "../lib/present";
import { useApp } from "../lib/store";
import { attempt, toast } from "../lib/ui";
import { copyText } from "../lib/win";
import { BottomSheet } from "./BottomSheet";
import { openDownloadedFile } from "./openFile";
import { useMobileUi } from "./mobileStore";

export function CardActionsSheet({
  open,
  itemId,
  onClose,
}: {
  open: boolean;
  itemId: string | null;
  onClose: () => void;
}) {
  const item = useApp((s) => (itemId ? s.items[itemId] : undefined));
  const live = useApp((s) => (itemId ? s.progress[itemId] : undefined));
  const settings = useApp((s) => s.settings);
  const openSheet = useMobileUi((s) => s.openSheet);

  if (!item) {
    return (
      <BottomSheet open={open} title={t("More actions")} onClose={onClose}>
        <div className="m-row__desc">{t("This download no longer exists.")}</div>
      </BottomSheet>
    );
  }

  const status = live?.status ?? item.status;
  const pausable = canPause(status);
  const resumable = canResume(item.status);
  const completed = item.status === "completed";

  const handleDelete = () => {
    onClose();
    if (settings?.general.confirmDelete) {
      openSheet({ kind: "confirmDelete", ids: [item.id] });
    } else {
      void attempt(api.deleteItems([item.id], false, true), t("Could not delete"));
    }
  };

  return (
    <BottomSheet open={open} title={item.fileName || item.url} onClose={onClose}>
      <div className="m-card-list" style={{ gap: 8 }}>
        {completed ? (
          <button
            type="button"
            className="m-btn m-btn--primary m-btn--full"
            onClick={() => {
              void openDownloadedFile(item);
              onClose();
            }}
          >
            <Icon name="open-file" size={18} />
            <span>{t("Open")}</span>
          </button>
        ) : pausable ? (
          <button
            type="button"
            className="m-btn m-btn--tonal m-btn--full"
            onClick={() => {
              void attempt(api.pauseItems([item.id]), t("Could not stop downloads"));
              onClose();
            }}
          >
            <Icon name="pause" size={18} />
            <span>{t("Pause")}</span>
          </button>
        ) : resumable ? (
          <button
            type="button"
            className="m-btn m-btn--primary m-btn--full"
            onClick={() => {
              void attempt(api.startItems([item.id]), t("Could not start downloads"));
              onClose();
            }}
          >
            <Icon name="play" size={18} />
            <span>{t("Resume")}</span>
          </button>
        ) : null}

        <button
          type="button"
          className="m-btn m-btn--full"
          onClick={() => {
            onClose();
            openSheet({ kind: "details", itemId: item.id });
          }}
        >
          <Icon name="info" size={18} />
          <span>{t("Details")}</span>
        </button>

        <button
          type="button"
          className="m-btn m-btn--full"
          onClick={() => {
            void copyText(item.url).then((ok) => {
              if (ok) toast(t("Copied"), { kind: "success", ms: 1800 });
            });
            onClose();
          }}
        >
          <Icon name="copy" size={18} />
          <span>{t("Copy link")}</span>
        </button>

        <button
          type="button"
          className="m-btn m-btn--danger m-btn--full"
          onClick={handleDelete}
        >
          <Icon name="delete" size={18} />
          <span>{t("Delete")}</span>
        </button>
      </div>
    </BottomSheet>
  );
}