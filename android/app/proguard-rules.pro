# R8 / ProGuard rules for TapSayMic release builds.
# AndroidX, Jetpack Compose, Kotlin Coroutines, and OkHttp ship their own
# consumer rules; keep ZXing embedded scanner entry points intact.

-keep class com.journeyapps.barcodescanner.** { *; }
-keep class com.google.zxing.** { *; }

# Keep optional OkHttp / Okio platform references from causing R8 warnings.
-dontwarn okhttp3.**
-dontwarn okio.**
-dontwarn org.conscrypt.**
-dontwarn org.openjsse.**
-dontwarn org.bouncycastle.**
