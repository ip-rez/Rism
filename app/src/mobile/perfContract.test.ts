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
const jobs = read("../../../crates/prism-core/src/manager/jobs.rs");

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
