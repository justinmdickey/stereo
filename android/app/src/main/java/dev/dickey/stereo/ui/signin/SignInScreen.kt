package dev.dickey.stereo.ui.signin

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.ui.settings.ServerErrors
import dev.dickey.stereo.ui.settings.ServerField
import dev.dickey.stereo.ui.settings.ServerScreen
import dev.dickey.stereo.ui.settings.ServerStatus
import kotlinx.coroutines.launch

const val DEFAULT_SERVER = ""

/** First run: the same Server screen as Settings (same fields, button and errors), titled with the app name. */
@Composable
fun SignInScreen() {
    val auth = LocalContainer.current.auth
    val scope = rememberCoroutineScope()
    var server by remember { mutableStateOf(DEFAULT_SERVER) }
    var user by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var failed by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        ServerScreen(
            title = "Stereo", status = if (failed) ServerStatus.CantConnect else ServerStatus.NotSet, connecting = busy, error = error,
            fields = listOf(
                ServerField("Address", server, { server = it }, placeholder = "https://server.example.com", keyboard = KeyboardType.Uri),
                ServerField("Username", user, { user = it }),
                ServerField("Password", password, { password = it }, secret = true),
            ),
            onConnect = {
                if (!busy) {
                    busy = true; error = null
                    scope.launch {
                        // On success the session state flips and AppRoot swaps this screen out.
                        auth.signIn(server, user, password).onFailure { error = ServerErrors.describe(it, "Navidrome"); failed = true }
                        busy = false
                    }
                }
            },
        )
    }
}
