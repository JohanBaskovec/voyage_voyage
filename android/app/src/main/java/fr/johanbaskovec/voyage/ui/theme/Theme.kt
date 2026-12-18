package fr.johanbaskovec.voyage.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

// Les mêmes couleurs que le site.
val Teal = Color(0xFF2A9D8F)
val Sand = Color(0xFFE9C46A)
val Terracotta = Color(0xFFE76F51)
val Paper = Color(0xFFFBF6EE)
val Ink = Color(0xFF1F2A30)

private val Light = lightColorScheme(
    primary = Color(0xFF1F7A70),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFCDEBE6),
    onPrimaryContainer = Color(0xFF0B3B35),
    // Contraste ≥ 4,5:1 sur le fond sable (#F4EDE2) pour rester lisible au soleil.
    secondary = Color(0xFFB84326),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFFBDDD3),
    onSecondaryContainer = Color(0xFF5A1D0D),
    tertiary = Color(0xFF8A6D1C),
    onTertiary = Color.White,
    background = Paper,
    onBackground = Ink,
    surface = Paper,
    onSurface = Ink,
    surfaceVariant = Color(0xFFEFE7DA),
    onSurfaceVariant = Color(0xFF55606A),
    surfaceContainer = Color(0xFFF4EDE2),
    surfaceContainerHigh = Color(0xFFEFE7DA),
    outline = Color(0xFFB9AE9E),
    outlineVariant = Color(0xFFE6DDD0),
    error = Color(0xFFB3261E),
)

private val Dark = darkColorScheme(
    primary = Color(0xFF7ED3C7),
    onPrimary = Color(0xFF003731),
    primaryContainer = Color(0xFF1F5F57),
    onPrimaryContainer = Color(0xFFCDEBE6),
    secondary = Color(0xFFFFB59F),
    secondaryContainer = Color(0xFF7A2E1B),
    onSecondaryContainer = Color(0xFFFFDBD0),
    tertiary = Sand,
    onTertiary = Ink,
    background = Color(0xFF161A1C),
    surface = Color(0xFF161A1C),
    surfaceContainer = Color(0xFF1F2427),
    surfaceContainerHigh = Color(0xFF292F33),
)

private val Base = Typography()

private val AppTypography = Typography(
    headlineLarge = Base.headlineLarge.copy(fontFamily = FontFamily.Serif, fontWeight = FontWeight.SemiBold),
    headlineMedium = Base.headlineMedium.copy(fontFamily = FontFamily.Serif, fontWeight = FontWeight.SemiBold),
    headlineSmall = Base.headlineSmall.copy(fontFamily = FontFamily.Serif, fontWeight = FontWeight.SemiBold),
    titleLarge = Base.titleLarge.copy(fontFamily = FontFamily.Serif, fontWeight = FontWeight.SemiBold),
)

val StatNumber = TextStyle(fontFamily = FontFamily.Serif, fontWeight = FontWeight.SemiBold, fontSize = 26.sp)

@Composable
fun VoyageTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = if (isSystemInDarkTheme()) Dark else Light,
        typography = AppTypography,
        content = content,
    )
}
