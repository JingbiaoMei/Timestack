package io.github.jingbiaomei.nightstack

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

class MainActivity : ComponentActivity() {
    private val vm: TestViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent { NightStackTheme { TestScreen(vm) } }
        if (savedInstanceState == null) handle(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    /** Extras `run` (tests, heat or all) and `heat_seconds` start a run, for testing over adb. */
    private fun handle(intent: Intent) {
        vm.handleLaunch(intent.getStringExtra("run"), intent.getIntExtra("heat_seconds", 0))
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
