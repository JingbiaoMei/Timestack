plugins {
    alias(libs.plugins.android.application) apply false
    // Not applied (AGP 9 builds Kotlin itself); listed so the build uses this Kotlin version.
    alias(libs.plugins.kotlin.android) apply false
    alias(libs.plugins.kotlin.compose) apply false
}
