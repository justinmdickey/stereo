package dev.dickey.stereo.ui.mixes

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.data.LoadViewModel
import dev.dickey.stereo.data.MixInfo
import dev.dickey.stereo.ui.components.LoadView
import dev.dickey.stereo.ui.components.StereoIconButton
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.StereoIcons
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary

@Composable
fun MixesScreen(onBack: () -> Unit, onMix: (String) -> Unit) {
    val container = LocalContainer.current
    val vm = viewModel<LoadViewModel<List<MixInfo>>>(key = "mixes:${container.accountKey()}") {
        LoadViewModel { container.mixes.catalog() }
    }
    val state by vm.state.collectAsState()
    val built by container.mixes.built.collectAsState()

    Column(Modifier.fillMaxSize()) {
        StereoIconButton(StereoIcons.Back, "Back", onBack, Modifier.padding(start = 8.dp, top = 4.dp))
        LoadView(state, onRetry = vm::reload) { mixes ->
            val daily = mixes.filter { it.number != null }
            val smart = mixes.filter { it.number == null }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 20.dp, end = 20.dp, bottom = 16.dp)) {
                item {
                    Text("Mixes", fontSize = 30.sp, fontWeight = FontWeight.Bold, color = TextPrimary)
                    Text(
                        "Built from your library and what you play. New ones every morning.",
                        fontSize = 13.sp, color = TextMuted, modifier = Modifier.padding(top = 6.dp, bottom = 22.dp),
                    )
                }
                if (daily.isNotEmpty()) {
                    item { Heading("Daily mixes") }
                    item {
                        Column(Modifier.fillMaxWidth().padding(bottom = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            daily.chunked(3).forEach { rowMixes ->
                                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                    rowMixes.forEach { DailyTile(it, { onMix(it.id) }, Modifier.weight(1f)) }
                                    repeat(3 - rowMixes.size) { Box(Modifier.weight(1f)) {} }
                                }
                            }
                        }
                    }
                }
                if (smart.isNotEmpty()) {
                    item { Heading("From your history") }
                    items(smart.size) { i ->
                        val info = smart[i]
                        SmartRow(info, built[info.id]?.songs?.size, { onMix(info.id) })
                    }
                }
                if (mixes.isEmpty()) item { Text("No mixes yet. Play some music and they will show up here.", color = TextSecondary) }
            }
        }
    }
}

@Composable
private fun Heading(text: String) {
    Text(text.uppercase(), fontSize = 13.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 1.sp, color = TextMuted, modifier = Modifier.padding(bottom = 10.dp))
}

@Composable
private fun DailyTile(info: MixInfo, onClick: () -> Unit, modifier: Modifier) {
    Column(modifier.clickable(onClickLabel = "Open ${info.name}", onClick = onClick), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Box(Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(8.dp)).background(info.swatch.bgColor())) {
            Box(Modifier.size(60.dp).offset(x = 70.dp, y = (-14).dp).clip(CircleShape).background(info.swatch.fgColor()))
            Text(
                info.number.toString(), color = Accent, fontSize = 26.sp, fontWeight = FontWeight.Bold,
                modifier = Modifier.align(Alignment.BottomStart).padding(start = 8.dp, bottom = 6.dp),
            )
        }
        Text("${info.name}: ${info.tag.orEmpty()}", fontSize = 14.sp, color = TextSecondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun SmartRow(info: MixInfo, count: Int?, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 64.dp).clickable(onClickLabel = "Open ${info.name}", onClick = onClick),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(Modifier.size(56.dp).clip(RoundedCornerShape(6.dp)).background(info.swatch.bgColor()), contentAlignment = Alignment.Center) {
            info.icon?.let { Icon(it.vector(), contentDescription = null, tint = Accent, modifier = Modifier.size(24.dp)) }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(info.name, fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = TextPrimary, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(info.description, fontSize = 14.sp, color = TextMuted, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (count != null) Text("$count", fontSize = 14.sp, color = TextMuted)
    }
}
