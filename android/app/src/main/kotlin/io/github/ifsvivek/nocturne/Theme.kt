// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

/** The brand's tokens as Compose colours, for one mode, accent and glass choice. */
@Immutable
class Look(val isDark: Boolean, accent: AccentPair, glassOn: Boolean) {
    private val m = if (isDark) Tokens.dark else Tokens.light
    private val a = if (isDark) accent.dark else accent.light

    /** Blurring what is behind a surface needs Android 12; before that glass is a solid surface. */
    val glass = glassOn && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
    private val g = when {
        isDark -> if (glass) Tokens.darkGlassOn else Tokens.darkGlassOff
        else -> if (glass) Tokens.lightGlassOn else Tokens.lightGlassOff
    }
    val frame = Color(m.frame)
    val surface = Color(m.surface)
    val raised = Color(m.raised)
    val control = Color(m.control)
    val hairline = Color(m.hairline)
    val edge = Color(m.edge)
    val text = Color(m.text)
    val text2 = Color(m.textSecondary)
    val primary = Color(m.primary)
    val onPrimary = Color(m.onPrimary)
    val danger = Color(m.danger)
    val ok = Color(m.ok)
    val selected = Color(m.selected)
    val track = Color(m.track)
    val accent = Color(a.accent)
    val accentText = Color(a.text)
    val onAccent = Color(a.on)
    val tint = Color(a.tint)
    val ring = Color(a.ring)
    val glassFill = Color(g.fill)
    val glassEdge = Color(g.edge)
}

val LocalLook = staticCompositionLocalOf { Look(true, Tokens.accents.first(), false) }

/** Whether this is a television: decided once, from the system's UI mode. */
val LocalTv = staticCompositionLocalOf { false }

val CardShape = RoundedCornerShape(Tokens.RADIUS_CARD.dp)
val ControlShape = RoundedCornerShape(Tokens.RADIUS_CONTROL.dp)
val PanelShape = RoundedCornerShape(Tokens.RADIUS_PANEL.dp)
val PillShape = RoundedCornerShape(percent = 50)

@OptIn(ExperimentalTextApi::class)
val Inter = FontFamily(listOf(400, 500, 600, 800).map { Font(R.font.inter, FontWeight(it), variationSettings = FontVariation.Settings(FontVariation.weight(it))) })

private fun text(size: Int, weight: Int = 400, line: Float = 1.4f) =
    TextStyle(fontFamily = Inter, fontSize = size.sp, fontWeight = FontWeight(weight), lineHeight = (size * line).sp)

object Type {
    val caption = text(Tokens.TEXT_CAPTION)
    val control = text(Tokens.TEXT_CONTROL, 600)
    val body = text(Tokens.TEXT_BODY)
    val bodyStrong = text(Tokens.TEXT_BODY, 600)
    val heading = text(Tokens.TEXT_HEADING, 600, 1.2f)
    private val display = TextStyle(fontFamily = Inter, fontWeight = FontWeight.ExtraBold, letterSpacing = (-0.03).em, lineHeight = 0.98.em)
    val hero = display.copy(fontSize = 34.sp)
    val heroTv = display.copy(fontSize = 44.sp)
}

@Composable
fun NocturneTheme(settings: Settings, tv: Boolean, content: @Composable () -> Unit) {
    val dark = when (settings.mode) {
        "dark" -> true
        "light" -> false
        // Android TV has no system light mode to follow: the default look is the dark one.
        else -> tv || isSystemInDarkTheme()
    }
    val pair = Tokens.accents.firstOrNull { it.id == settings.accent } ?: Tokens.accents.first()
    val look = Look(dark, pair, settings.glass)
    val base = if (dark) darkColorScheme() else lightColorScheme()
    val scheme = base.copy(
        primary = look.accent, onPrimary = look.onAccent, primaryContainer = look.tint, onPrimaryContainer = look.accentText,
        secondary = look.text2, onSecondary = look.frame, secondaryContainer = look.selected, onSecondaryContainer = look.text,
        background = look.frame, onBackground = look.text, surface = look.surface, onSurface = look.text, surfaceTint = Color.Transparent,
        surfaceVariant = look.raised, onSurfaceVariant = look.text2, surfaceContainerLowest = look.frame, surfaceContainerLow = look.surface,
        surfaceContainer = look.surface, surfaceContainerHigh = look.raised, surfaceContainerHighest = look.raised,
        outline = look.edge, outlineVariant = look.hairline, error = look.danger,
    )
    val t = Typography()
    val typography = Typography(
        bodyLarge = Type.body, bodyMedium = Type.body, bodySmall = Type.caption, labelLarge = Type.control, labelMedium = Type.caption, labelSmall = Type.caption,
        titleLarge = Type.heading, titleMedium = Type.bodyStrong, headlineSmall = t.headlineSmall.merge(Type.heading),
    )
    CompositionLocalProvider(LocalLook provides look, LocalTv provides tv) { MaterialTheme(scheme, typography = typography, content = content) }
}
