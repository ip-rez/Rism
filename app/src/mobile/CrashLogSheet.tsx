// Crash log sheet: the one place a field crash becomes evidence (bugfix7).
// Shows the newest part of logs/rism-crash.log — Kotlin exceptions, Rust panics, and why the
// previous process died as the system reported it — and shares it.

import { useEffect, useState } from "react";
import { Icon } from "../design/icons";
import { api } from "../lib/api";
import { t } from "../lib/i18n";
import { attempt, toast } from "../lib/ui";
import { BottomSheet } from "./BottomSheet";

export function CrashLogSheet({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [log, setLog] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    setLog(null);
    void api
      .mobileReadCrashLog()
      .then((text) => {
        if (alive) setLog(text);
      })
      .catch(() => {
        if (alive) setLog("");
      });
    return () => {
      alive = false;
    };
  }, [open]);

  const share = async () => {
    const ok = await attempt(api.mobileShareCrashLog(), t("Could not share the crash log"));
    if (ok === false) toast(t("Could not share the crash log"), { kind: "error", ms: 2400 });
  };

  return (
    <BottomSheet open={open} title={t("Crash log")} onClose={onClose}>
      {log === null ? null : log.trim() === "" ? (
        <div className="m-empty" style={{ minHeight: "24dvh" }}>
          <div className="m-empty__art">
            <Icon name="check" size={34} />
          </div>
          <div className="m-empty__title">{t("No crashes recorded")}</div>
          <div className="m-empty__desc">
            {t("If Rism ever closes on its own, the reason is written here the next time it opens.")}
          </div>
        </div>
      ) : (
        <>
          <pre
            className="m-crashlog"
            style={{
              margin: 0,
              maxHeight: "52dvh",
              overflow: "auto",
              padding: "12px 14px",
              borderRadius: 14,
              fontSize: 12,
              lineHeight: 1.5,
              whiteSpace: "pre-wrap",
              wordBreak: "break-word",
              userSelect: "text",
              WebkitUserSelect: "text",
            }}
          >
            {log}
          </pre>
          <button type="button" className="m-btn m-btn--full" style={{ marginTop: 12 }} onClick={() => void share()}>
            <Icon name="external" size={18} />
            <span>{t("Share crash log")}</span>
          </button>
        </>
      )}
    </BottomSheet>
  );
}
 // Imported lazily to keep the happy path's import list identical to the other sheets.
