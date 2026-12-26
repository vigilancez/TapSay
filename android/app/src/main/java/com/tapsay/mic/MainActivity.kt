package com.tapsay.mic

import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.core.view.WindowCompat
import com.tapsay.mic.ui.EnStrings
import com.tapsay.mic.ui.LocalStrings
import com.tapsay.mic.ui.MainScreen
import com.tapsay.mic.ui.TapSayTheme
import com.tapsay.mic.ui.ZhStrings

class MainActivity : ComponentActivity() {
    private val viewModel: MainViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        // The phone is held in the hand while dictating; keep the panel awake
        // for as long as this screen is visible.
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

        setContent {
            val mode by viewModel.themeMode.collectAsStateWithLifecycle()
            val lang by viewModel.language.collectAsStateWithLifecycle()
            val dark = mode.isDark()
            val strings = if (lang.isEnglish()) EnStrings else ZhStrings
            // Status/navigation bar icons must flip with the app theme, not just the system one.
            LaunchedEffect(dark) {
                WindowCompat.getInsetsController(window, window.decorView).apply {
                    isAppearanceLightStatusBars = !dark
                    isAppearanceLightNavigationBars = !dark
                }
            }
            CompositionLocalProvider(LocalStrings provides strings) {
                TapSayTheme(darkTheme = dark) {
                    MainScreen(viewModel)
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }

    override fun onStop() {
        super.onStop()
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }
}
