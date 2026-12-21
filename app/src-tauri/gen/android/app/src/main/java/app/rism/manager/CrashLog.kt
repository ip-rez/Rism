package app.rism.manager

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log
import androidx.core.content.FileProvider
import java.io.File

/**
 * One crash log for the whole app: `<filesDir>/logs/rism-crash.log`.
 *
 * Three writers, one file:
 *  - [record] — Kotlin uncaught exceptions and anything the shell wants on record;
 *  - the Rust panic hook (it resolves this same file through the `filesDir` JNI bridge);
 *  - [recordPreviousExit] — why the *previous* process ended, as the system reported it. This is the
 *    only witness to a death nothing in-process can catch: a JNI local-reference overflow, an OOM /
 *    low-memory kill, a native SIGSEGV, an ANR. Those leave no Java exception and no Rust panic.
 *
 * Read it in Settings › Crash log, or share it from there.
 */
object CrashLog {
  private const val TAG = "RismCrash"
  private const val PREFS = "rism_android_prefs"
  private const val KEY_LAST_EXIT_TS = "last_exit_recorded_ts"
  private const val MAX_TAIL_BYTES = 64 * 1024
  private const val MAX_TRACE_LINES = 120

  fun file(ctx: Context): File = File(ctx.filesDir, "logs/rism-crash.log").apply { parentFile?.mkdirs() }

  fun append(ctx: Context, text: String) {
    try {
      file(ctx).appendText(text)
    } catch (t: Throwable) {
      Log.w(TAG, "could not write the crash log", t)
    }
  }

  /** Appends one timestamped entry with the throwable's stack trace. */
  fun record(ctx: Context, msg: String, err: Throwable?) {
    try {
      Log.e(TAG, msg, err)
      val ts = java.text.SimpleDateFormat("yyyy-MM-dd HH:mm:ss.SSS", java.util.Locale.US).format(java.util.Date())
      val sw = java.io.StringWriter()
      if (err != null) err.printStackTrace(java.io.PrintWriter(sw))
      append(ctx, "[$ts] $msg\n$sw\n")
    } catch (_: Throwable) {
    }
  }

  /** The newest part of the log (at most [maxBytes]), newest last; "" when there is none. */
  fun readTail(ctx: Context, maxBytes: Int = MAX_TAIL_BYTES): String {
    return try {
      val f = file(ctx)
      if (!f.isFile || f.length() == 0L) return ""
      val bytes = f.readBytes()
      val start = if (bytes.size > maxBytes) {
        // Start at the next line boundary so the first line is whole.
        var i = bytes.size - maxBytes
        while (i < bytes.size && bytes[i] != '\n'.code.toByte()) i++
        i + 1
      } else {
        0
      }
      String(bytes, start, bytes.size - start, Charsets.UTF_8)
    } catch (_: Throwable) {
      ""
    }
  }

  /** Copies the log into the share cache and opens the system share sheet. */
  fun share(ctx: Context): Boolean {
    return try {
      val src = file(ctx)
      if (!src.isFile) return false
      val shareDir = File(ctx.cacheDir, "share").apply { mkdirs() }
      val dest = File(shareDir, "rism-crash-log.txt")
      src.copyTo(dest, overwrite = true)
      val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.fileprovider", dest)
      val send = Intent(Intent.ACTION_SEND).apply {
        type = "text/plain"
        putExtra(Intent.EXTRA_STREAM, uri)
        putExtra(Intent.EXTRA_SUBJECT, "Rism crash log")
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
      }
      ctx.startActivity(Intent.createChooser(send, "Share crash log").apply {
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      })
      true
    } catch (t: Throwable) {
      Log.w(TAG, "could not share the crash log", t)
      false
    }
  }

  /**
   * Records why the previous process ended, once per exit (API 30+). Called at startup right after
   * the uncaught-exception handler is installed, so a crash-loop leaves a trail instead of silence.
   */
  fun recordPreviousExit(ctx: Context) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
    try {
      val am = ctx.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager ?: return
      val exits = am.getHistoricalProcessExitReasons(ctx.packageName, 0, 1)
      val last = exits.firstOrNull() ?: return
      val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
      if (prefs.getLong(KEY_LAST_EXIT_TS, -1L) == last.timestamp) return
      val reason = last.reason
      val fatal = reason == ApplicationExitInfo.REASON_CRASH_NATIVE ||
        reason == ApplicationExitInfo.REASON_CRASH ||
        reason == ApplicationExitInfo.REASON_ANR ||
        reason == ApplicationExitInfo.REASON_SIGNALED ||
        reason == ApplicationExitInfo.REASON_LOW_MEMORY
      // Public SDK accessors only: `status`, `pss`, `rss`, `timestamp`, `traceInputStream`.
      // (`getSubReason` exists in AOSP but is not in the public android.jar as of API 35.)
      val sb = StringBuilder()
      sb.append("[exit] ts=${last.timestamp} reason=$reason (${reasonName(reason)}) ")
        .append("status=${last.status} pss=${last.pss} rss=${last.rss} fatal=$fatal\n")
      if (fatal) {
        last.traceInputStream?.bufferedReader()?.useLines { lines ->
          lines.take(MAX_TRACE_LINES).forEach { sb.append("    ").append(it).append('\n') }
        }
      }
      append(ctx, sb.toString())
      prefs.edit().putLong(KEY_LAST_EXIT_TS, last.timestamp).apply()
    } catch (t: Throwable) {
      Log.w(TAG, "recordPreviousExit failed", t)
    }
  }

  private fun reasonName(reason: Int): String = when (reason) {
    ApplicationExitInfo.REASON_UNKNOWN -> "UNKNOWN"
    ApplicationExitInfo.REASON_EXIT_SELF -> "EXIT_SELF"
    ApplicationExitInfo.REASON_SIGNALED -> "SIGNALED"
    ApplicationExitInfo.REASON_LOW_MEMORY -> "LOW_MEMORY"
    ApplicationExitInfo.REASON_CRASH -> "CRASH"
    ApplicationExitInfo.REASON_CRASH_NATIVE -> "CRASH_NATIVE"
    ApplicationExitInfo.REASON_ANR -> "ANR"
    ApplicationExitInfo.REASON_INITIALIZATION_FAILURE -> "INITIALIZATION_FAILURE"
    ApplicationExitInfo.REASON_PERMISSION_CHANGE -> "PERMISSION_CHANGE"
    ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> "EXCESSIVE_RESOURCE_USAGE"
    ApplicationExitInfo.REASON_USER_REQUESTED -> "USER_REQUESTED"
    ApplicationExitInfo.REASON_USER_STOPPED -> "USER_STOPPED"
    ApplicationExitInfo.REASON_DEPENDENCY_DIED -> "DEPENDENCY_DIED"
    ApplicationExitInfo.REASON_OTHER -> "OTHER"
    ApplicationExitInfo.REASON_FREEZER -> "FREEZER"
    ApplicationExitInfo.REASON_PACKAGE_STATE_CHANGE -> "PACKAGE_STATE_CHANGE"
    ApplicationExitInfo.REASON_PACKAGE_UPDATED -> "PACKAGE_UPDATED"
    else -> "UNKNOWN"
  }
}
