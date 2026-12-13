package dev.dickey.stereo.ui.theme

import android.content.SharedPreferences
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

private class ThemeFakePrefs : SharedPreferences {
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

class ThemeModeTest {
    @Before fun reset() { ThemeState.set(ThemeMode.Dark); ThemeState.followSystem(true); AccentState.set(AccentColor.DEFAULT) }
    @After fun cleanUp() = reset()

    private fun hex(c: Color) = c.toArgb() and 0xFFFFFF

    @Test fun defaultsToDarkWhenNothingSavedOrNameUnknown() {
        val p = ThemeFakePrefs()
        assertEquals(ThemeMode.Dark, ThemePrefs.load(p))
        p.map[ThemePrefs.KEY] = "Sepia"
        assertEquals(ThemeMode.Dark, ThemePrefs.load(p))
    }

    @Test fun pickerOrderIsSystemLightDark() {
        assertEquals(listOf("System", "Light", "Dark"), ThemeMode.entries.map { it.label })
    }

    @Test fun choicePersistsAndSurvivesARestart() {
        val p = ThemeFakePrefs()
        ThemePrefs.save(p, ThemeMode.Light)
        assertEquals("Light", p.map[ThemePrefs.KEY])
        assertEquals(ThemeMode.Light, ThemeState.mode)
        ThemeState.set(ThemeMode.Dark)                   // a fresh process
        ThemePrefs.restore(p)
        assertEquals(ThemeMode.Light, ThemeState.mode)
        ThemePrefs.save(p, ThemeMode.System)
        assertEquals("System", p.map[ThemePrefs.KEY])
    }

    @Test fun tokensFollowTheMode() {
        assertEquals(0x000000, hex(Background))
        assertEquals(0xF2F2F2, hex(TextPrimary))
        ThemeState.set(ThemeMode.Light)
        assertEquals(0xF1F1EE, hex(Background))
        assertEquals(0xF9F9F7, hex(Surface))
        assertEquals(0xFFFFFF, hex(Raised))
        assertEquals(0xE4E4E0, hex(Hairline))
        assertEquals(0xD6D6D1, hex(Track))
        assertEquals(0x161616, hex(TextPrimary))
        assertEquals(0x575757, hex(TextSecondary))
        assertEquals(0x696969, hex(TextMuted))
        assertEquals(0xB3261E, hex(Error))
        assertEquals(0x157A3C, hex(Success))
        assertEquals(0xA3530A, hex(Warning))
        assertEquals(0x1F5FCC, hex(Info))
        assertEquals(0.4f, ScrimAlpha, 0f)
        ThemeState.set(ThemeMode.Dark)
        assertEquals(0x000000, hex(Background))
        assertEquals(0.6f, ScrimAlpha, 0f)
    }

    @Test fun systemModeFollowsThePhone() {
        ThemeState.set(ThemeMode.System)
        ThemeState.followSystem(true)
        assertEquals(0x000000, hex(Background))
        ThemeState.followSystem(false)
        assertEquals(0xF1F1EE, hex(Background))
        // Light and Dark ignore the phone.
        ThemeState.set(ThemeMode.Dark); assertEquals(0x000000, hex(Background))
    }

    @Test fun lightTextTokensReadOnTheirGrounds() {
        fun c(a: Int, b: Int) = AccentColor.contrast(a, b)
        val l = Palette.LIGHT
        assertTrue(c(l.text, l.background) >= 12 && c(l.textSecondary, l.background) >= 6 && c(l.textMuted, l.background) >= 4.5)
        assertTrue(c(l.textMuted, l.raised) >= 4.5)
        listOf(l.error, l.success, l.warning, l.info).forEach { assertTrue(c(it, l.background) >= 4.5) }
    }

    @Test fun accentTextPerSwatchPerTheme() {
        val light = mapOf("Gold" to 0xE9B949, "Orange" to 0xAC5002, "Red" to 0xC53046, "Pink" to 0xB0417D,
            "Purple" to 0x7950D2, "Blue" to 0x1A68CC, "Teal" to 0x03776D, "Green" to 0x017C1C)
        assertEquals(AccentColor.SWATCHES.map { it.first }, light.keys.toList())
        AccentColor.SWATCHES.forEach { (name, argb) ->
            ThemeState.set(ThemeMode.Dark)
            AccentState.set(argb)
            assertEquals("$name dark = the swatch", argb and 0xFFFFFF, hex(AccentText))
            ThemeState.set(ThemeMode.Light)
            assertEquals("$name light", light.getValue(name), hex(AccentText))
            // The fill never changes with the theme, and neither does the black on it.
            assertEquals("$name fill", argb and 0xFFFFFF, hex(Accent))
            assertEquals("$name on-accent", 0x000000, hex(OnAccent))
            if (name != "Gold") assertTrue("$name needs 4.5:1 on the light ground",
                AccentColor.contrast(0xFF000000.toInt() or light.getValue(name), Palette.LIGHT.background) >= 4.5)
        }
        assertNotEquals(0xE9B949, 0xAC5002)
    }

    @Test fun derivedTonesMixOverTheCurrentGround() {
        // Dark: unchanged from the old black mix.
        assertEquals(AccentColor.shade(AccentColor.DEFAULT, AccentColor.DIM), AccentColor.shade(AccentColor.DEFAULT, AccentColor.DIM, 0xFF000000.toInt()))
        // Light gold at 25%: round(bg + (c - bg) * f) per channel over #F1F1EE.
        val dim = AccentColor.shade(AccentColor.DEFAULT, 0.25f, 0xFFF1F1EE.toInt())
        assertEquals(Math.round(0xF1 + (0xE9 - 0xF1) * 0.25f), (dim shr 16) and 0xFF)
        assertEquals(Math.round(0xF1 + (0xB9 - 0xF1) * 0.25f), (dim shr 8) and 0xFF)
        assertEquals(Math.round(0xEE + (0x49 - 0xEE) * 0.25f), dim and 0xFF)
        ThemeState.set(ThemeMode.Light)
        assertEquals(dim, AccentDim.toArgb())
        assertEquals(AccentColor.shade(AccentColor.DEFAULT, AccentColor.HIGH, 0xFFF1F1EE.toInt()), DataHigh.toArgb())
        ThemeState.set(ThemeMode.Dark)
        assertEquals(AccentColor.shade(AccentColor.DEFAULT, AccentColor.MID), DataMid.toArgb())
    }
}
