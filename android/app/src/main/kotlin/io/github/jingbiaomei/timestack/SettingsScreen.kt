package io.github.jingbiaomei.timestack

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
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.compose.material3.TextButton
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource

/** About the app, where it saves, and the tools for testing a phone. */
@Composable
fun SettingsScreen(nav: Navigator) {
    val context = LocalContext.current
    val version = remember {
        runCatching { context.packageManager.getPackageInfo(context.packageName, 0).versionName }.getOrNull() ?: "?"
    }
    val engine = remember { runCatching { Native.version() }.getOrDefault("?") }
    Scaffold(topBar = { BackBar(stringResource(R.string.settings), onBack = nav::back) }) { padding ->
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
                Section(stringResource(R.string.appearance)) {
                    Choices(
                        listOf(
                            "system" to stringResource(R.string.theme_system),
                            "light" to stringResource(R.string.theme_light),
                            "dark" to stringResource(R.string.theme_dark),
                        ),
                        AppSettings.theme,
                    ) { AppSettings.setTheme(context, it) }
                    Text(
                        stringResource(R.string.theme_text),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            item { LanguageSection() }
            item {
                Section(stringResource(R.string.where_saved)) {
                    Text(stringResource(R.string.where_saved_text))
                    Text(
                        stringResource(R.string.deleting_text),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            item {
                Section(stringResource(R.string.privacy)) {
                    Text(stringResource(R.string.privacy_text))
                }
            }
            item {
                Card(onClick = { nav.go(Screen.PhoneTest) }, modifier = Modifier.fillMaxWidth()) {
                    Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(stringResource(R.string.phone_test), style = MaterialTheme.typography.titleMedium)
                            Text(
                                stringResource(R.string.phone_test_text),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Icon(AppIcons.ChevronRight, null)
                    }
                }
            }
            item {
                Section(stringResource(R.string.about)) {
                    Text(stringResource(R.string.about_version, version))
                    Text(stringResource(R.string.about_engine, engine), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(
                        stringResource(R.string.about_source),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    TextButton(onClick = { nav.go(Screen.Licenses) }, contentPadding = PaddingValues(0.dp)) {
                        Text(stringResource(R.string.licenses))
                    }
                }
            }
        }
    }
}

/**
 * The app's language: the phone's unless another is chosen for Timestack in Android's own settings
 * (Android 13 and later), which this opens.
 */
@Composable
private fun LanguageSection() {
    val context = LocalContext.current
    val current = LocalConfiguration.current.locales[0]
    Section(stringResource(R.string.language)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(current.getDisplayName(current).replaceFirstChar { it.titlecase(current) }, modifier = Modifier.weight(1f))
            if (Build.VERSION.SDK_INT >= 33) {
                TextButton(onClick = {
                    quietly {
                        context.startActivity(
                            Intent(Settings.ACTION_APP_LOCALE_SETTINGS, Uri.fromParts("package", context.packageName, null)),
                        )
                    }
                }) { Text(stringResource(R.string.language_change)) }
            }
        }
        Text(
            stringResource(R.string.language_text),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/** The step 0 phone test, as a screen of its own. It stays in English. */
@Composable
fun PhoneTestScreen(nav: Navigator, vm: TestViewModel) {
    Scaffold(topBar = { BackBar(stringResource(R.string.phone_test), onBack = nav::back) }) { padding ->
        TestScreen(Modifier.padding(padding), vm)
    }
}
