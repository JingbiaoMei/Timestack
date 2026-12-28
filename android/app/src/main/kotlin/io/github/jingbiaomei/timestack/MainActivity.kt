package io.github.jingbiaomei.timestack

import android.content.Intent
import android.content.pm.ApplicationInfo
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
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
                TimestackTheme(dark) { TimestackApp(nav, testVm) }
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
     * tests, heat or all (with `heat_seconds`) for the phone test, or stack to stack the photos in
     * the app's own stack-input folder (with `mode`, `length`, `format`, `video` 4k or hd with `fps`
     * and `plain` for a video, and `time_lapse` for only the video). In a debug build, new opens the
     * screen for a new `make` (stack, timelapse or both) with those photos chosen, to test the screens
     * without the system's file picker.
     */
    private fun handle(intent: Intent) {
        if (intent.getStringExtra(EXTRA_SHOW) == SHOW_JOB) nav.showJob()
        when (val run = intent.getStringExtra("run")) {
            null -> Unit
            "stack" -> {
                stackInbox(intent)
                nav.showJob()
            }
            "new" -> if (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) {
                val make = Make.entries.firstOrNull { it.name.equals(intent.getStringExtra("make"), ignoreCase = true) } ?: Make.Stack
                NewStackViewModel.preset = inboxFiles().map { Uri.fromFile(it) }
                nav.home()
                nav.go(Screen.New(make))
            }
            else -> {
                nav.home()
                nav.go(Screen.PhoneTest)
                testVm.handleLaunch(run, intent.getIntExtra("heat_seconds", 0))
            }
        }
    }

    /** The JPEGs and raw files in the app's own stack-input folder, in name order. */
    private fun inboxFiles(): List<File> =
        getExternalFilesDir("stack-input")
            ?.listFiles { f: File -> f.isFile && f.name.lowercase().let { it.endsWith(".jpg") || it.endsWith(".jpeg") || rawPhoto(it) } }
            ?.sortedBy { it.name.lowercase() }
            .orEmpty()

    private fun stackInbox(intent: Intent) {
        val files = inboxFiles()
        if (files.size < 2) {
            StackJob.hookFailed(this, "fewer than 2 photos in stack-input")
            return
        }
        val spec = StackSpec(
            mode = intent.getStringExtra("mode") ?: "lighten",
            cometLength = intent.getFloatExtra("length", 30f),
            format = intent.getStringExtra("format") ?: "jpeg",
            inputs = files.map { StackInput(Uri.fromFile(it), it.name) },
            video = when (intent.getStringExtra("video")) {
                "4k" -> 2160
                "hd" -> 1080
                else -> null
            }?.let { VideoSpec(it, intent.getIntExtra("fps", 30), plain = intent.getBooleanExtra("plain", false)) },
            timeLapse = intent.getBooleanExtra("time_lapse", false),
            lineUp = intent.getBooleanExtra("line_up", false),
        )
        if (spec.timeLapse && spec.video == null) {
            StackJob.hookFailed(this, "a time lapse needs a video")
            return
        }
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
