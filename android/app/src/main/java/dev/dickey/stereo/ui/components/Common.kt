package dev.dickey.stereo.ui.components

import androidx.compose.ui.graphics.toArgb
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.Surface
import dev.dickey.stereo.ui.theme.ScrimBase
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.Canvas
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.dickey.stereo.data.SongIds
import dev.dickey.stereo.ui.playlists.AddToPlaylistDialog
import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.ui.graphics.graphicsLayer
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Motion
import dev.dickey.stereo.ui.theme.StereoIcons
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.request.ImageRequest
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.api.Album
import dev.dickey.stereo.data.ArtistSections
import dev.dickey.stereo.data.Load
import dev.dickey.stereo.data.subtitle
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.CoverRadius
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.TextSecondary

/** Height of the page Play button and of the round icon buttons beside it (shuffle, download, save as playlist...). */
val ActionCircleSize = 56.dp

/** An icon button with a real accessibility label. */
@Composable
fun StereoIconButton(
    @DrawableRes icon: Int,
    description: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    tint: Color = MaterialTheme.colorScheme.onBackground,
    size: Dp = 48.dp,
) {
    IconButton(onClick = onClick, modifier = modifier.size(size)) {
        Icon(painterResource(icon), contentDescription = description, tint = tint)
    }
}

/** Same, for a vector from [dev.dickey.stereo.ui.theme.StereoIcons]. */
@Composable
fun StereoIconButton(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    description: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    tint: Color = MaterialTheme.colorScheme.onBackground,
    size: Dp = 48.dp,
    iconSize: Dp = 24.dp,
    /** A true circle on [Raised], as tall as the Play circle ([ActionCircleSize]): the icon buttons beside Play. */
    circle: Boolean = false,
) {
    val shape = if (circle) modifier.size(ActionCircleSize).clip(CircleShape).background(Raised) else modifier.size(size)
    IconButton(onClick = onClick, modifier = shape) {
        Icon(icon, contentDescription = description, tint = tint, modifier = Modifier.size(iconSize))
    }
}

/**
 * Cover art by Subsonic cover-art id. The server URL carries a fresh salt on every call, so the URL is remembered per id and
 * the cache keys are the id and size, not the URL (otherwise every recomposition and every launch would miss the cache).
 */
@Composable
fun CoverImage(
    coverArt: String?,
    modifier: Modifier = Modifier,
    sizePx: Int = 400,
    radius: Dp = CoverRadius,
    fallback: @Composable () -> Unit = { NoCoverArt() },
) {
    val container = LocalContainer.current
    val shape = RoundedCornerShape(radius)
    val url = remember(coverArt, sizePx) { coverArt?.let { container.client()?.coverArtUrl(it, sizePx) } }
    // No cover id, or the server only had its placeholder (turned into an error by PlaceholderCoverFilter).
    var failed by remember(url) { mutableStateOf(false) }
    Box(modifier.clip(shape).background(Raised)) {
        if (url == null || failed) fallback()
        if (url != null && !failed) {
            val request = ImageRequest.Builder(LocalContext.current)
                .data(url)
                // "cover2": 0.3.0 and older cached Navidrome's placeholder under the old keys.
                .memoryCacheKey("cover2:$coverArt:$sizePx")
                .diskCacheKey("cover2:$coverArt:$sizePx")
                .build()
            AsyncImage(
                model = request,
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
                onError = { failed = true },
            )
        }
    }
}

/** Size asked of the server for list thumbnails (small, so lists stay fast); the thumbnail is 48dp, square, radius 6. */
const val ThumbSizePx = 128

/** The small square album-art thumbnail at the left of a song row (every song list except an album page). */
@Composable
fun SongThumb(coverArt: String?, modifier: Modifier = Modifier) =
    CoverImage(coverArt, modifier.size(48.dp), sizePx = ThumbSizePx, radius = 6.dp)

/** Beamed pair of eighth notes in a 100x100 box (heads tilted like engraved ones). */
private const val NOTE_PATH = "M46.05,66.53A11,7.9 -24 1 1 25.95,75.47A11,7.9 -24 1 1 46.05,66.53Z M76.05,59.53A11,7.9 -24 1 1 55.95,68.47A11,7.9 -24 1 1 76.05,59.53Z M43.0,31h3.5v38h-3.5Z M73.0,24h3.5v38h-3.5Z M43.0,30L76.5,23L76.5,33L43.0,40Z"

private val noteShape: Path by lazy { PathParser().parsePathString(NOTE_PATH).toPath() }

/**
 * Stereo's "no artwork" square: the classic jukebox "beamed notes" placeholder redone in the app's
 * own look — near-black gradient, the barest amber warmth, and the note in a muted amber with a soft
 * drop shadow. Drawn in a 100-unit space and scaled to fit.
 */
@Composable
fun NoCoverArt(modifier: Modifier = Modifier) {
    val dark = dev.dickey.stereo.ui.theme.ThemeState.isDark
    val noteBase = dev.dickey.stereo.ui.theme.AccentColor.textFor(dev.dickey.stereo.ui.theme.AccentState.argb, dark)
    val ground = dev.dickey.stereo.ui.theme.Background
    val groundArgb = ground.toArgb()
    val noteTop = Color(dev.dickey.stereo.ui.theme.AccentColor.shade(noteBase, if (dark) 0.86f else 1f, groundArgb))
    val noteBottom = Color(dev.dickey.stereo.ui.theme.AccentColor.shade(noteBase, if (dark) 0.6f else 0.78f, groundArgb))
    Canvas(modifier.fillMaxSize()) {
        val unit = size.minDimension / 100f
        withTransform({
            translate((size.width - 100f * unit) / 2, (size.height - 100f * unit) / 2)
            scale(unit, unit, pivot = Offset.Zero)
        }) {
            val box = Size(100f, 100f)
            drawRect(Brush.verticalGradient(listOf(Raised, Surface), 0f, 100f), size = box)
            drawRect(
                Brush.radialGradient(listOf(Accent.copy(alpha = 0.05f), Color.Transparent), center = Offset(50f, 56f), radius = 46f),
                size = box,
            )
            translate(50f, 50f) {
                scale(0.62f, 0.62f, pivot = Offset.Zero) {
                    translate(-51f, -50f) {
                        translate(0f, 2.2f) { drawPath(noteShape, ScrimBase.copy(alpha = 0.7f * (if (dark) 1f else 0.25f))) }
                        drawPath(noteShape, Brush.verticalGradient(listOf(noteTop, noteBottom), 24f, 78f))
                    }
                }
            }
        }
    }
}

@Composable
fun InitialAvatar(name: String, coverArt: String?, size: Dp = 44.dp, sizePx: Int = 150) {
    Box(Modifier.size(size).clip(CircleShape).background(Raised), contentAlignment = Alignment.Center) {
        val initial: @Composable () -> Unit = {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                Text(ArtistSections.initial(name), color = AccentText, style = MaterialTheme.typography.titleMedium)
            }
        }
        if (coverArt != null) CoverImage(coverArt, Modifier.fillMaxSize(), sizePx = sizePx, radius = size / 2, fallback = initial)
        else initial()
    }
}

/**
 * An album in a grid. Tap opens; long-press adds it to a playlist, unless the screen has a multi-select of its own:
 * then [onLongClick] starts it, [selecting] shows the check circle and [selected] the ticked state.
 */
@Composable
fun AlbumTile(
    album: Album,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    selecting: Boolean = false,
    selected: Boolean = false,
    onLongClick: (() -> Unit)? = null,
    titleLines: Int = 1,
) {
    val container = LocalContainer.current
    var adding by remember { mutableStateOf(false) }
    if (adding) AddToPlaylistDialog(album.name, onDismiss = { adding = false }) { SongIds.album(container.requireClient(), album.id) }
    val scrim by animateFloatAsState(if (selected) 0.45f else 0f, tween(Motion.QUICK), label = "tileScrim")
    val badge by animateFloatAsState(if (selecting) 1f else 0f, tween(Motion.QUICK), label = "tileBadge")
    Column(modifier.combinedClickable(onLongClick = onLongClick ?: { adding = true }, onClick = onClick).padding(bottom = 4.dp)) {
        Box {
            CoverImage(album.artId, Modifier.fillMaxWidth().aspectRatio(1f))
            if (scrim > 0f) Box(Modifier.matchParentSize().clip(RoundedCornerShape(CoverRadius)).background(ScrimBase.copy(alpha = scrim)))
            if (badge > 0f) {
                Box(
                    Modifier.align(Alignment.TopEnd).padding(8.dp).size(26.dp).graphicsLayer { alpha = badge }
                        .clip(CircleShape).background(if (selected) Accent else ScrimBase.copy(alpha = 0.5f)),
                    contentAlignment = Alignment.Center,
                ) {
                    if (selected) Icon(StereoIcons.Check, contentDescription = "Selected", tint = OnAccent, modifier = Modifier.size(16.dp))
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        Text(album.name, maxLines = titleLines, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium)
        Text(album.subtitle(), maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = TextSecondary)
    }
}

/** An album as a row (Library → Albums, list mode): 56 dp cover, title, "artist · year". Same tap, long-press and selection rules as [AlbumTile]. */
@Composable
fun AlbumRow(
    album: Album,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    selecting: Boolean = false,
    selected: Boolean = false,
    onLongClick: (() -> Unit)? = null,
) {
    val container = LocalContainer.current
    var adding by remember { mutableStateOf(false) }
    if (adding) AddToPlaylistDialog(album.name, onDismiss = { adding = false }) { SongIds.album(container.requireClient(), album.id) }
    Row(
        modifier.fillMaxWidth()
            .background(if (selected) Accent.copy(alpha = 0.14f) else Color.Transparent)
            .combinedClickable(onLongClick = onLongClick ?: { adding = true }, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(contentAlignment = Alignment.Center) {
            CoverImage(album.artId, Modifier.size(56.dp), sizePx = 168)
            if (selected) Box(Modifier.size(56.dp).clip(RoundedCornerShape(CoverRadius)).background(Accent.copy(alpha = 0.55f)), contentAlignment = Alignment.Center) {
                Icon(StereoIcons.Check, contentDescription = "Selected", tint = OnAccent, modifier = Modifier.size(22.dp))
            }
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(album.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(album.subtitle(), maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = TextSecondary)
        }
        Chevron(Modifier.padding(start = 8.dp))
    }
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        style = MaterialTheme.typography.titleMedium,
        modifier = modifier.padding(horizontal = 16.dp, vertical = 8.dp).semantics { contentDescription = text },
    )
}

/** Renders a [Load]: spinner, error with Retry, or the content. */
@Composable
fun <T> LoadView(state: Load<T>, onRetry: () -> Unit, content: @Composable (T) -> Unit) {
    // Loading → content fades in quickly; later refreshes of the same kind of state don't re-animate.
    AnimatedContent(
        state, Modifier.fillMaxSize(),
        transitionSpec = { fadeIn(tween(Motion.STANDARD, easing = Motion.Enter)) togetherWith fadeOut(tween(Motion.QUICK)) },
        contentKey = { it::class },
        label = "loadView",
    ) { s ->
        when (s) {
            Load.Loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = AccentText) }
            is Load.Failed -> Column(
                Modifier.fillMaxSize().padding(24.dp),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(s.message, color = TextSecondary, textAlign = TextAlign.Center)
                LineButton("Try again", onRetry)
            }
            is Load.Ready -> content(s.value)
        }
    }
}

/**
 * The app's one Switch. Material 3 draws a small thumb when off and a big one when on unless it has thumb content;
 * an empty icon-sized spacer in both states keeps the thumb the same full size, with no icon.
 */
@Composable
fun StereoSwitch(
    checked: Boolean,
    onCheckedChange: ((Boolean) -> Unit)?,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    colors: androidx.compose.material3.SwitchColors = androidx.compose.material3.SwitchDefaults.colors(
        checkedTrackColor = Accent, checkedThumbColor = OnAccent,
    ),
) {
    androidx.compose.material3.Switch(
        checked = checked, onCheckedChange = onCheckedChange, modifier = modifier, enabled = enabled, colors = colors,
        thumbContent = { Spacer(Modifier.size(androidx.compose.material3.SwitchDefaults.IconSize)) },
    )
}

/** The Stereo wordmark: letters in the primary text colour, with the e's and the arch in the live accent text colour. */
@Composable
fun Wordmark(modifier: Modifier = Modifier) {
    Box(modifier.aspectRatio(96f / 27f)) {
        androidx.compose.foundation.Image(painterResource(dev.dickey.stereo.R.drawable.wordmark_letters), contentDescription = "Stereo", modifier = Modifier.matchParentSize(),
            colorFilter = androidx.compose.ui.graphics.ColorFilter.tint(TextPrimary))
        androidx.compose.foundation.Image(
            painterResource(dev.dickey.stereo.R.drawable.wordmark_accent), contentDescription = null, modifier = Modifier.matchParentSize(),
            colorFilter = androidx.compose.ui.graphics.ColorFilter.tint(AccentText),
        )
    }
}
