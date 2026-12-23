// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import android.app.Application
import android.os.Build
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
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
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.WebSocket

/** The process: what outlives a screen (the last playback report) runs in [scope]. */
class NocturneApp : Application(), SingletonImageLoader.Factory {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default + CoroutineExceptionHandler { _, _ -> })

    /** The signed-in account's HTTP client, so that pictures carry its token. */
    @Volatile
    var http: OkHttpClient = Client.sharedHttp

    override fun newImageLoader(context: PlatformContext): ImageLoader =
        ImageLoader.Builder(context).components { add(OkHttpNetworkFetcherFactory(callFactory = { okhttp3.Call.Factory { http.newCall(it) } })) }
            .crossfade(Tokens.MOTION_BASE).build()
}

sealed interface Screen {
    data object Home : Screen
    data object Search : Screen
    data object Libraries : Screen
    data object SettingsPage : Screen
    data object AddServer : Screen
    data class Library(val view: Item) : Screen
    data class Listing(val item: Item) : Screen
    data class Cast(val id: String, val name: String) : Screen
    data class Detail(val id: String) : Screen
    data class Player(val item: Item, val sourceId: String? = null, val fromStart: Boolean = false) : Screen
}

val TABS = listOf(Screen.Home, Screen.Search, Screen.Libraries, Screen.SettingsPage)

/** What a screen got for its request: the cached answer at once, then the fresh one. */
class Load<T>(val data: T?, val error: String?)

class Model(app: Application) : AndroidViewModel(app) {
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

    /** Goes up when something on the server changed; every visible screen loads again. */
    var revision by mutableIntStateOf(0)
        private set
    internal val cache = HashMap<String, Any>()
    private var socket: WebSocket? = null
    private var pendingRefresh = false

    val device get() = Device(saved?.device ?: "", Build.MODEL ?: "Android", BuildConfig.VERSION_NAME)
    val settings get() = saved?.settings ?: Settings()

    init {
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
        socket?.cancel()
        cache.clear()
        client = if (a != null && tok != null) Client(a.base, device, tok, a.userId) else null
        nocturne.http = client?.http ?: Client.sharedHttp
        if (client != null || old != null) stack.run { clear(); add(Screen.Home) }
        client?.let(::listen)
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
                message = explain(e)
            }
            refresh()
        }
    }

    /** Reports go on after the player's screen is gone. */
    fun background(block: suspend (Client) -> Unit) {
        val c = client ?: return
        nocturne.scope.launch { block(c) }
    }

    /** The last report of a playback, then the screens again: the server now knows the new position. */
    fun stopped(body: kotlinx.serialization.json.JsonObject) {
        val c = client ?: return
        nocturne.scope.launch {
            runCatching { c.reportStopped(body) }
            withContext(Dispatchers.Main) { refresh() }
        }
    }

    /** A refused token: this account signs in again, the others stay. */
    fun expired(c: Client) {
        if (c !== client) return
        message = "Signed out by the server"
        viewModelScope.launch {
            update { s -> s.copy(accounts = s.accounts.filter { it.key != s.active }, active = "") }
            activate(saved!!)
        }
    }

    private fun listen(c: Client) {
        socket = c.listen(onChange = {
            viewModelScope.launch {
                if (pendingRefresh || c !== client) return@launch
                pendingRefresh = true
                delay(2_000)
                pendingRefresh = false
                if (stack.lastOrNull() !is Screen.Player) refresh()
            }
        }, onClosed = {
            viewModelScope.launch {
                delay(30_000)
                if (c === client) listen(c)
            }
        })
    }

    override fun onCleared() {
        socket?.cancel()
    }
}

fun explain(e: Throwable): String = when {
    e is HttpError && e.code == 401 -> "Wrong name or password"
    e is HttpError && e.code == 403 -> "Not allowed"
    e is HttpError && e.code == 404 -> "No longer on the server"
    e is HttpError && e.code == 429 -> "Too many attempts, wait a moment"
    e is HttpError -> "Server error ${e.code}"
    else -> "Server not reachable"
}

@Composable
fun <T : Any> load(vm: Model, key: String, block: suspend (Client) -> T): Load<T> {
    val c = vm.client
    @Suppress("UNCHECKED_CAST")
    var state by remember(c, key) { mutableStateOf(Load(vm.cache[key] as T?, null)) }
    LaunchedEffect(c, key, vm.revision) {
        if (c == null) return@LaunchedEffect
        state = try {
            val v = block(c)
            vm.cache[key] = v
            Load(v, null)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (e is HttpError && e.code == 401) vm.expired(c)
            Load(state.data, explain(e))
        }
    }
    return state
}
