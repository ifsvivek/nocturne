// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.qa

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import androidx.test.uiautomator.Direction
import io.github.ifsvivek.nocturne.core.LibraryQuery
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters

/** The flows of a phone or a tablet, by touch. Each test stands alone. */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class PhoneTest : Qa() {
    @Before fun onlyTouch() = assumeTrue(!tv)

    // ---- signing in

    @Test
    fun a1_addressErrors() {
        fresh()
        for ((typed, says) in listOf("$host:1" to "No server found", "nonsense" to "No server found", "http://" to "No server found", "$proxy/nothing/here" to "No server found")) {
            toServer(typed)
            find(By.textContains(says), 40_000)
        }
        mode("html")
        toServer(proxy)
        find(By.textContains("No server found"), 20_000)
        mode("ok")
        // The certificate of 18102 is signed by nobody: refused, and the app says why.
        toServer("https://$host:18102")
        find(By.textContains("certificate"), 20_000)
        shot("certificate")
        check(look(tag("user")) == null) { "went on without a trusted certificate" }
        toServer("$proxy/")
        find(tag("user"))
    }

    @Test
    fun a2_noNetwork() {
        fresh()
        sh("cmd connectivity airplane-mode enable")
        try {
            Thread.sleep(2_000)
            toServer(proxy)
            find(By.textContains("No server found"), 30_000)
        } finally {
            sh("cmd connectivity airplane-mode disable")
        }
        until(40_000, "network does not come back") { mode("ok"); true }
        toServer(proxy)
        find(tag("user"), 30_000)
    }

    @Test
    fun a3_wrongPasswordThenTheLimit() {
        val user = "limit${System.currentTimeMillis() % 100_000}"
        admin("POST", "users", """{"name":"$user","password":"right-password"}""")
        fresh()
        toServer(proxy)
        find(tag("user"))
        credentials(user, "wrong")
        find(By.textContains("Wrong name or password"))
        shot("wrong")
        for (i in 0..7) {
            if (look(By.textContains("Too many attempts")) != null) break
            tap(tag("signin"))
            Thread.sleep(1_500)
        }
        find(By.textContains("Too many attempts"))
        shot("limit")
        // Another account is not locked out.
        credentials(name, pass)
        find(tag("home"), 20_000)
    }

    @Test
    fun a4_quickConnect() {
        board("restart") // forgets the codes of the tests before; three may be open
        fresh()
        toServer(proxy)
        until(20_000, "no code") { look(tag("code")) != null }
        val code = look(tag("code"))!!.text
        // Left and opened again it is the same code.
        d.pressBack()
        find(tag("address"))
        tap(tag("connect"))
        until(20_000, "another code") { look(tag("code"))!!.text == code }
        approve()
        find(tag("home"), 20_000)
    }

    @Test
    fun a5_twoServers() {
        signedIn()
        tap(By.desc("Settings"))
        find(tag("settings")).scroll(Direction.DOWN, 3f)
        tap(By.text("Add a server"))
        signIn2()
        find(tag("home"), 25_000)
        onServer(2)
        tap(By.desc("Settings"))
        find(tag("settings")).scroll(Direction.DOWN, 3f)
        shot("both")
        tap(By.text("Use"))
        onServer(1)
        // The one in use signs out: the other takes over.
        tap(By.desc("Settings"))
        find(tag("settings")).scroll(Direction.DOWN, 3f)
        d.findObjects(By.text("Sign out")).first().click()
        onServer(2)
        tap(By.desc("Settings"))
        find(tag("settings")).scroll(Direction.DOWN, 3f)
        assertEquals(1, d.findObjects(By.text("Sign out")).size)
        tap(By.text("Sign out"))
        find(tag("address"))
    }

    // ---- browsing

    @Test
    fun b1_homeRows() {
        val signal = movie("Harbour Signal")
        ask { setPlayed(signal.id, false); reportStart(io.github.ifsvivek.nocturne.core.reportBody(signal.id, null, null, 0, false)); reportStopped(io.github.ifsvivek.nocturne.core.reportBody(signal.id, null, null, 60_000, false)) }
        val eps = movie("The Ashen Coast").let { s -> ask { episodes(s.id) } }.filter { it.parentIndex != 0 }
        ask { setPlayed(movie("The Ashen Coast").id, false); setPlayed(eps[0].id, true) }
        signedIn()
        val home = find(tag("home"))
        for (row in listOf("Continue watching", "Next up", "Movies", "Shows")) {
            for (i in 0..5) if (look(By.text(row)) == null) home.scroll(Direction.DOWN, 0.5f)
            find(By.text(row), 2_000)
        }
        shot("rows")
        ask { setPlayed(signal.id, false); setPlayed(eps[0].id, false) }
    }

    /** 1,300 films, to the last one; the gateway sends 500 at once. */
    @Test
    fun b2_libraryToTheEnd() {
        fresh()
        signIn2()
        find(tag("home"), 25_000)
        until(120_000, "the server is still reading its library") { runCatching { kotlinx.coroutines.runBlocking { other2.library(other2.views().first().id, "Movie", LibraryQuery(), 1).total } }.getOrDefault(0) == 1300 }
        tap(By.desc("Libraries"))
        tap(By.text("Movies"))
        find(By.desc("Reel 0001"))
        val end = System.currentTimeMillis() + 240_000
        while (look(By.desc("Reel 1300")) == null) {
            check(System.currentTimeMillis() < end) { "the last film never came; last seen ${d.findObjects(By.descStartsWith("Reel ")).lastOrNull()?.contentDescription}" }
            runCatching { find(tag("library")).fling(Direction.DOWN, 20_000) }
        }
        shot("end")
        // Down there, a title opens and Back returns to the same place.
        tap(By.desc("Reel 1300"))
        find(tag("detail"))
        d.pressBack()
        find(By.desc("Reel 1300"))
    }

    @Test
    fun b3_sortAndFilter() {
        val m = movie("Saltglass")
        ask { setFavourite(m.id, true); setPlayed(m.id, true) }
        signedIn()
        tap(By.desc("Libraries"))
        tap(By.text("Movies"))
        find(By.desc("Ember Tide"))
        tap(By.text("Name"))
        tap(By.text("Rating"))
        find(By.desc("Quiet Orbit"))
        val first = d.findObjects(By.descContains("")).firstOrNull { it.contentDescription in setOf("Quiet Orbit", "The Lanternkeeper", "Ember Tide") }
        assertEquals("the best rated one comes first", "Quiet Orbit", first?.contentDescription)
        tap(By.text("Favourites"))
        gone(By.desc("Quiet Orbit"))
        find(By.desc("Saltglass"))
        tap(By.text("Unwatched"))
        find(By.text("No matches"))
        shot("none")
        tap(By.text("Unwatched"))
        tap(By.text("Favourites"))
        tap(By.text("Genre"))
        tap(By.text("Animation"))
        find(By.desc("The Fox of Vellum Hill"))
        gone(By.desc("Quiet Orbit"))
        ask { setFavourite(m.id, false); setPlayed(m.id, false) }
    }

    @Test
    fun b4_versions() {
        signedIn()
        open("Glass Harbour")
        find(By.text("720p"))
        find(tag("tech"))
        // The 360p cut is 15 s shorter: the length tells which file plays.
        tap(By.text("360p"))
        until(5_000, "the choice does not show") { look(tag("tech"))!!.text.startsWith("360p") }
        play()
        running()
        assertEquals(45_000L, position("duration"))
        leavePlayer()
        tap(By.text("720p"))
        until(5_000, "the choice does not show") { look(tag("tech"))!!.text.startsWith("720p") }
        play()
        running()
        assertEquals(60_000L, position("duration"))
        leavePlayer()
        ask { setPlayed(movie("Glass Harbour").id, false) }
    }

    @Test
    fun b5_showSpecialsExtrasChapters() {
        signedIn()
        open("The Ashen Coast")
        val page = find(tag("detail"))
        for (i in 0..4) if (look(By.text("Specials")) == null) page.scroll(Direction.DOWN, 0.4f)
        tap(By.text("Specials"))
        for (i in 0..3) if (look(By.textContains("Behind the Lamp")) == null) page.scroll(Direction.DOWN, 0.4f)
        find(By.textContains("Behind the Lamp"))
        shot("specials")
        val chips = find(By.text("Specials")).visibleBounds
        d.swipe(d.displayWidth * 9 / 10, chips.centerY(), d.displayWidth / 10, chips.centerY(), 20)
        tap(By.textStartsWith("Season 3"))
        for (i in 0..3) if (look(By.textContains("Ghost Light")) == null) page.scroll(Direction.DOWN, 0.4f)
        tap(By.textContains("Ghost Light"))
        until(8_000, "not the episode") { look(tag("title"))!!.text == "GHOST LIGHT" }
        d.pressBack()
        find(By.text("Specials"))

        open("Glass Harbour")
        for (i in 0..4) if (look(By.text("Extras")) == null) find(tag("detail")).scroll(Direction.DOWN, 0.6f)
        find(By.text("Extras"))
        shot("extras")
        val row = find(By.text("Extras")).visibleBounds
        d.click(d.displayWidth / 4, row.bottom + 150)
        find(tag("player"))
        running()
        leavePlayer()

        open("Harbour Signal")
        for (i in 0..4) if (look(By.text("The Pier")) == null) find(tag("detail")).scroll(Direction.DOWN, 0.5f)
        tap(By.text("The Pier"))
        find(tag("player"))
        until(20_000, "does not start at the chapter") { position() in 30_000..60_000 }
        leavePlayer()
        ask { setPlayed(movie("Harbour Signal").id, false) }
    }

    @Test
    fun b6_search() {
        signedIn()
        tap(By.desc("Search"))
        find(tag("query"))
        shot("empty")
        type(tag("query"), "zzzqqq")
        find(By.text("No matches"))
        type(tag("query"), "夜の灯")
        find(By.descContains("夜の灯"))
        shot("unicode")
        type(tag("query"), "")
        gone(By.descContains("夜の灯"))
        // Typed faster than the server answers: the last word counts.
        for (n in listOf("s", "st", "sta", "stat", "stati", "static", "q", "qu", "qui", "quie", "quiet")) find(tag("query")).text = n
        find(By.desc("Quiet Orbit"))
        gone(By.desc("Static Bloom"))
        type(tag("query"), "%_\\'\"&#?/ <b>")
        find(By.text("No matches"))
        type(tag("query"), "verylong")
        tap(By.descStartsWith("Verylong"))
        find(tag("detail"))
        shot("long-title")
    }

    // ---- playing

    @Test
    fun c1_controls() {
        signedIn()
        open("Harbour Signal")
        play()
        running()
        position()
        tap(tag("playpause"))
        paused()
        position()
        tap(tag("playpause"))
        running()
        // A tap on the bar.
        position()
        val bar = find(By.desc("Position")).visibleBounds
        d.click(bar.left + bar.width() / 2, bar.centerY())
        until(10_000, "the bar does not seek") { position() in 55_000..75_000 }
        // Double taps: forward on the right, back on the left, pause in the middle.
        fun twice(x: Int) { d.click(x, d.displayHeight / 2 - 220); Thread.sleep(70); d.click(x, d.displayHeight / 2 - 220) }
        val p = position()
        twice(d.displayWidth * 9 / 10)
        until(6_000, "no jump forward from $p to ${position()}") { position() in p + 9_000..p + 22_000 }
        val q = position()
        Thread.sleep(400)
        twice(d.displayWidth / 10)
        until(6_000, "no jump back from $q to ${position()}") { position() < q }
        shot("controls")
        // They go by themselves while it plays.
        gone(tag("position"), 12_000)
        leavePlayer()
        ask { setPlayed(movie("Harbour Signal").id, false) }
    }

    /** The app is ended by the system in the middle of a film: it comes back with the film where it was, and the server knows the place. */
    @Test
    fun c2_resumeAfterTheProcessEnds() {
        val m = movie("Reel Endless")
        ask { setPlayed(m.id, false) }
        signedIn()
        open("Reel Endless")
        play()
        running()
        position()
        val bar = find(By.desc("Position")).visibleBounds
        d.click(bar.left + bar.width() / 2, bar.centerY())
        until(20_000, "no seek into three hours") { position() > 3_600_000 }
        running()
        val p = position()
        kill()
        if (wait(tag("player"), 6_000) != null) {
            check(position() in p - 15_000..p + 30_000) { "came back at ${position()}, was at $p" }
            leavePlayer()
        }
        find(tag("detail"), 5_000)
        find(By.textContains("Resume"))
        val saved = ask { item(m.id) }.userData.positionTicks / 10_000
        check(saved in p - 15_000..p + 60_000) { "the server has $saved, was at $p" }
        play()
        until(15_000, "resumes elsewhere") { position() in p - 15_000..p + 60_000 }
        leavePlayer()
        ask { setPlayed(m.id, false) }
    }

    @Test
    fun c3_tracks() {
        signedIn()
        open("Tracks Reel")
        play()
        running()
        position()
        tap(By.desc("Audio"))
        find(By.text("German"))
        shot("audio")
        tap(By.text("German"))
        running()
        position()
        tap(By.desc("Audio"))
        until(5_000, "German is not marked") { look(By.text("German"))!!.parent.hasObject(By.desc("Selected")) }
        d.pressBack()
        for (l in listOf("English", "German", "French", "Spanish")) {
            position()
            tap(tag("subtitles"))
            tap(By.text(l))
            Thread.sleep(1_500)
            check(look(tag("player-error")) == null) { "$l ended the film" }
            shot("subtitle-$l")
        }
        position()
        tap(tag("subtitles"))
        until(5_000, "Spanish is not marked") { look(By.text("Spanish"))!!.parent.hasObject(By.desc("Selected")) }
        tap(By.text("Off"))
        running()
        shot("subtitle-off")
        leavePlayer()
        ask { setPlayed(movie("Tracks Reel").id, false) }
    }

    @Test
    fun c4_introAndNextEpisode() {
        val show = movie("Night Relay")
        ask { setPlayed(show.id, false) }
        signedIn()
        open("Night Relay")
        play()
        find(tag("prompt"), 20_000)
        find(By.text("Skip intro"))
        shot("intro")
        tap(tag("prompt"))
        until(8_000, "the intro is not skipped") { position() >= 12_000 }
        check(look(By.text("Skip intro")) == null) { "still offers to skip" }
        // The credits start at 32 s: staying cancels the countdown, and the end returns to the page.
        find(By.textStartsWith("Next in"), 40_000)
        shot("countdown")
        tap(By.text("Stay"))
        gone(By.textStartsWith("Next in"), 3_000)
        find(tag("detail"), 30_000)
        find(By.text("Play S1 E2"), 10_000)
        // Not cancelled, the next one starts.
        play()
        find(By.textStartsWith("Next in"), 60_000)
        until(30_000, "the next episode does not start") { position(); look(By.text("Shift 3")) != null }
        running()
        leavePlayer()
        ask { setPlayed(show.id, false) }
    }

    @Test
    fun c5_theEndReturns() {
        val m = movie("Verylong " + "Donaudampfschifffahrtsgesellschaftskapitaen ".repeat(6).trim())
        ask { setPlayed(m.id, false) }
        signedIn()
        tap(By.desc("Search"))
        type(tag("query"), "verylong")
        tap(By.descStartsWith("Verylong"))
        play()
        find(tag("detail"), 40_000)
        until(10_000, "not marked as watched") { ask { item(m.id) }.userData.played }
        find(By.desc("Mark as unwatched"))
        ask { setPlayed(m.id, false) }
    }

    /** What the server hears: the start, the position every ten seconds, the pause and the stop with its place. */
    @Test
    fun c6_reports() {
        val m = movie("Harbour Signal")
        ask { setPlayed(m.id, false) }
        signedIn()
        open("Harbour Signal")
        play()
        until(20_000, "the server knows of no playback") { playingOnServer()?.first == "Harbour Signal" }
        val seen = sortedSetOf<Long>()
        val end = System.currentTimeMillis() + 34_000
        while (System.currentTimeMillis() < end) {
            playingOnServer()?.let { seen += it.second }
            Thread.sleep(1_000)
        }
        check(seen.size >= 3) { "positions heard in 34 s: $seen" }
        position()
        tap(tag("playpause"))
        until(5_000, "the pause is not told") { playingOnServer()!!.third }
        val p = position()
        leavePlayer()
        until(8_000, "the stop is not told") { playingOnServer() == null }
        val saved = ask { item(m.id) }.userData.positionTicks / 10_000
        check(saved in p - 1_500..p + 1_500) { "stopped at $p, the server has $saved" }
        ask { setPlayed(m.id, false) }
    }

    @Test
    fun c7_aFilmInTwoParts() {
        val m = movie("Split Reel")
        ask { setPlayed(m.id, false) }
        signedIn()
        open("Split Reel")
        play()
        running()
        until(30_000, "the second part does not follow") { position("duration") == 16_000L }
        running()
        find(tag("detail"), 40_000)
        ask { setPlayed(m.id, false) }
    }

    @Test
    fun c8_formats() {
        signedIn()
        for ((title, must) in listOf("Reel VPnine" to true, "Reel AVone" to false, "Reel Tenbit" to false, "Reel Surround" to false, "Reel Voice" to false, "Reel Cut Off" to false, "Unplayable Reel" to false)) {
            open(title)
            tap(tag("play"))
            until(25_000, "$title: neither plays nor says why") { look(tag("player-error")) != null || (look(tag("player")) != null && position() > 0) }
            val error = look(tag("player-error"))?.findObject(By.textContains(" "))?.text
            shot(title.replace(' ', '-'))
            sh("log -t NOCTURNE-QA format $title: ${error ?: "plays"}")
            if (must) assertEquals(title, null, error)
            if (title == "Unplayable Reel") assertEquals("This format is not supported on this device", error)
            leavePlayer()
            find(tag("detail"))
            ask { setPlayed(movie(title).id, false) }
        }
    }

    // ---- marks and lists

    /** Android's decoder crashes: the film goes on by itself, and a second crash at once offers to try again. */
    @Test
    fun c9_theDecoderDies() {
        ask { setPlayed(movie("Reel Endless").id, false) }
        signedIn()
        open("Reel Endless")
        play()
        running()
        Thread.sleep(6_000)
        val p = position()
        killDecoder()
        Thread.sleep(3_000)
        running()
        check(position() in p..p + 30_000) { "went from $p to ${position()}" }
        killDecoder()
        find(By.text("Playback failed"))
        tap(By.text("Try again"))
        find(tag("player"))
        running()
        check(position() >= p) { "started again at ${position()}, was at $p" }
    }

    @Test
    fun d1_marks() {
        val m = movie("Saltglass")
        ask { setPlayed(m.id, false); setFavourite(m.id, false) }
        signedIn()
        open("Saltglass")
        tap(By.desc("Mark as watched"))
        find(By.desc("Mark as unwatched"))
        until(5_000, "not watched on the server") { ask { item(m.id) }.userData.played }
        tap(By.desc("Mark as unwatched"))
        find(By.desc("Mark as watched"))
        until(5_000, "still watched on the server") { !ask { item(m.id) }.userData.played }
        tap(By.desc("Add to favourites"))
        find(By.desc("Remove from favourites"))
        until(5_000, "no favourite on the server") { ask { item(m.id) }.userData.favourite }
        // Another device changes it: the page follows.
        ask { setFavourite(m.id, false) }
        find(By.desc("Add to favourites"), 20_000)
    }

    @Test
    fun d2_playlists() {
        val list = "QA ${System.currentTimeMillis() % 100_000}"
        signedIn()
        open("Quiet Orbit")
        tap(By.desc("Add to playlist"))
        type(By.clazz("android.widget.EditText"), list)
        tap(By.text("Create"))
        find(By.text("Added to $list"))
        d.pressBack()
        open("Saltglass")
        tap(By.desc("Add to playlist"))
        tap(By.text(list))
        val p = ask { playlists() }.first { it.name == list }
        until(5_000, "not in the list") { ask { playlistItems(p.id) }.size == 2 }
        tap(By.desc("Libraries"))
        for (i in 0..3) if (look(By.text(list)) == null) find(tag("libraries")).scroll(Direction.DOWN, 0.6f)
        tap(By.text(list))
        until(8_000, "no two entries") { d.findObjects(By.desc("Remove")).size == 2 }
        shot("list")
        d.findObjects(By.desc("Remove"))[0].click()
        until(8_000, "not removed") { ask { playlistItems(p.id) }.map { it.name } == listOf("Saltglass") && d.findObjects(By.desc("Remove")).size == 1 }
    }

    // ---- the device changes

    @Test
    fun e1_rotation() {
        signedIn()
        open("Harbour Signal")
        d.setOrientationLandscape()
        Thread.sleep(1_500)
        assertEquals("HARBOUR SIGNAL", find(tag("title")).text)
        shot("detail-landscape")
        play()
        running()
        position()
        val bar = find(By.desc("Position")).visibleBounds
        d.click(bar.left + bar.width() / 2, bar.centerY())
        until(8_000, "no seek") { position() > 50_000 }
        d.setOrientationRight()
        Thread.sleep(1_500)
        check(position() > 50_000) { "the position is lost" }
        d.setOrientationNatural()
        Thread.sleep(1_500)
        running()
        check(position() > 50_000) { "the position is lost" }
        leavePlayer()
        assertEquals("HARBOUR SIGNAL", find(tag("title")).text)
        ask { setPlayed(movie("Harbour Signal").id, false) }
    }

    @Test
    fun e2_backgroundAndScreenOff() {
        signedIn()
        open("Harbour Signal")
        play()
        running()
        tap(tag("prompt"))
        until(8_000, "no skip") { position() >= 30_000 }
        val p = position()
        until(5_000, "no sound while it plays") { sounding() }
        d.pressHome()
        Thread.sleep(3_000)
        check(!sounding()) { "the sound goes on in the background" }
        until(8_000, "the server still thinks it runs") { playingOnServer()?.third != false }
        launch()
        find(tag("player"))
        check(position() in p..p + 8_000) { "the position is lost: ${position()}, was $p" }
        paused()
        position()
        tap(tag("playpause"))
        running()
        d.sleep()
        Thread.sleep(3_000)
        check(!sounding()) { "the sound goes on with the screen off" }
        d.wakeUp()
        sh("wm dismiss-keyguard")
        Thread.sleep(1_000)
        launch()
        find(tag("player"))
        check(position() >= p) { "the position is lost" }
        leavePlayer()
        ask { setPlayed(movie("Harbour Signal").id, false) }
    }

    /** The font size changes while a film is paused in the background: Android builds the screen again, the film must not jump. */
    @Test
    fun e3_theScreenIsBuiltAgainWhilePlaying() {
        ask { setPlayed(movie("Harbour Signal").id, false) }
        signedIn()
        open("Harbour Signal")
        play()
        running()
        tap(tag("prompt"))
        until(8_000, "no skip") { position() >= 30_000 }
        val p = position()
        try {
            sh("settings put system font_scale 1.3")
            Thread.sleep(3_000)
            find(tag("player"))
            until(10_000, "starts again at ${position()}, was at $p") { position() >= p - 1_000 }
        } finally {
            sh("settings put system font_scale 1.0")
        }
        Thread.sleep(2_000)
        leavePlayer()
        ask { setPlayed(movie("Harbour Signal").id, false) }
    }

    @Test
    fun e4_theBackStackSurvivesTheProcess() {
        signedIn()
        tap(By.desc("Libraries"))
        tap(By.text("Movies"))
        find(By.desc("Ember Tide"))
        tap(By.text("Name"))
        tap(By.text("Rating"))
        find(By.desc("Quiet Orbit"))
        tap(By.desc("Quiet Orbit"))
        find(tag("detail"))
        kill()
        assertEquals("QUIET ORBIT", find(tag("title")).text)
        d.pressBack()
        find(tag("library"))
        find(By.text("Rating"))
        d.pressBack()
        find(tag("libraries"))
        d.pressBack()
        find(tag("home"))
    }

    @Test
    fun e5_looks() {
        signedIn()
        fun tour(n: String) {
            launch()
            tap(By.desc("Home")); Thread.sleep(1_200); shot("$n-home")
            open("Glass Harbour"); Thread.sleep(800); shot("$n-detail")
            tap(By.desc("Settings")); Thread.sleep(600); shot("$n-settings")
        }
        try {
            tap(By.desc("Settings"))
            tap(tag("mode-system"))
            sh("cmd uimode night no")
            Thread.sleep(1_500)
            tour("light")
            sh("cmd uimode night yes")
            Thread.sleep(1_500)
            check(look(tag("settings")) != null) { "the page is lost with the system's dark mode" }
            tour("dark")
            for (a in listOf("Teal", "Rose")) tap(By.desc(a))
            Thread.sleep(500)
            shot("accent")
            tap(By.text("On"))
            find(By.text("Off"))
            tour("glass-off")
            sh("settings put system font_scale 1.3")
            sh("wm density 560")
            Thread.sleep(2_500)
            tour("large")
            open("Harbour Signal")
            play()
            running()
            shot("large-player")
            leavePlayer()
        } finally {
            sh("settings put system font_scale 1.0")
            sh("wm density reset")
            sh("cmd uimode night yes")
        }
        Thread.sleep(2_000)
        ask { setPlayed(movie("Harbour Signal").id, false) }
    }

    /** Pseudolocales: the longest strings and the mirrored one. The app speaks English only, so this shows what the layout does under such a system. */
    @Test
    fun e6_otherLocales() {
        signedIn()
        try {
            for (l in listOf("en-XB", "ar", "de-DE")) {
                sh("cmd locale set-app-locales $app --locales $l")
                Thread.sleep(2_000)
                launch()
                tap(By.desc("Home")); Thread.sleep(1_200); shot("$l-home")
                open("Harbour Signal"); shot("$l-detail")
                play(); running(); position(); shot("$l-player")
                leavePlayer()
                tap(By.desc("Settings")); Thread.sleep(500); shot("$l-settings")
            }
        } finally {
            sh("cmd locale set-app-locales $app --locales en-US")
        }
        ask { setPlayed(movie("Harbour Signal").id, false) }
    }

    // ---- the network and the server misbehave

    private fun airplane(on: Boolean) {
        sh("cmd connectivity airplane-mode ${if (on) "enable" else "disable"}")
        if (!on) until(60_000, "network does not come back") { mode("ok"); true }
    }

    @Test
    fun f1_noNetworkWhileBrowsing() {
        signedIn()
        airplane(true)
        try {
            Thread.sleep(1_500)
            tap(By.desc("Libraries"))
            find(By.textContains("not reachable"), 25_000)
            find(By.text("Try again"))
            shot("offline")
            tap(By.desc("Home"))
            // What was loaded stays, with a word about why it does not change.
            find(tag("home"))
            find(tag("title"))
            find(By.textContains("not reachable"), 25_000)
            shot("offline-home")
        } finally {
            airplane(false)
        }
        until(40_000, "network does not come back") { mode("ok"); true }
        // It heals by itself or with the button.
        until(30_000, "still offline") { look(By.text("Try again"))?.click(); Thread.sleep(1_500); look(By.textContains("not reachable")) == null }
        tap(By.desc("Libraries"))
        find(By.text("Movies"))
    }

    /** The film is three hours long and small, so it is far from its end in the buffer after a seek. */
    private fun interrupted(off: () -> Unit, on: () -> Unit) {
        ask { setPlayed(movie("Harbour Signal").id, false) }
        signedIn()
        open("Harbour Signal")
        play()
        running()
        off()
        position()
        val bar = find(By.desc("Position")).visibleBounds
        d.click(bar.left + bar.width() * 3 / 4, bar.centerY())
        // Either it waits, or it says so and offers to go on.
        val said = wait(tag("player-error"), 50_000)
        shot("interrupted")
        on()
        if (said != null) {
            find(By.text("Try again"))
            until(60_000, "does not go on") { look(By.text("Try again"))?.click(); Thread.sleep(2_500); look(tag("player-error")) == null }
        }
        running(60_000)
        check(position() > 80_000) { "went on at ${position()}, not where it was" }
        leavePlayer()
        ask { setPlayed(movie("Harbour Signal").id, false) }
    }

    @Test
    fun f2_noNetworkWhilePlaying() {
        try {
            interrupted({ airplane(true); Thread.sleep(1_500) }, { airplane(false); until(40_000, "network does not come back") { mode("ok"); true } })
        } finally {
            airplane(false)
        }
    }

    @Test
    fun f3_theServerRestartsWhilePlaying() {
        interrupted({ board("stop") }, { board("start") })
        // The session outlives the restart.
        tap(By.desc("Home"))
        find(tag("home"))
        check(look(tag("address")) == null) { "signed out by a restart" }
    }

    @Test
    fun f4_aConnectionThatBreaksOff() = interrupted({ mode("cut") }, { mode("ok") })

    @Test
    fun f5_aSlowNetwork() {
        signedIn()
        board("emu?c=network+speed+umts")
        board("emu?c=network+delay+gprs")
        mode("slow")
        try {
            tap(By.desc("Libraries"))
            find(By.text("Movies"), 40_000)
            tap(By.text("Movies"))
            find(By.desc("Ember Tide"), 60_000)
            shot("slow")
            for (i in 1..3) { tap(By.desc("Home")); tap(By.desc("Search")); tap(By.desc("Libraries")) }
            open("Reel Endless")
            play()
            running(60_000)
            leavePlayer()
        } finally {
            mode("ok")
            board("emu?c=network+speed+full")
            board("emu?c=network+delay+none")
        }
        ask { setPlayed(movie("Reel Endless").id, false) }
    }

    @Test
    fun f6_errorsOfTheServer() {
        signedIn()
        for ((m, says) in listOf("429" to "Too many attempts", "500" to "Server error 500", "503" to "Server error 503", "html" to "not reachable", "down" to "not reachable")) {
            mode(m)
            open_("Movies")
            find(By.textContains(says), 40_000)
            shot(m)
            mode("ok")
            until(20_000, "$m: does not recover") { look(By.text("Try again"))?.click(); Thread.sleep(800); look(By.textContains(says)) == null }
            check(look(tag("address")) == null) { "$m signed the account out" }
        }
    }

    /** A page that is not in memory yet: another genre each time would do, the library is enough. */
    private fun open_(library: String) {
        tap(By.desc("Libraries"))
        sh("am force-stop $app")
        launch()
        tap(By.desc("Libraries"))
        look(By.text(library))
    }

    /** The administrator signs the account out: this server asks for a sign-in, the other one stays usable. */
    @Test
    fun f7_aRevokedSession() {
        val user = "gone${System.currentTimeMillis() % 100_000}"
        val id = admin("POST", "users", """{"name":"$user","password":"right-password"}""").let { it as kotlinx.serialization.json.JsonObject }["id"].toString()
        fresh()
        signIn2()
        find(tag("home"), 25_000)
        tap(By.desc("Settings"))
        find(tag("settings")).scroll(Direction.DOWN, 3f)
        tap(By.text("Add a server"))
        toServer(proxy)
        find(tag("user"), 25_000)
        credentials(user, "right-password")
        find(tag("home"), 25_000)
        tap(By.desc("Libraries"))
        find(By.text("Movies"))
        admin("POST", "users/$id/signout")
        tap(By.desc("Home"))
        find(By.textContains("Signed out"), 30_000)
        shot("signed-out")
        // The other account is one tap away.
        val o = wait(By.textContains("Use "), 5_000) ?: fail("the other account cannot be reached")
        o.click()
        find(tag("home"), 20_000)
        onServer(2)
        // And the refused one is gone from the list.
        tap(By.desc("Settings"))
        find(tag("settings")).scroll(Direction.DOWN, 3f)
        assertEquals(1, d.findObjects(By.text("Sign out")).size)
    }

    @Test
    fun f8_revokedWhilePlaying() {
        val user = "cut${System.currentTimeMillis() % 100_000}"
        val id = admin("POST", "users", """{"name":"$user","password":"right-password"}""").let { it as kotlinx.serialization.json.JsonObject }["id"].toString()
        fresh()
        toServer(proxy)
        find(tag("user"))
        credentials(user, "right-password")
        find(tag("home"), 25_000)
        open("Harbour Signal")
        play()
        running()
        admin("POST", "users/$id/signout")
        position()
        val bar = find(By.desc("Position")).visibleBounds
        d.click(bar.left + bar.width() * 3 / 4, bar.centerY())
        find(tag("address"), 60_000)
        find(By.textContains("Signed out"), 5_000)
    }

    /** Closed, the app is silent: no live connection, no polling, no wake lock. */
    @Test
    fun g1_quietInTheBackground() {
        signedIn()
        open("Harbour Signal")
        play()
        running()
        leavePlayer()
        d.pressHome()
        Thread.sleep(12_000)
        board("count")
        Thread.sleep(45_000)
        assertEquals("requests while in the background", "0", board("count"))
        val uid = uid()
        val open = (sh("cat /proc/net/tcp") + sh("cat /proc/net/tcp6")).lines().map { it.trim().split(Regex("\\s+")) }.count { it.size > 7 && it[7] == uid && it[3] == "01" }
        assertEquals("open connections in the background", 0, open)
        check(app !in dumpsys("power").substringAfter("Wake Locks:").substringBefore("Suspend Blockers")) { "holds a wake lock" }
        launch()
        assertTrue(find(tag("detail")) != null)
        // Live again: a change elsewhere shows.
        val m = movie("Harbour Signal")
        ask { setFavourite(m.id, false) }
        Thread.sleep(3_000)
        ask { setFavourite(m.id, true) }
        find(By.desc("Remove from favourites"), 20_000)
        ask { setFavourite(m.id, false); setPlayed(m.id, false) }
    }
}
