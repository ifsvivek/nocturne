// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.qa

import android.view.KeyEvent
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.FixMethodOrder
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters

/** Numbers instead of clicks, for scripts/android-qa.sh measure and monkey; not part of a plain run. */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class MeasureTest : Qa() {
    private class Mem(val pss: Int, val java: Int, val native: Int, val activities: Int, val views: Int)

    private fun memory(): Mem {
        val m = dumpsys("meminfo $app")
        fun n(rx: String) = Regex(rx).find(m)?.groupValues?.get(1)?.toInt() ?: -1
        return Mem(n("TOTAL PSS:\\s+(\\d+)"), n("Java Heap:\\s+(\\d+)"), n("Native Heap:\\s+(\\d+)"), n("Activities:\\s+(\\d+)"), n("Views:\\s+(\\d+)"))
    }

    private fun note(what: String, m: Mem) = sh("log -t NOCTURNE-QA measure $what: pss=${m.pss}K java=${m.java}K native=${m.native}K activities=${m.activities} views=${m.views}")

    /** Leaves the app signed in for what follows. */
    @Test
    fun signIn() {
        signedIn()
    }

    @Test
    fun pages() {
        signIn()
        open("Glass Harbour")
        keys(KeyEvent.KEYCODE_BACK, gap = 800)
        fun round() {
            if (tv) keys(KeyEvent.KEYCODE_DPAD_CENTER) else open("Glass Harbour")
            find(tag("detail"))
            Thread.sleep(600)
            keys(KeyEvent.KEYCODE_BACK, gap = 600)
        }
        repeat(5) { round() }
        val a = memory()
        note("after 5 pages", a)
        repeat(20) { round() }
        val b = memory()
        note("after 25 pages", b)
        repeat(20) { round() }
        val c = memory()
        note("after 45 pages", c)
        check(c.activities == 1) { "${c.activities} activities" }
        // Caches fill in the first rounds; what still grows in the second twenty is a leak.
        check(c.pss - b.pss < 25_000) { "grew ${c.pss - b.pss} K over the last 20 pages" }
    }

    @Test
    fun players() {
        signIn()
        val m = movie("Harbour Signal")
        fun round() {
            open("Harbour Signal")
            play()
            running()
            leavePlayer()
        }
        repeat(3) { round() }
        val a = memory()
        note("after 3 films", a)
        repeat(12) { round() }
        val b = memory()
        note("after 15 films", b)
        val sessions = Regex("package=$app\\b").findAll(dumpsys("media_session")).count()
        check(sessions == 0) { "$sessions media sessions left" }
        check(b.pss - a.pss < 50_000) { "grew ${b.pss - a.pss} K over 12 films" }
        ask { setPlayed(m.id, false) }
    }

    @Test
    fun fiveMinutes() {
        signIn()
        ask { setPlayed(movie("Reel Endless").id, false) }
        open("Reel Endless")
        play()
        running()
        note("playing", memory())
        val from = position()
        Thread.sleep(300_000)
        note("after 5 minutes of playing", memory())
        val p = position() - from
        check(p in 290_000..330_000) { "played ${p / 1000} s in 300" }
        check("SCREEN_BRIGHT" in dumpsys("power") || "keepScreenOn" in dumpsys("window") || "KEEP_SCREEN_ON" in dumpsys("window")) { "the screen may go dark while it plays" }
        leavePlayer()
        Thread.sleep(2_000)
        check(app !in dumpsys("power").substringAfter("Wake Locks:").substringBefore("Suspend Blockers")) { "a wake lock is left" }
        check("KEEP_SCREEN_ON" !in dumpsys("window").lines().filter { app in it }.joinToString()) { "the screen is still kept on" }
        ask { setPlayed(movie("Reel Endless").id, false) }
    }
}
