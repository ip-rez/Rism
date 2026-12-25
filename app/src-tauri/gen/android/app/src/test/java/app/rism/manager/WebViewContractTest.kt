package app.rism.manager

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 0.8 (bug 1) and 0.9 (the 0.8 phone test): the WebView's viewport policy and its safe-area
 * rules, on the JVM. android.jar's stubs remember nothing (`isReturnDefaultValues = true`), so
 * the settings here is a stand-in and what is asserted is the policy's own calls — the same
 * functions `MainActivity` runs.
 */
class WebViewContractTest {

  /** A WebView's settings as the policy sees them, starting from Chromium's defaults
   *  (AwSettings: supportZoom=true, builtInZoomControls=false, displayZoomControls=true,
   *  useWideViewPort=false, loadWithOverviewMode=false) and remembering only what it can change. */
  private class RecordingSettings(
    var zoom: Boolean = true,
    var builtIn: Boolean = false,
    var displayButtons: Boolean = true,
    var wide: Boolean = false,
    var overview: Boolean = false,
    var textZoom: Int = 130,
  ) : WebViewContract.ViewportSettings {
    val writes = mutableListOf<String>()
    override fun setZoomSupported(supported: Boolean) { writes += "zoom=$supported"; zoom = supported }
    override fun setBuiltInZoomControls(enabled: Boolean) { writes += "builtIn=$enabled"; builtIn = enabled }
    override fun setDisplayZoomControls(enabled: Boolean) { writes += "display=$enabled"; displayButtons = enabled }
    override fun setUseWideViewPort(use: Boolean) { writes += "wide=$use"; wide = use }
    override fun setLoadWithOverviewMode(overview: Boolean) { writes += "overview=$overview"; this.overview = overview }
  }

  @Test
  fun `zoom gestures and controls are off`() {
    // A fresh WebView supports zoom by default (WebSettings: "The default is true").
    val s = RecordingSettings(zoom = true, builtIn = true, displayButtons = true)
    WebViewContract.applyViewportPolicy(s)
    assertFalse("the pinch gesture and the on-screen controls no longer zoom", s.zoom)
    assertFalse("built-in pinch mechanism is off", s.builtIn)
    assertFalse("on-screen zoom buttons are off", s.displayButtons)
  }

  @Test
  fun `every zoom switch is written exactly once and none is left to the provider's default`() {
    // The pinch gesture needs supportZoom AND builtInZoomControls (AwSettings
    // supportsMultiTouchZoomLocked); a provider may change any default it likes.
    val s = RecordingSettings(builtIn = true, wide = true, overview = true)
    WebViewContract.applyViewportPolicy(s)
    assertEquals(
      listOf("zoom=false", "builtIn=false", "display=false", "wide=false", "overview=false"),
      s.writes,
    )
  }

  @Test
  fun `the system text size is never forced back`() {
    // Accessibility: a user with large text on their phone keeps it. ViewportSettings has no
    // member that could touch the text zoom, so the policy cannot change it by construction.
    val s = RecordingSettings(textZoom = 185)
    WebViewContract.applyViewportPolicy(s)
    assertEquals(185, s.textZoom)
    assertFalse(s.writes.any { it.startsWith("text") })
  }

  @Test
  fun `the insets are whole physical pixels however tall the keyboard is`() {
    // Edge to edge: the page clears the status bar, or the keyboard when it is taller.
    assertEquals(88, WebViewContract.insetTop(systemBarTop = 88, imeTop = 0))
    assertEquals(812, WebViewContract.insetTop(systemBarTop = 88, imeTop = 812))
    assertEquals(36, WebViewContract.insetBottom(systemBarBottom = 36, imeBottom = 0))
    assertEquals(300, WebViewContract.insetBottom(systemBarBottom = 36, imeBottom = 300))
  }

  @Test
  fun `insets become CSS pixels, fractional, with a decimal point in every locale`() {
    // 88 physical px at a density of 3.25 is 27.08 CSS px — not 27 (0.8 truncated), and not
    // "27,08" or an Arabic decimal separator on a Persian-locale phone.
    assertEquals("27.08", WebViewContract.cssPx(88, 3.25f))
    assertEquals("11.08", WebViewContract.cssPx(36, 3.25f))
    assertEquals("24.00", WebViewContract.cssPx(72, 3f))
    assertEquals("0.00", WebViewContract.cssPx(0, 3.25f))
  }

  @Test
  fun `the two scripts carry the same CSS values into the showing page and every page to come`() {
    val now = WebViewContract.safeAreaScript(88, 36, 3.25f)
    assertEquals(
      "document.documentElement.style.setProperty('--native-sat','27.08px');" +
        "document.documentElement.style.setProperty('--native-sab','11.08px');",
      now,
    )
    // The document-start script runs before the root element exists, so it waits for it — and
    // writes exactly the same two properties the moment it can.
    val start = WebViewContract.documentStartScript(88, 36, 3.25f)
    assertTrue(start.startsWith("(function(){"))
    assertTrue(start.contains("new MutationObserver("))
    assertTrue(start.contains("if(document.documentElement){a();return;}"))
    assertTrue(start.contains("'--native-sat','27.08px'"))
    assertTrue(start.contains("'--native-sab','11.08px'"))
    assertTrue("stops observing once applied", start.contains("m.disconnect()"))
  }

  @Test
  fun `pushInsets evaluates safeAreaScript once with the exact CSS pixels`() {
    val evaluated = mutableListOf<String>()
    WebViewContract.pushInsets({ evaluated += it }, topPx = 88, bottomPx = 36, density = 3.25f)
    assertEquals(listOf(WebViewContract.safeAreaScript(88, 36, 3.25f)), evaluated)
  }

  @Test
  fun `the document-start script is re-registered only when its values change`() {
    // Every keyboard-animation frame delivers new insets. Re-registering the script each time
    // would flush the back-forward cache and cancel prerenders on every frame (Chromium's
    // AwContents does that on add and on remove). The script is only read by documents that
    // are about to load, so it is replaced only when what it would write differs.
    val first: Triple<Int, Int, Float>? = null
    assertFalse("nothing registered yet: it must be", WebViewContract.scriptIsCurrent(first, 88, 36, 3.25f))
    val registered = Triple(88, 36, 3.25f)
    assertTrue("same values, same density: keep it", WebViewContract.scriptIsCurrent(registered, 88, 36, 3.25f))
    assertFalse("the keyboard raised the bottom inset", WebViewContract.scriptIsCurrent(registered, 88, 300, 3.25f))
    assertFalse("the status bar inset changed", WebViewContract.scriptIsCurrent(registered, 104, 36, 3.25f))
    assertFalse("the density changed (a display-size setting)", WebViewContract.scriptIsCurrent(registered, 88, 36, 3.5f))
  }

  @Test
  fun `a document-start script never throws on a document without a root`() {
    // At document start only `document` exists: the script checks for the root before using it,
    // and otherwise waits for it by observing the document itself.
    val start = WebViewContract.documentStartScript(88, 36, 3.25f)
    assertTrue(start.contains("if(!document.documentElement)return;"))
    assertTrue(start.contains(".observe(document,{childList:true,subtree:true})"))
  }

  // ---- 1.3: the screen behind the page, and a renderer that dies ---------------------------------

  @Test
  fun `the window behind the page is the page's own flat colour, never the splash logo`() {
    // Rez's 1.2 phone: a return from Recents showed the logo and a loading screen. The theme's
    // window background was the branded splash drawable (gradient + logo), and the WebView is
    // transparent — so every frame the WebView did not paint showed the logo.
    assertEquals(0xFF090A0F.toInt(), WebViewContract.WINDOW_BG_DARK)
    assertEquals(0xFFF2F4F9.toInt(), WebViewContract.WINDOW_BG_LIGHT)
    assertEquals(WebViewContract.WINDOW_BG_DARK, WebViewContract.windowBackground(pageDark = true, systemNight = false))
    assertEquals(WebViewContract.WINDOW_BG_LIGHT, WebViewContract.windowBackground(pageDark = false, systemNight = true))
  }

  @Test
  fun `before the page says its theme the window follows the system's night mode`() {
    assertEquals(WebViewContract.WINDOW_BG_DARK, WebViewContract.windowBackground(pageDark = null, systemNight = true))
    assertEquals(WebViewContract.WINDOW_BG_LIGHT, WebViewContract.windowBackground(pageDark = null, systemNight = false))
  }

  @Test
  fun `the renderer is never waived just because the app is in the background`() {
    // Rism has one WebView and nothing else to free: with the default (waive when not visible)
    // Android may kill the renderer of an app that is merely in Recents, and the page is gone.
    assertFalse(WebViewContract.RENDERER_WAIVED_WHEN_NOT_VISIBLE)
  }

  @Test
  fun `a renderer that crashed or was killed for memory both rebuild the page`() {
    assertTrue(WebViewContract.recreateAfterRendererGone(didCrash = true))
    assertTrue(WebViewContract.recreateAfterRendererGone(didCrash = false))
  }
}
