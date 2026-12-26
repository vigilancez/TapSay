package com.tapsay.mic.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

private val LightColors = lightColorScheme(
    primary = Color(0xFF0B57D0),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFD7E3FF),
    onPrimaryContainer = Color(0xFF001B3F),
    secondary = Color(0xFF0F766E),
    background = Color(0xFFEEF2F9),
    onBackground = Color(0xFF16202E),
    surface = Color(0xFFEEF2F9),
    onSurface = Color(0xFF16202E),
    surfaceContainerLowest = Color(0xFFFFFFFF),
    surfaceContainerLow = Color(0xFFFFFFFF),
    surfaceContainer = Color(0xFFFFFFFF),
    surfaceContainerHigh = Color(0xFFF7F9FD),
    surfaceContainerHighest = Color(0xFFE3E8F2),
    surfaceVariant = Color(0xFFE3E8F2),
    onSurfaceVariant = Color(0xFF5B6B84),
    outline = Color(0xFFC5CEE0),
    outlineVariant = Color(0xFFD6DCEA),
    error = Color(0xFFB3261E),
    onError = Color.White,
)

private val DarkColors = darkColorScheme(
    primary = Color(0xFFA8C7FA),
    onPrimary = Color(0xFF00315C),
    primaryContainer = Color(0xFF0842A0),
    onPrimaryContainer = Color(0xFFD7E3FF),
    secondary = Color(0xFF7FCFFF),
    background = Color(0xFF1B1B1B),
    onBackground = Color(0xFFF0F0F0),
    surface = Color(0xFF1B1B1B),
    onSurface = Color(0xFFF0F0F0),
    surfaceContainerLowest = Color(0xFF161616),
    surfaceContainerLow = Color(0xFF222222),
    surfaceContainer = Color(0xFF262626),
    surfaceContainerHigh = Color(0xFF2C2C2C),
    surfaceContainerHighest = Color(0xFF333333),
    surfaceVariant = Color(0xFF2E2E2E),
    onSurfaceVariant = Color(0xFF9A9A9A),
    outline = Color(0xFF424242),
    outlineVariant = Color(0xFF333333),
    error = Color(0xFFF87171),
    onError = Color(0xFF601410),
)

@Composable
fun TapSayTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    MaterialTheme(
        colorScheme = if (darkTheme) DarkColors else LightColors,
        content = content,
    )
}
