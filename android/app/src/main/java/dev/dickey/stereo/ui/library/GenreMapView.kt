package dev.dickey.stereo.ui.library

import dev.dickey.stereo.ui.components.LineButton
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import dev.dickey.stereo.ui.components.QuietButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.dickey.stereo.LocalContainer
import dev.dickey.stereo.api.Genre
import dev.dickey.stereo.api.SubsonicClient
import dev.dickey.stereo.data.AuthRepository
import dev.dickey.stereo.data.GenreMap
import dev.dickey.stereo.data.GenreStore
import dev.dickey.stereo.ui.theme.OnAccent
import dev.dickey.stereo.ui.theme.Accent
import dev.dickey.stereo.ui.theme.AccentText
import dev.dickey.stereo.ui.theme.Background
import dev.dickey.stereo.ui.theme.Raised
import dev.dickey.stereo.ui.theme.TextMuted
import dev.dickey.stereo.ui.theme.TextPrimary
import dev.dickey.stereo.ui.theme.TextSecondary
import dev.dickey.stereo.ui.theme.Track
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.pow
import kotlin.math.min
import kotlin.math.sqrt

sealed interface MapLoad {
    data object Loading : MapLoad
    data class Ready(val graph: GenreMap.Graph) : MapLoad
    data class Failed(val message: String) : MapLoad
}

/**
 * Builds the genre graph off the main thread and keeps it: the album genre lists are fetched once per account and the
 * graph (every genre, one layout) is computed once. Lives as long as the Library screen's view-model store.
 */
class GenreMapModel(
    private val albumIns: suspend () -> List<GenreMap.AlbumIn>,
    private val genres: List<Genre>,
    /** The server's cleaned genres and graph, or null: then the raw tags and the built-in table build the map. */
    private val clean: GenreStore?,
) : ViewModel() {
    private val _state = MutableStateFlow<MapLoad>(MapLoad.Loading)
    val state: StateFlow<MapLoad> = _state.asStateFlow()
    private var graph: GenreMap.Graph? = null
    private var job: kotlinx.coroutines.Job? = null

    fun show() {
        graph?.let { _state.value = MapLoad.Ready(it); return }
        _state.value = MapLoad.Loading
        job?.cancel()
        job = viewModelScope.launch {
            try {
                val g = if (clean != null && clean.graphReady) {
                    val (cg, edges) = clean.mapInput()
                    withContext(Dispatchers.Default) { GenreMap.buildClean(cg, edges) }
                } else {
                    val ag = albumIns()
                    withContext(Dispatchers.Default) { GenreMap.build(genres.map { GenreMap.GenreIn(it.value, it.songCount, it.albumCount) }, ag) }
                }
                graph = g
                _state.value = MapLoad.Ready(g)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                _state.value = MapLoad.Failed(AuthRepository.describe(e))
            }
        }
    }
}

/**
 * Library > Genres > Map: semantic zoom. Zoomed out it shows one bubble per genre family; zooming into an area splits
 * the families there into their genres (the layout is computed once, the view only decides what is visible and eases it
 * in) and a tap on a family bubble flies into it. Drag to pan, pinch to zoom; tap a genre to light its neighbours, tap it
 * again (or Open) to open it. A tap on empty space near a cluster names that cluster's genres and lights its community.
 */
@Composable
fun GenreMapView(genres: List<Genre>, clean: GenreStore?, onGenre: (String) -> Unit) {
    val container = LocalContainer.current
    // a new cleaned version builds a new map; the raw-tag map is one per account
    val model = viewModel<GenreMapModel>(key = "genre-map:${container.accountKey()}:${if (clean?.graphReady == true) clean.version else 0.0}") {
        GenreMapModel({ container.allAlbums().map { it.genreIn() } }, genres, clean)
    }
    LaunchedEffect(Unit) { model.show() }
    val state by model.state.collectAsState()
    Box(Modifier.fillMaxSize()) {
        when (val s = state) {
            is MapLoad.Loading -> Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally) {
                CircularProgressIndicator(color = AccentText, modifier = Modifier.size(28.dp))
                Text("Building the map…", color = TextSecondary, fontSize = 13.sp, modifier = Modifier.padding(top = 12.dp))
            }
            is MapLoad.Failed -> Column(Modifier.align(Alignment.Center).padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(s.message, color = TextSecondary)
                LineButton("Try again", { model.show() })
            }
            is MapLoad.Ready -> MapCanvas(s.graph, onGenre, Modifier.fillMaxSize())
        }
    }
}

/** What a tap or hover landed on: a genre or a family bubble. */
private class MapHit(val fam: Boolean, val idx: Int)

/** An animated move of the view to a zoom and a graph-space centre. */
private class Fly(val z0: Double, val z1: Double, val c0x: Double, val c0y: Double, val c1x: Double, val c1y: Double) { var t0 = 0L }

private const val FLY_SECS = 0.55

@Composable
private fun MapCanvas(graph: GenreMap.Graph, onGenre: (String) -> Unit, modifier: Modifier) {
    var zoom by remember(graph) { mutableFloatStateOf(1f) }
    var pan by remember(graph) { mutableStateOf(Offset.Zero) }
    var selected by remember(graph) { mutableStateOf<Int?>(null) }
    // where the last tap on empty space near a cluster landed (screen px): labels that cluster
    var probe by remember(graph) { mutableStateOf<Offset?>(null) }
    val density = LocalDensity.current.density
    val measurer = rememberTextMeasurer()
    var size by remember { mutableStateOf(Offset(1f, 1f)) }

    // detail level and the eased cross-fade values: how far each family has opened, how visible each genre is
    val famOpen = remember(graph) { DoubleArray(graph.fams.size) }
    val nodeA = remember(graph) { DoubleArray(graph.nodes.size) }
    val anim = remember(graph) { object { var level = 0; var fly: Fly? = null; var last = 0L } }
    var tick by remember(graph) { mutableIntStateOf(0) }
    var wake by remember(graph) { mutableIntStateOf(0) }

    fun base() = min(size.x, size.y) / 2f * 0.86f
    fun toScreen(x: Double, y: Double): Offset { val s = base() * zoom; return Offset(size.x / 2f + pan.x + x.toFloat() * s, size.y / 2f + pan.y + y.toFloat() * s) }
    fun scale() = zoom.toDouble().pow(0.4).toFloat().coerceIn(0.7f, 1.9f) * (base() / (300f * density)).coerceIn(0.55f, 1f)
    fun radius(sz: Double): Float = (5f + 14f * sz.toFloat()) * density * scale()
    fun famRadius(sz: Double): Float = (11f + 28f * sz.toFloat()) * density * scale()
    fun nodePos(i: Int): Offset { val (x, y) = GenreMap.drawnPos(graph, i, famOpen[graph.nodes[i].fam]); return toScreen(x, y) }
    fun viewRect(): GenreMap.View {
        val s = (base() * zoom).toDouble()
        val hx = size.x / 2.0; val hy = size.y / 2.0
        return GenreMap.View((-hx - pan.x) / s, (-hy - pan.y) / s, (hx - pan.x) / s, (hy - pan.y) / s)
    }
    fun setView(z: Double, cx: Double, cy: Double) {
        zoom = z.toFloat().coerceIn(0.5f, 10f)
        val s = base() * zoom
        pan = Offset((-cx * s).toFloat(), (-cy * s).toFloat())
    }
    fun flyTo(z: Double, cx: Double, cy: Double) {
        val s = (base() * zoom).toDouble()
        anim.fly = Fly(zoom.toDouble(), z, -pan.x / s, -pan.y / s, cx, cy)
        probe = null
        wake++
    }

    /** One animation frame: advance a fly, then ease the detail towards its targets. True while anything is moving. */
    fun step(now: Long): Boolean {
        val dt = if (anim.last == 0L) 1.0 / 60 else ((now - anim.last) / 1e9).coerceIn(0.0, 0.1)
        anim.last = now
        var busy = false
        anim.fly?.let { f ->
            if (f.t0 == 0L) f.t0 = now
            val t = ((now - f.t0) / 1e9 / FLY_SECS).coerceIn(0.0, 1.0)
            val e = t * t * (3.0 - 2.0 * t)
            if (t >= 1.0) anim.fly = null else busy = true
            setView(f.z0 * (f.z1 / f.z0).pow(e), f.c0x + (f.c1x - f.c0x) * e, f.c0y + (f.c1y - f.c0y) * e)
        }
        anim.level = GenreMap.lodLevel(zoom.toDouble(), anim.level)
        val t = GenreMap.lodTargets(graph, anim.level, zoom.toDouble(), viewRect())
        for (k in famOpen.indices) { val tgt = if (t.open[k]) 1.0 else 0.0; famOpen[k] = GenreMap.ease(famOpen[k], tgt, dt); if (famOpen[k] != tgt) busy = true }
        for (i in nodeA.indices) { val tgt = if (t.show[i]) 1.0 else 0.0; nodeA[i] = GenreMap.ease(nodeA[i], tgt, dt); if (nodeA[i] != tgt) busy = true }
        // a selection whose genre has faded out is dropped
        selected?.let { if (!t.show[it] && nodeA[it] < 0.02) selected = null }
        if (!busy) anim.last = 0L
        return busy
    }
    LaunchedEffect(graph, wake) {
        while (true) {
            val busy = withFrameNanos { step(it) }
            tick++
            if (!busy) break
        }
    }

    /** The visible genre or family bubble under [p]: genres win over a bubble. */
    fun hit(p: Offset): MapHit? {
        var best = -1
        var bestD = Float.MAX_VALUE
        graph.nodes.forEachIndexed { i, n ->
            if (nodeA[i] < 0.5) return@forEachIndexed
            val d = (nodePos(i) - p).getDistance()
            if (d <= max(radius(n.size), 14f * density) && d < bestD) { best = i; bestD = d }
        }
        if (best >= 0) return MapHit(false, best)
        var bf = -1
        bestD = Float.MAX_VALUE
        graph.fams.forEachIndexed { k, f ->
            if (1.0 - famOpen[k] < 0.5) return@forEachIndexed
            val d = (toScreen(f.x, f.y) - p).getDistance()
            if (d <= max(famRadius(f.size), 16f * density) && d < bestD) { bf = k; bestD = d }
        }
        return if (bf >= 0) MapHit(true, bf) else null
    }

    /** Proximity per node (0..1, faded by distance from [p]) and the nearest visible node that has any, or -1. */
    fun proximity(p: Offset): Pair<DoubleArray, Int> {
        val reach = GenreMap.reach(zoom.toDouble()) * density
        val out = DoubleArray(graph.nodes.size)
        var nearest = -1
        var nearestD = Double.MAX_VALUE
        graph.nodes.forEachIndexed { i, n ->
            if (nodeA[i] < 0.05) return@forEachIndexed
            val d = (nodePos(i) - p).getDistance() - radius(n.size).toDouble()
            out[i] = GenreMap.proxAlpha(d, reach) * nodeA[i]
            if (out[i] > 0.0 && nodeA[i] > 0.5 && d < nearestD) { nearest = i; nearestD = d }
        }
        return out to nearest
    }

    Box(modifier) {
        Canvas(
            Modifier.fillMaxSize()
                .pointerInput(graph) {
                    detectTransformGestures { centroid, dragPan, zoomChange, _ ->
                        anim.fly = null
                        val z = (zoom * zoomChange).coerceIn(0.5f, 10f)
                        val k = z / zoom
                        val c = Offset(size.x / 2f, size.y / 2f)
                        // keep the graph point under the fingers where it is, then follow the drag
                        pan = Offset(centroid.x - c.x - (centroid.x - c.x - pan.x) * k, centroid.y - c.y - (centroid.y - c.y - pan.y) * k) + dragPan
                        zoom = z
                        probe = null
                        wake++ // zooming or panning changes what is in view
                    }
                }
                .pointerInput(graph) {
                    detectTapGestures { p ->
                        val h = hit(p)
                        probe = if (h == null && proximity(p).second >= 0) p else null
                        when {
                            h == null -> selected = null
                            h.fam -> flyTo(GenreMap.familyFocus(graph, h.idx), graph.fams[h.idx].x, graph.fams[h.idx].y)
                            h.idx == selected -> onGenre(graph.nodes[h.idx].name)
                            else -> selected = h.idx
                        }
                    }
                },
        ) {
            tick // redraw on every animation frame
            size = Offset(this.size.width, this.size.height)
            val sel = selected
            fun near(i: Int) = sel == null || sel == i || graph.adj[sel].contains(i)
            fun fa(k: Int) = (1.0 - famOpen[k]).toFloat()
            // proximity: only without a selection, which keeps its own look
            val pp = probe
            val (prox, nearest) = if (sel == null && pp != null) proximity(pp) else DoubleArray(graph.nodes.size) to -1
            val group = if (nearest >= 0) graph.group(nearest) else null
            val gk = if (nearest >= 0) prox[nearest].toFloat() else 0f
            // family links: the aggregated edges, there while both bubbles are
            val wmax = max(graph.famEdges.maxOfOrNull { it.w } ?: 1e-9, 1e-9)
            for (e in graph.famEdges) {
                val a = fa(e.a) * fa(e.b)
                if (a < 0.02f) continue
                val r = (e.w / wmax).toFloat()
                drawLine(TextSecondary.copy(alpha = (0.16f + 0.34f * r) * a), toScreen(graph.fams[e.a].x, graph.fams[e.a].y), toScreen(graph.fams[e.b].x, graph.fams[e.b].y), strokeWidth = (1f + 4f * r) * density, cap = StrokeCap.Round)
            }
            for (e in graph.edges) {
                val vis = min(nodeA[e.a], nodeA[e.b]).toFloat()
                if (vis < 0.02f) continue
                val lit = sel != null && (sel == e.a || sel == e.b)
                val fade = if (e.weak) 0.45f else 1f
                val w = e.w.toFloat()
                val (color, width) = when {
                    lit -> AccentText.copy(alpha = 0.9f * vis) to 1.5f + 2.5f * w
                    group != null && group[e.a] && group[e.b] -> AccentText.copy(alpha = (0.18f + 0.45f * gk) * max(fade, 0.6f) * vis) to 1f + 2f * w
                    else -> {
                        val base = if (sel != null) 0.10f else (0.18f + 0.35f * w) * (1f - 0.4f * gk)
                        TextSecondary.copy(alpha = base * fade * vis) to (0.8f + 2f * w) * (if (e.weak) 0.7f else 1f)
                    }
                }
                drawLine(color, nodePos(e.a), nodePos(e.b), strokeWidth = width * density, cap = StrokeCap.Round)
            }
            // family bubbles, then genres (biggest last so small genres never hide a big one's label)
            for ((k, f) in graph.fams.withIndex()) {
                val a = fa(k)
                if (a < 0.02f) continue
                val c = toScreen(f.x, f.y)
                val r = famRadius(f.size)
                drawCircle(Color(GenreMap.FAMILY_COLORS[f.color]).copy(alpha = 0.95f * a), r, c)
                drawCircle(Background.copy(alpha = 0.35f * a), r, c, style = Stroke(2f * density))
            }
            for (i in graph.nodes.indices.reversed()) {
                val vis = nodeA[i].toFloat()
                if (vis < 0.02f) continue
                val n = graph.nodes[i]
                val p = nodePos(i)
                val r = radius(n.size)
                val a = when {
                    sel != null -> if (near(i)) 1f else 0.22f
                    group != null && !group[i] -> 1f - 0.4f * gk
                    else -> 1f
                }
                drawCircle(Color(GenreMap.FAMILY_COLORS[graph.fams[n.fam].color]).copy(alpha = a * vis), r, p)
                if (sel == i) drawCircle(TextPrimary, r + 2.5f * density, p, style = Stroke(2f * density))
            }
            // labels: family names always (while a bubble shows); genres: the selection and its neighbours, else the big
            // ones (more as you zoom in) and the ones near the tap, fading by distance. Priority = forced, family, song
            // count; placeLabels skips what would pile up. A family is `nodes.size + k`.
            val nn = graph.nodes.size
            val thr = GenreMap.labelThreshold(zoom.toDouble())
            class Cand(val c: Int, val alpha: Float, val force: Boolean)
            val cands = ArrayList<Cand>()
            for (k in graph.fams.indices) if (fa(k) > 0.03f) cands += Cand(nn + k, fa(k), true)
            for ((i, n) in graph.nodes.withIndex()) {
                val vis = nodeA[i].toFloat()
                if (vis < 0.03f) continue
                if (sel != null) { if (near(i)) cands += Cand(i, vis, true) }
                else {
                    val a = if (n.size > thr) 1f else prox[i].toFloat()
                    if (a * vis > 0.03f) cands += Cand(i, a * vis, false)
                }
            }
            fun songs(c: Int) = if (c >= nn) graph.fams[c - nn].songs else graph.nodes[c].songs
            cands.sortWith(compareByDescending<Cand> { it.force }.thenByDescending { it.c >= nn }.thenByDescending { songs(it.c) }.thenBy { it.c })
            val layouts = cands.map { c ->
                val isFam = c.c >= nn
                val bold = isFam || sel == c.c
                val style = TextStyle(color = if (bold || c.c == nearest) TextPrimary else TextSecondary, fontSize = 12.sp, fontWeight = if (bold) FontWeight.Bold else FontWeight.Normal, background = Background.copy(alpha = 0.6f))
                measurer.measure(if (isFam) graph.fams[c.c - nn].name else graph.nodes[c.c].name, style, maxLines = 1, overflow = TextOverflow.Ellipsis, constraints = Constraints(maxWidth = (130 * density).toInt()))
            }
            val reqs = cands.mapIndexed { k, c ->
                val (p, r) = if (c.c >= nn) toScreen(graph.fams[c.c - nn].x, graph.fams[c.c - nn].y) to famRadius(graph.fams[c.c - nn].size) else nodePos(c.c) to radius(graph.nodes[c.c].size)
                GenreMap.LabelReq(p.x.toDouble(), p.y.toDouble(), r.toDouble(), layouts[k].size.width.toDouble(), layouts[k].size.height.toDouble(), c.force)
            }
            val spots = GenreMap.placeLabels(reqs)
            for (k in cands.indices.reversed()) {
                val (lx, ly) = spots[k] ?: continue
                drawText(layouts[k], topLeft = Offset(lx.toFloat(), ly.toFloat()), alpha = cands[k].alpha)
            }
        }
        QuietButton(onClick = { selected = null; flyTo(1.0, 0.0, 0.0) }, modifier = Modifier.align(Alignment.TopEnd).heightIn(min = 44.dp)) {
            Text("Fit", color = AccentText, fontSize = 13.sp)
        }
        val sel = selected
        if (sel != null) {
            val n = graph.nodes[sel]
            Row(
                Modifier.align(Alignment.BottomCenter).padding(16.dp).fillMaxWidth()
                    .background(Raised, RoundedCornerShape(14.dp)).border(1.dp, Track, RoundedCornerShape(14.dp))
                    .padding(start = 16.dp, top = 10.dp, end = 10.dp, bottom = 10.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Column(Modifier.weight(1f)) {
                    Text(n.name, color = TextPrimary, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text("${n.albums} albums · ${n.songs} songs · ${graph.adj[sel].size} related", color = TextMuted, fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                Button(onClick = { onGenre(n.name) }, colors = ButtonDefaults.buttonColors(containerColor = Accent, contentColor = OnAccent)) { Text("Open") }
            }
        } else {
            Text("Zoom in to see more, tap a bubble to dive in", color = TextMuted, fontSize = 12.sp, modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = 12.dp))
        }
    }
}
