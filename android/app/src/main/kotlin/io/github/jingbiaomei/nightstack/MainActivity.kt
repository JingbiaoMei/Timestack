package io.github.jingbiaomei.nightstack

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import java.io.File

class MainActivity : ComponentActivity() {
    private val testVm: TestViewModel by viewModels()
    private var tab by mutableIntStateOf(0)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        savedInstanceState?.let { tab = it.getInt("tab") }
        setContent {
            NightStackTheme {
                Scaffold(
                    topBar = {
                        PrimaryTabRow(selectedTabIndex = tab, modifier = Modifier.statusBarsPadding()) {
                            Tab(selected = tab == 0, onClick = { tab = 0 }, text = { Text("Stack") })
                            Tab(selected = tab == 1, onClick = { tab = 1 }, text = { Text("Phone test") })
                        }
                    },
                ) { padding ->
                    when (tab) {
                        0 -> StackScreen(Modifier.padding(padding))
                        else -> TestScreen(Modifier.padding(padding), testVm)
                    }
                }
            }
        }
        if (savedInstanceState == null) handle(intent)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putInt("tab", tab)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    /**
     * For testing over adb (scripts/phone_test.sh, scripts/phone_stack.sh): the extra `run` is
     * tests, heat or all (with `heat_seconds`) for the phone test, or stack to stack the JPEGs in
     * the app's own stack-input folder (with `mode`, `length`, `format`, and `video` 4k or hd with
     * `fps` for a video).
     */
    private fun handle(intent: Intent) {
        when (val run = intent.getStringExtra("run")) {
            null -> Unit
            "stack" -> {
                tab = 0
                stackInbox(intent)
            }
            else -> {
                tab = 1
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
}

/** Always dark: the app is used at night. */
private val NightColors = darkColorScheme(
    primary = Color(0xFF9FB7FF),
    onPrimary = Color(0xFF0B1026),
    background = Color(0xFF0B1026),
    onBackground = Color(0xFFE3E7F5),
    surface = Color(0xFF0B1026),
    onSurface = Color(0xFFE3E7F5),
    surfaceVariant = Color(0xFF1A2142),
    onSurfaceVariant = Color(0xFFC5CBE0),
    surfaceContainerHighest = Color(0xFF1A2142),
)

@Composable
fun NightStackTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = NightColors, content = content)
}
