package io.github.jingbiaomei.nightstack

import android.content.Context
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.MutableIntState
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color

/** Dark: easier on eyes used to the dark, and the colours of a night sky. */
private val NightColors = darkColorScheme(
    primary = Color(0xFF9FB7FF),
    onPrimary = Color(0xFF0B1026),
    primaryContainer = Color(0xFF26335E),
    onPrimaryContainer = Color(0xFFDCE2FF),
    // Material uses the secondary colours for chosen segments, tonal buttons and slider tracks.
    secondary = Color(0xFFBFC6E0),
    onSecondary = Color(0xFF29304A),
    secondaryContainer = Color(0xFF343C5C),
    onSecondaryContainer = Color(0xFFDBE1FA),
    // A warm accent, like an orange star, for what needs noticing.
    tertiary = Color(0xFFFFC98A),
    onTertiary = Color(0xFF2B1700),
    tertiaryContainer = Color(0xFF4A3418),
    onTertiaryContainer = Color(0xFFFFDDB8),
    background = Color(0xFF0B1026),
    onBackground = Color(0xFFE3E7F5),
    surface = Color(0xFF0B1026),
    onSurface = Color(0xFFE3E7F5),
    surfaceVariant = Color(0xFF1A2142),
    onSurfaceVariant = Color(0xFFC5CBE0),
    surfaceContainerLowest = Color(0xFF070A1A),
    surfaceContainerLow = Color(0xFF0F1531),
    surfaceContainer = Color(0xFF141B3A),
    surfaceContainerHigh = Color(0xFF1A2142),
    surfaceContainerHighest = Color(0xFF212A4F),
    outline = Color(0xFF8A91B0),
    outlineVariant = Color(0xFF2E3760),
)

/** Light: the same blues by day. */
private val DayColors = lightColorScheme(
    primary = Color(0xFF3B57A8),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFFDCE2FF),
    onPrimaryContainer = Color(0xFF0D1B4D),
    secondary = Color(0xFF585E72),
    onSecondary = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFDDE2F9),
    onSecondaryContainer = Color(0xFF151B2C),
    tertiary = Color(0xFF8A5200),
    onTertiary = Color(0xFFFFFFFF),
    tertiaryContainer = Color(0xFFFFDDB8),
    onTertiaryContainer = Color(0xFF2C1600),
    background = Color(0xFFF8F9FF),
    onBackground = Color(0xFF1A1B21),
    surface = Color(0xFFF8F9FF),
    onSurface = Color(0xFF1A1B21),
    surfaceVariant = Color(0xFFE2E3F0),
    onSurfaceVariant = Color(0xFF45464F),
    surfaceContainerLowest = Color(0xFFFFFFFF),
    surfaceContainerLow = Color(0xFFF2F3FA),
    surfaceContainer = Color(0xFFECEDF4),
    surfaceContainerHigh = Color(0xFFE6E8F0),
    surfaceContainerHighest = Color(0xFFE0E2EA),
    outline = Color(0xFF757780),
    outlineVariant = Color(0xFFC5C6D0),
)

/** Settings kept between runs; read with [load] before the first screen. */
object AppSettings {
    /** system (follow the phone), light or dark. */
    var theme by mutableStateOf("system")
        private set

    private fun prefs(context: Context) = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    fun load(context: Context) {
        theme = prefs(context).getString("theme", null)?.takeIf { it in themes } ?: "system"
    }

    fun setTheme(context: Context, value: String) {
        if (value !in themes) return
        theme = value
        prefs(context).edit().putString("theme", value).apply()
    }

    val themes = listOf("system", "light", "dark")
}

/** Whether the app is dark now: the setting, or the phone's own when it follows the phone. */
@Composable
fun isAppDark(): Boolean = when (AppSettings.theme) {
    "light" -> false
    "dark" -> true
    else -> isSystemInDarkTheme()
}

@Composable
fun NightStackTheme(dark: Boolean, content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = if (dark) NightColors else DayColors, content = content)
}

/** How many screens showing a picture on black are open; the status bar's icons are light while any is. */
internal val LocalBlackScreens = compositionLocalOf<MutableIntState?> { null }

/**
 * A screen that shows a picture on black, as photo viewers do: always in the dark colours, with
 * light status bar icons, whichever theme the rest of the app is in.
 */
@Composable
internal fun BlackScreen(content: @Composable () -> Unit) {
    val count = LocalBlackScreens.current
    DisposableEffect(count) {
        count?.let { it.intValue++ }
        onDispose { count?.let { it.intValue-- } }
    }
    NightStackTheme(dark = true, content = content)
}
