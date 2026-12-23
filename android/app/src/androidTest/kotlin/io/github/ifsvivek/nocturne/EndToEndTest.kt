// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import android.app.UiModeManager
import android.content.Intent
import android.content.res.Configuration
import android.os.Build
import android.os.SystemClock
import android.view.KeyEvent
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.Configurator
import androidx.test.uiautomator.Direction
import androidx.test.uiautomator.StaleObjectException
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import io.github.ifsvivek.nocturne.core.Client
import io.github.ifsvivek.nocturne.core.Device
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters
import java.io.File

/** The app from outside, on an emulator, against the throwaway server of scripts/android-test-server.sh (run by scripts/android-e2e.sh, which hands over its address and account and clears the app's data first). The tests build on each other in name order. */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class EndToEndTest {
    private val ins = InstrumentationRegistry.getInstrumentation()
    private val args = InstrumentationRegistry.getArguments()
    private val ctx = ins.targetContext
    private val d = UiDevice.getInstance(ins)
    private val tv = ctx.getSystemService(UiModeManager::class.java).currentModeType == Configuration.UI_MODE_TYPE_TELEVISION
    private val url = args.getString("url") ?: ""
    private val name = args.getString("user") ?: ""
    private val pass = args.getString("pass") ?: ""

    /** A second device on the same account: it asks the server what the app told it. */
    private val other: Client by lazy {
        runBlocking {
            val c = Client(url, Device("e2e", "e2e", "1"))
            c.login(name, pass).let { Client(url, c.device, it.token, it.user.id) }
        }
    }

    private fun tag(t: String): BySelector = By.res(t)

    /** The system hands out remembered nodes that can be several changes old; without this a changed label is not seen. */
    private fun look(s: BySelector): UiObject2? {
        if (Build.VERSION.SDK_INT >= 34) ins.uiAutomation.clearCache()
        return d.findObject(s)
    }

    private fun wait(s: BySelector, ms: Long): UiObject2? {
        val end = SystemClock.uptimeMillis() + ms
        while (true) {
            look(s)?.let { return it }
            if (SystemClock.uptimeMillis() > end) return null
            Thread.sleep(150)
        }
    }

    private fun find(s: BySelector, ms: Long = 15_000): UiObject2 = wait(s, ms) ?: run {
        shot("failure")
        throw AssertionError("not on screen: $s")
    }

    /** A list that loads again swaps its nodes, so a click may need a second look. */
    private fun tap(s: BySelector) {
        repeat(4) {
            try {
                return find(s).click()
            } catch (_: StaleObjectException) {
                Thread.sleep(300)
            }
        }
        throw AssertionError("cannot click $s")
    }

    private fun type(s: BySelector, text: String) {
        find(s).text = text
        find(s.text(text))
    }

    private fun shot(n: String) {
        Thread.sleep(300)
        val dir = File(ctx.getExternalFilesDir(null), "shots").apply { mkdirs() }
        d.takeScreenshot(File(dir, "${if (tv) "tv" else "phone"}-${if (n == "failure") "failure-${System.currentTimeMillis() / 1000 % 10000}" else n}.png"))
    }

    private fun keys(vararg codes: Int) = codes.forEach {
        d.pressKeyCode(it)
        Thread.sleep(350)
    }

    private fun millis(t: String) = t.split(':').fold(0) { a, s -> a * 60 + s.toInt() } * 1000L

    /** Shows the controls and reads the position. */
    private fun position(): Long {
        var seen = ""
        for (i in 0..5) {
            look(tag("position"))?.let { o -> runCatching { return millis(o.text) }.onFailure { e -> seen += " $e" } }
            if (tv) keys(KeyEvent.KEYCODE_DPAD_UP) else d.click(d.displayWidth / 2, d.displayHeight / 4)
            wait(tag("position"), 2_500)
            if (i == 0) shot("position-look")
        }
        shot("failure")
        throw AssertionError("no position$seen")
    }

    private fun movie(name: String) = runBlocking { other.search(name).first { it.name == name } }

    /** Moves the focus until [s] holds it. */
    private fun walk(s: BySelector, key: Int, most: Int = 12) {
        repeat(most) {
            if (look(s)?.let { it.isFocused || it.hasObject(By.focused(true)) || it.parent?.isFocused == true } == true) return
            keys(key)
        }
        shot("failure")
        throw AssertionError("focus never reached $s")
    }

    @Before
    fun launch() {
        assumeTrue("needs -e url", url.isNotEmpty())
        // The player's clock changes the screen all the time, so waiting for silence only costs time.
        Configurator.getInstance().waitForIdleTimeout = 300
        d.pressHome()
        ctx.startActivity(ctx.packageManager.run { getLaunchIntentForPackage(ctx.packageName) ?: getLeanbackLaunchIntentForPackage(ctx.packageName) }!!.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        d.wait(Until.hasObject(By.pkg(ctx.packageName)), 10_000)
        if (!tv) d.setOrientationNatural()
    }

    @Test
    fun a_signIn() {
        // The emulator's network comes up a little after the system says it has booted.
        for (i in 0..30) if (runBlocking { Client.probe(url, Device("e2e", "e2e", "1")) } != null) break else Thread.sleep(1_000)
        find(tag("address")).text = url
        shot("01-address")
        if (tv) {
            walk(tag("connect"), KeyEvent.KEYCODE_DPAD_DOWN)
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else {
            tap(tag("connect"))
        }
        val code = find(tag("code"))
        shot("02-sign-in")
        if (tv) {
            // Quick Connect: another signed-in device approves the code, nothing is typed on the television.
            assertTrue(runBlocking { other.quickConnectApprove(code.text) })
        } else {
            find(tag("user")).text = name
            find(tag("pass")).text = "wrong"
            tap(tag("signin"))
            find(By.textContains("Wrong name"))
            find(tag("pass")).text = pass
            tap(tag("signin"))
        }
        find(tag("home"), 25_000)
        find(tag("title"))
        Thread.sleep(2_000)
        shot("03-home")
    }

    @Test
    fun b_library() {
        find(tag("home"))
        if (tv) {
            // Up to the hero, left into the rail, down to Libraries.
            walk(tag("rail-Home"), KeyEvent.KEYCODE_DPAD_LEFT)
            shot("04-rail")
            keys(KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_CENTER)
            find(tag("libraries"))
            find(By.text("Movies"))
            Thread.sleep(1_000)
            shot("05-libraries")
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else {
            find(tag("home")).scroll(Direction.DOWN, 0.8f)
            Thread.sleep(1_000)
            shot("04-home-rows")
            tap(By.desc("Libraries"))
            find(tag("libraries"))
            Thread.sleep(1_000)
            shot("05-libraries")
            tap(By.text("Movies"))
        }
        find(tag("library"))
        find(By.desc("Ember Tide"))
        Thread.sleep(1_500)
        shot("06-library")
        if (!tv) {
            tap(By.text("Name"))
            tap(By.text("Release date"))
            find(By.text("Release date"))
            find(By.desc("Static Bloom"))
            shot("07-library-sorted")
        }
    }

    private fun openMovie(name: String) {
        if (tv) {
            // Libraries, first library, then through the grid by name.
            find(tag("home"))
            walk(tag("rail-Home"), KeyEvent.KEYCODE_DPAD_LEFT)
            keys(KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_CENTER)
            find(tag("libraries"))
            find(By.text("Movies"))
            Thread.sleep(700)
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
            find(tag("library"))
            find(By.desc("Ember Tide"))
            Thread.sleep(700)
            keys(KeyEvent.KEYCODE_DPAD_DOWN)
            val all = runBlocking { other.views().first { it.collectionType == "movies" }.let { v -> other.library(v.id, "Movie", io.github.ifsvivek.nocturne.core.LibraryQuery(), 100) } }.items.map { it.name }
            val columns = d.findObjects(By.focusable(true).clickable(true)).map { it.visibleBounds }.filter { it.height() > it.width() }.groupBy { it.top }.values.maxOf { it.size }
            val at = all.indexOf(name)
            repeat(at / columns) { keys(KeyEvent.KEYCODE_DPAD_DOWN) }
            repeat(at % columns) { keys(KeyEvent.KEYCODE_DPAD_RIGHT) }
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else {
            tap(By.desc("Search"))
            find(tag("query")).text = name
            find(By.desc(name))
            Thread.sleep(700)
            shot("08-search")
            tap(By.desc(name))
        }
        find(tag("detail"))
        assertEquals(name.uppercase(), find(tag("title")).text)
    }

    @Test
    fun c_playAndResume() {
        val m = movie("Harbour Signal")
        runBlocking { other.setPlayed(m.id, false) }
        openMovie("Harbour Signal")
        Thread.sleep(1_500)
        shot("09-detail")
        if (tv) keys(KeyEvent.KEYCODE_DPAD_CENTER) else tap(tag("play"))
        find(tag("player"))
        find(tag("prompt"), 20_000)
        shot("10-player-intro")
        val p1 = position()
        Thread.sleep(5_000)
        val p2 = position()
        assertTrue("$p1 to $p2", p2 - p1 in 3_000..12_000)

        // The subtitle file beside the film.
        if (tv) {
            // Down to the row of buttons, wherever the focus was; on the bar left and right would seek.
            keys(KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_DOWN)
            find(tag("playpause"))
            walk(tag("subtitles"), KeyEvent.KEYCODE_DPAD_RIGHT)
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else {
            position()
            tap(tag("subtitles"))
        }
        find(By.textContains("ng")) // "English ..." in the list
        shot("11-subtitle-panel")
        if (tv) keys(KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_CENTER) else d.findObjects(By.textContains("ng")).last { it.text.startsWith("Eng") }.click()
        Thread.sleep(2_500)
        shot("12-subtitles")

        // Past the intro, then leave: the server has the position, and the page offers to resume.
        if (tv) {
            while (look(tag("position")) != null) Thread.sleep(300)
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else {
            tap(tag("prompt"))
        }
        Thread.sleep(3_000)
        assertTrue("skipped to the end of the intro", position() >= 30_000)
        shot("13-player-controls")
        d.pressBack()
        if (wait(tag("detail"), 2_000) == null) d.pressBack()
        find(By.textContains("Resume"))
        val ticks = runBlocking { other.item(m.id) }.userData.positionTicks
        assertTrue("$ticks", ticks > 300_000_000)
        shot("14-resume")
        if (tv) keys(KeyEvent.KEYCODE_DPAD_CENTER) else tap(tag("play"))
        find(tag("player"))
        Thread.sleep(3_000)
        assertTrue("resumed", position() >= 30_000)
    }

    @Test
    fun d_marks() {
        val m = movie("Ember Tide")
        runBlocking { other.setPlayed(m.id, false); other.setFavourite(m.id, false) }
        openMovie("Ember Tide")
        if (tv) {
            walk(tag("watched"), KeyEvent.KEYCODE_DPAD_RIGHT)
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else {
            tap(tag("watched"))
        }
        find(By.desc("Mark as unwatched"))
        if (tv) {
            walk(tag("favourite"), KeyEvent.KEYCODE_DPAD_RIGHT)
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else {
            tap(tag("favourite"))
        }
        find(By.desc("Remove from favourites"))
        val u = runBlocking { other.item(m.id) }.userData
        assertTrue("$u", u.played && u.favourite)
        shot("15-marked")
    }

    @Test
    fun e_unsupportedFormat() {
        openMovie("Unplayable Reel")
        if (tv) keys(KeyEvent.KEYCODE_DPAD_CENTER) else tap(tag("play"))
        find(By.text("This format is not supported on this device"))
        Thread.sleep(1_000)
        shot("16-unsupported")
        if (tv) assertEquals("the button holds the focus", true, look(By.focused(true))?.let { f -> f.text == "Back" || f.hasObject(By.text("Back")) })
        if (tv) keys(KeyEvent.KEYCODE_DPAD_CENTER) else d.pressBack()
        find(tag("detail"))
    }

    @Test
    fun f_showAndNextEpisode() {
        assumeTrue(!tv)
        val show = runBlocking { other.search("The Ashen Coast").first { it.type == "Series" } }
        runBlocking { other.setPlayed(show.id, false) }
        openMovie("The Ashen Coast")
        find(By.text("Play S1 E1"))
        Thread.sleep(1_000)
        shot("17-show")
        find(tag("detail")).scroll(Direction.DOWN, 0.7f)
        Thread.sleep(1_000)
        shot("18-episodes")
        find(tag("detail")).scroll(Direction.UP, 1f)
        tap(By.text("Play S1 E1"))
        find(tag("player"))
        // The clips are some ten seconds long: the prompt comes for the last quarter, then the next one starts by itself.
        find(By.textStartsWith("Next in"), 20_000)
        shot("19-next-episode")
        val eps = runBlocking { other.episodes(show.id) }.filter { it.parentIndex == 1 }
        Thread.sleep(9_000)
        position()
        assertTrue(look(By.textContains(eps[1].name)) != null || look(By.textContains(eps[2].name)) != null)
        d.pressBack()
        find(tag("detail"))
        Thread.sleep(1_000)
        assertTrue(runBlocking { other.item(eps[0].id) }.userData.played)
    }

    @Test
    fun g_playlist() {
        assumeTrue(!tv)
        openMovie("Quiet Orbit")
        tap(By.desc("Add to playlist"))
        find(By.text("New playlist"))
        find(By.clazz("android.widget.EditText")).text = "Late nights"
        shot("20-playlist-panel")
        tap(By.text("Create"))
        find(By.text("Added to Late nights"))
        val p = runBlocking { other.playlists() }.first { it.name == "Late nights" }
        assertEquals(listOf("Quiet Orbit"), runBlocking { other.playlistItems(p.id) }.map { it.name })
        tap(By.desc("Libraries"))
        tap(By.text("Late nights"))
        tap(By.desc("Remove"))
        find(By.text("Empty"))
        assertTrue(runBlocking { other.playlistItems(p.id) }.isEmpty())
    }

    @Test
    fun h_lightModeAndAccent() {
        find(tag("home"))
        if (tv) {
            walk(tag("rail-Home"), KeyEvent.KEYCODE_DPAD_LEFT)
            keys(KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_CENTER)
            find(tag("settings"))
            Thread.sleep(700)
            shot("21-settings")
            walk(tag("mode-light"), KeyEvent.KEYCODE_DPAD_RIGHT)
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else {
            tap(By.desc("Settings"))
            find(tag("settings"))
            shot("21-settings")
            tap(tag("mode-light"))
        }
        Thread.sleep(1_000)
        shot("22-light-settings")
        d.pressBack()
        find(tag("home"))
        Thread.sleep(1_500)
        shot("23-light-home")
        if (!tv) {
            find(tag("home")).scroll(Direction.DOWN, 0.8f)
            Thread.sleep(1_000)
            shot("24-light-rows")
        }
        openMovie("Quiet Orbit")
        Thread.sleep(1_500)
        shot("25-light-detail")
        if (!tv) {
            find(tag("detail")).scroll(Direction.DOWN, 0.9f)
            Thread.sleep(1_000)
            shot("26-light-detail-rows")
        }
    }
}
