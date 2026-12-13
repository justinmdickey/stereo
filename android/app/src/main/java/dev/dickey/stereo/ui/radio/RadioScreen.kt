package dev.dickey.stereo.ui.radio

import dev.dickey.stereo.ui.theme.IconInk
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.AccentDim
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.AppContainer
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.data.QueueEntry
import dev.dickey.stereo.radio.RadioSession
import dev.dickey.stereo.ui.components.CoverImage
import dev.dickey.stereo.ui.components.SongThumb
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Track
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** The mic, phone and send icons from the Radio mockups, built the same way as [StereoIcons]. */
internal object RadioIcons {
    private fun line(path: String): ImageVector =
        ImageVector.Builder(defaultWidth = 24.dp, defaultHeight = 24.dp, viewportWidth = 24f, viewportHeight = 24f)
            .addPath(
                pathData = addPathNodes(path),
                fill = null,
                stroke = SolidColor(IconInk),
                strokeLineWidth = 2f,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            )
            .build()

    /** The mic from the "DJ break" tile. */
    val Mic = line("M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM5 11a7 7 0 0 0 14 0M12 18v3")

    /** The receiver from the Call in pill. */
    val Phone = line(
        "M22 16.9v3a2 2 0 0 1-2.2 2 19.8 19.8 0 0 1-8.6-3.1 19.5 19.5 0 0 1-6-6A19.8 19.8 0 0 1 2.1 4.2" +
            " 2 2 0 0 1 4.1 2h3a2 2 0 0 1 2 1.7c.1.9.4 1.8.7 2.7a2 2 0 0 1-.5 2.1L8 9.8a16 16 0 0 0 6 6" +
            "l1.3-1.3a2 2 0 0 1 2.1-.5c.9.3 1.8.6 2.7.7a2 2 0 0 1 1.7 2z",
    )

    /** The send arrow next to the call-in text field. */
    val Send = line("M22 2L11 13M22 2l-7 20-4-9-9-4z")
}

/** The "more <name>" accent chip border from the mockup: the accent dimmed over the ground. */
private val ChipAccentBorder: Color @Composable get() = AccentDim

@Composable
fun RadioScreen() {
    val container = LocalContainer.current
    val radio by container.radio.state.collectAsState()
    val player by container.playback.state.collectAsState()
    // If playback moved to another source without a transition (played an album directly), the station is off.
    LaunchedEffect(player.source) { container.radio.refreshActive() }
    var callIn by rememberSaveable { mutableStateOf(false) }

    if (!radio.active) {
        StartScreen(container, radio.loading, radio.error)
    } else {
        OnAirScreen(container, player.title, player.artist, player.coverArt, player.mediaId, onCallIn = { callIn = true })
    }
    if (callIn) CallInSheet(onDismiss = { callIn = false })
}

@Composable
private fun StartScreen(container: AppContainer, loading: Boolean, error: String?) {
    var vibe by rememberSaveable { mutableStateOf("") }
    Column(
        Modifier.fillMaxSize().padding(horizontal = 20.dp),
        verticalArrangement = Arrangement.Center,
    ) {
        Text(RadioSession.STATION_NAME, fontSize = 30.sp, fontWeight = FontWeight.Bold, color = TextPrimary, letterSpacing = (-0.6).sp)
        Spacer(Modifier.height(6.dp))
        Text("An endless station built from your library. Tell it the vibe.", fontSize = 14.sp, color = TextSecondary, lineHeight = 20.sp)
        Spacer(Modifier.height(20.dp))
        OutlinedTextField(
            value = vibe, onValueChange = { vibe = it }, singleLine = true,
            placeholder = { Text("An artist, a genre, or a mood") }, modifier = Modifier.fillMaxWidth(),
        )
        Text(
            "Name an artist and you'll hear them plus artists like them. Leave it empty for a mix of your favourites.",
            fontSize = 14.sp, color = TextMuted, lineHeight = 20.sp, modifier = Modifier.padding(top = 6.dp),
        )
        Spacer(Modifier.height(16.dp))
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Button(
                onClick = { container.radio.start(vibe, fresh = true) }, enabled = !loading,
                modifier = Modifier.height(44.dp),
                colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = OnAccent),
            ) {
                if (loading) CircularProgressIndicator(Modifier.size(18.dp), color = OnAccent, strokeWidth = 2.dp)
                else Text("Start new station", fontWeight = FontWeight.SemiBold)
            }
            val hasSaved by produceState(false) { value = container.radio.hasSavedStation() }
            if (hasSaved && !loading) {
                Text(
                    "Resume last station", fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = AccentText,
                    modifier = Modifier.clickable { container.radio.start(null, fresh = false) }.padding(vertical = 10.dp),
                )
            }
        }
        if (error != null) {
            Text(error, fontSize = 13.sp, color = TextSecondary, modifier = Modifier.padding(top = 12.dp))
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun OnAirScreen(
    container: AppContainer,
    title: String,
    artist: String,
    coverArt: String?,
    mediaId: String?,
    onCallIn: () -> Unit,
) {
    val radio by container.radio.state.collectAsState()
    val rules = radio.rules
    Column(Modifier.fillMaxSize().background(Background).verticalScroll(rememberScrollState())) {
        Column(Modifier.padding(start = 20.dp, end = 20.dp, top = 24.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Box(Modifier.size(7.dp).clip(CircleShape).background(AccentText))
                    Text("ON AIR", fontSize = 13.sp, fontWeight = FontWeight.Bold, color = AccentText, letterSpacing = 1.3.sp)
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(radio.title ?: RadioSession.STATION_NAME, fontSize = 30.sp, fontWeight = FontWeight.Bold, color = TextPrimary, letterSpacing = (-0.6).sp, modifier = Modifier.weight(1f))
                    // Back to the start screen to tune a different station; the music keeps playing meanwhile.
                    Text(
                        "New station", fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = AccentText,
                        modifier = Modifier.clickable { container.radio.stop() }.padding(8.dp),
                    )
                }
            }

            // Tonight's vibe (a seeded station has none)
            if (radio.title == null) Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(Raised).padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("TONIGHT'S VIBE", fontSize = 11.sp, fontWeight = FontWeight.SemiBold, color = TextMuted, letterSpacing = 0.9.sp, modifier = Modifier.weight(1f))
                    Text("Change", fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = AccentText, modifier = Modifier.clickable { onCallIn() })
                }
                if (!radio.vibe.isNullOrBlank()) {
                    Text(radio.vibe!!, fontSize = 17.sp, fontWeight = FontWeight.SemiBold, color = TextPrimary, lineHeight = 23.sp)
                }
                val chips = chipLabels(rules)
                if (chips.isNotEmpty()) {
                    FlowRow(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        chips.forEach { (label, accent) ->
                            Chip(label, if (accent) AccentText else TextSecondary, if (accent) ChipAccentBorder else Track)
                        }
                    }
                }
            }

            // Now playing
            Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                CoverImage(coverArt, Modifier.size(96.dp))
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("NOW PLAYING", fontSize = 11.sp, color = TextMuted, letterSpacing = 0.9.sp)
                    Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = TextPrimary)
                    Text(artist, maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 13.sp, color = TextSecondary)
                    val reason = mediaId?.let { radio.reasons[it] }
                    if (reason != null) {
                        Text(reason, maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 14.sp, color = AccentText)
                    }
                }
            }

            // Coming up
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text("COMING UP", fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = TextMuted, letterSpacing = 1.sp, modifier = Modifier.padding(bottom = 6.dp))
                val queueVersion by container.playback.queueVersion.collectAsState()
                val index = remember(queueVersion, mediaId) { container.playback.currentIndex() }
                val upcoming = container.playback.queue.drop(index + 1).take(5)
                upcoming.forEach { entry ->
                    if (entry.id.startsWith("dj:")) {
                        UpcomingDjRow(entry, radio.djTexts[entry.id])
                    } else {
                        UpcomingSongRow(entry, radio.reasons[entry.id])
                    }
                }
            }
        }

        // Call in + skip
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                Modifier.weight(1f).height(52.dp).clip(RoundedCornerShape(26.dp)).background(Accent).clickable(onClick = onCallIn),
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(RadioIcons.Phone, contentDescription = null, modifier = Modifier.size(20.dp), tint = Background)
                Text("Call in", fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = Background)
            }
            Box(
                Modifier.size(52.dp).clip(CircleShape).border(1.dp, Track).clickable { container.playback.next() },
                contentAlignment = Alignment.Center,
            ) {
                Icon(StereoIcons.Next, contentDescription = "Skip", modifier = Modifier.size(20.dp), tint = TextPrimary)
            }
        }
    }
}

@Composable
private fun UpcomingDjRow(entry: QueueEntry, text: String?) {
    Row(Modifier.fillMaxWidth().height(50.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(40.dp).clip(RoundedCornerShape(4.dp)).background(AccentDim), contentAlignment = Alignment.Center) {
            Icon(RadioIcons.Mic, contentDescription = null, modifier = Modifier.size(18.dp), tint = AccentText)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(entry.title, maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 14.sp, fontWeight = FontWeight.Medium, color = AccentText)
            if (!text.isNullOrBlank()) {
                Text(text, maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 14.sp, color = TextMuted)
            }
        }
    }
}

@Composable
private fun UpcomingSongRow(entry: QueueEntry, reason: String?) {
    Row(Modifier.fillMaxWidth().height(50.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        SongThumb(entry.coverArt)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(entry.title, maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 14.sp, fontWeight = FontWeight.Medium, color = TextPrimary)
            Text(
                buildAnnotatedString {
                    append(entry.artist)
                    if (reason != null) {
                        append(" · ")
                        withStyle(SpanStyle(color = AccentText)) { append(reason) }
                    }
                },
                maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = 14.sp, color = TextMuted,
            )
        }
    }
}

/** Pill chip from the mockup: 26 dp high, 13 dp corners, colored border and text. */
@Composable
private fun Chip(label: String, fg: Color, border: Color) {
    Box(
        Modifier.height(26.dp).border(1.dp, border, RoundedCornerShape(13.dp)).padding(horizontal = 10.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, fontSize = 14.sp, color = fg)
    }
}

/** Vibe chips from the station rules: "more <name>" for included artists, "no <name>" for excluded genres/artists. */
private fun chipLabels(rules: JsonObject?): List<Pair<String, Boolean>> =
    rules?.let {
        it.stringList("include_artists").map { name -> "more $name" to true } +
            it.stringList("genres").map { name -> name.lowercase() to true } +
            (it.stringList("exclude_genres") + it.stringList("exclude_artists")).map { name -> "no $name" to false }
    } ?: emptyList()

private fun JsonObject.stringList(key: String): List<String> =
    (this[key] as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.content } ?: emptyList()
