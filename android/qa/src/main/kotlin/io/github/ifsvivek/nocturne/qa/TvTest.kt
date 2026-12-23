// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.qa

import android.view.KeyEvent.KEYCODE_BACK
import android.view.KeyEvent.KEYCODE_DPAD_CENTER
import android.view.KeyEvent.KEYCODE_DPAD_DOWN
import android.view.KeyEvent.KEYCODE_DPAD_LEFT
import android.view.KeyEvent.KEYCODE_DPAD_RIGHT
import android.view.KeyEvent.KEYCODE_DPAD_UP
import android.view.KeyEvent.KEYCODE_MEDIA_FAST_FORWARD
import android.view.KeyEvent.KEYCODE_MEDIA_NEXT
import android.view.KeyEvent.KEYCODE_MEDIA_PAUSE
import android.view.KeyEvent.KEYCODE_MEDIA_PLAY
import android.view.KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE
import android.view.KeyEvent.KEYCODE_MEDIA_REWIND
import android.view.KeyEvent.KEYCODE_MEDIA_STOP
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters
import kotlin.random.Random

/** The flows of a television: nothing but the keys of a remote. */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class TvTest : Qa() {
    @Before fun onlyKeys() = assumeTrue(tv)

    private fun ok() = keys(KEYCODE_DPAD_CENTER)

    /** Something of the app holds the focus, at the latest after a moment. */
    private fun hasFocus(why: String) = until(4_000, "the focus is lost: $why") { look(By.focused(true).pkg(app)) != null }

    @Test
    fun a1_quickConnectAndTheCode() {
        board("restart") // forgets the codes of the tests before; three may be open
        fresh()
        hasFocus("address page")
        shot("address")
        toServer(proxy)
        find(tag("code"))
        Thread.sleep(700)
        hasFocus("code page")
        val code = find(tag("code"))
        check(code.visibleBounds.height() >= d.displayHeight / 16) { "the code is ${code.visibleBounds.height()} px high" }
        shot("code")
        val before = code.text
        ok()
        until(8_000, "no new code") { look(tag("code"))!!.text != before }
        approve()
        find(tag("home"), 20_000)
        hasFocus("home")
    }

    @Test
    fun a2_passwordByRemote() {
        fresh()
        toServer(proxy)
        find(tag("code"))
        type(tag("user"), name)
        type(tag("pass"), "wrong")
        fun press() { closeKeyboard(); walk(tag("signin"), KEYCODE_DPAD_UP, 4); ok() }
        press()
        find(By.textContains("Wrong name or password"))
        type(tag("pass"), pass)
        press()
        find(tag("home"), 20_000)
        hasFocus("home")
    }

    @Test
    fun b1_everyScreenAndBack() {
        signedIn()
        hasFocus("home")
        Thread.sleep(1_000)
        shot("home")
        for ((n, page) in listOf(1 to tag("search"), 2 to tag("libraries"), 3 to tag("settings"), 0 to tag("home"))) {
            tvTab(n)
            find(page)
            Thread.sleep(900)
            hasFocus("tab $n")
            shot("tab-$n")
        }
        // Home, Libraries, a library, a film, its cast, another film; and all the way back.
        tvTab(2)
        find(By.text("Movies"))
        Thread.sleep(600)
        ok()
        find(tag("library"))
        find(By.desc("Ember Tide"))
        walk(By.desc("Ember Tide"), KEYCODE_DPAD_DOWN, 3)
        ok()
        find(tag("detail"))
        hasFocus("detail")
        for (i in 0..14) { if (look(By.text("Cast")) != null) break; keys(KEYCODE_DPAD_DOWN) }
        find(By.text("Cast"))
        repeat(2) { keys(KEYCODE_DPAD_DOWN) }
        shot("cast")
        hasFocus("cast row")
        for (depth in listOf(tag("library"), tag("libraries"), tag("home"))) {
            keys(KEYCODE_BACK, gap = 900)
            find(depth)
            hasFocus("back at $depth")
        }
        // At the root Back leaves the app.
        keys(KEYCODE_BACK, gap = 1_500)
        check(look(By.pkg(app).res("home")) == null) { "Back at Home does not leave" }
        launch()
        find(tag("home"))
        hasFocus("after coming back")
    }

    /** A list left and entered again, and a page come back to, have the focus where it was. */
    @Test
    fun b2_rowsRemember() {
        signedIn()
        Thread.sleep(1_200)
        for (i in 0..8) { if (look(By.focused(true))?.contentDescription in films || look(By.focused(true))?.children?.any { it.contentDescription in films } == true) break; keys(KEYCODE_DPAD_DOWN) }
        keys(KEYCODE_DPAD_RIGHT, KEYCODE_DPAD_RIGHT, KEYCODE_DPAD_RIGHT)
        val at = focused()
        keys(KEYCODE_DPAD_CENTER, gap = 1_500)
        find(tag("detail"))
        keys(KEYCODE_BACK, gap = 1_500)
        find(tag("home"))
        until(4_000, "came back to ${focused()}, left $at") { name(focused()) == name(at) }
        keys(KEYCODE_DPAD_DOWN, KEYCODE_DPAD_UP, gap = 700)
        until(4_000, "the row forgot $at, it is ${focused()}") { name(focused()) == name(at) }
    }

    /** Back from a film to the results it was found in: on the film, without the keyboard. */
    @Test
    fun b4_searchRemembers() {
        signedIn()
        open("Quiet Orbit")
        keys(KEYCODE_BACK, gap = 1_500)
        find(tag("query"))
        until(4_000, "came back to ${focused()}") { focusIn(By.desc("Quiet Orbit")) }
        check("mInputShown=true" !in dumpsys("input_method")) { "the keyboard is open" }
    }

    private val films by lazy { ask { views() }.flatMap { v -> ask { latest(v.id) } }.map { it.name }.toSet() }
    /** Without the place on the screen, which may differ by the scrolling. */
    private fun name(f: String?) = f?.replace(Regex("\\[-?\\d+,-?\\d+]\\[-?\\d+,-?\\d+]"), "")

    /** 120 random directions on each page; the focus must be somewhere after each. */
    @Test
    fun b3_theFocusIsNeverLost() {
        signedIn()
        val pages: List<Pair<String, () -> Unit>> = listOf(
            "home" to { tvTab(0); find(tag("home")) },
            "libraries" to { tvTab(2); find(By.text("Movies")) },
            "library" to { tvTab(2); find(By.text("Movies")); Thread.sleep(600); ok(); find(By.desc("Ember Tide")) },
            "settings" to { tvTab(3); find(tag("settings")) },
            "show" to { open("The Ashen Coast") },
            "film" to { open("Glass Harbour") },
        )
        val r = Random(7)
        for ((n, go) in pages) {
            go()
            Thread.sleep(800)
            repeat(120) { i ->
                val k = listOf(KEYCODE_DPAD_DOWN, KEYCODE_DPAD_DOWN, KEYCODE_DPAD_UP, KEYCODE_DPAD_LEFT, KEYCODE_DPAD_RIGHT, KEYCODE_DPAD_RIGHT)[r.nextInt(6)]
                keys(k, gap = 60)
                if (n == "settings" || n == "home") closeKeyboard()
                if (i % 4 == 3) hasFocus("$n after key $i ($k)")
            }
            // Never trapped: the rail is reachable from everywhere.
            tvTab(0)
            find(tag("home"))
        }
    }

    @Test
    fun c1_mediaKeys() {
        ask { setPlayed(movie("Reel Endless").id, false) }
        signedIn()
        open("Reel Endless")
        play()
        running()
        keys(KEYCODE_MEDIA_PLAY_PAUSE)
        paused()
        keys(KEYCODE_MEDIA_PLAY)
        running()
        keys(KEYCODE_MEDIA_PAUSE)
        paused()
        val p = position()
        repeat(6) { keys(KEYCODE_MEDIA_FAST_FORWARD) }
        until(5_000, "fast forward: ${position()} after $p") { position() in p + 55_000..p + 65_000 }
        repeat(3) { keys(KEYCODE_MEDIA_REWIND) }
        until(5_000, "rewind: ${position()} after $p") { position() in p + 25_000..p + 35_000 }
        keys(KEYCODE_MEDIA_STOP, gap = 1_200)
        find(tag("detail"))
        hasFocus("after the player")
        ask { setPlayed(movie("Reel Endless").id, false) }
    }

    /** Holding a key: OK in the player pauses once, Back closes one page. */
    @Test
    fun c2_heldKeys() {
        ask { setPlayed(movie("Reel Endless").id, false) }
        signedIn()
        open("Reel Endless")
        play()
        running()
        gone(tag("position"), 12_000)
        sh("input keyevent --longpress $KEYCODE_DPAD_CENTER")
        Thread.sleep(800)
        paused()
        keys(KEYCODE_BACK, gap = 800)
        check(look(tag("player")) != null) { "the first Back hides the controls" }
        sh("input keyevent --longpress $KEYCODE_BACK")
        Thread.sleep(1_500)
        find(tag("detail"))
        sh("input keyevent --longpress $KEYCODE_DPAD_CENTER")
        find(tag("player"))
        leavePlayer()
        find(tag("detail"))
        hasFocus("after the player")
        ask { setPlayed(movie("Reel Endless").id, false) }
    }

    @Test
    fun c3_tracksByRemote() {
        signedIn()
        open("Tracks Reel")
        play()
        running()
        for ((button, choice) in listOf(By.desc("Audio") to "German", tag("subtitles") to "French", tag("subtitles") to "Off")) {
            position()
            keys(KEYCODE_DPAD_DOWN, KEYCODE_DPAD_DOWN)
            repeat(4) { keys(KEYCODE_DPAD_LEFT) }
            walk(button, KEYCODE_DPAD_RIGHT, 6)
            ok()
            find(By.text(choice))
            hasFocus("list of $choice")
            for (i in 0..7) if (!focusIn(By.text(choice)) && look(By.text(choice))?.parent?.parent?.isFocused != true) keys(KEYCODE_DPAD_DOWN)
            shot(choice)
            ok()
            gone(By.text(choice), 4_000)
            hasFocus("after the list")
        }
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
        find(By.text("Skip intro"), 20_000)
        until(12_000, "the controls stay") { look(tag("position")) == null }
        shot("intro")
        ok()
        until(8_000, "the intro is not skipped") { position() >= 12_000 }
        find(By.textStartsWith("Next in"), 40_000)
        until(12_000, "the controls stay") { look(tag("position")) == null }
        shot("countdown")
        // Back stays with this episode, which then ends at its page.
        keys(KEYCODE_BACK)
        gone(By.textStartsWith("Next in"), 3_000)
        check(look(tag("player")) != null) { "Back closed the player instead of the prompt" }
        find(tag("detail"), 30_000)
        Thread.sleep(1_500)
        play()
        running()
        keys(KEYCODE_MEDIA_NEXT)
        until(15_000, "the next key does nothing") { position(); look(By.text("Shift 3")) != null }
        leavePlayer()
        ask { setPlayed(show.id, false) }
    }

    @Test
    fun d1_errorsHaveTheFocus() {
        signedIn()
        open("Unplayable Reel")
        walk(tag("play"), KEYCODE_DPAD_UP, 3)
        ok()
        find(tag("player-error"))
        Thread.sleep(900)
        hasFocus("player error")
        ok()
        find(tag("detail"))
        hasFocus("detail")
        mode("down")
        tvTab(2)
        find(By.text("Try again"), 30_000)
        shot("offline")
        for (i in 0..6) if (!focusIn(By.text("Try again"))) keys(KEYCODE_DPAD_RIGHT)
        mode("ok")
        ok()
        find(By.text("Movies"), 20_000)
        hasFocus("libraries")
    }

    @Test
    fun d2_revokedAndRestored() {
        signedIn()
        open("Quiet Orbit")
        kill()
        assertEquals("QUIET ORBIT", find(tag("title")).text)
        hasFocus("restored page")
        keys(KEYCODE_BACK, gap = 900)
        find(tag("search"))
        val me = admin("GET", "gateway/devices").toString()
        val mine = Regex("\\{[^{}]*NOCTURNE Android[^{}]*\\}").findAll(me).map { it.value }.toList()
        for (m in mine) Regex("\"id\":\"?([^\",}]+)").find(m)?.let { admin("DELETE", "gateway/devices/${it.groupValues[1]}") }
        tvTab(0)
        find(tag("address"), 30_000)
        hasFocus("sign-in after a revoked session")
        shot("signed-out")
    }

    /** The launcher shows an app only with a banner and a leanback activity. */
    @Test
    fun e1_theLauncherHasIt() {
        val r = sh("cmd package query-activities --components -a android.intent.action.MAIN -c android.intent.category.LEANBACK_LAUNCHER")
        check(app in r) { r }
        val i = d.run { androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().context.packageManager }
        val banner: Any? = runCatching { i.getApplicationBanner(app) }.getOrNull()
        check(banner != null) { "no banner" }
    }

}
