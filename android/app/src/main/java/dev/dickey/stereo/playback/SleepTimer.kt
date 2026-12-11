package dev.dickey.stereo.playback

/** What the Now Playing menu offers. Same five choices, same words, as the desktop app. */
enum class SleepChoice(val label: String, val minutes: Int?) {
    MIN_15("15 minutes", 15),
    MIN_30("30 minutes", 30),
    MIN_45("45 minutes", 45),
    MIN_60("60 minutes", 60),
    END_OF_SONG("End of song", null),
}

/** A running timer: [endAtMs] on the elapsed-realtime clock for the minutes ones, [endOfSong] for the other. */
data class SleepTimerState(val endAtMs: Long? = null, val endOfSong: Boolean = false) {
    val active: Boolean get() = endAtMs != null || endOfSong
}

object SleepTimerText {
    const val OFF = "Sleep timer off"
    const val FIRED = "Sleep timer: paused"
    const val TURN_OFF = "Turn off timer"

    fun set(choice: SleepChoice): String =
        if (choice == SleepChoice.END_OF_SONG) "Sleep timer set: end of song" else "Sleep timer set: ${choice.label}"

    /** "12 min left" under a minute "less than a minute left"; or "end of song". */
    fun status(state: SleepTimerState, nowMs: Long): String = when {
        state.endOfSong -> "end of song"
        state.endAtMs != null -> {
            val left = (state.endAtMs - nowMs).coerceAtLeast(0)
            val min = (left + 59_999) / 60_000 // rounds up, so 0:30 left reads "1 min left"
            if (left < 1) "less than a minute left" else "$min min left"
        }
        else -> ""
    }
}
