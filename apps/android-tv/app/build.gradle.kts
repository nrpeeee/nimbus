import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

// Version comes from version.json at the repo root (scripts/version.mjs bumps the build).
@Suppress("UNCHECKED_CAST")
val nimbusVersion = groovy.json.JsonSlurper().parse(rootProject.file("../../version.json")) as Map<String, Any>

android {
    namespace = "dev.nimbus.media.tv"
    compileSdk = 36

    defaultConfig {
        applicationId = "dev.nimbus.media.tv"
        minSdk = 24
        targetSdk = 36
        versionCode = (nimbusVersion["build"] as Number).toInt()
        versionName = "${nimbusVersion["version"]} (build ${nimbusVersion["build"]})"
        // The Rust core is prebuilt into src/main/jniLibs by cargo-ndk, and libmpv comes
        // as an AAR (see docs/BUILDING.md). Release APKs carry only the two ARM ABIs real
        // TVs use. Native libraries are stored uncompressed, so every extra ABI adds tens
        // of MB; x86_64 (the emulator) is added for debug builds only, below.
        ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a") }
    }

    // Release signing: keystore.properties next to this project (not committed):
    //   storeFile=/path/to/nimbus-release.jks  storePassword=…  keyAlias=nimbus  keyPassword=…
    // or the NIMBUS_KEYSTORE / NIMBUS_KEYSTORE_PASSWORD / NIMBUS_KEY_ALIAS / NIMBUS_KEY_PASSWORD
    // environment variables. Release builds fail closed when signing credentials are missing; pass
    // -Pnimbus.allowDebugReleaseSigning=true ONLY for unsigned local/CI test builds.
    val ks = Properties().apply {
        rootProject.file("keystore.properties").takeIf { it.exists() }?.inputStream()?.use { load(it) }
        System.getenv("NIMBUS_KEYSTORE")?.let { setProperty("storeFile", it) }
        System.getenv("NIMBUS_KEYSTORE_PASSWORD")?.let { setProperty("storePassword", it) }
        System.getenv("NIMBUS_KEY_ALIAS")?.let { setProperty("keyAlias", it) }
        System.getenv("NIMBUS_KEY_PASSWORD")?.let { setProperty("keyPassword", it) }
    }
    val requiredKsKeys = listOf("storeFile", "storePassword", "keyAlias", "keyPassword")
    val hasAnyReleaseKey = requiredKsKeys.any { !ks.getProperty(it).isNullOrBlank() }
    val hasCompleteReleaseKey = requiredKsKeys.all { !ks.getProperty(it).isNullOrBlank() }
    val allowDebugReleaseSigning = providers.gradleProperty("nimbus.allowDebugReleaseSigning").orNull == "true"
    val isReleaseTaskRequested = gradle.startParameter.taskNames.any { it.contains("release", ignoreCase = true) }

    if (isReleaseTaskRequested) {
        if (hasCompleteReleaseKey) {
            val ksFile = file(ks.getProperty("storeFile"))
            if (!ksFile.exists()) {
                throw org.gradle.api.GradleException("nimbus: release keystore file not found at ${ksFile.absolutePath}")
            }
        } else if (hasAnyReleaseKey) {
            val missing = requiredKsKeys.filter { ks.getProperty(it).isNullOrBlank() }
            throw org.gradle.api.GradleException("nimbus: incomplete release signing configuration; missing: ${missing.joinToString(", ")}")
        } else if (!allowDebugReleaseSigning) {
            throw org.gradle.api.GradleException(
                "nimbus: release signing credentials missing. Configure apps/android-tv/keystore.properties " +
                    "or NIMBUS_KEYSTORE / NIMBUS_KEYSTORE_PASSWORD / NIMBUS_KEY_ALIAS / NIMBUS_KEY_PASSWORD " +
                    "(pass -Pnimbus.allowDebugReleaseSigning=true only for local/CI test builds)."
            )
        }
    }

    signingConfigs {
        if (hasCompleteReleaseKey) {
            create("release") {
                storeFile = file(ks.getProperty("storeFile"))
                storePassword = ks.getProperty("storePassword")
                keyAlias = ks.getProperty("keyAlias")
                keyPassword = ks.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".debug"
            ndk { abiFilters += "x86_64" }
        }
        release {
            // Compose is much smoother on TV hardware in a non-debuggable build.
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = when {
                hasCompleteReleaseKey -> signingConfigs.getByName("release")
                allowDebugReleaseSigning -> {
                    logger.warn("nimbus: nimbus.allowDebugReleaseSigning=true; signing release APK with the debug key (test/CI only)")
                    signingConfigs.getByName("debug")
                }
                else -> null
            }
        }
    }

    compileOptions {
        // java.time on Android 7 (API 24-25).
        isCoreLibraryDesugaringEnabled = true
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures { compose = true }
    packaging {
        jniLibs { useLegacyPackaging = false }
    }
    testOptions {
        unitTests.isIncludeAndroidResources = true
        unitTests.all { test ->
            // The JVM test drives the generated bindings against a host build
            // of the core: `cargo build -p nimbus-ffi -p nimbus-test-fixtures`.
            val target = rootDir.resolve("../../target/debug")
            test.systemProperty("jna.library.path", target.absolutePath)
            test.systemProperty("nimbus.target", target.absolutePath)
            // Forward optional Roborazzi flags (e.g. -Proborazzi.test.record=true or -Proborazzi.test.verify=true)
            // instead of unconditionally re-recording PNGs in app/build/screens.
            providers.gradleProperty("roborazzi.test.record").orNull?.let { test.systemProperty("roborazzi.test.record", it) }
            providers.gradleProperty("roborazzi.test.verify").orNull?.let { test.systemProperty("roborazzi.test.verify", it) }
            // Optional Maven mirror for Robolectric's android-all download.
            providers.gradleProperty("robolectricRepo").orNull?.let { test.systemProperty("robolectric.dependency.repo.url", it) }
        }
    }
}

// The GPL text and the third-party notices go into the APK as assets/licenses/.
val licenseAssets by tasks.registering(Sync::class) {
    from(rootProject.file("../../LICENSE")) { rename { "LICENSE.txt" } }
    from(rootProject.file("../../THIRD_PARTY_NOTICES.md"))
    into(layout.buildDirectory.dir("generated/licenseAssets/licenses"))
}
android.sourceSets["main"].assets.srcDir(layout.buildDirectory.dir("generated/licenseAssets"))
tasks.named("preBuild") { dependsOn(licenseAssets) }

kotlin {
    compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) }
}

dependencies {
    coreLibraryDesugaring("com.android.tools:desugar_jdk_libs:2.1.5")
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material.icons)
    implementation(libs.tv.material)
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.exoplayer.hls)
    implementation(libs.media3.exoplayer.dash)
    implementation(libs.media3.ui)
    // libmpv + FFmpeg for Android (the player on Android 8+). A local AAR, fetched by
    // scripts/fetch-libmpv-android.* and not committed.
    implementation(fileTree("libs") { include("*.aar") })
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.coil.compose)
    implementation(libs.coil.network)
    implementation(libs.coil.svg)
    // The UniFFI bindings call into the Rust core through JNA.
    implementation("net.java.dev.jna:jna:${libs.versions.jna.get()}@aar")
    debugImplementation(libs.compose.ui.tooling)

    testImplementation(libs.junit)
    // Screenshot tests: Robolectric renders the real UI against the host core.
    testImplementation(libs.robolectric)
    testImplementation(libs.roborazzi)
    testImplementation(libs.roborazzi.compose)
    testImplementation(libs.compose.ui.test.junit4)
    testImplementation(libs.androidx.test.core)
    debugImplementation(libs.compose.ui.test.manifest)
    // Plain JNA jar for the host JVM (the aar only carries Android natives).
    testImplementation(libs.jna)
}
