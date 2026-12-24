// The updater's door in Settings: one row that says the version, when it was last checked,
// and — when there is one — the new version, with a mark that asks to be tapped. It reads the
// same state the sheet does, so it is never out of step with it.
import { ltr, t } from "../lib/i18n";
import { Icon } from "../design/icons";
import { formatDate } from "../lib/format";
import { isVerifying, useUpdater } from "./updaterStore";

export function UpdateEntry({ version, onOpen }: { version: string; onOpen: () => void }) {
  const s = useUpdater();
  const checking = s.step === "checking";
  const busy = s.step === "downloading" || s.step === "verifying" || s.step === "paused" || s.step === "installing" || s.step === "awaiting";
  const ready = s.step === "ready" || s.step === "permission";
  const found = s.info && (s.step === "available" || busy || ready);
  const fresh = s.step === "up_to_date";
  const pct = s.progress == null ? null : Math.round(s.progress * 100);

  const status = checking
    ? t("Checking…")
    : isVerifying(s)
      ? t("Verifying…")
      : s.step === "downloading"
        ? t("Downloading {pct} %", { pct: ltr(pct ?? "…") })
        : s.step === "paused"
          ? t("Paused at {pct} %", { pct: ltr(pct ?? 0) })
          : ready || s.step === "installing" || s.step === "awaiting"
            ? t("Ready to install")
            : found
              ? t("Version {version} is available", { version: ltr(s.info?.version ?? "") })
              : fresh
                ? t("You're on the latest version")
                : s.checkedAt
                  ? t("Last checked {when}", { when: ltr(formatDate(s.checkedAt)) })
                  : t("From github.com/ip-rez/Rism, verified before installing");

  return (
    <button
      type="button"
      className={`m-row upd-entry${found ? " has-update" : ""}${checking ? " is-checking" : ""}${s.step === "paused" ? " is-paused" : ""}`}
      onClick={onOpen}
      aria-label={t("App updates")}
    >
      <span className="m-row__icon upd-entry__icon" aria-hidden="true">
        {checking ? <span className="upd-status__spin" /> : <Icon name={found ? "download" : "refresh-url"} size={19} />}
      </span>
      <span className="m-row__body">
        <span className="m-row__title">{t("App updates")}</span>
        <span className="m-row__desc">
          <span className="m-tnum">{t("Version {version}", { version: ltr(version) })}</span>
          {" · "}
          {status}
        </span>
      </span>
      {found ? (
        <span className="upd-entry__badge m-tnum">{ltr(s.info?.version ?? "")}</span>
      ) : null}
      <Icon name="chevron-right" size={18} className="m-row__chev" aria-hidden="true" />
    </button>
  );
}
