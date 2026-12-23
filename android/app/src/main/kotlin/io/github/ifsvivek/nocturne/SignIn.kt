// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import android.view.KeyEvent
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.nativeKeyCode
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.github.ifsvivek.nocturne.core.Client
import io.github.ifsvivek.nocturne.core.Found
import io.github.ifsvivek.nocturne.core.HttpError
import io.github.ifsvivek.nocturne.core.PublicInfo
import io.github.ifsvivek.nocturne.core.QuickConnect
import io.github.ifsvivek.nocturne.core.discover
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.IOException

/** Adding a server: its address first, then an account on it. */
@Composable
fun SignIn(vm: Model, first: Boolean) {
    var server by remember { mutableStateOf<Pair<Client, PublicInfo>?>(null) }
    // Kept here, so that Back from the account form finds the address as it was typed.
    val address = rememberSaveable { mutableStateOf(if (first) vm.lost else "") }
    BackHandler(server != null) { server = null }
    Box(Modifier.fillMaxSize().safeDrawingPadding().imePadding(), Alignment.Center) {
        Column(
            Modifier.widthIn(max = 460.dp).fillMaxWidth().verticalScroll(rememberScrollState()).padding(24.dp),
            Arrangement.spacedBy(16.dp), if (first) Alignment.CenterHorizontally else Alignment.Start,
        ) {
            if (first) {
                Mark(64.dp)
                Text("NOCTURNE", color = LocalLook.current.text, style = Type.hero)
            }
            val s = server
            if (s == null) Address(vm, first, address) { server = it } else Credentials(vm, s.first, s.second)
        }
    }
}

@Composable
private fun Address(vm: Model, first: Boolean, typed: MutableState<String>, found: (Pair<Client, PublicInfo>) -> Unit) {
    val scope = rememberCoroutineScope()
    var text by typed
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var near by remember { mutableStateOf(emptyList<Found>()) }
    LaunchedEffect(Unit) { near = withContext(Dispatchers.IO) { discover() } }
    fun go(address: String) {
        if (busy || address.isBlank()) return
        busy = true
        error = null
        scope.launch {
            try {
                Client.probe(address, vm.device)?.let(found) ?: run { error = "No server found" }
            } catch (e: IOException) {
                error = explain(e)
            }
            busy = false
        }
    }
    // Signed out of one server, the others are still there.
    if (first) for (a in vm.saved?.accounts.orEmpty()) Btn("Use ${a.userName} on ${a.base.substringAfter("://")}", modifier = Modifier.fillMaxWidth()) { vm.use(a) }
    for (f in near) Btn(f.address.substringAfter("://"), Icons.Library, Modifier.fillMaxWidth().then(if (f === near[0]) Modifier.startFocus() else Modifier)) { go(f.address) }
    Field(text, { text = it }, "Server address", "192.168.1.10", Modifier.testTag("address"), KeyboardType.Uri, ImeAction.Go) { go(text) }
    error?.let { Line(it, color = LocalLook.current.danger) }
    Btn(if (busy) "Connecting…" else "Connect", primary = true, modifier = Modifier.testTag("connect").startFocus()) { go(text) }
}

@Composable
private fun Credentials(vm: Model, c: Client, info: PublicInfo) {
    val look = LocalLook.current
    val scope = rememberCoroutineScope()
    var name by rememberSaveable { mutableStateOf("") }
    var pass by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var code by remember { mutableStateOf<QuickConnect?>(null) }
    var round by remember { mutableIntStateOf(0) }

    LaunchedEffect(c, round) {
        // A code lives for some minutes; an expired one (404) is replaced by a new one.
        while (true) {
            try {
                // The server keeps three open codes at most, for everybody: this form opened again shows the one it has, and when there is none to be had the last one goes on counting.
                val had = vm.quick?.takeIf { it.first == c.base }?.second
                val q = if (had != null && round == 0) had else try {
                    c.quickConnectStart()
                } catch (e: HttpError) {
                    had?.takeIf { e.code == 429 } ?: throw e
                }
                vm.quick = c.base to q
                code = q
                while (true) {
                    delay(2_500)
                    val now = c.quickConnectState(q.secret)
                    if (now.approved) {
                        vm.quick = null
                        vm.signedIn(c, info, c.quickConnectLogin(q.secret))
                        return@LaunchedEffect
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                code = null
                if (e is HttpError && e.code == 404) vm.quick = null
                // Switched off on this server; anything else passes.
                if (e is HttpError && e.code in 400..403) return@LaunchedEffect
                delay((e as? HttpError)?.retryAfter?.let { it * 1_000L } ?: 3_000)
            }
        }
    }
    fun go() {
        if (busy || name.isBlank()) return
        busy = true
        error = null
        scope.launch {
            try {
                vm.signedIn(c, info, c.login(name.trim(), pass))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = explain(e)
            }
            busy = false
        }
    }
    code?.let {
        Line("Quick Connect code", align = TextAlign.Center)
        Text(it.code, Modifier.testTag("code"), look.accentText, style = Type.hero.copy(letterSpacing = 0.12.em, fontSize = 40.sp))
    }
    Field(name, { name = it }, "User name", "", Modifier.testTag("user").semantics { contentType = ContentType.Username }, KeyboardType.Text, ImeAction.Next)
    Field(pass, { pass = it }, "Password", "", Modifier.testTag("pass").semantics { contentType = ContentType.Password }, KeyboardType.Password, ImeAction.Go) { go() }
    error?.let { Line(it, color = look.danger) }
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Btn(if (busy) "Signing in…" else "Sign in", primary = true, modifier = Modifier.testTag("signin")) { go() }
    }
    if (LocalTv.current) {
        // Something has to hold the focus, and it must not be a text field: that would open the keyboard over the code.
        Btn("New code", modifier = Modifier.startFocus()) { round++ }
    }
}

@Composable
fun Field(value: String, set: (String) -> Unit, label: String, hint: String, modifier: Modifier = Modifier, type: KeyboardType = KeyboardType.Text, action: ImeAction = ImeAction.Done, go: (() -> Unit)? = null) {
    val focus = LocalFocusManager.current
    // Compose lets only a built-in D-pad leave a text field; keys sent by a phone used as a remote would be stuck in it. The caret has its own keys on the keyboard, which takes all of these while it is open.
    val leave = if (!LocalTv.current) Modifier else Modifier.onPreviewKeyEvent { e ->
        val to = when (e.key.nativeKeyCode) {
            KeyEvent.KEYCODE_DPAD_DOWN -> FocusDirection.Down
            KeyEvent.KEYCODE_DPAD_UP -> FocusDirection.Up
            KeyEvent.KEYCODE_DPAD_LEFT -> FocusDirection.Left
            else -> null
        }
        to != null && e.type == KeyEventType.KeyDown && focus.moveFocus(to)
    }
    OutlinedTextField(
        value, set, modifier.then(leave).fillMaxWidth(), label = { Text(label) }, placeholder = { Text(hint) }, singleLine = true, shape = ControlShape, textStyle = Type.body,
        visualTransformation = if (type == KeyboardType.Password) PasswordVisualTransformation() else VisualTransformation.None,
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = type, imeAction = action),
        keyboardActions = KeyboardActions(onGo = { go?.invoke() }, onSearch = { go?.invoke() }, onDone = { go?.invoke() }),
    )
}
