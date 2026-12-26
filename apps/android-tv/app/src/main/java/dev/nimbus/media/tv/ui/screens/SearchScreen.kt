package dev.nimbus.media.tv.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Search
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.SearchGroup
import dev.nimbus.media.tv.core.attempt
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.components.ButtonRow
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.MediaRow
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.SectionTitle
import dev.nimbus.media.tv.ui.components.TvTextField
import dev.nimbus.media.tv.ui.components.typeLabel
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.launch

@Composable
fun SearchScreen(
    core: Core,
    remoteSearch: Pair<Int, String>? = null,
    onRemoteSearchConsumed: (Int) -> Unit = {},
) {
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    var query by rememberSaveable { mutableStateOf("") }
    var result by remember { mutableStateOf<Load<List<SearchGroup>>?>(null) }
    val focus = remember { FocusRequester() }
    // Only the newest search may write its result; older ones can finish out of order.
    var searchGen by remember { mutableIntStateOf(0) }
    var recent by remember { mutableStateOf<List<String>>(emptyList()) }

    fun run(explicitQuery: String = query) {
        val q = explicitQuery.trim()
        if (q.isEmpty()) return
        val gen = ++searchGen
        result = Load.Loading
        scope.launch { attempt { core.addSearch(q) }.onSuccess { recent = it } }
        scope.launch {
            val next = try {
                Load.Ok(core.search(q))
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                Load.Err(e.userMessage())
            }
            if (gen == searchGen) result = next
        }
    }
    LaunchedEffect(Unit) {
        if (remoteSearch == null) runCatching { focus.requestFocus() }
    }
    LaunchedEffect(Unit) { attempt { core.searchHistory() }.onSuccess { recent = it } }
    LaunchedEffect(remoteSearch) {
        val (seq, incoming) = remoteSearch ?: return@LaunchedEffect
        val trimmed = incoming.trim()
        onRemoteSearchConsumed(seq)
        if (trimmed.isNotEmpty()) {
            query = trimmed
            run(trimmed)
        }
    }

    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(top = 32.dp, bottom = 48.dp),
        verticalArrangement = Arrangement.spacedBy(28.dp),
    ) {
        item("h") { Header("Search") }
        item("box") {
            ButtonRow(Modifier.padding(horizontal = 48.dp)) {
                TvTextField(
                    query,
                    {
                        query = it
                        // An empty box brings the recent searches back.
                        if (it.isBlank()) {
                            searchGen++
                            result = null
                        }
                    },
                    "Movies, series, channels…",
                    Modifier.widthIn(max = 560.dp).weight(1f, fill = false).focusRequester(focus),
                    imeAction = ImeAction.Search, onSubmit = ::run, leading = Icons.Filled.Search,
                )
                NeonButton("Search", ::run, primary = true, enabled = query.isNotBlank())
            }
        }
        when (val r = result) {
            null -> {
                if (recent.isNotEmpty()) item("recent") {
                    Column {
                        SectionTitle("Recent searches", Modifier.padding(start = 48.dp))
                        LazyRow(
                            contentPadding = PaddingValues(horizontal = 48.dp, vertical = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            items(recent, key = { it }) { q -> NeonButton(q, { query = q; run() }) }
                            item("clear") {
                                NeonButton("Clear", {
                                    scope.launch {
                                        attempt { core.removeSearch(null) }.onSuccess {
                                            recent = it
                                            runCatching { focus.requestFocus() }
                                        }
                                    }
                                }, icon = Icons.Filled.Delete)
                            }
                        }
                    }
                }
                item("hint") {
                Text(
                    "Searches every installed extension that supports search. Tip: the Google TV app on your phone can type into this box.",
                    Modifier.padding(horizontal = 48.dp), color = Neon.c.muted, style = MaterialTheme.typography.bodyMedium,
                )
                }
            }
            Load.Loading -> item("l") { LoadingBox() }
            is Load.Err -> item("e") { MessageBox("Search failed", r.message) { NeonButton("Try again", ::run, primary = true) } }
            is Load.Ok -> {
                val groups = r.value.filter { it.items.isNotEmpty() || it.error != null }
                val failed = groups.count { it.error != null }
                if (groups.none { it.items.isNotEmpty() }) item("none") {
                    when (failed) {
                        0 -> MessageBox("No results", "Nothing matched “${query.trim()}”.")
                        r.value.size -> MessageBox("Search failed", "None of your extensions could be searched. The reasons are below.") {
                            NeonButton("Try again", ::run, primary = true)
                        }
                        else -> MessageBox("No results", "Nothing matched “${query.trim()}”, but not every catalog could be searched.") {
                            NeonButton("Try again", ::run, primary = true)
                        }
                    }
                }
                val firstItems = groups.indexOfFirst { it.items.isNotEmpty() }
                itemsIndexed(groups, key = { i, g -> "${g.providerId}|${g.catalogName}|${g.mediaType}|$i" }) { index, g ->
                    if (g.items.isNotEmpty()) {
                        MediaRow(
                            g.catalogName, g.items, { nav.open(detailsOf(it)) },
                            trailing = "${typeLabel(g.mediaType)} · ${g.providerName}",
                            initialFocus = index == firstItems,
                        )
                    } else {
                        Column(Modifier.padding(horizontal = 48.dp)) {
                            SectionTitle(g.catalogName, trailing = g.providerName)
                            Text(g.error ?: "", color = Neon.c.danger, style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                }
            }
        }
    }
}
