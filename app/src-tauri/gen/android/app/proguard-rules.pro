# Rism Android Release ProGuard / R8 rules
# Keep all Wry, Tauri, MainActivity, Service, and Receiver classes/methods invoked from Rust via JNI
# or Android manifest/WebView JavaScript interfaces.

-keep class app.rism.manager.** { *; }

# The JNI bridge (Rust → Kotlin), spelled out ONE METHOD AT A TIME. Rism's Rust side looks
# these up by name and signature with GetStaticMethodID; a rename or a removal is a
# NoSuchMethodError at runtime, on the phone, with no compile-time signal. The broad keep
# above already covers them today — these lines are the contract, and the CI's dex check
# (verify-apks.py) asserts each signature is really in the shipped APK.
#   static String installApk(String)      the updater's installer launch
#   static String installOutcome()        what became of that launch
#   static String verifyApk(String)       the downloaded APK is Rism, signed alike
#   static String updaterInfo()           ABI + version, as JSON
-keepclassmembers class app.rism.manager.MainActivity {
    public static java.lang.String installApk(java.lang.String);
    public static java.lang.String installOutcome();
    public static java.lang.String verifyApk(java.lang.String);
    public static java.lang.String updaterInfo();
}
-keepnames class app.rism.manager.MainActivity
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
