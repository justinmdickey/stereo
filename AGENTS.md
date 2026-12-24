# Stereo

A music client for a self-hosted Navidrome server (OpenSubsonic API): an Android app (Kotlin, Compose), a Linux desktop app (Rust, GTK4, libadwaita), and two optional Python services. Read `README.md` for what it does and `docs/design.md` for how it must look and behave.

## Layout

- `android/`: Android app (Gradle Kotlin DSL, version catalog, package `dev.dickey.stereo`; tests in `app/src/test`).
- `linux/`: desktop app (`src/`, `data/` desktop file and icons, `packaging/PKGBUILD`, `dev/` fake servers).
- `radio/`, `stats/`: FastAPI services (Python 3.12) with their own README, Dockerfile and `tests/`.
- `docs/`: `design.md` (shared spec of both apps), `stats-design.md` (spec of `stats/`).
- `ci/`: CI scripts. `tools/`: helper scripts. `.github/workflows/`: `ci.yml` (tests) and `release.yml`. `.forgejo/` is a private mirror's image build; ignore it.

## Build and test

These are the commands CI runs. Run the ones for the part you changed, and read the output.

- Android (JDK 17+, Android SDK with platform `android-37.1` and build-tools 37.0.0): `cd android && ./gradlew testDebugUnitTest assembleDebug`. CI wraps it as `ci/gradle-retry.sh testDebugUnitTest assembleDebug`. One test class: `./gradlew testDebugUnitTest --tests '*FooTest'`.
- Linux (Rust, GTK 4.12+, libadwaita 1.8+, GStreamer, libsecret; CI uses Arch): `cd linux && cargo test --locked`. Run the app: `cargo run --release`. Local Arch package: `cd linux/packaging && makepkg -si`.
- Services: `cd radio` (or `stats`), `pip install -r requirements-dev.txt` (`radio` has only `requirements.txt`), `python -m pytest -q tests`.

If a toolchain is missing on your machine, say which checks you could not run instead of guessing that they pass.

## Android and Linux stay in step

Both apps are one product. A feature, fix or wording change in one is checked in the other in the same round, and made there too unless the difference is platform-only (desktop sidebar and window resizing, Android gestures). `docs/design.md` is the spec both follow ("One app, two builds"): read the section for your area first, and update it when a shared decision changes. Say in the commit or report what you did for the other app, or why nothing was needed.

## Design language

Dark (default, OLED black) and Light themes, chosen in Settings > Appearance > Theme (System / Light / Dark), one accent (Gold `#E9B949` by default, swappable in Settings > Appearance; never write a colour literal: use the theme tokens and `accentText` for accent text), tokens in `docs/design.md` and no colours outside that table. Minimal words: short labels, plain wording, errors that say what to do ("Try again"). Reuse the existing wording in `docs/design.md` rather than inventing new strings. Album art is always square.

## Releases

Maintainers tag; do not tag or push unless asked.

- A `vX.Y.Z` tag runs `.github/workflows/release.yml`: tests, a signed APK, an Arch package, then one GitHub release. The annotated tag message becomes the release notes.
- The Android `versionName` and `versionCode` come from the tag (`versionCode = X*10000 + Y*100 + Z`) via `-PversionName` and `-PversionCode`. Never hand-edit them; `app/build.gradle.kts` only has dev defaults.
- Do not rename the assets `stereo-<version>.apk` and `stereo-<version>.apk.sha256`, and keep releases non-prerelease: the in-app updaters read the release list (installed apps up to 0.36.0 read `releases/latest`) and take the highest version with those exact files. The Arch asset is `stereo-linux-<version>-x86_64.pkg.tar.zst`.
- The Linux app's version is separate: `linux/Cargo.toml`, `linux/Cargo.lock` and `linux/packaging/PKGBUILD` are bumped together by hand and `Cargo.lock` is committed, or `--locked` builds fail.
- Signing needs the repository secrets and the original keystore. Never create, print or commit keystores, passwords or `local.properties`.

## Testing rules

- Use fakes only: JVM tests with MockWebServer or fixtures, and the demo servers in `linux/dev/` (`mock_subsonic.py` for Navidrome and radio basics, `mock_stats.py`, `mock_lidarr.py`, `run_radio_mock.py` for the real radio service over fakes; each file's docstring has its command line).
- Never point tests, screenshots or fixtures at a real server, and never use real credentials, API keys or tokens. Fixtures contain invented data only.
- A new behaviour gets a test. A passing test must be able to fail: check that it fails without your change.

## Public repo hygiene

This repository is public on GitHub.

- No IP addresses, hostnames, tokens, passwords, API keys, keystores or personal data (names, emails, library contents, listening history) in code, docs, tests, fixtures, screenshots or commit messages. Use `example.com` and placeholders.
- Do not commit build output: `build/`, `.gradle/`, `linux/target/`, `*.apk`, `dist/`, `__pycache__/`, `.venv/`, `.env`. Check `git status` before committing and stage files by name.
- Do not add generated or scratch files (agent briefs, notes) to the repo.

## Commits

Conventional Commits, lower-case subject, imperative, no trailing period, as in the history: `feat: initial public release (0.31.0)`, `docs: add AI disclaimer and screenshots to README`. Common types: `feat`, `fix`, `docs`, `test`, `refactor`, `chore`, `ci`. Small, focused commits. Commit locally; push only when asked.
