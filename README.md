<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/logo/wordmark-dark.svg">
    <img src="docs/logo/wordmark-light.svg" alt="Stereo" width="320">
  </picture>
</p>

# Stereo

> [!CAUTION]
> ## ⚠️ This app was 100% vibe-coded ⚠️
>
> **AI wrote every line of this repo.** Not most of it. All of it: the Android app, the Linux app, the services,
> the tests, the CI, the docs and this README. I did not write any of the code myself.
>
> **I have not looked at the code. At all.** No human has reviewed it. The only checks are the AI-written
> tests and whether the app seems to work when I use it.
>
> Use it, fork it, have fun with it, but please don't treat it as a reference for how to write anything. Read the code
> before you trust it with anything that matters.

<table>
  <tr>
    <td><img src="docs/screenshots/android-home.png" width="200" alt="Android: Home"></td>
    <td><img src="docs/screenshots/android-album.png" width="200" alt="Android: album page"></td>
    <td><img src="docs/screenshots/android-nowplaying.png" width="200" alt="Android: Now Playing"></td>
    <td><img src="docs/screenshots/android-lyrics.png" width="200" alt="Android: synced lyrics"></td>
  </tr>
</table>

![Linux desktop: album page with the now-playing panel](docs/screenshots/linux-album.png)

<details>
<summary>More desktop screenshots</summary>

![Linux desktop: Library, Artists](docs/screenshots/linux-library.png)
![Linux desktop: synced lyrics in the side panel](docs/screenshots/linux-lyrics.png)

</details>

*Screenshots use a fake demo server (`linux/dev/mock_subsonic.py`) with placeholder covers.*

A native music player for your own [Navidrome](https://www.navidrome.org/) server, on **Android** and the **Linux
desktop**. Stereo is not a server: it talks to a Navidrome you already run, over the
[OpenSubsonic](https://opensubsonic.netlify.app/docs/) API.

- **Android:** Kotlin, Jetpack Compose, Material 3, Media3 (gapless playback, lock-screen and notification
  controls), offline downloads, in-app updates.
- **Linux:** Rust, GTK 4 and libadwaita, GStreamer, MPRIS (media keys and desktop widgets), password kept in the
  system keyring.

Both apps: Home with recent plays and mixes, Library (artists, albums, songs, genres), search, playlists, synced
lyrics (from [LRCLIB](https://lrclib.net)), scrobbling, ReplayGain, a play queue that survives restarts, and an
always-dark look.

## What you need

| | Needed for |
|---|---|
| A Navidrome server (or another OpenSubsonic server) | Everything. You sign in with its URL, user and password. |
| `radio/`: the stereo-radio service *(optional)* | Stereo FM (an AI radio station with a spoken DJ), Discover, album requests through Lidarr, AI playlists. Needs [AudioMuse-AI](https://github.com/NeptuneHub/AudioMuse-AI), an OpenAI-compatible LLM and a TTS server. Set its address in Settings › Radio station server; without it those features stay hidden. |
| `stats/`: the stereo-stats service *(optional)* | Listening stats and a yearly Wrapped. Served under your Navidrome host at `/stereo-stats`. |

## Install

Releases are built by GitHub Actions and published on this repo's
[Releases page](https://github.com/justinmdickey/stereo/releases):

- **Android:** download `stereo-<version>.apk` and install it (allow installs from your browser or file manager).
  Later updates arrive in the app (Settings › Updates), checked against the same Releases page. Android 10 or newer.
- **Arch Linux:** download `stereo-linux-<version>-x86_64.pkg.tar.zst`, then `sudo pacman -U <file>`.
- **Other Linux distros:** build from source (below).

## Building

### Android

Requires JDK 17+ and the Android SDK with platform `android-37.1` and build-tools 37.0.0 (minSdk 29, targetSdk 37).
`ci/setup.sh` installs what the pinned CI image lacks.

```sh
cd android
./gradlew testDebugUnitTest assembleDebug
```

Release builds are signed from the environment (`ANDROID_KEYSTORE_FILE`, `ANDROID_KEYSTORE_PASSWORD`,
`ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`); `-PversionName=1.2.3 -PversionCode=10203` set the version.

### Linux

Requires Rust 1.95+, GTK 4.12+, libadwaita 1.8+, GStreamer 1.22+ with the good/bad/libav plugins (FLAC, MP3, AAC,
Opus), and a Secret Service provider (gnome-keyring, KeePassXC) for the saved password.

- Arch: `gtk4 libadwaita gstreamer gst-plugins-{base,good,bad} gst-libav libsecret`
- Debian/Ubuntu (needs a release with libadwaita 1.8): `libgtk-4-dev libadwaita-1-dev libgstreamer1.0-dev
  gstreamer1.0-plugins-{good,bad} gstreamer1.0-libav`

```sh
cd linux
cargo run --release           # run it
cargo test                    # unit tests
cd packaging && makepkg -si   # Arch package (binary, .desktop file, icons; app id dev.dickey.Stereo)
```

Config lives in `$XDG_CONFIG_HOME/stereo`; the password is in the keyring.

### Services

`radio/` and `stats/` are Python 3.12 / FastAPI services with their own READMEs, Dockerfiles and tests
(`python -m pytest tests`). `stats/deploy/` has example Kubernetes manifests.

## Repo layout

```
android/   Android app (Gradle Kotlin DSL, version catalog)
linux/     Linux app (Rust + libadwaita; data/ has the desktop file and icons, packaging/ the PKGBUILD)
radio/     stereo-radio service (optional)
stats/     stereo-stats service (optional)
tools/     helper scripts (LRC lyrics sidecar, genre data)
docs/      design.md (shared design and behaviour of both apps), stats-design.md
ci/        CI image setup and build scripts
.github/   CI (tests on every push) and release workflows
```

The two apps are kept in step: a feature or behaviour change lands in both, and `docs/design.md` records the shared
decisions.

## Releases

A tag `vX.Y.Z` on `main` runs `.github/workflows/release.yml`: it tests and builds the signed APK and the Arch
package and publishes both on a GitHub release (never a prerelease, or the in-app updater skips it). The Android
`versionCode` is `X*10000 + Y*100 + Z`, so it always increases. The tag's annotation becomes the release notes.

GitHub is the only home of the code and the releases. A self-hosted mirror may exist, but it builds nothing.

## License

[MIT](LICENSE)
