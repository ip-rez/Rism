import { useEffect } from "react";
import { BrandTile } from "../../components/LogoMark";
import { Icon, type IconName } from "../../design/icons";
import { patchSettings } from "../../lib/actions";
import { api } from "../../lib/api";
import { t, tk } from "../../lib/i18n";
import { openUrl, REPO_URL } from "../../lib/links";
import { openTools } from "../../lib/tools";
import { useApp } from "../../lib/store";
import { useUi } from "../../lib/ui";
import { versionNewer } from "../../lib/version";
import { BrowserConnect, useExtensionStatus } from "../BrowserConnect";

type Change = { since: string; icon: IconName; title: string; body: string; credit?: string; action?: "sounds" | "language" | "appearance" | "model" | "tools" | "statistics" | "automation" };

/**
 * What this version brings (shown once after an update, and from About Rism), then what the
 * version before brought, for people updating from older ones. Titles and bodies are translated
 * where they're shown; `since` is the version that brought it; `credit` is the contributor's handle.
 */
const CHANGES: Change[] = [
  {
    since: "0.7.0-beta.1",
    icon: "music",
    title: tk("Sound in two rows, converted on the phone"),
    body: tk(
      "Sound only is two choices now: the track exactly as the page has it (Audio · Original), or Audio · Convert with MP3, FLAC, Opus and M4A in the same sheet — each with its size before you download, your format remembered, and the conversion really run on your phone. A sound track with the default settings saves cleanly again.",
    ),
  },
  {
    since: "0.6.0-beta.1",
    icon: "video",
    title: tk("A faster quality menu, steadier downloads"),
    body: tk("YouTube links open their quality menu right away, with the sizes filling in while you pick. YouTube downloads go through one steady stream and continue from where they stopped, Instagram downloads fall back on their own when a link fails, sound only is saved as it is (M4A for AAC) in Music, picture and sound always come from the same family so no MKV is forced, and a video is only saved when every part of it arrived whole."),
  },
  {
    since: "0.5.0-beta.1",
    icon: "shield",
    title: tk("The updater, rebuilt"),
    body: tk("Updating Rism is a clear journey now: the installer opens, every failure says what went wrong and what to do, a cut download continues from where it stopped, and it can be paused. YouTube and Instagram are read by Rism's own resolver from the first tap — no sign-in, no account."),
  },
  {
    since: "0.4.0-beta.1",
    icon: "video",
    title: tk("YouTube and Instagram without signing in"),
    body: tk("Paste the link and it downloads: Rism's own resolver reads pages a phone can't, the video and its sound come as one finished file in Video, and sound only lands in Music. Nothing to enter, nothing to set up."),
  },
  {
    since: "0.1.0-beta.1",
    icon: "download",
    title: tk("The first Rism beta"),
    body: tk("Rism's own line starts here: in-app updates, torrent and magnet links, HLS streams saved as one playable file with subtitles inside, and 32 connections per download."),
  },
  {
    since: "1.3.4",
    icon: "torrent",
    title: tk("Choose the files again"),
    body: tk("A torrent's menu has Choose files… to change what it downloads."),
    credit: "limburatorul",
  },
  {
    since: "1.3.4",
    icon: "download",
    title: tk("Second button in download windows"),
    body: tk("Download later, pick a queue, or always one queue: Settings › General."),
    credit: "mmchokor",
  },
  {
    since: "1.3.4",
    icon: "proxy",
    title: tk("Torrents through the proxy"),
    body: tk("A SOCKS5 proxy can carry the torrents too."),
  },
  {
    since: "1.3.4",
    icon: "globe",
    title: tk("Bangla"),
    body: tk("Rism speaks Bangla."),
    credit: "abid112",
    action: "language",
  },
  // 1.3.3
  {
    since: "1.3.3",
    icon: "music",
    title: tk("Audio in more formats"),
    body: tk("Audio only in the video window saves MP3, M4A, Opus or FLAC."),
  },
  {
    since: "1.3.3",
    icon: "torrent",
    title: tk("Faster torrents"),
    body: tk("Peers can now connect to Rism too, and a torrent that stands still starts again by itself."),
    credit: "MrBlizo",
  },
  {
    since: "1.3.3",
    icon: "sidebar",
    title: tk("Sidebar sections"),
    body: tk("Queues, Tools and Grabber can be hidden from the sidebar."),
    credit: "Abosmra",
    action: "appearance",
  },
  {
    since: "1.3.3",
    icon: "monitor",
    title: tk("System title bar"),
    body: tk("Rism's windows can have the system's own title bar and frame."),
    credit: "limburatorul",
    action: "appearance",
  },
  {
    since: "1.3.3",
    icon: "lock",
    title: tk("Browser sign-in"),
    body: tk("Choose the sites whose browser sign-in Rism may use for downloads."),
    credit: "limburatorul",
  },
  {
    since: "1.3.3",
    icon: "globe",
    title: tk("Persian"),
    body: tk("Rism speaks Persian."),
    credit: "EbiDevSharp",
    action: "language",
  },
];

/** An update from `seen` brings something listed here (a release of fixes alone opens nothing). */
export function bringsNews(seen: string): boolean {
  return CHANGES.some((c) => versionNewer(c.since, seen));
}

/** Where every version's changes are listed. */
const RELEASES_URL = `${REPO_URL}/releases`;

/**
 * "What's new" after an update: the browser extension from the Chrome Web Store first (one
 * click, updates itself; replaces one added by hand), then what else changed.
 */
export function WhatsNewSheet() {
  const version = useApp((s) => s.version);
  const { status, connected } = useExtensionStatus();
  const fromStore = connected && status?.extensionInstallType === "normal";
  return (
    <div className="whatsnew">
      <header className="whatsnew__head">
        <BrandTile size={52} />
        <div>
          <h2>{t("Rism {version} is here", { version })}</h2>
          <p className="text-secondary">{t("Audio in more formats, faster torrents, a system title bar and Persian.")}</p>
        </div>
      </header>

      <section className="whatsnew__store card">
        <div className="whatsnew__storehead">
          <Icon name="puzzle" size={18} className="text-accent" />
          <div>
            <b>{t("Add Rism to your browser in one click")}</b>
            <div className="t-small text-secondary">
              {t("From the Chrome Web Store, for Chrome, Edge, Brave, Opera, Vivaldi and Helium. It updates by itself, so there's nothing to reload after a Rism update.")}
            </div>
          </div>
        </div>
        {fromStore ? (
          <div className="bstatus bstatus--ok" role="status">
            <span className="bstatus__icon">
              <Icon name="check" size={16} strokeWidth={2.4} />
            </span>
            <div>
              <b>{t("You're all set.")}</b> {t("Your browser runs Rism from the Chrome Web Store.")}
            </div>
          </div>
        ) : (
          <BrowserConnect status={status} connected={connected} />
        )}
      </section>

      <ChangeList changes={CHANGES} />
      <p className="whatsnew__older t-small text-secondary">
        {t("Every change, version by version:")}{" "}
        <button type="button" className="linkbtn" onClick={() => void openUrl(RELEASES_URL)}>
          {t("Release notes")}
        </button>
      </p>
      <p className="whatsnew__star t-small text-secondary">
        <Icon name="star" size={14} className="text-accent" />
        <span>
          {t("Enjoying Rism? A star on GitHub helps more people find it.")}{" "}
          <button type="button" className="linkbtn" onClick={() => void openUrl(REPO_URL)}>
            {t("Star on GitHub")}
          </button>
        </span>
      </p>
    </div>
  );
}

function ChangeList({ changes }: { changes: Change[] }) {
  const openSheet = useUi((s) => s.openSheet);
  return (
    <ul className="whatsnew__list">
      {changes.map((c) => (
        <li key={c.title}>
          <span className="whatsnew__icon">
            <Icon name={c.icon} size={16} />
          </span>
          <div>
            <b>{t(c.title)}</b>
            <div className="t-small text-secondary">
              {t(c.body)}
              {c.credit && ` ${t("Thanks to {name}!", { name: c.credit })}`}{" "}
              {c.action === "sounds" && (
                <button type="button" className="linkbtn" onClick={() => openSheet({ kind: "settings", section: "sounds" })}>
                  {t("Try them")}
                </button>
              )}
              {c.action === "appearance" && (
                <button type="button" className="linkbtn" onClick={() => openSheet({ kind: "settings", section: "appearance" })}>
                  {t("Try it")}
                </button>
              )}
              {c.action === "automation" && (
                <button type="button" className="linkbtn" onClick={() => openSheet({ kind: "settings", section: "automation" })}>
                  {t("Set it up")}
                </button>
              )}
              {c.action === "statistics" && (
                <button type="button" className="linkbtn" onClick={() => openSheet({ kind: "settings", section: "statistics" })}>
                  {t("Take a look")}
                </button>
              )}
              {c.action === "model" && (
                <button type="button" className="linkbtn" onClick={() => void api.openWindow("model")}>
                  {t("Try it")}
                </button>
              )}
              {c.action === "tools" && (
                <button type="button" className="linkbtn" onClick={() => openTools({ tab: "convert", paths: [] })}>
                  {t("Try it")}
                </button>
              )}
              {c.action === "language" && (
                <button type="button" className="linkbtn" onClick={() => openSheet({ kind: "settings", section: "general" })}>
                  {t("Choose a language")}
                </button>
              )}
            </div>
          </div>
        </li>
      ))}
    </ul>
  );
}

/**
 * Opens "What's new" once after Rism was updated, when the main window is on screen (not while
 * it starts hidden in the tray). A fresh install shows the onboarding instead and only records
 * the version.
 */
export function useWhatsNew() {
  const version = useApp((s) => s.version);
  const seen = useApp((s) => s.settings?.lastSeenVersion);
  const onboarded = useApp((s) => s.settings?.onboardingDone);
  useEffect(() => {
    if (!version || seen === undefined || onboarded === undefined || seen === version) return;
    if (!onboarded || (seen && (!versionNewer(version, seen) || !bringsNews(seen)))) {
      void patchSettings({ lastSeenVersion: version });
      return;
    }
    const show = () => {
      if (document.visibilityState !== "visible") return false;
      if (!useUi.getState().sheet) useUi.getState().openSheet({ kind: "whatsnew" });
      void patchSettings({ lastSeenVersion: version });
      return true;
    };
    if (show()) return;
    const onVisible = () => {
      if (show()) document.removeEventListener("visibilitychange", onVisible);
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [version, seen, onboarded]);
}
