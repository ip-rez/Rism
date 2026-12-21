// Bottom sheet for adding a torrent (roadmap 3/3): the torrent's files with their sizes, each
// one toggleable, and one button to start. Reuses the existing row, switch and button primitives.

import { useEffect, useMemo, useState } from "react";
import { api, type TorrentMeta, type TorrentSource } from "../lib/api";
import { formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { filesSummary, LOOKUP_TIMEOUT_MS, toggleFile, withTimeout } from "../lib/torrent";
import { Icon } from "../design/icons";
import { BottomSheet } from "./BottomSheet";
import { haptic } from "./haptics";
import { SettingRow } from "./MobilePrimitives";
import { toast } from "../lib/ui";
import { syncAddedItemToStore } from "./AddUrlSheet";

/** The torrent's name as one file name (the engine does the same on disk). */
function displayName(meta: TorrentMeta): string {
  if (meta.files.length === 1) {
    const last = meta.files[0].path.split("/").pop();
    if (last) return last;
  }
  return meta.name;
}

export function TorrentSheet({
  open,
  source,
  onClose,
  onAdded,
}: {
  open: boolean;
  /** A magnet/.torrent link, or base64 `.torrent` bytes (from `read_torrent_file`). */
  source: TorrentSource | null;
  onClose: () => void;
  onAdded: (itemId?: string) => void;
}) {
  const [meta, setMeta] = useState<TorrentMeta | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selection, setSelection] = useState<Set<number> | null>(null);
  const [busy, setBusy] = useState(false);
  // Bumped by Retry: re-runs the lookup after a timeout.
  const [attempt, setAttempt] = useState(0);
  const allIndexes = useMemo(() => (meta ? meta.files.map((x) => x.index) : []), [meta]);

  // Read the torrent's layout once per source. A magnet is resolved through the DHT/trackers,
  // which can take a while; the sheet says so instead of guessing.
  useEffect(() => {
    if (!open || !source) {
      setMeta(null);
      setError(null);
      setSelection(null);
      return;
    }
    let active = true;
    setError(null);
    setMeta(null);
    // A magnet resolves through the DHT and trackers, which can take a while for a dead torrent:
    // give up with a clear message instead of spinning forever.
    withTimeout(api.inspectTorrent(source), LOOKUP_TIMEOUT_MS, t("Couldn't find this torrent. Check the link or try again."))
      .then((m) => {
        if (!active) return;
        setMeta(m);
      })
      .catch((e) => {
        if (active) setError(String(e instanceof Error ? e.message : e));
      });
    return () => {
      active = false;
    };
  }, [open, source, attempt]);

  const summary = useMemo(() => (meta ? filesSummary(meta.files, selection) : null), [meta, selection]);

  const start = async () => {
    if (!meta || !source || busy) return;
    haptic("light");
    setBusy(true);
    try {
      // Every file selected: the request omits `onlyFiles`, so a later "select files" starts clean.
      const all = selection === null || selection.size === meta.files.length;
      const added = await api.addTorrent({
        source,
        name: displayName(meta),
        size: meta.totalSize,
        onlyFiles: all ? null : [...selection].sort((a, b) => a - b),
      });
      syncAddedItemToStore(added, true);
      haptic("success");
      toast(t("Added"), { kind: "success", body: added.fileName || displayName(meta), ms: 2200 });
      onAdded(added.id);
      onClose();
    } catch (e) {
      haptic("error");
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const noneSelected = summary ? summary.selected === 0 : false;

  return (
    <BottomSheet
      open={open}
      title={meta ? displayName(meta) : t("Add torrent")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="m-btn" onClick={onClose}>
            {t("Cancel")}
          </button>
          <button
            type="button"
            className="m-btn m-btn--primary"
            style={{ flex: 1 }}
            disabled={!meta || busy || noneSelected}
            onClick={() => void start()}
          >
            <Icon name="download" size={18} />
            <span>{busy ? t("Connecting…") : t("Start download")}</span>
          </button>
        </>
      }
    >
      {error ? (
        <div className="m-detail-box" role="alert">
          <div className="m-card__err">{error}</div>
          <button
            type="button"
            className="m-btn m-btn--sm m-btn--tonal"
            style={{ alignSelf: "flex-start" }}
            onClick={() => {
              haptic("light");
              setError(null);
              setAttempt((n) => n + 1);
            }}
          >
            <span>{t("Retry")}</span>
          </button>
        </div>
      ) : null}

      {!meta && !error ? (
        <div className="m-detail-box m-probe-card" aria-live="polite">
          <span className="m-spin" style={{ color: "var(--m-accent)", display: "inline-flex" }}>
            <Icon name="refresh-url" size={18} />
          </span>
          <span>{t("Looking up the torrent…")}</span>
        </div>
      ) : null}

      {meta && summary ? (
        <>
          <div className="m-field">
            <label className="m-label">
              <span>{t("Files")}</span>
              <span className="m-tnum" style={{ fontSize: 12, color: "var(--m-text-3)" }}>
                {t("{selected} of {count} files, {size}", {
                  selected: summary.selected,
                  count: meta.files.length,
                  size: formatBytes(summary.bytes),
                })}
              </span>
            </label>
          </div>

          <div role="group" aria-label={t("Files")}>
            {meta.files.map((f) => {
              const on = selection === null || selection.has(f.index);
              return (
                <SettingRow
                  key={f.index}
                  title={f.path}
                  value={formatBytes(f.size)}
                  role="checkbox"
                  ariaChecked={on}
                  onClick={() => {
                    haptic("light");
                    setSelection((s) => toggleFile(s, f.index, allIndexes));
                  }}
                  right={
                    <span
                      aria-hidden="true"
                      style={{
                        width: 22,
                        height: 22,
                        borderRadius: 7,
                        border: "1px solid var(--m-line)",
                        display: "inline-flex",
                        alignItems: "center",
                        justifyContent: "center",
                        color: on ? "var(--m-accent)" : "transparent",
                        background: on ? "var(--m-accent-soft)" : "transparent",
                      }}
                    >
                      <Icon name="check" size={15} />
                    </span>
                  }
                />
              );
            })}
          </div>

          {meta.files.length > 1 ? (
            <button
              type="button"
              className="m-btn m-btn--ghost m-btn--sm"
              style={{ alignSelf: "flex-start" }}
              onClick={() => {
                haptic("light");
                setSelection((s) => (s === null || s.size > 0 ? new Set() : null));
              }}
            >
              <span>{noneSelected ? t("Select all") : summary.selected === meta.files.length ? t("Select none") : t("Reset")}</span>
            </button>
          ) : null}

          <div className="m-stream-note">
            {t("Files go into a folder named after the torrent. Seeding after completion is off unless you turn it on in Settings")}
          </div>
        </>
      ) : null}
    </BottomSheet>
  );
}
