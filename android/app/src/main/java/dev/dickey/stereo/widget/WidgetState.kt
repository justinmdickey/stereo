package dev.dickey.stereo.widget

/** What the service last told the widget: the current song and whether it is playing. Plain data so it can be stored and tested. */
data class WidgetSnapshot(
    val mediaId: String? = null,
    val title: String = "",
    val artist: String = "",
    val playing: Boolean = false,
) {
    val hasSong: Boolean get() = mediaId != null && title.isNotBlank()
}

/** What the widget draws. Everything the layouts need to decide is decided here, so it can be unit tested without Android. */
data class WidgetModel(
    val title: String,
    val subtitle: String,
    val showPause: Boolean,
    val playDescription: String,
    val hasSong: Boolean,
) {
    companion object {
        const val EMPTY_TITLE = "Nothing playing"
        const val EMPTY_SUBTITLE = "Tap play to resume"

        fun from(s: WidgetSnapshot): WidgetModel =
            if (!s.hasSong) WidgetModel(EMPTY_TITLE, EMPTY_SUBTITLE, showPause = false, playDescription = "Play", hasSong = false)
            else WidgetModel(
                title = s.title,
                subtitle = s.artist.ifBlank { "Unknown artist" },
                showPause = s.playing,
                playDescription = if (s.playing) "Pause" else "Play",
                hasSong = true,
            )
    }
}

/** Decides whether a player change needs the widgets redrawn: only when something the widget shows changed. */
object WidgetDiff {
    fun needsUpdate(old: WidgetSnapshot?, new: WidgetSnapshot): Boolean = old != new

    /**
     * What to store for a player event. A player that has no song yet (a freshly started service, before the saved queue
     * is loaded) must not wipe the song the widget already shows: it keeps that song, paused.
     */
    fun accept(old: WidgetSnapshot?, new: WidgetSnapshot): WidgetSnapshot =
        if (!new.hasSong && old != null && old.hasSong) old.copy(playing = false) else new
}

/** Cover rules: a cover belongs to one song, a failed fetch never replaces a good one, and a cover of another song is never drawn. */
object WidgetCover {
    fun shouldFetch(storedFor: String?, current: String?): Boolean = current != null && storedFor != current
    fun shouldSave(fetched: Boolean): Boolean = fetched
    fun shouldDraw(storedFor: String?, current: String?): Boolean = current != null && storedFor == current
}

object WidgetIntents {
    const val ACTION_PLAY_PAUSE = "dev.dickey.stereo.widget.PLAY_PAUSE"
    const val ACTION_NEXT = "dev.dickey.stereo.widget.NEXT"
    const val ACTION_PREVIOUS = "dev.dickey.stereo.widget.PREVIOUS"
    const val EXTRA_OPEN_NOW_PLAYING = "dev.dickey.stereo.widget.OPEN_NOW_PLAYING"
}
