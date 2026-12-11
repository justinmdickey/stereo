package dev.dickey.stereo.data

/** The Library's album sort choices and the getAlbumList2 call each one means. */
enum class AlbumSort(val label: String, val type: String) {
    RECENT("Recently added", "newest"),
    AZ("A–Z", "alphabeticalByName"),
    YEAR("Year", "byYear"),
    PLAYED("Most played", "frequent"),
    /** The server can't sort by listens: everything is loaded A–Z and ordered here. */
    POPULAR("Most popular", "alphabeticalByName");

    val isPopular: Boolean get() = this == POPULAR

    /** byYear needs a range; from > to makes the server sort newest first. */
    val fromYear: Int? get() = if (this == YEAR) 3000 else null
    val toYear: Int? get() = if (this == YEAR) 0 else null
}

object AlbumPaging {
    const val PAGE = 40
    /** Page size when every album is loaded for a client-side sort. */
    const val BULK_PAGE = 500

    /** Load the next page once the user is within [ahead] items of the end of what is loaded. */
    fun shouldLoadMore(lastVisible: Int, loaded: Int, loading: Boolean, end: Boolean, ahead: Int = 8): Boolean =
        !loading && !end && loaded > 0 && lastVisible >= loaded - ahead

    /** "40+ albums" while more may follow, "412 albums" once the end was reached. */
    fun countText(loaded: Int, end: Boolean): String =
        (if (end) "$loaded" else "$loaded+") + if (loaded == 1 && end) " album" else " albums"
}
