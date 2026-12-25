package app.rism.manager

import android.webkit.WebView
import java.util.Locale

/**
 * How Rism's one WebView is set up, free of Android's UI so it is unit-tested on the JVM
 * (`WebViewContractTest`): `MainActivity.onWebViewCreate` calls these — the tests cover the
 * code the phone runs, not a copy of it.
 */
internal object WebViewContract {

  /** What the viewport policy needs from a WebView's settings: no Android types, so a test can
   *  hand in a stand-in and android.jar's stubs stay out of it. */
  interface ViewportSettings {
    /** Whether the view supports zooming (its on-screen controls and gestures). */
    fun setZoomSupported(supported: Boolean)

    /** Turns the built-in zoom mechanisms (the pinch gesture and the on-screen controls) on or off. */
    fun setBuiltInZoomControls(enabled: Boolean)

    /** Turns the on-screen zoom buttons on or off. */
    fun setDisplayZoomControls(enabled: Boolean)

    /** Turns the "viewport" meta tag's width on or off. */
    fun setUseWideViewPort(use: Boolean)

    /** Turns overview mode (zooming a wide page out to fit) on or off. */
    fun setLoadWithOverviewMode(overview: Boolean)
  }

  /**
   * The page may never be zoomed, and it is always at 100 % (0.9, the 0.8 phone test: the whole
   * interface was still enlarged, the header sat under the clock and the bottom navigation was
   * cut in half).
   *
   * Every zoom switch is written; none is left to the WebView's default, because the default is
   * the WebView provider's to change. The pinch gesture needs supportZoom AND builtInZoomControls
   * (Chromium's AwSettings.supportsMultiTouchZoomLocked), and the on-screen zoom buttons must
   * never show.
   *
   * What is NOT written: any initial page scale, and the text zoom.
   *
   * - `setInitialScale(percent)` is what 0.8 added, and it is the regression: Chromium divides
   *   the percent by the device's dip scale (aw_settings.cc: `initial_page_scale_percent /
   *   dip_scale / 100.0f`) and Blink never multiplies it back. "100" on a 3.25× phone is a 0.308
   *   page scale on a 1220 CSS px canvas — the interface laid out desktop-wide and shrunk, its
   *   insets shrunk with it. With nothing overriding it, a `width=device-width` page is laid out
   *   at the viewport's own CSS width and starts at scale 1. That is the 100 %.
   * - The text zoom is the system's font scale (an accessibility setting); it applies to the
   *   page's text on top of the page scale, and it is left exactly as the system set it.
   *
   * `useWideViewPort` stays off: with it off, the layout width is the WebView's own width in CSS
   * pixels whatever the meta tag says, which is the layout the 100 % arithmetic assumes.
   */
  fun applyViewportPolicy(settings: ViewportSettings) {
    settings.setZoomSupported(false)
    settings.setBuiltInZoomControls(false)
    settings.setDisplayZoomControls(false)
    settings.setUseWideViewPort(false)
    settings.setLoadWithOverviewMode(false)
  }

  /** The top inset: the status bar, or the keyboard when it is taller. The system bars are drawn
   * edge to edge, so the page starts at the very top of the screen and clears what is over it. */
  fun insetTop(systemBarTop: Int, imeTop: Int): Int = maxOf(systemBarTop, imeTop)

  /** The bottom inset: the navigation bar or the gesture area, or the keyboard when it is taller. */
  fun insetBottom(systemBarBottom: Int, imeBottom: Int): Int = maxOf(systemBarBottom, imeBottom)

  /** The page's own background, in the theme the page is painted in (1.3). The window shows it
   *  behind the WebView, so the screen behind the page is never the branded splash again
   *  (Rez's 1.2 phone: a return from Recents showed the logo and a loading screen). */
  // (Alpha << 24 | RGB, as an ARGB Int. Written this way because a whole-number cast is banned
  // in this file by the 0.9 guard: there it truncated pixels, here it would only make a colour.)
  val WINDOW_BG_LIGHT: Int = (0xFF shl 24) or 0xF2F4F9
  val WINDOW_BG_DARK: Int = (0xFF shl 24) or 0x090A0F

  /** `dark` is what the PAGE says it is (`set_bars_theme`), not the system's night mode: a
   *  person can run Rism in Light on a dark phone. Unknown yet (the page has not said): the
   *  system's night mode, which is the theme the activity started in. */
  fun windowBackground(pageDark: Boolean?, systemNight: Boolean): Int =
    if (pageDark ?: systemNight) WINDOW_BG_DARK else WINDOW_BG_LIGHT

  /**
   * What to do when Android kills the WebView's renderer (1.3). With nothing handling it the
   * app is killed by the default behaviour — the "app restarted from scratch" of the 1.2 phone.
   * Handled: the dead WebView is dropped and the activity is rebuilt, so wry makes a fresh
   * WebView and the page boots again from the core (one cold start, at worst).
   *
   * A renderer that did not crash was killed for memory: on a phone under pressure that is the
   * normal case, and the recovery is the same. The renderer is also made IMPORTANT and never
   * waived when the app is not visible, so Android has less reason to kill it in the first place.
   */
  const val RENDERER_WAIVED_WHEN_NOT_VISIBLE: Boolean = false

  /** Whether the activity should be rebuilt after the renderer went: always (crash or memory kill). */
  fun recreateAfterRendererGone(didCrash: Boolean): Boolean = true

  /**
   * Physical pixels as CSS pixels, kept fractional. Android reports insets in physical pixels and
   * the page is laid out in CSS pixels (`density` of one per the other). `88px` at a density of
   * 3.25 is `27.08px`, not `27`: truncating puts the header that much under the clock on every
   * device whose status bar does not divide by its density.
   */
  fun cssPx(px: Int, density: Float): String =
    String.format(Locale.ROOT, "%.2f", px / if (density > 0f) density else 1f)

  /**
   * The JS that writes the two insets into the document that is showing right now: custom
   * properties on the root element. An inline custom property beats the stylesheet's `:root`
   * block, and the stylesheet keeps `env(safe-area-inset-*)` as the larger of the two.
   */
  fun safeAreaScript(topPx: Int, bottomPx: Int, density: Float): String =
    "document.documentElement.style.setProperty('--native-sat','${cssPx(topPx, density)}px');" +
      "document.documentElement.style.setProperty('--native-sab','${cssPx(bottomPx, density)}px');"

  /**
   * The JS that writes the same two insets into EVERY document, at the moment it begins to load
   * — before any of the page's own scripts, and so before the first paint. The values are part
   * of the script: a new document has a new `window`, so nothing left on the old one reaches it.
   *
   * At document start the root element does not exist yet, so the script writes the moment it
   * does: a MutationObserver on the document fires as a microtask, before the next rendering
   * opportunity, so the first frame is already laid out with the insets.
   */
  fun documentStartScript(topPx: Int, bottomPx: Int, density: Float): String {
    val sat = cssPx(topPx, density)
    val sab = cssPx(bottomPx, density)
    return "(function(){" +
      "function a(){if(!document.documentElement)return;" +
      "var s=document.documentElement.style;" +
      "s.setProperty('--native-sat','${sat}px');s.setProperty('--native-sab','${sab}px');}" +
      "if(document.documentElement){a();return;}" +
      "new MutationObserver(function(o,m){if(document.documentElement){a();m.disconnect();}})" +
      ".observe(document,{childList:true,subtree:true});" +
      "})();"
  }

  /**
   * The one entry the Activity calls on the WebView the moment it exists: the viewport policy
   * above, on the real `WebSettings`.
   */
  fun applyTo(webView: WebView) {
    applyViewportPolicy(
      object : ViewportSettings {
        override fun setZoomSupported(supported: Boolean) = webView.settings.setSupportZoom(supported)
        override fun setBuiltInZoomControls(enabled: Boolean) = webView.settings.setBuiltInZoomControls(enabled)
        override fun setDisplayZoomControls(enabled: Boolean) = webView.settings.setDisplayZoomControls(enabled)
        override fun setUseWideViewPort(use: Boolean) = webView.settings.setUseWideViewPort(use)
        override fun setLoadWithOverviewMode(overview: Boolean) = webView.settings.setLoadWithOverviewMode(overview)
      },
    )
  }

  /** Writes the insets into the document that is showing, through whatever the Activity has. */
  fun pushInsets(evaluate: (String) -> Unit, topPx: Int, bottomPx: Int, density: Float) {
    evaluate(safeAreaScript(topPx, bottomPx, density))
  }

  /**
   * Whether the document-start script that is registered was built from exactly these values.
   *
   * It is asked on every inset dispatch, and Android delivers one per keyboard-animation frame.
   * Registering or removing a document-start script is not free (Chromium's AwContents flushes
   * the back-forward cache and cancels prerenders on both), and the script is read only by a
   * document that is about to load — so it is replaced only when what it would write differs.
   *
   * `registered` is null when nothing is registered: then it is never current.
   */
  fun scriptIsCurrent(registered: Triple<Int, Int, Float>?, topPx: Int, bottomPx: Int, density: Float): Boolean =
    registered != null && registered.first == topPx && registered.second == bottomPx && registered.third == density
}
