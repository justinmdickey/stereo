package dev.dickey.stereo.ui.radio

import dev.dickey.stereo.ui.theme.Track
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
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.radio.ChatLine
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary

/** Quick request chips from the mockup; tapping one calls in with its label. */
private val quickRequests = listOf("More like this", "Less like this", "Pick it up", "Slow it down", "Surprise me", "Only favourites")

/** The on-air chat bubble background (station side). */
private val StationBubble: Color @Composable get() = Raised

/** Quick-chip and text-field border. */
private val SheetHairline: Color @Composable get() = Track

/** The "Call the station" sheet: the chat so far, quick requests, and a text field to say more. */
@OptIn(ExperimentalLayoutApi::class, androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
fun CallInSheet(onDismiss: () -> Unit) {
    val container = LocalContainer.current
    val radio by container.radio.state.collectAsState()
    var text by rememberSaveable { mutableStateOf("") }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        containerColor = Raised,
        shape = RoundedCornerShape(topStart = 18.dp, topEnd = 18.dp),
    ) {
        Column(
            Modifier.fillMaxWidth().imePadding().padding(horizontal = 20.dp),
            verticalArrangement = Arrangement.spacedBy(18.dp),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Call the station", fontSize = 24.sp, fontWeight = FontWeight.Bold, color = TextPrimary, letterSpacing = (-0.5).sp)
                Text(
                    "Tell the DJ what you're in the mood for, or what to stop playing. It changes what comes next.",
                    fontSize = 13.sp, color = TextMuted, lineHeight = 18.sp,
                )
            }

            // The chat scrolls inside a capped box so the requests and text field stay on screen; it follows new lines.
            val chatScroll = rememberScrollState()
            LaunchedEffect(radio.chat.size) { chatScroll.animateScrollTo(chatScroll.maxValue) }
            Column(
                verticalArrangement = Arrangement.spacedBy(10.dp),
                modifier = Modifier.fillMaxWidth().heightIn(max = 320.dp).verticalScroll(chatScroll),
            ) {
                radio.chat.forEach { line -> Bubble(line) }
            }

            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("QUICK REQUESTS", fontSize = 11.sp, fontWeight = FontWeight.SemiBold, color = TextMuted, letterSpacing = 0.9.sp)
                FlowRow(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    quickRequests.forEach { label ->
                        Box(
                            Modifier.height(34.dp).border(1.dp, SheetHairline, RoundedCornerShape(17.dp))
                                .clickable { container.radio.callIn(label) }
                                .padding(horizontal = 14.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(label, fontSize = 13.sp, color = TextPrimary)
                        }
                    }
                }
            }

            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(
                    value = text, onValueChange = { text = it }, singleLine = true,
                    placeholder = { Text("Something upbeat, but no country…") },
                    modifier = Modifier.weight(1f),
                    shape = RoundedCornerShape(26.dp),
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = SheetHairline, unfocusedBorderColor = SheetHairline,
                    ),
                )
                Box(
                    Modifier.size(52.dp).clip(CircleShape).background(Accent)
                        .clickable {
                            if (text.isNotBlank()) {
                                container.radio.callIn(text)
                                text = ""
                            }
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(RadioIcons.Send, contentDescription = "Send", modifier = Modifier.size(22.dp), tint = OnAccent)
                }
            }
            Spacer(Modifier.height(8.dp))
        }
    }
}

/** One chat line: the listener's call-in sits right on the accent bubble, the station's reply left on a dark one. */
@Composable
private fun Bubble(line: ChatLine) {
    Box(Modifier.fillMaxWidth(), contentAlignment = if (line.fromListener) Alignment.CenterEnd else Alignment.CenterStart) {
        Text(
            line.text,
            modifier = Modifier.fillMaxWidth(0.82f)
                .clip(RoundedCornerShape(16.dp))
                .background(if (line.fromListener) Accent else StationBubble)
                .padding(horizontal = 14.dp, vertical = 10.dp),
            fontSize = 14.sp, lineHeight = 20.sp,
            color = if (line.fromListener) OnAccent else TextPrimary,
        )
    }
}
