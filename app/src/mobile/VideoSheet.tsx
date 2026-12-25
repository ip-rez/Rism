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
import { formatClock } from "../lib/format";
import { readClipboardText } from "../lib/win";
import { BottomSheet } from "./BottomSheet";
import { suggestClipboardLink } from "./clipboardPolicy";
import { MobileProgressBar, CompletionCheck, FileNameLabel } from "./MobilePrimitives";
import { haptic } from "./haptics";
import { openDownloadedFile } from "./openFile";
import {
  ANDROID_LIMITS,
  aggregateRun,
  CONVERT_FORMATS,
  audioTwoRows,
  audioSelection,
  chipAvailable,
  chipEstimate,
  chipIsOriginalFormat,
  detailPercent,
  dispatchVideo,
  findDuplicate,
  formatNote,
  inFlight,
  isMenu,
  planOptions,
  qualityRows,
  PREPARING_TIMEOUT_MS,
  runFigures,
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
    case "converting":
      return t("Converting");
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
  const [draft, setDraft] = useState("");
  const inputRef = useRef<HTMLInputElement | null>(null);
  const [clipSuggestion, setClipSuggestion] = useState<string | null>(null);
  const clipSeq = useRef(0);

  // 0.8 (bug 3): the chip is armed in ONE place — the user's tap. 0.7 re-seeded it from
  // Settings › Audio format on every render (the setting's default is "m4a") and wrote it
  // back on every change, so the chip fought the row the user picked: Original was selected
  // and the button read "Download MP3" (or M4A), and the engine was asked to convert. The
  // remembered format still names the chip a tap starts from; nothing rides on its own.

  // 0.8 (review of bug 6): the ONE place a page's read is cancelled. Cancelling anywhere
  // else (an effect cleanup that also runs on a mere step change) killed the background
  // poll that brings the whole answer — the only way out of "preparing".
  const leavePage = (url: string | null | undefined) => {
    const leaving = url ?? useVideo.getState().url;
    if (leaving) void api.cancelPageRead(leaving).catch(() => {});
  };

  // A link handed over by Add URL (the core recognised a video page): read it at once.
  useEffect(() => {
    if (!open) return;
    if (initialUrl) {
      setDraft(initialUrl);
      dispatchVideo({ type: "detect", url: initialUrl });
    } else {
      setDraft("");
      leavePage(useVideo.getState().url);
      dispatchVideo({ type: "reset" });
      // 0.8 (bug 12): with the clipboard setting on, its link is offered (a tap reads it);
      // never read or pasted by itself.
      const seq = clipSeq.current + 1;
      clipSeq.current = seq;
      void suggestClipboardLink(readClipboardText).then((link) => {
        if (link && clipSeq.current === seq) setClipSuggestion(link);
        else if (clipSeq.current === seq) setClipSuggestion(null);
      });
    }
    return () => {
      clipSeq.current += 1;
      // Closed: the read of the page that was on screen is cancelled (the state itself is
      // kept, so a download in flight goes on — the home screen shows it).
      if (!inFlight(useVideo.getState().step)) {
        leavePage(null);
      }
    };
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
      // 0.8 (review of bug 6): NOT here. This cleanup also runs when the step merely moves
      // on (detecting → preparing when the quick menu lands), and cancelling there killed
      // the core's background poll — the only thing that ever brings `PageResolved`, the
      // one way out of "preparing". The read is cancelled where the page is really left:
      // `leavePage` (close, another link, the sheet reset).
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
    // 0.8 (bug 4): one reading of the items and their live progress (the size is on the
    // progress for a video item) — the same numbers the card shows.
    const agg = aggregateRun(
      list.map((i) => i.id),
      Object.fromEntries(list.map((i) => [i.id, i])),
      progress,
    );
    dispatchVideo({
      type: "progress",
      itemId: list[0].id,
      received: agg.received,
      total: agg.total,
      speed: agg.speed,
      eta: agg.eta,
    });
  }, [s.itemIds, items, progress, s.step]);

  // 0.8 (bug 6): "Getting the video ready…" does not stay for ever. The whole answer behind
  // a quick menu has a ceiling (the core polls up to a minute, then stops quietly); when it
  // passes, the sheet says the page took too long and offers Retry — instead of an enabled
  // Download beside a message that never goes. The timer ends with the state it was set for.
  useEffect(() => {
    if (s.step !== "preparing") return;
    const timer = window.setTimeout(() => dispatchVideo({ type: "preparing_expired" }), PREPARING_TIMEOUT_MS);
    return () => window.clearTimeout(timer);
  }, [s.step, s.url]);

  const detectFor = (raw: string) => {
    const url = raw.trim();
    if (!url) return;
    // Another link than the one on screen: the old page's read is cancelled.
    if (url !== useVideo.getState().url) leavePage(useVideo.getState().url);
    haptic("light");
    if (!/^https?:\/\/\S+$/i.test(url)) {
      // Not a link at all: said at once, before any network.
      dispatchVideo({ type: "detect", url });
      dispatchVideo({ type: "failed", raw: "is not a valid url", offline: false });
      return;
    }
    dispatchVideo({ type: "detect", url });
  };
  const detect = () => detectFor(draft);

  const start = async (again = false) => {
    // 0.8: the same gate as the button (canStart) — the reducer refuses it too; this only
    // keeps the haptic from firing for a download that will not start.
    if (!s.choice || !s.url || !s.canStart) return;
    haptic("light");
    // 1.0 (bug 6): a page already in the list asks first. The reducer keeps the sheet on
    // its quality step with the earlier download named; "Download again" starts it for real.
    if (!again) {
      const earlier = findDuplicate(useApp.getState().items, s.url);
      dispatchVideo({ type: "start", duplicateOf: earlier?.id ?? null });
      if (useVideo.getState().step !== "starting") return;
    } else {
      dispatchVideo({ type: "startAgain" });
    }
    try {
      // 0.8 (bug 3): the plan reads the same selection the button names (`audioSelection`):
      // Audio · Convert sends its chip as the OutputOptions override; Audio · Original and
      // every video quality send none (the track is saved as it is).
      const options = planOptions(s, s.info);
      const startedByCore = await api.confirmVideo({
        captureId: "",
        pageUrl: s.url,
        choice: s.choice,
        options,
        entries: [],
        mode: { type: "now" },
      });
      // 1.0: the core answers with the items it started, by their real ids. (0.9 got a count
      // and guessed "the newest with this page link" — with a second download of the same
      // link the sheet followed the OLD item: a "Saved" sheet for the previous file, or one
      // stuck at 0 % while the card counted.) An item the store does not have yet is put in
      // (so the sheet's first reading is never empty); one the store already has is left as
      // it is — a newer event for it may already be in.
      const known = useApp.getState().items;
      const missing = startedByCore.filter((it) => !known[it.id]);
      if (missing.length > 0) {
        const merged = { ...known };
        for (const it of missing) merged[it.id] = it;
        useApp.setState({ items: merged });
      }
      const mine = startedByCore.map((i) => i.id);
      dispatchVideo({ type: "started", itemId: mine[0] ?? "", itemIdList: mine });
    } catch (e) {
      dispatchVideo({ type: "failed", raw: String(e), offline: !navigator.onLine });
    }
  };

  const act = {
    start: () => void start(),
    startAgain: () => void start(true),
    pause: () => void api.pauseItems(s.itemIds).catch(() => undefined),
    resume: () => void api.startItems(s.itemIds).catch(() => undefined),
    remove: () =>
      void api.pauseItems(s.itemIds).catch(() => undefined).then(() =>
        api.deleteItems(s.itemIds, false, false).catch(() => undefined),
      ),
  };

  const close = () => {
    // A download in flight goes on; the home screen shows it. Everything else is dropped.
    if (!inFlight(s.step)) {
      leavePage(s.url);
      dispatchVideo({ type: "cancel" });
    }
    onClose();
  };

  return (
    <BottomSheet
      open={open}
      title={videoTitle(s.step)}
      onClose={close}
      // Retry reads the page anew: the read left over from before (a menu that never became
      // the whole answer) is cancelled first, or the core would hand the same menu back.
      footer={<Actions s={s} act={act} onRetry={() => s.url && (leavePage(s.url), dispatchVideo({ type: "detect", url: s.url }))} onDetect={detect} draft={draft} />}
    >
      {s.duplicateOf ? <AlreadyDownloaded id={s.duplicateOf} onAgain={act.startAgain} /> : null}
      {s.step === "idle" ? (
        <UrlForm
          draft={draft}
          setDraft={setDraft}
          onGo={detect}
          inputRef={inputRef}
          clipSuggestion={clipSuggestion}
          onTakeClip={(link) => {
            haptic("light");
            setClipSuggestion(null);
            setDraft(link);
            detectFor(link);
          }}
        />
      ) : null}
      {s.step === "detecting" ? <Detecting url={s.url} /> : null}
      {s.step === "ready" && s.info ? <PickQuality info={s.info} choice={s.choice} /> : null}
      {s.step === "preparing" && s.info ? <PickQuality info={s.info} choice={s.choice} preparing /> : null}
      {inFlight(s.step) && s.step !== "starting" ? <Running s={s} /> : null}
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
  // 1.0: the converter's own stage is named as what it is — the 0.9 phone never saw a
  // "Converting" word, only "Finishing up".
  if (detailPercent(detail) != null) return t("Converting");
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
  act: { start: () => void; startAgain: () => void; pause: () => void; resume: () => void; remove: () => void };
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
          {/* 0.8 (bug 6): the button is enabled exactly when the download can start (the whole
              answer is here) — the same fact the "getting ready" message is read from. */}
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={s.duplicateOf ? act.startAgain : act.start} disabled={!s.canStart || !s.choice}>
            <Icon name="download" size={18} />
            {/* 0.8 (bug 3): the button names what the sheet will download, from the one
                selection: Audio · Convert names its chip ("Download MP3"); Audio · Original
                and every video quality say "Download". 1.0 (bug 9): the label lives in a box
                as wide as its longest text, so a chip change re-flows nothing. */}
            <span className="vid-dl-label">{(() => {
              if (s.duplicateOf) return t("Download again");
              const sel = audioSelection(s, s.info);
              return sel.buttonFormat ? t("Download {fmt}", { fmt: sel.buttonFormat.toUpperCase() }) : t("Download");
            })()}</span>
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
    case "converting":
      return (
        <div className="upd-actions">
          {/* A conversion cannot be paused where it stands (the encoder writes one file):
              Cancel is the honest control; the download bytes are kept for a retry. */}
          <button type="button" className="m-btn m-btn--tonal m-btn--full" onClick={act.pause} disabled={s.step !== "downloading"}>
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

function UrlForm({
  draft,
  setDraft,
  onGo,
  inputRef,
  clipSuggestion,
  onTakeClip,
}: {
  draft: string;
  setDraft: (v: string) => void;
  onGo: () => void;
  inputRef: React.RefObject<HTMLInputElement | null>;
  /** 0.8 (bug 12): the clipboard's link, offered only while the setting is on. */
  clipSuggestion?: string | null;
  onTakeClip?: (link: string) => void;
}) {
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
      {clipSuggestion && !draft.trim() ? (
        <button
          type="button"
          className="m-chip m-clip-suggest"
          onClick={() => onTakeClip?.(clipSuggestion)}
        >
          <Icon name="clipboard" size={14} aria-hidden="true" />
          <span className="m-truncate">{clipSuggestion}</span>
        </button>
      ) : null}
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

/** 0.8 (bug 14): the thumbnail on a fixed-size box, so nothing moves while it loads. The
 *  placeholder is there from the first frame and the picture fades in OVER it when it has
 *  really decoded (`onLoad`) — never a blank box that pops, never a layout shift. */
function Thumb({ src, duration }: { src?: string | null; duration?: number | null }) {
  const [failed, setFailed] = useState(false);
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    setFailed(false);
    setLoaded(false);
  }, [src]);
  return (
    <div className="vid-thumb">
      {/* The placeholder stays under the picture: it is what shows while the picture loads. */}
      <span className="vid-thumb__ph" aria-hidden="true">
        <Icon name="video" size={26} />
      </span>
      {src && !failed ? (
        <img
          src={src}
          alt=""
          decoding="async"
          className={loaded ? "is-loaded" : undefined}
          onLoad={() => setLoaded(true)}
          onError={() => setFailed(true)}
        />
      ) : null}
      {duration ? <span className="vid-thumb__dur m-tnum">{formatClock(duration)}</span> : null}
    </div>
  );
}

/** How long "Reading the link…" may stay before it says what is really happening: the
 *  reader's own ceiling for one ask (12 s). After it, the read is asked once more (0.8, bug 5)
 *  and the page is being got ready — said in those words, not left as "reading". */
export const READING_SLOW_MS = 12_000;

function Detecting({ url }: { url: string }) {
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    setSlow(false);
    const timer = window.setTimeout(() => setSlow(true), READING_SLOW_MS);
    return () => window.clearTimeout(timer);
  }, [url]);
  return (
    <div className="vid-detect" role="status" aria-live="polite">
      <div className="vid-card" aria-hidden="true">
        <span className="vid-thumb m-skeleton" />
        <div className="vid-card__body">
          <span className="m-skeleton vid-skel vid-skel--l1" />
          <span className="m-skeleton vid-skel vid-skel--l2" />
        </div>
      </div>
      {/* One line, one height: the words change, nothing moves. */}
      <p className="vid-detect__text">
        {slow ? (
          <span className="vid-detect__slow">
            <span className="vid-preparing__dot" aria-hidden="true" />
            <span>{t("Getting the video ready…")}</span>
          </span>
        ) : (
          t("Reading the link…")
        )}
      </p>
      <p className="m-row__desc vid-detect__url">{url}</p>
    </div>
  );
}

function PickQuality({ info, choice, preparing }: { info: VideoInfo; choice: VideoChoice | null; preparing?: boolean }) {
  const rows = qualityRows(info, true);
  const usable = rows.filter((r) => !r.note);
  const convertFormat = useVideo((s) => s.convertFormat);
  // The chip a tap on the Convert row starts from: read reactively (Settings can change
  // while the sheet is open).
  const audioFormat = useApp((st) => st.settings?.video.audioFormat);
  // 0.7: the sheet carries exactly TWO audio choices — Audio · Original (the track as the
  // page has it) and Audio · Convert (its chips live inside this same sheet). The engine's
  // four audio rows are folded away here.
  const audio = audioTwoRows(info, true);
  const audioRows = rows.filter((r) => r.kind !== "audio");
  // 0.8 (bug 3): the Convert row is selected exactly when the one selection says "convert"
  // (`audioSelection`) — never "the pick is not the original row's id", which is false the
  // moment a chip is tapped (a chip selects the original's track to convert).
  const convertActive = audioSelection({ choice, convertFormat }, info).mode === "convert";
  return (
    <div className="vid-pick">
      <div className="vid-card">
        <Thumb key={info.thumbnail ?? "none"} src={info.thumbnail} duration={info.duration} />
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
          // 0.8 (bug 13): a file over the safe cap says so on its row, before it can be taken.
          const large = ANDROID_LIMITS.large(r.choice);
          return (
            <button
              key={r.choice.id}
              type="button"
              role="radio"
              aria-checked={selected}
              className={`vid-row${selected ? " is-selected" : ""}${r.note ? " is-disabled" : ""}${large ? " is-large" : ""}`}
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
              {r.size ? (
                <span className="vid-row__size m-tnum">
                  {large ? (
                    <span className="vid-row__warn" role="img" aria-label={t("Large file")}>
                      <Icon name="warning" size={13} aria-hidden="true" />
                    </span>
                  ) : null}
                  {r.size}
                </span>
              ) : null}
            </button>
          );
        })}
        {audio ? (
          <AudioRows
            info={info}
            audio={audio}
            convertActive={convertActive}
            convertFormat={convertFormat}
            choice={choice}
            remembered={storedConvertFormat(audioFormat) ?? "mp3"}
          />
        ) : null}
      </div>
    </div>
  );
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
  remembered,
}: {
  info: VideoInfo;
  audio: NonNullable<ReturnType<typeof audioTwoRows>>;
  convertActive: boolean;
  convertFormat: ConvertFormat | null;
  choice: VideoChoice | null;
  /** The chip a tap on the Convert row starts from (the format remembered in Settings). */
  remembered: ConvertFormat;
}) {
  const original = audio.originalChoice;
  // The remembered chip, when it can be had for this track (never an unavailable conversion,
  // Opus → M4A); else the first one that is a real conversion, so the row click always lands
  // somewhere honest.
  const defaultChip =
    chipAvailable(original, remembered) ? remembered : CONVERT_FORMATS.find((f) => chipAvailable(original, f)) ?? "mp3";
  // 0.8 (bug 3): the Original row is selected exactly when sound is the pick and no chip is
  // armed; the Convert row when a chip is. One rule, read by both rows.
  const originalActive = choice?.kind === "audio" && !convertActive;
  const selectConvert = (fmt: ConvertFormat) => {
    if (!original) return;
    haptic("light");
    dispatchVideo({ type: "pickConvert", fmt });
  };
  return (
    <>
      {original ? (
        <button
          type="button"
          role="radio"
          aria-checked={originalActive}
          className={`vid-row${originalActive ? " is-selected" : ""}`}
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
                  className={`m-chip vid-chip${!available ? " is-disabled" : ""}${selected ? " is-pressed" : ""}`}
                  aria-pressed={selected}
                  disabled={!available}
                  aria-label={
                    !available
                      ? t("Convert to {fmt} is not possible for this track", { fmt: f.toUpperCase() })
                      : isOrig
                        ? t("{fmt} is the source's own format: the same file, no conversion", { fmt: f.toUpperCase() })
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
                  {isOrig ? (
                    <span className="m-chip__n vid-chip__same">{t("no conversion")}</span>
                  ) : size ? <span className="m-chip__n m-tnum">{size}</span> : null}
                </button>
              );
            })}
          </span>
          {/* 1.0 (bug 8): the note lives INSIDE the Convert row, right under its chips, for
              the selected chip alone — it used to sit after every row, where the fixed footer
              cut it in half, and showed the FLAC text while MP3 was the pick. */}
          {convertActive ? (
            <p className="m-row__desc vid-fmt-note" role="note">
              {formatNote(convertFormat, original)}
            </p>
          ) : null}
        </span>
      </div>
    </>
  );
}

function Running({ s }: { s: State }) {
  // 1.0 (bug 2): the sheet's figures are the card's own — one reading of the run.
  const fig = runFigures(s);
  const converting = s.step === "converting";
  return (
    <div className="vid-run" role="status" aria-live="off">
      <div className="vid-card">
        <Thumb key={s.info?.thumbnail ?? "none"} src={s.info?.thumbnail} duration={s.info?.duration} />
        <div className="vid-card__body">
          <h3 className="vid-card__title" dir="auto">{s.info?.title}</h3>
          <CategoryTag category={s.category} />
        </div>
      </div>
      <MobileProgressBar fraction={s.progress} state={s.step === "paused" ? "paused" : "active"} label={t("Video download")} />
      <div className="vid-run__stats m-tnum">
        <span>{fig.pct}</span>
        {/* Said once: while converting, the converter's own line below names the stage. */}
        <span>{fig.speed ? `${fig.speed}${fig.eta ? ` · ${fig.eta}` : ""}` : s.step === "merging" ? t("Finishing up") : ""}</span>
        <span>{fig.bytes}</span>
      </div>
      {converting ? (
        <>
          <MobileProgressBar fraction={s.convertProgress} state="active" label={t("Converting")} />
          <div className="vid-run__convert m-tnum">
            <span>{t("Converting to {fmt}", { fmt: (s.convertFormat ?? "").toUpperCase() })}</span>
            <span>{s.convertProgress == null ? "" : `${Math.round(s.convertProgress * 100)} %`}</span>
          </div>
        </>
      ) : null}
      <p className="vid-run__detail" role="status" aria-live="polite">
        {s.detail && s.step !== "paused" && !converting ? detailText(s.detail) : ""}
      </p>
    </div>
  );
}

function Done({ s, onOpen }: { s: State; onOpen: () => void }) {
  return (
    <div className="upd-status" role="status">
      <CompletionCheck size={44} />
      <p className="upd-status__title">{t("Saved")}</p>
      {/* 1.0 (bug 10): the file's name takes its own direction — a Persian title, an emoji
          and ".m4a" keep their order. */}
      <p className="m-row__desc upd-status__name" dir="auto">{s.doneName ? <FileNameLabel name={s.doneName} /> : ""}</p>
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

/** 1.0 (bug 6): this page is already in the list — said before a second copy is taken, with
 *  the earlier download's own state and a way forward (open it, resume it, or take a second
 *  copy on purpose). The same card Add URL shows for a file. */
function AlreadyDownloaded({ id, onAgain }: { id: string; onAgain: () => void }) {
  const existing = useApp((st) => st.items[id]);
  if (!existing) return null;
  const done = existing.status === "completed";
  return (
    <div className="m-dup-card" role="alert">
      <div className="m-dup-card__head">
        <span className="m-dup-card__icon"><Icon name="warning" size={18} /></span>
        <div className="m-dup-card__info">
          <div className="m-dup-card__title">{t("Already in your downloads")}</div>
          <div className="m-dup-card__meta m-truncate">{existing.fileName}</div>
        </div>
      </div>
      <div className="m-dup-card__actions">
        <button
          type="button"
          className="m-btn m-btn--sm"
          style={{ flex: 1 }}
          onClick={() => void (done ? openDownloadedFile(existing) : api.startItems([id]).catch(() => undefined))}
        >
          <Icon name={done ? "open-file" : "play"} size={16} />
          <span>{done ? t("Open") : t("Resume")}</span>
        </button>
        <button type="button" className="m-btn m-btn--sm m-btn--primary" style={{ flex: 1 }} onClick={onAgain}>
          <Icon name="download" size={16} />
          <span>{t("Download again")}</span>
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
