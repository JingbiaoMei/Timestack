package io.github.jingbiaomei.nightstack

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Card
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp

/** About the app, where it saves, and the tools for testing a phone. */
@Composable
fun SettingsScreen(nav: Navigator) {
    val context = LocalContext.current
    val version = remember {
        runCatching { context.packageManager.getPackageInfo(context.packageName, 0).versionName }.getOrNull() ?: "?"
    }
    val engine = remember { runCatching { Native.version() }.getOrDefault("?") }
    Scaffold(topBar = { BackBar("Settings", onBack = nav::back) }) { padding ->
        LazyColumn(
            Modifier.fillMaxSize(),
            contentPadding = PaddingValues(
                start = 16.dp,
                end = 16.dp,
                top = padding.calculateTopPadding() + 8.dp,
                bottom = padding.calculateBottomPadding() + 32.dp,
            ),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item {
                Section("Appearance") {
                    Choices(
                        listOf("system" to "Like the phone", "light" to "Light", "dark" to "Dark"),
                        AppSettings.theme,
                    ) { AppSettings.setTheme(context, it) }
                    Text(
                        "Dark is easier on eyes used to the dark. Pictures are always shown on black.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            item {
                Section("Where stacks are saved") {
                    Text("Pictures in Pictures/NightStack, videos in Movies/NightStack, named after the first photo.")
                    Text(
                        "Deleting a stack here deletes its picture and video from the phone. The photos it was made " +
                            "from are only ever read.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            item {
                Section("Privacy") {
                    Text("Everything stays on this phone. NightStack has no internet access and keeps no account.")
                }
            }
            item {
                Card(onClick = { nav.go(Screen.PhoneTest) }, modifier = Modifier.fillMaxWidth()) {
                    Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text("Phone test", style = MaterialTheme.typography.titleMedium)
                            Text(
                                "Measures what this phone can do for stacking: speed, heat, storage, and what its cameras allow.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Icon(NightIcons.ChevronRight, null)
                    }
                }
            }
            item {
                Section("About") {
                    Text("NightStack $version")
                    Text("Engine $engine", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(
                        "Open source (MIT): github.com/JingbiaoMei/NightStack",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

/** The step 0 phone test, as a screen of its own. */
@Composable
fun PhoneTestScreen(nav: Navigator, vm: TestViewModel) {
    Scaffold(topBar = { BackBar("Phone test", onBack = nav::back) }) { padding ->
        TestScreen(Modifier.padding(padding), vm)
    }
}
