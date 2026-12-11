package dev.dickey.stereo.widget

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import java.io.File

/**
 * The last state shown on the widgets, kept on disk so they still show the song when the app process is gone.
 * The cover is a small file of its own, never the URL: cover and stream URLs carry the auth token.
 */
class WidgetStore(private val context: Context) {
    private val prefs get() = context.getSharedPreferences("widget", Context.MODE_PRIVATE)
    private val coverFile get() = File(context.filesDir, "widget/cover.png")

    fun load(): WidgetSnapshot = prefs.let {
        WidgetSnapshot(it.getString("id", null), it.getString("title", "").orEmpty(), it.getString("artist", "").orEmpty(), it.getBoolean("playing", false))
    }

    fun save(s: WidgetSnapshot) {
        prefs.edit().putString("id", s.mediaId).putString("title", s.title).putString("artist", s.artist).putBoolean("playing", s.playing).commit()
    }

    /** Which song the stored cover belongs to. */
    fun coverFor(): String? = prefs.getString("cover_id", null)

    /** Saves the cover for [mediaId]. A null bitmap (failed fetch) changes nothing: the old file and its id stay. */
    fun saveCover(mediaId: String, bitmap: Bitmap?) {
        if (!WidgetCover.shouldSave(bitmap != null)) return
        runCatching {
            coverFile.parentFile?.mkdirs()
            coverFile.outputStream().use { bitmap!!.compress(Bitmap.CompressFormat.PNG, 100, it) }
            prefs.edit().putString("cover_id", mediaId).commit()
        }
    }

    /** The cover, decoded no larger than [maxPx] on a side (a widget's bitmap budget is small). */
    fun cover(maxPx: Int): Bitmap? = runCatching {
        if (!coverFile.exists()) return null
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(coverFile.path, bounds)
        var sample = 1
        while (bounds.outWidth / (sample * 2) >= maxPx) sample *= 2
        BitmapFactory.decodeFile(coverFile.path, BitmapFactory.Options().apply { inSampleSize = sample })
    }.getOrNull()
}
