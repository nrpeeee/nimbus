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
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.input.ImeAction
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
import coil3.compose.SubcomposeAsyncImage
import dev.nimbus.media.tv.core.MediaSummary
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
            brush = Brush.sweepGradient(listOf(Color.Transparent, c.accent, c.violet)),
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
        if (body != null) Text(body, color = Neon.c.muted, style = MaterialTheme.typography.bodyMedium)
        action?.invoke()
    }
}

/** The cloud-and-play mark, drawn with the brand gradient. */
@Composable
fun BrandMark(size: Dp = 32.dp) {
    val c = Neon.c
    val paths = remember {
        val p = androidx.compose.ui.graphics.vector.PathParser()
        p.parsePathString("M9.2 26.5h14.1a6.7 6.7 0 0 0 1.6-13.2 9 9 0 0 0-17.3 1.6A5.9 5.9 0 0 0 9.2 26.5Z").toPath() to
            androidx.compose.ui.graphics.vector.PathParser()
                .parsePathString("M14 15.3v7.4c0 .6.7 1 1.2.7l6-3.7c.5-.3.5-1 0-1.3l-6-3.7c-.5-.3-1.2 0-1.2.6Z").toPath()
    }
    Canvas(Modifier.size(size)) {
        val s = this.size.width / 32f
        scale(s, s, pivot = androidx.compose.ui.geometry.Offset.Zero) {
            drawPath(paths.first, Brush.linearGradient(listOf(c.accent, c.violet), end = androidx.compose.ui.geometry.Offset(32f, 32f)))
            drawPath(paths.second, c.bg)
        }
    }
}

/** Primary/secondary buttons in the neon style. Focusable clickable rows work on Fire TV where the TV Material button did not. */
@Composable
fun NeonButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    primary: Boolean = false,
    enabled: Boolean = true,
) {
    val c = Neon.c
    var focused by remember { mutableStateOf(false) }
    val fg = when {
        !enabled -> c.faint
        focused -> c.onAccent
        primary -> c.accent
        else -> c.text2
    }
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(12.dp))
            .background(if (!enabled) c.surface else if (focused) c.accent else if (primary) c.accent.copy(alpha = .18f) else c.surface2)
            .onFocusChanged { focused = it.isFocused }
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 20.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        icon?.let { Icon(it, contentDescription = null, tint = fg, modifier = Modifier.size(20.dp)) }
        Text(text, style = MaterialTheme.typography.labelLarge, color = fg, maxLines = 1, softWrap = false)
    }
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier, trailing: String? = null) {
    Row(modifier.padding(start = 4.dp, bottom = 10.dp), verticalAlignment = Alignment.Bottom) {
        Text(text, style = MaterialTheme.typography.titleLarge, color = Neon.c.text)
        if (trailing != null) {
            Text("  ·  $trailing", style = MaterialTheme.typography.bodyMedium, color = Neon.c.muted)
        }
    }
}

/** Image with a gradient + name fallback when there's no art or it fails. */
@Composable
fun Art(url: String?, name: String, modifier: Modifier = Modifier, contentScale: ContentScale = ContentScale.Crop) {
    val c = Neon.c
    val fallback = @Composable {
        Box(
            Modifier.fillMaxSize().background(Brush.linearGradient(listOf(c.surface2, c.accent.copy(alpha = .22f), c.violet.copy(alpha = .28f)))),
            contentAlignment = Alignment.Center,
        ) { Text(name, modifier = Modifier.padding(10.dp), style = MaterialTheme.typography.titleSmall, color = c.text, maxLines = 3) }
    }
    if (url.isNullOrBlank()) {
        Box(modifier) { fallback() }
    } else {
        SubcomposeAsyncImage(
            model = url,
            contentDescription = name,
            contentScale = contentScale,
            modifier = modifier,
            loading = { Box(Modifier.fillMaxSize().background(c.surface2)) },
            error = { fallback() },
        )
    }
}

@Composable
fun ProgressLine(fraction: Float, modifier: Modifier = Modifier) {
    val c = Neon.c
    Box(modifier.fillMaxWidth().height(4.dp).clip(RoundedCornerShape(2.dp)).background(c.text.copy(alpha = .18f))) {
        Box(Modifier.fillMaxWidth(fraction.coerceIn(0f, 1f)).height(4.dp).background(c.grad))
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
    Column(modifier.width(w), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Card(
            onClick = onClick,
            modifier = Modifier.width(w).height(h).rememberedFocus(focusId, initialFocus).onFocusChanged { focused = it.isFocused },
            shape = CardDefaults.shape(RoundedCornerShape(12.dp)),
            colors = CardDefaults.colors(containerColor = c.surface2),
            scale = CardDefaults.scale(focusedScale = 1.06f),
            border = CardDefaults.border(
                focusedBorder = Border(BorderStroke(3.dp, Brush.linearGradient(listOf(c.accent, c.violet))), shape = RoundedCornerShape(12.dp)),
            ),
            glow = CardDefaults.glow(focusedGlow = androidx.tv.material3.Glow(c.accent.copy(alpha = .45f), 18.dp)),
        ) {
            Box(Modifier.fillMaxSize()) {
                Art(item.poster, item.name, Modifier.fillMaxSize())
                if (progress != null && progress > 0f) {
                    Box(Modifier.align(Alignment.BottomCenter).padding(8.dp)) { ProgressLine(progress) }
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

@Composable
fun MediaRow(
    title: String,
    items: List<MediaSummary>,
    onOpen: (MediaSummary) -> Unit,
    modifier: Modifier = Modifier,
    trailing: String? = null,
    initialFocus: Boolean = false,
) {
    val wide = items.isNotEmpty() && items.count { it.wide } * 2 >= items.size
    Column(modifier) {
        SectionTitle(title, Modifier.padding(start = 48.dp), trailing)
        LazyRow(
            contentPadding = PaddingValues(horizontal = 48.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(18.dp),
        ) {
            itemsIndexed(items, key = { _, m -> m.providerId + "|" + m.id }) { i, m ->
                PosterCard(m, { onOpen(m) }, wide = wide, focusId = "$title|${m.providerId}|${m.id}", initialFocus = initialFocus && i == 0)
            }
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
                    .border(BorderStroke(if (focused) 2.dp else 1.dp, if (focused) c.accent else c.border), RoundedCornerShape(12.dp))
                    .padding(horizontal = 16.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (leading != null) {
                    Icon(leading, null, tint = if (focused) c.accent else c.muted, modifier = Modifier.size(20.dp))
                    Box(Modifier.width(10.dp))
                }
                Box(Modifier.weight(1f)) {
                    if (value.isEmpty()) Text(placeholder, style = MaterialTheme.typography.bodyLarge, color = c.faint, maxLines = 1)
                    inner()
                }
            }
        },
    )
}

/** A multi-line variant of [TvTextField], for pasted add-on backups and other longer text. */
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
                    .border(BorderStroke(if (focused) 2.dp else 1.dp, if (focused) c.accent else c.border), RoundedCornerShape(12.dp))
                    .padding(horizontal = 14.dp, vertical = 12.dp),
            ) {
                if (value.isEmpty()) Text(placeholder, style = MaterialTheme.typography.bodyMedium, color = c.faint)
                inner()
            }
        },
    )
}

/** Small rounded label, e.g. a resolution badge. */
@Composable
fun Pill(text: String, color: Color = Neon.c.accent, modifier: Modifier = Modifier) {
    Box(
        modifier.clip(RoundedCornerShape(8.dp)).background(color.copy(alpha = .14f)).padding(horizontal = 8.dp, vertical = 3.dp),
    ) { Text(text, style = MaterialTheme.typography.labelMedium, color = color) }
}

@Composable
fun ButtonRow(modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    Row(modifier, horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically, content = content)
}

fun formatTime(ms: Long): String {
    val total = (ms / 1000).coerceAtLeast(0)
    val h = total / 3600
    val m = (total % 3600) / 60
    val s = total % 60
    return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
}

fun episodeLabel(season: Int?, episode: Int?): String? =
    if (season != null && episode != null) "S${season}E$episode" else episode?.let { "E$it" }

fun typeLabel(t: String): String = when (t) {
    "movie" -> "Movie"
    "series" -> "Series"
    "tv" -> "Live TV"
    "channel" -> "Channel"
    "episode" -> "Episode"
    else -> t.replaceFirstChar { it.uppercase() }
}
