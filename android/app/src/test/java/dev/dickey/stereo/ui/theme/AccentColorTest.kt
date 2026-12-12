package dev.dickey.stereo.ui.theme

import android.content.SharedPreferences
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** A SharedPreferences that only keeps strings: all AccentPrefs needs. */
private class FakePrefs : SharedPreferences {
    val map = HashMap<String, String>()
    override fun getString(key: String, defValue: String?): String? = map[key] ?: defValue
    override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
        val pending = HashMap<String, String>()
        override fun putString(key: String, value: String?): SharedPreferences.Editor { pending[key] = value!!; return this }
        override fun apply() { map.putAll(pending) }
        override fun commit(): Boolean { apply(); return true }
        override fun putStringSet(key: String, values: MutableSet<String>?) = TODO()
        override fun putInt(key: String, value: Int) = TODO()
        override fun putLong(key: String, value: Long) = TODO()
        override fun putFloat(key: String, value: Float) = TODO()
        override fun putBoolean(key: String, value: Boolean) = TODO()
        override fun remove(key: String) = TODO()
        override fun clear() = TODO()
    }
    override fun getAll(): MutableMap<String, *> = map
    override fun getStringSet(key: String, defValues: MutableSet<String>?) = TODO()
    override fun getInt(key: String, defValue: Int) = TODO()
    override fun getLong(key: String, defValue: Long) = TODO()
    override fun getFloat(key: String, defValue: Float) = TODO()
    override fun getBoolean(key: String, defValue: Boolean) = TODO()
    override fun contains(key: String) = map.containsKey(key)
    override fun registerOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener?) = Unit
    override fun unregisterOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener?) = Unit
}

class AccentColorTest {
    @Before fun reset() = AccentState.set(AccentColor.DEFAULT)

    @Test fun eightSwatchesGoldFirstAndDefault() {
        assertEquals(8, AccentColor.SWATCHES.size)
        assertEquals("Gold" to 0xFFE9B949.toInt(), AccentColor.SWATCHES.first())
        assertEquals(AccentColor.DEFAULT, AccentColor.SWATCHES.first().second)
        assertEquals(listOf("Gold", "Orange", "Red", "Pink", "Purple", "Blue", "Teal", "Green"), AccentColor.SWATCHES.map { it.first })
    }

    @Test fun everySwatchReadsOnOledBlack() {
        AccentColor.SWATCHES.forEach { (n, c) -> assertTrue("$n", AccentColor.contrast(c, AccentColor.BLACK) >= 4.5) }
    }

    @Test fun onAccentPicksTheBetterContrast() {
        AccentColor.SWATCHES.forEach { (n, c) ->
            val pick = AccentColor.onAccent(c)
            val other = if (pick == AccentColor.BLACK) AccentColor.WHITE else AccentColor.BLACK
            assertTrue(n, AccentColor.contrast(c, pick) >= AccentColor.contrast(c, other))
            assertTrue(n, AccentColor.contrast(c, pick) >= 4.5)
        }
        assertEquals(AccentColor.BLACK, AccentColor.onAccent(AccentColor.DEFAULT))
        assertEquals(AccentColor.WHITE, AccentColor.onAccent(0xFF1B2A6B.toInt()))
        assertEquals(AccentColor.BLACK, AccentColor.onAccent(0xFFFFFFFF.toInt()))
    }

    @Test fun goldTonesMatchTheOldHardcodedOnes() {
        fun near(a: Int, b: Int) = (0..2).all { Math.abs(((a shr (it * 8)) and 0xFF) - ((b shr (it * 8)) and 0xFF)) <= 2 }
        assertTrue(near(AccentColor.shade(AccentColor.DEFAULT, AccentColor.DIM), 0xFF3A2F14.toInt()))
        assertTrue(near(AccentColor.shade(AccentColor.DEFAULT, AccentColor.MID), 0xFF6E5822.toInt()))
        assertTrue(near(AccentColor.shade(AccentColor.DEFAULT, AccentColor.HIGH), 0xFFA98634.toInt()))
    }

    @Test fun defaultsToGoldWhenNothingSavedOrNameUnknown() {
        val p = FakePrefs()
        assertEquals(AccentColor.DEFAULT, AccentPrefs.load(p))
        p.map[AccentPrefs.KEY] = "Chartreuse"
        assertEquals(AccentColor.DEFAULT, AccentPrefs.load(p))
    }

    @Test fun choicePersistsAndSurvivesARestart() {
        val p = FakePrefs()
        val blue = AccentColor.byName("Blue")
        AccentPrefs.save(p, blue)
        assertEquals("Blue", p.map[AccentPrefs.KEY])
        AccentState.set(AccentColor.DEFAULT)           // a fresh process
        AccentPrefs.restore(p)
        assertEquals(blue, AccentState.argb)
    }

    @Test fun themeTokensFollowTheChoice() {
        assertEquals(androidx.compose.ui.graphics.Color(AccentColor.DEFAULT), Accent)
        val pink = AccentColor.byName("Pink")
        AccentPrefs.save(FakePrefs(), pink)
        assertEquals(androidx.compose.ui.graphics.Color(pink), Accent)
        assertEquals(androidx.compose.ui.graphics.Color(AccentColor.shade(pink, AccentColor.DIM)), AccentDim)
        assertEquals(androidx.compose.ui.graphics.Color(AccentColor.onAccent(pink)), OnAccent)
    }
}
