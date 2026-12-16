package io.github.colonelpanic8.freefall.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.github.colonelpanic8.freefall.data.ThemeMode

val FreefallLight =
    lightColorScheme(
        primary = Color(0xFF096BFA),
        onPrimary = Color(0xFFFFFFFF),
        primaryContainer = Color(0xFFDDEDFF),
        onPrimaryContainer = Color(0xFF0B4FA8),
        secondary = Color(0xFF0A6CD0),
        onSecondary = Color(0xFFFFFFFF),
        secondaryContainer = Color(0xFFEAF0F8),
        onSecondaryContainer = Color(0xFF141F32),
        tertiary = Color(0xFFFF702D),
        onTertiary = Color(0xFF2A0E00),
        tertiaryContainer = Color(0xFFFFF0D4),
        onTertiaryContainer = Color(0xFF8F4A00),
        error = Color(0xFFBA2020),
        onError = Color(0xFFFFFFFF),
        errorContainer = Color(0xFFFDE7E7),
        onErrorContainer = Color(0xFFBA2020),
        background = Color(0xFFF8FAFD),
        onBackground = Color(0xFF141F32),
        surface = Color(0xFFF8FAFD),
        onSurface = Color(0xFF141F32),
        surfaceVariant = Color(0xFFEAF0F8),
        onSurfaceVariant = Color(0xFF586882),
        surfaceContainerLowest = Color(0xFFFFFFFF),
        surfaceContainerLow = Color(0xFFF2F6FB),
        surfaceContainer = Color(0xFFEFF4FA),
        surfaceContainerHigh = Color(0xFFEAF0F8),
        surfaceContainerHighest = Color(0xFFE2EAF4),
        outline = Color(0xFF9DAABE),
        outlineVariant = Color(0xFFCBD6E5),
        inverseSurface = Color(0xFF12161F),
        inverseOnSurface = Color(0xFFECF1F9),
        inversePrimary = Color(0xFF73B4FF),
        scrim = Color(0xFF0E203D),
    )

val FreefallDark =
    darkColorScheme(
        primary = Color(0xFF73B4FF),
        onPrimary = Color(0xFF04214A),
        primaryContainer = Color(0xFF14325C),
        onPrimaryContainer = Color(0xFFCFE3FF),
        secondary = Color(0xFF9CCBFF),
        onSecondary = Color(0xFF04214A),
        secondaryContainer = Color(0xFF1E2635),
        onSecondaryContainer = Color(0xFFECF1F9),
        tertiary = Color(0xFFFF873E),
        onTertiary = Color(0xFF2A0E00),
        tertiaryContainer = Color(0xFF42240E),
        onTertiaryContainer = Color(0xFFF2A33A),
        error = Color(0xFFFF8C8C),
        onError = Color(0xFF4A0909),
        errorContainer = Color(0xFF4A1518),
        onErrorContainer = Color(0xFFFFB4B4),
        background = Color(0xFF12161F),
        onBackground = Color(0xFFECF1F9),
        surface = Color(0xFF12161F),
        onSurface = Color(0xFFECF1F9),
        surfaceVariant = Color(0xFF1E2635),
        onSurfaceVariant = Color(0xFF96A4BA),
        surfaceContainerLowest = Color(0xFF0C1018),
        surfaceContainerLow = Color(0xFF161B26),
        surfaceContainer = Color(0xFF1A202C),
        surfaceContainerHigh = Color(0xFF1E2635),
        surfaceContainerHighest = Color(0xFF263042),
        outline = Color(0xFF5C697F),
        outlineVariant = Color(0xFF344157),
        inverseSurface = Color(0xFFF8FAFD),
        inverseOnSurface = Color(0xFF141F32),
        inversePrimary = Color(0xFF096BFA),
        scrim = Color(0xFF000000),
    )

@Immutable
data class FreefallExtraColors(
    val danger: Color,
    val amber: Color,
    val isDark: Boolean,
)

val LocalFreefallColors =
    staticCompositionLocalOf {
        FreefallExtraColors(
            danger = Color(0xFFD92D2D),
            amber = Color(0xFFB25C00),
            isDark = false,
        )
    }

val FreefallTypography =
    Typography(
        headlineSmall =
            TextStyle(
                fontFamily = FontFamily.Default,
                fontWeight = FontWeight.SemiBold,
                fontSize = 24.sp,
                lineHeight = 30.sp,
            ),
        titleLarge =
            TextStyle(
                fontFamily = FontFamily.Default,
                fontWeight = FontWeight.SemiBold,
                fontSize = 20.sp,
                lineHeight = 26.sp,
            ),
        titleMedium =
            TextStyle(
                fontFamily = FontFamily.Default,
                fontWeight = FontWeight.SemiBold,
                fontSize = 16.sp,
                lineHeight = 22.sp,
            ),
        bodyLarge =
            TextStyle(
                fontFamily = FontFamily.Default,
                fontWeight = FontWeight.Normal,
                fontSize = 16.sp,
                lineHeight = 24.sp,
            ),
        bodyMedium =
            TextStyle(
                fontFamily = FontFamily.Default,
                fontWeight = FontWeight.Normal,
                fontSize = 14.sp,
                lineHeight = 20.sp,
            ),
        labelLarge =
            TextStyle(
                fontFamily = FontFamily.Default,
                fontWeight = FontWeight.SemiBold,
                fontSize = 14.sp,
                lineHeight = 20.sp,
            ),
        labelMedium =
            TextStyle(
                fontFamily = FontFamily.Default,
                fontWeight = FontWeight.SemiBold,
                fontSize = 12.sp,
                lineHeight = 16.sp,
            ),
        labelSmall =
            TextStyle(
                fontFamily = FontFamily.Default,
                fontWeight = FontWeight.SemiBold,
                fontSize = 11.sp,
                lineHeight = 14.sp,
                letterSpacing = 0.06.em,
            ),
    )

val DeviceCodeTextStyle =
    TextStyle(
        fontFamily = FontFamily.Monospace,
        fontWeight = FontWeight.SemiBold,
        fontSize = 26.sp,
        lineHeight = 34.sp,
        letterSpacing = 0.06.em,
    )

val ActionLogTextStyle =
    TextStyle(
        fontFamily = FontFamily.Monospace,
        fontWeight = FontWeight.Normal,
        fontSize = 12.sp,
        lineHeight = 18.sp,
    )

val FreefallShapes =
    Shapes(
        extraSmall = RoundedCornerShape(8.dp),
        small = RoundedCornerShape(12.dp),
        medium = RoundedCornerShape(14.dp),
        large = RoundedCornerShape(20.dp),
        extraLarge = RoundedCornerShape(28.dp),
    )

@Composable
fun FreefallTheme(
    mode: ThemeMode = ThemeMode.SYSTEM,
    content: @Composable () -> Unit,
) {
    val dark =
        when (mode) {
            ThemeMode.SYSTEM -> isSystemInDarkTheme()
            ThemeMode.LIGHT -> false
            ThemeMode.DARK -> true
        }
    val extra =
        if (dark) {
            FreefallExtraColors(
                danger = Color(0xFFD63A3A),
                amber = Color(0xFFF2A33A),
                isDark = true,
            )
        } else {
            FreefallExtraColors(
                danger = Color(0xFFD92D2D),
                amber = Color(0xFFB25C00),
                isDark = false,
            )
        }
    CompositionLocalProvider(LocalFreefallColors provides extra) {
        MaterialTheme(
            colorScheme = if (dark) FreefallDark else FreefallLight,
            typography = FreefallTypography,
            shapes = FreefallShapes,
            content = content,
        )
    }
}
