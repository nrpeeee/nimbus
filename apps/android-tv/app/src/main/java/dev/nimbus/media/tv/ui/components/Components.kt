package dev.nimbus.media.tv.ui.components

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Check
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.tv.material3.Border
import androidx.tv.material3.Card
import androidx.tv.material3.CardDefaults
import androidx.tv.material3.Icon
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import coil3.compose.AsyncImage
import dev.nimbus.media.tv.core.Chapter
import dev.nimbus.media.tv.core.ChapterKind
import dev.nimbus.media.tv.core.MediaSummary
import dev.nimbus.media.tv.core.ResumeHint
import dev.nimbus.media.tv.core.Video
import dev.nimbus.media.tv.ui.rememberedFocus
import dev.nimbus.media.tv.ui.theme.Neon

val PosterW = 150.dp
val PosterH = 225.dp
val WideW = 260.dp
val WideH = 146.dp

@Composable
fun Spinner(size: Dp = 40.dp) {
    val c = Neon.c
    val t = rememberInfiniteTransition(label = "spin")
    val angle by t.animateFloat(0f, 360f, infiniteRepeatable(tween(900, easing = LinearEasing), RepeatMode.Restart), label = "a")
    Canvas(Modifier.size(size)) {
        drawArc(
            color = c.accent,
            startAngle = angle, sweepAngle = 280f, useCenter = false,
            style = Stroke(width = 4.dp.toPx(), cap = StrokeCap.Round),
        )
    }
}

@Composable
fun LoadingBox(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().padding(48.dp), contentAlignment = Alignment.Center) { Spinner() }
}

@Composable
fun MessageBox(title: String, body: String? = null, modifier: Modifier = Modifier, action: (@Composable () -> Unit)? = null) {
    Column(
        modifier.fillMaxWidth().padding(vertical = 48.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        BrandMark(56.dp)
        Text(title, style = MaterialTheme.typography.titleLarge, color = Neon.c.text)
        if (body != null) Text(body, color = Neon.c.muted, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
        action?.invoke()
    }
}

/** The Nimbus logo: the amber cloud with a play triangle cut out, as on the desktop (apps/desktop/src/components/NimbusLogo.tsx). */
@Composable
fun BrandMark(width: Dp = 32.dp) {
    val mark = remember {
        androidx.compose.ui.graphics.vector.PathParser()
            .parsePathString(
                "M10.4 24H21.6A4.4 4.4 0 1 0 22.56 15.31A6.6 6.6 0 1 0 9.44 15.31A4.4 4.4 0 1 0 10.4 24Z" +
                    "M15.15 13.46Q14.20 12.90 14.20 14.00L14.20 19.40Q14.20 20.50 15.15 19.94L19.65 17.26Q20.60 16.70 19.65 16.14Z",
            )
            .toPath()
            .apply { fillType = androidx.compose.ui.graphics.PathFillType.EvenOdd }
    }
    // The path's own bounds: a 22 x 16.2 cloud whose top-left corner is at 5, 7.9.
    Canvas(Modifier.size(width, width * (16.2f / 22f))) {
        val s = size.width / 22f
        scale(s, s, pivot = Offset.Zero) { translate(-5f, -7.9f) { drawPath(mark, BrandAmber) } }
    }
}

/** The logo's own color: fixed, not themed, so the mark looks the same everywhere (like the app icon). */
private val BrandAmber = Color(0xFFF59E0B)

/** How far the focus ring sits from what it surrounds, and how thick it is. */
val FocusGap = 2.dp
val FocusRingWidth = 3.dp

/**
 * The amber D-pad focus ring, drawn just outside the element so nothing moves when focus arrives. The gap keeps it
 * readable around light buttons. Put it before any `clip`.
 */
fun Modifier.focusRing(focused: Boolean, color: Color, radius: Dp, gap: Dp = FocusGap): Modifier = drawWithContent {
    drawContent()
    if (!focused) return@drawWithContent
    val out = (gap + FocusRingWidth / 2).toPx()
    val r = radius.toPx() + out
    drawRoundRect(
        color,
        topLeft = Offset(-out, -out),
        size = Size(size.width + out * 2, size.height + out * 2),
        cornerRadius = CornerRadius(r, r),
        style = Stroke(FocusRingWidth.toPx()),
    )
}

/** The same ring for tv-material surfaces, which draw their own focused border. */
@Composable
fun focusBorder(radius: Dp, gap: Dp = FocusGap) =
    Border(BorderStroke(FocusRingWidth, Neon.c.accent), inset = gap, shape = RoundedCornerShape(radius))

private val ButtonRadius = 10.dp

/**
 * The app's button. [primary] is a screen's main action. For one option out of several (tabs, filters, settings) pass
 * [selected] instead: the current option gets a check mark and a lighter fill. Focus is the amber ring in every case.
 * Focusable clickable rows work on Fire TV where the TV Material button did not.
 */
@Composable
fun NeonButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    primary: Boolean = false,
    enabled: Boolean = true,
    selected: Boolean? = null,
) {
    val c = Neon.c
    var focused by remember { mutableStateOf(false) }
    val fg = when {
        !enabled -> c.faint
        primary -> c.onAction
        selected == false && !focused -> c.text2
        else -> c.text
    }
    val bg = when {
        !enabled -> c.surface
        primary -> c.action
        selected == true -> c.active
        selected == false -> c.surface
        else -> c.surface2
    }
    // The check mark's room is always kept, so choosing another option doesn't shift the row.
    val padding = if (selected == null) PaddingValues(horizontal = 22.dp, vertical = 11.dp)
    else PaddingValues(start = 7.dp, end = 24.dp, top = 11.dp, bottom = 11.dp)
    Row(
        modifier = modifier
            .focusRing(focused, c.accent, ButtonRadius)
            .clip(RoundedCornerShape(ButtonRadius))
            .background(bg)
            .onFocusChanged { focused = it.isFocused }
            .then(if (selected != null) Modifier.semantics { this.selected = selected } else Modifier)
            .clickable(enabled = enabled, onClick = onClick)
            .padding(padding),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(if (selected == null) 8.dp else 3.dp),
    ) {
        if (selected != null) {
            Box(Modifier.size(16.dp)) {
                if (selected) Icon(Icons.Filled.Check, contentDescription = null, tint = fg, modifier = Modifier.size(16.dp))
            }
        }
        icon?.let { Icon(it, contentDescription = null, tint = fg, modifier = Modifier.size(20.dp)) }
        Text(text, style = MaterialTheme.typography.labelLarge, color = fg, maxLines = 1, softWrap = false)
    }
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier, trailing: String? = null) {
    Row(modifier.padding(bottom = 10.dp), verticalAlignment = Alignment.Bottom) {
        Text(text, style = MaterialTheme.typography.titleLarge, color = Neon.c.text)
        if (trailing != null) {
            Text("  ·  $trailing", style = MaterialTheme.typography.bodyMedium, color = Neon.c.muted)
        }
    }
}

/** Image with a plain name fallback when there's no art or it fails. */
@Composable
fun Art(url: String?, name: String, modifier: Modifier = Modifier, contentScale: ContentScale = ContentScale.Crop) {
    val c = Neon.c
    val fallback = @Composable {
        Box(
            Modifier.fillMaxSize().background(c.active),
            contentAlignment = Alignment.Center,
        ) { Text(name, modifier = Modifier.padding(10.dp), style = MaterialTheme.typography.titleSmall, color = c.text, maxLines = 3) }
    }
    var loaded by remember(url) { mutableStateOf(false) }
    var failed by remember(url) { mutableStateOf(false) }
    if (url.isNullOrBlank() || failed) {
        Box(modifier) { fallback() }
    } else {
        // Not SubcomposeAsyncImage: composing per poster during layout is costly in a long row on a weak TV.
        AsyncImage(
            model = url,
            contentDescription = name,
            contentScale = contentScale,
            modifier = if (loaded) modifier else modifier.background(c.surface2),
            onSuccess = { loaded = true },
            onError = { failed = true },
        )
    }
}

@Composable
fun ProgressLine(
    fraction: Float,
    modifier: Modifier = Modifier,
    thickness: Dp = 3.dp,
    chapters: List<Chapter> = emptyList(),
    durationMs: Long = 0L,
) {
    val c = Neon.c
    val shape = RoundedCornerShape(if (thickness > 3.dp) 50 else 0)
    Box(modifier.fillMaxWidth().height(thickness).clip(shape).background(Color.White.copy(alpha = .16f))) {
        Box(Modifier.fillMaxWidth(fraction.coerceIn(0f, 1f)).height(thickness).clip(shape).background(c.accent))
        if (durationMs > 0L && chapters.isNotEmpty()) {
            Canvas(Modifier.fillMaxSize()) {
                val tickW = 2.dp.toPx()
                for (ch in chapters) {
                    if (ch.startMs <= 0L || ch.startMs >= durationMs) continue
                    val x = (ch.startMs.toFloat() / durationMs.toFloat()).coerceIn(0f, 1f) * size.width
                    val color = when (ch.kind) {
                        ChapterKind.Intro, ChapterKind.Recap -> Color(0xFFFCD34D).copy(alpha = 0.9f)
                        ChapterKind.Credits -> Color.White.copy(alpha = 0.8f)
                        else -> Color.Black.copy(alpha = 0.75f)
                    }
                    drawRect(color = color, topLeft = Offset(x - tickW / 2f, 0f), size = Size(tickW, size.height))
                }
            }
        }
    }
}

/**
 * A focusable poster. Wide items (live channels, landscape posters) use a
 * 16:9 card like the desktop app's `.wide` rows.
 */
@Composable
fun PosterCard(
    item: MediaSummary,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    wide: Boolean = item.wide,
    progress: Float? = null,
    subtitle: String? = null,
    focusId: String = item.providerId + "|" + item.id,
    initialFocus: Boolean = false,
) {
    val c = Neon.c
    var focused by remember { mutableStateOf(false) }
    val w = if (wide) WideW else PosterW
    val h = if (wide) WideH else PosterH
    Column(modifier.width(w), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Card(
            onClick = onClick,
            modifier = Modifier.width(w).height(h).rememberedFocus(focusId, initialFocus).onFocusChanged { focused = it.isFocused },
            shape = CardDefaults.shape(RoundedCornerShape(12.dp)),
            colors = CardDefaults.colors(containerColor = c.surface2),
            scale = CardDefaults.scale(focusedScale = 1.05f),
            border = CardDefaults.border(focusedBorder = focusBorder(12.dp)),
        ) {
            Box(Modifier.fillMaxSize()) {
                Art(item.poster, item.name, Modifier.fillMaxSize())
                if (progress != null && progress > 0f) {
                    // pinned to the bottom edge, like the desktop's Continue Watching cards
                    Box(Modifier.align(Alignment.BottomCenter)) { ProgressLine(progress) }
                }
            }
        }
        Column(Modifier.padding(horizontal = 2.dp)) {
            Text(
                item.name,
                style = MaterialTheme.typography.titleSmall,
                color = if (focused) c.text else c.text2,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            val sub = subtitle ?: listOfNotNull(item.releaseInfo, item.genres.firstOrNull()).joinToString(" · ")
            if (sub.isNotBlank()) {
                Text(sub, style = MaterialTheme.typography.bodySmall, color = c.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

/** The last card of a row: the rest of its catalog. */
@Composable
private fun SeeAllCard(title: String, wide: Boolean, onClick: () -> Unit) {
    val c = Neon.c
    Card(
        onClick = onClick,
        modifier = Modifier.width(if (wide) WideW else PosterW).height(if (wide) WideH else PosterH)
            .rememberedFocus("$title|see-all", false)
            .semantics { contentDescription = "See all of $title" },
        shape = CardDefaults.shape(RoundedCornerShape(12.dp)),
        colors = CardDefaults.colors(containerColor = c.surface),
        scale = CardDefaults.scale(focusedScale = 1.05f),
        border = CardDefaults.border(focusedBorder = focusBorder(12.dp)),
    ) {
        Column(
            Modifier.fillMaxSize(),
            verticalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Icon(Icons.AutoMirrored.Filled.KeyboardArrowRight, contentDescription = null, tint = c.text2, modifier = Modifier.size(32.dp))
            Text("See all", style = MaterialTheme.typography.titleSmall, color = c.text2)
        }
    }
}

@Composable
fun MediaRow(
    title: String,
    items: List<MediaSummary>,
    onOpen: (MediaSummary) -> Unit,
    modifier: Modifier = Modifier,
    trailing: String? = null,
    initialFocus: Boolean = false,
    onSeeAll: (() -> Unit)? = null,
) {
    // A catalog can repeat a title; a LazyRow crashes when two items share a key.
    val items = remember(items) { items.distinctBy { it.mediaType + "|" + it.providerId + "|" + it.id } }
    val wide = items.isNotEmpty() && items.count { it.wide } * 2 >= items.size
    Column(modifier) {
        SectionTitle(title, Modifier.padding(start = 48.dp), trailing)
        LazyRow(
            contentPadding = PaddingValues(horizontal = 48.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(18.dp),
        ) {
            itemsIndexed(items, key = { _, m -> m.mediaType + "|" + m.providerId + "|" + m.id }) { i, m ->
                PosterCard(m, { onOpen(m) }, wide = wide, focusId = "$title|${m.mediaType}|${m.providerId}|${m.id}", initialFocus = initialFocus && i == 0)
            }
            if (onSeeAll != null) item("see-all") { SeeAllCard(title, wide, onSeeAll) }
        }
    }
}

/** A TV-friendly single-line text input; OK opens the on-screen keyboard. */
@Composable
fun TvTextField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    keyboardType: KeyboardType = KeyboardType.Text,
    imeAction: ImeAction = ImeAction.Done,
    onSubmit: () -> Unit = {},
    leading: ImageVector? = null,
    /** e.g. `PasswordVisualTransformation()` for a PIN. */
    visualTransformation: VisualTransformation = VisualTransformation.None,
) {
    val c = Neon.c
    var focused by remember { mutableStateOf(false) }
    BasicTextField(
        value = value,
        onValueChange = onValueChange,
        singleLine = true,
        visualTransformation = visualTransformation,
        textStyle = MaterialTheme.typography.bodyLarge.copy(color = c.text),
        cursorBrush = SolidColor(c.accent),
        keyboardOptions = KeyboardOptions(keyboardType = keyboardType, imeAction = imeAction, autoCorrectEnabled = false),
        keyboardActions = KeyboardActions(onAny = { onSubmit() }),
        modifier = modifier.onFocusChanged { focused = it.isFocused },
        decorationBox = { inner ->
            Row(
                Modifier
                    .clip(RoundedCornerShape(12.dp))
                    .background(c.surface)
                    .border(BorderStroke(if (focused) FocusRingWidth else 1.dp, if (focused) c.accent else c.border), RoundedCornerShape(12.dp))
                    .padding(horizontal = 16.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (leading != null) {
                    Icon(leading, null, tint = if (focused) c.text else c.muted, modifier = Modifier.size(20.dp))
                    Box(Modifier.width(10.dp))
                }
                Box(Modifier.weight(1f)) {
                    if (value.isEmpty()) Text(placeholder, style = MaterialTheme.typography.bodyLarge, color = c.muted, maxLines = 1)
                    inner()
                }
            }
        },
    )
}

/** A multi-line variant of [TvTextField], for pasted extension backups and other longer text. */
@Composable
fun TvTextArea(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
) {
    val c = Neon.c
    var focused by remember { mutableStateOf(false) }
    BasicTextField(
        value = value,
        onValueChange = onValueChange,
        singleLine = false,
        textStyle = MaterialTheme.typography.bodyMedium.copy(color = c.text),
        cursorBrush = SolidColor(c.accent),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Text, imeAction = ImeAction.Default, autoCorrectEnabled = false),
        modifier = modifier.onFocusChanged { focused = it.isFocused },
        decorationBox = { inner ->
            Box(
                Modifier.fillMaxSize()
                    .clip(RoundedCornerShape(12.dp))
                    .background(c.surface)
                    .border(BorderStroke(if (focused) FocusRingWidth else 1.dp, if (focused) c.accent else c.border), RoundedCornerShape(12.dp))
                    .padding(horizontal = 14.dp, vertical = 12.dp),
            ) {
                if (value.isEmpty()) Text(placeholder, style = MaterialTheme.typography.bodyMedium, color = c.muted)
                inner()
            }
        },
    )
}

/** Small rounded label, e.g. a resolution badge. */
@Composable
fun Pill(text: String, color: Color = Neon.c.text2, modifier: Modifier = Modifier) {
    Box(
        modifier.clip(RoundedCornerShape(8.dp)).background(color.copy(alpha = .14f)).padding(horizontal = 8.dp, vertical = 3.dp),
    ) { Text(text, style = MaterialTheme.typography.labelMedium, color = color) }
}

@Composable
fun ButtonRow(modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically, content = content)
}

/** Like [ButtonRow], but options that don't fit continue on the next line instead of running off the screen. */
@Composable
fun OptionRow(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    FlowRow(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
        itemVerticalAlignment = Alignment.CenterVertically,
    ) { content() }
}

fun formatTime(ms: Long): String {
    val total = (ms / 1000).coerceAtLeast(0)
    val h = total / 3600
    val m = (total % 3600) / 60
    val s = total % 60
    return if (h > 0) "%d:%02d:%02d".format(java.util.Locale.ROOT, h, m, s) else "%d:%02d".format(java.util.Locale.ROOT, m, s)
}

/** "1.4 GB", "700 MB" or "512 KB"; null when the size is unknown or zero. */
fun formatSize(bytes: Long?): String? = bytes?.takeIf { it > 0 }?.let {
    when {
        it >= 1L shl 30 -> "%.1f GB".format(java.util.Locale.ROOT, it / (1L shl 30).toDouble())
        it >= 1L shl 20 -> "%.0f MB".format(java.util.Locale.ROOT, it / (1L shl 20).toDouble())
        else -> "${it / 1024} KB"
    }
}

fun episodeLabel(season: Int?, episode: Int?): String? =
    if (season != null && episode != null) "S${season}E$episode" else episode?.let { "E$it" }

/** The first episode to play for a series: the first of the first real season (Season 0 is specials), by episode number. */
private fun firstEpisodeOf(videos: List<Video>): Video? {
    val seasons = videos.mapNotNull { it.season }.distinct().sorted()
    val first = seasons.firstOrNull { it > 0 } ?: seasons.firstOrNull()
    return videos.filter { it.season == first }.minByOrNull { it.episode ?: Int.MAX_VALUE } ?: videos.firstOrNull()
}

/** What a series' Play button starts: the episode the core suggests (the one after the last watched), else the first. */
fun episodeToPlay(videos: List<Video>, resume: ResumeHint?): Video? =
    videos.firstOrNull { it.id == resume?.videoId } ?: firstEpisodeOf(videos)

fun typeLabel(t: String): String = when (t) {
    "movie" -> "Movie"
    "series" -> "Series"
    "tv" -> "Live TV"
    "channel" -> "Channel"
    "episode" -> "Episode"
    else -> t.replaceFirstChar { it.uppercase() }
}
