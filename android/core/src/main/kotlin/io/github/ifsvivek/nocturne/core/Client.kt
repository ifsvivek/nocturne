// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.core

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.Interceptor
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import java.io.IOException
import java.security.cert.CertPathValidatorException
import java.security.cert.CertificateException
import java.util.concurrent.TimeUnit
import javax.net.ssl.SSLException
import javax.net.ssl.SSLPeerUnverifiedException

/** An answer that is not a success. 401 means: sign in again. [retryAfter]: seconds the server asks to wait. */
class HttpError(val code: Int, val path: String, val retryAfter: Int? = null) : IOException("HTTP $code for $path")

private fun HttpUrl.sameOrigin(o: HttpUrl) = host == o.host && port == o.port && scheme == o.scheme

/** The certificate was the problem, not the connection: a plain-http port that is spoken to in TLS fails with an [SSLException] too. */
private fun untrusted(e: Throwable) = e is SSLPeerUnverifiedException || generateSequence(e) { it.cause }.take(8).any { it is CertificateException || it is CertPathValidatorException }

data class Device(val id: String, val name: String, val version: String)

private fun quoted(s: String) = s.filter { it in ' '..'~' && it != '"' && it != '\\' }.ifBlank { "Android" }

fun authorization(d: Device, token: String?): String =
    "MediaBrowser Client=\"NOCTURNE Android\", Device=\"${quoted(d.name)}\", DeviceId=\"${quoted(d.id)}\", Version=\"${quoted(d.version)}\"" +
        (token?.let { ", Token=\"${quoted(it)}\"" } ?: "")

/** One server and, once signed in, one account on it. The token travels only in the `Authorization` header and only to that server's own address, never in a URL. */
class Client(val base: String, val device: Device, val token: String? = null, val userId: String = "", http: OkHttpClient = sharedHttp) {
    private val root: HttpUrl = base.trimEnd('/').toHttpUrl()

    /** Also used by the player and the image loader. */
    val http: OkHttpClient = http.newBuilder().addNetworkInterceptor(Interceptor { chain ->
        // A network interceptor sees every hop, so a redirect to another host does not get the token.
        val r = chain.request()
        if (root.isHttps && !r.url.isHttps) throw IOException("the server leads from https to http")
        chain.proceed(if (r.url.sameOrigin(root)) r.newBuilder().header("Authorization", authorization(device, token)).build() else r.newBuilder().removeHeader("Authorization").build())
    }).build()

    fun url(path: String, vararg query: Pair<String, Any?>): HttpUrl = root.newBuilder().apply {
        path.trim('/').split('/').forEach { addPathSegment(it) }
        query.forEach { (k, v) -> if (v != null) addQueryParameter(k, v.toString()) }
    }.build()

    private suspend fun <T> call(method: String, url: HttpUrl, body: JsonObject? = null, read: (Response) -> T): T = withContext(Dispatchers.IO) {
        val payload: RequestBody? = body?.toString()?.toRequestBody(JSON) ?: if (method == "POST") ByteArray(0).toRequestBody(null) else null
        http.newCall(Request.Builder().url(url).method(method, payload).build()).execute().use {
            if (!it.isSuccessful) {
                // The token was left out after a redirect to another address, so a refusal there says nothing about it.
                if (!it.request.url.sameOrigin(root)) throw IOException("HTTP ${it.code} after a redirect")
                throw HttpError(it.code, url.encodedPath, it.header("Retry-After")?.toIntOrNull())
            }
            read(it)
        }
    }

    private suspend inline fun <reified T> get(path: String, vararg query: Pair<String, Any?>): T = call("GET", url(path, *query)) { decode(it) }
    private suspend inline fun <reified T> post(path: String, body: JsonObject? = null, vararg query: Pair<String, Any?>): T = call("POST", url(path, *query), body) { decode(it) }
    private suspend fun send(method: String, path: String, body: JsonObject? = null, vararg query: Pair<String, Any?>) = call(method, url(path, *query), body) { }

    private inline fun <reified T> decode(r: Response): T = try {
        lenientJson.decodeFromString<T>(r.body?.string().orEmpty())
    } catch (e: IllegalArgumentException) {
        throw IOException("unexpected answer from the server", e)
    }

    /** The first [count] entries of a list, asked for page by page: the gateway sends 500 at most, whatever is asked for. [have] is what is known already. */
    private suspend fun paged(count: Int, have: List<Item> = emptyList(), page: suspend (start: Int, limit: Int) -> ItemList): ItemList {
        val all = LinkedHashMap<String, Item>()
        have.associateByTo(all) { it.playlistItemId ?: it.id }
        var start = have.size
        while (true) {
            val p = page(start, minOf(PAGE, count - start))
            val before = all.size
            p.items.associateByTo(all) { it.playlistItemId ?: it.id }
            start += p.items.size
            // A page without anything new: the server does not page, or the list became shorter meanwhile.
            if (start >= minOf(count, p.total) || all.size == before) return ItemList(all.values.toList(), if (all.size == before) all.size else p.total)
        }
    }

    // ---- sign-in

    suspend fun publicInfo(): PublicInfo = get(INFO)
    suspend fun login(name: String, pw: String): AuthResult = signedIn(post("Users/AuthenticateByName", buildJsonObject { put("Username", name); put("Pw", pw) }))
    suspend fun quickConnectStart(): QuickConnect = post("QuickConnect/Initiate")
    suspend fun quickConnectState(secret: String): QuickConnect = get("QuickConnect/Connect", "secret" to secret)
    suspend fun quickConnectLogin(secret: String): AuthResult = signedIn(post("Users/AuthenticateWithQuickConnect", buildJsonObject { put("Secret", secret) }))
    private fun signedIn(r: AuthResult) = if (r.token.isEmpty() || r.user.id.isEmpty()) throw IOException("unexpected answer from the server") else r

    /** Lets another device in as this account: `code` is what that device shows. */
    suspend fun quickConnectApprove(code: String): Boolean = post("QuickConnect/Authorize", null, "code" to code)
    suspend fun logout() = send("POST", "Sessions/Logout")

    // ---- browsing

    suspend fun views(): List<Item> = get<ItemList>("UserViews", "userId" to userId).items
    suspend fun resume(): List<Item> = get<ItemList>("UserItems/Resume", "userId" to userId, "mediaTypes" to "Video", "limit" to 20).items
    suspend fun nextUp(): List<Item> = get<ItemList>("Shows/NextUp", "userId" to userId, "limit" to 20, "enableResumable" to false).items
    suspend fun latest(viewId: String): List<Item> = get("Items/Latest", "userId" to userId, "parentId" to viewId, "limit" to 20)
    suspend fun item(id: String): Item = get("Items/$id", "userId" to userId)
    suspend fun similar(id: String): List<Item> = get<ItemList>("Items/$id/Similar", "userId" to userId, "limit" to 12).items
    suspend fun extras(id: String): List<Item> = get("Items/$id/SpecialFeatures", "userId" to userId)
    suspend fun trailers(id: String): List<Item> = get("Items/$id/LocalTrailers", "userId" to userId)
    suspend fun seasons(seriesId: String): List<Item> = get<ItemList>("Shows/$seriesId/Seasons", "userId" to userId).items
    suspend fun episodes(seriesId: String, seasonId: String? = null): List<Item> =
        paged(Int.MAX_VALUE) { start, limit -> get("Shows/$seriesId/Episodes", "userId" to userId, "seasonId" to seasonId, "fields" to "Overview", "startIndex" to start, "limit" to limit) }.items

    /** The files after the first of a film split over several: items of their own, each with its own file. */
    suspend fun parts(id: String): List<Item> = get<ItemList>("Videos/$id/AdditionalParts", "userId" to userId).items

    suspend fun genres(viewId: String): List<String> = get<ItemList>("Genres", "userId" to userId, "parentId" to viewId).items.map { it.name }

    /** The first [count] titles of a library; [have] is the beginning of the same list, which is not asked for again. */
    suspend fun library(viewId: String, types: String, q: LibraryQuery, count: Int, have: List<Item> = emptyList()): ItemList = paged(count, have) { start, limit ->
        get(
            "Items", "userId" to userId, "parentId" to viewId, "recursive" to true, "includeItemTypes" to types,
            "sortBy" to q.sort.key, "sortOrder" to if (q.sort.descending) "Descending" else "Ascending",
            "genres" to q.genre, "filters" to listOfNotNull("IsUnplayed".takeIf { q.unwatched }, "IsFavorite".takeIf { q.favourites }).joinToString(",").ifEmpty { null },
            "startIndex" to start, "limit" to limit,
        )
    }

    suspend fun search(term: String): List<Item> =
        get<ItemList>("Items", "userId" to userId, "recursive" to true, "searchTerm" to term, "includeItemTypes" to "Movie,Series,Episode,BoxSet", "limit" to 60).items

    suspend fun byPerson(personId: String): List<Item> =
        get<ItemList>("Items", "userId" to userId, "recursive" to true, "personIds" to personId, "includeItemTypes" to "Movie,Series", "sortBy" to "PremiereDate", "sortOrder" to "Descending", "limit" to 60).items

    suspend fun children(id: String): List<Item> = paged(Int.MAX_VALUE) { start, limit -> get("Items", "userId" to userId, "parentId" to id, "startIndex" to start, "limit" to limit) }.items

    // ---- the account's own marks and lists

    suspend fun setPlayed(id: String, on: Boolean) = send(if (on) "POST" else "DELETE", "UserPlayedItems/$id", null, "userId" to userId)
    suspend fun setFavourite(id: String, on: Boolean) = send(if (on) "POST" else "DELETE", "UserFavoriteItems/$id", null, "userId" to userId)
    suspend fun playlists(): List<Item> = get<ItemList>("Items", "userId" to userId, "recursive" to true, "includeItemTypes" to "Playlist", "sortBy" to "SortName", "limit" to 200).items
    suspend fun playlistItems(id: String): List<Item> = paged(Int.MAX_VALUE) { start, limit -> get("Playlists/$id/Items", "userId" to userId, "startIndex" to start, "limit" to limit) }.items
    suspend fun createPlaylist(name: String, itemId: String): String =
        post<Created>("Playlists", buildJsonObject { put("Name", name); put("UserId", userId); put("Ids", kotlinx.serialization.json.JsonArray(listOf(kotlinx.serialization.json.JsonPrimitive(itemId)))) }).id
    suspend fun addToPlaylist(id: String, itemId: String) = send("POST", "Playlists/$id/Items", null, "ids" to itemId, "userId" to userId)
    suspend fun removeFromPlaylist(id: String, entryId: String) = send("DELETE", "Playlists/$id/Items", null, "entryIds" to entryId)

    // ---- playback

    suspend fun playbackInfo(id: String, sourceId: String? = null): PlaybackInfo = post("Items/$id/PlaybackInfo", playbackInfoBody(userId, sourceId), "userId" to userId)
    suspend fun segments(id: String): List<Segment> = get<SegmentList>("MediaSegments/$id").items

    /** The file itself; the server answers `Range` requests, so seeking needs nothing else. */
    fun streamUrl(id: String, sourceId: String): HttpUrl = url("Videos/$id/stream", "static" to true, "mediaSourceId" to sourceId)

    /** A `DeliveryUrl` on this server without the key some servers put into its query. */
    fun subtitleUrl(s: Stream): HttpUrl? = s.deliveryUrl?.let { root.newBuilder().addEncodedPathSegments(it.substringBefore('?').trimStart('/')).build() }

    suspend fun reportStart(body: JsonObject) = send("POST", "Sessions/Playing", body)
    suspend fun reportProgress(body: JsonObject) = send("POST", "Sessions/Playing/Progress", body)
    suspend fun reportStopped(body: JsonObject) = send("POST", "Sessions/Playing/Stopped", body)

    // ---- pictures

    fun image(id: String, kind: String, tag: String?, width: Int): String = url("Items/$id/Images/$kind", "tag" to tag, "fillWidth" to width, "quality" to 90).toString()

    // ---- live updates

    /** `onChange` when the library or watched state changed on the server; `onClosed` once when the socket is gone. OkHttp runs no network interceptor for a socket, so the token is added here. */
    fun listen(onChange: () -> Unit, onClosed: () -> Unit, onOpen: () -> Unit = {}): WebSocket =
        http.newBuilder().pingInterval(30, TimeUnit.SECONDS).build().newWebSocket(Request.Builder().url(url("socket", "deviceId" to device.id)).header("Authorization", authorization(device, token)).build(), object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) = onOpen()
            override fun onMessage(webSocket: WebSocket, text: String) {
                when (Regex("\"MessageType\"\\s*:\\s*\"(\\w+)\"").find(text)?.groupValues?.get(1)) {
                    "ForceKeepAlive", "KeepAlive" -> keepAlive(webSocket)
                    "LibraryChanged", "UserDataChanged" -> onChange()
                }
            }
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) = onClosed()
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) {
                webSocket.close(1000, null)
            }
            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) = onClosed()
        })

    companion object {
        private val JSON = "application/json".toMediaType()
        private const val PAGE = 500
        private const val INFO = "System/Info/Public"
        val sharedHttp: OkHttpClient by lazy { OkHttpClient.Builder().connectTimeout(8, TimeUnit.SECONDS).readTimeout(30, TimeUnit.SECONDS).build() }

        private val timer by lazy { java.util.concurrent.Executors.newSingleThreadScheduledExecutor { Thread(it, "socket-keepalive").apply { isDaemon = true } } }

        /** The server drops a client that says nothing for 150 s, and answers each of these with one of its own, which schedules the next. */
        private fun keepAlive(ws: WebSocket) {
            timer.schedule({ ws.send("{\"MessageType\":\"KeepAlive\"}") }, 30, TimeUnit.SECONDS)
        }

        /** The first of [candidates] that answers like a server, with its answer; null when none does, an [SSLException] when one was there whose certificate is not trusted. A server that sends http on to https is used at the https address: the token never follows a redirect. */
        suspend fun probe(input: String, device: Device, http: OkHttpClient = sharedHttp): Pair<Client, PublicInfo>? {
            val quick = http.newBuilder().connectTimeout(4, TimeUnit.SECONDS).readTimeout(6, TimeUnit.SECONDS).build()
            var refused: IOException? = null
            for (u in candidates(input)) {
                val c = Client(u, device, http = quick)
                val (at, info) = try {
                    c.call("GET", c.url(INFO)) { it.request.url.toString() to c.decode<PublicInfo>(it) }
                } catch (e: IOException) {
                    if (untrusted(e)) refused = e
                    continue
                }
                if (info.id.isNotEmpty()) return Client(if (at.endsWith("/$INFO")) at.removeSuffix("/$INFO") else u, device, http = http) to info
            }
            refused?.let { throw SSLException("the certificate is not trusted", it) }
            return null
        }
    }
}

enum class Sort(val label: String, val key: String, val descending: Boolean) {
    Name("Name", "SortName", false),
    Added("Recently added", "DateCreated", true),
    Released("Release date", "PremiereDate", true),
    Rating("Rating", "CommunityRating", true),
    Runtime("Length", "Runtime", false),
}

data class LibraryQuery(val sort: Sort = Sort.Name, val genre: String? = null, val unwatched: Boolean = false, val favourites: Boolean = false)
