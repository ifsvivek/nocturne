// SPDX-License-Identifier: GPL-3.0-or-later
import com.android.build.api.variant.FilterConfiguration.FilterType

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

val BASE_VERSION_CODE = 3
val ABI_CODES = mapOf("armeabi-v7a" to 1, "arm64-v8a" to 2, "x86" to 3, "x86_64" to 4)

android {
    namespace = "io.github.ifsvivek.nocturne"
    compileSdk = 35
    defaultConfig {
        applicationId = "io.github.ifsvivek.nocturne"
        minSdk = 26
        targetSdk = 35
        versionCode = BASE_VERSION_CODE
        versionName = "0.2.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }
    // Release signing comes from the environment or Gradle properties only; without them the release APKs stay unsigned and scripts/android-sign.sh signs them on the maintainer's machine.
    fun setting(name: String) = providers.environmentVariable(name).orElse(providers.gradleProperty(name)).orNull
    val keystore = setting("NOCTURNE_ANDROID_KEYSTORE")
    if (keystore != null) {
        signingConfigs.create("release") {
            storeFile = file(keystore)
            storePassword = setting("NOCTURNE_ANDROID_KEYSTORE_PASSWORD")
            keyAlias = setting("NOCTURNE_ANDROID_KEY_ALIAS")
            keyPassword = setting("NOCTURNE_ANDROID_KEY_PASSWORD")
        }
    }
    buildTypes {
        debug { applicationIdSuffix = ".debug" }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            ndk.debugSymbolLevel = "NONE"
            signingConfig = signingConfigs.findByName("release")
        }
        // The release code (R8, resources shrunk) under the throwaway debug key, so the instrumented tests can run against what is published.
        create("releaseTest") {
            initWith(getByName("release"))
            applicationIdSuffix = ".releasetest"
            signingConfig = signingConfigs.getByName("debug")
            proguardFile("proguard-releasetest.pro")
            testProguardFiles("proguard-rules.pro")
            matchingFallbacks += "release"
        }
    }
    // One APK per ABI plus a universal one, only when a release is built (debug and the tests stay a single APK).
    splits.abi {
        isEnable = gradle.startParameter.taskNames.any { it.contains("Release") }
        reset()
        include(*ABI_CODES.keys.toTypedArray())
        isUniversalApk = true
    }
    androidResources { localeFilters += "en" }
    // -Pnocturne.testBuildType=releaseTest builds the instrumented tests against the minified code (scripts/android-e2e.sh with NOCTURNE_E2E_VARIANT=releaseTest).
    testBuildType = providers.gradleProperty("nocturne.testBuildType").getOrElse("debug")
    buildFeatures {
        compose = true
        buildConfig = true
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    lint {
        warningsAsErrors = true
        // Looked at and meant so: see lint.xml.
        lintConfig = file("lint.xml")
    }
    // F-Droid: no dependency block encrypted for Google in the APK.
    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }
    packaging {
        resources.excludes += setOf(
            "META-INF/{AL2.0,LGPL2.1}", "META-INF/versions/9/OSGI-INF/MANIFEST.MF", "META-INF/*.version", "META-INF/*.kotlin_module",
            "META-INF/LICENSE*", "META-INF/NOTICE*", "META-INF/DEPENDENCIES", "META-INF/INDEX.LIST", "META-INF/proguard/**",
            "DebugProbesKt.bin", "kotlin-tooling-metadata.json", "kotlin/**", "**/*.kotlin_builtins", "**/*.md", "**/*.txt",
        )
    }
}

// versionCode = BASE * 10 + ABI index, so the APKs of one release coexist on a release page and in F-Droid; on a device the most specific one has the highest code.
androidComponents.onVariants { variant ->
    variant.outputs.forEach { out ->
        val abi = out.filters.find { it.filterType == FilterType.ABI }?.identifier
        out.versionCode.set(BASE_VERSION_CODE * 10 + (ABI_CODES[abi] ?: 0))
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
        allWarningsAsErrors.set(true)
    }
}

dependencies {
    implementation(project(":core"))
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.androidx.core)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.datastore)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.material3)
    implementation(libs.tv.material)
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.ui)
    implementation(libs.media3.session)
    implementation(libs.media3.datasource.okhttp)
    implementation(libs.coil.compose)
    implementation(libs.coil.network.okhttp)
    testImplementation(libs.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.junit)
    androidTestImplementation(libs.androidx.test.uiautomator)
}
