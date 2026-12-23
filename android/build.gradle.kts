// SPDX-License-Identifier: GPL-3.0-or-later
plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.kotlin.android) apply false
    alias(libs.plugins.kotlin.jvm) apply false
    alias(libs.plugins.kotlin.compose) apply false
    alias(libs.plugins.kotlin.serialization) apply false
}

// The build server mirrors the tree with `rsync --delete`, so its build output lives outside the tree (scripts/android-env.sh).
System.getenv("NOCTURNE_ANDROID_BUILD")?.let { out ->
    allprojects { layout.buildDirectory.set(file("$out/${if (path == ":") "root" else name}")) }
}
