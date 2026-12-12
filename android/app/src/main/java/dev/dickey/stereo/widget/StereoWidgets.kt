package dev.dickey.stereo.widget

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import kotlinx.coroutines.flow.MutableStateFlow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.ColorFilter
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.Image
import androidx.glance.ImageProvider
import androidx.glance.LocalContext
import androidx.glance.action.Action
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.action.actionSendBroadcast
import androidx.glance.appwidget.action.actionStartActivity
import androidx.glance.appwidget.appWidgetBackground
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.provideContent
import androidx.glance.background
import androidx.glance.layout.Alignment
import androidx.glance.layout.Box
import androidx.glance.layout.Column
import androidx.glance.layout.ContentScale
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxHeight
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.size
import androidx.glance.layout.width
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextStyle
import androidx.glance.unit.ColorProvider
import dev.dickey.stereo.MainActivity
import dev.dickey.stereo.R
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.Surface
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Track

/**
 * What the widgets draw, held in one place. Glance keeps a widget's session (and its composition) alive for a while and
 * does not call provideGlance again on every update, so the content must read this as state rather than once up front.
 */
object WidgetBus {
    class View(val model: WidgetModel, val cover256: Bitmap?, val cover512: Bitmap?)

    val state = MutableStateFlow<View?>(null)

    fun load(context: Context): View {
        val store = WidgetStore(context)
        val snap = store.load()
        val draw = WidgetCover.shouldDraw(store.coverFor(), snap.mediaId)
        return View(WidgetModel.from(snap), if (draw) store.cover(256) else null, if (draw) store.cover(512) else null)
    }

    fun refresh(context: Context) { state.value = load(context) }
}

/** 4x1 strip: small cover, title and artist, three buttons. */
class CompactWidget : GlanceAppWidget() {
    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val initial = WidgetBus.state.value ?: WidgetBus.load(context).also { WidgetBus.state.value = it }
        provideContent {
            val v by WidgetBus.state.collectAsState(initial)
            (v ?: initial).let { CompactContent(it.model, it.cover256) }
        }
    }
}

/** 3x3 card: big cover on top, then title, artist and the buttons. */
class LargeWidget : GlanceAppWidget() {
    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val initial = WidgetBus.state.value ?: WidgetBus.load(context).also { WidgetBus.state.value = it }
        provideContent {
            val v by WidgetBus.state.collectAsState(initial)
            (v ?: initial).let { LargeContent(it.model, it.cover512) }
        }
    }
}

private fun broadcast(context: Context, action: String): Action =
    actionSendBroadcast(Intent(action).setComponent(ComponentName(context, WidgetActionReceiver::class.java)))

private fun openNowPlaying(context: Context): Action =
    actionStartActivity(
        Intent(context, MainActivity::class.java)
            .putExtra(WidgetIntents.EXTRA_OPEN_NOW_PLAYING, true)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
    )

private fun color(c: androidx.compose.ui.graphics.Color) = ColorProvider(c)

@Composable
internal fun CompactContent(m: WidgetModel, cover: Bitmap?) {
    val ctx = LocalContext.current
    Row(
        modifier = GlanceModifier.fillMaxSize().appWidgetBackground().background(color(Surface)).cornerRadius(22.dp).padding(8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Cover(cover, GlanceModifier.size(54.dp).cornerRadius(8.dp).clickable(openNowPlaying(ctx)), 8)
        Spacer(GlanceModifier.width(10.dp))
        Column(modifier = GlanceModifier.defaultWeight().fillMaxHeight().clickable(openNowPlaying(ctx)), verticalAlignment = Alignment.CenterVertically) {
            Text(m.title, maxLines = 1, style = TextStyle(color = color(TextPrimary), fontSize = 14.sp, fontWeight = FontWeight.Bold))
            Text(m.subtitle, maxLines = 1, style = TextStyle(color = color(TextSecondary), fontSize = 12.sp))
        }
        Controls(ctx, m, button = 38)
    }
}

@Composable
internal fun LargeContent(m: WidgetModel, cover: Bitmap?) {
    val ctx = LocalContext.current
    Column(
        modifier = GlanceModifier.fillMaxSize().appWidgetBackground().background(color(Surface)).cornerRadius(22.dp).padding(10.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Cover(cover, GlanceModifier.fillMaxWidth().defaultWeight().cornerRadius(12.dp).clickable(openNowPlaying(ctx)), 12)
        Spacer(GlanceModifier.height(8.dp))
        Column(modifier = GlanceModifier.fillMaxWidth().clickable(openNowPlaying(ctx))) {
            Text(m.title, maxLines = 1, style = TextStyle(color = color(TextPrimary), fontSize = 15.sp, fontWeight = FontWeight.Bold))
            Text(m.subtitle, maxLines = 1, style = TextStyle(color = color(TextSecondary), fontSize = 12.sp))
        }
        Spacer(GlanceModifier.height(6.dp))
        Row(modifier = GlanceModifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) { Controls(ctx, m, button = 44) }
    }
}

@Composable
private fun Cover(bitmap: Bitmap?, modifier: GlanceModifier, @Suppress("UNUSED_PARAMETER") radius: Int) {
    if (bitmap != null) {
        Image(ImageProvider(bitmap), contentDescription = "Cover art", contentScale = ContentScale.Crop, modifier = modifier)
    } else {
        Box(modifier = modifier.background(color(Track)), contentAlignment = Alignment.Center) {
            Image(
                ImageProvider(R.drawable.ic_play), contentDescription = null, modifier = GlanceModifier.size(28.dp),
                colorFilter = ColorFilter.tint(color(TextSecondary)),
            )
        }
    }
}

@Composable
private fun Controls(ctx: Context, m: WidgetModel, button: Int) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        IconButton(R.drawable.ic_skip_previous, "Previous", broadcast(ctx, WidgetIntents.ACTION_PREVIOUS), button, filled = false)
        Spacer(GlanceModifier.width(2.dp))
        IconButton(if (m.showPause) R.drawable.ic_pause else R.drawable.ic_play, m.playDescription, broadcast(ctx, WidgetIntents.ACTION_PLAY_PAUSE), button, filled = true)
        Spacer(GlanceModifier.width(2.dp))
        IconButton(R.drawable.ic_skip_next, "Next", broadcast(ctx, WidgetIntents.ACTION_NEXT), button, filled = false)
    }
}

@Composable
private fun IconButton(icon: Int, description: String, action: Action, size: Int, filled: Boolean) {
    val bg = if (filled) GlanceModifier.size(size.dp).background(color(Accent)).cornerRadius((size / 2).dp) else GlanceModifier.size(size.dp)
    Box(modifier = bg.clickable(action), contentAlignment = Alignment.Center) {
        Image(
            ImageProvider(icon), contentDescription = description, modifier = GlanceModifier.size((size * 0.6).dp),
            colorFilter = ColorFilter.tint(color(if (filled) OnAccent else TextPrimary)),
        )
    }
}
