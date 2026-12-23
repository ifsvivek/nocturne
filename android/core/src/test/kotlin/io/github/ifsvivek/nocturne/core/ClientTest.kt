// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.core

import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test

/** The client against recorded gateway answers: `src/test/resources` holds what a throwaway gateway over the generated demo library sent (scripts/android-fixtures.sh). */
class ClientTest {
    private val srv = MockWebServer()
    private val dev = Device("dev-1", "Pixel \"Test\"", "1.0")
    private fun client() = Client(srv.url("/").toString(), dev, "TOK", "u1")
    private fun recorded(name: String) = javaClass.getResource("/$name.json")!!.readText()
    private fun answer(body: String = "", code: Int = 200) = srv.enqueue(MockResponse().setResponseCode(code).setBody(body))

    @Before fun start() = srv.start()
    @After fun stop() = srv.shutdown()

    @Test
    fun signInSendsTheDeviceAndNoToken() = runBlocking {
        answer("""{"User":{"Id":"u1","Name":"demo","Policy":{}},"AccessToken":"abc","ServerId":"s"}""")
        val r = Client(srv.url("/").toString(), dev).login("demo", "pw")
        assertEquals("abc" to "u1", r.token to r.user.id)
        val q = srv.takeRequest()
        assertEquals("/Users/AuthenticateByName", q.path)
        assertEquals("MediaBrowser Client=\"NOCTURNE Android\", Device=\"Pixel Test\", DeviceId=\"dev-1\", Version=\"1.0\"", q.getHeader("Authorization"))
        assertEquals("""{"Username":"demo","Pw":"pw"}""", q.body.readUtf8())
    }

    @Test
    fun aRefusedSignInIsAn401() = runBlocking {
        answer("""{"title":"Invalid username or password"}""", 401)
        try {
            Client(srv.url("/").toString(), dev).login("demo", "no")
            fail()
        } catch (e: HttpError) {
            assertEquals(401, e.code)
        }
    }

    @Test
    fun quickConnect() = runBlocking {
        answer("""{"Authenticated":false,"Secret":"s3","Code":"123456","DeviceId":"dev-1"}""")
        answer("""{"Authenticated":true,"Secret":"s3","Code":"123456"}""")
        answer("""{"User":{"Id":"u1","Name":"demo"},"AccessToken":"abc"}""")
        val c = Client(srv.url("/").toString(), dev)
        val q = c.quickConnectStart()
        assertEquals("123456", q.code)
        assertTrue(c.quickConnectState(q.secret).approved)
        assertEquals("abc", c.quickConnectLogin(q.secret).token)
        assertEquals("POST", srv.takeRequest().method)
        assertEquals("/QuickConnect/Connect?secret=s3", srv.takeRequest().path)
        assertEquals("""{"Secret":"s3"}""", srv.takeRequest().body.readUtf8())
    }

    @Test
    fun theTokenGoesToTheOwnServerOnly() = runBlocking {
        val other = MockWebServer().apply { start() }
        other.enqueue(MockResponse().setBody("{}"))
        srv.enqueue(MockResponse().setResponseCode(302).setHeader("Location", other.url("/System/Info/Public")))
        client().publicInfo()
        assertTrue(srv.takeRequest().getHeader("Authorization")!!.contains("Token=\"TOK\""))
        assertNull(other.takeRequest().getHeader("Authorization"))
        other.shutdown()
        assertFalse(client().streamUrl("i", "m").toString().contains("TOK"))
        assertFalse(client().image("i", "Primary", "t", 100).contains("TOK"))
    }

    @Test
    fun recordedListsAndItems() = runBlocking {
        for (f in listOf("views", "movies", "movie", "latest", "episodes")) answer(recorded(f))
        val c = client()
        assertEquals(listOf("movies", "tvshows"), c.views().map { it.collectionType }.sortedBy { it })
        val movies = c.library("v", "Movie", LibraryQuery(Sort.Rating, "Drama", unwatched = true), 0, 50)
        assertTrue(movies.total > 5 && movies.items.all { it.type == "Movie" && it.id.isNotEmpty() })
        val m = c.item("x")
        assertEquals("Harbour Signal", m.name)
        assertEquals(3, m.chapters.size)
        assertEquals("h264", m.sources[0].video?.codec)
        assertTrue(c.latest("v").isNotEmpty())
        val e = c.episodes("s")
        assertEquals("S1 E1", e.first { it.parentIndex == 1 }.episodeCode)
        assertNotNull(nextEpisode(e, e[0]))
        srv.takeRequest()
        val q = srv.takeRequest().requestUrl!!
        assertEquals("CommunityRating" to "Descending", q.queryParameter("sortBy") to q.queryParameter("sortOrder"))
        assertEquals("Drama" to "IsUnplayed", q.queryParameter("genres") to q.queryParameter("filters"))
    }

    @Test
    fun playbackIsDirectOnly() = runBlocking {
        answer(recorded("playback"))
        val c = client()
        val s = c.playbackInfo("item", "src").sources.first()
        val body = lenientJson.parseToJsonElement(srv.takeRequest().body.readUtf8()).jsonObject
        assertEquals("false", body["EnableTranscoding"]!!.jsonPrimitive.content)
        assertEquals("true", body["EnableDirectStream"]!!.jsonPrimitive.content)
        assertEquals(0, body["DeviceProfile"]!!.jsonObject["TranscodingProfiles"]!!.jsonArray.size)
        assertTrue(body["DeviceProfile"]!!.jsonObject["DirectPlayProfiles"]!!.jsonArray.isNotEmpty())
        val u = c.streamUrl("item", s.id)
        assertEquals("true" to s.id, u.queryParameter("static") to u.queryParameter("mediaSourceId"))
        val sub = s.subtitles.single { it.isExternal }
        val url = c.subtitleUrl(sub)!!
        assertTrue(url.encodedPath, Regex("/Videos/[^/]+/[^/]+/Subtitles/\\d+/0/Stream\\.\\w+").matches(url.encodedPath))
        assertNull("the key in the query is dropped", url.query)
    }

    @Test
    fun segmentsAreRead() = runBlocking {
        answer(recorded("segments"))
        val s = client().segments("i")
        assertTrue(s.single { it.isIntro }.let { 5_000L in it && 31_000L !in it })
        assertEquals(1, s.count { it.isOutro })
    }

    @Test
    fun marksAndReports() = runBlocking {
        repeat(5) { answer(code = 204) }
        val c = client()
        c.setPlayed("i", true)
        c.setFavourite("i", false)
        c.reportStart(reportBody("i", "m", "ps", 0, false))
        c.reportProgress(reportBody("i", "m", "ps", 5_000, true))
        c.reportStopped(reportBody("i", "m", "ps", 6_000, false))
        assertEquals("POST /UserPlayedItems/i?userId=u1", srv.takeRequest().run { "$method $path" })
        assertEquals("DELETE /UserFavoriteItems/i?userId=u1", srv.takeRequest().run { "$method $path" })
        assertEquals("/Sessions/Playing", srv.takeRequest().path)
        val p = srv.takeRequest()
        assertEquals("/Sessions/Playing/Progress", p.path)
        val b: JsonObject = lenientJson.parseToJsonElement(p.body.readUtf8()).jsonObject
        assertEquals("50000000" to "true", b["PositionTicks"]!!.jsonPrimitive.content to b["IsPaused"]!!.jsonPrimitive.content)
        assertEquals("/Sessions/Playing/Stopped", srv.takeRequest().path)
    }

    @Test
    fun probeFindsTheServerBehindAPort() = runBlocking {
        srv.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest) = MockResponse().setBody("""{"Id":"srv","ServerName":"NOCTURNE"}""")
        }
        val r = Client.probe("127.0.0.1:${srv.port}", dev)
        assertEquals("http://127.0.0.1:${srv.port}" to "NOCTURNE", r!!.first.base to r.second.name)
        srv.dispatcher = object : Dispatcher() {
            override fun dispatch(request: RecordedRequest) = MockResponse().setBody("<html>a router</html>")
        }
        assertNull(Client.probe("127.0.0.1:${srv.port}", dev))
    }

    @Test
    fun liveMessagesReachTheListener() {
        val seen = java.util.concurrent.LinkedBlockingQueue<String>()
        srv.enqueue(MockResponse().withWebSocketUpgrade(object : okhttp3.WebSocketListener() {
            override fun onOpen(webSocket: okhttp3.WebSocket, response: okhttp3.Response) {
                webSocket.send("""{"MessageType":"ForceKeepAlive","Data":60}""")
                webSocket.send("""{"MessageType":"UserDataChanged","Data":{}}""")
                webSocket.close(1000, null)
            }
        }))
        client().listen({ seen.add("change") }, { seen.add("closed") })
        assertEquals("change", seen.poll(5, java.util.concurrent.TimeUnit.SECONDS))
        assertEquals("closed", seen.poll(5, java.util.concurrent.TimeUnit.SECONDS))
        assertTrue(srv.takeRequest().getHeader("Authorization")!!.contains("TOK"))
    }
}
