package dev.dickey.stereo.data

/** What a Favourite action does to a mixed selection: favourite everything, unless it all is one already. */
fun shouldStar(current: List<Boolean>): Boolean = current.any { !it }
