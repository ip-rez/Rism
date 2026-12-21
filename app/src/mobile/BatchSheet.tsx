// Bottom sheet for adding multiple URLs at once (paste a list or URL pattern).

import { useEffect, useState } from "react";
import { Icon } from "../design/icons";
import { api } from "../lib/api";
import { t } from "../lib/i18n";
import { useApp } from "../lib/store";
import type { BatchInfo, StartMode } from "../lib/types";
import { toast } from "../lib/ui";
import { BottomSheet } from "./BottomSheet";

export function BatchSheet({ open, onClose, onAdded }: { open: boolean; onClose: () => void; onAdded: () => void }) {
  const settings = useApp((s) => s.settings);
  const [mode, setMode] = useState<"text" | "pattern">("text");
  const [text, setText] = useState("");
  const [pattern, setPattern] = useState("");
  const [batch, setBatch] = useState<BatchInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) {
      if (batch) void api.cancelBatch(batch.id).catch(() => undefined);
      setBatch(null);
      setError(null);
      setBusy(false);
      setText("");
      setPattern("");
    }
  }, [open]);

  const parse = async () => {
    setError(null);
    setBusy(true);
    try {
      if (batch) void api.cancelBatch(batch.id).catch(() => undefined);
      const info = mode === "text" ? await api.batchFromText(text) : await api.batchFromPattern(pattern);
      setBatch(info);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const confirm = async () => {
    if (!batch) return;
    setBusy(true);
    try {
      const startMode: StartMode = settings?.downloads.autoStart === false ? { type: "later" } : { type: "now" };
      const count = await api.confirmBatch({ id: batch.id, urls: batch.entries.map((e) => e.url), mode: startMode });
      setBatch(null);
      toast(t("{count} downloads added", { count }), { kind: "success", ms: 2800 });
      onAdded();
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <BottomSheet
      open={open}
      title={t("Batch download")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="m-btn" onClick={onClose}>
            {t("Cancel")}
          </button>
          {!batch ? (
            <button
              type="button"
              className="m-btn m-btn--primary"
              style={{ flex: 1 }}
              disabled={busy || (mode === "text" ? !text.trim() : !pattern.trim())}
              onClick={() => void parse()}
            >
              <Icon name="search" size={18} />
              <span>{t("Download links")}</span>
            </button>
          ) : (
            <button
              type="button"
              className="m-btn m-btn--primary"
              style={{ flex: 1 }}
              disabled={busy}
              onClick={() => void confirm()}
            >
              <Icon name="download" size={18} />
              <span>{`${t("Start download")} (${t("{count} files", { count: batch.entries.length })})`}</span>
            </button>
          )}
        </>
      }
    >
      {!batch ? (
        <>
          <div className="m-pills">
            <button
              type="button"
              className={`m-pill-opt${mode === "text" ? " is-active" : ""}`}
              style={{ flex: 1, justifyContent: "center" }}
              onClick={() => setMode("text")}
            >
              {t("Paste a list")}
            </button>
            <button
              type="button"
              className={`m-pill-opt${mode === "pattern" ? " is-active" : ""}`}
              style={{ flex: 1, justifyContent: "center" }}
              onClick={() => setMode("pattern")}
            >
              {t("Address pattern")}
            </button>
          </div>
          {mode === "text" ? (
            <div className="m-field">
              <label className="m-label">{t("Addresses")}</label>
              <textarea
                className="m-textarea"
                placeholder={t("Paste links, one per line")}
                value={text}
                onChange={(e) => setText(e.target.value)}
              />
            </div>
          ) : (
            <div className="m-field">
              <label className="m-label">{t("Address pattern")}</label>
              <input
                className="m-input"
                placeholder="https://example.com/file_001.zip"
                value={pattern}
                onChange={(e) => setPattern(e.target.value)}
              />
              <span className="m-row__desc">{t("Use {numbers} for numbers (zero-padded), {letters} for letters.")}</span>
            </div>
          )}
        </>
      ) : (
        <div className="m-card-list" style={{ gap: 8 }}>
          {batch.entries.map((entry) => (
            <div key={entry.url} className="m-detail-box" style={{ padding: "10px 12px", gap: 3 }}>
              <div className="m-row__title m-truncate">{entry.fileName}</div>
              <div className="m-row__desc m-truncate">{entry.url}</div>
            </div>
          ))}
        </div>
      )}
      {error ? <div className="m-card__err">{error}</div> : null}
    </BottomSheet>
  );
}
