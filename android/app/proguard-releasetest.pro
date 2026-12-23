# Only the releaseTest build type (the release code under the debug key, for the instrumented test): the test APK leaves out the classes the app APK has, so what androidx.test needs from the app's own dependencies must survive R8 there.
-keep class androidx.tracing.** { *; }
-keep class kotlin.** { *; }
-keep class kotlinx.coroutines.** { *; }
# The test calls the client library directly (to prepare data as a second user), by name.
-keep class io.github.ifsvivek.nocturne.core.Client { *; }
-keep class io.github.ifsvivek.nocturne.core.Client$Companion { *; }
-keep class io.github.ifsvivek.nocturne.core.Device { *; }
-keep class io.github.ifsvivek.nocturne.core.LibraryQuery { *; }
-keep class io.github.ifsvivek.nocturne.core.AuthResult { *; }
-keep class io.github.ifsvivek.nocturne.core.User { *; }
-keep class io.github.ifsvivek.nocturne.core.Item { *; }
-keep class io.github.ifsvivek.nocturne.core.ItemList { *; }
-keep class io.github.ifsvivek.nocturne.core.Sort { *; }
-keep class io.github.ifsvivek.nocturne.core.UserData { *; }
