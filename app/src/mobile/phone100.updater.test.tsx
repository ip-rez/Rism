// 1.0.0: the updater's Pause/Resume/Cancel regression of Reza's phone (2026-12-26, 21:24 Tehran).
// A download was paused; from then on the sheet sat on "Download paused · 0 B", Resume started
// nothing, Cancel did not help, and only Clear data did. Three sequences, as the sheet and its
// reducer really run them (the reducer is pure; the sheet's own handlers are driven here the
// way the buttons drive them). No device: the answers are fed as the device gives them.
import { describe, expect, it, vi } from "vitest";
import { askDownload } from "./UpdateSheet";
import { initialUpdater, reduceUpdater, useUpdater, type UpdaterAction, type UpdaterState } from "./updaterStore";

const INFO = {
  version: "1.0.0",
  current: "1.4.0-beta.1",
  notes: "- **Rism 1.0 is here.**",
  size: 29_066_391,
  publishedAt: "2026-12-26T17:38:17Z",
  canInstall: true,
};

/** A fresh page whose storage holds nothing. */
const fresh = (): UpdaterState => ({ ...initialUpdater(), later: null });

/** The sheet, open on the update, ready to download. */
const available = (): UpdaterState => reduceUpdater(reduceUpdater(fresh(), { type: "update_available", info: INFO }), { type: "open_sheet" });

/** `reduceUpdater` over a whole sequence of actions. */
function run(s: UpdaterState, ...actions: UpdaterAction[]): UpdaterState {
  return actions.reduce(reduceUpdater, s);
}

/** A download that got as far as `received` bytes. */
function downloading(received: number): UpdaterState {
  return run(available(), { type: "download" }, { type: "progress", received, total: INFO.size, speed: 1_000_000, eta: 10 });
}

/** The device's answer to a download the user paused. */
const pausedByUser: UpdaterAction = { type: "download_paused", reason: "download_paused" };

describe("1.0.0 · Pause → Resume, several times in a row", () => {
  it.each([0, 9_000_000])("paused at %s bytes: every Resume is a download in progress, never back on paused at once", (received) => {
    // The device continues the download each time (the fix is on its side); the sheet must
    // not put anything in the way — and must never read 0 B for bytes that are on disk.
    let s = received > 0 ? downloading(received) : run(available(), { type: "download" });
    s = reduceUpdater(s, pausedByUser);
    expect(s.step).toBe("paused");
    for (let round = 1; round <= 3; round++) {
      const resumed = reduceUpdater(s, { type: "resume" });
      expect(resumed.step, `round ${round}: Resume is a download`).toBe("downloading");
      expect(resumed.error, `round ${round}: no error while it downloads`).toBeNull();
      expect(resumed.received, `round ${round}: the bytes on disk are the starting point`).toBe(s.received);
      // The next Pause, a little further on.
      s = run(
        resumed,
        { type: "progress", received: s.received + 1_000_000, total: INFO.size, speed: 1_000_000, eta: 9 },
        pausedByUser,
      );
      expect(s.step).toBe("paused");
      expect(s.open, "the sheet stays to say so").toBe(true);
    }
    // The last Resume finishes it.
    const done = run(s, { type: "resume" }, { type: "progress", received: INFO.size, total: INFO.size, speed: 1, eta: 0 }, { type: "downloaded", path: "/x.apk" });
    expect(done.step).toBe("ready");
    expect(done.progress).toBe(1);
  });

  it("a Resume does not carry the pause's reason into the download", () => {
    const s = run(downloading(5_000_000), pausedByUser);
    expect(s.error).toBe("download_paused");
    const resumed = reduceUpdater(s, { type: "resume" });
    expect(resumed.error).toBeNull();
    expect(resumed.speed).toBe(0);
  });
});

describe("1.0.0 · Pause → Cancel → Download again, with no Clear data", () => {
  it("Cancel on a paused download closes the sheet, and App updates offers the update again", () => {
    // Cancel = `later` here and `discard_update` on the device. The sheet's own `later`
    // remembers the release as put off, so an AUTOMATIC check stays quiet for it…
    let s = run(downloading(9_000_000), pausedByUser, { type: "later" });
    expect(s.step).toBe("idle");
    expect(s.open).toBe(false);
    expect(s.later).toBe(INFO.version);
    // …but App updates is the user asking: checked, found, and the sheet comes back.
    s = run(s, { type: "check", manual: true }, { type: "update_available", info: INFO });
    expect(s.step).toBe("available");
    expect(s.open).toBe(true);
    // Download starts from nothing — not from the cancelled download's bytes, not as paused.
    s = reduceUpdater(s, { type: "download" });
    expect(s.step).toBe("downloading");
    expect(s.received).toBe(0);
    expect(s.progress).toBeNull();
    expect(s.error).toBeNull();
  });

  it("a late answer from the cancelled download never reopens the sheet", () => {
    // Cancel was pressed before the device's answer to the paused download arrived. That
    // answer (`download_paused`, or the `cancelled` the device says for a download it threw
    // away) is about a download nobody wants: the sheet the user closed stays closed.
    for (const late of [
      { type: "download_paused", reason: "download_paused" },
      { type: "download_failed", reason: "cancelled" },
      { type: "download_failed", reason: "download_failed:could not keep the update: No such file or directory" },
    ] as UpdaterAction[]) {
      let s = run(downloading(9_000_000), { type: "later" });
      expect(s.step).toBe("idle");
      s = reduceUpdater(s, late);
      expect(s.step, JSON.stringify(late)).toBe("idle");
      expect(s.open, JSON.stringify(late)).toBe(false);
      expect(s.banner, JSON.stringify(late)).toBe(false);
    }
  });

  it("a late `downloaded` from the cancelled download makes nothing ready", () => {
    let s = run(downloading(9_000_000), { type: "later" });
    s = reduceUpdater(s, { type: "downloaded", path: "/thrown-away.apk" });
    expect(s.step).toBe("idle");
    expect(s.readyPath).toBeNull();
    expect(s.open).toBe(false);
  });

  it("the cancelled download's answer does not land on the download that came after it", () => {
    // Cancel, App updates, Download again — and only THEN the old download's answer arrives.
    // The sheet names the download it asked of (`attempt`); the old one's number is not the
    // new download's.
    let s = run(downloading(9_000_000), { type: "later" }, { type: "check", manual: true }, { type: "update_available", info: INFO }, { type: "download" });
    expect(s.step).toBe("downloading");
    s = run(s, { type: "progress", received: 2_000_000, total: INFO.size, speed: 1, eta: 9 });
    const old = 1;
    expect(s.attempt, "the second download is another one").toBe(2);
    for (const late of [
      { type: "download_paused", reason: "download_paused", attempt: old },
      { type: "download_failed", reason: "cancelled", attempt: old },
      { type: "downloaded", path: "/thrown-away.apk", attempt: old },
    ] as UpdaterAction[]) {
      const after = reduceUpdater(s, late);
      expect(after, JSON.stringify(late)).toBe(s);
    }
    // The new download's own answer is heard.
    expect(reduceUpdater(s, { type: "download_paused", reason: "download_paused", attempt: 2 }).step).toBe("paused");
    expect(run(s, { type: "downloaded", path: "/new.apk", attempt: 2 }).step).toBe("ready");
  });

  it("the sheet answers only the download it asked for", async () => {
    // The sheet's own ask (`askDownload`, what the Download/Resume button and Retry call),
    // driven as the device answers: the answer must be heard for the download it belongs to.
    const api = (await import("../lib/api")).api;
    type Answer = { resolve: (path: string) => void; reject: (e: string) => void };
    const deferred = () => {
      let resolve!: Answer["resolve"];
      let reject!: Answer["reject"];
      const promise = new Promise<string>((res, rej) => {
        resolve = res;
        reject = rej;
      });
      return { promise, resolve, reject };
    };
    // (a) Resume: the number is read AFTER the dispatch that starts the download, so the
    // answer carries the new download's number — read before it, the answer would name the
    // paused download and be thrown away, and the sheet would sit on "downloading" for good.
    {
      const d = deferred();
      const ask = vi.spyOn(api, "downloadUpdate").mockReturnValue(d.promise);
      useUpdater.setState(run(downloading(9_000_000), pausedByUser));
      const before = useUpdater.getState().attempt;
      const done = askDownload();
      expect(useUpdater.getState().step, "the ask starts the download at once").toBe("downloading");
      expect(useUpdater.getState().attempt, "a new download, a new number").toBe(before + 1);
      d.resolve("/x.apk");
      await done;
      expect(useUpdater.getState().step).toBe("ready");
      expect(useUpdater.getState().readyPath).toBe("/x.apk");
      ask.mockRestore();
    }
    // (b) Cancel while the device is still answering: the answer arrives on a closed sheet
    // and nothing reopens.
    {
      const d = deferred();
      const ask = vi.spyOn(api, "downloadUpdate").mockReturnValue(d.promise);
      useUpdater.setState(available());
      const done = askDownload();
      useUpdater.setState((s) => reduceUpdater(s, { type: "later" }));
      expect(useUpdater.getState().step).toBe("idle");
      d.reject("download_paused");
      await done;
      expect(useUpdater.getState().step).toBe("idle");
      expect(useUpdater.getState().open).toBe(false);
      ask.mockRestore();
    }
    // (c) The old download's answer must not land on the download that came after it.
    {
      const first = deferred();
      const ask = vi.spyOn(api, "downloadUpdate").mockReturnValueOnce(first.promise).mockReturnValueOnce(deferred().promise);
      useUpdater.setState(available());
      const old = askDownload();
      useUpdater.setState((s) => run(s, { type: "later" }, { type: "check", manual: true }, { type: "update_available", info: INFO }));
      const fresh = askDownload();
      expect(useUpdater.getState().step).toBe("downloading");
      first.resolve("/thrown-away.apk");
      await old;
      expect(useUpdater.getState().step, "the new download goes on").toBe("downloading");
      expect(useUpdater.getState().readyPath).toBeNull();
      void fresh;
      ask.mockRestore();
    }
  });
});

describe("1.0.0 · the sheet closed and reopened, the app restarted", () => {
  it("paused, sheet closed, reopened: it is still the paused download, with its bytes, and Resume works", () => {
    let s = run(downloading(9_000_000), pausedByUser, { type: "close" });
    expect(s.step).toBe("paused");
    expect(s.open).toBe(false);
    expect(s.banner, "the banner says so").toBe(true);
    s = reduceUpdater(s, { type: "open_sheet" });
    expect(s.step).toBe("paused");
    expect(s.open).toBe(true);
    expect(s.received).toBe(9_000_000);
    const resumed = reduceUpdater(s, { type: "resume" });
    expect(resumed.step).toBe("downloading");
    expect(resumed.received, "still the bytes on disk").toBe(9_000_000);
  });

  it("the part on disk after a restart opens the sheet on Resume (not on 0 B, not on a check)", async () => {
    const { openUpdate } = await import("./UpdateBanner");
    const api = (await import("../lib/api")).api;
    const check = vi.spyOn(api, "checkUpdate");
    const state = vi.spyOn(api, "updateState").mockResolvedValue({ version: "1.0.0", received: 12_000_000, total: INFO.size });
    useUpdater.setState(fresh());
    const opened: unknown[] = [];
    await openUpdate((sheet) => opened.push(sheet));
    expect(opened).toEqual([{ kind: "update" }]);
    expect(check, "nothing to check: the update is in hand").not.toHaveBeenCalled();
    const s = useUpdater.getState();
    expect(s.step).toBe("paused");
    expect(s.info?.version).toBe("1.0.0");
    expect(s.received).toBe(12_000_000);
    expect(s.total).toBe(INFO.size);
    expect(Math.round((s.progress ?? 0) * 100)).toBe(41);
    const resumed = reduceUpdater(s, { type: "resume" });
    expect(resumed.step).toBe("downloading");
    expect(resumed.received).toBe(12_000_000);
    check.mockRestore();
    state.mockRestore();
  });

  it("pins existing behaviour: the banner's X while paused keeps the part, so App updates finds the paused download again", async () => {
    // This is how the app behaves today, written down so a change is a seen one: "Later" on
    // the banner's X while paused dispatches `later` alone (no `discard_update`), so the part
    // stays on disk and App updates opens the sheet on it again — with a Resume and a Cancel
    // that work. Not changed here (outside this fix's scope).
    const { openUpdate } = await import("./UpdateBanner");
    const api = (await import("../lib/api")).api;
    const check = vi.spyOn(api, "checkUpdate");
    const state = vi.spyOn(api, "updateState").mockResolvedValue({ version: "1.0.0", received: 3_000_000, total: INFO.size });
    useUpdater.setState(run(fresh(), { type: "update_available", info: INFO }, { type: "download" }, { type: "progress", received: 3_000_000, total: INFO.size }, pausedByUser, { type: "later" }));
    expect(useUpdater.getState().later).toBe(INFO.version);
    const opened: unknown[] = [];
    await openUpdate((sheet) => opened.push(sheet));
    expect(useUpdater.getState().step, "the part is still there: the paused download, not a check").toBe("paused");
    expect(useUpdater.getState().open).toBe(true);
    expect(check).not.toHaveBeenCalled();
    check.mockRestore();
    state.mockRestore();
  });
});
