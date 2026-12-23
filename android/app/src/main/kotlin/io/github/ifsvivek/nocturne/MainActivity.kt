// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import android.app.UiModeManager
import android.content.res.Configuration
import android.graphics.RenderEffect
import android.graphics.Shader
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.core.graphics.drawable.toDrawable
import androidx.core.view.WindowCompat
import kotlinx.coroutines.delay

class MainActivity : ComponentActivity() {
    private val vm: Model by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val tv = getSystemService(UiModeManager::class.java).currentModeType == Configuration.UI_MODE_TYPE_TELEVISION
        setContent {
            NocturneTheme(vm.settings, tv) {
                val look = LocalLook.current
                LaunchedEffect(look.isDark, vm.underBar) {
                    window.setBackgroundDrawable(look.frame.toArgb().toDrawable())
                    WindowCompat.getInsetsController(window, window.decorView).run {
                        isAppearanceLightStatusBars = !look.isDark && !vm.underBar
                        isAppearanceLightNavigationBars = !look.isDark
                    }
                }
                Box(Modifier.fillMaxSize().background(look.frame).semantics { testTagsAsResourceId = true }) {
                    when {
                        vm.saved == null -> {}
                        vm.client == null -> SignIn(vm, first = true)
                        else -> Shell(vm)
                    }
                    Column(Modifier.align(Alignment.BottomCenter).windowInsetsPadding(WindowInsets.navigationBars).padding(bottom = 84.dp, start = 20.dp, end = 20.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
                        Toast(vm)
                        if (vm.offline && vm.client != null && vm.stack.lastOrNull() !is Screen.Player) Offline(vm)
                    }
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        vm.visible(true)
    }

    override fun onStop() {
        super.onStop()
        if (!isChangingConfigurations) vm.visible(false)
    }
}

private val Screen.tab: Pair<ImageVector, String>
    get() = when (this) {
        Screen.Home -> Icons.Home to "Home"
        Screen.Search -> Icons.Search to "Search"
        Screen.Libraries -> Icons.Library to "Libraries"
        else -> Icons.Tune to "Settings"
    }

/** Room that a scrolling screen leaves at its top and bottom for the system bars and the navigation. */
val LocalPagePadding = compositionLocalOf { PaddingValues() }

@Composable
private fun Shell(vm: Model) {
    val screen = vm.stack.last()
    BackHandler(vm.stack.size > 1) { vm.back() }
    if (screen is Screen.Player) return PlayerScreen(vm, screen)
    val tv = LocalTv.current
    val holder = rememberSaveableStateHolder()
    val pages = @Composable {
        holder.SaveableStateProvider("${vm.stack.lastIndex}/${screen.hashCode()}") { Page(vm, screen) }
    }
    if (tv) {
        val focus = remember { FocusRequester() }
        // A new page takes the focus as soon as it has something to focus; a page returned to restores the card it was left on.
        LaunchedEffect(screen, vm.stack.size) {
            for (i in 0 until 100) {
                if (runCatching { focus.requestFocus() }.getOrDefault(false)) break
                delay(100)
            }
        }
        Row(Modifier.fillMaxSize()) {
            Rail(vm)
            CompositionLocalProvider(LocalPagePadding provides PaddingValues(top = 28.dp, bottom = 28.dp)) {
                Box(Modifier.weight(1f).fillMaxHeight().focusRequester(focus).focusRestorer().focusGroup()) { pages() }
            }
        }
        return
    }
    val layer = rememberGraphicsLayer()
    val density = LocalDensity.current
    val bars = with(density) { WindowInsets.navigationBars.getBottom(this).toDp() }
    val top = with(density) { WindowInsets.statusBars.getTop(this).toDp() }
    val look = LocalLook.current
    Box(Modifier.fillMaxSize()) {
        CompositionLocalProvider(LocalPagePadding provides PaddingValues(top = top, bottom = bars + NAV_HEIGHT.dp + 16.dp)) {
            Box(
                Modifier.fillMaxSize().drawWithContent {
                    if (look.glass) {
                        layer.record { this@drawWithContent.drawContent() }
                        drawLayer(layer)
                    } else {
                        drawContent()
                    }
                }.background(look.frame),
            ) { pages() }
        }
        // What scrolls under the clock fades out, except a picture, which is meant to be there.
        if (!vm.underBar) Box(Modifier.fillMaxWidth().height(top + 8.dp).background(Brush.verticalGradient(0.6f to look.frame, 1f to look.frame.copy(alpha = 0f))))
        Row(
            Modifier.align(Alignment.BottomCenter).fillMaxWidth().glass(layer).drawBehind { drawLine(look.glassEdge, Offset.Zero, Offset(size.width, 0f), 1.dp.toPx()) }
                .navigationBarsPadding().height(NAV_HEIGHT.dp),
            Arrangement.SpaceEvenly, Alignment.CenterVertically,
        ) {
            for (t in TABS) {
                val on = vm.stack.last { it in TABS } == t
                val (icon, label) = t.tab
                Tap({ vm.open(t) }, Modifier.weight(1f).fillMaxHeight().semantics { role = Role.Tab; selected = on }, contentColor = if (on) look.accentText else look.text2) {
                    Icon(icon, label, Modifier.align(Alignment.Center).size(26.dp))
                }
            }
        }
    }
}

private const val NAV_HEIGHT = 56

/** The glass surface: the token fill over what is behind it, blurred. Solid where [Look.glass] is off. */
@Composable
fun Modifier.glass(behind: GraphicsLayer): Modifier {
    val look = LocalLook.current
    if (!look.glass || Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return background(look.glassFill)
    val blurred = rememberGraphicsLayer()
    var at by remember { mutableStateOf(Offset.Zero) }
    return onGloballyPositioned { at = it.positionInRoot() }.drawBehind {
        val r = Tokens.GLASS_BLUR.dp.toPx()
        blurred.renderEffect = RenderEffect.createBlurEffect(r, r, Shader.TileMode.CLAMP).asComposeRenderEffect()
        blurred.record(size = IntSize(size.width.toInt(), size.height.toInt())) { translate(-at.x, -at.y) { drawLayer(behind) } }
        clipRect { drawLayer(blurred) }
        drawRect(look.glassFill)
    }
}

@Composable
private fun Rail(vm: Model) {
    val look = LocalLook.current
    val here = remember { FocusRequester() }
    Column(
        // Coming from the page, the focus goes to the open tab, not to whichever icon is level with it.
        Modifier.fillMaxHeight().padding(start = 36.dp, end = 8.dp, top = 28.dp, bottom = 28.dp).focusProperties { onEnter = { here.requestFocus() } }.focusGroup(), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally,
    ) {
        Mark(36.dp)
        Gap(12)
        for (t in TABS) {
            val (icon, label) = t.tab
            val on = vm.stack.last { it in TABS } == t
            IconBtn(icon, label, Modifier.testTag("rail-$label").then(if (on) Modifier.focusRequester(here) else Modifier).background(if (on) look.selected else androidx.compose.ui.graphics.Color.Transparent, androidx.compose.foundation.shape.CircleShape), on) { vm.open(t) }
        }
    }
}

@Composable
private fun Page(vm: Model, s: Screen) = when (s) {
    Screen.Home -> HomeScreen(vm)
    Screen.Search -> SearchScreen(vm)
    Screen.Libraries -> LibrariesScreen(vm)
    Screen.SettingsPage -> SettingsScreen(vm)
    Screen.AddServer -> SignIn(vm, first = false)
    is Screen.Library -> LibraryScreen(vm, s.view)
    is Screen.Listing -> ListingScreen(vm, s.item)
    is Screen.Cast -> CastScreen(vm, s)
    is Screen.Detail -> DetailScreen(vm, s.id)
    is Screen.Player -> {}
}

@Composable
private fun Toast(vm: Model) {
    val text = vm.message ?: return
    val look = LocalLook.current
    LaunchedEffect(text) {
        delay(4_000)
        if (vm.message == text) vm.message = null
    }
    Box(Modifier.background(look.raised, PanelShape).padding(16.dp, 12.dp)) {
        Text(text, color = look.text, style = Type.body, modifier = Modifier.semantics { liveRegion = androidx.compose.ui.semantics.LiveRegionMode.Polite })
    }
}

/** What is on the page is older than it looks. It tries again by itself; a television shows no button, which would only be in the way of the focus. */
@Composable
private fun Offline(vm: Model) {
    val look = LocalLook.current
    LaunchedEffect(Unit) {
        while (true) {
            delay(10_000)
            if (vm.shown) vm.refresh()
        }
    }
    Row(Modifier.background(look.raised, PanelShape).padding(16.dp, 8.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Text("Server not reachable", Modifier.padding(vertical = 8.dp), look.text, style = Type.body)
        if (!LocalTv.current) Btn("Try again", onClick = vm::refresh)
    }
}
