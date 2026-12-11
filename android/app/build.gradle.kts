plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
    alias(libs.plugins.ksp)
}

val releaseKeystore: String? = System.getenv("ANDROID_KEYSTORE_FILE")

android {
    namespace = "dev.dickey.stereo"
    compileSdk {
        version = release(37) { minorApiLevel = 1 }
    }

    defaultConfig {
        applicationId = "dev.dickey.stereo"
        minSdk = 29
        targetSdk = 37
        versionName = (findProperty("versionName") as String?) ?: "0.0.0-dev"
        versionCode = ((findProperty("versionCode") as String?) ?: "1").toInt()
    }

    signingConfigs {
        create("release") {
            if (releaseKeystore != null) {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        // LRCLIB base URL: debug builds can point at a fake (-PlrclibUrl=http://127.0.0.1:4599/lrclib); release never.
        debug {
            buildConfigField("String", "LRCLIB_URL", "\"${(findProperty("lrclibUrl") as String?) ?: "https://lrclib.net"}\"")
            // Updater in a debug build, against a fake release server (-PupdaterUrl=http://10.0.2.2:4598); release never.
            buildConfigField("String", "UPDATER_URL", "\"${(findProperty("updaterUrl") as String?) ?: ""}\"")
        }
        release {
            buildConfigField("String", "LRCLIB_URL", "\"https://lrclib.net\"")
            buildConfigField("String", "UPDATER_URL", "\"\"")
            isMinifyEnabled = false
            signingConfig = signingConfigs.getByName("release").takeIf { releaseKeystore != null }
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

    testOptions {
        // android.util.Log in the updater must not throw in plain JVM tests
        unitTests.isReturnDefaultValues = true
    }
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.navigation.compose)
    implementation(libs.androidx.datastore.preferences)

    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.graphics)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.compose.material3)
    debugImplementation(libs.androidx.compose.ui.tooling)

    implementation(libs.androidx.media3.exoplayer)
    implementation(libs.androidx.media3.session)
    implementation(libs.androidx.media3.common)

    // Home-screen widgets
    implementation(libs.glance.appwidget)

    // Room (downloads index) and WorkManager (downloads sync).
    implementation(libs.room.runtime)
    implementation(libs.room.ktx)
    ksp(libs.room.compiler)
    implementation(libs.androidx.work.runtime.ktx)

    implementation(libs.okhttp)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.coil.compose)
    implementation(libs.coil.network.okhttp)

    testImplementation(libs.okhttp.mockwebserver)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(libs.junit)
}
