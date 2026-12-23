// Performance contract for the Android torrent/stream features (Rez: no input lag, no freeze).
// These are source guards, like jniGuards.test.ts: the mobile shell cannot execute on the host.
// They pin the invariants that keep work off the UI thread and bound memory:
//   1. every new Tauri command is `async` (runs off the WebView's IPC thread, never blocking it);
//   2. every blocking call inside them is wrapped in spawn_blocking;
//   3. no `std::fs`, `std::thread::sleep` or `block_on` in an async command body (ecc rust-reviewer
//      HIGH: "Blocking in async");
//   4. the peer list shown is capped, the piece map is a fixed number of runs;
//   5. progress to the WebView is throttled (the existing 850 ms forwarder).

import { describe, expect, it } from "vitest";

declare const process: { getBuiltinModule(id: "node:fs"): { readFileSync(path: URL, encoding: "utf8"): string } };
const read = (rel: string) => process.getBuiltinModule("node:fs").readFileSync(new URL(rel, import.meta.url), "utf8");

const commands = read("../../src-tauri/src/mobile/commands.rs");
const shell = read("../../src-tauri/src/mobile/mod.rs");
const jobs = read("../../../crates/core/src/manager/jobs.rs");

/** The body of the `#[tauri::command]` function named `name`, including its preceding attributes. */
const commandSource = (name: string) => {
  const at = commands.search(new RegExp(`(#[a-z:]+\\n(?:\\/\\/\\/[^\\n]*\\n)*)*(pub )?(async )?fn ${name}\\(`));
  if (at < 0) return "";
  const next = commands.indexOf("\n#[tauri::command]", at + 10);
  return commands.slice(at, next < 0 ? undefined : next);
};

const NEW_COMMANDS = [
  "list_stream_variants",
  "inspect_torrent",
  "torrent_files",
  "set_torrent_files",
  "add_torrent",
  "read_torrent_file",
  "take_pending_torrent",
  "set_bars_theme",
];

describe("Torrent/stream commands keep the UI thread free", () => {
  it("every new command is async, so the WebView's invoke never waits on a sync handler", () => {
    for (const n of NEW_COMMANDS) {
      const src = commandSource(n);
      expect(src, n).toMatch(/pub async fn/);
    }
  });

  it("no blocking I/O, sleep or block_on inside an async command body", () => {
    for (const n of NEW_COMMANDS) {
      const body = commandSource(n);
      expect(body, n).not.toMatch(/std::fs::(read|write|create|remove|File)/);
      expect(body, n).not.toMatch(/std::thread::sleep/);
      expect(body, n).not.toMatch(/block_on\(/);
    }
  });

  it("the JNI read of a .torrent runs on a blocking worker, never on the async executor", () => {
    const body = commandSource("read_torrent_file");
    expect(body).toMatch(/spawn_blocking\(move \|\| \{\s*android_jni::read_torrent_bytes/);
    // and it is awaited, so the result is the bytes, not a dropped handle
    expect(body).toMatch(/\}\)\s*\.await/);
  });

  it("every JNI call in the new commands is inside spawn_blocking (a JNI call attaches the thread and can block)", () => {
    // `android_jni::<fn>(` must never appear in a new command body unless `spawn_blocking` precedes
    // it in the same body (review finding: take_pending_torrent called JNI on the executor).
    for (const n of NEW_COMMANDS) {
      const body = commandSource(n);
      const jniCalls = body.match(/android_jni::[a-z_]+\(/g) ?? [];
      if (jniCalls.length === 0) continue;
      expect(body, n).toMatch(/spawn_blocking/);
      // every android_jni:: call sits after the spawn_blocking opener inside its closure
      const opener = body.indexOf("spawn_blocking");
      for (const m of body.matchAll(/android_jni::[a-z_]+\(/g)) {
        expect(m.index, `${n}: ${m[0]} before spawn_blocking`).toBeGreaterThan(opener);
      }
    }
  });

  it("the one plain-file read uses tokio's async fs, not std", () => {
    expect(commandSource("read_torrent_file")).toMatch(/tokio::fs::read/);
  });
});

describe("No nested runtime anywhere in the mobile shell (the updater's stuck-Install bug)", () => {
  // `block_on` inside anything that itself runs on the async runtime panics with "Cannot start a
  // runtime from within a runtime". The updater's `install_update` used to reach such a helper:
  // the command's task died, Tauri never answered the invoke, the sheet hung on "Installing…",
  // and the Android installer was never even asked. The old guard only scanned eight torrent
  // commands by name; this one scans EVERY `async fn` in the shell, by shape, so a new command
  // cannot slip past it the way the updater did.
  const shellSources = [
    ["commands.rs", commands],
    ["updater.rs", read("../../src-tauri/src/mobile/updater.rs")],
  ] as const;

  /** Every `async fn` body in `src`, as [start, end) ranges (brace-matched, string-blind). */
  const asyncBodies = (src: string) => {
    const out: Array<[number, number, string]> = [];
    const re = /async fn [a-zA-Z0-9_]+/g;
    let m: RegExpExecArray | null;
    while ((m = re.exec(src))) {
      const open = src.indexOf("{", src.indexOf(")", m.index));
      if (open < 0) continue;
      let depth = 0;
      let end = open;
      for (let i = open; i < src.length; i++) {
        const c = src[i];
        if (c === "{") depth++;
        else if (c === "}") {
          depth--;
          if (depth === 0) {
            end = i + 1;
            break;
          }
        }
      }
      out.push([open, end, m[0]]);
    }
    return out;
  };

  it("no `block_on(` inside any async fn body in the mobile shell", () => {
    for (const [file, src] of shellSources) {
      // The one legitimate `block_on` is the synchronous startup (`run_shell`, not async).
      const bodies = asyncBodies(src);
      expect(bodies.length, `${file}: async fns found by the scanner`).toBeGreaterThan(0);
      for (const [a, b, name] of bodies) {
        const body = src.slice(a, b);
        // Strip nested `fn` items that are themselves not async (closures / helpers are fine
        // only if they are not awaited from this body; a bare `block_on` is never fine here).
        expect(body, `${file}: ${name}`).not.toMatch(/\bblock_on\(/);
      }
    }
  });

  it("the shell's only block_on is the synchronous startup, before any async command exists", () => {
    // `run_shell` is a plain fn: its `block_on(Core::start(..))` runs once on the main thread.
    const starts = shell.match(/\bblock_on\(/g) ?? [];
    expect(starts.length).toBe(1);
    const at = shell.indexOf("block_on(");
    expect(shell.slice(0, at)).toMatch(/pub fn run_shell\(\)/);
    expect(shell.slice(0, at)).not.toMatch(/async fn /);
  });

  it("the updater's install path is async end to end: no sync bridge helper, the JNI call is awaited", () => {
    const updater = shellSources[1][1];
    const at = updater.indexOf("pub async fn install(");
    expect(at).toBeGreaterThan(0);
    const body = updater.slice(at, updater.indexOf("\n}", at));
    // The APK is not taken before the installer answered (a cancelled install must find it).
    expect(body).toMatch(/\.clone\(\)\s*\.ok_or\("nothing_to_install"\)\?/);
    expect(body).not.toMatch(/\n\s*let Some\(path\) = ready else/);
    // The bridge call is an async helper and is awaited; no sync `android_open_file`.
    expect(body).toMatch(/android_install_apk\(&path\)\.await/);
    expect(body).not.toMatch(/android_open_file/);
    // That helper, in commands.rs, runs JNI inside spawn_blocking and awaits it.
    const h = commands.indexOf("pub(crate) async fn android_install_apk(");
    expect(h).toBeGreaterThan(0);
    const helper = commands.slice(h, commands.indexOf("\n}\n", h));
    expect(helper).toMatch(/spawn_blocking\(move \|\| android_jni::install_apk/);
    expect(helper).toMatch(/\.await/);
    // And the sync helper that panicked is gone for good.
    expect(commands).not.toMatch(/fn android_open_file\(/);
  });
});

describe("Progress and memory stay bounded", () => {
  it("the forwarder throttles service/notification updates to the WebView (850 ms)", () => {
    expect(shell).toMatch(/from_millis\(850\)/);
  });

  it("the torrent job polls the engine every 500 ms, not in a tight loop", () => {
    const at = jobs.indexOf("impl TorrentJob {");
    const body = jobs.slice(at);
    expect(body).toMatch(/tokio::time::sleep\(Duration::from_millis\(500\)\)/);
  });

  it("the piece map is a fixed number of runs", () => {
    expect(jobs).toMatch(/const PIECE_RUNS: usize = \d+;/);
  });

  it("Android keeps the memory-tuned engine config (256 KiB write buffer, 32 MiB budget)", () => {
    expect(jobs).toMatch(/cfg\(target_os = "android"\)\]\s*let \(write_buffer, memory_budget, initial_connections\) = \(\s*256 \* 1024,\s*32 << 20,/);
  });

  it("the peer list in the details sheet is capped with a show-more toggle", () => {
    const sheet = read("./ItemDetailsSheet.tsx");
    expect(sheet).toMatch(/const PEER_PAGE = 8;/);
    expect(sheet).toMatch(/showAll \? peers : peers\.slice\(0, PEER_PAGE\)/);
  });
});

describe("The updater's installer on the device (Kotlin bridge)", () => {
  // The bridge must tell the truth about an install: the system dialog can be cancelled, the
  // permission can be missing, or the app can be replaced. The old code launched it and
  // returned "ok" for ever after, so the sheet had no way back.
  const kt = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/MainActivity.kt");

  it("installApk launches the real installer and remembers when, so the outcome can be read", () => {
    const body = kt.slice(kt.indexOf("fun installApk("), kt.indexOf("fun openFolder("));
    expect(body).toContain("canRequestPackageInstalls()");
    expect(body).toContain('"needs_install_permission"');
    expect(body).toContain("narrowToHandler(");
    expect(body).toContain('"no_app"');
    expect(body).toMatch(/installStartedAt\s*=/);
    expect(body).toMatch(/installStartedVersionCode\s*=/);
    // The launch itself runs on the main thread: startActivity from a worker can be refused.
    expect(body).toMatch(/runOnUiThread|mainHandler\.post/);
  });

  it("installOutcome answers installed / needs_permission / pending / not_installed from the device's own state", () => {
    // MainActivity reads the device (the running version code, the install permission, whether
    // the user is away) and hands the facts to InstallContract, which decides; the decision is
    // unit-tested on the JVM (InstallContractTest). Both halves are pinned here.
    const body = kt.slice(kt.indexOf("fun installOutcome("), kt.indexOf("fun openFolder("));
    expect(body).toContain("longVersionCode");
    expect(body).toContain("canRequestPackageInstalls()");
    expect(body).toMatch(/InstallContract\.outcome\(installStartedVersionCode,\s*now,\s*canInstall,\s*installAway\)/);
    const contract = read("../../src-tauri/gen/android/app/src/main/java/app/rism/manager/InstallContract.kt");
    for (const s of ['"installed"', '"needs_permission"', '"pending"', '"not_installed"']) expect(contract).toContain(s);
  });

  it("onResume marks the return from the installer or the permission screen", () => {
    const body = kt.slice(kt.indexOf("override fun onResume("), kt.indexOf("override fun onWindowFocusChanged("));
    expect(body).toMatch(/installAway\s*=\s*false/);
  });

  it("the install-permission request waits for the user to come back, then reports the real grant", () => {
    const body = kt.slice(kt.indexOf('"installPackages" -> {'), kt.indexOf('"installPackages" -> {') + 900);
    // It used to return true the moment the Settings screen was opened.
    expect(body).toMatch(/awayLatch|pendingInstallPermLatch/);
    expect(body).toMatch(/canRequestPackageInstalls\(\)/);
    const perm = kt.slice(kt.indexOf("fun requestPermission("), kt.indexOf("fun pickDownloadFolder("));
    expect(perm).toMatch(/await\(/);
  });
});
