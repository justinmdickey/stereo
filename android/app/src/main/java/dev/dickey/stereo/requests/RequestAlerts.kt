package dev.dickey.stereo.requests

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import dev.dickey.stereo.MainActivity
import dev.dickey.stereo.R
import dev.dickey.stereo.StereoApp
import dev.dickey.stereo.radio.ReadyAlert
import dev.dickey.stereo.radio.Requests
import dev.dickey.stereo.radio.pollRequestAlerts
import kotlinx.coroutines.CancellationException
import java.util.concurrent.TimeUnit

/** Opening an album from a "Ready" notification: [EXTRA_ALBUM] is the Navidrome id, [EXTRA_PLAY] also starts it. */
object RequestAlerts {
    const val EXTRA_ALBUM = "dev.dickey.stereo.request_album"
    const val EXTRA_PLAY = "dev.dickey.stereo.request_play"
    private const val CHANNEL = "requests"
    private const val PERIODIC = "requests-alerts"
    private const val ONCE = "requests-alerts-now"

    /** Turns the 15-minute poll on or off to match the setting. */
    fun schedule(context: Context, enabled: Boolean) {
        val wm = WorkManager.getInstance(context)
        if (!enabled) { wm.cancelUniqueWork(PERIODIC); wm.cancelUniqueWork(ONCE); return }
        val net = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()
        wm.enqueueUniquePeriodicWork(PERIODIC, ExistingPeriodicWorkPolicy.KEEP, PeriodicWorkRequestBuilder<RequestAlertWorker>(15, TimeUnit.MINUTES).setConstraints(net).build())
    }

    /** One poll now (the app came to the foreground); a poll already queued is kept. */
    fun pollNow(context: Context) {
        val net = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()
        WorkManager.getInstance(context).enqueueUniqueWork(ONCE, ExistingWorkPolicy.KEEP, OneTimeWorkRequestBuilder<RequestAlertWorker>().setConstraints(net).build())
    }

    fun canNotify(context: Context): Boolean =
        Build.VERSION.SDK_INT < 33 || ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    private fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT < 26) return
        val nm = context.getSystemService(NotificationManager::class.java)
        if (nm.getNotificationChannel(CHANNEL) == null) {
            nm.createNotificationChannel(NotificationChannel(CHANNEL, "Requests", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "When something you asked for can be played"
            })
        }
    }

    private fun albumIntent(context: Context, id: String, play: Boolean, code: Int): PendingIntent {
        val i = Intent(context, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .putExtra(EXTRA_ALBUM, id).putExtra(EXTRA_PLAY, play)
            .setAction("dev.dickey.stereo.OPEN_REQUEST_ALBUM_${if (play) "PLAY" else "OPEN"}")
        return PendingIntent.getActivity(context, code, i, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }

    /** "Ready: <album>" / "<artist> is in your library." with Play and Open album; a tap opens the album page. */
    fun post(context: Context, a: ReadyAlert) {
        if (!canNotify(context)) return
        ensureChannel(context)
        val code = a.navidromeId.hashCode()
        val n = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_check_circle)
            .setContentTitle(Requests.alertTitle(a))
            .setContentText(Requests.alertText(a))
            .setContentIntent(albumIntent(context, a.navidromeId, false, code * 2))
            .addAction(0, "Play", albumIntent(context, a.navidromeId, true, code * 2 + 1))
            .addAction(0, "Open album", albumIntent(context, a.navidromeId, false, code * 2))
            .setAutoCancel(true)
            .build()
        try { NotificationManagerCompat.from(context).notify("request:${a.navidromeId}", 1, n) } catch (_: SecurityException) {}
    }
}

/** Polls `GET /v1/requests` and posts one notification per album that became playable. Quiet on any failure; the next poll retries. */
class RequestAlertWorker(private val context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val container = (context.applicationContext as StereoApp).container
        if (!container.requestsPrefs.alertsEnabled) return Result.success()
        if (container.awaitClient() == null) return Result.success()
        val account = container.accountKey()
        return try {
            pollRequestAlerts(
                fetch = { container.radioApi.requests() },
                load = { container.requestsPrefs.lastAlertAt(account) },
                save = { container.requestsPrefs.setLastAlertAt(account, it) },
                post = { RequestAlerts.post(context, it) },
            )
            Result.success()
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            Result.success() // Lidarr off (503), server down, offline: try again at the next poll
        }
    }
}
