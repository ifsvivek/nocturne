// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import java.util.Locale

/** Code to choose from: the languages the player can prefer, named in the system's language. */
private val LANGUAGES = listOf("en", "de", "fr", "es", "it", "pt", "nl", "sv", "da", "nb", "fi", "pl", "cs", "hu", "ro", "el", "tr", "ru", "uk", "ar", "he", "hi", "ta", "te", "bn", "th", "vi", "id", "zh", "ja", "ko")
const val SUBTITLES_OFF = "off"

fun languageName(code: String) = when (code) {
    "" -> "As the file says"
    SUBTITLES_OFF -> "Off"
    else -> Locale.forLanguageTag(code).displayLanguage.replaceFirstChar(Char::uppercase)
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Section(title: String, note: String? = null, content: @Composable () -> Unit) {
    Column {
        RailTitle(title)
        Column(Modifier.padding(horizontal = pagePad, vertical = 12.dp).widthIn(max = 720.dp), Arrangement.spacedBy(12.dp)) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { content() }
            note?.let { Line(it, Type.caption) }
        }
    }
}

@Composable
fun SettingsScreen(vm: Model) {
    val s = vm.settings
    val look = LocalLook.current
    var pick by remember { mutableStateOf<String?>(null) }
    var code by remember { mutableStateOf("") }
    LazyColumn(Modifier.fillMaxSize().testTag("settings"), contentPadding = LocalPagePadding.current, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item { PageHead(vm, "Settings") }
        item {
            Section("Mode") { for ((id, label) in listOf("system" to "System", "dark" to "Dark", "light" to "Light")) Chip(label, s.mode == id, Modifier.testTag("mode-$id")) { vm.set { it.copy(mode = id) } } }
        }
        item {
            Section("Accent") {
                for (a in Tokens.accents) {
                    val c = if (look.isDark) a.dark else a.light
                    val on = s.accent == a.id
                    Tap({ vm.set { it.copy(accent = a.id) } }, Modifier.border(2.dp, if (on) look.text else Color.Transparent, CircleShape).semantics { contentDescription = a.label; stateDescription = if (on) "Selected" else "Not selected" }, CircleShape) {
                        Box(Modifier.size(48.dp).padding(6.dp).background(Color(c.accent), CircleShape), Alignment.Center) { if (on) Icon(Icons.Check, null, Modifier.size(20.dp), tint = Color(c.on)) }
                    }
                }
            }
        }
        item { Section("Glass", if (android.os.Build.VERSION.SDK_INT < 31) "Android before version 12 shows solid surfaces." else null) { Chip(if (s.glass) "On" else "Off", s.glass) { vm.set { it.copy(glass = !it.glass) } } } }
        item {
            Section("Playback", "Languages apply when a file has them.") {
                Chip("Audio: ${languageName(s.audio)}", s.audio.isNotEmpty()) { pick = "audio" }
                Chip("Subtitles: ${languageName(s.subtitles)}", s.subtitles.isNotEmpty()) { pick = "subtitles" }
                Chip("Play the next episode by itself", s.autoNext) { vm.set { it.copy(autoNext = !it.autoNext) } }
            }
        }
        item { RailTitle("Servers") }
        items(vm.saved?.accounts.orEmpty(), key = { it.key }) { a ->
            val on = a.key == vm.saved?.active
            Column(Modifier.padding(horizontal = pagePad).widthIn(max = 720.dp), Arrangement.spacedBy(8.dp)) {
                Text(a.serverName, color = look.text, style = Type.bodyStrong)
                Line("${a.userName}  ·  ${a.base.substringAfter("://")}${if (on) "  ·  in use" else ""}", Type.caption)
                androidx.compose.foundation.layout.Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (!on) Btn("Use") { vm.use(a) }
                    Btn("Sign out") { vm.signOut(a) }
                }
            }
        }
        item { Box(Modifier.padding(horizontal = pagePad)) { Btn("Add a server", Icons.Add) { vm.open(Screen.AddServer) } } }
        item {
            Section("Sign in another device", "Enter the code that a television or another app shows. It signs in as ${vm.saved?.account?.userName ?: "you"}.") {
                Field(code, { code = it.filter(Char::isLetterOrDigit).take(12) }, "Quick Connect code", "", Modifier.widthIn(max = 260.dp), KeyboardType.Number)
                Btn("Approve") {
                    val c = code
                    if (c.isNotBlank()) vm.act { vm.message = if (it.quickConnectApprove(c)) "The device is signed in." else "This code is not known. Check it and try again." }
                    code = ""
                }
            }
        }
        item { Line("NOCTURNE for Android ${BuildConfig.VERSION_NAME}. Free software, GPL-3.0-or-later. Plays files directly, collects nothing. Typeface: Inter (SIL OFL 1.1).", Type.caption, modifier = Modifier.padding(horizontal = pagePad, vertical = 16.dp)) }
    }
    when (pick) {
        "audio" -> Pick("Preferred audio", listOf("") + LANGUAGES, s.audio, ::languageName, { pick = null }) { l -> vm.set { it.copy(audio = l) } }
        "subtitles" -> Pick("Preferred subtitles", listOf("", SUBTITLES_OFF) + LANGUAGES, s.subtitles, ::languageName, { pick = null }) { l -> vm.set { it.copy(subtitles = l) } }
    }
}
