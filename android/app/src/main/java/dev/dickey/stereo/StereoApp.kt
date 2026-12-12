package dev.dickey.stereo

import android.app.Application
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.disk.DiskCache
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import dev.dickey.stereo.api.PlaceholderCoverFilter
import okio.Path.Companion.toOkioPath

class StereoApp : Application(), SingletonImageLoader.Factory {
    override fun onCreate() {
        super.onCreate()
        // The saved accent, before any UI or widget draws (this process also hosts the playback service and the widgets).
        dev.dickey.stereo.ui.theme.AccentPrefs.restore(dev.dickey.stereo.ui.UiPrefs.of(this))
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
