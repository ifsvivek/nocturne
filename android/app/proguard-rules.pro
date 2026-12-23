# SPDX-License-Identifier: GPL-3.0-or-later
# The libraries bring their own consumer rules; OkHttp's optional TLS providers are not on Android.
-dontwarn org.bouncycastle.**
-dontwarn org.conscrypt.**
-dontwarn org.openjsse.**
# Annotation-only classes that androidx.test (the releaseTest instrumented build) names and ships no jar for.
-dontwarn com.google.errorprone.annotations.**
