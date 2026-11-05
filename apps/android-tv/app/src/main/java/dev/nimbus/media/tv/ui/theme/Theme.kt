package dev.nimbus.media.tv.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.tv.material3.ColorScheme
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Typography
import androidx.tv.material3.darkColorScheme
import androidx.tv.material3.lightColorScheme

/** The Nimbus neon palette (shared with ollui and the desktop app's CSS tokens). */
@Immutable
data class NeonPalette(
    val bg: Color,
    val sidebar: Color,
    val surface: Color,
    val surface2: Color,
    val text: Color,
    val text2: Color,
    val muted: Color,
    val faint: Color,
    val accent: Color,
    val onAccent: Color,
    val violet: Color,
    val border: Color,
    val danger: Color,
    val ok: Color,
    val warn: Color,
) {
    val grad: Brush get() = Brush.linearGradient(listOf(accent, violet))
    val accentSoft: Color get() = accent.copy(alpha = 0.14f)
}

val DarkNeon = NeonPalette(
    bg = Color(0xFF070B16),
    sidebar = Color(0xFF0A1020),
    surface = Color(0xFF0F1729),
    surface2 = Color(0xFF142038),
    text = Color(0xFFE8F1FF),
    text2 = Color(0xFFC3D0E6),
    muted = Color(0xFF8495B3),
    faint = Color(0xFF5B6A86),
    accent = Color(0xFF53D9FF),
    onAccent = Color(0xFF041019),
    violet = Color(0xFFB57BFF),
    border = Color(0x2682A5D7),
    danger = Color(0xFFFF6D91),
    ok = Color(0xFF5EE6B0),
    warn = Color(0xFFFFC861),
)

val LightNeon = NeonPalette(
    bg = Color(0xFFF4F7FD),
    sidebar = Color(0xFFEAF0FA),
    surface = Color(0xFFFFFFFF),
    surface2 = Color(0xFFEEF3FB),
    text = Color(0xFF0A1224),
    text2 = Color(0xFF26324A),
    muted = Color(0xFF5E6B85),
    faint = Color(0xFF8F9AB2),
    accent = Color(0xFF0792C0),
    onAccent = Color(0xFFFFFFFF),
    violet = Color(0xFF7A4DF0),
    border = Color(0x1F14285A),
    danger = Color(0xFFD63A5E),
    ok = Color(0xFF13A374),
    warn = Color(0xFFC98A06),
)

val LocalNeon = staticCompositionLocalOf { DarkNeon }

private fun scheme(p: NeonPalette, dark: Boolean): ColorScheme = if (dark) {
    darkColorScheme(
        primary = p.accent, onPrimary = p.onAccent,
        secondary = p.violet, onSecondary = p.onAccent,
        background = p.bg, onBackground = p.text,
        surface = p.surface, onSurface = p.text,
        surfaceVariant = p.surface2, onSurfaceVariant = p.muted,
        inverseSurface = p.text, inverseOnSurface = p.bg,
        error = p.danger, onError = p.onAccent,
        border = p.accent, borderVariant = p.border,
    )
} else {
    lightColorScheme(
        primary = p.accent, onPrimary = p.onAccent,
        secondary = p.violet, onSecondary = p.onAccent,
        background = p.bg, onBackground = p.text,
        surface = p.surface, onSurface = p.text,
        surfaceVariant = p.surface2, onSurfaceVariant = p.muted,
        inverseSurface = p.text, inverseOnSurface = p.bg,
        error = p.danger, onError = p.onAccent,
        border = p.accent, borderVariant = p.border,
    )
}

private val type = Typography(
    displaySmall = TextStyle(fontSize = 40.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.8).sp),
    headlineMedium = TextStyle(fontSize = 28.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.4).sp),
    titleLarge = TextStyle(fontSize = 22.sp, fontWeight = FontWeight.SemiBold),
    titleMedium = TextStyle(fontSize = 17.sp, fontWeight = FontWeight.SemiBold),
    titleSmall = TextStyle(fontSize = 14.sp, fontWeight = FontWeight.SemiBold),
    bodyLarge = TextStyle(fontSize = 16.sp, lineHeight = 23.sp),
    bodyMedium = TextStyle(fontSize = 14.sp, lineHeight = 20.sp),
    bodySmall = TextStyle(fontSize = 12.sp, lineHeight = 16.sp),
    labelLarge = TextStyle(fontSize = 14.sp, fontWeight = FontWeight.SemiBold),
    labelMedium = TextStyle(fontSize = 12.sp, fontWeight = FontWeight.Medium),
)

@Composable
fun NimbusTheme(dark: Boolean = true, content: @Composable () -> Unit) {
    val p = if (dark) DarkNeon else LightNeon
    androidx.compose.runtime.CompositionLocalProvider(LocalNeon provides p) {
        MaterialTheme(colorScheme = scheme(p, dark), typography = type, content = content)
    }
}

object Neon {
    val c: NeonPalette @Composable get() = LocalNeon.current
}
