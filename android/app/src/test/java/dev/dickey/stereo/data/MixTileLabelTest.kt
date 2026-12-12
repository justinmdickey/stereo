package dev.dickey.stereo.data

import dev.dickey.stereo.ui.mixes.spokenName
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class MixTileLabelTest {
    @Test fun genreIsTitleCased() {
        assertEquals("Hip Hop", genreTitle("hip hop"))
        assertEquals("Punk Rock", genreTitle("  punk   rock "))
        assertEquals("R&B", genreTitle("R&B"))
        assertEquals("Progressive Bluegrass", genreTitle("progressive bluegrass"))
        assertEquals("", genreTitle(null))
    }

    @Test fun dailyMixIsSpokenWithNumberAndGenre() {
        val info = MixRepository.dailyInfo(1, "country")
        assertEquals("Daily Mix 1, Country", info.spokenName())
        assertEquals("Daily Mix 1", info.name)
        assertFalse(genreTitle(info.tag).contains("Daily Mix"))
    }

    @Test fun otherMixesKeepTheirName() {
        assertEquals("Rediscover", MixRepository.smartInfos(2026).first().spokenName())
    }
}
