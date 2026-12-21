package app.rism.manager

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.provider.MediaStore
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assume.assumeTrue
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * bugfix8: tapping a completed APK showed "Could not open the file". `openFile` pinned the
 * deprecated ACTION_INSTALL_PACKAGE intent to whatever resolveActivity returned; on
 * Android 16 / HyperOS 3 that is com.android.intentresolver, which has no activity for that
 * action, so the pinned launch threw ActivityNotFoundException.
 */
@RunWith(AndroidJUnit4::class)
class OpenFileTest {
  private val ctx: Context = InstrumentationRegistry.getInstrumentation().targetContext
  private val apkMime = "application/vnd.android.package-archive"

  /**
   * Mirrors `publishToDownloads`: the engine could not write Download/Rism directly, so the file
   * was staged privately and inserted into MediaStore.Downloads. Returns the nominal public path
   * that `open_item` passes to `openFile`.
   */
  private fun publishViaMediaStore(name: String): String {
    val staging = File(ctx.cacheDir, "rism-test-staging").apply { mkdirs() }
    val src = File(staging, name).apply { writeBytes(ByteArray(2048) { it.toByte() }) }
    val relPath = "Download/Rism/APK"
    val resolver = ctx.contentResolver
    val values = ContentValues().apply {
      put(MediaStore.Downloads.DISPLAY_NAME, name)
      put(MediaStore.Downloads.MIME_TYPE, apkMime)
      put(MediaStore.Downloads.RELATIVE_PATH, relPath)
      put(MediaStore.Downloads.IS_PENDING, 1)
    }
    val uri = requireNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values))
    resolver.openOutputStream(uri)!!.use { out -> src.inputStream().use { it.copyTo(out) } }
    values.clear()
    values.put(MediaStore.Downloads.IS_PENDING, 0)
    resolver.update(uri, values, null, null)
    src.delete()
    return "/storage/emulated/0/$relPath/$name"
  }

  /** The intent as it is finally handed to startActivity, after any package narrowing. */
  private fun intentAsLaunched(ctx: Context, path: String): Intent {
    val uri = requireNotNull(MainActivity.uriForOpenFile(ctx, path, apkMime))
    val intent = MainActivity.buildInstallIntent(uri)
    assertTrue("no installer can handle the intent", MainActivity.narrowToHandler(ctx, intent))
    return intent
  }

  @Test
  fun installIntent_isActionViewWithApkMimeAndReadGrant() {
    val dir = File(ctx.getExternalFilesDir(null), "APK").apply { mkdirs() }
    val f = File(dir, "rism-intent-${System.nanoTime()}.apk").apply { writeBytes(ByteArray(64)) }
    try {
      val intent = intentAsLaunched(ctx, f.absolutePath)
      // ACTION_INSTALL_PACKAGE is deprecated and, on Android 16 / HyperOS 3, resolves to the
      // system resolver instead of an installer. ACTION_VIEW with the APK MIME type is what
      // every package installer handles.
      assertEquals(Intent.ACTION_VIEW, intent.action)
      assertEquals(apkMime, intent.type)
      assertTrue("missing read grant", intent.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
    } finally {
      f.delete()
    }
  }

  @Test
  fun installIntent_resolvesToAnActivityThatActuallyHandlesIt() {
    val dir = File(ctx.getExternalFilesDir(null), "APK").apply { mkdirs() }
    val f = File(dir, "rism-resolve-${System.nanoTime()}.apk").apply { writeBytes(ByteArray(64)) }
    try {
      val intent = intentAsLaunched(ctx, f.absolutePath)
      // resolveActivity() alone is not proof: on Android 14+ it answers with the system resolver
      // even for an intent pinned to it, which is exactly how run 74 reached
      // ActivityNotFoundException. The resolved activity must be a real installer.
      val resolved = requireNotNull(ctx.packageManager.resolveActivity(intent, 0)?.activityInfo) {
        "no activity can handle the install intent"
      }
      assertTrue(
        "resolved to a picker (${resolved.packageName}), which cannot install",
        resolved.packageName != "com.android.intentresolver" && resolved.packageName != "android",
      )
    } finally {
      f.delete()
    }
  }

  @Test
  fun installIntent_isNeverPinnedToTheSystemResolverOrChooser() {
    val dir = File(ctx.getExternalFilesDir(null), "APK").apply { mkdirs() }
    val f = File(dir, "rism-pin-${System.nanoTime()}.apk").apply { writeBytes(ByteArray(64)) }
    try {
      val intent = intentAsLaunched(ctx, f.absolutePath)
      val pkg = intent.`package`
      // Rez's log: pkg=com.android.intentresolver → ActivityNotFoundException. A pin is only
      // ever allowed to name a real installer, never a picker.
      assertFalse("pinned to the system resolver", pkg == "com.android.intentresolver")
      assertFalse("pinned to the chooser", pkg == "android")
    } finally {
      f.delete()
    }
  }

  @Test
  fun narrowToHandler_prefersThePlatformInstallerOverAnotherApkHandler() {
    // A store or file manager beside the system installer: the platform installer must win, or
    // Android shows an "Open with" sheet (the standing order forbids the chooser).
    // The intent needs a content URI as well as the MIME type: the installer's filter matches on
    // both, so a URI-less intent has no handler at all (run 78).
    val dir = File(ctx.getExternalFilesDir(null), "APK").apply { mkdirs() }
    val f = File(dir, "rism-pref-${System.nanoTime()}.apk").apply { writeBytes(ByteArray(64)) }
    try {
      val intent = MainActivity.buildInstallIntent(MainActivity.uriForOpenFile(ctx, f.absolutePath, apkMime)!!)
      assertTrue("no installer on this image", MainActivity.narrowToHandler(ctx, intent))
      // Query an unpinned copy: `intent` now carries the pin, which would hide every other handler.
      val unpinned = Intent(intent).apply { `package` = null }
      val handlers = ctx.packageManager.queryIntentActivities(unpinned, 0)
        .map { it.activityInfo.packageName }
        .filter { it != ctx.packageName && it != "com.android.intentresolver" && it != "android" }
        .distinct()
      // One installer only: the pin is covered by the single-handler tests. Say so, do not fake a pass.
      assumeTrue("this image has a single APK handler (${handlers.first()}); nothing to prefer", handlers.size >= 2)
      val pkg = requireNotNull(intent.`package`) { "left unpinned with ${handlers.size} handlers: $handlers" }
      assertTrue(
        "pinned to '$pkg' instead of the platform installer among $handlers",
        pkg in MainActivity.PLATFORM_INSTALLERS,
      )
    } finally {
      f.delete()
    }
  }

  @Test
  fun installIntent_forMediaStorePublishedApk_resolvesAndServesBytes() {
    val name = "rism-open-test-${System.nanoTime()}.apk"
    val publicPath = publishViaMediaStore(name)
    try {
      // A completed download the app could not write directly: it exists only as a MediaStore
      // row, which is how every APK in Download/Rism/APK looks on a scoped-storage device.
      val intent = intentAsLaunched(ctx, publicPath)
      assertEquals(Intent.ACTION_VIEW, intent.action)
      assertEquals(apkMime, intent.type)
      assertNotNull(
        "install intent must resolve to the system installer",
        ctx.packageManager.resolveActivity(intent, 0)?.activityInfo,
      )
      // Whatever URI is handed over, its bytes must be readable through the ContentResolver.
      ctx.contentResolver.openInputStream(intent.data!!)?.use { stream ->
        assertTrue("provider served an empty stream", stream.read() != -1)
      } ?: throw AssertionError("could not open ${intent.data}")
    } finally {
      ctx.contentResolver.delete(
        MediaStore.Downloads.EXTERNAL_CONTENT_URI,
        "${MediaStore.Downloads.DISPLAY_NAME} = ?",
        arrayOf(name),
      )
    }
  }
}
