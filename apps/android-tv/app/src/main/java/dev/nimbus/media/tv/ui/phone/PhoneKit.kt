package dev.nimbus.media.tv.ui.phone

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.MediaSummary
import dev.nimbus.media.tv.ui.Nav
import dev.nimbus.media.tv.ui.Screen
import dev.nimbus.media.tv.ui.components.Art
import dev.nimbus.media.tv.ui.theme.Neon

/** Open a title's page. */
fun Nav.openItem(m: MediaSummary) = open(Screen.Details(m.mediaType, m.id, m.providerId.ifBlank { null }))

/** Touch button in the app's colours. */
@Composable
fun PButton(label: String, onClick: () -> Unit, modifier: Modifier = Modifier, primary: Boolean = false, enabled: Boolean = true) {
    val c = Neon.c
    Box(
        modifier.clip(RoundedCornerShape(12.dp))
            .background(if (!enabled) c.surface else if (primary) c.accent else c.surface2)
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 18.dp, vertical = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = if (!enabled) c.faint else if (primary) c.onAccent else c.text, style = MaterialTheme.typography.labelLarge, maxLines = 1)
    }
}

/** A small selectable chip (seasons, choices). */
@Composable
fun PChip(label: String, selected: Boolean, onClick: () -> Unit) {
    val c = Neon.c
    Box(
        Modifier.clip(RoundedCornerShape(50)).background(if (selected) c.accent else c.surface2)
            .clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 8.dp),
    ) { Text(label, color = if (selected) c.onAccent else c.text2, style = MaterialTheme.typography.labelLarge, maxLines = 1) }
}

@Composable
fun PTitle(text: String, modifier: Modifier = Modifier) {
    Text(text, style = MaterialTheme.typography.headlineMedium, color = Neon.c.text, modifier = modifier.padding(horizontal = 16.dp, vertical = 4.dp))
}

@Composable
fun PPoster(item: MediaSummary, onClick: () -> Unit, width: Dp = 116.dp, progress: Float? = null) {
    val c = Neon.c
    Column(Modifier.width(if (item.wide) width * 1.6f else width).clickable(onClick = onClick)) {
        Box(Modifier.fillMaxWidth().aspectRatio(if (item.wide) 16f / 9f else 2f / 3f).clip(RoundedCornerShape(10.dp))) {
            Art(item.poster, item.name, Modifier.fillMaxWidth().aspectRatio(if (item.wide) 16f / 9f else 2f / 3f))
            if (progress != null && progress > 0f) {
                Box(Modifier.align(Alignment.BottomStart).fillMaxWidth().height(4.dp).background(c.bg.copy(alpha = .6f)))
                Box(Modifier.align(Alignment.BottomStart).fillMaxWidth(progress.coerceIn(0f, 1f)).height(4.dp).background(c.accent))
            }
        }
        Text(item.name, color = c.text2, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 6.dp))
    }
}

/** A titled horizontal row of posters. */
@Composable
fun PRow(title: String, items: List<MediaSummary>, onOpen: (MediaSummary) -> Unit, progress: ((MediaSummary) -> Float?)? = null) {
    if (items.isEmpty()) return
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(title, style = MaterialTheme.typography.titleMedium, color = Neon.c.text, modifier = Modifier.padding(horizontal = 16.dp), maxLines = 1)
        LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            items(items, key = { it.mediaType + it.id }) { m -> PPoster(m, { onOpen(m) }, progress = progress?.invoke(m)) }
        }
    }
}

fun formatSize(bytes: Long?): String? = bytes?.takeIf { it > 0 }?.let {
    if (it >= 1L shl 30) "%.1f GB".format(it / (1L shl 30).toDouble()) else "%d MB".format(it shr 20)
}

fun formatTime(ms: Long): String {
    val s = (ms / 1000).coerceAtLeast(0)
    val h = s / 3600
    val m = (s % 3600) / 60
    val sec = s % 60
    return if (h > 0) "%d:%02d:%02d".format(h, m, sec) else "%d:%02d".format(m, sec)
}
