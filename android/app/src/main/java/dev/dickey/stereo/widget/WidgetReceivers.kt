package dev.dickey.stereo.widget

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import dev.dickey.stereo.StereoApp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

class CompactWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = CompactWidget()
}

class LargeWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = LargeWidget()
}

/**
 * The widget's play/pause, previous and next buttons. It runs in the app process, which starts if it is dead: connecting
 * a MediaController binds (and so starts) the playback service, and the saved queue is loaded back in before the
 * command runs, so Play on a cold widget resumes the last queue exactly like the app does.
 */
class WidgetActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val action = intent.action ?: return
        val pending = goAsync()
        val playback = (context.applicationContext as StereoApp).container.playback
        playback.connect()
        playback.whenReady {
            playback.widgetCommand(action)
            pending.finish()
        }
        // If the service never connects (signed out, broken), do not hold the broadcast open for ever.
        CoroutineScope(Dispatchers.Default).launch { delay(8_000); runCatching { pending.finish() } }
    }
}
