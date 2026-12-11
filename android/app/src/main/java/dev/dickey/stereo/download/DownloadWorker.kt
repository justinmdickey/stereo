package dev.dickey.stereo.download

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import androidx.core.app.NotificationCompat
import androidx.work.CoroutineWorker
import androidx.work.ForegroundInfo
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import coil3.SingletonImageLoader
import coil3.request.ImageRequest
import dev.dickey.stereo.MainActivity
import dev.dickey.stereo.R
import dev.dickey.stereo.StereoApp

/** Runs [DownloadSync] with a progress notification. WorkManager keeps it alive after the app is closed. */
class DownloadWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    private val container get() = (applicationContext as StereoApp).container
    private val nm get() = applicationContext.getSystemService(NotificationManager::class.java)

    override suspend fun getForegroundInfo(): ForegroundInfo = info("Syncing downloads", 0, 0)

    override suspend fun doWork(): Result {
        // Not allowed to start a foreground service right now (app in background, quota used): carry on without the notification.
        runCatching { setForeground(getForegroundInfo()) }
        val client = container.awaitClient() ?: return Result.success()
        val sync = DownloadSync(
            repo = container.downloads, client = client, http = container.http,
            onProgress = { done, total, title -> nm.notify(NOTIFICATION_ID, notification("Downloading ${done + 1} of $total", title, done, total)) },
            prefetchCover = { id, size ->
                // Same cache keys as CoverImage, so the screens find these covers offline.
                val url = client.coverArtUrl(id, size)
                SingletonImageLoader.get(applicationContext).execute(
                    ImageRequest.Builder(applicationContext).data(url).memoryCacheKey("cover:$id:$size").diskCacheKey("cover:$id:$size").build(),
                )
            },
        )
        return if (sync.run()) Result.success() else if (runAttemptCount < MAX_ATTEMPTS) Result.retry() else Result.failure()
    }

    private fun info(title: String, done: Int, total: Int) =
        ForegroundInfo(NOTIFICATION_ID, notification(title, "", done, total), ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)

    private fun notification(title: String, text: String, done: Int, total: Int): Notification {
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Downloads", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(
            applicationContext, 0, Intent(applicationContext, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(applicationContext, CHANNEL)
            .setSmallIcon(R.drawable.ic_download)
            .setContentTitle(title)
            .setContentText(text.ifEmpty { null })
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setProgress(total, done, total == 0)
            .addAction(0, "Cancel", WorkManager.getInstance(applicationContext).createCancelPendingIntent(id))
            .build()
    }

    private companion object {
        const val CHANNEL = "downloads"
        const val NOTIFICATION_ID = 42
        const val MAX_ATTEMPTS = 5
    }
}
