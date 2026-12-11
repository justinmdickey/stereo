// Maven Central rate-limits the home IP now and then (seen 2026-11-21 in frigate-android). Google's read-only Central
// mirror is listed first; mavenCentral() stays as the fallback when the mirror lacks an artifact.
val centralMirror = "https://maven-central.storage-download.googleapis.com/maven2"

pluginManagement {
    repositories {
        google()
        gradlePluginPortal()
        maven(url = "https://maven-central.storage-download.googleapis.com/maven2")
        mavenCentral()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        maven(url = centralMirror)
        mavenCentral()
    }
}

rootProject.name = "stereo"
include(":app")