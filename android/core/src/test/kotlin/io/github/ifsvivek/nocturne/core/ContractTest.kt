// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.core

import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import okhttp3.mockwebserver.SocketPolicy
import okhttp3.tls.HandshakeCertificates
import okhttp3.tls.HeldCertificate
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import java.io.IOException
import java.net.InetAddress
import java.util.concurrent.TimeUnit

/** Every call of the client against what the gateway really sent (scripts/android-fixtures.sh), against the same answers damaged in every place, and against a server or a network that misbehaves. Whatever comes, a call answers or throws an [IOException]: anything else would end the app. */
class ContractTest {
    private val srv = MockWebServer()
    private val dev = Device("dev-1", "Pixel", "1.0")
    private fun client(http: OkHttpClient = Client.sharedHttp) = Client(srv.url("/").toString(), dev, "TOK", "u1", http)
    private fun recorded(name: String) = javaClass.getResource("/$name.json")!!.readText()

    @Before fun start() = srv.start()
    @After fun stop() = srv.shutdown()

    private class Call(val fixture: String, val path: String, val run: suspend (Client) -> Any?, val check: (Any?) -> Boolean)

    private inline fun <reified T> call(fixture: String, path: String, noinline run: suspend (Client) -> T, noinline check: (T) -> Boolean) = Call(fixture, path, run) { check(it as T) }

    private val calls = listOf(
        call("public", "/System/Info/Public", { it.publicInfo() }, { it.id.isNotEmpty() && it.name == "NOCTURNE" }),
        call("auth", "/Users/AuthenticateByName", { it.login("demo", "pw") }, { it.token == "KEY" && it.user.name == "demo" && it.user.id.isNotEmpty() }),
        call("auth", "/Users/AuthenticateWithQuickConnect", { it.quickConnectLogin("s") }, { it.token == "KEY" }),
        call("quickconnect", "/QuickConnect/Initiate", { it.quickConnectStart() }, { it.code == "123456" && it.secret.isNotEmpty() && !it.approved }),
        call("quickconnect", "/QuickConnect/Connect", { it.quickConnectState("s") }, { !it.approved }),
        call("views", "/UserViews", { it.views() }, { v -> v.map { it.collectionType }.toSet() == setOf("movies", "tvshows") }),
        call("resume", "/UserItems/Resume", { it.resume() }, { it.single().progress > 0 }),
        call("nextup", "/Shows/NextUp", { it.nextUp() }, { it.single().type == "Episode" }),
        call("latest", "/Items/Latest", { it.latest("v") }, { it.isNotEmpty() }),
        call("movie", "/Items/x", { it.item("x") }, { it.name == "Harbour Signal" && it.chapters.size == 3 }),
        call("parts", "/Videos/x/AdditionalParts", { it.parts("x") }, { it.single().type == "Movie" }),
        call("versions", "/Items/x", { it.item("x") }, { i -> i.sources.map { it.name } == listOf("720p", "360p") }),
        call("series", "/Items/x", { it.item("x") }, { it.type == "Series" && it.people.isNotEmpty() }),
        call("similar", "/Items/x/Similar", { it.similar("x") }, { true }),
        call("extras", "/Items/x/SpecialFeatures", { it.extras("x") }, { it.size == 1 }),
        call("trailers", "/Items/x/LocalTrailers", { it.trailers("x") }, { it.size == 1 }),
        call("seasons", "/Shows/x/Seasons", { it.seasons("x") }, { it.size == 4 && it[0].name == "Specials" }),
        call("episodes", "/Shows/x/Episodes", { it.episodes("x") }, { e -> e.map { it.parentIndex } == listOf(0, 1, 1) }),
        call("genres", "/Genres", { it.genres("v") }, { "Drama" in it }),
        call("movies", "/Items", { it.library("v", "Movie", LibraryQuery(), 4) }, { it.total > 5 && it.items.size == 4 }),
        call("search", "/Items", { it.search("reel") }, { it.isNotEmpty() }),
        call("person", "/Items", { it.byPerson("p") }, { it.isNotEmpty() }),
        call("boxset", "/Items", { it.children("b") }, { it.size == 2 }),
        call("playlists", "/Items", { it.playlists() }, { it.single().type == "Playlist" }),
        call("playlist", "/Playlists/p/Items", { it.playlistItems("p") }, { !it.single().playlistItemId.isNullOrEmpty() }),
        call("created", "/Playlists", { it.createPlaylist("n", "i") }, { it.isNotEmpty() }),
        call("playback", "/Items/x/PlaybackInfo", { it.playbackInfo("x") }, { it.sources.single().subtitles.isNotEmpty() }),
        call("playback-tracks", "/Items/x/PlaybackInfo", { it.playbackInfo("x") }, { p -> p.sources.single().run { audio.size == 2 && subtitles.size == 4 && subtitles.count { it.isExternal } == 3 } }),
        call("segments", "/MediaSegments/x", { it.segments("x") }, { it.size == 2 }),
    )

    /** Answers every request with [body], or the first page of a list and then nothing. */
    private fun always(code: Int = 200, body: () -> String) {
        srv.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest) = MockResponse().setResponseCode(code)
                .setBody(if ((request.requestUrl!!.queryParameter("startIndex")?.toInt() ?: 0) > 0) """{"Items":[],"TotalRecordCount":0}""" else body())
        }
    }

    @Test
    fun everyCallReadsItsRecordedAnswer() = runBlocking {
        for (c in calls) {
            always { recorded(c.fixture) }
            val v = c.run(client())
            assertTrue("${c.fixture}: $v", c.check(v))
            assertEquals(c.path, srv.takeRequest().requestUrl!!.encodedPath)
            while (srv.takeRequest(1, TimeUnit.MILLISECONDS) != null) Unit
        }
    }

    /** Every way to put [f]'s result in the place of one value of the tree (null from [f]: the field is left out). */
    private fun damaged(e: JsonElement, f: (JsonElement) -> JsonElement?): Sequence<JsonElement> = sequence {
        when (e) {
            is JsonObject -> for ((k, v) in e) {
                yield(JsonObject(e.toMutableMap().apply { f(v).let { if (it == null) remove(k) else put(k, it) } }))
                for (d in damaged(v, f)) yield(JsonObject(e + (k to d)))
            }
            is JsonArray -> e.forEachIndexed { i, v -> for (d in damaged(v, f)) yield(JsonArray(e.toMutableList().apply { set(i, d) })) }
            else -> {}
        }
    }

    /** Answered without a network, which would cost minutes over so many bodies. */
    private fun decode(c: Call, body: String) = runBlocking {
        c.run(client(OkHttpClient.Builder().addInterceptor {
            val more = (it.request().url.queryParameter("startIndex")?.toInt() ?: 0) > 0
            Response.Builder().request(it.request()).protocol(Protocol.HTTP_1_1).code(200).message("OK").body((if (more) "{}" else body).toResponseBody()).build()
        }.build()))
    }

    /** The heart of the matter: a field may be missing or null anywhere without costing the screen. */
    @Test
    fun aMissingOrNullFieldNeverCostsTheAnswer() {
        for (c in calls) {
            val whole = lenientJson.parseToJsonElement(recorded(c.fixture))
            // The same shape repeats in lists, so equal bodies are asked once.
            for (v in (damaged(whole) { null } + damaged(whole) { JsonNull }).map { it.toString() }.toSet()) {
                try {
                    decode(c, v)
                } catch (e: IOException) {
                    // A sign-in without a token or an id is no sign-in.
                    if (c.fixture != "auth") throw AssertionError("${c.fixture}: ${v.take(300)}", e)
                }
            }
        }
    }

    @Test
    fun aWrongTypeOrShapeIsAnIoExceptionAtMost() {
        val wrong = listOf(JsonPrimitive("text"), JsonPrimitive(-1), JsonPrimitive(1e300), JsonPrimitive(true), JsonArray(listOf(JsonNull)), JsonObject(emptyMap()))
        for (c in calls) {
            val whole = lenientJson.parseToJsonElement(recorded(c.fixture))
            for (w in wrong) for (v in damaged(whole) { w }.map { it.toString() }.toSet().filterIndexed { i, _ -> i % 3 == 0 }) try { decode(c, v) } catch (_: IOException) {}
            for (v in listOf("", "null", "[]", "{}", "[null]", "true", "\"x\"", "<html>", "{\"Items\":null}", "{\"Items\":[]}", "{\"Items\":[{}]}", "\u0000", "[".repeat(3_000))) try { decode(c, v) } catch (_: IOException) {}
        }
    }

    @Test
    fun unknownFieldsLongAndForeignText() {
        val long = "Donaudampfschiff ".repeat(20_000)
        for (name in listOf("夜の灯 مرحبا Ünï 🎬", long, "\\\"</b>&amp;\u202E")) {
            always { """{"Id":"a","Name":${JsonPrimitive(name)},"New":{"Deep":[1,{"x":null}]},"Tags2":[[]],"Type":"Movie"}""" }
            assertEquals(name, runBlocking { client().item("a") }.name)
        }
        always { """{"Items":[]}""" }
        runBlocking { client().search("夜の灯 & a=b?#/%") }
        val sent = generateSequence { srv.takeRequest(1, TimeUnit.MILLISECONDS) }.last()
        assertEquals("夜の灯 & a=b?#/%", sent.requestUrl!!.queryParameter("searchTerm"))
    }

    /** The gateway sends at most 500 entries at once, whatever is asked for (`MAX_PAGE` in crates/gateway/src/lists.rs). */
    private fun library(n: Int, seen: MutableList<Int> = mutableListOf()) {
        srv.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest): MockResponse {
                val q = request.requestUrl!!
                val start = q.queryParameter("startIndex")?.toInt() ?: 0
                val size = minOf(500, q.queryParameter("limit")?.toInt() ?: 500)
                seen += size
                return MockResponse().setBody((start until minOf(n, start + size)).joinToString(",", """{"Items":[""", """],"TotalRecordCount":$n}""") { """{"Id":"i$it","PlaylistItemId":"p$it","Name":"Film $it","Type":"Movie","UserData":{"Played":false}}""" })
            }
        }
    }

    @Test
    fun aLibraryOfFiveThousandIsReadToItsEnd() = runBlocking {
        library(5_000)
        val all = client().library("v", "Movie", LibraryQuery(), 5_000)
        assertEquals(5_000, all.items.map { it.id }.toSet().size)
        assertEquals(5_000, all.total)
        library(1_300)
        val more = client().library("v", "Movie", LibraryQuery(), 900, client().library("v", "Movie", LibraryQuery(), 120).items)
        assertEquals("the next page only adds", (0 until 900).map { "i$it" }, more.items.map { it.id })
        assertEquals("a show of 1,300 episodes", 1_300, client().episodes("s").size)
        assertEquals("a playlist of 1,300", 1_300, client().playlistItems("p").size)
        assertEquals("a collection of 1,300", 1_300, client().children("b").size)
    }

    @Test
    fun aServerThatIgnoresPagesEnds() = runBlocking {
        srv.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest) = MockResponse().setBody("""{"Items":[{"Id":"a"},{"Id":"b"}],"TotalRecordCount":900}""")
        }
        assertEquals(listOf("a", "b"), client().library("v", "Movie", LibraryQuery(), 2_000).items.map { it.id })
    }

    @Test
    fun everyErrorStatusIsAnHttpError() = runBlocking {
        for (code in listOf(400, 401, 403, 404, 409, 429, 500, 502, 503)) for (c in calls) {
            always(code) { """{"title":"no"}""" }
            try {
                c.run(client())
                fail("$code ${c.path}")
            } catch (e: HttpError) {
                assertEquals(code, e.code)
            }
        }
    }

    private val hasty = OkHttpClient.Builder().connectTimeout(1, TimeUnit.SECONDS).readTimeout(400, TimeUnit.MILLISECONDS).build()

    private fun broken(r: MockResponse, http: OkHttpClient = hasty) {
        srv.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest) = r
        }
        try {
            runBlocking { client(http).views() }
            fail("$r")
        } catch (_: IOException) {
        }
    }

    @Test
    fun aBadNetworkIsAnIoException() {
        broken(MockResponse().setSocketPolicy(SocketPolicy.NO_RESPONSE))
        broken(MockResponse().setSocketPolicy(SocketPolicy.DISCONNECT_AFTER_REQUEST))
        broken(MockResponse().setBody(recorded("views")).setSocketPolicy(SocketPolicy.DISCONNECT_DURING_RESPONSE_BODY))
        broken(MockResponse().setBody(recorded("views").dropLast(40)))
        broken(MockResponse().setHeader("Content-Type", "text/html").setBody("<html>Sign in to the hotel network</html>"))
        // Slow is not broken.
        srv.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest) = MockResponse().setBody(recorded("views")).throttleBody(200, 100, TimeUnit.MILLISECONDS)
        }
        assertEquals(2, runBlocking { client(hasty).views() }.size)
    }

    @Test
    fun aSignInWithoutATokenFails() {
        for (body in listOf("{}", """{"AccessToken":""}""", """{"AccessToken":"a","User":{}}""")) {
            always { body }
            try {
                runBlocking { client().login("a", "b") }
                fail(body)
            } catch (_: IOException) {
            }
        }
    }

    // ---- addresses

    private fun tls(cert: HeldCertificate) = HandshakeCertificates.Builder().heldCertificate(cert).build().sslSocketFactory()
    private val cert = HeldCertificate.Builder().addSubjectAlternativeName("localhost").addSubjectAlternativeName("127.0.0.1").build()
    private val trusting = HandshakeCertificates.Builder().addTrustedCertificate(cert.certificate).build().let { Client.sharedHttp.newBuilder().sslSocketFactory(it.sslSocketFactory(), it.trustManager).build() }

    private fun answersLikeAServer() = object : Dispatcher() {
        override fun dispatch(request: RecordedRequest) = when (request.requestUrl!!.encodedPath.removePrefix("/jellyfin")) {
            "/System/Info/Public" -> MockResponse().setBody(recorded("public"))
            "/Users/AuthenticateByName" -> if (request.method == "POST") MockResponse().setBody(recorded("auth")) else MockResponse().setResponseCode(405)
            "/UserViews" -> if ("Token=" in request.getHeader("Authorization").orEmpty()) MockResponse().setBody(recorded("views")) else MockResponse().setResponseCode(401)
            else -> MockResponse().setResponseCode(404)
        }
    }

    /** A proxy that sends http on to https: the account must live at the https address, or its token would be left out of every request (it goes to the server's own origin only) and a sign-in would be turned into a GET. */
    @Test
    fun aRedirectToHttpsBecomesTheAddress() = runBlocking {
        val safe = MockWebServer().apply { useHttps(tls(cert), false); dispatcher = answersLikeAServer(); start() }
        srv.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest) = MockResponse().setResponseCode(301).setHeader("Location", safe.url(request.path!!))
        }
        for (path in listOf("", "/jellyfin")) {
            val (c, info) = Client.probe("http://localhost:${srv.port}$path", dev, trusting)!!
            assertEquals("https://localhost:${safe.port}$path", c.base)
            assertEquals("NOCTURNE", info.name)
            val a = c.login("demo", "pw")
            assertEquals(2, Client(c.base, dev, a.token, a.user.id, trusting).views().size)
        }
        safe.shutdown()
    }

    @Test
    fun httpsIsNeverLeftForHttp() = runBlocking {
        srv.dispatcher = answersLikeAServer()
        val safe = MockWebServer().apply { useHttps(tls(cert), false); start() }
        safe.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest) = MockResponse().setResponseCode(302).setHeader("Location", srv.url(request.path!!))
        }
        val r = runCatching { Client.probe("https://localhost:${safe.port}", dev, trusting) }.getOrNull()
        assertTrue("${r?.first?.base}", r == null)
        safe.shutdown()
    }

    @Test
    fun aCertificateNobodyVouchesForIsRefused() {
        val safe = MockWebServer().apply { useHttps(tls(cert), false); dispatcher = answersLikeAServer(); start() }
        try {
            assertNull(runBlocking { Client.probe("https://localhost:${safe.port}", dev) })
        } catch (e: IOException) {
            assertTrue("$e", e is javax.net.ssl.SSLException)
        }
        try {
            runBlocking { Client(safe.url("/").toString(), dev, "TOK").views() }
            fail()
        } catch (_: javax.net.ssl.SSLException) {
        }
        assertEquals("no request got through", 0, safe.requestCount)
        safe.shutdown()
    }

    @Test
    fun aServerBelowAPathAndSlashes() = runBlocking {
        srv.dispatcher = answersLikeAServer()
        for (typed in listOf("http://127.0.0.1:${srv.port}/jellyfin", "http://127.0.0.1:${srv.port}/jellyfin//", " 127.0.0.1:${srv.port}/jellyfin/ ")) {
            val c = Client.probe(typed, dev)!!.first
            assertEquals("http://127.0.0.1:${srv.port}/jellyfin", c.base)
            assertEquals("/jellyfin/Videos/a/stream", c.streamUrl("a", "b").encodedPath)
            assertEquals("/jellyfin/Videos/a/b/Subtitles/1/0/Stream.srt", c.subtitleUrl(Stream(deliveryUrl = "/Videos/a/b/Subtitles/1/0/Stream.srt?ApiKey=x"))!!.encodedPath)
        }
    }

    @Test
    fun ipv6AndPorts() = runBlocking {
        assertEquals("http://[fd00::1]:18099", candidates("[fd00::1]:18099")[1])
        assertEquals("a bare IPv6 address", listOf("https://[fd00::1]:8099", "http://[fd00::1]:8099"), candidates("fd00::1").take(2))
        assertEquals(listOf("http://[::1]:8099", "http://[::1]"), candidates("http://::1"))
        assertEquals(emptyList<String>(), candidates("host:99999"))
        for (junk in listOf("http://", "://", "a b", "[", "http://[::1", "%", ":::", "http://user@", "\u0000")) candidates(junk)
        val six = MockWebServer().apply { dispatcher = answersLikeAServer(); start(InetAddress.getByName("::1"), 0) }
        assertNotNull(Client.probe("[::1]:${six.port}", dev))
        six.shutdown()
    }

    @Test
    fun theNetworkCanHoldWhileNothingListens() = runBlocking {
        val port = MockWebServer().run { start(); port.also { shutdown() } }
        assertNull(Client.probe("127.0.0.1:$port", dev, hasty))
    }
}
