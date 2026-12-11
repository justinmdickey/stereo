package dev.dickey.stereo.download

import androidx.room.Dao
import androidx.room.Database
import androidx.room.Entity
import androidx.room.Index
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.RoomDatabase
import androidx.room.Transaction
import kotlinx.coroutines.flow.Flow

/** One audio file on this phone, with enough metadata to list and play it with no server. */
@Entity(tableName = "downloaded_songs")
data class DownloadedSong(
    @PrimaryKey val songId: String,
    val path: String,
    val bytes: Long,
    val title: String,
    val artist: String,
    val album: String?,
    val coverArt: String?,
    val durationSec: Int?,
)

/** A playlist or album the user asked to keep offline. [kind] is [Pin.PLAYLIST] or [Pin.ALBUM]. */
@Entity(tableName = "pins", primaryKeys = ["kind", "refId"])
data class Pin(
    val kind: String,
    val refId: String,
    val name: String,
    val coverArt: String?,
    val artist: String? = null,
    val year: Int? = null,
    /** 0 until the track list has been fetched once. */
    val syncedAt: Long = 0,
) {
    companion object {
        const val PLAYLIST = "playlist"
        const val ALBUM = "album"
    }
}

/** Which songs a pin wants, in order. A song is kept while any row here names it. */
@Entity(tableName = "pin_songs", primaryKeys = ["kind", "refId", "position"], indices = [Index("songId")])
data class PinSong(val kind: String, val refId: String, val position: Int, val songId: String)

/** A pin with how many of its tracks are on the phone. */
data class PinProgress(
    val kind: String,
    val refId: String,
    val name: String,
    val coverArt: String?,
    val syncedAt: Long,
    val total: Int,
    val have: Int,
)

data class SongPath(val songId: String, val path: String)
data class DownloadStats(val songs: Int = 0, val bytes: Long = 0)

@Dao
abstract class DownloadDao {
    @Query("SELECT * FROM pins") abstract suspend fun pins(): List<Pin>
    @Query("SELECT * FROM pins WHERE kind = :kind AND refId = :refId") abstract suspend fun pin(kind: String, refId: String): Pin?
    @Insert(onConflict = OnConflictStrategy.REPLACE) abstract suspend fun upsertPin(pin: Pin)
    @Query("DELETE FROM pins WHERE kind = :kind AND refId = :refId") abstract suspend fun deletePin(kind: String, refId: String)
    @Query("DELETE FROM pin_songs WHERE kind = :kind AND refId = :refId") abstract suspend fun deletePinSongs(kind: String, refId: String)
    @Insert abstract suspend fun insertPinSongs(rows: List<PinSong>)

    @Transaction
    open suspend fun unpin(kind: String, refId: String) { deletePin(kind, refId); deletePinSongs(kind, refId) }

    /** Stores the pin's fresh details and track list in one step. Does nothing if the pin was removed meanwhile. */
    @Transaction
    open suspend fun replaceTracks(pin: Pin, songIds: List<String>) {
        if (pin(pin.kind, pin.refId) == null) return
        upsertPin(pin)
        deletePinSongs(pin.kind, pin.refId)
        insertPinSongs(songIds.mapIndexed { i, id -> PinSong(pin.kind, pin.refId, i, id) })
    }

    @Query("SELECT DISTINCT songId FROM pin_songs") abstract suspend fun referencedSongIds(): List<String>
    @Query("SELECT * FROM downloaded_songs") abstract suspend fun songs(): List<DownloadedSong>
    @Insert(onConflict = OnConflictStrategy.REPLACE) abstract suspend fun upsertSong(song: DownloadedSong)
    @Query("DELETE FROM downloaded_songs WHERE songId IN (:ids)") abstract suspend fun deleteSongs(ids: List<String>)
    @Query("DELETE FROM downloaded_songs") abstract suspend fun deleteAllSongs()
    @Query("DELETE FROM pins") abstract suspend fun deleteAllPins()
    @Query("DELETE FROM pin_songs") abstract suspend fun deleteAllPinSongs()

    @Transaction
    open suspend fun clearAll() { deleteAllPins(); deleteAllPinSongs(); deleteAllSongs() }

    /** The downloaded songs of one pin, in the pin's order (a song listed twice appears twice). */
    @Query(
        "SELECT d.* FROM pin_songs ps JOIN downloaded_songs d ON d.songId = ps.songId " +
            "WHERE ps.kind = :kind AND ps.refId = :refId ORDER BY ps.position",
    )
    abstract suspend fun songsOf(kind: String, refId: String): List<DownloadedSong>

    @Query("SELECT songId, path FROM downloaded_songs") abstract fun observeSongPaths(): Flow<List<SongPath>>
    @Query("SELECT COUNT(*) AS songs, COALESCE(SUM(bytes), 0) AS bytes FROM downloaded_songs") abstract fun observeStats(): Flow<DownloadStats>

    @Query(
        "SELECT p.kind AS kind, p.refId AS refId, p.name AS name, p.coverArt AS coverArt, p.syncedAt AS syncedAt, " +
            "COUNT(ps.songId) AS total, COUNT(d.songId) AS have " +
            "FROM pins p LEFT JOIN pin_songs ps ON ps.kind = p.kind AND ps.refId = p.refId " +
            "LEFT JOIN downloaded_songs d ON d.songId = ps.songId " +
            "GROUP BY p.kind, p.refId ORDER BY p.name COLLATE NOCASE",
    )
    abstract fun observeProgress(): Flow<List<PinProgress>>
}

@Database(entities = [DownloadedSong::class, Pin::class, PinSong::class], version = 1, exportSchema = false)
abstract class DownloadDatabase : RoomDatabase() {
    abstract fun dao(): DownloadDao
}
