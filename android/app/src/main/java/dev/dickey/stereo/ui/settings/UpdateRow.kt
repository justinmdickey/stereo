package dev.dickey.stereo.ui.settings

import dev.dickey.stereo.update.UpdateState

/** The "Check for updates" row of About, as pure functions of the updater state (settings standard, section 8). */
fun updateTitle(s: UpdateState): String = when (s) {
    is UpdateState.Available -> "Install ${s.info.version}"
    is UpdateState.Downloading -> "Install ${s.info.version}"
    is UpdateState.NeedsInstallPermission -> "Install ${s.info.version}"
    is UpdateState.Installing -> "Install ${s.info.version}"
    is UpdateState.AwaitingConfirmation -> "Install ${s.info.version}"
    else -> "Check for updates"
}

/** The second line: state only; null when there is nothing to say. */
fun updateSummary(s: UpdateState): String? = when (s) {
    UpdateState.Disabled, UpdateState.Idle -> null
    UpdateState.Checking -> "Checking…"
    is UpdateState.UpToDate -> "Up to date"
    is UpdateState.Available -> null
    is UpdateState.Downloading -> "Downloading…"
    is UpdateState.NeedsInstallPermission -> "Allow installs, then tap again"
    is UpdateState.Installing -> "Downloading…"
    is UpdateState.AwaitingConfirmation -> "Confirm the install"
    is UpdateState.Failed -> s.message
}

fun updateIsError(s: UpdateState): Boolean = s is UpdateState.Failed

/** Disabled while a check or a download is running. */
fun updateEnabled(s: UpdateState): Boolean = s != UpdateState.Checking && s !is UpdateState.Downloading && s !is UpdateState.Installing
