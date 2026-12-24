// Bottom sheet for adding a single download URL (stable layout, single File name field,
// duplicate warning, native clipboard, Share Intent, guaranteed store sync & human error toasts).

import { useCallback, useEffect, useRef, useState } from "react";
import { Icon } from "../design/icons";
import { api, onCoreEvent, type CaptureDecision } from "../lib/api";
import { formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { displayName, statusView } from "../lib/present";
import { defaultVariant, describeVariant, isStreamKind, labelForVariants, pickVariant, type StreamVariant } from "../lib/stream";
import { isActive, useApp } from "../lib/store";
import type { CaptureInfo, Category, DownloadItem, Queue, StartMode } from "../lib/types";
import { humanizeError, toast } from "../lib/ui";
import { readClipboardText } from "../lib/win";
import { BottomSheet } from "./BottomSheet";
import { suggestClipboardLink } from "./clipboardPolicy";
import { haptic } from "./haptics";
import { openDownloadedFile } from "./openFile";
import { useMobileUi } from "./mobileStore";

export function AddUrlSheet({
  open,
  initialUrl,
  onClose,
  onAdded,
}: {
  open: boolean;
  initialUrl?: string;
  onClose: () => void;
  onAdded: (itemId?: string) => void;
}) {
  const categories = useApp((s) => s.categories);
  const queues = useApp((s) => s.queues);
  const settings = useApp((s) => s.settings);
  const itemsMap = useApp((s) => s.items);
  const progressMap = useApp((s) => s.progress);

  const [url, setUrl] = useState(initialUrl ?? "");
  const [fileName, setFileName] = useState("");
  const [category, setCategory] = useState("");
  const [mode, setMode] = useState<"now" | "later" | "queue">("now");
  const [queueId, setQueueId] = useState("");
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [probing, setProbing] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [capture, setCapture] = useState<CaptureInfo | null>(null);
  const [duplicateDismissed, setDuplicateDismissed] = useState(false);
  const [conflict, setConflict] = useState<"rename" | "overwrite">("rename");
  const [error, setError] = useState<string | null>(null);
  const [pasting, setPasting] = useState(false);
  const [clipSuggestion, setClipSuggestion] = useState<string | null>(null);
  // HLS/DASH: the manifest's qualities and the one picked (null: the default, best <= 1080p).
  const [variants, setVariants] = useState<StreamVariant[]>([]);
  const [variantsLoading, setVariantsLoading] = useState(false);
  const [picked, setPicked] = useState<number | null>(null);

  const captureIdRef = useRef<string | null>(null);
  const userEditedNameRef = useRef(false);
  const probedUrlRef = useRef<string>("");
  const openSeq = useRef(0);

  useEffect(() => {
    captureIdRef.current = capture?.id ?? null;
  }, [capture]);

  // Once the capture is a stream, read its qualities (one small fetch). The result is dropped
  // when the capture changed meanwhile (the user edited the address or closed the sheet).
  useEffect(() => {
    if (!open || !capture || !isStreamKind(capture.kind)) {
      setVariants([]);
      setVariantsLoading(false);
      setPicked(null);
      return;
    }
    let active = true;
    const kind = capture.kind === "dash" ? "dash" : "hls";
    setVariantsLoading(true);
    api
      .listStreamVariants(capture.url, kind)
      .then((list) => {
        if (!active) return;
        setVariants(list);
        setPicked(defaultVariant(list));
      })
      .catch(() => {
        // No list (a single-quality playlist, a network hiccup): the engine picks the best itself.
        if (active) setVariants([]);
      })
      .finally(() => {
        if (active) setVariantsLoading(false);
      });
    return () => {
      active = false;
    };
  }, [open, capture?.id, capture?.kind, capture?.url]);

  useEffect(() => {
    if (!open) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    void onCoreEvent((ev) => {
      if (!active || ev.type !== "captureUpdated") return;
      setCapture((prev) => {
        if (!prev || prev.id !== ev.payload.id) return prev;
        if (!userEditedNameRef.current && ev.payload.fileName) {
          setFileName(ev.payload.fileName);
        }
        if (ev.payload.category) setCategory(ev.payload.category);
        return ev.payload;
      });
    }).then((fn) => {
      if (!active) fn();
      else unlisten = fn;
    });
    return () => {
      active = false;
      unlisten?.();
    };
  }, [open]);

  const probeUrl = useCallback(async (target: string): Promise<CaptureInfo | null> => {
    const clean = target.trim();
    if (!clean) return null;
    probedUrlRef.current = clean;
    userEditedNameRef.current = false;
    setError(null);
    setProbing(true);
    try {
      if (captureIdRef.current) {
        const prevId = captureIdRef.current;
        captureIdRef.current = null;
        void api.cancelCapture(prevId).catch(() => undefined);
      }
      const info = await api.addUrl({ url: clean });
      // Ignore stale probe response if user already edited or closed the URL
      if (probedUrlRef.current !== clean) {
        void api.cancelCapture(info.id).catch(() => undefined);
        return null;
      }
      // A video page (YouTube, Instagram, …): the core emits `videoRequested` and the video
      // sheet takes over (quality, then its category). Nothing to keep or confirm here.
      if (info.kind === "video") {
        setCapture(null);
        captureIdRef.current = null;
        probedUrlRef.current = "";
        return null;
      }
      // A magnet/.torrent link: the core emits `openTorrent` and the torrent sheet takes over.
      // Nothing is stored for it on the core, so there is no capture to keep or confirm here.
      if (info.kind === "torrent") {
        setCapture(null);
        captureIdRef.current = null;
        probedUrlRef.current = "";
        return null;
      }
      setCapture(info);
      setFileName(info.fileName || "");
      setCategory(info.category || "");
      setDuplicateDismissed(false);
      if (settings && !settings.general.showCaptureDialog && info.fileName && !info.already) {
        const startMode: StartMode = settings.downloads.autoStart ? { type: "now" } : { type: "later" };
        const added = await api.confirmCapture({
          id: info.id,
          fileName: info.fileName,
          category: info.category,
          mode: startMode,
        });
        syncAddedItemToStore(added, startMode.type !== "later");
        setCapture(null);
        captureIdRef.current = null;
        haptic("success");
        toast(t("Added"), { kind: "success", body: added.fileName || info.fileName, ms: 2200 });
        onAdded();
        onClose();
        return null;
      }
      return info;
    } catch (e) {
      haptic("error");
      const msg = humanizeError(e, t("Could not add the address"));
      setError(msg);
      toast(t("Could not add the address"), { kind: "error", body: msg });
      return null;
    } finally {
      setProbing(false);
    }
  }, [settings, onAdded, onClose]);

  useEffect(() => {
    if (!open) {
      if (captureIdRef.current) {
        const prevId = captureIdRef.current;
        captureIdRef.current = null;
        void api.cancelCapture(prevId).catch(() => undefined);
      }
      probedUrlRef.current = "";
      userEditedNameRef.current = false;
      setCapture(null);
      setDuplicateDismissed(false);
      setConflict("rename");
      setError(null);
      setProbing(false);
      setSubmitting(false);
      setShowAdvanced(false);
      setUsername("");
      setPassword("");
      setFileName("");
      setCategory("");
      return;
    }
    const seed = (initialUrl ?? "").trim();
    setUrl(seed);
    setDuplicateDismissed(false);
    setConflict("rename");
    setError(null);
    setMode(settings?.downloads.autoStart === false ? "later" : "now");
    setClipSuggestion(null);
    if (!seed) {
      const forThisOpen = openSeq.current + 1;
      openSeq.current = forThisOpen;
      void suggestClipboardLink(readClipboardText).then((link) => {
        if (link && openSeq.current === forThisOpen) setClipSuggestion(link);
      });
    }
    if (seed && seed !== probedUrlRef.current) {
      void probeUrl(seed);
    }
    return () => {
      // Closed, or opened for another link: a suggestion that lands late is dropped.
      openSeq.current += 1;
    };
  }, [open, initialUrl, settings?.downloads.autoStart, probeUrl]);

  // Live duplicate check by exact URL (works immediately before probe even finishes)
  const trimmedUrl = url.trim();
  const existingMatch: DownloadItem | undefined = (() => {
    const byId = capture?.already ? itemsMap[capture.already] : undefined;
    if (byId && !byId.trashed) return byId;
    if (!trimmedUrl) return undefined;
    return Object.values(itemsMap).find(
      (i) => !i.trashed && (i.url === trimmedUrl || i.finalUrl === trimmedUrl),
    );
  })();
  const showDuplicate = !!existingMatch && !duplicateDismissed;

  const selectedCategoryObj = categories.find((c) => c.id === category);
  const resolvedFolder = capture
    ? selectedCategoryObj && !selectedCategoryObj.saveDir && category !== capture.category && settings
      ? settings.downloads.useCategoryFolders && category !== "other"
        ? `${(settings.downloads.defaultDir || "/storage/emulated/0/Download/Rism").replace(/[\\/]+$/, "")}/${selectedCategoryObj.name}`
        : settings.downloads.defaultDir || "/storage/emulated/0/Download/Rism"
      : capture.saveDir
    : "";

  const confirmWithInfo = async (
    info: CaptureInfo,
    nameVal: string,
    catVal: string,
    modeVal: "now" | "later" | "queue",
    qIdVal: string,
  ) => {
    const startMode: StartMode =
      modeVal === "now"
        ? { type: "now" }
        : modeVal === "later"
          ? { type: "later" }
          : { type: "queue", queueId: qIdVal || queues[0]?.id || "main" };
    const decision: CaptureDecision = {
      id: info.id,
      fileName: nameVal.trim() || undefined,
      saveDir: resolvedFolder || undefined,
      category: catVal || undefined,
      mode: startMode,
      username: username.trim() || undefined,
      password: password || undefined,
      conflict,
    };
    if (isStreamKind(info.kind)) {
      decision.variant = pickVariant(variants, picked);
    }
    setSubmitting(true);
    setError(null);
    try {
      const added = await api.confirmCapture(decision);
      syncAddedItemToStore(added, startMode.type !== "later");
      const finalName = added.fileName || nameVal.trim() || info.fileName || added.url;
      setCapture(null);
      captureIdRef.current = null;
      probedUrlRef.current = "";
      haptic("success");
      toast(startMode.type === "later" ? t("Queued") : t("Added"), {
        kind: "success",
        body: finalName,
        ms: 2400,
      });
      useMobileUi.getState().setFilterStatus("all");
      useMobileUi.getState().setLastAddedId(added.id);
      onAdded(added.id);
      onClose();
    } catch (e) {
      haptic("error");
      const msg = humanizeError(e, t("Could not add the address"));
      setError(msg);
      toast(t("Could not add the address"), { kind: "error", body: msg });
    } finally {
      setSubmitting(false);
    }
  };

  const handlePaste = async () => {
    if (pasting) return;
    setPasting(true);
    haptic("light");
    try {
      const raw = await readClipboardText();
      const trimmed = raw.trim();
      const urlMatch = trimmed.match(/(?:https?|ftps?|magnet):[^\s<>"']+/i);
      const extracted = (urlMatch ? urlMatch[0] : trimmed).replace(/[.,;)\]]+$/, "");
      if (extracted) {
        setUrl(extracted);
        setError(null);
        setDuplicateDismissed(false);
        if (/^(https?|ftps?|magnet):/i.test(extracted)) {
          void probeUrl(extracted);
        }
      } else {
        toast(t("Clipboard"), { ms: 1800 });
      }
    } finally {
      setPasting(false);
    }
  };

  const handleSubmit = async () => {
    const trimmed = url.trim();
    if (!trimmed || submitting) return;
    haptic("light");
    if (!capture) {
      const probed = await probeUrl(trimmed);
      if (probed && !probed.already && (probed.fileName || !probed.probing)) {
        await confirmWithInfo(probed, probed.fileName, probed.category, mode, queueId);
      }
      return;
    }
    await confirmWithInfo(capture, fileName, category, mode, queueId);
  };

  const canDirectStart = !!capture && !submitting && !showDuplicate;
  const existingStatus = existingMatch
    ? statusView(existingMatch, progressMap[existingMatch.id]).label
    : "";

  return (
    <BottomSheet
      open={open}
      title={t("Add URL")}
      onClose={onClose}
      footer={
        <>
          <button type="button" className="m-btn" onClick={onClose}>
            {t("Cancel")}
          </button>
          {!capture ? (
            <button
              type="button"
              className="m-btn m-btn--primary"
              style={{ flex: 1 }}
              disabled={!url.trim() || probing || showDuplicate}
              onClick={() => void handleSubmit()}
            >
              <Icon name="search" size={18} />
              <span>{probing ? t("Connecting…") : t("Download")}</span>
            </button>
          ) : (
            <button
              type="button"
              className="m-btn m-btn--primary"
              style={{ flex: 1 }}
              disabled={!canDirectStart}
              onClick={() => void handleSubmit()}
            >
              <Icon name="download" size={18} />
              <span>{mode === "later" ? t("Download later") : t("Start download")}</span>
            </button>
          )}
        </>
      }
    >
      {/* Compact Share hint (hidden once probed to keep form clean and above the fold) */}
      {!capture ? (
        <div className={`m-share-card${initialUrl ? " m-share-card--compact" : ""}`}>
          <img src="/rism-logo.png" alt="Rism" className="m-share-card__logo" width={38} height={38} />
          <div className="m-share-card__body">
            <div className="m-share-card__title">{t("Share to Rism")}</div>
            <div className="m-share-card__text">
              {t("Tap Share in your browser or any app and choose Rism to download right away.")}
            </div>
          </div>
        </div>
      ) : null}

      <div className="m-field">
        <label className="m-label" htmlFor="m-add-url-input">
          <span>{t("Address")}</span>
        </label>
        <div className="m-input-row">
          <input
            id="m-add-url-input"
            className="m-input"
            type="url"
            inputMode="url"
            autoComplete="off"
            autoCorrect="off"
            autoCapitalize="none"
            placeholder="https://example.com/file.zip"
            value={url}
            onChange={(e) => {
              const next = e.target.value;
              setUrl(next);
              setDuplicateDismissed(false);
              setError(null);
              if (capture && next.trim() !== capture.url) {
                if (captureIdRef.current) {
                  const prevId = captureIdRef.current;
                  captureIdRef.current = null;
                  void api.cancelCapture(prevId).catch(() => undefined);
                }
                probedUrlRef.current = "";
                setCapture(null);
                setFileName("");
              }
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" && url.trim()) {
                e.preventDefault();
                if (!capture) void probeUrl(url);
                else if (!showDuplicate) void handleSubmit();
              }
            }}
          />
          <button
            type="button"
            className="m-btn m-btn--sm m-btn--tonal m-paste-btn"
            disabled={pasting}
            onClick={() => void handlePaste()}
          >
            <Icon name="clipboard" size={16} />
            <span>{t("Clipboard")}</span>
          </button>
        </div>
        {clipSuggestion && !url.trim() ? (
          <button
            type="button"
            className="m-chip m-clip-suggest"
            onClick={() => {
              haptic("light");
              const next = clipSuggestion;
              setClipSuggestion(null);
              setUrl(next);
              void probeUrl(next);
            }}
          >
            <Icon name="clipboard" size={14} aria-hidden="true" />
            <span className="m-truncate">{clipSuggestion}</span>
          </button>
        ) : null}
      </div>

      {showDuplicate && existingMatch ? (
        <div className="m-dup-card" role="alert">
          <div className="m-dup-card__head">
            <span className="m-dup-card__icon"><Icon name="warning" size={18} /></span>
            <div className="m-dup-card__info">
              <div className="m-dup-card__title">{t("Already in your downloads")}</div>
              <div className="m-dup-card__meta m-truncate">
                {existingMatch.fileName}{existingStatus ? ` · ${existingStatus}` : ""}
              </div>
            </div>
          </div>
          <div className="m-dup-card__actions">
            {existingMatch.status === "completed" ? (
              <button
                type="button"
                className="m-btn m-btn--sm m-btn--primary"
                style={{ flex: 1 }}
                onClick={() => {
                  const target = existingMatch;
                  onClose();
                  void openDownloadedFile(target);
                }}
              >
                <Icon name="open-file" size={16} />
                <span>{t("Open")}</span>
              </button>
            ) : (
              <button
                type="button"
                className="m-btn m-btn--sm m-btn--primary"
                style={{ flex: 1 }}
                onClick={() => {
                  const target = existingMatch;
                  onClose();
                  void api.startItems([target.id]);
                }}
              >
                <Icon name="play" size={16} />
                <span>{t("Resume")}</span>
              </button>
            )}
            <button
              type="button"
              className="m-btn m-btn--sm m-btn--tonal"
              style={{ flex: 1 }}
              onClick={() => {
                haptic("light");
                setDuplicateDismissed(true);
                setConflict("overwrite");
                if (!capture && trimmedUrl) void probeUrl(trimmedUrl);
              }}
            >
              <Icon name="download-again" size={16} />
              <span>{t("Download again")}</span>
            </button>
          </div>
        </div>
      ) : null}

      {error ? <div className="m-card__err" role="alert">{error}</div> : null}

      {probing && !capture ? (
        <div className="m-detail-box m-probe-card" aria-live="polite">
          <span className="m-spin" style={{ color: "var(--m-accent)", display: "inline-flex" }}>
            <Icon name="refresh-url" size={18} />
          </span>
          <span>{t("Connecting…")}</span>
        </div>
      ) : null}

      {/* A torrent is handled by the torrent sheet (the core's openTorrent event), not here. */}
      {capture && capture.kind !== "torrent" && capture.kind !== "video" ? (
        <>
          <div className="m-field">
            <label className="m-label" htmlFor="m-add-filename-input">
              <span>
                {t("File name")}
                {isStreamKind(capture.kind) ? (
                  <span className="m-ext-tag m-stream-badge">{capture.kind === "dash" ? "DASH" : "HLS"}</span>
                ) : null}
              </span>
              <span className="m-tnum" style={{ fontSize: 11.5, color: "var(--m-text-3)" }}>
                {probing
                  ? t("Connecting…")
                  : capture.size
                    ? formatBytes(capture.size)
                    : capture.resumable
                      ? t("Resume")
                      : t("Ready")}
              </span>
            </label>
            <input
              id="m-add-filename-input"
              className="m-input m-selectable"
              value={fileName}
              onChange={(e) => {
                userEditedNameRef.current = true;
                setFileName(e.target.value);
              }}
            />
          </div>

          {isStreamKind(capture.kind) ? (
            <div className="m-field">
              <label className="m-label">
                <span>{t("Quality")}</span>
                <span className="m-tnum" style={{ fontSize: 11.5, color: "var(--m-text-3)" }}>
                  {variantsLoading ? t("Connecting…") : labelForVariants(variants, t)}
                </span>
              </label>
              {variants.length > 0 ? (
                <div className="m-pills" role="radiogroup" aria-label={t("Quality")}>
                  {variants.map((v) => (
                    <button
                      key={v.index}
                      type="button"
                      role="radio"
                      aria-checked={picked === v.index}
                      className={`m-pill-opt${picked === v.index ? " is-active" : ""}`}
                      onClick={() => {
                        haptic("light");
                        setPicked(v.index);
                      }}
                    >
                      {describeVariant(v)}
                    </button>
                  ))}
                </div>
              ) : null}
              <div className="m-stream-note">{t("Saved as .ts or .mp4 depending on the stream. VLC and mx Player play both")}</div>
            </div>
          ) : null}

          {resolvedFolder ? (
            <div className="m-folder-preview m-truncate m-tnum" title={resolvedFolder}>
              <Icon name="folder" size={14} />
              <span className="m-truncate">{resolvedFolder}</span>
            </div>
          ) : null}

          {categories.length > 0 ? (
            <div className="m-field">
              <label className="m-label">{t("Category")}</label>
              <div className="m-pills">
                {categories.map((cat: Category) => (
                  <button
                    key={cat.id}
                    type="button"
                    className={`m-pill-opt${category === cat.id ? " is-active" : ""}`}
                    onClick={() => {
                      haptic("light");
                      setCategory(cat.id);
                    }}
                  >
                    {displayName(cat.name)}
                  </button>
                ))}
              </div>
            </div>
          ) : null}

          <div className="m-field">
            <label className="m-label">{t("Queue")}</label>
            <div className="m-pills">
              <button
                type="button"
                className={`m-pill-opt${mode === "now" ? " is-active" : ""}`}
                onClick={() => { haptic("light"); setMode("now"); }}
              >
                {t("Start download")}
              </button>
              <button
                type="button"
                className={`m-pill-opt${mode === "later" ? " is-active" : ""}`}
                onClick={() => { haptic("light"); setMode("later"); }}
              >
                {t("Download later")}
              </button>
              {queues.map((q: Queue) => (
                <button
                  key={q.id}
                  type="button"
                  className={`m-pill-opt${mode === "queue" && queueId === q.id ? " is-active" : ""}`}
                  onClick={() => {
                    haptic("light");
                    setMode("queue");
                    setQueueId(q.id);
                  }}
                >
                  {displayName(q.name)}
                </button>
              ))}
            </div>
          </div>

          {(capture.exists || duplicateDismissed) ? (
            <div className="m-field">
              <label className="m-label">{t("File name")}</label>
              <div className="m-pills">
                <button
                  type="button"
                  className={`m-pill-opt${conflict === "overwrite" ? " is-active" : ""}`}
                  onClick={() => { haptic("light"); setConflict("overwrite"); }}
                >
                  {t("Overwrite")}
                </button>
                <button
                  type="button"
                  className={`m-pill-opt${conflict === "rename" ? " is-active" : ""}`}
                  onClick={() => { haptic("light"); setConflict("rename"); }}
                >
                  {t("Rename")}
                </button>
              </div>
            </div>
          ) : null}

          <button
            type="button"
            className="m-btn m-btn--ghost m-btn--sm"
            style={{ alignSelf: "flex-start" }}
            onClick={() => setShowAdvanced((v) => !v)}
          >
            <Icon name={showAdvanced ? "chevron-up" : "chevron-down"} size={16} />
            <span>{t("Advanced")}</span>
          </button>

          {showAdvanced ? (
            <div className="m-detail-box">
              <div className="m-field">
                <label className="m-label">{t("User name")}</label>
                <input className="m-input" value={username} onChange={(e) => setUsername(e.target.value)} autoComplete="off" />
              </div>
              <div className="m-field">
                <label className="m-label">{t("Password")}</label>
                <input className="m-input" type="password" value={password} onChange={(e) => setPassword(e.target.value)} />
              </div>
            </div>
          ) : null}
        </>
      ) : null}
    </BottomSheet>
  );
}

/** Synchronously reflects a newly created download in Zustand so the Downloads list renders it immediately. */
export function syncAddedItemToStore(item: DownloadItem, started: boolean): void {
  useApp.setState((st) => {
    const items = { ...st.items, [item.id]: item };
    const progress = { ...st.progress };
    if (started && !progress[item.id] && !isActive(item.status) && item.status !== "completed" && item.status !== "failed") {
      progress[item.id] = {
        id: item.id,
        status: item.status === "idle" ? "connecting" : item.status,
        downloaded: item.downloaded,
        size: item.size ?? null,
        speed: 0,
        etaSecs: null,
        connections: 0,
      };
    }
    return { items, progress };
  });
}
