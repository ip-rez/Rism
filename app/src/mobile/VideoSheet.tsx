// The video sheet on Android: paste a link → the page is read → pick a quality → it downloads
// into its category. One surface for every state; the state is the pure machine in
// `videoStore`, and the downloads themselves are the ones on the home screen (the shared app
// store), so what the user starts here is what they see there.
import { useEffect, useRef, useState } from "react";
import { t } from "../lib/i18n";
import { api, onCoreEvent, type VideoChoice, type VideoInfo } from "../lib/api";
import type { DownloadItem } from "../lib/types";
import { useApp } from "../lib/store";
import { Icon } from "../design/icons";
import { formatBytes, formatClock, formatSpeed } from "../lib/format";
import { readClipboardText } from "../lib/win";
import { patchSettings } from "../lib/actions";
import { BottomSheet } from "./BottomSheet";
import { MobileProgressBar, CompletionCheck } from "./MobilePrimitives";
import { haptic } from "./haptics";
import { openDownloadedFile } from "./openFile";
import {
  CONVERT_FORMATS,
  audioTwoRows,
  chipAvailable,
  chipEstimate,
  chipIsOriginalFormat,
  dispatchVideo,
  isMenu,
  qualityRows,
  storedConvertFormat,
  useVideo,
  type ConvertFormat,
  type VideoState,
} from "./videoStore";

type State = VideoState;

/** What the sheet's title says in a state. */
export function videoTitle(step: State["step"]): string {
  switch (step) {
    case "detecting":
      return t("Reading the link…");
    case "ready":
      return t("Choose quality");
    case "preparing":
      return t("Choose quality");
    case "starting":
    case "downloading":
      return t("Downloading");
    case "paused":
      return t("Paused");
    case "merging":
      return t("Finishing up");
    case "done":
      return t("Saved");
    case "error":
      return t("Couldn't download");
    default:
      return t("Download a video");
  }
}

export function VideoSheet({ open, initialUrl, onClose }: { open: boolean; initialUrl?: string; onClose: () => void }) {
  const s = useVideo();
  const items = useApp((st) => st.items);
  const progress = useApp((st) => st.progress);
  const settingsAudio = useApp((st) => st.settings?.video.audioFormat);
  const [draft, setDraft] = useState("");
  const inputRef = useRef<HTMLInputElement | null>(null);

  // 0.7 two-way memory: the sheet's Convert chip starts from Settings › Audio format (the
  // remembered "last time" and the existing setting are one thing), and a chip picked here
  // is stored back so Settings and the next sheet agree.
  useEffect(() => {
    if (!open) return;
    const stored = storedConvertFormat(settingsAudio);
    if (stored !== useVideo.getState().convertFormat) dispatchVideo({ type: "pickConvert", fmt: stored });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the seed reads the setting once per open
  }, [open, settingsAudio]);
  useEffect(() => {
    if (!open) return;
    const fmt = useVideo.getState().convertFormat;
    if (fmt && settingsAudio !== fmt) void patchSettings({ video: { audioFormat: fmt } });
    // eslint-disable-next-line react-hooks/exhaustive-deps -- write-back only on a real chip change
  }, [s.convertFormat, open]);

  // A link handed over by Add URL (the core recognised a video page): read it at once.
  useEffect(() => {
    if (!open) return;
    if (initialUrl) {
      setDraft(initialUrl);
      dispatchVideo({ type: "detect", url: initialUrl });
    } else {
      setDraft("");
      dispatchVideo({ type: "reset" });
    }
  }, [open, initialUrl]);

  // The page: its formats, or a failure in a person's words. A YouTube or Instagram link is
  // read by Rism's resolver and by nothing else (the device's own engine never runs for it);
  // backing out stops the request itself, not only this sheet's wait for it.
  useEffect(() => {
    if (s.step !== "detecting" || !s.url) return;
    let alive = true;
    const timer = window.setTimeout(() => {
      api
        .probeVideo(s.url)
        .then((probe) => {
          if (!alive) return;
          if (probe.kind === "playlist") {
            dispatchVideo({ type: "failed", raw: "Unsupported URL: playlist", offline: !navigator.onLine });
            return;
          }
          dispatchVideo({ type: "detected", info: probe });
        })
        .catch((e) => {
          if (alive) dispatchVideo({ type: "failed", raw: String(e), offline: !navigator.onLine });
        });
    }, 350);
    return () => {
      alive = false;
      window.clearTimeout(timer);
      if (s.url) void api.cancelPageRead(s.url).catch(() => {});
    };
  }, [s.step, s.url]);

  // 0.6: a YouTube link opens on its quick menu; the whole answer behind it is announced by
  // the core and fills THIS sheet in place (the quality picked on the menu is kept), with no
  // new request and no sheet reopening.
  useEffect(() => {
    let alive = true;
    let stop: (() => void) | undefined;
    void onCoreEvent((e) => {
      if (!alive || e.type !== "pageResolved" || e.payload.page_url !== useVideo.getState().url) return;
      if (e.payload.probe.kind === "video") dispatchVideo({ type: "resolved", info: e.payload.probe });
    }).then((off) => {
      if (alive) stop = off;
      else off();
    });
    return () => {
      alive = false;
      stop?.();
    };
  }, []);

  // The downloads' life, read from the shared store (the home screen's own source of truth).
  useEffect(() => {
    if (s.itemIds.length === 0 || s.step === "done" || s.step === "error") return;
    const list = s.itemIds.map((id) => items[id]).filter((i): i is DownloadItem => !!i);
    if (list.length === 0) return;
    const failed = list.find((i) => i.status === "failed");
    if (failed) {
      dispatchVideo({ type: "item", itemId: failed.id, status: "error", message: failed.error ?? "" });
      return;
    }
    if (list.every((i) => i.status === "completed")) {
      const last = list[list.length - 1];
      dispatchVideo({ type: "item", itemId: last.id, status: "completed", path: itemPath(last), fileName: last.fileName });
      return;
    }
    if (list.some((i) => i.status === "processing")) {
      dispatchVideo({ type: "phase", step: "merging" });
      return;
    }
    if (list.every((i) => i.status === "paused")) {
      dispatchVideo({ type: "item", itemId: list[0].id, status: "paused" });
      return;
    }
    // The core's own line for the item ("Preparing the video…" while a quick menu's whole
    // answer is waited for): shown under the progress bar.
    const detailNow = liveDetail(list, progress);
    if (detailNow !== s.detail) dispatchVideo({ type: "detail", text: detailNow });
    const live = list.map((i) => progress[i.id]).filter((p): p is NonNullable<typeof p> => !!p);
    const received = list.reduce((n, i) => n + (i.downloaded || 0), 0);
    const sizes = list.map((i) => i.size || 0);
    const total = sizes.every((x) => x > 0) ? sizes.reduce((n, x) => n + x, 0) : 0;
    dispatchVideo({
      type: "progress",
      itemId: list[0].id,
      received,
      total,
      speed: live.reduce((n, p) => n + (p.speed || 0), 0),
      eta: live.reduce((n, p) => n + (p.etaSecs || 0), 0),
    });
  }, [s.itemIds, items, progress, s.step]);

  const detect = () => {
    const url = draft.trim();
    if (!url) return;
    haptic("light");
    if (!/^https?:\/\/\S+$/i.test(url)) {
      // Not a link at all: said at once, before any network.
      dispatchVideo({ type: "detect", url });
      dispatchVideo({ type: "failed", raw: "is not a valid url", offline: false });
      return;
    }
    dispatchVideo({ type: "detect", url });
  };

  const start = async () => {
    if (!s.choice || !s.url) return;
    haptic("light");
    dispatchVideo({ type: "start" });
    try {
      // Audio · Convert (0.7): the chip's format rides as an OutputOptions override — the
      // engine plans the conversion from the same audio choice. Audio · Original sends no
      // override at all (what 0.6 sent).
      const options =
        s.convertFormat && s.choice.kind === "audio"
          ? { audioFormat: s.convertFormat }
          : {};
      const count = await api.confirmVideo({
        captureId: "",
        pageUrl: s.url,
        choice: s.choice,
        options,
        entries: [],
        mode: { type: "now" },
      });
      // The core answers with how many downloads it started; the store already has them
      // (the core's itemsAdded event), filed by the job once the page's choice is known.
      const all = useApp.getState().items;
      const mine = Object.values(all)
        .filter((i) => i.kind === "video" && (i.media?.pageUrl === s.url || i.url === s.url))
        .sort((a, b) => (a.addedAt ?? 0) - (b.addedAt ?? 0))
        .slice(-Math.max(1, count))
        .map((i) => i.id);
      dispatchVideo({ type: "started", itemId: mine[0] ?? String(count), itemIdList: mine.length ? mine : [String(count)] });
    } catch (e) {
      dispatchVideo({ type: "failed", raw: String(e), offline: !navigator.onLine });
    }
  };

  const act = {
    start: () => void start(),
    pause: () => void api.pauseItems(s.itemIds).catch(() => undefined),
    resume: () => void api.startItems(s.itemIds).catch(() => undefined),
    remove: () =>
      void api.pauseItems(s.itemIds).catch(() => undefined).then(() =>
        api.deleteItems(s.itemIds, false, false).catch(() => undefined),
      ),
  };

  const close = () => {
    // A download in flight goes on; the home screen shows it. Everything else is dropped.
    if (s.step !== "downloading" && s.step !== "paused" && s.step !== "merging" && s.step !== "starting") {
      dispatchVideo({ type: "cancel" });
    }
    onClose();
  };

  return (
    <BottomSheet
      open={open}
      title={videoTitle(s.step)}
      onClose={close}
      footer={<Actions s={s} act={act} onRetry={() => s.url && dispatchVideo({ type: "detect", url: s.url })} onDetect={detect} draft={draft} />}
    >
      {s.step === "idle" ? <UrlForm draft={draft} setDraft={setDraft} onGo={detect} inputRef={inputRef} /> : null}
      {s.step === "detecting" ? <Detecting url={s.url} /> : null}
      {s.step === "ready" && s.info ? <PickQuality info={s.info} choice={s.choice} /> : null}
      {s.step === "preparing" && s.info ? <PickQuality info={s.info} choice={s.choice} preparing /> : null}
      {s.step === "starting" || s.step === "downloading" || s.step === "paused" || s.step === "merging" ? <Running s={s} /> : null}
      {s.step === "done" ? <Done s={s} onOpen={() => void openDone(s)} /> : null}
      {s.step === "error" ? <Failed s={s} /> : null}
    </BottomSheet>
  );
}

/** The core's own line for a running download, in the sheet's words. */
export function detailText(detail: string): string {
  // Only what the user can act on or wait for, in the sheet's own words: the video is being
  // got ready (a quick menu's whole answer, a fresh link, a missing piece), or it is being put
  // together. The bytes themselves are the progress bar's; the core's own words never show.
  if (/resolving|preparing|refreshing|finding|fetching/i.test(detail)) return t("Getting the video ready…");
  if (/muxing|merging|cutting|extracting|converting|embedding|writing|applying|moving|processing/i.test(detail)) {
    return t("Finishing up");
  }
  return "";
}

/** What the core says about the items right now, as one line (the first item's). */
function liveDetail(list: DownloadItem[], progress: Record<string, { detail?: string | null } | undefined>): string | null {
  const first = list[0];
  const d = first ? (progress[first.id]?.detail ?? null) : null;
  return d && d.trim() ? d : null;
}

function itemPath(i: DownloadItem): string {
  const dir = i.saveDir?.replace(/[\\/]+$/, "");
  return dir ? `${dir}/${i.fileName}` : i.fileName;
}

async function openDone(s: State) {
  const item = useApp.getState().items[s.itemIds[0] ?? ""];
  if (item) await openDownloadedFile(item);
}

function Actions({
  s,
  act,
  onRetry,
  onDetect,
  draft,
}: {
  s: State;
  act: { start: () => void; pause: () => void; resume: () => void; remove: () => void };
  onRetry: () => void;
  onDetect: () => void;
  draft: string;
}) {
  switch (s.step) {
    case "idle":
      return (
        <div className="upd-actions">
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={onDetect} disabled={!draft.trim()}>
            <Icon name="video" size={18} />
            {t("Continue")}
          </button>
        </div>
      );
    case "detecting":
      return (
        <div className="upd-actions">
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={act.remove}>
            {t("Cancel")}
          </button>
        </div>
      );
    case "ready":
    case "preparing":
      return (
        <div className="upd-actions">
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={act.start} disabled={!s.choice}>
            <Icon name="download" size={18} />
            {/* Audio · Convert names the format on the button (0.7): "Download MP3". */}
            {s.choice?.kind === "audio" && s.convertFormat
              ? t("Download {fmt}", { fmt: s.convertFormat.toUpperCase() })
              : t("Download")}
          </button>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={act.remove}>
            {t("Cancel")}
          </button>
        </div>
      );
    case "starting":
      return (
        <div className="upd-actions">
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={act.remove}>
            {t("Cancel")}
          </button>
        </div>
      );
    case "downloading":
    case "merging":
      return (
        <div className="upd-actions">
          <button type="button" className="m-btn m-btn--tonal m-btn--full" onClick={act.pause} disabled={s.step === "merging"}>
            {t("Pause")}
          </button>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={act.remove}>
            {t("Cancel")}
          </button>
        </div>
      );
    case "paused":
      return (
        <div className="upd-actions">
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={act.resume}>
            {t("Resume")}
          </button>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={act.remove}>
            {t("Cancel")}
          </button>
        </div>
      );
    case "error":
      return (
        <div className="upd-actions">
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={onRetry}>
            <Icon name="retry" size={18} />
            {t("Retry")}
          </button>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={() => dispatchVideo({ type: "cancel" })}>
            {t("New link")}
          </button>
        </div>
      );
    default:
      return null;
  }
}

function UrlForm({ draft, setDraft, onGo, inputRef }: { draft: string; setDraft: (v: string) => void; onGo: () => void; inputRef: React.RefObject<HTMLInputElement | null> }) {
  return (
    <div className="vid-form">
      <label className="m-field" htmlFor="vid-url">
        <span className="m-field__label">{t("Video link")}</span>
        <div className="m-input-row">
          <input
            id="vid-url"
            ref={inputRef}
            className="m-input"
            type="url"
            inputMode="url"
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            placeholder={t("Paste a YouTube, Instagram or other video link")}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                onGo();
              }
            }}
          />
          <button
            type="button"
            className="m-icon-btn m-icon-btn--ghost"
            aria-label={t("Paste")}
            onClick={() => void (async () => {
              const text = await readClipboardText().catch(() => "");
              const m = /https?:\/\/[^\s<>"']+/i.exec(text ?? "");
              if (m) {
                setDraft(m[0]);
                haptic("light");
              }
            })()}
          >
            <Icon name="clipboard" size={20} />
          </button>
        </div>
      </label>
      <p className="m-row__desc">{t("Paste the link and pick a quality. Rism does the rest — no account, nothing to set up.")}</p>
    </div>
  );
}

/** Where the file will go, said on the sheet before the download starts. */
function CategoryTag({ category }: { category: "video" | "music" | null }) {
  if (!category) return null;
  return (
    <span className="vid-cat" data-category={category}>
      <Icon name={category === "music" ? "music" : "video"} size={14} aria-hidden="true" />
      <span>{category === "music" ? t("Goes to Music") : t("Goes to Video")}</span>
    </span>
  );
}

/** The thumbnail on a fixed-size box, so nothing moves while it loads. */
function Thumb({ src, duration }: { src?: string | null; duration?: number | null }) {
  const [failed, setFailed] = useState(false);
  return (
    <div className="vid-thumb">
      {src && !failed ? (
        <img src={src} alt="" loading="lazy" decoding="async" onError={() => setFailed(true)} />
      ) : (
        <span className="vid-thumb__ph" aria-hidden="true">
          <Icon name="video" size={26} />
        </span>
      )}
      {duration ? <span className="vid-thumb__dur m-tnum">{formatClock(duration)}</span> : null}
    </div>
  );
}

function Detecting({ url }: { url: string }) {
  return (
    <div className="vid-detect" role="status" aria-live="polite">
      <div className="vid-card" aria-hidden="true">
        <span className="vid-thumb m-skeleton" />
        <div className="vid-card__body">
          <span className="m-skeleton vid-skel vid-skel--l1" />
          <span className="m-skeleton vid-skel vid-skel--l2" />
        </div>
      </div>
      <p className="vid-detect__text">{t("Reading the link…")}</p>
      <p className="m-row__desc vid-detect__url">{url}</p>
    </div>
  );
}

function PickQuality({ info, choice, preparing }: { info: VideoInfo; choice: VideoChoice | null; preparing?: boolean }) {
  const rows = qualityRows(info, true);
  const usable = rows.filter((r) => !r.note);
  const convertFormat = useVideo((s) => s.convertFormat);
  // 0.7: the sheet carries exactly TWO audio choices — Audio · Original (the track as the
  // page has it) and Audio · Convert (its chips live inside this same sheet). The engine's
  // four audio rows are folded away here.
  const audio = audioTwoRows(info, true);
  const audioRows = rows.filter((r) => r.kind !== "audio");
  const convertActive = !!audio?.originalChoice && choice?.kind === "audio" && choiceNeedsConvert(choice, audio.originalChoice);
  return (
    <div className="vid-pick">
      <div className="vid-card">
        <Thumb src={info.thumbnail} duration={info.duration} />
        <div className="vid-card__body">
          <h3 className="vid-card__title">{info.title}</h3>
          {/* One line that never changes height: the uploader and the length — or, while the
              whole answer is on its way, "getting the video ready…" in its place (the length
              is on the picture meanwhile). It goes when the answer lands and nothing below it
              moves. */}
          <p className="vid-card__meta">
            {preparing ? (
              <span className="vid-preparing" role="status" aria-live="polite">
                <span className="vid-preparing__dot" aria-hidden="true" />
                <span>{isMenu(info) ? t("Getting the video ready…") : t("Almost ready…")}</span>
              </span>
            ) : (
              <span className="vid-card__facts">{[info.uploader, info.duration ? formatClock(info.duration) : null].filter(Boolean).join(" · ")}</span>
            )}
          </p>
          <CategoryTag category={choice ? (choice.kind === "audio" ? "music" : "video") : null} />
        </div>
      </div>
      {usable.length === 0 ? (
        <p className="upd-note" role="note">
          <Icon name="info" size={16} aria-hidden="true" />
          <span>{t("None of this page's qualities can be finished by this build. Sound only usually works; the site itself may offer nothing downloadable.")}</span>
        </p>
      ) : null}
      <div className="vid-rows" role="radiogroup" aria-label={t("Quality")}>
        {audioRows.map((r) => {
          const selected = choice?.id === r.choice.id;
          return (
            <button
              key={r.choice.id}
              type="button"
              role="radio"
              aria-checked={selected}
              className={`vid-row${selected ? " is-selected" : ""}${r.note ? " is-disabled" : ""}`}
              disabled={!!r.note}
              onClick={() => {
                haptic("light");
                dispatchVideo({ type: "pick", choice: r.choice });
              }}
            >
              <span className="vid-row__radio" aria-hidden="true" />
              <span className="vid-row__body">
                <span className="vid-row__label">
                  <Icon name={r.kind === "audio" ? "music" : "video"} size={16} aria-hidden="true" />
                  {r.label}
                </span>
                {r.note ? <span className="vid-row__note">{r.note}</span> : null}
              </span>
              {r.size ? <span className="vid-row__size m-tnum">{r.size}</span> : null}
            </button>
          );
        })}
        {audio ? (
          <AudioRows info={info} audio={audio} convertActive={convertActive} convertFormat={convertFormat} choice={choice} />
        ) : null}
      </div>
    </div>
  );
}

/** Whether an audio pick means "convert to the chip's format" rather than the original row. */
function choiceNeedsConvert(picked: VideoChoice, original: VideoChoice): boolean {
  return picked.id !== original.id;
}

/** The two audio rows (0.7): Original, then Convert with its four chips inside the same
 *  sheet. Both are proper radios in the sheet's own group; the chips are a nested pressed-
 *  state button row (each `aria-pressed`), operable and focusable, wrapped — never clipped. */
function AudioRows({
  info,
  audio,
  convertActive,
  convertFormat,
  choice,
}: {
  info: VideoInfo;
  audio: NonNullable<ReturnType<typeof audioTwoRows>>;
  convertActive: boolean;
  convertFormat: ConvertFormat | null;
  choice: VideoChoice | null;
}) {
  const original = audio.originalChoice;
  // The remembered chip when none is in effect yet: the first one that is neither the
  // original save nor an unavailable conversion (Opus → M4A), so the row click always
  // lands somewhere honest.
  const defaultChip = CONVERT_FORMATS.find(
    (f) => !chipIsOriginalFormat(original, f) && chipAvailable(original, f),
  );
  const selectConvert = (fmt: ConvertFormat) => {
    if (!original) return;
    haptic("light");
    dispatchVideo({ type: "pickConvert", fmt });
    if (choice?.id !== original.id) dispatchVideo({ type: "pick", choice: original });
  };
  return (
    <>
      {original ? (
        <button
          type="button"
          role="radio"
          aria-checked={!convertActive && choice?.id === original.id}
          className={`vid-row${!convertActive && choice?.id === original.id ? " is-selected" : ""}`}
          onClick={() => {
            haptic("light");
            if (original) dispatchVideo({ type: "pick", choice: original });
          }}
        >
          <span className="vid-row__radio" aria-hidden="true" />
          <span className="vid-row__body">
            <span className="vid-row__label">
              <Icon name="music" size={16} aria-hidden="true" />
              {audio.original.label}
            </span>
            <span className="vid-row__note">{t("Saved as the site has it, no conversion")}</span>
          </span>
          {audio.original.size ? <span className="vid-row__size m-tnum">{audio.original.size}</span> : null}
        </button>
      ) : null}
      {/* The Convert row is a plain element with the radio semantics (the chips are real
          buttons inside it — a button inside a button is invalid HTML and assistive tech
          flattens the inner one). Clicking the row selects the remembered chip. */}
      <div
        role="radio"
        aria-checked={convertActive}
        tabIndex={0}
        className={`vid-row${convertActive ? " is-selected" : ""}`}
        onClick={() => selectConvert(defaultChip ?? "mp3")}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            selectConvert(defaultChip ?? "mp3");
          }
        }}
      >
        <span className="vid-row__radio" aria-hidden="true" />
        <span className="vid-row__body">
          <span className="vid-row__label">
            <Icon name="music" size={16} aria-hidden="true" />
            {t("Audio · Convert")}
          </span>
          <span className="vid-chips" role="group" aria-label={t("Audio · Convert")}>
            {CONVERT_FORMATS.map((f) => {
              const isOrig = chipIsOriginalFormat(original, f);
              const available = chipAvailable(original, f);
              const size = chipEstimate(original, f, info.duration);
              const selected = convertActive && convertFormat === f;
              return (
                <button
                  key={f}
                  type="button"
                  className={`m-chip vid-chip${!available ? " is-disabled" : ""}`}
                  aria-pressed={selected}
                  disabled={!available}
                  aria-label={
                    !available
                      ? t("Convert to {fmt} is not possible for this track", { fmt: f.toUpperCase() })
                      : t("Convert chip {fmt}, about {size}", { fmt: f.toUpperCase(), size: size || "" })
                  }
                  onClick={(e) => {
                    e.stopPropagation();
                    if (isOrig) {
                      // The chip IS the original save: select the Original path itself
                      // (no re-encode), never a dead click.
                      haptic("light");
                      if (original) dispatchVideo({ type: "pick", choice: original });
                      return;
                    }
                    selectConvert(f);
                  }}
                >
                  {f.toUpperCase()}
                  {size ? <span className="m-chip__n m-tnum">{size}</span> : null}
                </button>
              );
            })}
          </span>
        </span>
      </div>
      {convertActive ? (
        <p className="m-row__desc vid-flac-note" role="note">
          {t("FLAC keeps every sample the source has but is far bigger; from a compressed source it adds no quality.")}
        </p>
      ) : null}
    </>
  );
}

function Running({ s }: { s: State }) {
  const pct = s.progress == null ? "" : `${Math.round(s.progress * 100)} %`;
  return (
    <div className="vid-run" role="status" aria-live="off">
      <div className="vid-card">
        <Thumb src={s.info?.thumbnail} duration={s.info?.duration} />
        <div className="vid-card__body">
          <h3 className="vid-card__title">{s.info?.title}</h3>
          <CategoryTag category={s.category} />
        </div>
      </div>
      <MobileProgressBar fraction={s.progress} state={s.step === "paused" ? "paused" : "active"} label={t("Video download")} />
      <div className="vid-run__stats m-tnum">
        <span>{pct}</span>
        <span>
          {s.speed > 0
            ? `${formatSpeed(s.speed)}${s.eta > 0 ? ` · ${formatClock(s.eta)} ${t("left")}` : ""}`
            : s.step === "merging"
              ? t("Finishing up")
              : ""}
        </span>
        <span>{s.total ? `${formatBytes(s.received)} / ${formatBytes(s.total)}` : s.received ? formatBytes(s.received) : ""}</span>
      </div>
      <p className="vid-run__detail" role="status" aria-live="polite">
        {s.detail && s.step !== "paused" ? detailText(s.detail) : ""}
      </p>
    </div>
  );
}

function Done({ s, onOpen }: { s: State; onOpen: () => void }) {
  return (
    <div className="upd-status" role="status">
      <CompletionCheck size={44} />
      <p className="upd-status__title">{t("Saved")}</p>
      <p className="m-row__desc">{s.doneName}</p>
      <CategoryTag category={s.category} />
      <div className="upd-actions">
        <button type="button" className="m-btn m-btn--tonal m-btn--full" onClick={onOpen}>
          <Icon name="open-file" size={18} />
          {t("Open")}
        </button>
      </div>
    </div>
  );
}

function Failed({ s }: { s: State }) {
  const err = s.error;
  if (!err) return null;
  return (
    <div className="upd-error" role="alert">
      <div className="upd-error__body">
        <p className="upd-error__title">{err.message}</p>
        {err.kind !== "offline" ? (
          <p className="upd-error__text">
            {err.kind === "gone" || err.kind === "private" || err.kind === "unsupported"
              ? t("Check the link and try again, or use another one.")
              : err.kind === "no_space"
                ? t("Retry after making room. Your downloads stay as they are.")
                : err.kind === "merge_failed" || err.kind === "instagram_both_failed" || err.kind === "track_incomplete"
                  ? t("Retry asks for the same video again and continues from what it already has.")
                  : t("Try again in a moment. If it keeps failing, try another link or another network.")}
          </p>
        ) : null}
      </div>
    </div>
  );
}
