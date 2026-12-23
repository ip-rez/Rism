// Source guards for the Android HLS/DASH + torrent commands (roadmap phases 2 and 3).
// The mobile shell is `cfg(target_os = "android")`, so like jniGuards.test.ts these pin the
// contract by reading the source; the Android compile gate (cargo check, three ABIs) proves it builds.

import { describe, expect, it } from "vitest";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf-8" | "utf8"): string } };
const read = (rel: string) => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");

const commands = read("../../src-tauri/src/mobile/commands.rs");
const shell = read("../../src-tauri/src/mobile/mod.rs");
/** The body of the `#[tauri::command]` function named `name`, up to the next attribute. */
const commandBody = (name: string) => {
  const at = commands.indexOf(`async fn ${name}(`) >= 0 ? commands.indexOf(`async fn ${name}(`) : commands.indexOf(`fn ${name}(`);
  if (at < 0) return "";
  const next = commands.indexOf("#[tauri::command]", at);
  return commands.slice(at, next < 0 ? undefined : next);
};
const registered = (name: string) => new RegExp(`commands::${name}\\b`).test(shell);

describe("Android stream quality picker (phase 2)", () => {
  it("exposes list_stream_variants and registers it with the shell", () => {
    expect(commandBody("list_stream_variants")).not.toBe("");
    expect(registered("list_stream_variants"));
  });

  it("delegates to the core's manifest probe (parsed and fixture-tested in rism-core), never re-parsing in the shell", () => {
    const body = commandBody("list_stream_variants");
    expect(body).toMatch(/core\.stream_variants\(/);
    expect(body).not.toMatch(/reqwest|parse_playlist|<MPD|EXTM3U/);
  });

  it("is async and awaits the probe, so the manifest fetch never blocks a command thread", () => {
    const body = commandBody("list_stream_variants");
    expect(body).toMatch(/^async fn list_stream_variants\(/);
    expect(body).toMatch(/\.await/);
  });

  it("returns the core's error (a malformed address is an error, never a panic or an empty list)", () => {
    const body = commandBody("list_stream_variants");
    expect(body).toMatch(/\.map_err\(/);
    expect(body).not.toMatch(/unwrap\(\)|expect\(/);
  });
});

describe("The capture decision carries the picked quality", () => {
  it("the mobile confirm_capture passes the decision through untouched (variant rides inside it)", () => {
    const body = commandBody("confirm_capture");
    expect(body).toContain("core.confirm_capture(decision)");
  });
});

describe("The emulator scripts (kept as manual instruments; not in CI)", () => {
  // From app/src/mobile/ the repo root is three levels up.
  const emulatorRun = read("../../../scripts/emulator-run.sh");
  const start = read("../../../scripts/emulator-server.sh");
  const workflow = read("../../../.github/workflows/android-ci.yml");

  it("CI is one build job only: no emulator job, no second job (owner's orders 2026-12-21/22)", () => {
    expect(workflow).not.toMatch(/emulator-run:/);
    expect(workflow).not.toMatch(/emulator-server\.sh/);
    expect(workflow).not.toMatch(/smoke/i); // the deleted launch-smoke job stays gone
    expect(workflow).toMatch(/^  build:/m);
    // No second job exists at all: the entries under the workflow's top-level `jobs:` key.
    const jobsStart = workflow.indexOf('\njobs:');
    expect(jobsStart).toBeGreaterThan(0);
    const body = workflow.slice(jobsStart);
    const jobs = [...body.matchAll(/^  ([a-z-]+):$/gm)].map((m) => m[1]);
    expect(jobs).toEqual(['build']);
  });

  it("the start script still forwards extra args, for a manual emulator run", () => {
    expect(start).toMatch(/--seed "\$SEED" "\$@"/);
  });

  it("the run adds the stream after the file phase passed, through the same Add sheet", () => {
    // The code marker of the phase (the header comment at the top mentions the phrase too).
    const at = emulatorRun.indexOf("# ---- HLS phase (roadmap 2/3)");
    expect(at).toBeGreaterThan(-1);
    const passMarker = emulatorRun.indexOf('log "PASS: emulator run survived pause/resume');
    expect(at).toBeGreaterThan(passMarker);
    expect(emulatorRun).toContain('HLS_URL="http://10.0.2.2:$PORT/hls/master.m3u8"');
    expect(emulatorRun.slice(at)).toMatch(/input text "\$HLS_URL"/);
  });

  it("the oracle is the 1080p variant: 30 segments of 256 KiB, under Video/", () => {
    expect(emulatorRun).toContain("HLS_BYTES=$((30 * 256 * 1024))");
    const at = emulatorRun.indexOf("# ---- HLS phase (roadmap 2/3)");
    expect(emulatorRun.slice(at)).toMatch(/size mismatch: got \$hsize want \$HLS_BYTES/);
    expect(emulatorRun.slice(at)).toMatch(/\*\/Video\/\*/);
  });

  it("the stream phase samples liveness and PSS and fails on a fatal logcat signature", () => {
    const at = emulatorRun.indexOf("# ---- HLS phase (roadmap 2/3)");
    const phase = emulatorRun.slice(at);
    expect(phase).toMatch(/alive_check "hls t=\$\{ht\}s" "\$pid2"/);
    expect(phase).toMatch(/sample_pss "hls\+\$ht" "\$pid2"/);
    expect(phase).toMatch(/FATAL_RE/);
  });

  it("the live logcat capture outlives the stream phase, so its crash check sees the stream's own log", () => {
    // Run #83's follow-up: `stop_live_logcat` ran BEFORE the HLS phase, freezing the log the
    // phase's crash check reads. It must run after the phase's PASS line.
    const passAt = emulatorRun.indexOf('log "PASS: HLS stream downloaded');
    const stopAt = emulatorRun.lastIndexOf("\n  stop_live_logcat\n");
    expect(passAt).toBeGreaterThan(-1);
    expect(stopAt).toBeGreaterThan(passAt);
  });

  it("a fatal signature counts only for Rism's own process, never for the test harness (run #84)", () => {
    // `uiautomator dump` died with "FATAL EXCEPTION: UiAutomation" while Rism was alive; the plain
    // grep failed the emulatorRun. Every FATAL_RE use now goes through fatal-in-app.py with the app's pid.
    expect(emulatorRun).not.toMatch(/grep -E "\$FATAL_RE"\s+"\$OUT_DIR/);
    expect((emulatorRun.match(/fatal-in-app\.py/g) ?? []).length).toBeGreaterThanOrEqual(3);
    expect(emulatorRun).toMatch(/hits=\$\(fatal_lines "\$expect_pid" \| head -n 5/);
  });

  it("the phase's crash check is anchored on its own marker and fails when the marker is missing", () => {
    const at = emulatorRun.indexOf("# ---- HLS phase (roadmap 2/3)");
    const phase = emulatorRun.slice(at);
    expect(phase.indexOf('log -t rism-emulator-marker "hls-start"')).toBeLessThan(phase.indexOf("HLS: adding"));
    expect(phase).toMatch(/grep -n "hls-start" "\$OUT_DIR\/logcat-live\.txt"/);
    expect(phase).toMatch(/cannot be trusted" 74/);
  });
});

describe("The emulator run detects the Add URL sheet by a sheet-only label (run #86)", () => {
  it("'the sheet closed' looks for the Address label, which only the sheet shows; never 'Add URL', which is also the FAB", () => {
    // `find_node "Add URL" 2` had always been a vacuous pass (the 2 was an invalid mode). With a
    // real timeout it finds the FAB after the sheet closes and reports the sheet as still open.
    const emulatorRun = read("../../../scripts/emulator-run.sh");
    expect(emulatorRun).not.toMatch(/find_node "Add URL" [0-9]+ >\/dev\/null 2>&1 (&&|\|\|)/);
    const closed = emulatorRun.match(/find_node "Address" [0-9]+ >\/dev\/null 2>&1/g) ?? [];
    expect(closed.length).toBe(2);
  });
});

describe("Android torrent commands (phase 3)", () => {
  const registeredNames = [
    "inspect_torrent",
    "torrent_files",
    "set_torrent_files",
    "add_torrent",
    "read_torrent_file",
  ];

  it("the shell exposes the torrent commands and registers each with the shell", () => {
    for (const n of registeredNames) {
      expect(commandBody(n), n).not.toBe("");
      expect(registered(n), n).toBe(true);
    }
  });

  it("every torrent command is async and delegates to the core (no engine code in the shell)", () => {
    // read_torrent_file is the exception: it reads bytes itself (Android content:// URIs).
    for (const n of registeredNames.filter((n) => n !== "read_torrent_file")) {
      const body = commandBody(n);
      expect(body, n).toMatch(/^async fn/);
      // `core.method(` may be split across lines by rustfmt: allow whitespace between them.
      expect(body, n).toMatch(/core\s*\.\s*[a-z_]+\(/);
      expect(body, n).not.toMatch(/unwrap\(\)|\.expect\(/);
    }
    expect(commandBody("read_torrent_file")).toMatch(/^async fn/);
  });

  it("a .torrent file read on Android comes through the content-URI bridge, never a raw path", () => {
    // Android hands a content:// URI to read; the bytes are read by Kotlin and passed as base64.
    const body = commandBody("read_torrent_file");
    expect(body).toMatch(/android_jni::read_torrent_bytes|read_torrent_bytes\(/);
  });

  const main = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");
  const manifest = read("../../src-tauri/gen/android/app/src/main/AndroidManifest.xml");
  const readTorrent = main.slice(main.indexOf("A `.torrent` is a few KB"), main.indexOf("override fun onNewIntent"));

  it("Kotlin reads a handed-over .torrent with the exact names and signature the JNI bridge calls", () => {
    expect(main).toContain("fun takePendingTorrent(): String?");
    expect(main).toContain('fun readTorrentBytes(uri: String): String');
  });

  it("the .torrent read is bounded (2 MiB), pre-sized (no doubling buffer), base64 on one line, and never throws", () => {
    // Review finding: 8 MiB through ByteArrayOutputStream (doubling) + toByteArray + base64 copies
    // peaked near 45 MiB of heap for one file. A real .torrent is under 1 MiB.
    expect(readTorrent).toContain("MAX_TORRENT_BYTES = 2L * 1024 * 1024");
    expect(readTorrent).toContain("ByteArray(MAX_TORRENT_BYTES.toInt())");
    expect(readTorrent).not.toContain("ByteArrayOutputStream");
    expect(readTorrent).toContain("openInputStream");
    expect(readTorrent).toContain("AndroidBase64.NO_WRAP");
    expect(readTorrent).toMatch(/catch \(t: Throwable\)/);
    expect(readTorrent).toMatch(/return ""/);
  });

  it("magnets join the shared-link queue; .torrent URIs wait in their own queue", () => {
    const handle = main.slice(main.indexOf("private fun handleTorrentIntent"), main.indexOf("private fun notifyTorrentPending"));
    expect(handle).toContain('if (scheme == "magnet")');
    expect(handle).toContain("pendingShares.offer(link)");
    expect(handle).toContain("pendingTorrents.offer(data.toString())");
    expect(handle).toContain('name.endsWith(".torrent", ignoreCase = true)');
  });

  it("Android offers Rism for magnet links and .torrent files", () => {
    expect(manifest).toContain('<data android:scheme="magnet" />');
    expect(manifest).toContain('android:mimeType="application/x-bittorrent"');
    expect(manifest).toMatch(/android:pathPattern=".*\\\.torrent"/);
  });

  it("the Add sheet steps aside for a torrent or a video page: no confirm step while that sheet opens", () => {
    // A magnet/.torrent link makes the core emit `openTorrent`; the torrent sheet owns that flow.
    // A video page (YouTube, Instagram, …) makes it emit `videoRequested`; the video sheet owns
    // that one (quality, then its category). The Add sheet renders no confirm step for either.
    const add = read("./AddUrlSheet.tsx");
    expect(add).toMatch(/\{capture && capture\.kind !== "torrent" && capture\.kind !== "video" \? \(/);
    expect(add).toMatch(/if \(info\.kind === "video"\) \{/);
    // And the app routes the core's request to the video sheet.
    const app = read("./MobileApp.tsx");
    expect(app).toMatch(/ev\.type === "videoRequested"/);
    expect(app).toMatch(/openSheet\(\{ kind: "video", initialUrl: ev\.payload\.pageUrl \}\)/);
  });

  it("a cold start from a browser's 'Open with Rism' on a .torrent (ACTION_VIEW) is not lost", () => {
    // onCreate only called handleShareIntent, which handles ACTION_SEND; an ACTION_VIEW'd
    // .torrent on a cold start never reached the queue (review finding).
    const onCreate = main.slice(main.indexOf("override fun onCreate"), main.indexOf("private fun installCrashLogger"));
    expect(onCreate).toMatch(/handleTorrentIntent\(intent\)/);
    expect(onCreate.indexOf("handleTorrentIntent(intent)")).toBeLessThan(onCreate.indexOf("handleShareIntent(intent"));
  });

  it("a magnet opened warm (ACTION_VIEW) notifies the SHARE drain, since it joins the share queue", () => {
    const onNew = main.slice(main.indexOf("override fun onNewIntent"), main.indexOf("private fun handleTorrentIntent"));
    // The magnet is queued in pendingShares, so the event the UI listens to for shares must fire.
    expect(onNew).toMatch(/rism:share-ready/);
  });

  it("a torrent capture is dropped on arrival in the Add sheet, before any auto-confirm, and never after the sheet closed", () => {
    // Review findings: (a) with showCaptureDialog=false the auto-confirm branch ran for a torrent
    // before the kind check; (b) the openTorrent event closes the sheet before `addUrl` resolves,
    // so a late resolve must not touch state. Order inside probeUrl's try, after `await api.addUrl`:
    //   stale-URL bail  ->  torrent bail  ->  setCapture  ->  auto-confirm.
    const add = read("./AddUrlSheet.tsx");
    const probe = add.slice(add.indexOf("const info = await api.addUrl"), add.indexOf("const finalName = added.fileName"));
    const stale = probe.indexOf("if (probedUrlRef.current !== clean)");
    const torrent = probe.indexOf('info.kind === "torrent"');
    const setCap = probe.indexOf("setCapture(info)");
    const auto = probe.indexOf("api.confirmCapture");
    for (const i of [stale, torrent, setCap, auto]) expect(i, "marker").toBeGreaterThan(-1);
    expect(stale).toBeLessThan(torrent);
    expect(torrent).toBeLessThan(setCap);
    expect(torrent).toBeLessThan(auto);
  });

  it("a seeding torrent's files are not moved into MediaStore while the session holds them open", () => {
    // Review finding: publish_completed_file copies+deletes the staging file; for a torrent still
    // seeding, librqbit has that very file open. Skip publishing for it.
    const mod = read("../../src-tauri/src/mobile/mod.rs");
    const completed = mod.slice(mod.indexOf("CoreEvent::Completed(item) => {"), mod.indexOf("CoreEvent::Failed(item) => {"));
    expect(completed).toMatch(/ItemKind::Torrent[\s\S]{0,200}seed_after_complete/);
    expect(completed).toMatch(/skip publish|not published/);
  });

  it("TMPDIR points at the app's own cache before Core starts, so a fetched .torrent can be saved", () => {
    // Review finding: Rust's temp_dir() on Android is /data/local/tmp (not writable by an app);
    // a https .torrent link saves its bytes there and failed silently.
    const mod = read("../../src-tauri/src/mobile/mod.rs");
    const setTmp = mod.indexOf('set_var("TMPDIR"');
    const coreStart = mod.indexOf("Core::start(");
    expect(setTmp).toBeGreaterThan(-1);
    expect(setTmp).toBeLessThan(coreStart);
    expect(mod).toMatch(/set_var\("TMPDIR", [\s\S]{0,120}cache/);
  });

  it("a torrent file row is a single checkbox target, never a role=checkbox nested inside a button", () => {
    // Review finding: SettingRow renders a <button>, so a role="checkbox" span in its `right` slot
    // is nested interactive content and TalkBack drops the checked state.
    const sheet = read("./TorrentSheet.tsx");
    // The row (SettingRow -> <button>) carries role/aria-checked as props; nothing nested does.
    expect(sheet).not.toMatch(/<span[\s\S]{0,120}role="checkbox"/);
    expect(sheet).toMatch(/<SettingRow[\s\S]{0,200}role="checkbox"\s+ariaChecked=\{on\}/);
    // The visual box is decoration for sighted users; the row is what assistive tech reads.
    expect(sheet).toMatch(/aria-hidden="true"/);
  });
});
