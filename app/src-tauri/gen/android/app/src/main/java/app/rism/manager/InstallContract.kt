package app.rism.manager

import java.io.File

/**
 * The updater's install contract, in one place, free of Android so it is unit-tested on the
 * JVM (the CI runs `testReleaseUnitTest`): which APK may be handed to the installer, and
 * what became of an install. `MainActivity` calls these — the tests cover the code the
 * phone runs, not a copy of it. The launch codes themselves (`ok`, `needs_install_permission`,
 * `no_app`, …) are documented on `MainActivity.installApk` and pinned by `InstallContractTest`
 * against the list the UI translates.
 */
internal object InstallContract {

  /** Every status `MainActivity.installApk` may answer. Rust and the UI key on these. */
  val LAUNCH_STATUSES = setOf(
    "ok",
    "needs_install_permission",
    "not_found",
    "no_uri",
    "no_app",
    "permission_denied",
    "no_activity",
    "install_failed",
    "launcher_timeout",
    "no_activity_ref",
  )

  /** Every status `MainActivity.installOutcome` may answer. */
  val OUTCOME_STATUSES = setOf("installed", "needs_permission", "pending", "not_installed")

  /**
   * True when the file at `path` may be handed to the installer: a real, non-empty, regular
   * file with an APK name. The updater verifies the signature separately (`verifyApk`); this
   * is the cheap check that comes first, so a missing or truncated download is answered
   * `not_found` instead of reaching Android's installer as a corrupt package.
   */
  fun apkIsInstallable(path: String): Boolean {
    val f = File(path)
    return f.isFile && f.length() > 0L && f.name.endsWith(".apk", ignoreCase = true)
  }

  /**
   * What became of the install the updater launched, from the device's own facts:
   * `installed` when the running version code changed (the app is being replaced),
   * `needs_permission` when Rism may no longer install apps, `pending` while the user is
   * still away in the installer, else `not_installed` (cancelled or refused).
   */
  fun outcome(startedVersionCode: Long, nowVersionCode: Long, canInstall: Boolean, away: Boolean): String {
    if (startedVersionCode >= 0 && nowVersionCode >= 0 && nowVersionCode != startedVersionCode) return "installed"
    if (!canInstall) return "needs_permission"
    return if (away) "pending" else "not_installed"
  }

  /**
   * The launcher's own status for an Android exception on the way to the installer:
   * a missing handler is `no_activity`; a refused grant is `permission_denied`; anything
   * else is `install_failed:<Class>` so the log and the sheet can name it. Never "error".
   */
  fun launchFailure(throwable: Throwable): String = when (throwable) {
    is android.content.ActivityNotFoundException -> "no_activity"
    is SecurityException -> "permission_denied"
    else -> "install_failed:${throwable.javaClass.name}"
  }

  /** True when a launch status means "ask for the install permission, then try again". */
  fun needsPermission(status: String): Boolean = status == "needs_install_permission"

  /** True when the APK should be kept after this status, so Install again needs no download. */
  fun keepsApk(status: String): Boolean =
    status == "needs_install_permission" || status == "no_activity" || status == "permission_denied" ||
      status == "launcher_timeout" || status == "no_activity_ref" || status.startsWith("install_failed")
}
