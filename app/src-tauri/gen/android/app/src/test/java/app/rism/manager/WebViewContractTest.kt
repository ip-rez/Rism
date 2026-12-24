package app.rism.manager

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 0.8 (bug 1): the WebView's zoom policy, on the JVM. android.jar's stubs remember nothing
 * (`isReturnDefaultValues = true`), so the settings here is a two-field stand-in and what is
 * asserted is the policy's own calls — the same function `MainActivity.onWebViewCreate` runs.
 */
class WebViewContractTest {

  /** A WebView's settings as the policy sees them, remembering only what it can change. */
  private class RecordingSettings(var zoom: Boolean = true, var textZoom: Int = 130) : WebViewContract.ZoomSettings {
    var zoomWrites = 0
    override fun supportsZoom(): Boolean = zoom
    override fun setZoomSupported(supported: Boolean) {
      zoomWrites += 1
      zoom = supported
    }
  }

  @Test
  fun `zoom gestures and controls are off`() {
    // A fresh WebView supports zoom by default (WebSettings: "The default is true").
    val s = RecordingSettings()
    assertTrue(s.supportsZoom())
    WebViewContract.applyZoomPolicy(s)
    assertFalse("the pinch gesture and the on-screen controls no longer zoom", s.supportsZoom())
    assertEquals("written exactly once", 1, s.zoomWrites)
  }

  @Test
  fun `the system text size is never forced back`() {
    // Accessibility: a user with large text on their phone keeps it. This is a type-level
    // pin: ZoomSettings has no member that could touch the text zoom, so the policy cannot
    // change it by construction — the assertion documents that, it cannot fail on its own.
    val s = RecordingSettings(textZoom = 185)
    WebViewContract.applyZoomPolicy(s)
    assertEquals(185, s.textZoom)
  }

  @Test
  fun `the page starts at its own size`() {
    // Not the text's size: 100 % of the device-width viewport, so a zoom left behind by an
    // earlier session never survives a restart.
    assertEquals(100, WebViewContract.PAGE_SCALE_PERCENT)
  }
}
