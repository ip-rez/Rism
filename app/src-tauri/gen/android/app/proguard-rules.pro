# Rism Android Release ProGuard / R8 rules
# Keep all Wry, Tauri, MainActivity, Service, and Receiver classes/methods invoked from Rust via JNI
# or Android manifest/WebView JavaScript interfaces.

-keep class app.rism.manager.** { *; }
-keep class * extends android.app.Activity { *; }
-keep class * extends android.app.Service { *; }
-keep class * extends android.content.BroadcastReceiver { *; }
-keep class * extends androidx.appcompat.app.AppCompatActivity { *; }
-keep class * extends androidx.core.content.FileProvider { *; }

-keepclassmembers class * {
  native <methods>;
  @android.webkit.JavascriptInterface <methods>;
}

-keep class * extends android.webkit.WebViewClient { *; }
-keep class * extends android.webkit.WebChromeClient { *; }
-keep class * extends android.webkit.WebView { *; }

# Keep Tauri plugin classes invoked via JNI / reflection
-keep class app.tauri.** { *; }
-keep class com.tauri.** { *; }

# Strip verbose debug logs in release
-assumenosideeffects class android.util.Log {
  public static int d(...);
  public static int v(...);
}