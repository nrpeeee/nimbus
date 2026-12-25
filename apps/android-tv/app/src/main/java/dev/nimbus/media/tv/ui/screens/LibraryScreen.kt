package dev.nimbus.media.tv.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.CollectionView
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.MediaSummary
import dev.nimbus.media.tv.core.RatingView
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.components.ButtonRow
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.MediaRow
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.OptionRow
import dev.nimbus.media.tv.ui.components.TvTextField
import dev.nimbus.media.tv.ui.theme.Neon

@Composable
fun LibraryScreen(core: Core) {
    val nav = LocalNav.current
    val c = Neon.c
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    val lib = rememberLoad(core, "library", setOf(CoreEvent.LibraryChanged)) { core.library() }
    val cols = rememberLoad(core, "collections", setOf(CoreEvent.LibraryChanged)) { core.collectionsList() }
    val ratings = rememberLoad(core, "ratings", setOf(CoreEvent.LibraryChanged)) { core.ratingsList() }
    var tab by rememberSaveable { mutableStateOf("continue") }
    var text by rememberSaveable { mutableStateOf("") }
    var kind by rememberSaveable { mutableStateOf("all") }
    var status by rememberSaveable { mutableStateOf("all") }
    var sort by rememberSaveable { mutableStateOf("recent") }

    when (val s = lib.state) {
        Load.Loading -> LoadingBox(Modifier.fillMaxSize())
        is Load.Err -> MessageBox("Couldn't load your library", s.message) { NeonButton("Try again", lib.reload, primary = true) }
        is Load.Ok -> {
            val v = s.value
            fun matches(m: MediaSummary): Boolean =
                (kind == "all" || m.mediaType == kind) &&
                    (text.isBlank() || m.name.contains(text.trim(), ignoreCase = true))

            val cont = v.continueWatching.filter { matches(it.summary) }
            val saved = v.favorites.filter { matches(it) }.let { list ->
                if (sort == "name") list.sortedBy { it.name.lowercase() } else list
            }
            val hist = v.history.filter {
                matches(it.summary) && (status == "all" || (status == "watched") == it.progress.completed)
            }
            val filtered = text.isNotBlank() || kind != "all" || (tab == "history" && status != "all")
            fun clearFilters() {
                text = ""
                kind = "all"
                status = "all"
            }
            val collectionList: List<CollectionView> = (cols.state as? Load.Ok<List<CollectionView>>)?.value.orEmpty()
            val ratingList: List<RatingView> = (ratings.state as? Load.Ok<List<RatingView>>)?.value.orEmpty()
            val tabs = listOf(
                "continue" to "Continue (${v.continueWatching.size})",
                "favorites" to "Saved (${v.favorites.size})",
                "history" to "History (${v.history.size})",
                "collections" to "Collections (${collectionList.size})",
                "ratings" to "Ratings (${ratingList.size})",
            )

            LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding = PaddingValues(top = 32.dp, bottom = 48.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp),
            ) {
                item("h") { Header("Library", "Stored on this device · Works offline") }
                item("tabs") {
                    ButtonRow(Modifier.padding(horizontal = 48.dp)) {
                        tabs.forEach { (id, label) ->
                            NeonButton(label, { tab = id }, selected = tab == id)
                        }
                    }
                }
                item("filters") {
                    Column(Modifier.padding(horizontal = 48.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        TvTextField(
                            text,
                            { text = it },
                            "Filter by name",
                            Modifier.width(360.dp).onPreviewKeyEvent { event ->
                                if (event.type == KeyEventType.KeyDown && event.key == Key.DirectionDown) {
                                    focusManager.moveFocus(FocusDirection.Down)
                                    true
                                } else false
                            },
                            onSubmit = {
                                keyboard?.hide()
                                focusManager.moveFocus(FocusDirection.Down)
                            },
                        )
                        OptionRow {
                            listOf("all" to "All", "movie" to "Movies", "series" to "Series").forEach { (id, label) ->
                                NeonButton(label, { kind = id }, selected = kind == id)
                            }
                            if (tab == "history") {
                                Spacer(Modifier.width(8.dp))
                                listOf("all" to "Any", "watched" to "Watched", "progress" to "In progress").forEach { (id, label) ->
                                    NeonButton(label, { status = id }, selected = status == id)
                                }
                            }
                            if (tab == "favorites") {
                                Spacer(Modifier.width(8.dp))
                                listOf("recent" to "Newest", "name" to "A–Z").forEach { (id, label) ->
                                    NeonButton(label, { sort = id }, selected = sort == id)
                                }
                            }
                            if (filtered) NeonButton("Clear filters", ::clearFilters)
                        }
                    }
                }
                item("content") {
                    when {
                        tab == "collections" -> {
                            val filteredCols = collectionList.mapNotNull { col ->
                                val matched = col.items.filter { matches(it) }
                                if (matched.isEmpty() && filtered) null else col.copy(items = matched)
                            }
                            if (filteredCols.isEmpty()) {
                                MessageBox("No collections yet", if (filtered) "Nothing matches these filters." else "Collections you create sync across your devices.")
                            } else {
                                Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
                                    filteredCols.forEach { col ->
                                        if (col.items.isNotEmpty()) {
                                            MediaRow("${col.name} (${col.items.size})", col.items, { nav.open(detailsOf(it)) })
                                        } else {
                                            Text("${col.name} (empty)", Modifier.padding(horizontal = 48.dp), color = c.muted, style = MaterialTheme.typography.titleMedium)
                                        }
                                    }
                                }
                            }
                        }
                        tab == "ratings" -> {
                            val filteredRatings = ratingList.filter { matches(it.media) }
                            if (filteredRatings.isEmpty()) {
                                MessageBox("No ratings yet", if (filtered) "Nothing matches these filters." else "Titles you rate show up here.")
                            } else {
                                val grouped = filteredRatings.groupBy { it.stars }.toSortedMap(compareByDescending { it })
                                Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
                                    grouped.forEach { (stars, entries) ->
                                        MediaRow("★".repeat(stars) + " (${entries.size})", entries.map { it.media }, { nav.open(detailsOf(it)) })
                                    }
                                }
                            }
                        }
                        v.favorites.isEmpty() && v.continueWatching.isEmpty() && v.history.isEmpty() && collectionList.isEmpty() && ratingList.isEmpty() ->
                            MessageBox("Your library is empty", "Titles you add and anything you watch show up here.")
                        tab == "continue" && cont.isEmpty() ->
                            MessageBox("Nothing here", if (filtered) "Nothing matches these filters." else "Start something and it will appear here.")
                        tab == "favorites" && saved.isEmpty() ->
                            MessageBox("No saved titles", if (filtered) "Nothing matches these filters." else "Add a title to your library to keep it here.")
                        tab == "history" && hist.isEmpty() ->
                            MessageBox("Nothing here", if (filtered) "Nothing matches these filters." else "Titles you watch show up here.")
                        tab == "continue" -> ContinueRow(cont) { nav.open(detailsOf(it.summary)) }
                        tab == "favorites" -> MediaRow("Saved", saved, { nav.open(detailsOf(it)) })
                        else -> ContinueRow(hist, title = "History") { nav.open(detailsOf(it.summary)) }
                    }
                }
            }
        }
    }
}
