package app.rism.manager

import android.webkit.WebView

/**
 * How Rism's one WebView is set up, free of Android's UI so it is unit-tested on the JVM
 * (`WebViewContractTest`): `MainActivity.onWebViewCreate` calls these — the tests cover the
 * code the phone runs, not a copy of it.
 */
internal object WebViewContract {

  /** What the zoom policy needs from a WebView's settings: no Android types, so a test can
   *  hand in a two-field stand-in and android.jar's stubs stay out of it. */
  interface ZoomSettings {
    /** Whether the view supports zooming (its on-screen controls and gestures). */
    fun supportsZoom(): Boolean

    /** Turns zooming (controls and gestures) on or off. */
    fun setZoomSupported(supported: Boolean)
  }

  /**
   * The page may never be zoomed (0.8, bug 1: Rez's 0.7 test — the whole UI was enlarged
   * and cut, the Add URL button fell off the screen; "why should the app zoom at all?").
   *
   * What is turned off is ZOOM: the pinch gesture and the on-screen zoom controls
   * (`setSupportZoom(false)` — WebSettings: "support zooming using its on-screen zoom
   * controls and gestures"). What is NOT touched is the text zoom: the system's font scale
   * (an accessibility setting) keeps applying to the page's text, exactly as before. This
   * function calls nothing but [ZoomSettings.setZoomSupported].
   */
  fun applyZoomPolicy(settings: ZoomSettings) {
    settings.setZoomSupported(false)
  }

  /** The scale the page starts at: the page's own size (100 % of the device-width
   *  viewport), so a zoom an earlier session left behind never survives a restart. */
  const val PAGE_SCALE_PERCENT: Int = 100

  /** The policy on a real WebView: zoom off, the text zoom left as the system set it. */
  fun applyTo(webView: WebView) {
    applyZoomPolicy(
      object : ZoomSettings {
        override fun supportsZoom(): Boolean = webView.settings.supportZoom()
        override fun setZoomSupported(supported: Boolean) = webView.settings.setSupportZoom(supported)
      },
    )
    webView.setInitialScale(PAGE_SCALE_PERCENT)
  }
}
