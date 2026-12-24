package io.github.jingbiaomei.timestack

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The licences of the app and of the libraries inside it: assets/licenses.txt, from scripts/licenses.py. */
@Composable
fun LicensesScreen(nav: Navigator) {
    val assets = LocalContext.current.assets
    val paragraphs by produceState(emptyList<String>()) {
        value = withContext(Dispatchers.IO) {
            assets.open("licenses.txt").bufferedReader().use { it.readText() }.split("\n\n").map(::unwrap).filter { it.isNotBlank() }
        }
    }
    Scaffold(topBar = { BackBar(stringResource(R.string.licenses), onBack = nav::back) }) { padding ->
        SelectionContainer {
            LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding = PaddingValues(
                    start = 16.dp,
                    end = 16.dp,
                    top = padding.calculateTopPadding() + 8.dp,
                    bottom = padding.calculateBottomPadding() + 32.dp,
                ),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                items(paragraphs) { text ->
                    if (text.startsWith(HEADING)) {
                        Text(text.removePrefix(HEADING), style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 16.dp))
                    } else {
                        Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
    }
}

private const val HEADING = "# "

/**
 * Joins the lines of a [paragraph] wrapped for a wide page, to wrap again at the phone's width. An
 * indented line, a list item or a copyright line still starts a line of its own.
 */
private fun unwrap(paragraph: String): String = buildString {
    paragraph.trim('\n').lines().forEachIndexed { i, line ->
        if (i > 0) append(if (OWN_LINE.containsMatchIn(line)) '\n' else ' ')
        append(line.trim())
    }
}

private val OWN_LINE = Regex("""^(\s*([-*]|\(?\w{1,2}[.)])\s|\s*Copyright|\s{4,})""")
