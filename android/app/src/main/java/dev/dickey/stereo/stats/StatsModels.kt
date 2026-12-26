package dev.dickey.stereo.stats

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

// JSON shapes per stats/stereo_stats/app.py, stats.py and wrapped.py. Everything the server may leave out is nullable
// or defaulted, so an older or newer server never breaks decoding.

/** One shared Json for reading and writing stats data (events are written without nulls). */
val StatsJson = Json { ignoreUnknownKeys = true; explicitNulls = false; coerceInputValues = true; encodeDefaults = true }

// ---- play events (docs/stats-design.md 2.4) ----

@Serializable
data class StatsContext(val type: String, val id: String? = null, val name: String? = null)

@Serializable
data class StatsSnapshot(
    val title: String? = null,
    val artist: String? = null,
    val artists: List<String> = emptyList(),
    val album: String? = null,
    @SerialName("album_artist") val albumArtist: String? = null,
    @SerialName("album_id") val albumId: String? = null,
    @SerialName("artist_id") val artistId: String? = null,
    val year: Int? = null,
    val genres: List<String> = emptyList(),
    @SerialName("duration_ms") val durationMs: Long? = null,
)

/** One listen. [msPlayed] and [endReason] are updated while it plays; everything else is fixed when the song starts. */
@Serializable
data class StatsEvent(
    val id: String,
    @SerialName("track_id") val trackId: String,
    /** UTC ISO time, seconds: "2026-12-07T21:46:12Z". */
    @SerialName("started_at") val startedAt: String,
    @SerialName("tz_offset_min") val tzOffsetMin: Int,
    @SerialName("ms_played") val msPlayed: Long,
    @SerialName("duration_ms") val durationMs: Long? = null,
    @SerialName("end_reason") val endReason: String? = null,
    val context: StatsContext? = null,
    val shuffle: Boolean = false,
    val offline: Boolean = false,
    val client: String = "Stereo Android",
    @SerialName("app_version") val appVersion: String = "",
    val snapshot: StatsSnapshot? = null,
)

/** The server's reply to a batch: every id in any list is finished (rejected = a definitive no). */
@Serializable
data class PlaysReply(
    val accepted: List<String> = emptyList(),
    val duplicate: List<String> = emptyList(),
    val dropped: List<String> = emptyList(),
    val rejected: List<RejectedPlay> = emptyList(),
) {
    fun doneIds(): Set<String> = (accepted + duplicate + dropped + rejected.mapNotNull { it.id }).toSet()
}

@Serializable
data class RejectedPlay(val id: String? = null, val reason: String? = null)

// ---- stats ----

@Serializable
data class Totals(val ms: Long = 0, val plays: Int = 0, val songs: Int = 0, val artists: Int = 0, val albums: Int = 0, @SerialName("active_days") val activeDays: Int = 0)

@Serializable
data class Delta(val previous: Long = 0, val change: Long = 0, val pct: Double? = null)

@Serializable
data class Deltas(val ms: Delta? = null, val plays: Delta? = null)

@Serializable
data class ActivityPoint(val key: String, val minutes: Int = 0, val plays: Int = 0)

@Serializable
data class Activity(val granularity: String = "day", val series: List<ActivityPoint> = emptyList())

/** A ranked song, album, artist (genres use [GenreItem]). Songs fill title/artist/album; albums and artists fill name. */
@Serializable
data class RankedItem(
    val id: Long? = null,
    val title: String? = null,
    val name: String? = null,
    val artist: String? = null,
    val album: String? = null,
    val variant: String? = null,
    val plays: Int = 0,
    val ms: Long = 0,
    val rank: Int? = null,
    @SerialName("previous_rank") val previousRank: Int? = null,
    @SerialName("nd_song_id") val ndSongId: String? = null,
    @SerialName("nd_album_id") val ndAlbumId: String? = null,
    @SerialName("nd_artist_id") val ndArtistId: String? = null,
    @SerialName("in_library") val inLibrary: Boolean = false,
) {
    val label: String get() = (title ?: name).orEmpty()
}

@Serializable
data class GenreItem(val name: String, val plays: Double = 0.0, val ms: Long = 0, val share: Double = 0.0, val rank: Int? = null)

@Serializable
data class DecadeShare(val decade: Int, val plays: Int = 0, val share: Double = 0.0)

@Serializable
data class Decades(val decades: List<DecadeShare> = emptyList(), @SerialName("top_year") val topYear: Int? = null)

@Serializable
data class ClockData(
    val grid: List<List<Int>> = emptyList(),
    @SerialName("busiest_hour") val busiestHour: Int? = null,
    @SerialName("busiest_weekday") val busiestWeekday: Int? = null,
)

@Serializable
data class Streaks(
    val current: Int = 0,
    val longest: Int = 0,
    @SerialName("longest_from") val longestFrom: String? = null,
    @SerialName("longest_to") val longestTo: String? = null,
)

@Serializable data class DayMinutes(val day: String, val minutes: Int = 0)
@Serializable data class DayPlays(val day: String, val plays: Int = 0)
@Serializable data class LatestNight(val day: String, val time: String)
@Serializable data class MostReplayed(val day: String, @SerialName("track_id") val trackId: Long? = null, val title: String? = null, val artist: String? = null, val plays: Int = 0)

@Serializable
data class Records(
    @SerialName("biggest_day") val biggestDay: DayMinutes? = null,
    @SerialName("most_plays_day") val mostPlaysDay: DayPlays? = null,
    @SerialName("latest_night") val latestNight: LatestNight? = null,
    @SerialName("most_replayed") val mostReplayed: MostReplayed? = null,
)

@Serializable
data class RepeatItem(val id: Long? = null, val title: String? = null, val artist: String? = null, val plays: Int = 0, @SerialName("nd_song_id") val ndSongId: String? = null)

@Serializable
data class NewArtist(
    val id: Long? = null, val name: String = "", val plays: Int = 0,
    @SerialName("first_day") val firstDay: String? = null, @SerialName("nd_artist_id") val ndArtistId: String? = null,
)

@Serializable
data class NewToYou(val count: Int = 0, val artists: List<NewArtist> = emptyList())

@Serializable
data class SkippedSong(val id: Long? = null, val title: String? = null, val artist: String? = null, val skipped: Int = 0, val started: Int = 0)

@Serializable
data class Skips(
    val started: Int = 0, val finished: Int = 0, val skipped: Int = 0,
    @SerialName("finished_share") val finishedShare: Double = 0.0,
    @SerialName("most_skipped") val mostSkipped: List<SkippedSong> = emptyList(),
)

@Serializable
data class ShareItem(val name: String, val plays: Int = 0, val share: Double = 0.0)

@Serializable
data class HowYouListen(
    val plays: Int = 0,
    val context: List<ShareItem> = emptyList(),
    val device: List<ShareItem> = emptyList(),
    @SerialName("shuffle_share") val shuffleShare: Double = 0.0,
    @SerialName("offline_share") val offlineShare: Double = 0.0,
)

@Serializable
data class Top50(
    val songs: List<RankedItem> = emptyList(),
    val artists: List<RankedItem> = emptyList(),
    val albums: List<RankedItem> = emptyList(),
    val genres: List<GenreItem> = emptyList(),
)

@Serializable
data class Summary(
    val range: String = "",
    val from: String = "",
    val to: String = "",
    @SerialName("generated_at") val generatedAt: Long = 0,
    val totals: Totals = Totals(),
    val empty: Boolean = false,
    @SerialName("history_starts") val historyStarts: String? = null,
    val deltas: Deltas? = null,
    val activity: Activity = Activity(),
    @SerialName("top_artists") val topArtists: List<RankedItem> = emptyList(),
    @SerialName("top_songs") val topSongs: List<RankedItem> = emptyList(),
    @SerialName("top_albums") val topAlbums: List<RankedItem> = emptyList(),
    @SerialName("top_genres") val topGenres: List<GenreItem> = emptyList(),
    val decades: Decades = Decades(),
    val early: Boolean = false,
    val clock: ClockData = ClockData(),
    val streaks: Streaks = Streaks(),
    val records: Records = Records(),
    @SerialName("on_repeat") val onRepeat: List<RepeatItem> = emptyList(),
    @SerialName("new_to_you") val newToYou: NewToYou? = null,
    val skips: Skips? = null,
    @SerialName("how_you_listen") val howYouListen: HowYouListen? = null,
    /** Only in the bundle: the first 50 of each list. */
    val top50: Top50? = null,
)

@Serializable
data class Bundle(
    val etag: String = "",
    @SerialName("generated_at") val generatedAt: Long = 0,
    val ranges: Map<String, Summary> = emptyMap(),
)

@Serializable
data class TopPage(
    val range: String = "",
    val from: String = "",
    val to: String = "",
    val kind: String = "",
    val sort: String? = null,
    @SerialName("has_previous") val hasPrevious: Boolean = false,
    val total: Int = 0,
    val items: List<RankedItem> = emptyList(),
    /** Genres come in their own shape. */
    val genres: List<GenreItem> = emptyList(),
)

@Serializable
data class Coverage(
    @SerialName("first_play_day") val firstPlayDay: String? = null,
    @SerialName("last_play_day") val lastPlayDay: String? = null,
    @SerialName("plays_per_source") val playsPerSource: Map<String, Int> = emptyMap(),
    val spotify: String = "none",
    /** The server understands `spotify=0` (it came with the setting). */
    @SerialName("spotify_switch") val spotifySwitch: Boolean = false,
    @SerialName("spotify_last_run") val spotifyLastRun: Long? = null,
    @SerialName("navidrome_last_run") val navidromeLastRun: Long? = null,
    @SerialName("pending_rematch") val pendingRematch: Int = 0,
)

@Serializable
data class MonthPoint(val month: String, val plays: Int = 0, val minutes: Int = 0)

@Serializable
data class ItemRank(val year: Int, val rank: Int? = null)

@Serializable
data class ItemDetail(
    val kind: String = "",
    val id: Long = 0,
    val name: String = "",
    val range: String = "",
    @SerialName("first_play") val firstPlay: String? = null,
    @SerialName("last_play") val lastPlay: String? = null,
    @SerialName("plays_all_time") val playsAllTime: Int = 0,
    @SerialName("ms_all_time") val msAllTime: Long = 0,
    @SerialName("by_month") val byMonth: List<MonthPoint> = emptyList(),
    @SerialName("top_songs") val topSongs: List<RepeatItem> = emptyList(),
    @SerialName("rank_history") val rankHistory: List<ItemRank> = emptyList(),
)

// ---- Wrapped ----

@Serializable
data class WrappedYear(val year: Int, val minutes: Int = 0, val plays: Int = 0, val ready: Boolean = false, val current: Boolean = false)

@Serializable
data class WrappedMonth(val month: String, val minutes: Int = 0, val plays: Int = 0)

@Serializable
data class WrappedList(
    val years: List<WrappedYear> = emptyList(),
    val months: List<WrappedMonth> = emptyList(),
    @SerialName("current_year_ready") val currentYearReady: Boolean = false,
)

@Serializable data class BestMonth(val month: String, val plays: Int = 0)
@Serializable data class LongestStreak(val days: Int = 0, val from: String? = null, val to: String? = null)

@Serializable
data class Comeback(val id: Long? = null, val name: String = "", val plays: Int = 0)

/** One card of a deck. [type] says which fields are filled; the app draws what it gets. */
@Serializable
data class WrappedCard(
    val type: String,
    val year: Int? = null,
    val month: String? = null,
    val minutes: Int = 0,
    val days: Double = 0.0,
    val hours: Double = 0.0,
    val plays: Int = 0,
    val months: List<MonthPoint>? = null,
    @SerialName("biggest_month") val biggestMonth: String? = null,
    val artist: RankedItem? = null,
    val next: List<RankedItem> = emptyList(),
    @SerialName("number_one_months") val numberOneMonths: Int? = null,
    @SerialName("months_in_year") val monthsInYear: Int? = null,
    val songs: List<RankedItem> = emptyList(),
    val artists: List<RankedItem> = emptyList(),
    val albums: List<RankedItem> = emptyList(),
    @SerialName("number_one_best_month") val numberOneBestMonth: BestMonth? = null,
    val genres: List<GenreItem> = emptyList(),
    val decades: List<DecadeShare> = emptyList(),
    @SerialName("top_year") val topYear: Int? = null,
    val grid: List<List<Int>> = emptyList(),
    @SerialName("busiest_hour") val busiestHour: Int? = null,
    @SerialName("busiest_weekday") val busiestWeekday: Int? = null,
    val read: String? = null,
    @SerialName("latest_night") val latestNight: LatestNight? = null,
    @SerialName("longest_streak") val longestStreak: LongestStreak? = null,
    @SerialName("biggest_day") val biggestDay: DayMinutes? = null,
    @SerialName("most_plays_day") val mostPlaysDay: DayPlays? = null,
    @SerialName("most_replayed") val mostReplayed: MostReplayed? = null,
    @SerialName("new_artists") val newArtists: Int? = null,
    val stuck: NewArtist? = null,
    @SerialName("first_play") val firstPlay: String? = null,
    val comeback: Comeback? = null,
    val skips: Skips? = null,
    val listen: HowYouListen? = null,
    @SerialName("top_album") val topAlbum: RankedItem? = null,
    @SerialName("top_artists") val topArtists: List<RankedItem> = emptyList(),
    @SerialName("top_songs") val topSongs: List<RankedItem> = emptyList(),
    @SerialName("top_genre") val topGenre: String? = null,
)

@Serializable
data class WrappedDeck(
    val period: String = "",
    val kind: String = "year",
    val from: String = "",
    val to: String = "",
    val ready: Boolean = false,
    val cards: List<WrappedCard> = emptyList(),
)
