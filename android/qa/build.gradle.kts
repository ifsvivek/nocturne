// SPDX-License-Identifier: GPL-3.0-or-later
// The QA tests as an app of their own (scripts/android-qa.sh): unlike the instrumented test of :app they run in another process, so they can end the app, watch it from outside and drive the real, signed and minified release APK. Never shipped.
plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
}

android {
    namespace = "io.github.ifsvivek.nocturne.qa"
    compileSdk = 35
    defaultConfig {
        applicationId = "io.github.ifsvivek.nocturne.qa"
        minSdk = 26
        targetSdk = 35
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging { resources.excludes += "META-INF/{AL2.0,LGPL2.1}" }
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    implementation(project(":core"))
    implementation(libs.junit)
    implementation(libs.androidx.test.runner)
    implementation(libs.androidx.test.junit)
    implementation(libs.androidx.test.uiautomator)
}
