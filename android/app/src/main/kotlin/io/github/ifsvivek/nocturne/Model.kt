// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.os.Bundle
import android.os.StrictMode
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.viewModelScope
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import coil3.request.crossfade
import io.github.ifsvivek.nocturne.core.AuthResult
import io.github.ifsvivek.nocturne.core.Client
import io.github.ifsvivek.nocturne.core.Device
import io.github.ifsvivek.nocturne.core.HttpError
import io.github.ifsvivek.nocturne.core.Item
import io.github.ifsvivek.nocturne.core.PublicInfo
import io.github.ifsvivek.nocturne.core.QuickConnect
import io.github.ifsvivek.nocturne.core.lenientJson
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import okhttp3.OkHttpClient
import okhttp3.WebSocket
import java.io.IOException
import javax.net.ssl.SSLException

/** The process: what outlives a screen (the last playback report) runs in [scope]. */
class NocturneApp : Application(), SingletonImageLoader.Factory {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default + CoroutineExceptionHandler { _, _ -> })

    /** Playback reports go out one after the other: a pause that overtakes the stop would tell the server that the film still runs. */
    val reports = Channel<suspend () -> Unit>(Channel.UNLIMITED).also { q -> scope.launch { for (r in q) runCatching { r() } } }

    override fun onCreate() {
        super.onCreate()
        watchNetwork()
        // Debug builds write what blocks the main thread or leaks to the log (scripts/android-qa.sh reads it); the release has none of this.
        if (BuildConfig.DEBUG) {
            StrictMode.setThreadPolicy(StrictMode.ThreadPolicy.Builder().detectAll().penaltyLog().build())
            StrictMode.setVmPolicy(StrictMode.VmPolicy.Builder().detectActivityLeaks().detectLeakedClosableObjects().detectLeakedRegistrationObjects().detectFileUriExposure().penaltyLog().build())
        }
    }

    /** Told on the main thread when there is a network again. */
    var onNetwork: () -> Unit = {}

    /** A connection of the network that was lost looks open and would only fail when its time is out, half a minute later. */
    private fun watchNetwork() = getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            Client.sharedHttp.connectionPool.evictAll()
            scope.launch(Dispatchers.Main) { onNetwork() }
        }

        override fun onLost(network: Network) = Client.sharedHttp.connectionPool.evictAll()
    })

    /** The signed-in account's HTTP client, so that pictures carry its token. */
    @Volatile
    var http: OkHttpClient = Client.sharedHttp

    override fun newImageLoader(context: PlatformContext): ImageLoader =
        ImageLoader.Builder(context).components { add(OkHttpNetworkFetcherFactory(callFactory = { okhttp3.Call.Factory { http.newCall(it) } })) }
            .crossfade(Tokens.MOTION_BASE).build()
}

@Serializable
sealed interface Screen {
    @Serializable data object Home : Screen
    @Serializable data object Search : Screen
    @Serializable data object Libraries : Screen
    @Serializable data object SettingsPage : Screen
    @Serializable data object AddServer : Screen
    @Serializable data class Library(val view: Item) : Screen
    @Serializable data class Listing(val item: Item) : Screen
    @Serializable data class Cast(val id: String, val name: String) : Screen
    @Serializable data class Detail(val id: String) : Screen

    /** [rest]: the files that follow of a film split over several; null while it is not known whether there are any. */
    @Serializable data class Player(val item: Item, val sourceId: String? = null, val fromStart: Boolean = false, val rest: List<Item>? = null) : Screen
}

/** What the system keeps for the app while its process is gone: whose pages, and which. */
@Serializable
private class Pages(val account: String, val stack: List<Screen>)

val TABS = listOf(Screen.Home, Screen.Search, Screen.Libraries, Screen.SettingsPage)

/** What a screen got for its request: the cached answer at once, then the fresh one. */
class Load<T>(val data: T?, val error: String?)

class Model(app: Application, private val kept: SavedStateHandle) : AndroidViewModel(app) {
    private val nocturne = app as NocturneApp
    private val store = Store(app)

    var saved by mutableStateOf<Saved?>(null)
        private set
    var client by mutableStateOf<Client?>(null)
        private set
    val stack = mutableStateListOf<Screen>(Screen.Home)
    /** A picture reaches under the status bar right now. */
    var underBar by mutableStateOf(false)
    var message by mutableStateOf<String?>(null)

    /** The server did not answer although there is something older to show. */
    var offline by mutableStateOf(false)
    /** The address of the account the server signed out, offered for the next sign-in. */
    var lost = ""
        private set
    /** The open Quick Connect code of a server, by its address. */
    var quick: Pair<String, QuickConnect>? = null
    /** The app is on screen. */
    var shown = false
        private set

    /** Goes up when something on the server changed; every visible screen loads again. */
    var revision by mutableIntStateOf(0)
        private set
    internal val cache = HashMap<String, Any>()
    private var socket: WebSocket? = null
    private var line = 0
    private var pendingRefresh = false

    val device get() = Device(saved?.device ?: "", Build.MODEL ?: "Android", BuildConfig.VERSION_NAME)
    val settings get() = saved?.settings ?: Settings()

    /** A page without an answer, or with an old one, is waiting for the network. */
    internal var waiting = false
    private var restored = kept.get<Bundle>(PAGES)?.getString(PAGES)

    init {
        nocturne.onNetwork = { if (waiting && shown) refresh() }
        kept.setSavedStateProvider(PAGES) {
            // The player needs little of its item, and the state has to stay small.
            fun Item.small() = copy(people = emptyList(), chapters = emptyList(), sources = emptyList(), overview = null)
            val all = stack.map { if (it is Screen.Player) it.copy(item = it.item.small(), rest = it.rest?.map(Item::small)) else it }
            Bundle().apply { if (client != null) putString(PAGES, lenientJson.encodeToString(Pages(saved?.active.orEmpty(), all))) }
        }
        viewModelScope.launch {
            val s = store.load()
            saved = s
            activate(s)
        }
    }

    private suspend fun activate(s: Saved) {
        val a = s.account
        val old = client
        val tok = a?.let { withContext(Dispatchers.Default) { Vault.open(it.sealed) } }
        if (a != null && tok == null) {
            // The key is gone (a restored phone, a cleared keystore): this account has to sign in again.
            lost = a.base
            message = "Sign in again"
            update { x -> x.copy(accounts = x.accounts.filter { it.key != a.key }, active = "") }
        }
        hangUp()
        offline = false
        cache.clear()
        client = if (a != null && tok != null) Client(a.base, device, tok, a.userId) else null
        nocturne.http = client?.http ?: Client.sharedHttp
        if (client != null || old != null) {
            val before = restored?.let { runCatching { lenientJson.decodeFromString<Pages>(it) }.getOrNull() }?.takeIf { old == null && it.account == s.active && it.stack.firstOrNull() == Screen.Home }
            restored = null
            stack.run { clear(); addAll(before?.stack ?: listOf(Screen.Home)) }
        }
        if (shown) client?.let(::listen)
    }

    private suspend fun update(f: (Saved) -> Saved) {
        val s = f(saved ?: return)
        saved = s
        store.save(s)
    }

    fun set(f: (Settings) -> Settings) {
        viewModelScope.launch { update { it.copy(settings = f(it.settings)) } }
    }

    suspend fun signedIn(c: Client, info: PublicInfo, r: AuthResult) {
        val sealed = withContext(Dispatchers.Default) { Vault.seal(r.token) }
        val a = Account(c.base, info.id, info.name.ifBlank { c.base }, r.user.id, r.user.name, sealed)
        update { s -> s.copy(accounts = s.accounts.filter { it.key != a.key } + a, active = a.key) }
        activate(saved!!)
    }

    fun use(a: Account) {
        viewModelScope.launch {
            update { it.copy(active = a.key) }
            activate(saved!!)
        }
    }

    fun signOut(a: Account) {
        viewModelScope.launch {
            val tok = withContext(Dispatchers.Default) { Vault.open(a.sealed) }
            // The server may be off: the account goes from this device either way.
            nocturne.scope.launch { Client(a.base, device, tok, a.userId).logout() }
            val wasActive = saved?.active == a.key
            update { s -> s.copy(accounts = s.accounts.filter { it.key != a.key }).let { if (wasActive) it.copy(active = it.accounts.firstOrNull()?.key ?: "") else it } }
            if (wasActive) activate(saved!!)
        }
    }

    // ---- navigation

    fun open(s: Screen) {
        if (s in TABS) stack.clear().also { if (s != Screen.Home) stack.add(Screen.Home) }
        stack.add(s)
    }

    fun open(i: Item) = open(
        when (i.type) {
            "Playlist", "BoxSet" -> Screen.Listing(i)
            "CollectionFolder", "UserView" -> Screen.Library(i)
            else -> Screen.Detail(i.id)
        },
    )

    fun back() {
        if (stack.size > 1) stack.removeAt(stack.lastIndex)
    }

    /** The next episode takes the place of the one that ended. */
    fun replace(s: Screen) {
        stack[stack.lastIndex] = s
    }

    // ---- work

    fun refresh() {
        revision++
    }

    /** Runs a change on the server, then loads the screens again. */
    fun act(done: String? = null, block: suspend (Client) -> Unit) {
        val c = client ?: return
        viewModelScope.launch {
            try {
                block(c)
                done?.let { message = it }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (e is HttpError && e.code == 401) expired(c) else message = explain(e)
            }
            refresh()
        }
    }

    /** Reports go on after the player's screen is gone. */
    fun background(block: suspend (Client) -> Unit) {
        val c = client ?: return
        nocturne.reports.trySend { block(c) }
    }

    /** The last report of a playback, then the screens again: the server now knows the new position. */
    fun stopped(body: kotlinx.serialization.json.JsonObject) {
        val c = client ?: return
        nocturne.reports.trySend {
            // The place in the film is worth a few more tries when the connection is what ended the playback.
            for (i in 1..4) {
                try {
                    c.reportStopped(body)
                    break
                } catch (e: IOException) {
                    if (e is HttpError) break
                    delay(4_000)
                }
            }
            withContext(Dispatchers.Main) { refresh() }
        }
    }

    /** A refused token: this account signs in again, the others stay. */
    fun expired(c: Client) {
        if (c !== client || saved?.active.isNullOrEmpty()) return
        message = "Signed out by the server"
        lost = c.base
        viewModelScope.launch {
            update { s -> s.copy(accounts = s.accounts.filter { it.key != s.active }, active = "") }
            activate(saved!!)
        }
    }

    /** Off the screen the app is silent: no live connection and no idle ones. Back on it, what may have changed is loaded again. */
    fun visible(on: Boolean) {
        if (on == shown) return
        shown = on
        if (on) {
            client?.let { listen(it); refresh() }
        } else {
            hangUp()
            Client.sharedHttp.connectionPool.evictAll()
        }
    }

    private fun hangUp() {
        line++
        socket?.cancel()
        socket = null
    }

    private fun listen(c: Client, again: Boolean = false) {
        val mine = ++line
        socket = c.listen(onOpen = {
            // Changes made while there was no connection were never announced.
            if (again) viewModelScope.launch { if (mine == line) refresh() }
        }, onChange = {
            viewModelScope.launch {
                if (pendingRefresh || mine != line) return@launch
                pendingRefresh = true
                delay(2_000)
                pendingRefresh = false
                if (stack.lastOrNull() !is Screen.Player) refresh()
            }
        }, onClosed = {
            viewModelScope.launch {
                delay(30_000)
                if (mine == line) listen(c, again = true)
            }
        })
    }

    override fun onCleared() {
        nocturne.onNetwork = {}
        hangUp()
    }
}

private const val PAGES = "pages"

fun explain(e: Throwable): String = when {
    e is HttpError && e.code == 401 -> "Wrong name or password"
    e is HttpError && e.code == 403 -> "Not allowed"
    e is HttpError && e.code == 404 -> "No longer on the server"
    e is HttpError && e.code == 429 -> "Too many attempts, " + (e.retryAfter?.let { "try again in $it s" } ?: "wait a moment")
    e is HttpError -> "Server error ${e.code}"
    e is SSLException -> "The certificate of the server is not trusted"
    else -> "Server not reachable"
}

/** [more]: loads again when it changes, and keeps showing what is there until then. */
@Composable
fun <T : Any> load(vm: Model, key: String, more: Any? = null, block: suspend (Client) -> T): Load<T> {
    val c = vm.client
    @Suppress("UNCHECKED_CAST")
    var state by remember(c, key) { mutableStateOf(Load(vm.cache[key] as T?, null)) }
    LaunchedEffect(c, key, vm.revision, more) {
        if (c == null) return@LaunchedEffect
        state = try {
            val v = block(c)
            vm.cache[key] = v
            vm.offline = false
            vm.waiting = false
            Load(v, null)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (e is HttpError && e.code == 401) vm.expired(c)
            else if (e !is HttpError) {
                vm.waiting = true
                if (state.data != null) vm.offline = true
            }
            Load(state.data, explain(e))
        }
    }
    return state
}
