package dev.dickey.stereo.data

import kotlin.math.abs
import kotlin.math.sqrt
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class GenreMapTest {
    private fun gi(name: String, songs: Int) = GenreMap.GenreIn(name, songs, songs / 10)
    private fun al(artist: String, vararg g: String) = GenreMap.AlbumIn(artist, g.toList())

    private fun fixture(): Pair<List<GenreMap.GenreIn>, List<GenreMap.AlbumIn>> {
        val g = listOf(gi("Rock", 500), gi("Indie", 300), gi("Punk", 200), gi("Techno", 400), gi("House", 250), gi("Ambient", 150), gi("Polka", 20))
        val a = ArrayList<GenreMap.AlbumIn>()
        repeat(6) {
            a += al("", "Rock", "Indie"); a += al("", "Rock", "Punk"); a += al("", "Techno", "House"); a += al("", "House", "Ambient")
        }
        a += al("", "Indie", "Punk"); a += al("", "Indie", "Punk"); a += al("", "Polka"); a += al("", "Rock", "Techno")
        return g to a
    }

    private fun GenreMap.Graph.id(n: String) = nodes.indexOfFirst { it.name == n }
    private fun GenreMap.Graph.dist(a: String, b: String): Double {
        val p = nodes[id(a)]; val q = nodes[id(b)]
        return sqrt((p.x - q.x) * (p.x - q.x) + (p.y - q.y) * (p.y - q.y))
    }

    @Test fun jaccardAndPruning() {
        val (g, a) = fixture()
        val gr = GenreMap.build(g, a)
        val r = gr.id("Rock"); val i = gr.id("Indie"); val t = gr.id("Techno")
        val e = gr.edges.first { minOf(r, i) == it.a && maxOf(r, i) == it.b }
        assertEquals(6.0 / 15.0, e.w, 1e-9) // Rock in 13 albums, Indie in 8, shared 6
        assertFalse(e.weak)
        assertTrue(gr.edges.none { setOf(it.a, it.b) == setOf(r, t) }) // one shared album, and both have stronger links
        assertTrue(gr.adj[gr.id("Polka")].isEmpty())
    }

    @Test fun communitiesSplitAndRankBySongs() {
        val (g, a) = fixture()
        val gr = GenreMap.build(g, a)
        val c = { n: String -> gr.nodes[gr.id(n)].color }
        assertEquals(c("Rock"), c("Indie")); assertEquals(c("Rock"), c("Punk")); assertEquals(c("Techno"), c("House"))
        assertNotEquals(c("Rock"), c("Techno"))
        assertEquals(0, c("Rock"))
        assertEquals(GenreMap.PALETTE_LEN, c("Polka"))
    }

    /** Genres that overlap only weakly (one album, one artist) are attached; only zero-overlap genres stay alone. */
    @Test fun weakLinksConnectEverythingThatOverlaps() {
        val (g0, a0) = fixture()
        val g = g0 + listOf("Zyxq", "Skiqq", "Shanx", "Yodx").map { gi(it, 30) }
        val a = a0 + listOf(
            al("x1", "Zyxq", "Rock"), al("x2", "Skiqq"), al("x2", "Indie"), al("x3", "Shanx", "Yodx"), al("", "Polka"),
        )
        val gr = GenreMap.build(g, a)
        val weak = { n: String -> gr.edges.count { (it.a == gr.id(n) || it.b == gr.id(n)) && it.weak } }
        for (n in listOf("Zyxq", "Skiqq", "Shanx", "Yodx")) {
            assertTrue("$n is alone", gr.adj[gr.id(n)].isNotEmpty())
            assertEquals(n, 1, weak(n))
        }
        assertTrue(gr.adj[gr.id("Zyxq")].contains(gr.id("Rock")))
        assertTrue(gr.adj[gr.id("Skiqq")].contains(gr.id("Indie")))
        assertTrue(gr.adj[gr.id("Shanx")].contains(gr.id("Yodx")))
        assertEquals(listOf("Polka"), gr.nodes.filterIndexed { i, _ -> gr.adj[i].isEmpty() }.map { it.name })
        assertTrue(gr.edges.filter { gr.nodes[it.a].songs >= 150 && gr.nodes[it.b].songs >= 150 }.none { it.weak })
    }

    @Test fun artistOverlapLinksGenresWithoutSharedAlbums() {
        val g = listOf(gi("Folk", 100), gi("Bluegrass", 90), gi("Doom", 50))
        val a = ArrayList<GenreMap.AlbumIn>()
        for (k in 0 until 3) { a += al("ar${k % 2}", "Folk"); a += al("ar${k % 2}", "Bluegrass") }
        a += al("ar9", "Doom")
        val gr = GenreMap.build(g, a)
        assertEquals(1, gr.edges.size)
        assertTrue(!gr.edges[0].weak && gr.edges[0].w > 0.0)
        assertTrue(gr.adj[gr.id("Doom")].isEmpty())
    }

    @Test fun tagVariantsMergeAndKeepTheBiggestName() {
        assertEquals(GenreMap.genreKey("Hip-Hop"), GenreMap.genreKey("hip hop"))
        assertEquals(GenreMap.genreKey("Hip Hop"), GenreMap.genreKey("HIP-HOP"))
        assertEquals(GenreMap.genreKey("Drum & Bass"), GenreMap.genreKey("Drum and Bass"))
        assertEquals(GenreMap.genreKey("Alt rock"), GenreMap.genreKey("Alternative Rock"))
        assertNotEquals(GenreMap.genreKey("Rock"), GenreMap.genreKey("Punk"))
        assertEquals("&", GenreMap.genreKey("&"))
        val g = listOf(gi("Hip hop", 120), gi("Hip-Hop", 300), gi("hip hop", 20), gi("Soul", 100))
        val a = listOf(al("", "Hip hop", "Soul"), al("", "Hip-Hop", "Soul"), al("", "hip hop", "Soul"))
        val gr = GenreMap.build(g, a)
        assertEquals(2, gr.nodes.size)
        val h = gr.nodes[0]
        assertEquals("Hip-Hop", h.name) // most songs among the variants
        assertEquals(440, h.songs); assertEquals(12 + 30 + 2, h.albums)
        assertEquals(1.0, gr.edges[0].w, 1e-9)
    }

    @Test fun layoutIsDeterministicFiniteAndSeparates() {
        val (g, a) = fixture()
        val g1 = GenreMap.build(g, a)
        assertEquals(g1, GenreMap.build(g, a))
        assertTrue(g1.nodes.all { it.x.isFinite() && it.y.isFinite() && abs(it.x) <= 1.0001 && abs(it.y) <= 1.0001 })
        val rock = listOf("Rock", "Indie", "Punk"); val elec = listOf("Techno", "House", "Ambient")
        val within = listOf("Rock" to "Indie", "Rock" to "Punk", "Indie" to "Punk", "Techno" to "House", "Techno" to "Ambient", "House" to "Ambient").map { g1.dist(it.first, it.second) }.average()
        val across = rock.flatMap { r -> elec.map { e -> g1.dist(r, e) } }.average()
        assertTrue("$within $across", within < across)
    }

    @Test fun scalesTo241Genres() {
        val g = (0 until 241).map { gi("g$it", 1000 - it) }
        val a = (0 until 3000).map { al("a${it % 97}", "g${it % 241}", "g${(it * 7 + it / 241) % 241}", "g${(it / 3) % 241}") }
        val t0 = System.nanoTime()
        val all = GenreMap.build(g, a)
        assertEquals(241, all.nodes.size)
        assertTrue("took ${(System.nanoTime() - t0) / 1e9}s", (System.nanoTime() - t0) / 1e9 < 5.0)
        assertEquals("g0", all.nodes[0].name)
        assertTrue(all.nodes.all { it.size > 0.0 && it.size <= 1.0 })
        assertEquals(1, all.fams.size) // all made-up names: one "Other" family
    }

    @Test fun emptyInput() {
        assertTrue(GenreMap.build(emptyList(), emptyList()).nodes.isEmpty())
    }

    @Test fun labelsAvoidEachOtherAndForcedOnesStay() {
        val q = { x: Double, y: Double, force: Boolean -> GenreMap.LabelReq(x, y, 8.0, 60.0, 16.0, force) }
        val out = GenreMap.placeLabels(listOf(q(100.0, 100.0, false), q(110.0, 100.0, false), q(100.0, 100.0, false), q(100.0, 100.0, true)))
        assertEquals(70.0 to 110.0, out[0]) // below
        assertNotNull(out[1]); assertNotEquals(out[0], out[1])
        val rect = { o: Pair<Double, Double> -> doubleArrayOf(o.first, o.second, o.first + 60, o.second + 16) }
        for (i in 0 until 3) for (j in i + 1 until 3) {
            val a = out[i]; val b = out[j]
            if (a != null && b != null) {
                val ra = rect(a); val rb = rect(b)
                assertFalse("$i $j", ra[0] < rb[2] && rb[0] < ra[2] && ra[1] < rb[3] && rb[1] < ra[3])
            }
        }
        assertNotNull(out[3]) // forced always lands
        assertTrue(GenreMap.proxAlpha(0.0, 120.0) == 1.0 && GenreMap.proxAlpha(120.0, 120.0) == 0.0 && GenreMap.proxAlpha(90.0, 120.0) in 0.0001..0.9999)
        assertTrue(GenreMap.labelThreshold(3.0) < GenreMap.labelThreshold(1.0))
    }

    // --- knowledge links (Genre map 3) ---

    /** A connected base of big genres, then one-off genres, each on one album of its own artist that tags nothing else. */
    private fun lib(base: List<String>, oneoffs: List<String>): Pair<MutableList<GenreMap.GenreIn>, MutableList<GenreMap.AlbumIn>> {
        val g = base.mapIndexed { i, n -> gi(n, 900 - i * 40) }.toMutableList()
        val a = ArrayList<GenreMap.AlbumIn>()
        for (i in base.indices) repeat(3) { a += al("", base[i], base[(i + 1) % base.size]) }
        oneoffs.forEachIndexed { i, n -> g += gi(n, 10 + i); a += al("solo$i", n) }
        return g to a
    }
    private fun GenreMap.Graph.linked(a: String, b: String) = adj[id(a)].contains(id(b))
    private fun GenreMap.Graph.weakBetween(a: String, b: String): Boolean {
        val x = minOf(id(a), id(b)); val y = maxOf(id(a), id(b))
        return edges.any { it.a == x && it.b == y && it.weak }
    }

    @Test fun nameTokensLinkToTheLongestShownGenre() {
        val (g, a) = lib(listOf("Blues", "Trance", "Hip Hop", "Rock", "Hardcore", "Breakbeat"), listOf("Chicago Blues", "Progressive Trance", "Hardcore Hip Hop", "Gothic Rock", "Breakbeat Hardcore", "Quuxify"))
        val gr = GenreMap.build(g, a)
        assertTrue(gr.linked("Chicago Blues", "Blues") && gr.weakBetween("Chicago Blues", "Blues"))
        assertTrue(gr.linked("Progressive Trance", "Trance"))
        assertTrue(gr.linked("Gothic Rock", "Rock"))
        assertTrue(gr.linked("Hardcore Hip Hop", "Hip Hop") && !gr.linked("Hardcore Hip Hop", "Hardcore"))
        assertTrue(gr.linked("Breakbeat Hardcore", "Breakbeat") || gr.linked("Breakbeat Hardcore", "Hardcore"))
        val e = gr.edges.first { gr.nodes[it.a].name == "Blues" && gr.weakBetween("Blues", gr.nodes[it.b].name) }
        assertEquals(GenreMap.KNOW_W, e.w, 0.0)
        assertTrue("a made-up word has nothing to link to", gr.adj[gr.id("Quuxify")].isEmpty())
    }

    @Test fun parentTableLinksToAShownParent() {
        val (g, a) = lib(listOf("Electronic", "Country", "Hip Hop", "Rock", "Soul"), listOf("Dubstep", "Nashville Sound", "Chicago Drill", "Blue-Eyed Soul", "Oldies", "Nightcore"))
        val gr = GenreMap.build(g, a)
        assertTrue(gr.linked("Dubstep", "Electronic"))
        assertTrue(gr.linked("Nashville Sound", "Country"))
        assertTrue(gr.linked("Chicago Drill", "Hip Hop"))
        assertTrue(gr.linked("Blue-Eyed Soul", "Soul"))
        assertTrue(gr.linked("Oldies", "Rock"))
        assertTrue(gr.linked("Nightcore", "Electronic"))
        assertTrue(gr.adj.all { it.isNotEmpty() })
    }

    @Test fun absentParentFallsBackToTheBiggestShownSibling() {
        var (g, a) = lib(listOf("Techno", "House", "Rock", "Indie"), listOf("Dubstep", "Footwork"))
        var gr = GenreMap.build(g, a)
        assertTrue(gr.linked("Dubstep", "Techno") && gr.weakBetween("Dubstep", "Techno"))
        assertTrue(gr.linked("Footwork", "Techno"))
        val l = lib(listOf("Rock", "Indie", "Punk"), listOf("Delta Blues", "Chicago Blues"))
        gr = GenreMap.build(l.first, l.second)
        assertTrue(gr.linked("Chicago Blues", "Delta Blues") || gr.linked("Delta Blues", "Chicago Blues"))
    }

    @Test fun libraryOverlapBeatsKnowledge() {
        val (g, a) = lib(listOf("Electronic", "Rock"), emptyList())
        g += gi("Dubstep", 40)
        a += al("x", "Dubstep", "Rock"); a += al("y", "Dubstep", "Rock")
        val gr = GenreMap.build(g, a)
        assertTrue(gr.linked("Dubstep", "Rock") && !gr.weakBetween("Dubstep", "Rock"))
        assertFalse(gr.linked("Dubstep", "Electronic"))
    }

    @Test fun aSmallComponentIsTiedToTheMainGraph() {
        val (g, a) = lib(listOf("Electronic", "Rock", "Indie"), emptyList())
        g += gi("Dubstep", 40); g += gi("Qwx", 30)
        a += al("z", "Dubstep", "Qwx")
        val gr = GenreMap.build(g, a)
        assertTrue(gr.linked("Dubstep", "Qwx"))
        assertTrue(gr.linked("Dubstep", "Electronic") && gr.weakBetween("Dubstep", "Electronic"))
    }

    @Test fun aliasesAndTranslationsMergeBeforeNodesAreMade() {
        val g = listOf(gi("Alternative Rock", 100), gi("Alt. Rock", 60), gi("Electronic", 300), gi("Electronica", 90), gi("Hip hop", 200), gi("Hip-Hop/Rap", 80),
            gi("Alternatif et Indé", 20), gi("Альтернативная музыка", 15), gi("Alternative", 50))
        val gr = GenreMap.build(g, emptyList())
        assertEquals(gr.nodes.map { it.name }.toString(), 5, gr.nodes.size)
        fun n(name: String) = gr.nodes[gr.id(name)].songs
        assertEquals(390, n("Electronic")); assertEquals(280, n("Hip hop")); assertEquals(160, n("Alternative Rock"))
        assertEquals(65, n("Alternative")); assertEquals(20, n("Alternatif et Indé"))
        assertEquals("Alternative Rock", GenreMap.canonical("Alt Rock"))
        assertEquals("Hip hop", GenreMap.canonical("Hip-Hop/Rap"))
        assertEquals("Electronic", GenreMap.canonical("Электроника"))
        assertEquals("Jazz", GenreMap.canonical("  Jazz "))
        val a = listOf(al("a", "Electronica", "Hip-Hop/Rap"), al("b", "Electronic", "Hip hop"), al("c", "Electronic", "Hip hop"))
        val e = GenreMap.build(g, a).edges.first { !it.weak }
        assertEquals(1.0, e.w, 1e-9)
    }

    @Test fun junkTagsNeverBecomeNodes() {
        for (j in listOf("www.mp3-ogg.ru", "Other", "other", "Unknown", "Genre", "", "  ", "2012", "1", "---", "http://example.org/x", "dj-site.com", "Should Be Public Domain", "Should Be Public D")) {
            assertTrue("$j should be junk", GenreMap.isJunk(j)); assertEquals(null, GenreMap.canonical(j))
        }
        for (ok in listOf("Rock", "P.Funk", "Alt. Rock", "Drum & Bass", "90s Rock", "Oi!", "Альтернативная музыка", "Lo-Fi", "Otherworldly")) assertFalse("$ok is a genre", GenreMap.isJunk(ok))
        val (g, a) = lib(listOf("Rock", "Indie", "Punk"), emptyList())
        listOf("www.mp3-ogg.ru", "Other", "Unknown", "", "2012", "Should Be Public Domain").forEachIndexed { i, j -> g += gi(j, 500); a += al("j$i", j, "Rock") }
        val gr = GenreMap.build(g, a)
        assertEquals(3, gr.nodes.size)
        assertTrue(gr.nodes.none { GenreMap.isJunk(it.name) })
    }

    @Test fun knowledgeEdgesAreWeakAndTheLayoutStaysSpread() {
        val base = listOf("Rock", "Electronic", "Hip Hop", "Jazz", "Country", "Pop", "Metal", "Blues")
        val ones = listOf("Gothic Rock", "Techno", "Dubstep", "Chicago Blues", "Nashville Sound", "Hardcore Hip Hop", "Dream Pop", "Doom Metal", "Bebop", "Trance", "Electro", "Footwork", "Chicago Drill", "Alt Country")
        val (g, a) = lib(base, ones)
        val gr = GenreMap.build(g, a)
        assertTrue(gr.adj.all { it.isNotEmpty() })
        assertTrue(gr.edges.count { it.weak } >= ones.size)
        val n = gr.nodes.size
        var min = Double.MAX_VALUE; var sum = 0.0
        for (i in 0 until n) for (j in i + 1 until n) {
            val d = sqrt((gr.nodes[i].x - gr.nodes[j].x).let { it * it } + (gr.nodes[i].y - gr.nodes[j].y).let { it * it })
            min = minOf(min, d); sum += d
        }
        assertTrue("$min", min > 0.005)
        assertTrue("${sum / (n * (n - 1) / 2)}", sum / (n * (n - 1) / 2) > 0.3)
    }

    // --- semantic zoom: families, aggregated edges, level of detail ---

    @Test fun familyAssignmentWalksParentsAndReadsNames() {
        val f = { n: String -> GenreMap.familyOf(n) }
        assertEquals("Rock", f("Rock"))
        assertEquals("Electronic", f("Techno"))
        assertEquals("Hip hop", f("Hip-Hop/Rap")) // alias
        assertEquals("Hip hop", f("Drill"))
        assertEquals("Electronic", f("Ambient")) // parents electronic, chill: the first wins
        assertEquals("Punk", f("Pop Punk"))
        assertEquals("Rock", f("Gothic Rock")) // not in the table: the word "Rock"
        assertEquals("Blues", f("Chicago Blues"))
        assertEquals("Soul/R&B", f("R&B"))
        assertEquals("Soul/R&B", f("Disco")) // soul first, funk second, both Soul/R&B
        assertEquals("Spoken word", f("Audiobook")) // talk
        assertEquals("Soundtrack", f("Film Scores"))
        assertEquals("Other", f("Qwixotic"))
        assertEquals("Other", f("Christmas")) // holiday has no family
        // the override map wins, matched by genreKey; an unknown family name becomes Other
        val o = mapOf(GenreMap.genreKey("Qwixotic") to "jazz", GenreMap.genreKey("Techno") to "Basement")
        assertEquals("Jazz", GenreMap.familyOf("Qwixotic", o))
        assertEquals("Other", GenreMap.familyOf("Techno", o))
        assertEquals("Electronic", GenreMap.familyOf("House", o))
        assertEquals("Other", GenreMap.familyNames().last())
        assertEquals(GenreMap.FAMILY_COLORS.size, GenreMap.familyNames().size)
    }

    /** Rock (Rock, Indie, Gothic Rock), Electronic (Techno, House, Ambient), Jazz (Jazz, Bebop) and a made-up word (Other). */
    private fun zoomLib(): GenreMap.Graph {
        val g = listOf(gi("Rock", 500), gi("Indie", 300), gi("Gothic Rock", 40), gi("Techno", 400), gi("House", 250), gi("Ambient", 150), gi("Jazz", 200), gi("Bebop", 60), gi("Qwixotic", 30))
        val a = ArrayList<GenreMap.AlbumIn>()
        repeat(5) {
            a += al("", "Rock", "Indie"); a += al("", "Rock", "Gothic Rock"); a += al("", "Techno", "House"); a += al("", "House", "Ambient"); a += al("", "Jazz", "Bebop")
        }
        repeat(3) { a += al("", "Rock", "Techno") }
        a += al("", "Rock", "Jazz"); a += al("", "Qwixotic", "Jazz")
        return GenreMap.build(g, a)
    }
    private fun GenreMap.Graph.fid(n: String) = fams.indexOfFirst { it.name == n }

    @Test fun familiesHoldTheirMembersSizedBySongs() {
        val g = zoomLib()
        assertEquals(listOf("Rock", "Electronic", "Jazz", "Other"), g.fams.map { it.name }) // table order, Other last
        val rock = g.fams[g.fid("Rock")]
        assertEquals(840, rock.songs)
        assertEquals(listOf("Rock", "Indie", "Gothic Rock"), rock.members.map { g.nodes[it].name }) // biggest first
        assertEquals(1, g.nodes[g.id("Indie")].rank)
        assertEquals(800, g.fams[g.fid("Electronic")].songs)
        assertEquals(1.0, rock.size, 1e-9)
        assertEquals(sqrt(260.0 / 840.0), g.fams[g.fid("Jazz")].size, 1e-9)
        assertEquals(0, rock.color)
        assertEquals(GenreMap.FAMILY_COLORS.size - 1, g.fams[g.fid("Other")].color)
    }

    @Test fun familyEdgesAggregateGenreEdgesAcrossFamilies() {
        val g = zoomLib()
        val want = HashMap<Pair<Int, Int>, Pair<Double, Int>>()
        for (e in g.edges) {
            val a = g.nodes[e.a].fam; val b = g.nodes[e.b].fam
            if (a != b) want.merge(minOf(a, b) to maxOf(a, b), e.w to 1) { x, y -> (x.first + y.first) to (x.second + y.second) }
        }
        assertTrue(g.famEdges.isNotEmpty())
        for (fe in g.famEdges) {
            assertTrue(fe.a < fe.b)
            val w = want.getValue(fe.a to fe.b)
            assertEquals(w.first, fe.w, 1e-12); assertEquals(w.second, fe.n)
        }
        val rt = g.famEdges.first { it.a == minOf(g.fid("Rock"), g.fid("Electronic")) && it.b == maxOf(g.fid("Rock"), g.fid("Electronic")) }
        assertTrue(rt.w > 0.0 && rt.n >= 1)
        assertEquals(g.famEdges.sortedWith(compareBy({ it.a }, { it.b })), g.famEdges)
    }

    @Test fun familyEdgesKeepEachFamilysStrongest() {
        val fam = listOf(0, 1, 2, 3, 4, 5)
        val star = (1..5).map { GenreMap.Edge(0, it, it / 10.0, false) }
        assertEquals(5, GenreMap.familyEdges(star, fam, 6).size)
        val clique = ArrayList<GenreMap.Edge>()
        for (a in 0 until 6) for (b in a + 1 until 6) clique += GenreMap.Edge(a, b, 0.1 + (a * 6 + b) / 100.0, false)
        val fe = GenreMap.familyEdges(clique, fam, 6)
        assertTrue("${fe.size}", fe.size < 15 && fe.size >= 9)
        val deg = IntArray(6)
        for (x in fe) { deg[x.a]++; deg[x.b]++ }
        assertTrue(deg.all { it >= GenreMap.FAM_PER })
    }

    @Test fun familyBubbleSitsAtTheCentroidOfItsMembers() {
        val g = zoomLib()
        for (f in g.fams) {
            val n = f.members.size.toDouble()
            val cx = f.members.sumOf { g.nodes[it].x } / n; val cy = f.members.sumOf { g.nodes[it].y } / n
            assertEquals(f.name, cx, f.x, 1e-12); assertEquals(f.name, cy, f.y, 1e-12)
            assertEquals(f.members.maxOf { sqrt((g.nodes[it].x - cx) * (g.nodes[it].x - cx) + (g.nodes[it].y - cy) * (g.nodes[it].y - cy)) }, f.spread, 1e-12)
            val i = f.members[0]
            assertEquals(f.x to f.y, GenreMap.drawnPos(g, i, 0.0))
            assertEquals(g.nodes[i].x to g.nodes[i].y, GenreMap.drawnPos(g, i, 1.0))
            assertEquals((f.x + g.nodes[i].x) / 2.0, GenreMap.drawnPos(g, i, 0.5).first, 1e-12)
        }
    }

    @Test fun familiesClusterInTheOneLayout() {
        val (g, a) = digestLibrary()
        val gr = GenreMap.build(g, a)
        assertTrue(gr.fams.size >= 8)
        val own = gr.nodes.filter { gr.fams[it.fam].members.size > 1 }.map { sqrt((it.x - gr.fams[it.fam].x) * (it.x - gr.fams[it.fam].x) + (it.y - gr.fams[it.fam].y) * (it.y - gr.fams[it.fam].y)) }
        val between = ArrayList<Double>()
        for (i in gr.fams.indices) for (j in i + 1 until gr.fams.size) between += sqrt((gr.fams[i].x - gr.fams[j].x) * (gr.fams[i].x - gr.fams[j].x) + (gr.fams[i].y - gr.fams[j].y) * (gr.fams[i].y - gr.fams[j].y))
        assertTrue("${own.average()} vs ${between.average()}", own.average() * 2.0 < between.average())
    }

    @Test fun levelOfDetailRisesWithZoomAndHasHysteresis() {
        val zm = GenreMap.Z_MAJOR; val za = GenreMap.Z_ALL; val ex = GenreMap.LOD_EXIT
        assertEquals(0, GenreMap.lodLevel(1.0, 0))
        assertEquals(0, GenreMap.lodLevel(zm - 0.01, 0))
        assertEquals(1, GenreMap.lodLevel(zm, 0))
        assertEquals(1, GenreMap.lodLevel(za - 0.01, 1))
        assertEquals(2, GenreMap.lodLevel(za, 1))
        assertEquals(2, GenreMap.lodLevel(10.0, 0))
        assertEquals(1, GenreMap.lodLevel(zm - 0.01, 1))
        assertEquals(1, GenreMap.lodLevel(zm * ex + 0.01, 1))
        assertEquals(0, GenreMap.lodLevel(zm * ex - 0.01, 1))
        assertEquals(2, GenreMap.lodLevel(za - 0.01, 2))
        assertEquals(1, GenreMap.lodLevel(za * ex - 0.01, 2))
        var level = 0; var flips = 0
        for (k in 0 until 200) {
            val z = zm + 0.04 * kotlin.math.sin(k * 0.9)
            val next = GenreMap.lodLevel(z, level)
            if (next != level) flips++
            level = next
        }
        assertTrue("$flips flips", flips <= 1)
        assertTrue(GenreMap.minSize(0, 5.0).isInfinite())
        assertTrue(GenreMap.minSize(1, zm) > GenreMap.minSize(1, 3.0) && GenreMap.minSize(1, 3.0) > GenreMap.minSize(1, za))
        assertEquals(0.0, GenreMap.minSize(2, 5.0), 0.0)
    }

    @Test fun lodTargetsOpenOnlyWhatIsInViewAndGrowWithZoom() {
        val g = zoomLib()
        val all = GenreMap.View(-1.1, -1.1, 1.1, 1.1)
        val t0 = GenreMap.lodTargets(g, 0, 1.0, all)
        assertTrue(t0.open.none { it } && t0.show.none { it })
        val t2 = GenreMap.lodTargets(g, 2, 5.0, all)
        assertTrue(t2.open.all { it } && t2.show.all { it })
        val t1 = GenreMap.lodTargets(g, 1, GenreMap.Z_MAJOR, all)
        assertTrue(t1.open.all { it })
        for (f in g.fams) for (i in f.members.take(GenreMap.ALWAYS_TOP)) assertTrue(g.nodes[i].name, t1.show[i])
        assertFalse(t1.show[g.id("Gothic Rock")])
        val shown = { t: GenreMap.Targets -> t.show.count { it } }
        val late = GenreMap.lodTargets(g, 1, GenreMap.Z_ALL - 0.01, all)
        assertTrue(shown(late) >= shown(t1)); assertTrue(shown(t2) >= shown(late))
        val e = g.fams[g.fid("Electronic")]
        val tiny = GenreMap.View(e.x - 0.001, e.y - 0.001, e.x + 0.001, e.y + 0.001)
        if (g.fams.all { it.name == "Electronic" || abs(it.x - e.x) > 0.2 || abs(it.y - e.y) > 0.2 }) {
            val t = GenreMap.lodTargets(g, 2, 8.0, tiny)
            g.fams.forEachIndexed { k, f -> assertEquals(f.name, f.name == "Electronic", t.open[k]) }
        }
        assertTrue(GenreMap.lodTargets(g, 2, 8.0, GenreMap.View(50.0, 50.0, 51.0, 51.0)).open.none { it })
    }

    @Test fun familyFocusOpensTheFamilyAndEasingConverges() {
        val g = zoomLib()
        for (k in g.fams.indices) {
            val z = GenreMap.familyFocus(g, k)
            assertTrue(z >= GenreMap.Z_MAJOR * 1.25 - 1e-9 && z <= GenreMap.Z_ALL * 0.9 + 1e-9)
            assertEquals(1, GenreMap.lodLevel(z, 0))
        }
        var x = 0.0; var prev = 0.0
        repeat(120) { x = GenreMap.ease(x, 1.0, 1.0 / 60.0); assertTrue(x >= prev && x <= 1.0); prev = x }
        assertEquals(1.0, x, 0.0)
        assertTrue(GenreMap.ease(0.0, 1.0, 0.016) > 0.0 && GenreMap.ease(0.0, 1.0, 0.016) < 0.5)
        assertEquals(0.3, GenreMap.ease(0.3, 0.3, 1.0), 0.0)
    }

    @Test fun semanticZoomGraphIsDeterministic() {
        assertEquals(zoomLib(), zoomLib())
        val (g, a) = digestLibrary()
        assertEquals(GenreMap.build(g, a), GenreMap.build(g, a))
    }

    private fun digestLibrary(): Pair<List<GenreMap.GenreIn>, List<GenreMap.AlbumIn>> {
        val names = listOf(
            "Rock", "Electronic", "Hip Hop", "Jazz", "Blues", "Country", "Pop", "Metal", "Soul", "Folk", "Gothic Rock", "Techno", "Dubstep", "Chicago Blues", "Nashville Sound", "Hardcore Hip Hop", "Progressive Trance", "Trance", "Alt. Rock",
            "Alternative Rock", "Electronica", "Hip-Hop/Rap", "Alternatif et Indé", "Альтернативная музыка", "Latin", "Ranchera", "Soundtrack", "Film Scores", "Musical Theatre", "Oldies", "Rock & Roll", "Lo-Fi", "Nightcore", "P.Funk", "Funk", "Blue-Eyed Soul",
            "Other", "www.mp3-ogg.ru", "Qwixotic", "2012", "Spoken Word", "Drill", "Footwork", "Breakbeat", "Breakbeat Hardcore",
        )
        val g = names.mapIndexed { i, n -> gi(n, 900 - 17 * i) }
        val a = (0 until 150).map { i -> al("a${i % 23}", names[i % names.size], names[(i * 7 + 3) % names.size]) }
        return g to a
    }

    private fun digest(gr: GenreMap.Graph): ULong {
        var h = 0xcbf29ce484222325UL
        fun feed(s: String) { for (b in s.encodeToByteArray() + byteArrayOf(0)) { h = h xor (b.toULong() and 0xFFUL); h *= 0x100000001b3UL } }
        for (n in gr.nodes) feed("${n.name}|${n.songs}|${n.color}|${gr.fams[n.fam].name}|${n.rank}")
        for (f in gr.fams) feed("${f.name}|${f.color}|${f.songs}|${f.albums}|${f.members}")
        for (e in gr.famEdges) feed("${e.a}-${e.b}-${e.n}-${String.format(java.util.Locale.ROOT, "%.9f", e.w)}")
        for (e in gr.edges) feed("${e.a}-${e.b}-${e.weak}-${String.format(java.util.Locale.ROOT, "%.9f", e.w)}")
        return h
    }

    /** The same library must give the same graph as on Linux: this digest is asserted in genre_map.rs too. */
    @Test fun graphIsDeterministicAndMatchesTheLinuxDigest() {
        val (g, a) = digestLibrary()
        val g1 = GenreMap.build(g, a)
        assertEquals(g1, GenreMap.build(g, a))
        assertEquals("update the digest here and in genre_map.rs", 18181090854506584707UL, digest(g1))
    }

    /** The generated tables are what linux/data/genre_knowledge.txt says (skipped when the Linux tree is not next to android/). */
    @Test fun generatedTablesMatchTheSourceFile() {
        val f = java.io.File("../../linux/data/genre_knowledge.txt")
        org.junit.Assume.assumeTrue(f.exists())
        val lines = f.readLines().map { it.trim() }
        var kids = 0
        for (l in lines.filter { it.startsWith("parent ") }) {
            val (p, c) = l.removePrefix("parent ").split(" = ", limit = 2)
            for (k in c.split(",").map { it.trim().lowercase() }.filter { it.isNotEmpty() && it != p.trim().lowercase() }) {
                kids++
                val e = GenreKnowledge.PARENTS.firstOrNull { it.first == k }
                assertNotNull("$k missing from the generated table", e)
                assertTrue("$k lost parent $p", p.trim().lowercase() in e!!.second)
            }
        }
        assertTrue(kids > 600 && GenreKnowledge.PARENTS.size > 450)
        assertEquals(lines.count { it.startsWith("alias ") }, GenreKnowledge.ALIASES.size)
    }
}
