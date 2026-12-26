package app.rism.manager

import android.Manifest
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.PackageInfo
import android.content.pm.Signature
import android.content.res.Configuration
import android.graphics.Color
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.provider.Settings
import android.util.Log
import android.view.View
import android.webkit.WebView
import android.webkit.WebViewClient
import android.webkit.RenderProcessGoneDetail
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.app.ActivityCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.ScriptHandler
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.io.File
import java.io.FileInputStream
import java.lang.ref.WeakReference
import android.os.SystemClock
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import android.util.Base64 as AndroidBase64

class MainActivity : TauriActivity() {
  companion object {
    private const val APP_FOLDER = "Rism"
    private const val PREFS_NAME = "rism_android_prefs"
    private const val KEY_CUSTOM_DIR = "custom_download_dir"
    private const val KEY_SAF_TREE_URI = "saf_tree_uri"
    private const val DOCUMENTS_UI_PKG = "com.android.documentsui"
    private const val DOCUMENTS_UI_GOOGLE_PKG = "com.google.android.documentsui"
    // Picker components that may answer resolveActivity() for an APK but cannot install it.
    private val PICKER_PACKAGES = setOf("com.android.intentresolver", "android")
    // Package installers that ship with the OS. A store or file manager may also register for
    // APKs; when one of these is among the handlers it is the one the user expects (no chooser).
    val PLATFORM_INSTALLERS = listOf(
      "com.google.android.packageinstaller",
      "com.android.packageinstaller",
      "com.miui.packageinstaller",
      "com.android.permissioncontroller"
    )
    private val pendingShares = ConcurrentLinkedQueue<String>()
    /** `content://` URIs of .torrent files other apps handed to Rism; drained by `takePendingTorrent`. */
    private val pendingTorrents = ConcurrentLinkedQueue<String>()
    private val mainHandler = Handler(Looper.getMainLooper())
    private val urlPattern = Regex(
      "https?://[^\\s<>\"'()]+|ftps?://[^\\s<>\"'()]+|magnet:\\?[^\\s<>\"'()]+",
      RegexOption.IGNORE_CASE
    )

    @Volatile private var webViewRef: WeakReference<WebView>? = null
    @Volatile private var activityRef: WeakReference<MainActivity>? = null
    @Volatile private var appContextRef: WeakReference<Context>? = null
    // 0.9: the last insets Android reported, in physical pixels. Kept here whatever the
    // WebView's state is when they arrive, so an inset that lands before the WebView exists is
    // not lost (0.8 pushed them straight into the page and dropped them when there was none).
    @Volatile private var insetTopPx: Int = 0
    @Volatile private var insetBottomPx: Int = 0
    @Volatile private var insetsSeen: Boolean = false
    /** The handle of the document-start script currently registered, to replace it when the
     *  insets change: the script carries the values, and a document that begins to load must get
     *  the current ones. */
    @Volatile private var insetsScriptHandle: ScriptHandler? = null
    /** The (top, bottom, density) the registered script was built from; kept with the handle. */
    @Volatile private var insetsScriptFor: Triple<Int, Int, Float>? = null
    @Volatile private var cachedDownloadDir: String? = null
    @Volatile private var pendingPermLatch: CountDownLatch? = null
    @Volatile private var pendingPermResult: Boolean = false
    @Volatile private var pendingFolderLatch: CountDownLatch? = null
    @Volatile private var pendingFolderResult: String = ""
    private const val PERM_REQ_CODE = 9104
    /** The updater's last install attempt: when it was launched and which version was running,
     *  so `installOutcome` can tell "replaced" from "cancelled". */
    @Volatile private var installStartedAt: Long = 0L
    @Volatile private var installStartedVersionCode: Long = -1L
    /** True from launching the installer (or the install-permission screen) until `onResume`. */
    @Volatile private var installAway: Boolean = false
    /** Counted down by `onResume`: the install-permission request waits on it for the user. */
    @Volatile private var pendingInstallPermLatch: CountDownLatch? = null

    private fun isWritable(dir: File): Boolean {
      return try {
        if (!dir.exists() && !dir.mkdirs()) return false
        if (!dir.isDirectory) return false
        val probe = File(dir, ".rism_probe_${System.nanoTime()}")
        probe.writeText("ok")
        probe.delete()
        true
      } catch (_: Throwable) {
        false
      }
    }

    private const val TAG_CRASH = "RismCrash"

    private fun recordCrashLog(ctx: Context?, tag: String, msg: String, err: Throwable?) {
      try {
        Log.e(tag, msg, err)
        if (tag != TAG_CRASH) Log.e(TAG_CRASH, msg, err)
        // One file for every writer (Kotlin, the Rust panic hook, the previous-exit record).
        CrashLog.record(ctx ?: return, msg, err)
      } catch (_: Throwable) {
      }
    }

    /** Absolute path of the app's private files dir, for the Rust panic hook (same crash-log file). */
    @JvmStatic
    fun filesDir(): String = appContextRef?.get()?.filesDir?.absolutePath
      ?: activityRef?.get()?.applicationContext?.filesDir?.absolutePath
      ?: ""

    @JvmStatic
    fun readCrashLog(): String {
      val ctx = appContextRef?.get() ?: activityRef?.get()?.applicationContext ?: return ""
      return CrashLog.readTail(ctx)
    }

    @JvmStatic
    fun shareCrashLog(): Boolean {
      val ctx = appContextRef?.get() ?: activityRef?.get()?.applicationContext ?: return false
      return CrashLog.share(ctx)
    }

    /**
     * Single canonical download folder: /storage/emulated/0/Download/Rism.
     * Visible directly in every Android file manager under Download/Rism/<Category>/.
     */
    @Suppress("DEPRECATION")
    fun canonicalDownloadDir(): File {
      return File(
        Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
        APP_FOLDER
      )
    }

    fun activeDownloadDir(ctx: Context): File {
      val prefs = ctx.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
      val custom = prefs.getString(KEY_CUSTOM_DIR, null)?.trim()
      if (!custom.isNullOrEmpty() && custom.startsWith("/")) {
        val f = File(custom)
        if (isWritable(f)) return f
      }
      return canonicalDownloadDir()
    }

    fun resolveDefaultDownloadDir(ctx: Context): String {
      val dir = activeDownloadDir(ctx)
      try { dir.mkdirs() } catch (_: Throwable) {}
      cachedDownloadDir = dir.absolutePath
      return dir.absolutePath
    }

    @JvmStatic
    fun resolveDefaultDownloadDir(): String {
      val ctx = activityRef?.get()?.applicationContext ?: appContextRef?.get()
      if (ctx != null) return resolveDefaultDownloadDir(ctx)
      return cachedDownloadDir ?: "/storage/emulated/0/Download/$APP_FOLDER"
    }

    @JvmStatic
    fun isDirectDownloadWritable(): Boolean {
      return isWritable(canonicalDownloadDir())
    }

    /**
     * Publishes a completed file into public /storage/emulated/0/Download/Rism/<Category>/.
     * Idempotent and panic-free: if the file is already in Download/Rism, scans and returns it;
     * otherwise tries direct copy or MediaStore.Downloads (zero storage permission needed on Android 10+).
     */
    @JvmStatic
    fun publishToDownloads(stagingPath: String, fileName: String, category: String, mimeType: String): String {
      val src = File(stagingPath)
      if (!src.isFile) return stagingPath
      val ctx = activityRef?.get()?.applicationContext ?: appContextRef?.get() ?: return stagingPath
      val cleanCat = category.trim().trim('/', '\\')
      val subFolder = if (cleanCat.isEmpty() || cleanCat.equals("other", ignoreCase = true)) {
        APP_FOLDER
      } else {
        "$APP_FOLDER/$cleanCat"
      }
      val canonicalRoot = canonicalDownloadDir().absolutePath
      // Already published inside Download/Rism: just trigger media scan idempotently.
      if (src.absolutePath.startsWith(canonicalRoot)) {
        scanMediaFile(ctx, src.absolutePath, mimeType)
        return src.absolutePath
      }
      // First try direct copy into active download dir (if writable)
      val activeRoot = activeDownloadDir(ctx)
      val directDir = if (subFolder == APP_FOLDER) activeRoot else File(activeRoot, cleanCat)
      if (isWritable(directDir)) {
        val dest = uniqueFile(directDir, fileName)
        try {
          src.copyTo(dest, overwrite = false)
          src.delete()
          scanMediaFile(ctx, dest.absolutePath, mimeType)
          return dest.absolutePath
        } catch (t: Throwable) {
          Log.w(TAG_RISM, "Direct copy failed, falling back to MediaStore", t)
        }
      }
      // Scoped storage path: MediaStore.Downloads with RELATIVE_PATH = Download/Rism/<Category>
      // Requires ZERO storage/media permissions on Android 10+ (API 29+).
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        var insertedUri: Uri? = null
        try {
          val resolver = ctx.contentResolver
          val relPath = "${Environment.DIRECTORY_DOWNLOADS}/$subFolder"
          val targetName = resolveMediaStoreName(ctx, relPath, fileName)
          val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, targetName)
            put(MediaStore.Downloads.MIME_TYPE, mimeType.ifBlank { "application/octet-stream" })
            put(MediaStore.Downloads.RELATIVE_PATH, relPath)
            put(MediaStore.Downloads.IS_PENDING, 1)
          }
          val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
          insertedUri = uri
          if (uri != null) {
            val outStream = resolver.openOutputStream(uri)
            if (outStream != null) {
              outStream.use { out ->
                FileInputStream(src).use { inp -> inp.copyTo(out, 64 * 1024) }
                out.flush()
              }
              values.clear()
              values.put(MediaStore.Downloads.IS_PENDING, 0)
              resolver.update(uri, values, null, null)
              src.delete()
              return File(canonicalRoot, if (cleanCat.isEmpty() || cleanCat.equals("other", true)) targetName else "$cleanCat/$targetName").absolutePath
            } else {
              resolver.delete(uri, null, null)
            }
          }
        } catch (t: Throwable) {
          recordCrashLog(ctx, TAG_RISM, "MediaStore publish failed for $fileName", t)
          try { insertedUri?.let { ctx.contentResolver.delete(it, null, null) } } catch (_: Throwable) {}
        }
      }
      return stagingPath
    }

    @Suppress("DEPRECATION")
    private fun resolveMediaStoreName(ctx: Context, relPath: String, wanted: String): String {
      val dot = wanted.lastIndexOf('.')
      val stem = if (dot > 0) wanted.substring(0, dot) else wanted
      val ext = if (dot > 0) wanted.substring(dot) else ""
      val existing = HashSet<String>()
      try {
        val proj = arrayOf(MediaStore.Downloads.DISPLAY_NAME)
        val sel = "${MediaStore.Downloads.RELATIVE_PATH} = ?"
        val args = arrayOf("$relPath/")
        ctx.contentResolver.query(MediaStore.Downloads.EXTERNAL_CONTENT_URI, proj, sel, args, null)?.use { c ->
          while (c.moveToNext()) {
            c.getString(0)?.let { existing.add(it) }
          }
        }
      } catch (_: Throwable) {}
      if (!existing.contains(wanted)) return wanted
      for (n in 1..9999) {
        val cand = "$stem ($n)$ext"
        if (!existing.contains(cand)) return cand
      }
      return wanted
    }

    private fun uniqueFile(dir: File, wanted: String): File {
      var f = File(dir, wanted)
      if (!f.exists()) return f
      val dot = wanted.lastIndexOf('.')
      val stem = if (dot > 0) wanted.substring(0, dot) else wanted
      val ext = if (dot > 0) wanted.substring(dot) else ""
      for (n in 1..9999) {
        f = File(dir, "$stem ($n)$ext")
        if (!f.exists()) return f
      }
      return File(dir, wanted)
    }

    private fun scanMediaFile(ctx: Context, path: String, mime: String) {
      try {
        MediaScannerConnection.scanFile(ctx.applicationContext, arrayOf(path), arrayOf(mime.ifBlank { null }), null)
      } catch (_: Throwable) {}
    }

    private fun mimeForPath(path: String, explicitMime: String): String {
      if (explicitMime.isNotBlank() && explicitMime != "*/*") return explicitMime
      val ext = path.substringAfterLast('.', "").lowercase()
      return when (ext) {
        "apk" -> "application/vnd.android.package-archive"
        "xapk", "apks" -> "application/octet-stream"
        "pdf" -> "application/pdf"
        "mp4", "m4v" -> "video/mp4"
        "mkv" -> "video/x-matroska"
        "webm" -> "video/webm"
        "mov" -> "video/quicktime"
        "mp3" -> "audio/mpeg"
        "m4a" -> "audio/mp4"
        "flac" -> "audio/flac"
        "wav" -> "audio/wav"
        "ogg", "opus" -> "audio/ogg"
        "jpg", "jpeg" -> "image/jpeg"
        "png" -> "image/png"
        "webp" -> "image/webp"
        "gif" -> "image/gif"
        "txt", "md", "log" -> "text/plain"
        "json" -> "application/json"
        "html", "htm" -> "text/html"
        "zip" -> "application/zip"
        "rar" -> "application/vnd.rar"
        "7z" -> "application/x-7z-compressed"
        "tar" -> "application/x-tar"
        "gz" -> "application/gzip"
        "doc" -> "application/msword"
        "docx" -> "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        "xls" -> "application/vnd.ms-excel"
        "xlsx" -> "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
        "ppt" -> "application/vnd.ms-powerpoint"
        "pptx" -> "application/vnd.openxmlformats-officedocument.presentationml.presentation"
        "epub" -> "application/epub+zip"
        else -> "*/*"
      }
    }

    /**
     * Resolves a file path (direct File or MediaStore Downloads URI) into a shareable content:// URI.
     */
    private fun resolveContentUri(ctx: Context, path: String, mime: String): Uri? {
      val file = File(path)
      if (file.isFile) {
        return try {
          FileProvider.getUriForFile(ctx, "${ctx.packageName}.fileprovider", file)
        } catch (t: Throwable) {
          Log.e(TAG_RISM, "FileProvider.getUriForFile failed for $path", t)
          null
        }
      }
      // Fallback: look up in MediaStore Downloads by relative path (e.g. Download/Rism/APK/foo.apk)
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && path.contains("/$APP_FOLDER/")) {
        try {
          val after = path.substringAfter("/$APP_FOLDER/")
          val relDir = if (after.contains('/')) {
            "${Environment.DIRECTORY_DOWNLOADS}/$APP_FOLDER/${after.substringBeforeLast('/')}/"
          } else {
            "${Environment.DIRECTORY_DOWNLOADS}/$APP_FOLDER/"
          }
          val displayName = after.substringAfterLast('/')
          val resolver = ctx.contentResolver
          val sel = "${MediaStore.Downloads.RELATIVE_PATH} = ? AND ${MediaStore.Downloads.DISPLAY_NAME} = ?"
          resolver.query(
            MediaStore.Downloads.EXTERNAL_CONTENT_URI,
            arrayOf(MediaStore.Downloads._ID),
            sel,
            arrayOf(relDir, displayName),
            null
          )?.use { c ->
            if (c.moveToFirst()) {
              val id = c.getLong(0)
              return Uri.withAppendedPath(MediaStore.Downloads.EXTERNAL_CONTENT_URI, id.toString())
            }
          }
        } catch (_: Throwable) {}
      }
      return null
    }

    /**
     * Opens a downloaded file cleanly.
     * For APKs: launches the package installer directly (NO "Open with" chooser).
     * Returns "ok", "needs_install_permission", "not_found", "no_app", or "error".
     */
    @JvmStatic
    fun openFile(path: String, mimeType: String): String {
      val act = activityRef?.get() ?: return "error"
      val mime = mimeForPath(path, mimeType)
      val targetUri = uriForOpenFile(act, path, mime) ?: return "not_found"
      val isApk = mime == "application/vnd.android.package-archive" || path.endsWith(".apk", ignoreCase = true)
      if (isApk && !act.packageManager.canRequestPackageInstalls()) {
        return "needs_install_permission"
      }
      if (isApk) {
        return try {
          // ACTION_VIEW with the APK MIME type is what every package installer handles.
          val installIntent = buildInstallIntent(targetUri)
          // Pinning to whatever resolveActivity() returns launched the system resolver on
          // Android 16 / HyperOS 3, which has no activity for the intent -> the generic toast
          // (bugfix8). Ask for the real handlers instead; no handler is a specific error.
          if (!narrowToHandler(act, installIntent)) return "no_app"
          act.startActivity(installIntent)
          "ok"
        } catch (t: Throwable) {
          recordCrashLog(act, TAG_RISM, "APK install launch failed for $path", t)
          "error"
        }
      }
      return try {
        val intent = Intent(Intent.ACTION_VIEW).apply {
          setDataAndType(targetUri, mime)
          addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
          addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        act.startActivity(intent)
        "ok"
      } catch (_: android.content.ActivityNotFoundException) {
        try {
          val fallback = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(targetUri, "*/*")
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
          }
          act.startActivity(fallback)
          "ok"
        } catch (_: Throwable) {
          "no_app"
        }
      } catch (t: Throwable) {
        recordCrashLog(act, TAG_RISM, "openFile failed for $path", t)
        "error"
      }
    }

    /**
     * The URI `openFile` hands to the system for `path`, or null when there is no file to open.
     */
    @JvmStatic
    fun uriForOpenFile(ctx: Context, path: String, mime: String): Uri? {
      val fileOnDisk = File(path)
      return resolveContentUri(ctx, path, mime) ?: if (fileOnDisk.isFile) Uri.fromFile(fileOnDisk) else null
    }

    /**
     * The intent the update APK is handed to the installer with. The `content://` URI comes
     * from the app's FileProvider; `ClipData` carries it alongside the MIME type so every
     * installer — the AOSP one, Google's Play-managed one, and OEM ones such as HyperOS's —
     * reads the same URI and the same read grant, whichever of the two they look at.
     */
    @JvmStatic
    fun buildInstallIntent(uri: Uri): Intent {
      return Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, "application/vnd.android.package-archive")
        clipData = android.content.ClipData.newRawUri("Rism update", uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      }
    }

    /**
     * True when a real installer can handle `intent`, false when nothing can. Pins `intent` only
     * to an installer, never to a picker (the system resolver, the chooser). With several
     * installers the platform one wins, so no "Open with" sheet appears.
     */
    @JvmStatic
    fun narrowToHandler(ctx: Context, intent: Intent): Boolean {
      val pm = ctx.packageManager
      val handlers = pm.queryIntentActivities(intent, 0)
        .map { it.activityInfo }
        .filter { it.exported && it.isEnabled }
        .map { it.packageName }
        .filter { it != ctx.packageName && it !in PICKER_PACKAGES }
        .distinct()
      if (handlers.isEmpty()) return false
      // A store or file manager may also register for APKs: the platform installer opens directly.
      (handlers.firstOrNull { it in PLATFORM_INSTALLERS } ?: handlers.singleOrNull())
        ?.let(intent::setPackage)
      return true
    }

    /**
     * Launches the system installer for the verified update APK. The contract with Rust
     * (`MainActivity.installApk(String) -> String`, looked up by name and signature — it is
     * pinned in proguard-rules.pro and checked in the shipped dex by the CI):
     *
     *   "ok"                       the installer is up; what became of it is [installOutcome]
     *   "needs_install_permission" the user has not allowed Rism to install apps
     *   "not_found"                there is no readable APK at `path`
     *   "no_uri"                   the APK exists but no installer could be given access to it
     *   "no_app"                   nothing on this device can install an APK
     *   "permission_denied"        Android refused to let the installer read the file
     *   "no_activity"              the installer refused to open (gone, disabled, busy)
     *   "install_failed:<Class>"   Android threw while launching; the class is for the log
     *   "no_activity_ref"          Rism has no foreground activity to launch from
     *   "launcher_timeout"         the main thread did not get to it in time
     *
     * No path answers "error": every answer is one the UI can say in words, with a way
     * forward. Nothing here throws to the bridge — an exception on the way is recorded in the
     * crash log with the path and the stack, and answered by code.
     */
    @JvmStatic
    fun installApk(path: String): String {
      val act = activityRef?.get() ?: return "no_activity_ref"
      // An activity on its way out cannot launch another activity (its main thread may not
      // get to the runnable before it goes). `runOnUiThread` returns Unit, not a Boolean.
      if (act.isFinishing || act.isDestroyed) return "no_activity_ref"
      val result = arrayOf<String?>(null)
      val done = CountDownLatch(1)
      // startActivity must run on the main thread; the bridge calls this from a worker.
      act.runOnUiThread {
        try {
          result[0] = launchInstaller(act, path)
        } catch (t: Throwable) {
          recordCrashLog(act, TAG_RISM, "installApk: Android threw while launching the installer for $path", t)
          result[0] = InstallContract.launchFailure(t)
        } finally {
          done.countDown()
        }
      }
      // The main thread is normally here at once. If it never comes (an ANR, a destroyed
      // activity) the wait is bounded, and the sheet gets a code — never a hang, never "error".
      if (!done.await(10, TimeUnit.SECONDS)) return "launcher_timeout"
      return result[0] ?: "install_failed:unknown"
    }

    private fun launchInstaller(act: MainActivity, path: String): String {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !act.packageManager.canRequestPackageInstalls()) {
        return "needs_install_permission"
      }
      if (!InstallContract.apkIsInstallable(path)) {
        recordCrashLog(act, TAG_RISM, "installApk: no complete APK at $path", null)
        return "not_found"
      }
      val targetUri = uriForOpenFile(act, path, "application/vnd.android.package-archive")
        ?: return "no_uri"
      val installIntent = buildInstallIntent(targetUri)
      if (!narrowToHandler(act, installIntent)) return "no_app"
      // Remember what is running now: a different version code after this means "installed".
      installStartedVersionCode = try {
        val pkg = act.packageManager.getPackageInfo(act.packageName, 0)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) pkg.longVersionCode else @Suppress("DEPRECATION") pkg.versionCode.toLong()
      } catch (_: Throwable) { -1L }
      installStartedAt = SystemClock.elapsedRealtime()
      installAway = true
      // The one installer this goes to, by name: the grant below is for it alone.
      installIntent.`package`?.let { pkg ->
        try {
          // Explicit, in addition to the flag: some OEM installers (HyperOS/MIUI among them)
          // look the permission up on the target package, and a ClipData-less intent's flag
          // is not always carried through to their process.
          act.grantUriPermission(pkg, targetUri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (t: Throwable) {
          recordCrashLog(act, TAG_RISM, "installApk: could not grant $pkg read access to the update", t)
        }
      }
      try {
        act.startActivity(installIntent)
        return "ok"
      } catch (t: Throwable) {
        recordCrashLog(act, TAG_RISM, "installApk: the installer could not be opened", t)
        return InstallContract.launchFailure(t)
      }
    }

    /**
     * What became of the install the updater launched, from the device's own state:
     * "installed" (the running version changed: the app is being replaced), "needs_permission",
     * "pending" (the user is still away in the installer), or "not_installed" (cancelled/refused).
     */
    @JvmStatic
    fun installOutcome(): String {
      val ctx = activityRef?.get()?.applicationContext ?: appContextRef?.get() ?: return "not_installed"
      return try {
        val now = try {
          val pkg = ctx.packageManager.getPackageInfo(ctx.packageName, 0)
          if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) pkg.longVersionCode else @Suppress("DEPRECATION") pkg.versionCode.toLong()
        } catch (_: Throwable) { -1L }
        val canInstall = Build.VERSION.SDK_INT < Build.VERSION_CODES.O ||
          ctx.packageManager.canRequestPackageInstalls()
        InstallContract.outcome(installStartedVersionCode, now, canInstall, installAway)
      } catch (t: Throwable) {
        recordCrashLog(ctx, TAG_RISM, "installOutcome failed safely", t)
        "not_installed"
      }
    }

    @JvmStatic
    fun openFolder(path: String): String {
      val act = activityRef?.get() ?: return "error"
      val docUri = buildDocumentsUiUri(path)
      val rootUri = Uri.parse("content://com.android.externalstorage.documents/root/primary")
      val candidates = listOf(
        docUri to DOCUMENTS_UI_PKG,
        docUri to DOCUMENTS_UI_GOOGLE_PKG,
        rootUri to DOCUMENTS_UI_PKG,
        rootUri to DOCUMENTS_UI_GOOGLE_PKG,
        docUri to null,
        rootUri to null
      )
      for ((uri, pkg) in candidates) {
        try {
          val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, "vnd.android.document/directory")
            if (pkg != null) setPackage(pkg)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
          }
          if (intent.resolveActivity(act.packageManager) != null) {
            act.startActivity(intent)
            return "ok"
          }
        } catch (_: Throwable) {
        }
      }
      return "no_app"
    }

    private fun buildDocumentsUiUri(path: String): Uri {
      val norm = path.trimEnd('/', '\\')
      val marker = "/Download/"
      val idx = norm.indexOf(marker)
      val rel = if (idx >= 0) {
        norm.substring(idx + 1).trimStart('/', '\\')
      } else {
        "Download/$APP_FOLDER"
      }
      val docId = if (rel.isEmpty() || rel == "Download") "primary:" else "primary:$rel"
      return try {
        DocumentsContract.buildDocumentUri("com.android.externalstorage.documents", docId)
      } catch (_: Throwable) {
        Uri.parse("content://com.android.externalstorage.documents/document/${Uri.encode(docId)}")
      }
    }

    /**
     * Rism saves to Download/Rism/<Category>/ via scoped storage / MediaStore.Downloads (zero media
     * permissions required on Android 10+). Returns true when default Download/Rism is available
     * (always true on API 29+, or writable on API <= 28) or when a custom SAF folder grant is persisted.
     * NEVER requests photos/videos media permissions or all-files access.
     */
    private fun hasStorageAccess(act: MainActivity): Boolean {
      val prefs = act.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
      val safUri = prefs.getString(KEY_SAF_TREE_URI, null)
      if (!safUri.isNullOrBlank()) {
        val persisted = act.contentResolver.persistedUriPermissions.any {
          it.uri.toString() == safUri && it.isWritePermission
        }
        if (persisted) return true
      }
      // Default Download/Rism uses scoped storage / MediaStore on Android 10+ (no permission required)
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) return true
      // Android 7-9 (API 24-28): either app-scoped MediaStore Downloads or WRITE_EXTERNAL_STORAGE
      return isWritable(canonicalDownloadDir()) ||
        ContextCompat.checkSelfPermission(act, Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED
    }

    private fun storageMode(act: MainActivity): String {
      val prefs = act.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
      val custom = prefs.getString(KEY_CUSTOM_DIR, null)
      return when {
        !custom.isNullOrBlank() -> "saf"
        else -> "scoped"
      }
    }

    /** Returns JSON snapshot of Android runtime/special permission states. */
    @JvmStatic
    fun getPermissionStates(): String {
      val act = activityRef?.get() ?: return "{}"
      val sdk = Build.VERSION.SDK_INT
      val notif = canPostNotifications(act)
      val storage = hasStorageAccess(act)
      val install = if (sdk >= Build.VERSION_CODES.O) act.packageManager.canRequestPackageInstalls() else true
      val dir = resolveDefaultDownloadDir(act)
      return org.json.JSONObject().apply {
        put("sdkInt", sdk)
        put("notifications", notif)
        put("storage", storage)
        put("installPackages", install)
        put("storageMode", storageMode(act))
        put("downloadDir", dir)
      }.toString()
    }

    /** What the updater needs to know about this device and this install, as JSON. */
    @JvmStatic
    fun updaterInfo(): String {
      val ctx = activityRef?.get()?.applicationContext ?: appContextRef?.get() ?: return "{}"
      return try {
        val abi = Build.SUPPORTED_ABIS?.firstOrNull() ?: "unknown"
        val pkg = ctx.packageManager.getPackageInfo(ctx.packageName, 0)
        val versionCode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
          pkg.longVersionCode
        } else {
          @Suppress("DEPRECATION")
          pkg.versionCode.toLong()
        }
        org.json.JSONObject().apply {
          put("abi", abi)
          put("packageName", ctx.packageName)
          put("versionName", pkg.versionName ?: "")
          put("versionCode", versionCode)
        }.toString()
      } catch (t: Throwable) {
        recordCrashLog(ctx, TAG_RISM, "updaterInfo failed safely", t)
        "{}"
      }
    }

    /**
     * Whether the APK at `path` is this app, signed by the same key: the package name must be
     * this app's and the signing certificate must be the one this install carries. Anything
     * else (another app, a re-signed build, a corrupt file) is refused before the installer
     * sees it. Returns "ok" or the reason it was refused.
     */
    @JvmStatic
    fun verifyApk(path: String): String {
      val ctx = activityRef?.get()?.applicationContext ?: appContextRef?.get() ?: return "no_context"
      return try {
        val file = File(path)
        if (!file.isFile) return "not_found"
        val pm = ctx.packageManager
        val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
          PackageManager.GET_SIGNING_CERTIFICATES
        } else {
          @Suppress("DEPRECATION")
          PackageManager.GET_SIGNATURES
        }
        val downloaded = pm.getPackageArchiveInfo(path, flags)
          ?: return "not_an_apk"
        if (downloaded.applicationInfo == null) return "not_an_apk"
        downloaded.applicationInfo!!.sourceDir = path
        if (downloaded.packageName != ctx.packageName) {
          return "other_app:${downloaded.packageName}"
        }
        val mine = pm.getPackageInfo(ctx.packageName, flags)
        val mineCerts = signingCertificates(mine)
        val theirs = signingCertificates(downloaded)
        if (mineCerts.isEmpty() || theirs.isEmpty()) return "no_signature"
        if (!mineCerts.all { it in theirs } || !theirs.all { it in mineCerts }) {
          return "signature_mismatch"
        }
        "ok"
      } catch (t: Throwable) {
        recordCrashLog(ctx, TAG_RISM, "verifyApk failed safely", t)
        "error:${t.javaClass.simpleName}"
      }
    }

    /** The SHA-256 of each signing certificate of `info`, as hex. */
    private fun signingCertificates(info: PackageInfo): Set<String> {
      val signatures: Array<Signature>? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        info.signingInfo?.apkContentsSigners
      } else {
        @Suppress("DEPRECATION")
        info.signatures
      }
      return signatures.orEmpty().map { sig ->
        val md = java.security.MessageDigest.getInstance("SHA-256")
        md.update(sig.toByteArray())
        md.digest().joinToString("") { b -> String.format("%02x", b) }
      }.toSet()
    }

    /**
     * Triggers the real Android system permission dialog/prompt for `perm`:
     * - "notifications": POST_NOTIFICATIONS on API 33+
     * - "storage": NEVER requests photos/videos media permissions; confirms scoped Download/Rism
     *   (or WRITE_EXTERNAL_STORAGE only on Android 7-9 if needed)
     * - "installPackages": ACTION_MANAGE_UNKNOWN_APP_SOURCES for this app
     */
    @JvmStatic
    fun requestPermission(perm: String): Boolean {
      val act = activityRef?.get() ?: return false
      val runAction: () -> Unit = {
        when (perm) {
          "notifications" -> {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
              pendingPermLatch = CountDownLatch(1)
              ActivityCompat.requestPermissions(act, arrayOf(Manifest.permission.POST_NOTIFICATIONS), PERM_REQ_CODE)
            } else {
              pendingPermResult = true
            }
          }
          "storage" -> {
            // Android 10+ (API 29+) Download/Rism via MediaStore/scoped storage needs NO permission.
            // NEVER request photos/videos media permissions.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
              pendingPermResult = true
            } else {
              val granted = isWritable(canonicalDownloadDir()) ||
                ContextCompat.checkSelfPermission(act, Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED
              if (granted) {
                pendingPermResult = true
              } else {
                pendingPermLatch = CountDownLatch(1)
                ActivityCompat.requestPermissions(
                  act,
                  arrayOf(Manifest.permission.WRITE_EXTERNAL_STORAGE, Manifest.permission.READ_EXTERNAL_STORAGE),
                  PERM_REQ_CODE
                )
              }
            }
          }
          "installPackages" -> {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !act.packageManager.canRequestPackageInstalls()) {
              // The Settings screen opens; the user decides there and comes back. Until then the
              // answer is NOT "granted" (it used to be, and the installer was asked at once).
              pendingInstallPermLatch = CountDownLatch(1)
              installAway = true
              try {
                val intent = Intent(
                  Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                  Uri.parse("package:${act.packageName}")
                ).apply { addFlags(Intent.FLAG_ACTIVITY_NEW_TASK) }
                act.startActivity(intent)
              } catch (t: Throwable) {
                recordCrashLog(act, TAG_RISM, "Failed to open unknown sources settings", t)
                pendingInstallPermLatch?.countDown()
              }
            } else {
              pendingPermResult = true
            }
          }
        }
      }
      if (Looper.myLooper() == Looper.getMainLooper()) runAction()
      else {
        val started = CountDownLatch(1)
        act.runOnUiThread { runAction(); started.countDown() }
        started.await(400, TimeUnit.MILLISECONDS)
      }
      val isRuntimeDialog = (perm == "notifications" && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) ||
        (perm == "storage" && Build.VERSION.SDK_INT < Build.VERSION_CODES.Q)
      if (isRuntimeDialog) {
        pendingPermLatch?.await(15, TimeUnit.SECONDS)
        return pendingPermResult
      }
      if (perm == "installPackages") {
        // Wait for the user's return from Settings (bounded), then report what is really granted.
        // Never on the main thread (the bridge calls this from a worker): waiting there is an ANR.
        if (pendingInstallPermLatch != null && Looper.myLooper() != Looper.getMainLooper()) {
          pendingInstallPermLatch?.await(90, TimeUnit.SECONDS)
        }
        pendingInstallPermLatch = null
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.O ||
          act.packageManager.canRequestPackageInstalls()
      }
      return true
    }

    /**
     * Launches Android Storage Access Framework OpenDocumentTree folder picker
     * and persists the URI permission grant for future sessions.
     */
    @JvmStatic
    fun pickDownloadFolder(): String {
      val act = activityRef?.get() ?: return ""
      val latch = CountDownLatch(1)
      pendingFolderLatch = latch
      pendingFolderResult = ""
      act.runOnUiThread {
        try {
          val initialUri = buildDocumentsUiUri(canonicalDownloadDir().absolutePath)
          act.pickFolderLauncher.launch(initialUri)
        } catch (_: Throwable) {
          try {
            act.pickFolderLauncher.launch(null)
          } catch (_: Throwable) {
            latch.countDown()
          }
        }
      }
      latch.await(60, TimeUnit.SECONDS)
      return pendingFolderResult
    }

    private fun resolveTreeUriToPath(treeUri: Uri): String? {
      return try {
        val docId = DocumentsContract.getTreeDocumentId(treeUri) ?: return null
        val parts = docId.split(":", limit = 2)
        if (parts.size != 2) return null
        val volume = parts[0]
        val rel = parts[1].trimStart('/', '\\')
        if (volume.equals("primary", ignoreCase = true)) {
          @Suppress("DEPRECATION")
          val base = Environment.getExternalStorageDirectory().absolutePath
          if (rel.isEmpty()) base else "$base/$rel"
        } else {
          null
        }
      } catch (_: Throwable) {
        null
      }
    }

    @JvmStatic
    fun openAppSettings(): Boolean {
      val act = activityRef?.get() ?: return false
      return try {
        val intent = Intent(
          Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
          Uri.fromParts("package", act.packageName, null)
        ).apply { addFlags(Intent.FLAG_ACTIVITY_NEW_TASK) }
        act.startActivity(intent)
        true
      } catch (_: Throwable) {
        false
      }
    }

    @JvmStatic
    fun vibrateHaptic(style: String): Boolean {
      val act = activityRef?.get() ?: return false
      return try {
        val vibrator: Vibrator? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
          val vm = act.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager
          vm?.defaultVibrator
        } else {
          @Suppress("DEPRECATION")
          act.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
        }
        if (vibrator == null || !vibrator.hasVibrator()) return false
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && style == "light") {
          vibrator.vibrate(VibrationEffect.createPredefined(VibrationEffect.EFFECT_TICK))
          return true
        }
        val ms = when (style) {
          "success" -> longArrayOf(14, 42, 22)
          "warning" -> longArrayOf(24, 36, 24)
          "error" -> longArrayOf(36, 45, 50)
          else -> longArrayOf(12)
        }
        val amps = when (style) {
          "success" -> intArrayOf(90, 0, 150)
          "warning" -> intArrayOf(120, 0, 120)
          "error" -> intArrayOf(160, 0, 200)
          else -> intArrayOf(80)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
          vibrator.vibrate(VibrationEffect.createWaveform(ms, amps, -1))
        } else {
          @Suppress("DEPRECATION")
          vibrator.vibrate(ms.firstOrNull() ?: 14L)
        }
        true
      } catch (_: Throwable) {
        false
      }
    }

    /**
     * Starts the foreground download service safely using an IMMUTABLE PendingIntent on Android 8+
     * so Android 14+ NEVER throws IllegalArgumentException (mutable PendingIntent) and strict OEMs
     * never crash the process with background-start IllegalStateException.
     */
    @JvmStatic
    fun startDownloadService(payloadJson: String): Boolean {
      val act = activityRef?.get()
      val ctx = act?.applicationContext ?: appContextRef?.get() ?: return false
      return try {
        ensureNotificationChannels(ctx)
        val intent = Intent(ctx, RismDownloadService::class.java).apply {
          action = ACTION_START
          putExtra(EXTRA_PAYLOAD, payloadJson)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
          val pi = PendingIntent.getForegroundService(
            ctx,
            9201,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
          )
          try {
            pi.send()
          } catch (t: Throwable) {
            // Fallback to direct startForegroundService only if allowed; catch so process never dies.
            Log.w(TAG_RISM, "PendingIntent.getForegroundService.send failed, trying startForegroundService", t)
            ContextCompat.startForegroundService(ctx, intent)
          }
        } else {
          ctx.startService(intent)
        }
        true
      } catch (t: Throwable) {
        recordCrashLog(ctx, TAG_RISM, "startDownloadService degraded safely", t)
        false
      }
    }

  @JvmStatic
  fun updateDownloadService(payloadJson: String): Boolean {
      val act = activityRef?.get()
      val ctx = act?.applicationContext ?: appContextRef?.get() ?: return false
      return try {
        if (RismDownloadService.isForeground) {
          // Already in the foreground state: refresh the notification in place. No service start,
          // so nothing here can be refused as a background start.
          ensureNotificationChannels(ctx)
          NotificationManagerCompat.from(ctx).notify(NOTIF_ID_PROGRESS, buildProgressNotification(ctx, payloadJson))
          true
        } else {
          // Not in the foreground state: this is a start, and must go through the foreground-
          // service path so the service always reaches startForeground (bugfix7).
          startDownloadService(payloadJson)
        }
      } catch (t: Throwable) {
        recordCrashLog(ctx, TAG_RISM, "updateDownloadService failed safely", t)
        false
      }
  }

    /**
     * Posts completion/failure notification directly via NotificationManager (NEVER startService).
     * Completely eliminates Android 8+ background IllegalStateException crashes on completion.
     */
    @JvmStatic
    fun notifyDownloadComplete(payloadJson: String): Boolean {
      val act = activityRef?.get()
      val ctx = act?.applicationContext ?: appContextRef?.get() ?: return false
      return try {
        postCompletionNotification(ctx, payloadJson)
        true
      } catch (t: Throwable) {
        recordCrashLog(ctx, TAG_RISM, "notifyDownloadComplete failed safely", t)
        false
      }
    }

    /**
     * Stops RismDownloadService cleanly via stopService() (NEVER startService),
     * eliminating background IllegalStateException crashes when a download stops.
     */
    @JvmStatic
    fun stopDownloadService(): Boolean {
      val act = activityRef?.get()
      val ctx = act?.applicationContext ?: appContextRef?.get() ?: return false
      return try {
        ctx.stopService(Intent(ctx, RismDownloadService::class.java))
        true
      } catch (t: Throwable) {
        recordCrashLog(ctx, TAG_RISM, "stopDownloadService failed safely", t)
        false
      }
    }

    fun dispatchNotificationAction(action: String, itemId: String) {
      val safeId = itemId.replace("'", "\\'")
      val safeAct = action.replace("'", "\\'")
      mainHandler.post {
        webViewRef?.get()?.evaluateJavascript(
          "window.dispatchEvent(new CustomEvent('rism:notification-action', { detail: { action: '$safeAct', itemId: '$safeId' } }))",
          null
        )
      }
    }

    @JvmStatic
    fun readClipboardText(): String {
      val act = activityRef?.get() ?: return ""
      if (Looper.myLooper() == Looper.getMainLooper()) return readClipboardOnMain(act)
      return try {
        val latch = CountDownLatch(1)
        var result = ""
        act.runOnUiThread {
          result = readClipboardOnMain(act)
          latch.countDown()
        }
        latch.await(600, TimeUnit.MILLISECONDS)
        result
      } catch (_: Throwable) {
        ""
      }
    }

    private fun readClipboardOnMain(act: MainActivity): String {
      return try {
        val cm = act.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        val clip = cm?.primaryClip
        if (clip != null && clip.itemCount > 0) {
          clip.getItemAt(0).coerceToText(act)?.toString()?.takeIf { it.isNotBlank() } ?: ""
        } else {
          ""
        }
      } catch (_: Throwable) {
        ""
      }
    }

    @JvmStatic
    fun writeClipboardText(text: String): Boolean {
      val act = activityRef?.get() ?: return false
      if (Looper.myLooper() == Looper.getMainLooper()) return writeClipboardOnMain(act, text)
      return try {
        val latch = CountDownLatch(1)
        var ok = false
        act.runOnUiThread {
          ok = writeClipboardOnMain(act, text)
          latch.countDown()
        }
        latch.await(600, TimeUnit.MILLISECONDS)
        ok
      } catch (_: Throwable) {
        false
      }
    }

    private fun writeClipboardOnMain(act: MainActivity, text: String): Boolean {
      return try {
        val cm = act.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        cm?.setPrimaryClip(ClipData.newPlainText("Rism", text))
        true
      } catch (_: Throwable) {
        false
      }
    }

    @JvmStatic
    fun offerShare(url: String) {
      val clean = url.trim()
      if (clean.isEmpty()) return
      pendingShares.offer(clean)
      mainHandler.post {
        webViewRef?.get()?.evaluateJavascript(
          "window.dispatchEvent(new Event('rism:share-ready'))",
          null
        )
      }
    }

    /** The system bars follow Rism's rendered theme, which the UI reports here (light bars on a
     *  light page, dark bars on a dark one). Until it does, they follow the phone's night mode, so
     *  the first frame is never wrong. */
    @Volatile private var barsDark: Boolean? = null

    @JvmStatic
    fun setBarsTheme(dark: Boolean): Boolean {
      barsDark = dark
      mainHandler.post {
        try { activityRef?.get()?.applySystemBarAppearance() } catch (_: Throwable) {}
      }
      return true
    }

    /**
     * 1.3: wrap wry's WebView client with [RendererGuard] — only once wry's client is really
     * there. `onWebViewCreate` runs from the middle of wry's `create_webview`, BEFORE it sets
     * `RustWebViewClient`; at that moment `webViewClient` is Android's empty default. Wrapping
     * that would be a no-op replaced moments later (the 1.3 review found exactly this), so the
     * install waits for the class wry sets and gives up — loudly, in the crash log — if it
     * never appears (a future wry that renamed its client).
     */
    private fun installRendererGuard(webView: WebView, attempts: Int) {
      val current = webView.webViewClient
      // wry's Kotlin is generated into THIS app's package (MainActivity uses TauriActivity with
      // no import), so the client is a sibling class here: no package prefix.
      if (current is RustWebViewClient) {
        webView.webViewClient = RendererGuard(current) { crashed ->
          webViewRef = null
          insetsScriptHandle = null
          insetsScriptFor = null
          if (WebViewContract.recreateAfterRendererGone(crashed)) {
            recordCrashLog(appContextRef?.get(), TAG_CRASH, "WebView renderer went (crash=$crashed); rebuilding the page", null)
            mainHandler.post { activityRef?.get()?.recreate() }
          }
        }
        return
      }
      if (attempts >= 10) {
        recordCrashLog(appContextRef?.get(), TAG_CRASH, "RendererGuard not installed: the WebView client is ${current?.javaClass?.name}, not wry's", null)
        return
      }
      webView.postDelayed({ installRendererGuard(webView, attempts + 1) }, 50L)
    }

    @JvmStatic
    fun takePendingShare(): String? = pendingShares.poll()

    @JvmStatic
    fun hasPendingShare(): Boolean = pendingShares.isNotEmpty()

    /** The next `.torrent` another app handed over, as a `content://` URI; null when none. */
    @JvmStatic
    fun takePendingTorrent(): String? = pendingTorrents.poll()

    @JvmStatic
    fun hasPendingTorrent(): Boolean = pendingTorrents.isNotEmpty()

    /** A `.torrent` is a few KB to a few hundred KB; anything bigger is not one (a mislabelled
     *  video, say), and is refused rather than pulled into memory. */
    private const val MAX_TORRENT_BYTES = 2L * 1024 * 1024

    /**
     * Reads a `.torrent` handed over as a `content://` URI (scoped storage never gives a real
     * path) and returns its bytes base64-encoded, or "" when it can't be read. Called from
     * Rust's `read_torrent_file` on a blocking worker thread, never the main thread. The buffer is
     * sized once and the stream is cut off at [MAX_TORRENT_BYTES], so the whole read is bounded:
     * no doubling buffer, no intermediate copy.
     */
    @JvmStatic
    fun readTorrentBytes(uri: String): String {
      val ctx = appContextRef?.get() ?: activityRef?.get()?.applicationContext ?: return ""
      return try {
        val parsed = Uri.parse(uri)
        ctx.contentResolver.openInputStream(parsed)?.use { input ->
          val buf = ByteArray(MAX_TORRENT_BYTES.toInt())
          var total = 0
          while (total < buf.size) {
            val n = input.read(buf, total, buf.size - total)
            if (n < 0) break
            total += n
          }
          // The stream still had more after the cap: not a torrent file.
          if (total == buf.size && input.read() != -1) return ""
          // NO_WRAP: a single line, which is what Rust's decoder expects.
          AndroidBase64.encodeToString(buf, 0, total, AndroidBase64.NO_WRAP)
        } ?: ""
      } catch (t: Throwable) {
        recordCrashLog(ctx, TAG_RISM, "readTorrentBytes failed for $uri", t)
        ""
      }
    }
  }

  private val pickFolderLauncher = registerForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
    if (uri != null) {
      try {
        val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        contentResolver.takePersistableUriPermission(uri, flags)
      } catch (_: Throwable) {}
      val resolved = resolveTreeUriToPath(uri)
      val prefs = getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
      val editor = prefs.edit().putString(KEY_SAF_TREE_URI, uri.toString())
      if (!resolved.isNullOrBlank() && resolved.startsWith("/")) {
        editor.putString(KEY_CUSTOM_DIR, resolved)
        cachedDownloadDir = resolved
        pendingFolderResult = resolved
      } else {
        pendingFolderResult = resolveDefaultDownloadDir(this)
      }
      editor.apply()
    }
    pendingFolderLatch?.countDown()
  }

  private fun applySystemBarAppearance() {
    val nightMode = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES
    val barsDark = barsDark ?: nightMode
    val controller = WindowCompat.getInsetsController(window, window.decorView)
    controller.isAppearanceLightStatusBars = !barsDark
    controller.isAppearanceLightNavigationBars = !barsDark
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      window.isNavigationBarContrastEnforced = false
    }
    // 1.3: the window behind the page is the page's own flat colour, in the theme the PAGE is
    // painted in (not the system's: Rism can run Light on a dark phone). The theme used to put
    // the branded splash drawable there — gradient and logo — under a transparent WebView, so
    // every frame the WebView did not paint on a return from Recents showed the logo (Rez's
    // 1.2 phone: "as if the app had started over").
    window.setBackgroundDrawable(
      android.graphics.drawable.ColorDrawable(WebViewContract.windowBackground(barsDark, nightMode))
    )
    applyWebViewAlgorithmicDarkening()
  }

  private fun applyWebViewAlgorithmicDarkening() {
    val wv = webViewRef?.get() ?: return
    // Never let the WebView darken the page itself. Rism paints both palettes from its own
    // data-theme; with darkening allowed whenever the phone was dark, an explicit Light in Rism
    // stayed dark (Rez's phone, 2026-12-21), and the toggle repainted in mixed frames.
    if (WebViewFeature.isFeatureSupported(WebViewFeature.ALGORITHMIC_DARKENING)) {
      WebSettingsCompat.setAlgorithmicDarkeningAllowed(wv.settings, false)
    }
  }

  /**
   * 0.9: the safe area reaches the first document. 0.8 wrote `--native-sat/--native-sab` with
   * `evaluateJavascript` from `onWebViewCreate` — against `about:blank`, before the real document
   * existed — so the first document laid out with zero insets: the header sat under the clock and
   * the bottom navigation was cut in half (the owner's 0.8 screenshot).
   *
   * Two channels, because a new document has a new window:
   * - a script registered to run when a document BEGINS to load carries the current values into
   *   every document, before the first paint;
   * - `pushInsets` writes them into the page that is showing right now.
   * The values are kept in [insetTopPx]/[insetBottomPx] first, whichever comes first: the insets
   * or the WebView (tao creates the WebView from its own thread, queued onto the main looper,
   * while the first inset dispatch rides the first traversal — neither order is guaranteed).
   * Either way the WebView gets the values, and both channels are needed: the script for the
   * document that loads next, the push for the one that is already showing.
   */
  private fun applyInsets(insets: WindowInsetsCompat) {
    val sys = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
    val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
    insetTopPx = WebViewContract.insetTop(sys.top, ime.top)
    insetBottomPx = WebViewContract.insetBottom(sys.bottom, ime.bottom)
    insetsSeen = true
    pushInsets()
  }

  /** The kept insets, to the WebView: into every document to come and the one showing now. */
  private fun pushInsets() {
    val wv = webViewRef?.get() ?: return
    if (!insetsSeen) return
    val density = resources.displayMetrics.density.coerceAtLeast(1f)
    if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
      // Only when the values changed: this runs on every keyboard-animation frame too.
      if (!WebViewContract.scriptIsCurrent(insetsScriptFor, insetTopPx, insetBottomPx, density)) {
        try {
          // Replace, never stack: the old script would keep writing the old values.
          insetsScriptHandle?.remove()
          insetsScriptHandle = WebViewCompat.addDocumentStartJavaScript(
            wv,
            WebViewContract.documentStartScript(insetTopPx, insetBottomPx, density),
            setOf("*")
          )
          insetsScriptFor = Triple(insetTopPx, insetBottomPx, density)
        } catch (t: Throwable) {
          // A WebView that is going away, or a provider that refused: the next inset, or the
          // next WebView, registers again. The push below still reaches the page showing now.
          insetsScriptHandle = null
          insetsScriptFor = null
          recordCrashLog(this, TAG_CRASH, "document-start insets script failed safely", t)
        }
      }
    }
    WebViewContract.pushInsets({ js -> wv.evaluateJavascript(js, null) }, insetTopPx, insetBottomPx, density)
  }

  private fun dispatchResumeEvent() {
    mainHandler.post {
      webViewRef?.get()?.evaluateJavascript(
        "window.dispatchEvent(new Event('rism:resume'))",
        null
      )
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    // Install crash logger BEFORE super.onCreate so even theme/window inflation errors are captured.
    installCrashLogger()
    // Why the previous process died (native crash, OOM kill, ANR…): the system is the only witness
    // to a death no in-process handler can see. Cheap, and must never block launch.
    try {
      CrashLog.recordPreviousExit(applicationContext)
    } catch (t: Throwable) {
      recordCrashLog(this, TAG_CRASH, "recordPreviousExit failed safely", t)
    }
    try {
      enableEdgeToEdge()
    } catch (t: Throwable) {
      recordCrashLog(this, TAG_CRASH, "enableEdgeToEdge failed safely", t)
    }
    super.onCreate(savedInstanceState)
    activityRef = WeakReference(this)
    appContextRef = WeakReference(applicationContext)
    try {
      applySystemBarAppearance()
    } catch (t: Throwable) {
      recordCrashLog(this, TAG_CRASH, "applySystemBarAppearance failed safely", t)
    }
    try {
      findViewById<View>(android.R.id.content)?.let { content ->
        ViewCompat.setOnApplyWindowInsetsListener(content) { _, insets ->
          try { applyInsets(insets) } catch (_: Throwable) {}
          insets
        }
      }
    } catch (t: Throwable) {
      recordCrashLog(this, TAG_CRASH, "insets listener setup failed safely", t)
    }
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        val lp = window.attributes
        lp.layoutInDisplayCutoutMode = android.view.WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        window.attributes = lp
      }
    } catch (t: Throwable) {
      recordCrashLog(this, TAG_CRASH, "cutout mode setup failed safely", t)
    }
    try {
      // Cold start from another app: a magnet or .torrent opened in Rism (ACTION_VIEW) is queued
      // before the share path, which only knows ACTION_SEND text.
      if (handleTorrentIntent(intent)) notifyTorrentPending()
      handleShareIntent(intent, notifyWebView = false)
    } catch (t: Throwable) {
      recordCrashLog(this, TAG_CRASH, "handleShareIntent failed safely", t)
    }
    // Defer non-essential startup init until after first frame so launch stays fast and crash-proof.
    mainHandler.post {
      try {
        ensureNotificationChannels(applicationContext)
        resolveDefaultDownloadDir(applicationContext)
      } catch (t: Throwable) {
        recordCrashLog(applicationContext, TAG_CRASH, "deferred startup init failed safely", t)
      }
    }
  }

  private fun installCrashLogger() {
    val appCtx = applicationContext
    val prev = Thread.getDefaultUncaughtExceptionHandler()
    Thread.setDefaultUncaughtExceptionHandler { thread, throwable ->
      recordCrashLog(appCtx, TAG_CRASH, "FATAL uncaught exception on ${thread.name}", throwable)
      prev?.uncaughtException(thread, throwable)
    }
  }

  override fun onConfigurationChanged(newConfig: Configuration) {
    super.onConfigurationChanged(newConfig)
    try {
      applySystemBarAppearance()
      ViewCompat.requestApplyInsets(window.decorView)
    } catch (t: Throwable) {
      recordCrashLog(this, TAG_CRASH, "onConfigurationChanged failed safely", t)
    }
  }

  override fun onResume() {
    super.onResume()
    // Back from the system installer or the "install unknown apps" screen: the updater's
    // outcome and its permission request are settled now, not before.
    installAway = false
    pendingInstallPermLatch?.countDown()
    try {
      applySystemBarAppearance()
    } catch (t: Throwable) {
      recordCrashLog(this, TAG_CRASH, "onResume appearance sync failed safely", t)
    }
    dispatchResumeEvent()
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus) {
      dispatchResumeEvent()
    }
  }

  override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    if (requestCode == PERM_REQ_CODE) {
      pendingPermResult = grantResults.isNotEmpty() && grantResults.any { it == PackageManager.PERMISSION_GRANTED }
      pendingPermLatch?.countDown()
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    super.onWebViewCreate(webView)
    try {
      webView.setBackgroundColor(Color.TRANSPARENT)
      webView.overScrollMode = View.OVER_SCROLL_NEVER
      // 0.8 (bug 1, Rez's 0.7 test): the app must never be pinch-zoomed — the whole UI was
      // enlarged and cut, and the Add URL button fell off the screen. Rism is an app-sized
      // viewport, not a page to zoom: every zoom switch is off, and the WebView never sets a
      // page scale (0.9: 0.8's setInitialScale(100) was the regression — see WebViewContract).
      // The TEXT zoom is left alone: the system's font scale (an accessibility setting) applies.
      WebViewContract.applyTo(webView)
      webViewRef = WeakReference(webView)
      // 1.3: the renderer is important even while Rism is only in Recents, and if Android kills
      // it anyway the page is rebuilt instead of the app being killed (the 1.2 phone's
      // "started over": Android's default when the renderer goes is to kill the app — see
      // WebViewClient.onRenderProcessGone). wry owns the installed client (it answers every
      // request through Rust), so it is wrapped, not replaced: the wrapper forwards everything
      // and adds the one callback wry does not implement.
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
        webView.setRendererPriorityPolicy(
          WebView.RENDERER_PRIORITY_IMPORTANT,
          WebViewContract.RENDERER_WAIVED_WHEN_NOT_VISIBLE
        )
        // Not here, not now: wry installs its own client AFTER this callback returns (its
        // create_webview calls setWebView — which is what calls onWebViewCreate — and only then
        // setWebViewClient(RustWebViewClient)); a guard set here would wrap Android's empty
        // default client and be replaced a moment later (found by the 1.3 review). It is posted
        // to the back of the main looper's queue, by which time create_webview has returned and
        // wry's client is in place — and it is installed only around THAT client, never around
        // the empty default.
        installRendererGuard(webView, attempts = 0)
      }
      // A script registered on the previous WebView died with it: the new one registers its own.
      insetsScriptHandle = null
      insetsScriptFor = null
      // The insets Android reported before this WebView existed go to it now — into every
      // document it will load, the first one included.
      try { pushInsets() } catch (t: Throwable) {
        recordCrashLog(this, TAG_CRASH, "pushInsets on create failed safely", t)
      }
      applyWebViewAlgorithmicDarkening()
      ViewCompat.requestApplyInsets(webView)
    } catch (t: Throwable) {
      recordCrashLog(this, TAG_CRASH, "onWebViewCreate setup failed safely", t)
    }
    if (pendingShares.isNotEmpty()) {
      webView.postDelayed({
        webView.evaluateJavascript(
          "window.dispatchEvent(new Event('rism:share-ready'))",
          null
        )
      }, 650L)
    }
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    val openPath = intent.getStringExtra(EXTRA_OPEN_PATH)
    if (!openPath.isNullOrBlank()) {
      Thread { openFile(openPath, "") }.start()
      return
    }
    if (handleTorrentIntent(intent)) {
      // A magnet joins the shared-link queue, which the UI drains on this event; a .torrent URI
      // has its own queue and event.
      if (intent.data?.scheme?.lowercase() == "magnet") {
        mainHandler.post {
          webViewRef?.get()?.evaluateJavascript("window.dispatchEvent(new Event('rism:share-ready'))", null)
        }
      } else {
        notifyTorrentPending()
      }
      return
    }
    handleShareIntent(intent, notifyWebView = true)
  }

  /**
   * A magnet link opened from a browser (`ACTION_VIEW` with a `magnet:` data URI), or a
   * `.torrent` file shared/opened in Rism. Magnets join the same queue as shared links (the
   * core turns them into a torrent); a `.torrent` URI waits for the UI's file picker.
   */
  private fun handleTorrentIntent(intent: Intent?): Boolean {
    if (intent == null) return false
    val data = intent.data ?: return false
    val scheme = data.scheme?.lowercase() ?: return false
    if (scheme == "magnet") {
      val link = data.toString().trim()
      if (link.isEmpty()) return false
      pendingShares.offer(link)
      return true
    }
    val isTorrentMime = intent.type?.startsWith("application/x-bittorrent") == true
    val name = data.lastPathSegment ?: ""
    if (isTorrentMime || name.endsWith(".torrent", ignoreCase = true)) {
      // Only a content URI is readable under scoped storage; a file:// one is too on older Android.
      if (scheme == "content" || scheme == "file") {
        pendingTorrents.offer(data.toString())
        return true
      }
    }
    return false
  }

  private fun notifyTorrentPending() {
    mainHandler.post {
      webViewRef?.get()?.evaluateJavascript(
        "window.dispatchEvent(new Event('rism:torrent-ready'))",
        null
      )
    }
  }

  private fun handleShareIntent(intent: Intent?, notifyWebView: Boolean) {
    if (intent == null) return
    // A .torrent file shared from a file manager (ACTION_SEND with a stream, not text).
    if (intent.action == Intent.ACTION_SEND && handleTorrentIntent(intent)) {
      if (notifyWebView) notifyTorrentPending()
      return
    }
    if (intent.action != Intent.ACTION_SEND) return
    val mime = intent.type ?: return
    if (!mime.startsWith("text/")) return
    val text = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
      intent.getStringExtra(Intent.EXTRA_TEXT)
    } else {
      @Suppress("DEPRECATION")
      intent.getStringExtra(Intent.EXTRA_TEXT)
    } ?: return
    val url = extractUrl(text) ?: return
    if (notifyWebView) {
      offerShare(url)
    } else {
      val clean = url.trim()
      if (clean.isNotEmpty()) pendingShares.offer(clean)
    }
  }

  private fun extractUrl(raw: String): String? {
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) return null
    val match = urlPattern.find(trimmed)
    return match?.value?.trimEnd('.', ',', ';', ')', ']')
  }
}

/**
 * 1.3: the WebView client wry installed, with the one callback wry leaves to Android's default.
 * Every request still goes to wry's client (it is what serves the app through Rust); only
 * [onRenderProcessGone] is added. Android's default there returns `false`, which means "not
 * handled" — and then the app is killed when the renderer crashes, or killed when the system
 * takes the renderer for memory: the 1.2 phone came back from Recents as a cold start with the
 * logo. Handled, the activity is rebuilt with a fresh WebView and the page boots from the core.
 */
private class RendererGuard(
  private val inner: WebViewClient,
  private val onGone: (crashed: Boolean) -> Unit,
) : WebViewClient() {
  override fun shouldInterceptRequest(
    view: WebView,
    request: android.webkit.WebResourceRequest
  ): android.webkit.WebResourceResponse? = inner.shouldInterceptRequest(view, request)

  override fun shouldOverrideUrlLoading(view: WebView, request: android.webkit.WebResourceRequest): Boolean =
    inner.shouldOverrideUrlLoading(view, request)

  override fun onPageStarted(view: WebView, url: String, favicon: android.graphics.Bitmap?) =
    inner.onPageStarted(view, url, favicon)

  override fun onPageFinished(view: WebView, url: String) = inner.onPageFinished(view, url)

  override fun onReceivedError(
    view: WebView,
    request: android.webkit.WebResourceRequest,
    error: android.webkit.WebResourceError
  ) = inner.onReceivedError(view, request, error)

  override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
    // The WebView is dead: it cannot be used again (Android removes it from the hierarchy).
    // The reference is dropped by the caller; the activity rebuilds and wry makes a new one.
    onGone(detail.didCrash())
    return true
  }
}
