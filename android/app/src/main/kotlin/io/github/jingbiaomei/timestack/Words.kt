package io.github.jingbiaomei.timestack

import android.content.Context
import android.content.res.Configuration
import android.content.res.Resources
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.platform.LocalResources
import java.util.Locale
import kotlin.math.roundToInt

// Words the screens and the background work share, in the app's language (res/values*/strings.xml).
// Each comes as a function on Resources, for the stacking job and its notification, and as a
// composable that follows the language the screen is shown in.

/** "24 photos". */
fun Resources.photos(n: Int): String = getQuantityString(R.plurals.photos, n, n)

@Composable
@ReadOnlyComposable
internal fun photos(n: Int): String = LocalResources.current.photos(n)

/** A duration, short: "45 s", "3 min", "3 min 20 s". */
fun Resources.duration(seconds: Double): String {
    val s = seconds.roundToInt()
    return when {
        s < 60 -> getString(R.string.duration_seconds, s)
        s % 60 == 0 -> getString(R.string.duration_minutes, s / 60)
        else -> getString(R.string.duration_minutes_seconds, s / 60, s % 60)
    }
}

@Composable
@ReadOnlyComposable
internal fun duration(seconds: Double): String = LocalResources.current.duration(seconds)

/** What a stack in [mode] is called: "Trails". */
fun Resources.modeTitle(mode: String): String = stackKinds.firstOrNull { it.mode == mode }?.let { getString(it.title) } ?: mode

@Composable
@ReadOnlyComposable
internal fun modeTitle(mode: String): String = LocalResources.current.modeTitle(mode)

/** What a stack, a time lapse, or both, in [mode] is called in lists and titles. */
fun Resources.title(mode: String, make: Make): String = when (make) {
    Make.Stack -> this.modeTitle(mode)
    Make.Both -> getString(R.string.title_both, this.modeTitle(mode))
    Make.TimeLapse -> getString(
        when (mode) {
            "comet" -> R.string.title_comet_time_lapse
            "lighten" -> R.string.title_trails_time_lapse
            "mean" -> R.string.title_average_time_lapse
            "darken" -> R.string.title_darkest_time_lapse
            else -> R.string.title_time_lapse
        },
    )
}

@Composable
@ReadOnlyComposable
internal fun title(mode: String, make: Make): String = LocalResources.current.title(mode, make)

/** Two sentences one after the other, spaced as the language spaces them. */
@Composable
@ReadOnlyComposable
internal fun sentences(first: String, second: String): String = LocalResources.current.getString(R.string.two_sentences, first, second)

/** The English words, whatever the app's language: for EXIF, which holds ASCII only. */
fun Context.english(): Resources =
    createConfigurationContext(Configuration(resources.configuration).apply { setLocale(Locale.ENGLISH) }).resources
