package dev.dickey.stereo.ui

import android.content.Context
import android.content.SharedPreferences

/** Small remembered UI choices (Library tab, sort orders). */
object UiPrefs {
    fun of(context: Context): SharedPreferences = context.getSharedPreferences("ui", Context.MODE_PRIVATE)

    const val LIBRARY_TAB = "library_tab"
    const val ALBUMS_SORT = "library_albums_sort"
    const val ARTISTS_SORT = "library_artists_sort"
    /** true (default) = round-image grid, false = rows. */
    const val ARTISTS_GRID = "library_artists_grid"
    /** true (default) = cover grid, false = rows. */
    const val ALBUMS_GRID = "library_albums_grid"
    /** Genres: true (default) = cards, false = the genre map. */
    const val GENRES_CARDS = "library_genres_cards"

    /** The enum constant stored under [key], or [default] when missing or from an older build. */
    inline fun <reified E : Enum<E>> SharedPreferences.enum(key: String, default: E): E =
        getString(key, null)?.let { n -> enumValues<E>().firstOrNull { it.name == n } } ?: default

    fun SharedPreferences.putEnum(key: String, value: Enum<*>) = edit().putString(key, value.name).apply()
}
