package dev.nimbus.media.tv.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.tv.material3.ColorScheme
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Typography
import androidx.tv.material3.darkColorScheme
import androidx.tv.material3.lightColorScheme

/**
 * The Nimbus cinema palette, the same tokens as the desktop app's CSS (apps/desktop/src/styles/app.css):
 * layered dark surfaces and one warm amber accent. The type keeps its old name so call sites stay put;
 * `violet` is now the lighter amber used for secondary highlights.
 */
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
    /** Solid amber: the cinema look has no two-tone gradients. */
    val grad: Brush get() = SolidColor(accent)
    val accentSoft: Color get() = accent.copy(alpha = 0.12f)
}

val DarkNeon = NeonPalette(
    bg = Color(0xFF090B10),       // canvas
    sidebar = Color(0xFF0D1017),  // chrome
    surface = Color(0xFF141824),  // cards, inputs
    surface2 = Color(0xFF1C2232), // hover, focus, active
    text = Color(0xFFF8FAFC),
    text2 = Color(0xFFCBD5E1),
    muted = Color(0xFF94A3B8),
    faint = Color(0xFF64748B),
    accent = Color(0xFFF59E0B),
    onAccent = Color(0xFF090B10),
    violet = Color(0xFFFBBF24),
    border = Color(0x0FFFFFFF),
    danger = Color(0xFFFB7185),
    ok = Color(0xFF34D399),
    warn = Color(0xFFFBBF24),
)

val LightNeon = NeonPalette(
    bg = Color(0xFFF7F6F3),
    sidebar = Color(0xFFEFEDE8),
    surface = Color(0xFFFFFFFF),
    surface2 = Color(0xFFF1EFEA),
    text = Color(0xFF0F1115),
    text2 = Color(0xFF2E3440),
    muted = Color(0xFF5B6474),
    faint = Color(0xFF7A8291),
    accent = Color(0xFFB45309),
    onAccent = Color(0xFFFFFFFF),
    violet = Color(0xFFC2570C), // darker than before so white text on a focused button reaches 4.5:1
    border = Color(0x1A0F1115),
    danger = Color(0xFFC42E52),
    ok = Color(0xFF0B7F5A),
    warn = Color(0xFF8F6200),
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
    displaySmall = TextStyle(fontSize = 42.sp, fontWeight = FontWeight.ExtraBold, letterSpacing = (-1.0).sp, lineHeight = 46.sp),
    headlineMedium = TextStyle(fontSize = 28.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.6).sp),
    titleLarge = TextStyle(fontSize = 22.sp, fontWeight = FontWeight.Bold, letterSpacing = (-0.3).sp),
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
    val colors = androidx.compose.runtime.remember(dark) { scheme(p, dark) }
    androidx.compose.runtime.CompositionLocalProvider(LocalNeon provides p) {
        MaterialTheme(colorScheme = colors, typography = type, content = content)
    }
}

object Neon {
    val c: NeonPalette @Composable get() = LocalNeon.current
}
