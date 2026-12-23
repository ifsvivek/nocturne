// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.qa

import android.app.UiModeManager
import android.content.res.Configuration
import android.os.Build
import android.os.SystemClock
import android.view.KeyEvent
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.Configurator
import androidx.test.uiautomator.StaleObjectException
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import io.github.ifsvivek.nocturne.core.Client
import io.github.ifsvivek.nocturne.core.Device
import io.github.ifsvivek.nocturne.core.Item
import io.github.ifsvivek.nocturne.core.TICKS_PER_MS
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.rules.TestName
import java.io.File
import java.util.concurrent.TimeUnit

/** The app from another process: every test starts it with empty data (or signed in, see [signedIn]) and ends with a look at the crash log. */
abstract class Qa {
    @get:Rule val test = TestName()
    private val ins = InstrumentationRegistry.getInstrumentation()
    private val args = InstrumentationRegistry.getArguments()
    val d: UiDevice = UiDevice.getInstance(ins)
    val app: String = args.getString("app")!!
    val pass: String = args.getString("pass")!!
    private val pass2: String = args.getString("pass2") ?: ""
    val name = "demo"
    val tv = ins.context.getSystemService(UiModeManager::class.java).currentModeType == Configuration.UI_MODE_TYPE_TELEVISION

    val host = "10.0.2.2"
    /** Through the faulty network of scripts/android-qa-proxy.py; the tests themselves ask the server directly. */
    val proxy = "http://$host:18101"
    val direct = "http://$host:18099"
    val second = "http://$host:18199"
    private val http = OkHttpClient.Builder().readTimeout(100, TimeUnit.SECONDS).build()

    fun sh(cmd: String): String = d.executeShellCommand(cmd)
    fun board(path: String): String = http.newCall(Request.Builder().url("http://$host:18103/$path").build()).execute().use { check(it.isSuccessful) { "$path: ${it.code}" }; it.body!!.string() }
    fun mode(m: String) = board("mode?m=$m")

    private var adminToken: String? = null

    /** The server's own API, as its administrator. */
    fun admin(method: String, path: String, body: String? = null): JsonElement {
        val tok = adminToken ?: if (path.endsWith("/login")) null else admin("POST", "auth/login", """{"username":"$name","password":"$pass"}""").jsonObject["token"]!!.jsonPrimitive.content.also { adminToken = it }
        val r = Request.Builder().url("http://$host:18100/api/v1/$path").method(method, body?.toRequestBody("application/json".toMediaType()) ?: if (method == "GET") null else ByteArray(0).toRequestBody())
        tok?.let { r.header("Authorization", "Bearer $it") }
        return http.newCall(r.build()).execute().use { check(it.isSuccessful) { "$path: ${it.code} ${it.body?.string()}" }; it.body!!.string().let { t -> if (t.isBlank()) JsonObject(emptyMap()) else Json.parseToJsonElement(t) } }
    }

    private fun login(url: String, pw: String) = runBlocking {
        val c = Client(url, Device("qa-other", "qa-other", "1"))
        c.login(name, pw).let { Client(url, c.device, it.token, it.user.id) }
    }

    /** Another device on the same account: it asks the server what the app told it. */
    val other: Client by lazy { login(direct, pass) }
    val other2: Client by lazy { login(second, pass2) }
    fun <T> ask(block: suspend Client.() -> T): T = runBlocking { other.block() }
    fun movie(title: String): Item = ask { search(title) }.first { it.name == title && it.type != "Episode" }

    /** What the app says it is playing: the item's name and the position in ms. */
    fun playingOnServer(): Triple<String, Long, Boolean>? {
        val r = Request.Builder().url("$direct/Sessions").build()
        val all: JsonArray = other.http.newCall(r).execute().use { Json.parseToJsonElement(it.body!!.string()).jsonArray }
        val s = all.map { it.jsonObject }.firstOrNull { it["Client"]?.jsonPrimitive?.contentOrNull == "NOCTURNE Android" && it["DeviceName"]?.jsonPrimitive?.contentOrNull != "qa-other" && it["NowPlayingItem"] is JsonObject } ?: return null
        val p = s["PlayState"] as? JsonObject
        return Triple(s["NowPlayingItem"]!!.jsonObject["Name"]!!.jsonPrimitive.content, (p?.get("PositionTicks")?.jsonPrimitive?.contentOrNull?.toLong() ?: 0) / TICKS_PER_MS, p?.get("IsPaused")?.jsonPrimitive?.contentOrNull == "true")
    }

    // ---- looking

    fun tag(t: String): BySelector = By.res(t)

    /** The system hands out remembered nodes that can be several changes old. */
    fun look(s: BySelector): UiObject2? {
        if (Build.VERSION.SDK_INT >= 34) ins.uiAutomation.clearCache()
        return d.findObject(s)
    }

    fun wait(s: BySelector, ms: Long = 15_000): UiObject2? {
        val end = SystemClock.uptimeMillis() + ms
        while (true) {
            look(s)?.let { return it }
            if (SystemClock.uptimeMillis() > end) return null
            Thread.sleep(120)
        }
    }

    fun fail(why: String): Nothing {
        shot("FAIL")
        throw AssertionError(why)
    }

    fun find(s: BySelector, ms: Long = 15_000): UiObject2 = wait(s, ms) ?: fail("not on screen: $s")
    fun gone(s: BySelector, ms: Long = 10_000) = until(ms, "still on screen: $s") { look(s) == null }

    fun until(ms: Long, why: String, ok: () -> Boolean) {
        val end = SystemClock.uptimeMillis() + ms
        while (!runCatching(ok).getOrDefault(false)) {
            if (SystemClock.uptimeMillis() > end) fail(why)
            Thread.sleep(150)
        }
    }

    fun check(ok: Boolean, why: () -> String) {
        if (!ok) fail(why())
    }

    fun tap(s: BySelector, ms: Long = 15_000) {
        repeat(5) {
            try {
                return find(s, ms).click()
            } catch (_: StaleObjectException) {
                Thread.sleep(250)
            }
        }
        fail("cannot click $s")
    }

    fun type(s: BySelector, text: String) {
        repeat(5) {
            try {
                find(s).text = text
                return
            } catch (_: StaleObjectException) {
                Thread.sleep(250)
            }
        }
        fail("cannot type into $s")
    }

    fun shot(n: String) {
        Thread.sleep(250)
        val dir = File(ins.context.getExternalFilesDir(null), "shots").apply { mkdirs() }
        d.takeScreenshot(File(dir, "${if (tv) "tv" else "phone"}-${test.methodName}-$n.png"))
    }

    fun keys(vararg codes: Int, gap: Long = 300) = codes.forEach {
        d.pressKeyCode(it)
        Thread.sleep(gap)
    }

    /** Whatever holds the focus, as text to compare. */
    fun focused(): String? = look(By.focused(true))?.let { f ->
        runCatching { listOfNotNull(f.resourceName, f.contentDescription, f.text, f.visibleBounds.toShortString()).joinToString("|") + f.findObjects(By.textContains("")).take(3).joinToString { it.text } }.getOrNull()
    }

    fun focusIn(s: BySelector) = look(s)?.let { it.hasObject(By.focused(true)) || generateSequence(it) { o -> o.parent }.take(4).any { o -> o.isFocused } } == true

    fun walk(s: BySelector, key: Int, most: Int = 14) {
        repeat(most) {
            if (focusIn(s)) return
            keys(key)
        }
        if (!focusIn(s)) fail("focus never reached $s, it is at ${focused()}")
    }

    // ---- the app

    fun launch() {
        sh("am start -W -n $app/io.github.ifsvivek.nocturne.MainActivity -a android.intent.action.MAIN -c android.intent.category.${if (tv) "LEANBACK_LAUNCHER" else "LAUNCHER"}")
        find(By.pkg(app))
    }

    fun pid() = sh("pidof $app").trim()

    /** Ends the process the way the system does when it needs memory: the activity's saved state stays. */
    fun kill() {
        d.pressHome()
        Thread.sleep(2_500)
        val old = pid()
        until(20_000, "process $old does not end") { sh("am kill $app"); Thread.sleep(700); pid() != old }
        // From the list of recent apps, like a person: the task comes back with its state.
        launch()
        check(pid() != old) { "same process" }
    }

    /** At the sign-in form of [url]. */
    fun toServer(url: String) {
        type(tag("address"), url)
        if (tv) {
            walk(tag("connect"), KeyEvent.KEYCODE_DPAD_DOWN)
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else tap(tag("connect"))
    }

    fun credentials(user: String, pw: String) {
        type(tag("user"), user)
        type(tag("pass"), pw)
        if (tv) {
            closeKeyboard()
            walk(tag("signin"), KeyEvent.KEYCODE_DPAD_UP, 4)
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else tap(tag("signin"))
    }

    /** Quick Connect, approved by the administrator through the server's own API. */
    fun approve(): String {
        var code = ""
        until(20_000, "no code") { code = look(tag("code"))!!.text; code.length >= 4 }
        admin("POST", "gateway/quickconnect/$code")
        return code
    }

    fun signIn(url: String = proxy, pw: String = pass) {
        toServer(url)
        // Not the code: the server hands out a few at a time only, and a run opens this form often.
        find(tag("user"), 25_000)
        credentials(name, pw)
        find(tag("home"), 25_000)
    }

    fun signIn2() {
        toServer(second)
        find(tag("user"), 25_000)
        credentials(name, pass2)
    }

    /** Which of the two servers the Libraries page is from: only the first one has shows. */
    fun onServer(n: Int) {
        tap(By.desc("Libraries"))
        find(By.text("Movies"), 20_000)
        until(20_000, "not server $n") { (look(By.text("Shows")) != null) == (n == 1) }
    }

    fun fresh() {
        sh("pm clear $app")
        launch()
        find(tag("address"))
    }

    fun signedIn(url: String = proxy) {
        fresh()
        signIn(url)
    }

    fun open(title: String) {
        if (tv) {
            tvTab(1)
            find(tag("query"))
        } else tap(By.desc("Search"))
        type(tag("query"), title)
        find(By.desc(title))
        Thread.sleep(500)
        if (tv) {
            closeKeyboard()
            // With results from before, the focus stays on the tab, and Down would go along the rail.
            if (inRail()) keys(KeyEvent.KEYCODE_DPAD_RIGHT)
            walk(By.desc(title), KeyEvent.KEYCODE_DPAD_DOWN)
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else tap(By.desc(title))
        find(tag("detail"))
        assertEquals(title.uppercase(), find(tag("title")).text)
    }

    /** A text field that gets the focus opens the keyboard, which takes the keys until Back. */
    fun closeKeyboard() {
        if (Regex("mInputShown=true").containsMatchIn(dumpsys("input_method"))) keys(KeyEvent.KEYCODE_BACK, gap = 500)
    }

    private fun inRail() = look(By.focused(true))?.let { f -> f.resourceName?.startsWith("rail-") == true || f.parent?.resourceName?.startsWith("rail-") == true || f.children.any { it.resourceName?.startsWith("rail-") == true } } == true

    /** From anywhere on a page into the rail, then to tab [n]. */
    fun tvTab(n: Int) {
        closeKeyboard()
        for (i in 0..12) {
            if (inRail()) break
            keys(KeyEvent.KEYCODE_DPAD_LEFT)
        }
        repeat(4) { keys(KeyEvent.KEYCODE_DPAD_UP) }
        repeat(n) { keys(KeyEvent.KEYCODE_DPAD_DOWN) }
        keys(KeyEvent.KEYCODE_DPAD_CENTER)
    }

    fun play() {
        if (tv) {
            walk(tag("play"), KeyEvent.KEYCODE_DPAD_UP, 3)
            keys(KeyEvent.KEYCODE_DPAD_CENTER)
        } else tap(tag("play"))
        find(tag("player"))
    }

    /** Ends Android's own decoder service, as a crash of it does. Only an emulator whose adb runs as root allows it. */
    fun killDecoder() {
        val all = sh("ps -A -o PID,NAME").lines().map { it.trim().split(Regex("\\s+")) }.filter { it.size == 2 && "media.c2" in it[1] }.map { it[0] }
        all.forEach { sh("kill -9 $it") }
        Thread.sleep(300)
        val left = sh("ps -A -o PID").lines().map { it.trim() }
        org.junit.Assume.assumeTrue("not root", all.isNotEmpty() && all.none { it in left })
    }

    private fun millis(t: String) = t.split(':').fold(0L) { a, s -> a * 60 + s.toLong() } * 1000

    /** Shows the controls and reads the position. */
    fun position(of: String = "position"): Long {
        repeat(8) {
            look(tag(of))?.let { o -> runCatching { return millis(o.text) } }
            if (tv) keys(KeyEvent.KEYCODE_DPAD_UP) else d.click(d.displayWidth / 2, d.displayHeight / 4)
            wait(tag(of), 1_500)
        }
        fail("no $of")
    }

    /** The picture runs: the position moves. */
    fun running(ms: Long = 25_000) {
        var last = -1L
        until(ms, "does not play, at $last") {
            val p = position()
            val ok = last in 0 until p
            last = p
            if (!ok) Thread.sleep(1_100)
            ok
        }
    }

    fun paused() {
        val a = position()
        Thread.sleep(2_500)
        val b = position()
        check(a == b) { "still running: $a to $b" }
    }

    fun leavePlayer() {
        repeat(4) {
            if (look(tag("player")) == null && look(tag("player-error")) == null) return
            keys(KeyEvent.KEYCODE_BACK, gap = 900)
        }
        if (look(tag("player")) != null) fail("cannot leave the player")
    }

    fun uid() = Regex("(?:appId|userId)=(\\d+)").find(dumpsys("package $app"))!!.groupValues[1]
    fun sounding() = dumpsys("audio").lines().any { "AudioPlaybackConfiguration" in it && ":${uid()}/" in it && "state:started" in it }
    fun dumpsys(what: String) = sh("dumpsys $what")

    @Before
    fun before() {
        Configurator.getInstance().waitForIdleTimeout = 250
        sh("logcat -b crash -c")
        runCatching { mode("ok") }
        d.wakeUp()
        sh("wm dismiss-keyguard")
        if (!tv) d.setOrientationNatural()
        sh("log -t NOCTURNE-QA start ${test.methodName}")
    }

    @After
    fun after() {
        runCatching { mode("ok") }
        val crash = sh("logcat -d -b crash")
        val anr = sh("logcat -d -b events -s am_anr:I").lines().filter { app in it }
        sh("logcat -b events -c")
        if (crash.contains("Process: $app")) throw AssertionError("the app crashed:\n${crash.take(3_000)}")
        if (anr.isNotEmpty()) throw AssertionError("the app hung: $anr")
    }
}
