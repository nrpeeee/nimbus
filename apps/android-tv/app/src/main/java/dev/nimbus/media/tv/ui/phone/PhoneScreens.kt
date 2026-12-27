package dev.nimbus.media.tv.ui.phone

import dev.nimbus.media.tv.core.attempt
import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.AppException
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CrashReport
import dev.nimbus.media.tv.core.DiagnosticReport
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.DetailsView
import dev.nimbus.media.tv.core.MediaSummary
import dev.nimbus.media.tv.core.PlayableRef
import dev.nimbus.media.tv.core.ProviderPreview
import dev.nimbus.media.tv.core.RankedStream
import dev.nimbus.media.tv.core.Settings
import dev.nimbus.media.tv.core.Video
import dev.nimbus.media.tv.player.Players
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.PlayStart
import dev.nimbus.media.tv.ui.Screen
import dev.nimbus.media.tv.ui.components.Art
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.components.episodeLabel
import dev.nimbus.media.tv.ui.components.episodeToPlay
import dev.nimbus.media.tv.ui.components.formatSize
import dev.nimbus.media.tv.ui.screens.AUDIO_FORMATS
import dev.nimbus.media.tv.ui.screens.AUDIO_PASSTHROUGH
import dev.nimbus.media.tv.ui.screens.Load
import dev.nimbus.media.tv.ui.screens.ProfilesPanel
import dev.nimbus.media.tv.ui.screens.SyncPanel
import dev.nimbus.media.tv.ui.screens.TrustPill
import dev.nimbus.media.tv.ui.screens.healthText
import dev.nimbus.media.tv.ui.screens.rememberLoad
import dev.nimbus.media.tv.ui.screens.trustHelp
import dev.nimbus.media.tv.ui.screens.userMessage
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

@Composable
private fun PhoneConnectCard(core: Core) {
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    val loaded = rememberLoad(core, "phone-connect", setOf(CoreEvent.ConnectChanged)) { core.connectStatus() }
    val status = (loaded.state as? Load.Ok)?.value ?: return
    var activeRemote by remember { mutableStateOf<dev.nimbus.media.tv.core.RemotePlaybackStatus?>(null) }

    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(Neon.c.surface).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Column(Modifier.weight(1f)) {
                Text("Cross-device handoff & remote", color = Neon.c.text, style = MaterialTheme.typography.titleSmall)
                Text(if (status.enabled) "Active on LAN & sync presence" else "Off (opt-in)", color = Neon.c.muted, style = MaterialTheme.typography.bodySmall)
            }
            PButton(if (status.enabled) "Turn off" else "Turn on", {
                scope.launch {
                    attempt { core.connectSetEnabled(!status.enabled) }
                        .onSuccess { loaded.reload() }
                        .onFailure { nav.toast(it.userMessage(), true) }
                }
            }, primary = !status.enabled)
        }
        status.remoteControl?.let { rc ->
            PButton("Open remote (${rc.deviceName})", { activeRemote = rc }, Modifier.fillMaxWidth(), primary = true)
        }
        if (status.pairedDevices.isNotEmpty()) {
            status.pairedDevices.forEach { d ->
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(d.deviceName, color = Neon.c.text2, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                    PButton("Remote", {
                        activeRemote = dev.nimbus.media.tv.core.RemotePlaybackStatus(deviceId = d.deviceId, deviceName = d.deviceName)
                    })
                }
            }
        }
    }
    activeRemote?.let { rs ->
        CompanionRemoteSheet(
            core = core,
            initialStatus = rs,
            onDismiss = { activeRemote = null },
            onError = { nav.toast(it, true) },
        )
    }
}

@Composable
fun PhoneHome(core: Core) {
    val nav = LocalNav.current
    val d = rememberLoad(core, "home", setOf(CoreEvent.LibraryChanged, CoreEvent.HomeChanged, CoreEvent.ProvidersChanged, CoreEvent.SettingsChanged)) { core.home() }
    when (val s = d.state) {
        Load.Loading -> LoadingBox(Modifier.fillMaxSize())
        is Load.Err -> MessageBox("Couldn't load Home", s.message) { PButton("Try again", d.reload, primary = true) }
        is Load.Ok -> {
            val v = s.value
            val rows = v.rows.filter { !it.hidden }
            if (rows.isEmpty() && v.continueWatching.isEmpty()) {
                MessageBox("Nothing to watch yet", "Install an extension to fill Home with catalogs.") {
                    PButton("Open Extensions", { nav.top(Screen.Top.Addons) }, primary = true)
                }
            } else {
                val hero = remember(v.rows) { rows.firstOrNull { it.items.isNotEmpty() }?.items?.firstOrNull() }
                LazyColumn(contentPadding = PaddingValues(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
                    if (hero != null) item("hero") {
                        PhoneHero(
                            core, hero,
                            onOpen = { nav.openItem(hero) },
                            onPlay = { ref, title -> nav.open(Screen.Sources(ref, title, false)) },
                        )
                    }
                    if (v.continueWatching.isNotEmpty()) item {
                        PRow("Continue watching", v.continueWatching.map { it.summary }, { nav.openItem(it) }) { m ->
                            v.continueWatching.firstOrNull { it.summary.id == m.id }?.progress?.fraction
                        }
                    }
                    items(rows, key = { it.key }) { r ->
                        PRow(r.title, r.items, { nav.openItem(it) }, onSeeAll = { nav.open(Screen.Catalog(r.providerId, r.catalogId, r.mediaType)) })
                    }
                }
            }
        }
    }
}

/**
 * The featured banner from the desktop Home page: backdrop, title, meta, description and Play/Details.
 * Details are fetched only for this one title; if that fails the card still renders from the catalog row.
 */
@Composable
private fun PhoneHero(core: Core, item: MediaSummary, onOpen: () -> Unit, onPlay: (PlayableRef, String) -> Unit) {
    val c = Neon.c
    var view by remember(item.id) { mutableStateOf<DetailsView?>(null) }
    LaunchedEffect(item.mediaType, item.id) {
        view = attempt { core.details(item.mediaType, item.id, item.providerId.ifBlank { null }) }.getOrNull()
    }
    val d = view?.details
    val bg = d?.background ?: item.poster
    // The one to watch next, or the first real episode, not a Season 0 special that an add-on happens to list first.
    val nextEpisode = d?.takeIf { it.mediaType != "movie" }?.let { episodeToPlay(it.videos, view?.resume) }
    Box(Modifier.fillMaxWidth().height(300.dp)) {
        // No alt text: the placeholder would print the title behind the real one.
        Art(bg, "", Modifier.fillMaxSize(), ContentScale.Crop)
        Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0f to Color.Transparent, .5f to c.bg.copy(alpha = .6f), 1f to c.bg)))
        Box(Modifier.fillMaxSize().background(Brush.horizontalGradient(0f to c.bg.copy(alpha = .7f), .75f to Color.Transparent)))
        Column(
            Modifier.align(Alignment.BottomStart).padding(horizontal = 16.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text("FEATURED", color = c.accent, style = MaterialTheme.typography.labelSmall)
            Text(item.name, color = c.text, style = MaterialTheme.typography.headlineMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
            val meta = listOfNotNull(item.releaseInfo, d?.runtime, item.rating?.let { "★ %.1f".format(it) }, item.genres.take(3).joinToString(", ").ifBlank { null })
            if (meta.isNotEmpty()) {
                Text(meta.joinToString("  ·  "), color = c.text2, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            (d?.description ?: item.description)?.takeIf { it.isNotBlank() }?.let {
                Text(it, color = c.text2, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.padding(top = 6.dp)) {
                PButton("Play", {
                    // A series needs an episode id; until details arrive, send the viewer to the title instead
                    // of opening a source list that can't resolve anything.
                    if (item.mediaType != "movie" && nextEpisode == null) onOpen()
                    else onPlay(PlayableRef(item.mediaType, item.id, nextEpisode?.id), item.name)
                }, primary = true)
                PButton("Details", onOpen)
            }
        }
    }
}

@Composable
fun PhoneSearch(core: Core) {
    val nav = LocalNav.current
    val c = Neon.c
    var text by rememberSaveable { mutableStateOf("") }
    var submitted by rememberSaveable { mutableStateOf("") }
    val scope = rememberCoroutineScope()
    var recent by remember { mutableStateOf<List<String>>(emptyList()) }
    LaunchedEffect(Unit) { attempt { core.searchHistory() }.onSuccess { recent = it } }
    fun submit(q: String) {
        text = q
        submitted = q.trim()
        if (submitted.isNotBlank()) scope.launch { attempt { core.addSearch(submitted) }.onSuccess { recent = it } }
    }
    fun forget(q: String?) { scope.launch { attempt { core.removeSearch(q) }.onSuccess { recent = it } } }
    val r = rememberLoad(core, "search:$submitted") { if (submitted.isBlank()) emptyList() else core.search(submitted) }
    Column(Modifier.fillMaxSize()) {
        PTitle("Search", Modifier.padding(top = 12.dp))
        BasicTextField(
            value = text,
            onValueChange = {
                text = it
                if (it.isBlank()) submitted = "" // an empty box brings the recent searches back
            },
            singleLine = true,
            textStyle = MaterialTheme.typography.bodyLarge.copy(color = c.text),
            cursorBrush = SolidColor(c.accent),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { submit(text) }),
            modifier = Modifier.fillMaxWidth().padding(16.dp).clip(RoundedCornerShape(12.dp)).background(c.surface2).padding(horizontal = 16.dp, vertical = 14.dp),
            decorationBox = { inner ->
                if (text.isEmpty()) Text("Movies, series, channels…", color = c.muted, style = MaterialTheme.typography.bodyLarge)
                inner()
            },
        )
        if (submitted.isBlank()) {
            if (recent.isNotEmpty()) LazyColumn(contentPadding = PaddingValues(bottom = 16.dp)) {
                item {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("Recent searches", color = c.text, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                        PButton("Clear all", { forget(null) })
                    }
                }
                items(recent, key = { it }) { q ->
                    Row(
                        Modifier.fillMaxWidth().clickable { submit(q) }.padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(q, color = c.text2, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        PButton("✕", { forget(q) }, description = "Forget $q")
                    }
                }
            }
            return@Column
        }
        when (val s = r.state) {
            Load.Loading -> LoadingBox(Modifier.fillMaxSize())
            is Load.Err -> MessageBox("Search failed", s.message) { PButton("Try again", r.reload, primary = true) }
            is Load.Ok -> {
                val groups = s.value.filter { it.items.isNotEmpty() }
                if (submitted.isNotBlank() && groups.isEmpty()) {
                    MessageBox("No results", "Nothing matched “$submitted”.")
                } else {
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(18.dp), contentPadding = PaddingValues(bottom = 16.dp)) {
                        // Two catalogs of one add-on can share a name, so the position is part of the key.
                        itemsIndexed(groups, key = { i, g -> "$i|" + g.providerId + g.catalogName + g.mediaType }) { _, g ->
                            PRow("${g.catalogName} · ${g.providerName}", g.items, { nav.openItem(it) })
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun PhoneLibrary(core: Core) {
    val nav = LocalNav.current
    val d = rememberLoad(core, "library", setOf(CoreEvent.LibraryChanged)) { core.library() }
    val cols = rememberLoad(core, "collections", setOf(CoreEvent.LibraryChanged)) { core.collectionsList() }
    val ratings = rememberLoad(core, "ratings", setOf(CoreEvent.LibraryChanged)) { core.ratingsList() }
    val collectionList = (cols.state as? Load.Ok)?.value.orEmpty()
    val ratingList = (ratings.state as? Load.Ok)?.value.orEmpty()
    when (val s = d.state) {
        Load.Loading -> LoadingBox(Modifier.fillMaxSize())
        is Load.Err -> MessageBox("Couldn't load your library", s.message) { PButton("Try again", d.reload, primary = true) }
        is Load.Ok -> {
            val v = s.value
            if (v.favorites.isEmpty() && v.continueWatching.isEmpty() && v.history.isEmpty() && collectionList.isEmpty() && ratingList.isEmpty()) {
                MessageBox("Your library is empty", "Favorites, collections, ratings and anything you watch show up here.")
            } else {
                LazyColumn(contentPadding = PaddingValues(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
                    item { PTitle("Library") }
                    item { PRow("Favorites", v.favorites, { nav.openItem(it) }) }
                    item {
                        PRow("Continue watching", v.continueWatching.map { it.summary }, { nav.openItem(it) }) { m ->
                            v.continueWatching.firstOrNull { it.summary.id == m.id }?.progress?.fraction
                        }
                    }
                    item { PRow("History", v.history.map { it.summary }, { nav.openItem(it) }) }
                    collectionList.filter { it.items.isNotEmpty() }.forEach { col ->
                        item("col-${col.id}") { PRow(col.name, col.items, { nav.openItem(it) }) }
                    }
                    if (ratingList.isNotEmpty()) {
                        item("ratings") { PRow("Rated", ratingList.map { it.media }, { nav.openItem(it) }) }
                    }
                }
            }
        }
    }
}

@Composable
fun PhoneDetails(core: Core, screen: Screen.Details) {
    val d = rememberLoad(core, screen, setOf(CoreEvent.LibraryChanged)) { core.details(screen.mediaType, screen.id, screen.providerHint) }
    when (val s = d.state) {
        Load.Loading -> LoadingBox(Modifier.fillMaxSize())
        is Load.Err -> MessageBox("Couldn't load this title", s.message) { PButton("Try again", d.reload, primary = true) }
        is Load.Ok -> PhoneDetailsContent(core, s.value)
    }
}

@Composable
private fun PhoneDetailsContent(core: Core, view: DetailsView) {
    val nav = LocalNav.current
    val c = Neon.c
    val scope = rememberCoroutineScope()
    val m = view.details
    val episodic = m.videos.isNotEmpty() && m.mediaType != "movie"
    val seasons = remember(m.videos) { m.videos.mapNotNull { it.season }.distinct().sorted() }
    val resume = view.resume
    var season by rememberSaveable(m.id) {
        val fromResume = resume?.videoId?.let { id -> m.videos.firstOrNull { it.id == id }?.season }
        mutableStateOf(fromResume ?: seasons.firstOrNull { it > 0 } ?: seasons.firstOrNull())
    }
    var favorite by remember(view) { mutableStateOf(view.favorite) }
    val progressByVideo = remember(view.progress) { view.progress.associateBy { it.key.videoId } }

    fun open(video: Video?, fromStart: Boolean = false) {
        val title = if (video != null) listOfNotNull(m.name, episodeLabel(video.season, video.episode)).joinToString(" · ") else m.name
        nav.open(Screen.Sources(PlayableRef(m.mediaType, m.id, video?.id), title, fromStart))
    }
    val nextEpisode = remember(m.videos, resume) { episodeToPlay(m.videos, resume) }

    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item("hero") {
            Box(Modifier.fillMaxWidth().height(230.dp)) {
                Art(m.background ?: m.poster, m.name, Modifier.fillMaxSize(), ContentScale.Crop)
                Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0.4f to Color.Transparent, 1f to c.bg)))
                Box(
                    Modifier.padding(12.dp).clip(RoundedCornerShape(50)).background(c.bg.copy(alpha = .6f)).clickable { nav.back() }
                        .padding(horizontal = 14.dp, vertical = 8.dp),
                ) { Text("‹ Back", color = c.text, style = MaterialTheme.typography.labelLarge, modifier = Modifier.semantics { contentDescription = "Back" }) }
            }
        }
        item("info") {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(m.name, style = MaterialTheme.typography.headlineMedium, color = c.text, maxLines = 3, overflow = TextOverflow.Ellipsis)
                val meta = listOfNotNull(m.releaseInfo, m.runtime, m.rating?.let { "★ %.1f".format(it) }, m.genres.take(3).joinToString(", ").ifBlank { null })
                if (meta.isNotEmpty()) Text(meta.joinToString("  ·  "), style = MaterialTheme.typography.bodyMedium, color = c.text2)
                if (view.offline) Text("Offline copy", color = c.warn, style = MaterialTheme.typography.labelMedium)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (resume != null && resume.positionMs > 0) {
                        val video = resume.videoId?.let { id -> m.videos.firstOrNull { it.id == id } }
                        PButton("Resume · ${resume.label}", { open(video) }, primary = true)
                        PButton("Start over", { open(video, fromStart = true) })
                    } else if (episodic) {
                        PButton(("Play " + (nextEpisode?.let { episodeLabel(it.season, it.episode) } ?: "")).trim(), { open(nextEpisode) }, primary = true)
                    } else {
                        PButton("Play", { open(null) }, primary = true)
                    }
                    PButton(if (favorite) "♥ Saved" else "♡ Save", description = if (favorite) "Remove from library" else "Save to library", onClick = {
                        val next = !favorite
                        favorite = next
                        scope.launch { attempt { core.setFavorite(m.mediaType, m.id, next) }.onFailure { favorite = !next; nav.toast(it.userMessage(), true) } }
                    })
                }
                m.description?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = c.text2, maxLines = 6, overflow = TextOverflow.Ellipsis) }
                if (m.cast.isNotEmpty()) Text("Cast: " + m.cast.take(5).joinToString(", "), style = MaterialTheme.typography.bodySmall, color = c.muted)
            }
        }
        if (episodic) {
            if (seasons.size > 1) item("seasons") {
                LazyRow(Modifier.padding(top = 16.dp), contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(seasons) { sn -> PChip(if (sn == 0) "Specials" else "Season $sn", sn == season) { season = sn } }
                }
            }
            val eps = m.videos.filter { it.season == season || seasons.isEmpty() }.distinctBy { it.id }.sortedBy { it.episode ?: Int.MAX_VALUE }
            items(eps, key = { it.id }) { v ->
                val p = progressByVideo[v.id]
                Row(
                    Modifier.fillMaxWidth().clickable { open(v) }.padding(horizontal = 16.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.width(128.dp).height(72.dp).clip(RoundedCornerShape(8.dp))) {
                        Art(v.thumbnail ?: m.poster, v.title, Modifier.fillMaxSize())
                        if (p != null && p.fraction > 0f) Box(Modifier.align(Alignment.BottomStart).fillMaxWidth(p.fraction).height(4.dp).background(c.accent))
                    }
                    Column(Modifier.weight(1f)) {
                        Text(listOfNotNull(episodeLabel(v.season, v.episode), v.title).joinToString(" · "), color = c.text, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        v.released?.take(10)?.let { Text(it, color = c.muted, style = MaterialTheme.typography.bodySmall) }
                        if (p?.completed == true) Text("Watched", color = c.ok, style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
        }
    }
}

@Composable
fun PhoneSources(core: Core, screen: Screen.Sources, appScope: CoroutineScope) {
    val nav = LocalNav.current
    val c = Neon.c
    val data = rememberLoad(core, screen) { core.streams(screen.target) to core.settings().quickPlay }
    val starter = remember(screen) { PlayStart(appScope) { core.stop() } }
    val starting = starter.pending
    // Back while a source is still loading: it must not start playing behind another screen.
    DisposableEffect(starter) { onDispose { starter.leave() } }
    var autoPlayed by remember(screen) { mutableStateOf(false) }

    val context = LocalContext.current
    fun copyLink(url: String) {
        val clipboard = context.getSystemService(android.content.ClipboardManager::class.java)
        clipboard?.setPrimaryClip(android.content.ClipData.newPlainText("Link", url))
        nav.toast("Link copied")
    }

    fun start(s: RankedStream) {
        starter.start(
            s.id,
            play = {
                core.play(s.id, screen.fromStart)
                true
            },
            onStarted = { nav.replaceWithPlayer() },
            onError = { nav.toast(it.userMessage(), true) },
        )
    }

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(16.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            PButton("‹", { nav.back() }, description = "Back")
            Column {
                Text("Choose a source", style = MaterialTheme.typography.titleLarge, color = c.text)
                Text(screen.title, style = MaterialTheme.typography.bodyMedium, color = c.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        when (val s = data.state) {
            Load.Loading -> LoadingBox(Modifier.fillMaxSize())
            is Load.Err -> MessageBox("Couldn't get sources", s.message) { PButton("Try again", data.reload, primary = true) }
            is Load.Ok -> {
                val (view, quickPlay) = s.value
                val firstPlayable = view.streams.firstOrNull { it.playable }
                LaunchedEffect(view) {
                    if (quickPlay && screen.allowQuickPlay && !autoPlayed && firstPlayable != null) {
                        autoPlayed = true
                        start(firstPlayable)
                    }
                }
                if (view.streams.isEmpty()) {
                    MessageBox("No sources found", view.failures.joinToString("\n") { "${it.providerName}: ${it.message}" }.ifBlank { "None of your extensions had a stream for this." })
                } else LazyColumn(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(view.streams.distinctBy { it.id }, key = { it.id }) { r ->
                        val q = r.quality
                        val name = (r.stream.name ?: r.stream.providerName).split('\n').map { it.trim() }.filter { it.isNotEmpty() }.joinToString(" · ")
                        val tags = listOfNotNull(
                            when (q.cacheStatus) {
                                "cached" -> "Instant"
                                "uncached" -> "Uncached"
                                else -> null
                            },
                            if (r.stream.source.kind == "torrent") "Torrent" else null,
                            q.seeders?.takeIf { r.stream.source.kind == "torrent" || q.cacheStatus != "cached" }?.let { "$it seeders" },
                            q.resolution, if (q.dolbyVision) "Dolby Vision" else if (q.hdr) "HDR" else null, q.codec,
                            formatSize(q.sizeBytes ?: r.stream.sizeBytes), r.stream.providerName,
                        )
                        val desc = (r.stream.description ?: r.stream.filename ?: "").replace('\n', ' ').trim()
                        // A page for the browser, not something to play: all that can be done here is copy its link.
                        val externalUrl = r.stream.source.url.takeIf { r.stream.source.kind == "external" }
                        Column(
                            Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp))
                                .background(if (starting == r.id) c.accent.copy(alpha = .2f) else c.surface)
                                .clickable(enabled = (r.playable || externalUrl != null) && starting == null) {
                                    if (r.playable) start(r) else externalUrl?.let { copyLink(it) }
                                }.padding(14.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Text(name, color = if (r.playable) c.text else c.faint, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text(tags.joinToString("  ·  "), color = c.accent, style = MaterialTheme.typography.labelMedium, maxLines = 2)
                            if (desc.isNotBlank()) Text(desc, color = c.muted, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            if (r.stream.source.kind == "torrent" && r.playable) {
                                Text("Downloaded peer to peer; other peers can see your IP address", color = c.warn, style = MaterialTheme.typography.bodySmall)
                            }
                            if (!r.playable) Text(r.unsupportedReason ?: "Can't be played", color = c.warn, style = MaterialTheme.typography.bodySmall)
                            if (externalUrl != null && !r.playable) Text("Tap to copy the link", color = c.muted, style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun PhoneAddons(core: Core) {
    val nav = LocalNav.current
    val c = Neon.c
    val scope = rememberCoroutineScope()
    val list = rememberLoad(core, "providers", setOf(CoreEvent.ProvidersChanged)) { core.providers() }
    var url by rememberSaveable { mutableStateOf("") }
    var preview by remember { mutableStateOf<ProviderPreview?>(null) }
    var needsApproval by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    fun lookUp() {
        val u = url.trim()
        if (u.isEmpty() || busy) return
        busy = true
        needsApproval = null
        scope.launch {
            try {
                preview = core.preview(u)
            } catch (e: AppException) {
                if (e.host != null && e.code == "localNeedsApproval") needsApproval = e.host else nav.toast(e.message, true)
            } catch (e: Exception) {
                nav.toast(e.userMessage(), true)
            } finally {
                busy = false
            }
        }
    }

    LazyColumn(contentPadding = PaddingValues(bottom = 16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item { PTitle("Extensions", Modifier.padding(top = 12.dp)) }
        item {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                BasicTextField(
                    value = url,
                    onValueChange = {
                        // What was looked up belongs to the old address.
                        if (it != url) {
                            url = it
                            preview = null
                            needsApproval = null
                        }
                    },
                    singleLine = true,
                    textStyle = MaterialTheme.typography.bodyMedium.copy(color = c.text),
                    cursorBrush = SolidColor(c.accent),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Go),
                    keyboardActions = KeyboardActions(onGo = { lookUp() }),
                    modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(c.surface2).padding(horizontal = 16.dp, vertical = 14.dp),
                    decorationBox = { inner ->
                        if (url.isEmpty()) Text("Extension address (manifest URL)", color = c.muted, style = MaterialTheme.typography.bodyMedium)
                        inner()
                    },
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    PButton(if (busy) "Looking…" else "Look up", { lookUp() }, primary = true, enabled = !busy && url.isNotBlank())
                    PButton("Backup & restore", { nav.open(Screen.AddonBackup) })
                }
                needsApproval?.let { host ->
                    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(c.surface).padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("$host is an address on your own network. Allow Nimbus to reach it?", color = c.text2, style = MaterialTheme.typography.bodyMedium)
                        PButton("Allow $host", { scope.launch { attempt { core.approveHost(host) }.onSuccess { needsApproval = null; lookUp() }.onFailure { nav.toast(it.userMessage(), true) } } }, primary = true)
                    }
                }
                preview?.let { p ->
                    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(c.surface).padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(p.manifest.name + "  ·  " + p.manifest.version, color = c.text, style = MaterialTheme.typography.titleSmall)
                        p.manifest.description?.let { Text(it, color = c.muted, style = MaterialTheme.typography.bodySmall, maxLines = 4) }
                        Text("Provides: " + p.manifest.types.joinToString(", ").ifBlank { "sources" }, color = c.text2, style = MaterialTheme.typography.bodySmall)
                        TrustPill(p.trust)
                        Text(trustHelp(p.trust), color = c.muted, style = MaterialTheme.typography.bodySmall)
                        if (p.alreadyInstalled) Text("Already installed", color = c.ok, style = MaterialTheme.typography.labelMedium)
                        else PButton("Install", {
                            scope.launch {
                                attempt { core.install(p.manifestUrl) }
                                    .onSuccess { preview = null; url = ""; nav.toast("Installed ${p.manifest.name}") }
                                    .onFailure { nav.toast(it.userMessage(), true) }
                            }
                        }, primary = true)
                    }
                }
            }
        }
        when (val s = list.state) {
            Load.Loading -> item { LoadingBox(Modifier.fillMaxWidth().height(120.dp)) }
            is Load.Err -> item { Text(s.message, color = c.danger, modifier = Modifier.padding(16.dp)) }
            is Load.Ok -> items(s.value, key = { it.manifest.id }) { p ->
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).clip(RoundedCornerShape(12.dp)).background(c.surface).padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(p.manifest.name, color = if (p.enabled) c.text else c.faint, style = MaterialTheme.typography.titleSmall)
                    p.manifest.description?.let { Text(it, color = c.muted, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis) }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        TrustPill(p.trust)
                        if (p.problem == null) Text(healthText(p.health), color = if (p.health.failures > 0) c.warn else c.muted, style = MaterialTheme.typography.bodySmall)
                    }
                    p.problem?.let { Text(it.explanation, color = c.warn, style = MaterialTheme.typography.bodySmall) }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        val blocked = p.problem?.hostToAllow
                        if (blocked != null) {
                            PButton("Allow $blocked", {
                                scope.launch {
                                    attempt { core.approveHost(blocked) }.onFailure { nav.toast(it.userMessage(), true) }
                                    list.reload()
                                }
                            }, primary = true)
                        }
                        PButton(if (p.enabled) "On" else "Off", description = if (p.enabled) "Turn ${p.manifest.name} off" else "Turn ${p.manifest.name} on", onClick = { scope.launch { attempt { core.setEnabled(p.manifest.id, !p.enabled) } } }, primary = p.enabled)
                        PButton("↑", { scope.launch { attempt { core.move(p.manifest.id, true) } } }, description = "Move ${p.manifest.name} up")
                        PButton("↓", { scope.launch { attempt { core.move(p.manifest.id, false) } } }, description = "Move ${p.manifest.name} down")
                        if (blocked == null) PButton(if (p.problem != null) "Try again" else "Refresh", {
                            scope.launch {
                                attempt { core.refreshProvider(p.manifest.id) }
                                    .onSuccess { nav.toast("${p.manifest.name} is up to date") }
                                    .onFailure { nav.toast(it.userMessage(), true) }
                                list.reload()
                            }
                        })
                        PButton("Remove", { scope.launch { attempt { core.remove(p.manifest.id) }.onFailure { nav.toast(it.userMessage(), true) } } })
                    }
                }
            }
        }
    }
}

@Composable
private fun PSetting(title: String, help: String? = null, controls: @Composable () -> Unit) {
    val c = Neon.c
    Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(title, color = c.text, style = MaterialTheme.typography.titleSmall)
        if (help != null) Text(help, color = c.muted, style = MaterialTheme.typography.bodySmall)
        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) { item { Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) { controls() } } }
    }
}

@Composable
private fun <T> PChoices(options: List<Pair<T, String>>, current: T, onPick: (T) -> Unit) {
    options.forEach { (v, l) -> PChip(l, v == current) { onPick(v) } }
}

@Composable
private fun PToggle(on: Boolean, onChange: (Boolean) -> Unit) {
    PChip("On", on) { onChange(true) }
    PChip("Off", !on) { onChange(false) }
}

@Composable
fun PhoneSettings(core: Core, onChanged: (Settings) -> Unit) {
    val nav = LocalNav.current
    val c = Neon.c
    val scope = rememberCoroutineScope()
    val loaded = rememberLoad(core, "phone-settings", setOf(CoreEvent.SettingsChanged)) { core.settings() to core.status() }
    var settings by remember { mutableStateOf<Settings?>(null) }
    LaunchedEffect(loaded.state) { (loaded.state as? Load.Ok)?.value?.let { settings = it.first } }
    fun save(next: Settings) {
        val prev = settings
        settings = next
        scope.launch {
            attempt { core.saveSettings(next) }.onSuccess { onChanged(next) }.onFailure { settings = prev; nav.toast(it.userMessage(), true) }
        }
    }
    val st = loaded.state
    val s = settings
    if (st is Load.Err) return MessageBox("Couldn't load settings", st.message)
    if (s == null) return LoadingBox(Modifier.fillMaxSize())
    val status = (st as? Load.Ok)?.value?.second
    val context = LocalContext.current
    var report by remember { mutableStateOf<DiagnosticReport?>(null) }
    var crashes by remember { mutableStateOf<List<CrashReport>?>(null) }
    var busy by remember { mutableStateOf(false) }
    fun share(text: String) {
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
        runCatching { context.startActivity(Intent.createChooser(send, "Share diagnostic report")) }
    }

    LazyColumn(contentPadding = PaddingValues(bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
        item { PTitle("Settings", Modifier.padding(top = 12.dp)) }
        item {
            PSetting("Preferred quality", "Sources at this resolution are ranked first.") {
                PChoices(listOf<Pair<String?, String>>(null to "Any", "2160p" to "4K", "1080p" to "1080p", "720p" to "720p"), s.preferredResolution) { save(s.copy(preferredResolution = it)) }
            }
        }
        item { PSetting("Autoplay next episode") { PToggle(s.autoplayNext) { save(s.copy(autoplayNext = it)) } } }
        item { PSetting("Quick play", "Skip the source list and play the best-ranked source.") { PToggle(s.quickPlay) { save(s.copy(quickPlay = it)) } } }
        item { PSetting("Auto-switch source", "Try the next best source if one stalls or fails.") { PToggle(s.autoSwitchSource) { save(s.copy(autoSwitchSource = it)) } } }
        item {
            PSetting("Preferred codec") {
                PChoices(listOf<Pair<String?, String>>(null to "Any", "av1" to "AV1", "hevc" to "HEVC", "h264" to "H.264"), s.preferredCodec) { save(s.copy(preferredCodec = it)) }
            }
        }
        item { PSetting("HDR") { PChoices(listOf("any" to "Any", "hdr" to "HDR", "sdr" to "SDR"), s.hdrPreference) { save(s.copy(hdrPreference = it)) } } }
        item { PSetting("Audio format", "Sources with this sound are ranked first.") { PChoices(AUDIO_FORMATS, s.audioFormat) { save(s.copy(audioFormat = it)) } } }
        item {
            PSetting("HDMI Audio Passthrough", "Pass compressed surround bitstreams directly to an HDMI receiver.") {
                PChoices(AUDIO_PASSTHROUGH, s.audioPassthrough) { save(s.copy(audioPassthrough = it)) }
            }
        }
        item {
            PSetting("Match content frame rate", "Switch display refresh rate to match the video during playback.") {
                PToggle(s.matchFrameRate) { save(s.copy(matchFrameRate = it)) }
            }
        }
        item {
            PSetting("Biggest bitrate (Mbps)") {
                PChoices(listOf<Pair<Int?, String>>(null to "No limit", 10 to "10", 25 to "25", 50 to "50", 100 to "100"), s.maxBitrateMbps) { save(s.copy(maxBitrateMbps = it)) }
            }
        }
        item { PSetting("Subtitle size") { PChoices(listOf(75, 100, 125, 150, 200).map { it to "$it%" }, s.subtitleSizePercent) { save(s.copy(subtitleSizePercent = it)) } } }
        item { PSetting("Subtitles from extensions") { PToggle(s.addonSubtitles) { save(s.copy(addonSubtitles = it)) } } }
        item { PSetting("Mix down to stereo", "For phone speakers or headphones.") { PToggle(s.audioDownmix) { save(s.copy(audioDownmix = it)) } } }
        item { PSetting("Sound") { PChoices(listOf("off" to "Off", "normalize" to "Even out", "night" to "Night"), s.audioProcessing) { save(s.copy(audioProcessing = it)) } } }
        item {
            PSetting("Background audio", "Keep the sound going when the screen is off, with controls in the notification. Applies from the next video.") {
                PToggle(s.backgroundAudio) { save(s.copy(backgroundAudio = it)) }
            }
        }
        item { PSetting("High contrast", "Stronger text, borders and selections.") { PToggle(s.highContrast) { save(s.copy(highContrast = it)) } } }
        item { PSetting("Theme") { PChoices(listOf("dark" to "Dark", "light" to "Light", "system" to "System"), s.theme) { save(s.copy(theme = it)) } } }
        item { Text("Profiles", style = MaterialTheme.typography.titleLarge, color = c.text, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) }
        item { Box(Modifier.padding(horizontal = 8.dp)) { ProfilesPanel(core, compact = true) } }
        item { Text("Sync", style = MaterialTheme.typography.titleLarge, color = c.text, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) }
        item { Box(Modifier.padding(horizontal = 8.dp)) { SyncPanel(core, compact = true) } }
        item { Box(Modifier.padding(horizontal = 8.dp)) { PhoneConnectCard(core) } }
        item { Text("Diagnostics", style = MaterialTheme.typography.titleLarge, color = c.text, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) }
        item {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "A report has this device's versions, settings and recent logs. Nothing is uploaded unless you share it.",
                    color = c.muted, style = MaterialTheme.typography.bodySmall,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    PButton(if (busy) "Working…" else "Create report", {
                        if (!busy) {
                            busy = true
                            scope.launch {
                                attempt { core.diagnosticReport() }
                                    .onSuccess { report = it }
                                    .onFailure { nav.toast(it.userMessage(), true) }
                                busy = false
                            }
                        }
                    }, primary = true, enabled = !busy)
                    PButton("Crash reports", {
                        scope.launch {
                            attempt { core.crashReports() }
                                .onSuccess { crashes = it }
                                .onFailure { nav.toast(it.userMessage(), true) }
                        }
                    })
                }
            }
        }
        item {
            Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("About", style = MaterialTheme.typography.titleLarge, color = c.text)
                Text("Nimbus by nrpe", color = c.text2, style = MaterialTheme.typography.bodyMedium)
                Text("Player " + Players.engine, color = c.muted, style = MaterialTheme.typography.bodySmall)
                status?.let { Text("Core ${it.version}", color = c.muted, style = MaterialTheme.typography.bodySmall) }
            }
        }
    }
    report?.let { r ->
        Dialog(onDismissRequest = { report = null }) {
            Column(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(c.surface).padding(18.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text("Diagnostic report", style = MaterialTheme.typography.titleMedium, color = c.text)
                Text("Saved to " + r.path, style = MaterialTheme.typography.bodySmall, color = c.muted, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text(
                    r.text, style = MaterialTheme.typography.bodySmall, color = c.text2,
                    modifier = Modifier.heightIn(max = 220.dp).verticalScroll(rememberScrollState()),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    PButton("Share", { share(r.text) }, primary = true)
                    PButton("Close", { report = null })
                }
            }
        }
    }
    crashes?.let { list ->
        Dialog(onDismissRequest = { crashes = null }) {
            Column(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(c.surface).padding(18.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    if (list.isEmpty()) "No crash reports" else list.size.toString() + (if (list.size == 1) " crash report" else " crash reports"),
                    style = MaterialTheme.typography.titleMedium, color = c.text,
                )
                if (list.isNotEmpty()) {
                    Column(
                        Modifier.heightIn(max = 240.dp).verticalScroll(rememberScrollState()),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        list.forEach { cr ->
                            Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(c.surface2).padding(10.dp)) {
                                Text(cr.createdAt, color = c.accent, style = MaterialTheme.typography.labelMedium)
                                Text(cr.text, color = c.text2, style = MaterialTheme.typography.bodySmall, maxLines = 3, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (list.isNotEmpty()) PButton("Clear all", {
                        scope.launch {
                            attempt { core.clearCrashReports() }
                                .onSuccess { crashes = emptyList() }
                                .onFailure { nav.toast(it.userMessage(), true) }
                        }
                    })
                    PButton("Close", { crashes = null }, primary = true)
                }
            }
        }
    }
}
