package dev.nimbus.media.tv.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.tv.material3.ColorScheme
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Typography
import androidx.tv.material3.darkColorScheme
import androidx.tv.material3.lightColorScheme

/**
 * The Nimbus palette, the same tokens as the desktop app's CSS (apps/desktop/src/styles/index.css): neutral graphite
 * surfaces and one amber accent. Amber marks where you are (D-pad focus, the current section, playback progress);
 * selections use [active] and a screen's main action uses [action]. The type keeps its old name so call sites stay put.
 */
@Immutable
data class NeonPalette(
    val bg: Color,
    val sidebar: Color,
    val surface: Color,
    val surface2: Color,
    val active: Color,
    val text: Color,
    val text2: Color,
    val muted: Color,
    val faint: Color,
    val accent: Color,
    val onAccent: Color,
    val action: Color,
    val onAction: Color,
    val border: Color,
    val danger: Color,
    val ok: Color,
    val warn: Color,
)

val DarkNeon = NeonPalette(
    bg = Color(0xFF141415),       // canvas
    sidebar = Color(0xFF0F0F10),  // the rail
    surface = Color(0xFF19191B),  // panels, inputs
    surface2 = Color(0xFF232325), // raised controls, focused rows
    active = Color(0xFF2E2E31),   // the selected option
    text = Color(0xFFEDEDEE),
    text2 = Color(0xFFB8B8BD),
    muted = Color(0xFF929298),
    faint = Color(0xFF6E6E74),    // disabled controls only; too dim for text people need to read
    accent = Color(0xFFF59E0B),
    onAccent = Color(0xFF141415),
    action = Color(0xFFEDEDEE),
    onAction = Color(0xFF141415),
    border = Color(0x14FFFFFF),
    danger = Color(0xFFF0696D),
    ok = Color(0xFF4CC38A),
    warn = Color(0xFFEC8A5E),
)

val LightNeon = NeonPalette(
    bg = Color(0xFFF4F4F5),
    sidebar = Color(0xFFEAEAEC),
    surface = Color(0xFFFFFFFF),
    surface2 = Color(0xFFE6E6E8),
    active = Color(0xFFD6D6DA),
    text = Color(0xFF141415),
    text2 = Color(0xFF38383C),
    muted = Color(0xFF5A5A60),
    faint = Color(0xFF85858B),
    accent = Color(0xFFB45309),
    onAccent = Color(0xFFFFFFFF),
    action = Color(0xFF19191B),
    onAction = Color(0xFFFFFFFF),
    border = Color(0x1A141415),
    danger = Color(0xFFC42E52),
    ok = Color(0xFF0B7F5A),
    warn = Color(0xFF8F6200),
)

/** High contrast: every text at least 7:1 on its background, and borders that can be seen. The desktop has the same. */
val DarkContrast = NeonPalette(
    bg = Color(0xFF000000),
    sidebar = Color(0xFF000000),
    surface = Color(0xFF0A0A0B),
    surface2 = Color(0xFF2B2B2F),
    active = Color(0xFF45454C),
    text = Color(0xFFFFFFFF),
    text2 = Color(0xFFECECEF),
    muted = Color(0xFFD2D2D8),
    faint = Color(0xFFA0A0A8),
    accent = Color(0xFFFFB52E),
    onAccent = Color(0xFF000000),
    action = Color(0xFFFFFFFF),
    onAction = Color(0xFF000000),
    border = Color(0x99FFFFFF),
    danger = Color(0xFFFF9A9D),
    ok = Color(0xFF6FE3AB),
    warn = Color(0xFFFFB08A),
)

val LightContrast = NeonPalette(
    bg = Color(0xFFFFFFFF),
    sidebar = Color(0xFFF2F2F4),
    surface = Color(0xFFFFFFFF),
    surface2 = Color(0xFFDEDEE2),
    active = Color(0xFFBDBDC4),
    text = Color(0xFF000000),
    text2 = Color(0xFF1A1A1C),
    muted = Color(0xFF38383C),
    faint = Color(0xFF5A5A60),
    accent = Color(0xFF7A3600),
    onAccent = Color(0xFFFFFFFF),
    action = Color(0xFF000000),
    onAction = Color(0xFFFFFFFF),
    border = Color(0x99000000),
    danger = Color(0xFF8E1230),
    ok = Color(0xFF00523A),
    warn = Color(0xFF5E3F00),
)

val LocalNeon = staticCompositionLocalOf { DarkNeon }

private fun scheme(p: NeonPalette, dark: Boolean): ColorScheme = if (dark) {
    darkColorScheme(
        primary = p.accent, onPrimary = p.onAccent,
        secondary = p.accent, onSecondary = p.onAccent,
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
        secondary = p.accent, onSecondary = p.onAccent,
        background = p.bg, onBackground = p.text,
        surface = p.surface, onSurface = p.text,
        surfaceVariant = p.surface2, onSurfaceVariant = p.muted,
        inverseSurface = p.text, inverseOnSurface = p.bg,
        error = p.danger, onError = p.onAccent,
        border = p.accent, borderVariant = p.border,
    )
}

private val type = Typography(
    displaySmall = TextStyle(fontSize = 42.sp, fontWeight = FontWeight.Bold, letterSpacing = (-1.0).sp, lineHeight = 46.sp),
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

/** Help text and labels a step larger, to read from the sofa. */
private val tvType = type.copy(
    bodySmall = TextStyle(fontSize = 14.sp, lineHeight = 19.sp),
    labelMedium = TextStyle(fontSize = 14.sp, fontWeight = FontWeight.Medium),
)

@Composable
fun NimbusTheme(dark: Boolean = true, phone: Boolean = false, highContrast: Boolean = false, content: @Composable () -> Unit) {
    val p = when {
        highContrast -> if (dark) DarkContrast else LightContrast
        dark -> DarkNeon
        else -> LightNeon
    }
    val colors = androidx.compose.runtime.remember(p) { scheme(p, dark) }
    androidx.compose.runtime.CompositionLocalProvider(LocalNeon provides p) {
        MaterialTheme(colorScheme = colors, typography = if (phone) type else tvType, content = content)
    }
}

object Neon {
    val c: NeonPalette @Composable get() = LocalNeon.current
}
