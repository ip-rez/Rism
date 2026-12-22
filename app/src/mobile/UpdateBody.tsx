// The update sheet: one surface for every state of getting a new version. The chrome stays
// quiet; the one thing that carries the colour is the version change, which is what the
// user came for. Every state has a way forward: nothing here is a dead end.
import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Icon } from "../design/icons";
import { t } from "../lib/i18n";
import type { UpdateInfo } from "../lib/api";
import { formatBytes, formatDate } from "../lib/format";
import { MobileProgressBar, CompletionCheck } from "./MobilePrimitives";

/** Where the APKs live, the repository the updater itself downloads from. */
export const RELEASES_URL = "https://github.com/ip-rez/Rism/releases";

/** The states the sheet draws; everything else is the caller's. */
export type UpdaterView =
  | { step: "checking" }
  | { step: "up_to_date"; current: string }
  | { step: "available"; info: UpdateInfo }
  | { step: "downloading" | "verifying"; received: number; total: number; progress: number | null; verifying: boolean }
  | { step: "ready"; note?: string | null }
  | { step: "installing" }
  | { step: "awaiting" }
  | { step: "error"; message: string; canRetry: boolean };

/** Which step of the rail a state is on (0 = download, 1 = verify, 2 = install), or nothing
 *  when there is no position to show (checking, up to date, an error). The steps before it
 *  are done; the current one is not. */
function railOf(step: UpdaterView["step"]): { current: number } | null {
  switch (step) {
    case "available":
    case "downloading":
      return { current: 0 };
    case "verifying":
      return { current: 1 };
    case "ready":
    case "installing":
    case "awaiting":
      return { current: 2 };
    default:
      return null;
  }
}

/** An error from the updater in words: what went wrong, and what to do. */
export function humanizeError(err: string | null): string {
  const e = err ?? "";
  if (/no connection|timed out|dns|connect/i.test(e)) return t("You seem to be offline. Check your connection and try again.");
  if (/rate limited|429|403/i.test(e)) return t("GitHub is limiting requests right now. Try again in a little while.");
  if (/incomplete|stopped|checksum/i.test(e)) return t("The download didn't arrive complete. It was not installed; try again.");
  if (/signature_mismatch|other_app|not_an_apk|apk_refused|no_signature/i.test(e)) {
    return t("The downloaded file is not a genuine Rism build, so it was not installed. Download it again, or get it from the releases page.");
  }
  if (/not one Rism downloads from|unexpected address/i.test(e)) return t("The update came from an unexpected address and was refused.");
  if (/needs_install_permission/i.test(e)) return t("Allow Rism to install apps, then tap Install again.");
  if (/no_app/i.test(e)) return t("Android has no app that can install this update. Get the APK from the releases page.");
  if (/not_found/i.test(e)) return t("The downloaded update is gone. Download it again.");
  return e.replace(/^check_failed:|^download_failed:/, "") || t("Something went wrong.");
}

/** Why the sheet is back on "ready", in words (`installNote` of the store). */
export function installNoteText(note: string | null | undefined): string | null {
  switch (note) {
    case "cancelled":
      return t("The update wasn't installed. Tap Install to try again.");
    case "timeout":
      return t("The install didn't finish in time. Tap Install to try again.");
    case "needs_permission":
      return t("Allow Rism to install apps, then tap Install again.");
    case "no_app":
    case "not_found":
    case "error":
      return humanizeError(note ?? "");
    default:
      return note ? humanizeError(note) : null;
  }
}

export function UpdateBody({ view }: { view: UpdaterView }) {
  const rail = railOf(view.step);
  return (
    <div className={`upd upd--${view.step}`}>
      {rail ? <StepRail current={rail.current} /> : null}
      {view.step === "checking" ? <Checking /> : null}
      {view.step === "up_to_date" ? (
        <div className="upd-status" role="status">
          <CompletionCheck size={44} />
          <p className="upd-status__title">{t("You're on the latest version")}</p>
          <p className="m-row__desc m-tnum">{view.current}</p>
        </div>
      ) : null}
      {view.step === "available" ? <Available info={view.info} /> : null}
      {view.step === "downloading" || view.step === "verifying" ? (
        <div className="upd-dl" role="status" aria-live="off">
          <p className="upd-dl__label">
            {view.verifying ? (
              <>
                <span className="m-spin upd-status__spin" aria-hidden="true" />
                {t("Verifying…")}
              </>
            ) : (
              t("Downloading…")
            )}
          </p>
          <MobileProgressBar fraction={view.progress} state="active" label={t("Update download")} />
          <div className="upd-dl__stats m-tnum">
            <span>{formatBytes(view.received)}</span>
            <span>{view.progress == null ? "" : `${Math.round(view.progress * 100)} %`}</span>
            <span>{view.total ? t("of {size}", { size: formatBytes(view.total) }) : ""}</span>
          </div>
          <p className="m-row__desc">{t("You can keep using Rism; it continues in the background.")}</p>
        </div>
      ) : null}
      {view.step === "ready" ? (
        <div className="upd-status" role="status">
          <CompletionCheck size={44} />
          <p className="upd-status__title">{t("Ready to install")}</p>
          {view.note ? (
            <p className="upd-note" role="note">
              <Icon name="info" size={16} aria-hidden="true" />
              <span>{installNoteText(view.note)}</span>
            </p>
          ) : (
            <p className="m-row__desc">{t("Verified: it is Rism, signed by Rism. Android will ask you to confirm.")}</p>
          )}
        </div>
      ) : null}
      {view.step === "installing" ? (
        <div className="upd-status" role="status" aria-live="polite">
          <span className="m-spin upd-status__spin" aria-hidden="true" />
          <p>{t("Opening the Android installer…")}</p>
        </div>
      ) : null}
      {view.step === "awaiting" ? (
        <div className="upd-status" role="status" aria-live="polite">
          <span className="upd-wait" aria-hidden="true">
            <Icon name="shield" size={26} />
          </span>
          <p className="upd-status__title">{t("Confirm the install")}</p>
          <p className="m-row__desc">{t("Android is asking you to install Rism. Rism restarts when it's done.")}</p>
        </div>
      ) : null}
      {view.step === "error" ? (
        <div className="upd-error" role="alert">
          <Icon name="warning" size={20} />
          <div className="upd-error__body">
            <p>{view.message}</p>
            <p className="m-row__desc">{t("Retry, or get the APK from the releases page.")}</p>
          </div>
        </div>
      ) : null}
    </div>
  );
}

function Checking() {
  return (
    <div className="upd-status" role="status" aria-live="polite">
      <span className="m-spin upd-status__spin" aria-hidden="true" />
      <p>{t("Checking the latest version on GitHub…")}</p>
    </div>
  );
}

/** Where the update is: Download → Verify → Install. It says the position, nothing more. */
function StepRail({ current }: { current: number }) {
  const steps = ["download", "verify", "install"] as const;
  return (
    <ol className="upd-rail" aria-label={t("Update steps")}>
      {steps.map((id, i) => {
        const state = i < current ? "is-done" : i === current ? "is-current" : "is-todo";
        return (
          <li key={id} className={`upd-rail__step ${state}`} data-step={id} aria-current={i === current ? "step" : undefined}>
            <span className="upd-rail__dot" aria-hidden="true">
              {i < current ? <Icon name="check" size={12} /> : null}
            </span>
            <span className="upd-rail__name">{t(id === "download" ? "Download" : id === "verify" ? "Verify" : "Install")}</span>
          </li>
        );
      })}
    </ol>
  );
}

function Available({ info }: { info: UpdateInfo }) {
  return (
    <>
      <div className="upd__version" aria-label={t("Version {current} to {version}", { current: info.current, version: info.version })}>
        <span className="upd__from m-tnum">{info.current}</span>
        <Icon name="arrow-right" size={18} aria-hidden="true" className="upd__arrow" />
        <span className="upd__to m-tnum">{info.version}</span>
      </div>
      <p className="upd__meta m-tnum">
        {info.size ? <span>{formatBytes(info.size)}</span> : null}
        {info.size && info.publishedAt ? " · " : ""}
        {info.publishedAt ? <span>{formatDate(Date.parse(info.publishedAt) || null)}</span> : null}
      </p>
      <section className="upd__notes" aria-label={t("What's new")}>
        <h3 className="upd__notes-title">{t("What's new")}</h3>
        {info.notes?.trim() ? (
          <div className="upd__notes-body m-selectable">
            <Notes text={info.notes} collapsed />
          </div>
        ) : (
          <p className="m-row__desc upd__notes-empty">{t("No notes for this release.")}</p>
        )}
      </section>
      <p className="m-row__desc upd__trust">
        <Icon name="shield" size={16} aria-hidden="true" />
        {t("Downloaded from github.com/ip-rez/Rism and checked: only Rism, signed by Rism, is installed.")}
      </p>
    </>
  );
}

type Actions = {
  onDownload: () => void;
  onInstall: () => void;
  onCancel: () => void;
  onRetry: () => void;
  onReleases: () => void;
};

/** The buttons of a state. They live in the sheet's fixed footer, under the scrolling body, so
 *  a long release note can never push the one button the user needs out of the sheet. A state
 *  without an action renders nothing here. */
export function UpdateActions({ view, ...handlers }: { view: UpdaterView } & Actions) {
  const { onDownload, onInstall, onCancel, onRetry, onReleases } = handlers;
  let buttons: ReactNode = null;
  switch (view.step) {
    case "available":
      buttons = (
        <>
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={onDownload}>
            <Icon name="download" size={18} />
            {t("Download")}
          </button>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={onCancel}>
            {t("Not now")}
          </button>
        </>
      );
      break;
    case "downloading":
    case "verifying":
      buttons = (
        <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={onCancel} disabled={view.verifying}>
          {t("Cancel")}
        </button>
      );
      break;
    case "ready":
      buttons = (
        <>
          <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={onInstall}>
            <Icon name="shield" size={18} />
            {t("Install")}
          </button>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={onCancel}>
            {t("Later")}
          </button>
        </>
      );
      break;
    case "awaiting":
      buttons = (
        <button type="button" className="m-btn m-btn--tonal m-btn--full" onClick={onCancel}>
          {t("I cancelled it")}
        </button>
      );
      break;
    case "error":
      buttons = (
        <>
          {view.canRetry ? (
            <button type="button" className="m-btn m-btn--primary m-btn--full" onClick={onRetry}>
              <Icon name="retry" size={18} />
              {t("Retry")}
            </button>
          ) : null}
          <button type="button" className="m-btn m-btn--tonal m-btn--full" onClick={onReleases}>
            <Icon name="external" size={18} />
            {t("Open releases page")}
          </button>
        </>
      );
      break;
    default:
      buttons = null;
  }
  return buttons ? <div className="upd-actions">{buttons}</div> : null;
}

// ---- release notes -----------------------------------------------------------------------------

/** A block of release notes: a heading, a paragraph, or a list. */
type Block = { kind: "h" | "p"; text: string } | { kind: "ul"; items: string[] };

const HEADING = /^#{1,6}\s+(.*?)\s*#*\s*$/;
const BULLET = /^[-*+]\s+(.*)$/;
const ORDERED = /^\d+[.)]\s+(.*)$/;

/** GitHub-flavoured markdown, the subset a release note uses: headings, paragraphs, bullet
 *  and numbered lists, bold, italic, inline code, links. Everything else is text. */
export function parseNotes(markdown: string): Block[] {
  const blocks: Block[] = [];
  let paragraph: string[] = [];
  let list: string[] | null = null;
  const flushParagraph = () => {
    if (paragraph.length) blocks.push({ kind: "p", text: paragraph.join(" ") });
    paragraph = [];
  };
  const flushList = () => {
    if (list) blocks.push({ kind: "ul", items: list });
    list = null;
  };
  for (const raw of markdown.split(/\r?\n/)) {
    const line = raw.trimEnd();
    const heading = HEADING.exec(line);
    if (heading) {
      flushParagraph();
      flushList();
      blocks.push({ kind: "h", text: heading[1] });
      continue;
    }
    const bullet = BULLET.exec(line) ?? ORDERED.exec(line);
    if (bullet) {
      flushParagraph();
      (list ??= []).push(bullet[1]);
      continue;
    }
    flushList();
    if (line.trim() === "") flushParagraph();
    else paragraph.push(line.trim());
  }
  flushParagraph();
  flushList();
  return blocks;
}

/** Only http(s) addresses may be links: never `javascript:`, `data:` or another scheme. */
function safeHref(href: string): string | null {
  const trimmed = href.trim();
  if (!/^https?:\/\//i.test(trimmed)) return null;
  return trimmed;
}

/** One inline run: `code`, **bold**, *italic*, [text](https://…) and bare addresses. The output
 *  is React nodes, so the text of the note is never parsed as HTML. */
function Inline({ text }: { text: string }) {
  const out: React.ReactNode[] = [];
  const re = /`([^`]+)`|\*\*([^*]+)\*\*|\*([^*]+)\*|\[([^\]]+)\]\(([^)\s]+)\)|(https?:\/\/[^\s<>()]+)|<([a-z][^>]*?)>/gi;
  let last = 0;
  let m: RegExpExecArray | null;
  let key = 0;
  while ((m = re.exec(text))) {
    if (m.index > last) out.push(text.slice(last, m.index));
    const [whole, code, bold, italic, linkText, linkHref, bare, tag] = m;
    if (code) out.push(<code key={key++}>{code}</code>);
    else if (bold) out.push(<strong key={key++}>{bold}</strong>);
    else if (italic) out.push(<em key={key++}>{italic}</em>);
    else if (linkText) {
      const href = safeHref(linkHref);
      out.push(href ? <a key={key++} href={href} target="_blank" rel="noopener noreferrer">{linkText}</a> : linkText);
    } else if (bare) out.push(<a key={key++} href={safeHref(bare) ?? "#"} target="_blank" rel="noopener noreferrer">{bare}</a>);
    // An HTML tag in the note stays the text it is.
    else if (tag) out.push(whole);
    last = m.index + whole.length;
  }
  if (last < text.length) out.push(text.slice(last));
  return <>{out}</>;
}

/** The release notes, cut to a few lines while collapsed, with a "Show all" that opens the
 *  rest. Static markup (the tests, the first paint) shows them collapsed; the toggle is
 *  offered only once the collapsed box really overflows (measured after layout). */
export function Notes({ text, collapsed = false }: { text: string; collapsed?: boolean }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement | null>(null);
  const [overflows, setOverflows] = useState(false);
  // Only offer the toggle when the clamped text really is cut.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !collapsed) return;
    setOverflows(el.scrollHeight > el.clientHeight + 2);
  }, [collapsed, text]);
  const blocks = parseNotes(text);
  return (
    <>
    <div ref={ref} className={`upd-notes${collapsed && !open ? " upd-notes--clamp" : ""}`}>
      {blocks.map((b, i) => {
        if (b.kind === "h") return <h3 key={i}><Inline text={b.text} /></h3>;
        if (b.kind === "ul")
          return (
            <ul key={i}>
              {b.items.map((item, j) => (
                <li key={j}>
                  <Inline text={item} />
                </li>
              ))}
            </ul>
          );
        return (
          <p key={i}>
            <Inline text={b.text} />
          </p>
        );
      })}
    </div>
    {collapsed && !open && overflows ? (
      <button type="button" className="upd-notes__more" aria-expanded={false} onClick={() => setOpen(true)}>
        {t("Show all")}
      </button>
    ) : null}
    </>
  );
}
