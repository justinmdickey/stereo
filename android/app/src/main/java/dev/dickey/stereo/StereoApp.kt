package dev.dickey.stereo

import android.app.Application
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.disk.DiskCache
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import dev.dickey.stereo.api.PlaceholderCoverFilter
import kotlinx.coroutines.launch
import okio.Path.Companion.toOkioPath

class StereoApp : Application(), SingletonImageLoader.Factory {
    override fun onCreate() {
        super.onCreate()
        // The saved accent, before any UI or widget draws (this process also hosts the playback service and the widgets).
        dev.dickey.stereo.ui.theme.AccentPrefs.restore(dev.dickey.stereo.ui.UiPrefs.of(this))
        dev.dickey.stereo.ui.theme.ThemePrefs.restore(dev.dickey.stereo.ui.UiPrefs.of(this))
        dev.dickey.stereo.ui.theme.ThemeState.followSystem(systemIsDark(resources.configuration))
    }

    private fun systemIsDark(c: android.content.res.Configuration) =
        (c.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK) == android.content.res.Configuration.UI_MODE_NIGHT_YES

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        // Follow the phone's day/night setting while the theme is System; the widgets are drawn out of the UI, so redraw them.
        val dark = systemIsDark(newConfig)
        if (dark != dev.dickey.stereo.ui.theme.ThemeState.systemDark) {
            dev.dickey.stereo.ui.theme.ThemeState.followSystem(dark)
            kotlinx.coroutines.MainScope().launch { dev.dickey.stereo.widget.WidgetUpdater.redraw(applicationContext) }
        }
    }

    val container: AppContainer by lazy { AppContainer(this) }

    override fun newImageLoader(context: PlatformContext): ImageLoader =
        ImageLoader.Builder(context)
            .components { add(OkHttpNetworkFetcherFactory(container.http.newBuilder().addInterceptor(PlaceholderCoverFilter()).build())) }
            .diskCache {
                DiskCache.Builder()
                    .directory(cacheDir.resolve("covers").toOkioPath())
                    .maxSizeBytes(150L * 1024 * 1024)
                    .build()
            }
            .build()
}
