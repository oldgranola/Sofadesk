plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// The Rust library and its Kotlin bindings are made by ../build-rust.sh.

// The build number goes up with every GitHub build ("Android APK" run
// number), so each new test APK shows a new number and installs as an update.
val buildNumber = System.getenv("GITHUB_RUN_NUMBER")?.toIntOrNull() ?: 1

// The app version is the one in the workspace Cargo.toml, shared with the PC apps.
val appVersion: String = rootProject.file("../Cargo.toml").readLines()
    .first { it.startsWith("version = ") }
    .substringAfter('"').substringBefore('"')
// Official releases: 0.2.0 -> 2000, 1.4.3 -> 1004003. Always grows with the version.
val releaseVersionCode: Int = appVersion.split(".").map { it.toInt() }
    .let { (major, minor, patch) -> major * 1_000_000 + minor * 1_000 + patch }

// The official release key comes from GitHub secrets (see docs/RELEASES.md).
// Without it (on a normal PC build) the release build is left unsigned.
val releaseKeystore: String? = System.getenv("ANDROID_KEYSTORE_FILE")
val uniffiDir = layout.buildDirectory.dir("generated/uniffi")

android {
    namespace = "app.sofadesk"
    compileSdk = 36

    defaultConfig {
        applicationId = "app.sofadesk"
        minSdk = 26
        targetSdk = 36
        versionCode = releaseVersionCode
        versionName = appVersion
        ndk { abiFilters += listOf("arm64-v8a") }
    }

    signingConfigs {
        // A fixed test key, so each new test APK installs over the last one
        // (keeping the pairing). Only for the "SofaDesk Test" app.
        getByName("debug") {
            storeFile = file("debug.keystore")
            storePassword = "android"
            keyAlias = "androiddebugkey"
            keyPassword = "android"
        }
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        // Test builds: a separate app ("SofaDesk Test", app.sofadesk.test), so it
        // can sit next to the official app on the same phone.
        debug {
            applicationIdSuffix = ".test"
            versionNameSuffix = " test (build $buildNumber)"
            // Its name comes from src/debug/res/values/strings.xml.
        }
        release {
            isMinifyEnabled = false
            if (releaseKeystore != null) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    sourceSets["main"].java.srcDir(uniffiDir.map { it.dir("kotlin") })
    sourceSets["main"].jniLibs.srcDir(uniffiDir.map { it.dir("jniLibs") })
}

// Test builds count up with the GitHub run number, so each one installs as an update.
androidComponents {
    onVariants(selector().withBuildType("debug")) { variant ->
        variant.outputs.forEach { it.versionCode.set(buildNumber) }
    }
}

kotlin {
    jvmToolchain(17)
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2025.09.00")
    implementation(composeBom)
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.10.1")
    implementation("androidx.core:core-ktx:1.16.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    // UniFFI's Kotlin code talks to the Rust library through JNA.
    implementation("net.java.dev.jna:jna:5.17.0@aar")
}
