package io.github.jingbiaomei.nightstack

import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import java.io.File

class MainActivity : ComponentActivity() {
    private val testVm: TestViewModel by viewModels()
    private val nav: Navigator by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        AppSettings.load(this)
        setContent {
            val dark = isAppDark()
            val blackScreens = remember { mutableIntStateOf(0) }
            // Light status bar icons over the dark theme and over pictures on black, dark ones otherwise.
            val darkBars = dark || blackScreens.intValue > 0
            DisposableEffect(darkBars) {
                enableEdgeToEdge(
                    statusBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT) { darkBars },
                    navigationBarStyle = SystemBarStyle.auto(LIGHT_SCRIM, DARK_SCRIM) { darkBars },
                )
                onDispose {}
            }
            CompositionLocalProvider(LocalBlackScreens provides blackScreens) {
                NightStackTheme(dark) { NightStackApp(nav, testVm) }
            }
        }
        if (savedInstanceState == null) handle(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    /**
     * [EXTRA_SHOW] [SHOW_JOB], from the stacking notification, shows the stack being made or just
     * finished.
     *
     * For testing over adb (scripts/phone_test.sh, scripts/phone_stack.sh): the extra `run` is
     * tests, heat or all (with `heat_seconds`) for the phone test, or stack to stack the JPEGs in
     * the app's own stack-input folder (with `mode`, `length`, `format`, and `video` 4k or hd with
     * `fps` for a video).
     */
    private fun handle(intent: Intent) {
        if (intent.getStringExtra(EXTRA_SHOW) == SHOW_JOB) nav.showJob()
        when (val run = intent.getStringExtra("run")) {
            null -> Unit
            "stack" -> {
                stackInbox(intent)
                nav.showJob()
            }
            else -> {
                nav.home()
                nav.go(Screen.PhoneTest)
                testVm.handleLaunch(run, intent.getIntExtra("heat_seconds", 0))
            }
        }
    }

    private fun stackInbox(intent: Intent) {
        val inbox = getExternalFilesDir("stack-input")
        val files = inbox?.listFiles { f: File -> f.isFile && f.name.lowercase().let { it.endsWith(".jpg") || it.endsWith(".jpeg") } }
            ?.sortedBy { it.name.lowercase() }
            .orEmpty()
        if (files.size < 2) {
            Log.i(StackJob.TAG, "FAILED fewer than 2 JPEGs in $inbox")
            return
        }
        val spec = StackSpec(
            mode = intent.getStringExtra("mode") ?: "lighten",
            cometLength = intent.getFloatExtra("length", 30f),
            format = intent.getStringExtra("format") ?: "jpeg",
            inputs = files.map { StackInput(Uri.fromFile(it), it.name) },
            video = when (intent.getStringExtra("video")) {
                "4k" -> VideoSpec(2160, intent.getIntExtra("fps", 30))
                "hd" -> VideoSpec(1080, intent.getIntExtra("fps", 30))
                else -> null
            },
        )
        StackJob.start(this, spec)
    }

    companion object {
        const val EXTRA_SHOW = "show"
        const val SHOW_JOB = "job"

        /** Behind three-button navigation, as Android's own apps use. */
        private val LIGHT_SCRIM = Color.argb(0xE6, 0xFF, 0xFF, 0xFF)
        private val DARK_SCRIM = Color.argb(0x80, 0x1B, 0x1B, 0x1B)
    }
}
