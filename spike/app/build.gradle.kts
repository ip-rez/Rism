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
    packaging { jniLibs { useLegacyPackaging = true } }
}
// The spike is a proof on an API-34 emulator, not a product: no lint gate, no vital check.
android { lint { checkReleaseBuilds = false; abortOnError = false } }
