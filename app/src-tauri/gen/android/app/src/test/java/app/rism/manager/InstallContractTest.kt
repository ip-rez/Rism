package app.rism.manager

import android.content.ActivityNotFoundException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

/**
 * The updater's install contract (0.5), on the JVM: the codes Rust and the UI rely on, the
 * file check that keeps a broken download from the installer, and what became of a launch.
 * The functions are the ones `MainActivity.installApk` / `installOutcome` call.
 */
class InstallContractTest {
  @get:Rule
  val tmp = TemporaryFolder()

  // ---- the codes -------------------------------------------------------------------------------

  @Test
  fun `no launch status is the bare word error`() {
    // Reza's phone (0.3): a bare "error" chip on "Ready to install", and no installer. No
    // status the bridge can answer may be one the UI can only show as a word.
    for (s in InstallContract.LAUNCH_STATUSES) {
      assertNotEquals("error", s)
      assertFalse("status is empty", s.isBlank())
    }
    assertTrue(InstallContract.LAUNCH_STATUSES.containsAll(listOf("ok", "needs_install_permission", "no_app", "not_found")))
  }

  @Test
  fun `every outcome is one of the four`() {
    assertEquals(setOf("installed", "needs_permission", "pending", "not_installed"), InstallContract.OUTCOME_STATUSES)
  }

  @Test
  fun `only the permission status asks for the permission`() {
    val asking = InstallContract.LAUNCH_STATUSES.filter { InstallContract.needsPermission(it) }
    assertEquals(listOf("needs_install_permission"), asking)
  }

  @Test
  fun `a failed or interrupted launch keeps the APK so Install again needs no download`() {
    // The APK is thrown away only when it is the thing that is wrong.
    val keeps = InstallContract.LAUNCH_STATUSES.filter { InstallContract.keepsApk(it) }
    assertTrue(keeps.containsAll(listOf("needs_install_permission", "no_activity", "permission_denied", "launcher_timeout")))
    assertFalse(keeps.contains("not_found"))
    assertFalse(keeps.contains("ok"))
    // An Android exception names its class and still keeps the APK.
    assertTrue(InstallContract.keepsApk("install_failed:java.lang.IllegalStateException"))
  }

  // ---- the file -------------------------------------------------------------------------------

  @Test
  fun `a real non-empty APK is installable`() {
    val f = File(tmp.root, "rism-0.5.0-beta.1.apk").apply { writeBytes(ByteArray(64)) }
    assertTrue(InstallContract.apkIsInstallable(f.absolutePath))
    assertTrue(InstallContract.apkIsInstallable(File(tmp.root, "UPPER.APK").apply { writeBytes(ByteArray(1)) }.absolutePath))
  }

  @Test
  fun `a missing, empty, misnamed or directory path is not`() {
    assertFalse(InstallContract.apkIsInstallable(File(tmp.root, "missing.apk").absolutePath))
    assertFalse(InstallContract.apkIsInstallable(File(tmp.root, "empty.apk").apply { writeBytes(ByteArray(0)) }.absolutePath))
    assertFalse(InstallContract.apkIsInstallable(File(tmp.root, "not-an-apk.zip").apply { writeBytes(ByteArray(4)) }.absolutePath))
    assertFalse(InstallContract.apkIsInstallable(tmp.root.absolutePath))
    assertFalse(InstallContract.apkIsInstallable(""))
  }

  // ---- what became of a launch ----------------------------------------------------------------

  @Test
  fun `a changed version code means installed`() {
    assertEquals("installed", InstallContract.outcome(2005001, 2006001, canInstall = true, away = true))
    assertEquals("installed", InstallContract.outcome(2005001, 2006001, canInstall = false, away = false))
  }

  @Test
  fun `an unknown version code is never mistaken for installed`() {
    // The package could not be read (-1): that is "don't know", not "it changed".
    assertEquals("not_installed", InstallContract.outcome(2003001, -1, canInstall = true, away = false))
    assertEquals("pending", InstallContract.outcome(2003001, -1, canInstall = true, away = true))
  }

  @Test
  fun `away in the installer is pending, back without a change is not installed`() {
    assertEquals("pending", InstallContract.outcome(2003001, 2003001, canInstall = true, away = true))
    assertEquals("not_installed", InstallContract.outcome(2003001, 2003001, canInstall = true, away = false))
  }

  @Test
  fun `without the install permission it is needs_permission`() {
    assertEquals("needs_permission", InstallContract.outcome(2003001, 2003001, canInstall = false, away = false))
  }

  @Test
  fun `no launch yet is not installed`() {
    assertEquals("not_installed", InstallContract.outcome(-1, -1, canInstall = true, away = false))
  }

  // ---- an exception on the way to the installer -----------------------------------------------

  @Test
  fun `a missing handler and a refused grant are named, anything else names its class`() {
    assertEquals("no_activity", InstallContract.launchFailure(ActivityNotFoundException()))
    assertEquals("permission_denied", InstallContract.launchFailure(SecurityException("grant")))
    val other = InstallContract.launchFailure(IllegalStateException("boom"))
    assertTrue(other, other.startsWith("install_failed:"))
    assertTrue(other, other.endsWith("IllegalStateException"))
    for (e in listOf(ActivityNotFoundException(), SecurityException(), IllegalStateException(), RuntimeException())) {
      assertNotEquals("error", InstallContract.launchFailure(e))
    }
  }
}
