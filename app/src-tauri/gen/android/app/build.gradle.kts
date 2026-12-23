import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

val ciKeystorePath = System.getenv("ANDROID_KEYSTORE_PATH")
val ciKeystorePass = System.getenv("ANDROID_KEYSTORE_PASSWORD")
val ciKeyAlias = System.getenv("ANDROID_KEY_ALIAS")
val ciKeyPass = System.getenv("ANDROID_KEY_PASSWORD")

android {
    compileSdk = 35
    namespace = "app.rism.manager"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "app.rism.manager"
        minSdk = 24
        targetSdk = 34
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        // The display versionName, mapped from the config's SemVer by the ONE rule
        // (crates/core/src/version.rs): 0.3.0-beta.1 → "0.3-beta", 0.3.0-beta.2 →
        // "0.3-beta.2", 1.0.0 → "1.0". versionName has no SemVer grammar restriction.
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.3.4")
            .let { name ->
                val m = Regex("^(\\d+)\\.(\\d+)\\.0-(beta)\\.(1)$").find(name)
                if (m != null) "${m.groupValues[1]}.${m.groupValues[2]}-${m.groupValues[3]}"
                else {
                    val m2 = Regex("^(\\d+)\\.(\\d+)\\.0-(beta)\\.(\\d+)$").find(name)
                    if (m2 != null) "${m2.groupValues[1]}.${m2.groupValues[2]}-${m2.groupValues[3]}.${m2.groupValues[4]}"
                    else {
                        val m3 = Regex("^(\\d+)\\.(\\d+)\\.0$").find(name)
                        if (m3 != null) "${m3.groupValues[1]}.${m3.groupValues[2]}" else name
                    }
                }
            }
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }
    signingConfigs {
        if (!ciKeystorePath.isNullOrBlank() && file(ciKeystorePath).exists()) {
            create("release") {
                storeFile = file(ciKeystorePath)
                storePassword = ciKeystorePass ?: ""
                keyAlias = ciKeyAlias ?: "rism"
                keyPassword = ciKeyPass ?: ciKeystorePass ?: ""
            }
        }
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
            }
        }
        getByName("release") {
            signingConfigs.findByName("release")?.let { signingConfig = it }
            isMinifyEnabled = true
            isShrinkResources = true
            isDebuggable = false
            isJniDebuggable = false
            ndk {
                debugSymbolLevel = "none"
            }
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                  exclude("proguard-rules.pro")
                }.files.toTypedArray()
            )
        }
    }
    packaging {
        jniLibs {
            // Android 10+ only lets an app exec() files in its own nativeLibraryDir, so the
            // bundled yt-dlp runtime (Python launcher, yt-dlp zipimport, QuickJS) must be
            // extracted there as plain files at install time. They are compressed in the APK
            // and unpacked on install; never stripped (one is a 4.5 KB launcher, one a zip
            // script, one a small PIE executable).
            useLegacyPackaging = true
            keepDebugSymbols += "**/librism_*.so"
        }
        resources {
            excludes += listOf(
                "META-INF/*.kotlin_module",
                "DebugProbesKt.bin",
                "META-INF/*.version",
                "kotlin/**",
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
    testOptions {
        unitTests {
            // The updater's install contract is unit-tested on the JVM (`InstallContractTest`):
            // android.jar's stubs answer defaults there instead of throwing "not mocked".
            isReturnDefaultValues = true
        }
    }
    lint {
        // AGP 8.7.3 lint crashes with IncompatibleClassChangeError against lifecycle 2.10 + Kotlin 2.2
        checkReleaseBuilds = false
        abortOnError = false
        disable += listOf("NullSafeMutableLiveData")
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../.."
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
