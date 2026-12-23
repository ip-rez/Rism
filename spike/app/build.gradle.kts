// Proof spike app (throwaway): no Rism code, no third-party library. Only the platform.
plugins { id("com.android.application"); id("org.jetbrains.kotlin.android") }
android {
    namespace = "app.rism.spike"
    compileSdk = 34
    defaultConfig {
        applicationId = "app.rism.spike"
        minSdk = 26
        targetSdk = 34
        versionCode = 1
        versionName = "0"
        ndk { abiFilters += listOf("x86_64", "arm64-v8a", "armeabi-v7a") }
    }
    buildTypes { release { isMinifyEnabled = false; signingConfig = signingConfigs.getByName("debug") } }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    kotlinOptions { jvmTarget = "17" }
    packaging {
        // The runtime must sit in nativeLibraryDir as plain files (Android 10+ only exec()s there).
        jniLibs {
            useLegacyPackaging = true
            // Never let AGP touch these: one is a Python interpreter, one a static executable,
            // one a zip that is also a script. Stripping or "aligning" them would break them.
            keepDebugSymbols += "**/librism_*.so"
        }
    }
    lint { checkReleaseBuilds = false; abortOnError = false }
}
