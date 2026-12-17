plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// The Rust library and its Kotlin bindings are made by ../build-rust.sh.

// The build number goes up with every GitHub build ("Android APK" run
// number), so each new APK shows a new number and installs as an update.
val buildNumber = System.getenv("GITHUB_RUN_NUMBER")?.toIntOrNull() ?: 1
val uniffiDir = layout.buildDirectory.dir("generated/uniffi")

android {
    namespace = "app.sofadesk"
    compileSdk = 36

    defaultConfig {
        applicationId = "app.sofadesk"
        minSdk = 26
        targetSdk = 36
        versionCode = buildNumber
        versionName = "0.1.0 (build $buildNumber)"
        ndk { abiFilters += listOf("arm64-v8a") }
    }

    // A fixed test key, so each new test APK installs over the last one
    // (keeping the pairing). Not for publishing in an app store.
    signingConfigs {
        getByName("debug") {
            storeFile = file("debug.keystore")
            storePassword = "android"
            keyAlias = "androiddebugkey"
            keyPassword = "android"
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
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
