// 1.4-beta: the updater regression of the 1.3 phone test (Rez, 2026-12-26 10:50 Tehran).
// "Not now" on the update sheet, then App updates again: only "Checking…" came, and the
// download sheet never did again — until Clear data. No device: the states are fed as the
// device reports them (the reducer is pure).
import { describe, expect, it, vi } from "vitest";
import { initialUpdater, reduceUpdater, useUpdater, type UpdaterState } from "./updaterStore";

const INFO = {
  version: "1.4.0-beta.1",
  current: "1.3.0-beta.1",
  notes: "- **Not now** keeps the update: App updates finds it again.",
  size: 29_000_000,
  publishedAt: "2026-12-26T08:00:00Z",
  canInstall: true,
};

/** A fresh page whose storage holds nothing (no postponed release). */
const fresh = (): UpdaterState => ({ ...initialUpdater(), later: null });

describe("1.4 · Not now, then App updates — the download sheet comes back, every time", () => {
  it("the sequence: found → Not now → App updates → Checking → the same sheet again", () => {
    // 1. An update is there (the automatic check found it; the banner said so).
    let s = reduceUpdater(fresh(), { type: "update_available", info: INFO });
    expect(s.step).toBe("available");
    // 2. The user opens it from the banner and says Not now: only this showing closes.
    s = reduceUpdater(s, { type: "open_sheet" });
    expect(s.open).toBe(true);
    s = reduceUpdater(s, { type: "later" });
    expect(s.step).toBe("idle");
    expect(s.open).toBe(false);
    expect(s.banner).toBe(false);
    // 3. App updates: a fresh check the user asked for…
    s = reduceUpdater(s, { type: "check", manual: true });
    expect(s.step).toBe("checking");
    expect(s.open).toBe(true);
    // 4. …and its answer is the SAME sheet, with everything it had.
    s = reduceUpdater(s, { type: "update_available", info: INFO });
    expect(s.step).toBe("available");
    expect(s.open).toBe(true);
    expect(s.info?.version).toBe(INFO.version);
    expect(s.info?.notes).toContain("Not now");
    expect(s.info?.size).toBe(INFO.size);
    expect(s.banner).toBe(false);
  });

  it("three times in a row: Not now, App updates, Not now, App updates — no Clear data, ever", () => {
    let s = reduceUpdater(fresh(), { type: "update_available", info: INFO });
    for (let round = 1; round <= 3; round++) {
      s = reduceUpdater(s, { type: "open_sheet" });
      s = reduceUpdater(s, { type: "later" });
      expect(s.step, `round ${round}: Not now closes`).toBe("idle");
      s = reduceUpdater(s, { type: "check", manual: true });
      expect(s.step, `round ${round}: Checking`).toBe("checking");
      s = reduceUpdater(s, { type: "update_available", info: INFO });
      expect(s.step, `round ${round}: the sheet is back`).toBe("available");
      expect(s.open, `round ${round}: open`).toBe(true);
    }
  });

  it("a page rebuilt while it was put off (the version is remembered by storage) is not locked out either", () => {
    // The other half of the phone bug: `later` is kept in localStorage, so after a restart
    // the store STARTS with it. The user's own check must still be answered.
    let s = reduceUpdater({ ...fresh(), later: INFO.version }, { type: "check", manual: true });
    s = reduceUpdater(s, { type: "update_available", info: INFO });
    expect(s.step).toBe("available");
    expect(s.open).toBe(true);
  });

  it("the answer of a manual check survives a 304 (no notes, no date): the sheet shows what it had", () => {
    // GitHub answers 304 from the ETag after the first check; the answer is thin. The
    // manual check's sheet must not lose the notes it showed the time before.
    let s = reduceUpdater(fresh(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "open_sheet" });
    s = reduceUpdater(s, { type: "later" });
    // What the memory still knows is merged by the reducer (`mergeInfo`); what it does not
    // (a fresh page) is not invented.
    s = reduceUpdater(s, { type: "check", manual: true });
    s = reduceUpdater(s, { type: "update_available", info: { ...INFO, notes: "", publishedAt: null } });
    expect(s.step).toBe("available");
    expect(s.info?.notes).toContain("Not now");
  });
});

describe("1.4 · the meaning of Not now: later again, never gone", () => {
  it("App updates tapped inside the first 5 seconds: the launch check must not answer for the user", () => {
    // The automatic check fires 5 s after launch (MobileApp). A user who taps App updates
    // before that has a manual check in flight; the automatic one used to overwrite
    // `manual`, so the USER's answer was treated as the automatic check's and dropped —
    // the 1.3 symptom again.
    let s = reduceUpdater({ ...fresh(), later: INFO.version }, { type: "check", manual: true });
    expect(s.open).toBe(true);
    s = reduceUpdater(s, { type: "check", manual: false });
    expect(s.step).toBe("checking");
    expect(s.manual, "a check the user asked for stays theirs").toBe(true);
    s = reduceUpdater(s, { type: "update_available", info: INFO });
    expect(s.step).toBe("available");
    expect(s.open).toBe(true);
  });

  it("a late automatic answer never closes a download sheet the user opened", () => {
    // Two checks in flight (the launch check on a slow line, then App updates): the first
    // answer opens the sheet; the second must not shut it.
    let s = reduceUpdater({ ...fresh(), later: INFO.version }, { type: "check", manual: false });
    s = reduceUpdater(s, { type: "check", manual: true });
    s = reduceUpdater(s, { type: "update_available", info: INFO });
    expect(s.step).toBe("available");
    const again = reduceUpdater(s, { type: "update_available", info: INFO });
    expect(again.step, "the sheet the user opened stays").toBe("available");
    expect(again.open).toBe(true);
    expect(again.info?.notes).toContain("Not now");
  });

  it("an automatic check after Not now does not bring the banner back for that release", () => {
    let s = reduceUpdater(fresh(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "later" });
    s = reduceUpdater(s, { type: "check", manual: false });
    s = reduceUpdater(s, { type: "update_available", info: INFO });
    expect(s.step, "quiet for the release that was put off").toBe("idle");
    expect(s.banner).toBe(false);
    expect(s.open, "never a sheet nobody asked for").toBe(false);
    expect(s.open, "and nothing is left half open").toBe(false);
  });

  it("a newer release is news: the banner may say so after an older one was put off", () => {
    let s = reduceUpdater(fresh(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "later" });
    s = reduceUpdater(s, { type: "check", manual: false });
    s = reduceUpdater(s, { type: "update_available", info: { ...INFO, version: "1.4.0-beta.2" } });
    expect(s.step).toBe("available");
    expect(s.banner).toBe(true);
    expect(s.open).toBe(false);
  });

  it("Not now on the home banner (the X) is the same dismissal: App updates still finds the update", () => {
    let s = reduceUpdater(fresh(), { type: "update_available", info: INFO });
    expect(s.banner).toBe(true);
    s = reduceUpdater(s, { type: "later" });
    expect(s.banner).toBe(false);
    s = reduceUpdater(s, { type: "check", manual: true });
    s = reduceUpdater(s, { type: "update_available", info: INFO });
    expect(s.step).toBe("available");
    expect(s.open).toBe(true);
  });

  it("after a manual check found it again, Not now defers it once more (nothing is stuck open)", () => {
    let s = reduceUpdater(fresh(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "later" });
    s = reduceUpdater(s, { type: "check", manual: true });
    expect(s.step).toBe("checking");
    s = reduceUpdater(s, { type: "update_available", info: INFO });
    // The sheet really came back first — otherwise the next lines prove nothing.
    expect(s.step).toBe("available");
    expect(s.open).toBe(true);
    s = reduceUpdater(s, { type: "later" });
    expect(s.step).toBe("idle");
    expect(s.open).toBe(false);
    expect(s.banner).toBe(false);
  });
});

describe("1.4 · what Not now must not touch", () => {
  it("closing the sheet during a download keeps it: the banner shows it, and reopening lands on the download", () => {
    // The sheet's handle or backdrop (`close`), NOT the Cancel button: closing a sheet is
    // never a cancel. The download goes on and its numbers are kept.
    let s = reduceUpdater(fresh(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "progress", received: 10_000_000, total: 29_000_000, speed: 2_000_000, eta: 10 });
    const closed = reduceUpdater(s, { type: "close" });
    expect(closed.step).toBe("downloading");
    expect(closed.open).toBe(false);
    expect(closed.banner).toBe(true);
    // App updates while it downloads: where it is, never a check over it.
    const again = reduceUpdater(closed, { type: "open_sheet" });
    expect(again.step).toBe("downloading");
    expect(again.open).toBe(true);
    expect(again.received).toBe(10_000_000);
    expect(Math.round((again.progress ?? 0) * 100)).toBe(34);
  });

  it("at 100 % (verifying) and paused, closing the sheet keeps the state as it is", () => {
    let s = reduceUpdater(fresh(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "progress", received: 29_000_000, total: 29_000_000, speed: 1, eta: 0 });
    const verifying = reduceUpdater(s, { type: "close" });
    expect(verifying.step).toBe("downloading");
    expect(verifying.open).toBe(false);
    expect(verifying.banner).toBe(true);
    s = reduceUpdater(s, { type: "download_paused", reason: "download_paused" });
    const paused = reduceUpdater(s, { type: "close" });
    expect(paused.step).toBe("paused");
    expect(paused.open).toBe(false);
    expect(paused.banner).toBe(true);
  });

  it("a paused download keeps its bytes and resumes from them", () => {
    let s = reduceUpdater(fresh(), { type: "update_available", info: INFO });
    s = reduceUpdater(s, { type: "download" });
    s = reduceUpdater(s, { type: "progress", received: 27_636_000, total: 29_000_000, speed: 1_000_000, eta: 2 });
    s = reduceUpdater(s, { type: "download_paused", reason: "download_paused" });
    s = reduceUpdater(s, { type: "close" });
    expect(s.step).toBe("paused");
    expect(s.banner).toBe(true);
    const resumed = reduceUpdater(s, { type: "resume" });
    expect(resumed.step).toBe("downloading");
    expect(resumed.received, "the bytes on disk are the starting point").toBe(27_636_000);
  });

  it("a check never comes over an update in hand (downloading, paused) — not after Not now either", () => {
    for (const end of ["downloading", "paused"] as const) {
      let s = reduceUpdater(fresh(), { type: "update_available", info: INFO });
      // …after a Not now and a manual check found it again:
      s = reduceUpdater(s, { type: "later" });
      s = reduceUpdater(s, { type: "check", manual: true });
      s = reduceUpdater(s, { type: "update_available", info: INFO });
      s = reduceUpdater(s, { type: "download" });
      if (end === "paused") s = reduceUpdater(s, { type: "download_paused", reason: "download_paused" });
      const after = reduceUpdater(s, { type: "check", manual: true });
      expect(after, end).toBe(s);
    }
  });
});

describe("1.4 · App updates through the real door (openUpdate), as the user taps it", () => {
  it("found → Not now → tap App updates → a fresh check → the sheet is open on the update", async () => {
    const { openUpdate } = await import("./UpdateBanner");
    const api = (await import("../lib/api")).api;
    const state = vi.spyOn(api, "updateState").mockResolvedValue(null);
    const check = vi.spyOn(api, "checkUpdate").mockResolvedValue(INFO);
    useUpdater.setState(fresh());
    const opened: unknown[] = [];
    // The automatic check found it; the user said Not now from the banner's sheet.
    useUpdater.setState((prev) => reduceUpdater(prev, { type: "update_available", info: INFO }));
    useUpdater.setState((prev) => reduceUpdater(prev, { type: "open_sheet" }));
    useUpdater.setState((prev) => reduceUpdater(prev, { type: "later" }));
    expect(useUpdater.getState().step).toBe("idle");
    // App updates, three times.
    for (let round = 1; round <= 3; round++) {
      await openUpdate((sheet) => opened.push(sheet));
      expect(useUpdater.getState().step, `round ${round}`).toBe("available");
      expect(useUpdater.getState().open, `round ${round}`).toBe(true);
      useUpdater.setState((prev) => reduceUpdater(prev, { type: "later" }));
    }
    expect(check, "a fresh check every time").toHaveBeenCalledTimes(3);
    expect(opened.length).toBe(3);
    check.mockRestore();
    state.mockRestore();
  });

  it("with no update out there, App updates says latest once — and never opens a sheet by itself", async () => {
    const { openUpdate } = await import("./UpdateBanner");
    const api = (await import("../lib/api")).api;
    const state = vi.spyOn(api, "updateState").mockResolvedValue(null);
    const check = vi.spyOn(api, "checkUpdate").mockResolvedValue(null);
    useUpdater.setState(fresh());
    const opened: unknown[] = [];
    await openUpdate((sheet) => opened.push(sheet));
    expect(opened).toEqual([{ kind: "update" }]);
    expect(useUpdater.getState().step).toBe("up_to_date");
    expect(useUpdater.getState().open).toBe(true);
    // The user closes it. An automatic check afterwards answers the same and opens nothing:
    // there is no "latest" sheet nobody asked for.
    useUpdater.setState((prev) => reduceUpdater(prev, { type: "close" }));
    useUpdater.setState((prev) => reduceUpdater(prev, { type: "check", manual: false }));
    useUpdater.setState((prev) => reduceUpdater(prev, { type: "up_to_date" }));
    expect(useUpdater.getState().open).toBe(false);
    expect(useUpdater.getState().step).toBe("up_to_date");
    // And a second tap says it once more, as a fresh check.
    await openUpdate((sheet) => opened.push(sheet));
    expect(useUpdater.getState().step).toBe("up_to_date");
    expect(check, "a check a tap").toHaveBeenCalledTimes(2);
    check.mockRestore();
    state.mockRestore();
  });

  it("a failed check does not leave the user on Checking: it is said, and the next tap works", async () => {
    const { openUpdate } = await import("./UpdateBanner");
    const api = (await import("../lib/api")).api;
    const state = vi.spyOn(api, "updateState").mockResolvedValue(null);
    const check = vi.spyOn(api, "checkUpdate").mockRejectedValueOnce("check_failed:no connection").mockResolvedValue(INFO);
    useUpdater.setState(fresh());
    const opened: unknown[] = [];
    await openUpdate((sheet) => opened.push(sheet));
    expect(useUpdater.getState().step).toBe("error");
    expect(useUpdater.getState().error).toContain("no connection");
    // The next tap: a fresh check, and the update is there.
    await openUpdate((sheet) => opened.push(sheet));
    expect(useUpdater.getState().step).toBe("available");
    expect(useUpdater.getState().open).toBe(true);
    check.mockRestore();
    state.mockRestore();
  });
});
