// The update sheet: one surface for every state of getting a new version. The chrome stays
// quiet; the one thing that carries the colour is the version change, which is what the
// user came for.
import { useState } from "react";
import { t } from "../lib/i18n";
import type { UpdateInfo } from "../lib/api";
import { formatBytes, formatDate } from "../lib/format";
import { Icon } from "../design/icons";
import { MobileProgressBar, CompletionCheck } from "./MobilePrimitives";

/** Where the APKs live, the repository the updater itself downloads from. */
export const RELEASES_URL = "https://github.com/ip-rez/Rism/releases";

/** The states the sheet draws; everything else is the caller's. */
export type UpdaterView =
  | { step: "checking" }
  | { step: "up_to_date"; current: string }
  | { step: "available"; info: UpdateInfo }
  | { step: "downloading" | "verifying"; received: number; total: number; progress: number | null; verifying: boolean }
  | { step: "ready" }
  | { step: "installing" }
  | { step: "error"; message: string; canRetry: boolean };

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
  return e.replace(/^check_failed:|^download_failed:/, "") || t("Something went wrong.");
}

export function UpdateBody({ view, onDownload, onInstall, onCancel, onRetry, onReleases }: {
  view: UpdaterView;
  onDownload: () => void;
  onInstall: () => void;
  onCancel: () => void;
  onRetry: () => void;
  onReleases: () => void;
}) {
  switch (view.step) {
    case "checking":
      return (
        <div className="upd-status" role="status" aria-live="polite">
          <span className="m-spin upd-status__spin" aria-hidden="true" />
          <p>{t("Checking the latest version on GitHub…")}</p>
        </div>
      );
    case "up_to_date":
      return (
        <div className="upd-status" role="status">
          <CompletionCheck size={44} />
          <p className="upd-status__title">{t("You're on the latest version")}</p>
          <p className="m-row__desc m-tnum">{view.current}</p>
        </div>
      );
    case "available":
      return <Available info={view.info} onDownload={onDownload} onCancel={onCancel} />;
    case "downloading":
    case "verifying":
      return (
        <div className="upd-dl" role="status" aria-live="off">
          {view.verifying ? (
            <p className="upd-dl__label">
              <span className="m-spin upd-status__spin" aria-hidden="true" />
              {t("Verifying…")}
            </p>
          ) : (
            <p className="upd-dl__label">{t("Downloading…")}</p>
          )}
          <MobileProgressBar fraction={view.progress} state="active" label={t("Update download")} />
          <div className="upd-dl__stats m-tnum">
            <span>{formatBytes(view.received)}</span>
            <span>{view.progress == null ? "" : `${Math.round(view.progress * 100)} %`}</span>
            <span>{view.total ? t("of {size}", { size: formatBytes(view.total) }) : ""}</span>
          </div>
          <p className="m-row__desc">{t("You can keep using Rism; it continues in the background.")}</p>
          <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={onCancel} disabled={view.verifying}>
            {t("Cancel")}
          </button>
        </div>
      );
    case "ready":
      return (
        <div className="upd-status" role="status">
          <CompletionCheck size={44} />
          <p className="upd-status__title">{t("Ready to install")}</p>
          <p className="m-row__desc">{t("Verified: it is Rism, signed by Rism. Android will ask you to confirm.")}</p>
          <div className="upd-actions">
            <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={onInstall}>
              <Icon name="shield" size={18} />
              {t("Install")}
            </button>
            <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={onCancel}>
              {t("Later")}
            </button>
          </div>
        </div>
      );
    case "installing":
      return (
        <div className="upd-status" role="status" aria-live="polite">
          <span className="m-spin upd-status__spin" aria-hidden="true" />
          <p>{t("Installing… Rism will restart.")}</p>
        </div>
      );
    case "error":
      return (
        <div className="upd-error" role="alert">
          <Icon name="warning" size={20} />
          <div className="upd-error__body">
            <p>{view.message}</p>
            <p className="m-row__desc">{t("Retry, or get the APK from the releases page.")}</p>
          </div>
          <div className="upd-actions">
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
          </div>
        </div>
      );
  }
}

function Available({ info, onDownload, onCancel }: { info: UpdateInfo; onDownload: () => void; onCancel: () => void }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="upd">
      <div className="upd__version" aria-label={t("Version {current} to {version}", { current: info.current, version: info.version })}>
        <span className="upd__from m-tnum">{info.current}</span>
        <Icon name="arrow-right" size={18} aria-hidden="true" />
        <span className="upd__to m-tnum">{info.version}</span>
      </div>
      <p className="upd__meta m-tnum">
        {info.size ? formatBytes(info.size) : null}
        {info.size && info.publishedAt ? " · " : ""}
        {info.publishedAt ? formatDate(Date.parse(info.publishedAt) || null) : null}
      </p>
      <div className="upd__notes">
        <button
          type="button"
          className="upd__notes-toggle"
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
        >
          <span>{t("What's new")}</span>
          <Icon name={open ? "chevron-up" : "chevron-down"} size={18} aria-hidden="true" />
        </button>
        {open ? (
          <div className="upd__notes-body m-selectable">{info.notes ? <Notes text={info.notes} /> : <p className="m-row__desc">{t("No notes for this release.")}</p>}</div>
        ) : null}
      </div>
      <p className="m-row__desc upd__trust">
        <Icon name="shield" size={16} aria-hidden="true" />
        {t("Downloaded from github.com/ip-rez/Rism and checked: only Rism, signed by Rism, is installed.")}
      </p>
      <div className="upd-actions">
        <button type="button" className="m-btn m-btn--primary m-btn--full m-btn--lg" onClick={onDownload}>
          <Icon name="download" size={18} />
          {t("Download")}
        </button>
        <button type="button" className="m-btn m-btn--ghost m-btn--full" onClick={onCancel}>
          {t("Not now")}
        </button>
      </div>
    </div>
  );
}

/** Release notes as plain text with their line breaks and lists kept: no HTML from GitHub
 * is ever rendered, and no markdown library is needed. */
export function Notes({ text }: { text: string }) {
  const lines = text.split(/\r?\n/);
  return (
    <div className="upd-notes">
      {lines.map((line, i) => {
        const clean = line
          .replace(/^#+\s*/, "")
          .replace(/^[-*]\s+/, "• ")
          .replace(/\*\*(.+?)\*\*/g, "$1")
          .replace(/`([^`]+)`/g, "$1")
          .trim();
        if (!clean) return <div key={i} className="upd-notes__gap" />;
        return (
          <p key={i} className={/^•/.test(clean) ? "upd-notes__item" : undefined}>
            {clean}
          </p>
        );
      })}
    </div>
  );
}
