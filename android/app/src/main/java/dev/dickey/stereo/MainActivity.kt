package dev.dickey.stereo

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import android.graphics.drawable.ColorDrawable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.graphics.toArgb
import dev.dickey.stereo.ui.theme.ThemeState
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.core.content.ContextCompat
import dev.dickey.stereo.data.SessionState
import dev.dickey.stereo.ui.shell.MainShell
import dev.dickey.stereo.ui.signin.SignInScreen
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.StereoTheme

class MainActivity : ComponentActivity() {
    private val notificationPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    override fun onStart() {
        super.onStart()
        (application as StereoApp).container.playback.onForeground()
        (application as StereoApp).container.updates.onAppForeground()
        // Ready alerts: one poll whenever the app comes to the foreground (the 15-minute one is scheduled in onCreate).
        if ((application as StereoApp).container.requestsPrefs.alertsEnabled) dev.dickey.stereo.requests.RequestAlerts.pollNow(this)
    }

    override fun onStop() {
        (application as StereoApp).container.playback.onBackground()
        (application as StereoApp).container.updates.onAppBackground()
        super.onStop()
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleWidgetIntent(intent)
    }

    private fun handleWidgetIntent(intent: android.content.Intent?) {
        intent?.getStringExtra(dev.dickey.stereo.requests.RequestAlerts.EXTRA_ALBUM)?.let { id ->
            (application as StereoApp).container.openAlbum.value =
                dev.dickey.stereo.AppContainer.OpenAlbum(id, intent.getBooleanExtra(dev.dickey.stereo.requests.RequestAlerts.EXTRA_PLAY, false))
            intent.removeExtra(dev.dickey.stereo.requests.RequestAlerts.EXTRA_ALBUM)
        }
        if (intent?.getBooleanExtra(dev.dickey.stereo.widget.WidgetIntents.EXTRA_OPEN_NOW_PLAYING, false) == true) {
            (application as StereoApp).container.openNowPlaying.value = true
            intent.removeExtra(dev.dickey.stereo.widget.WidgetIntents.EXTRA_OPEN_NOW_PLAYING)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val container = (application as StereoApp).container
        container.playback.connect()
        handleWidgetIntent(intent)
        dev.dickey.stereo.requests.RequestAlerts.schedule(this, container.requestsPrefs.alertsEnabled)
        // The playback notification needs this on Android 13+; declining only hides the notification.
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)

        setContent {
            val dark = ThemeState.isDark
            val ground = Background.toArgb()
            // System bar icons and the window behind the first frame follow the theme (dark icons on the light ground).
            DisposableEffect(dark, ground) {
                val bars = SystemBarStyle.auto(android.graphics.Color.TRANSPARENT, android.graphics.Color.TRANSPARENT) { dark }
                enableEdgeToEdge(statusBarStyle = bars, navigationBarStyle = bars)
                window.setBackgroundDrawable(ColorDrawable(ground))
                onDispose { }
            }
            CompositionLocalProvider(LocalContainer provides container) {
                StereoTheme { AppRoot() }
            }
        }
    }
}

/** Black while the session loads, the sign-in form when signed out, the app when signed in. */
@Composable
private fun AppRoot() {
    val session by LocalContainer.current.sessionState.collectAsState()
    Box(Modifier.fillMaxSize().background(Background)) {
        when (session) {
            SessionState.Loading -> {}
            SessionState.SignedOut -> SignInScreen()
            is SessionState.SignedIn -> MainShell()
        }
    }
}
