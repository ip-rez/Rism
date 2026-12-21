// Statistics sheet and explicit Delete confirmation modal dialog (no Trash).

import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { AnimatePresence, motion } from "motion/react";
import { Icon } from "../design/icons";
import { api } from "../lib/api";
import { formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { displayName } from "../lib/present";
import { useApp } from "../lib/store";
import type { Statistics } from "../lib/types";
import { attempt, toast } from "../lib/ui";
import { BottomSheet } from "./BottomSheet";
import { MobileSwitch } from "./MobilePrimitives";
import { useMobileUi } from "./mobileStore";

export function StatsSheet({ open, onClose }: { open: boolean; onClose: () => void }) {
  const categories = useApp((s) => s.categories);
  const [stats, setStats] = useState<Statistics | null>(null);

  useEffect(() => {
    if (!open) return;
    void api.statistics().then(setStats).catch(() => setStats(null));
  }, [open]);

  const clear = async () => {
    const res = await attempt(api.clearStatistics(), t("Could not clear the statistics"));
    if (res !== undefined) {
      setStats(null);
      toast(t("Clear"), { kind: "success", ms: 1800 });
      onClose();
    }
  };

  return (
    <BottomSheet open={open} title={t("Statistics")} onClose={onClose}>
      {!stats || stats.total.files === 0 ? (
        <div className="m-empty" style={{ minHeight: "30dvh" }}>
          <div className="m-empty__art">
            <Icon name="stats" size={34} />
          </div>
          <div className="m-empty__title">{t("Statistics")}</div>
          <div className="m-empty__desc">{t("Nothing finished yet. Downloads count here once they finish.")}</div>
        </div>
      ) : (
        <>
          <div className="m-stats-hero">
            <div>
              <div className="m-stats-hero__num m-tnum">{formatBytes(stats.total.bytes)}</div>
              <div className="m-stats-hero__lbl">{t("Downloaded")}</div>
            </div>
            <div style={{ textAlign: "end" }}>
              <div className="m-stats-hero__num m-tnum">{t("{count} files", { count: stats.total.files })}</div>
              <div className="m-stats-hero__lbl">{t("Finished")}</div>
            </div>
          </div>

          {stats.categories.length > 0 ? (
            <div className="m-section">
              <div className="m-section__title">{t("By category")}</div>
              <div className="m-group">
                {stats.categories.slice(0, 6).map((c) => {
                  const cat = categories.find((x) => x.id === c.key);
                  return (
                    <div key={c.key} className="m-row">
                      <span className="m-row__body">
                        <span className="m-row__title">{cat ? displayName(cat.name) : c.key}</span>
                        <span className="m-row__desc m-tnum">{t("{count} files", { count: c.files })}</span>
                      </span>
                      <span className="m-row__val m-tnum">{formatBytes(c.bytes)}</span>
                    </div>
                  );
                })}
              </div>
            </div>
          ) : null}

          {stats.hosts.length > 0 ? (
            <div className="m-section">
              <div className="m-section__title">{t("Top sites")}</div>
              <div className="m-group">
                {stats.hosts.slice(0, 6).map((h) => (
                  <div key={h.key} className="m-row">
                    <span className="m-row__body">
                      <span className="m-row__title m-truncate">{h.key}</span>
                      <span className="m-row__desc m-tnum">{t("{count} files", { count: h.files })}</span>
                    </span>
                    <span className="m-row__val m-tnum">{formatBytes(h.bytes)}</span>
                  </div>
                ))}
              </div>
            </div>
          ) : null}

          <button type="button" className="m-btn m-btn--danger m-btn--full" onClick={() => void clear()}>
            <Icon name="delete" size={18} />
            <span>{t("Clear statistics…")}</span>
          </button>
        </>
      )}
    </BottomSheet>
  );
}

export function ConfirmDeleteDialog() {
  const sheet = useMobileUi((s) => s.sheet);
  const closeSheet = useMobileUi((s) => s.closeSheet);
  const items = useApp((s) => s.items);
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [busy, setBusy] = useState(false);

  const open = sheet?.kind === "confirmDelete";
  const ids = open ? sheet.ids : [];

  const close = () => {
    closeSheet();
    setDeleteFiles(false);
  };

  const confirm = async () => {
    setBusy(true);
    try {
      const res = await attempt(api.deleteItems(ids, deleteFiles, true), t("Could not delete"));
      if (res !== undefined) close();
    } finally {
      setBusy(false);
    }
  };

  const firstName = ids.length === 1 ? items[ids[0]]?.fileName : undefined;
  const title = t("Delete");
  const body =
    ids.length === 1 && firstName
      ? `“${firstName}” — ${t("Remove completed from the list")}`
      : t("{count} downloads will be removed from the list.", { count: ids.length });

  const dialog = (
    <AnimatePresence>
      {open ? (
        <motion.div
          key="m-confirm-delete-scrim"
          className="m-dialog-scrim"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.14 }}
          onClick={(e) => {
            if (e.target === e.currentTarget && !busy) close();
          }}
        >
          <motion.div
            className="m-dialog"
            role="alertdialog"
            aria-modal="true"
            initial={{ scale: 0.94, opacity: 0 }}
            animate={{ scale: 1, opacity: 1 }}
            exit={{ scale: 0.94, opacity: 0 }}
            transition={{ duration: 0.16, ease: [0.22, 1, 0.36, 1] }}
          >
            <div className="m-dialog__title">{title}</div>
            <div className="m-dialog__text">{body}</div>
            <div className="m-group">
              <div className="m-row" onClick={() => setDeleteFiles((v) => !v)}>
                <span className="m-row__body">
                  <span className="m-row__title">{t("Delete with files")}</span>
                </span>
                <MobileSwitch checked={deleteFiles} ariaLabel={t("Delete with files")} onChange={setDeleteFiles} />
              </div>
            </div>
            <div className="m-dialog__actions">
              <button type="button" className="m-btn" disabled={busy} onClick={close}>
                {t("Cancel")}
              </button>
              <button
                type="button"
                className="m-btn m-btn--danger-solid"
                disabled={busy}
                onClick={() => void confirm()}
              >
                {t("Delete")}
              </button>
            </div>
          </motion.div>
        </motion.div>
      ) : null}
    </AnimatePresence>
  );

  if (typeof document === "undefined") return dialog;
  return createPortal(dialog, document.body);
}