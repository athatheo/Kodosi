package com.kodosi.mobile.canvas

import android.annotation.SuppressLint
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.PixelCopy
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.OutputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.PopupProperties
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.objects
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.DarkColors
import com.kodosi.mobile.ui.KodosiColors
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiSwitch
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.ReconnectingNotice
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.snappy
import com.kodosi.mobile.ui.well
import java.text.NumberFormat
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject

@Composable
fun BrowserScreen(
    model: AppModel,
    session: String,
    browser: CanvasBrowser,
    computer: String,
    offline: Boolean,
    ask: ((String?) -> Unit)? = null
) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val keyboard = LocalSoftwareKeyboardController.current
    val focus = LocalFocusManager.current
    val history by model.preferences.browserHistory.collectAsStateWithLifecycle()
    val notebook by model.notes.notebook.collectAsStateWithLifecycle()
    val feed = remember(session) { model.video.browser(session) }
    val window by feed.window.collectAsStateWithLifecycle()
    val sound by feed.sound.collectAsStateWithLifecycle()
    var soundHint by remember(feed) { mutableStateOf(false) }
    LaunchedEffect(sound) {
        soundHint = false
        val listener = sound ?: return@LaunchedEffect
        delay(1000)
        if (listener.waiting) {
            soundHint = true
            withTimeoutOrNull(4000) { listener.awaitSound() }
            soundHint = false
        }
    }
    val icons by feed.icons.collectAsStateWithLifecycle()
    val picture by feed.picture.collectAsStateWithLifecycle()
    val live by feed.live.collectAsStateWithLifecycle()
    val still by feed.still.collectAsStateWithLifecycle()
    val pictureSize by feed.pictureSize.collectAsStateWithLifecycle()
    val failure by feed.failure.collectAsStateWithLifecycle()
    val undecodable by feed.undecodable.collectAsStateWithLifecycle()
    val address = remember { BrowserAddress(browser.tabs.firstOrNull { it.active }?.url.orEmpty()) }
    val addressFocus = remember { FocusRequester() }
    var addressFocused by remember { mutableStateOf(false) }
    var view by remember(feed) { mutableStateOf<BrowserSurface?>(null) }
    val dialogText = rememberTextFieldState()
    var explaining by remember { mutableStateOf(false) }
    var signInHelp by remember { mutableStateOf(false) }
    val feedTabs = window.objects("tabs")
    val tabs = remember(feedTabs, browser.tabs) {
        feedTabs.map {
            BrowserTab(
                it.string("id").orEmpty(),
                it.string("title").orEmpty(),
                it.string("address").orEmpty(),
                it.flag("active")
            )
        }.ifEmpty { browser.tabs }
    }
    val awake = browser.state != "asleep" && window.isNotEmpty()
    val canListen = awake && !offline && browser.problem == null && failure == null && "selection" in window
    LaunchedEffect(feed, canListen) {
        if (!canListen) feed.stopListening()
    }
    val adblock = window["adblock"] as? JsonObject
    val adblockEnabled = adblock?.get("enabled")?.toString() != "false"
    val adblockPaused = adblockEnabled && adblock?.flag("paused") == true
    val activeFeedTab = feedTabs.firstOrNull { it.flag("active") }
    val blockedCount = activeFeedTab?.number("blocked")?.toInt() ?: 0
    val dialog = window["dialog"] as? JsonObject
    val menu = window["menu"] as? JsonObject
    val selection by feed.files.state.collectAsStateWithLifecycle()
    val chooser = selection.dialog

    fun picked(files: List<Uri>) {
        scope.launch {
            feed.files.finish(files, feed::input) { file ->
                var key: String? = null
                model.runAction {
                    key = SentFiles.withCopy(context, file) {
                        model.canvas.attach(session, it.absolutePath, page = true)
                    }
                }
                key
            }
        }
    }

    val single = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { picked(listOfNotNull(it)) }
    val multiple = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), ::picked)
    val strip = rememberLazyListState()
    val active = tabs.indexOfFirst { it.active }
    val tab = tabs.getOrNull(active)
    val zoom = remember(feed, tab?.id, tab?.url) { mutableStateOf(VideoZoom()) }
    val page = IntSize(window.number("width")?.toInt() ?: 0, window.number("height")?.toInt() ?: 0)
    LaunchedEffect(active, tabs.size, tabs.getOrNull(active)) {
        if (active >= 0) strip.keepInView(active)
    }
    SideEffect(tabs, feedTabs) {
        tabs.firstOrNull { it.active }?.url?.let(address::follow)
        feedTabs.firstOrNull { it.flag("active") && !it.flag("loading") }?.let {
            model.preferences.browsed(it.string("title").orEmpty(), it.string("address").orEmpty())
        }
    }
    SideEffect(dialog) { dialogText.setTextAndPlaceCursorAtEnd(dialog?.string("text").orEmpty()) }
    CopiesToClipboard(feed)
    LifecycleResumeEffect(feed) {
        feed.show(true)
        onPauseOrDispose {
            view?.keepStill()
            feed.show(false)
        }
    }
    val waking = browser.state == "asleep" && browser.problem == null && !offline
    LaunchedEffect(waking) {
        if (!waking) return@LaunchedEffect
        try {
            model.canvas.wakeOnce(session)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
        }
    }
    val shows = browserShows(
        offline,
        failed = failure != null || undecodable || browser.problem != null,
        getting = browser.getting != null,
        live = live && picture,
        kept = picture || still != null
    )
    val retry = {
        feed.retry()
        if (browser.state == "asleep") scope.launch { model.runAction { model.canvas.wake(session) } }
    }
    val colors = KodosiTheme.colors
    val suggestions = if (addressFocused) {
        val query = if (address.edited) address.state.text.toString().trim() else ""
        remember(history, query) {
            history.asSequence().filter {
                query.isEmpty() || it.address.contains(query, ignoreCase = true) || it.title.contains(query, true)
            }.take(6).toList()
        }
    } else {
        emptyList()
    }
    val currentAddress = activeFeedTab?.string("address") ?: tab?.url.orEmpty()
    val shownText = address.state.text.toString()
    val site = remember(shownText) { pageHost(shownText, includePort = true) }
    val open: (String) -> Unit = {
        address.place(it)
        feed.input(fields("kind" to "open", "address" to it))
        addressFocused = false
        focus.clearFocus()
        keyboard?.hide()
        view?.requestFocus()
    }
    Column(Modifier.fillMaxSize().imePadding()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            BoxWithConstraints(Modifier.weight(1f)) {
                val tabWidth = maxWidth
                LazyRow(state = strip, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                    items(tabs, key = { it.id }) { tab ->
                        CanvasTab(
                            tab.title.ifBlank { tab.url }.ifBlank { stringResource(R.string.browser) },
                            tab.active,
                            choose = { feed.input(fields("kind" to "tab", "id" to tab.id)) },
                            icon = {
                                val icon = icons[tab.id]
                                if (feedTabs.any { it.string("id") == tab.id && it.flag("loading") }) {
                                    KodosiSpinner(Modifier.size(12.dp))
                                } else if (icon != null) {
                                    Image(icon, null, Modifier.size(14.dp).clip(RoundedCornerShape(3.dp)))
                                } else {
                                    AppIcon(AppSymbol.WEB, Modifier.size(12.dp), tint = colors.accent)
                                }
                            },
                            modifier = Modifier.widthIn(max = tabWidth),
                            close = { feed.input(fields("kind" to "closeTab", "id" to tab.id)) }
                        )
                    }
                }
            }
            ActionIcon(
                AppSymbol.ADD,
                R.string.new_browser_tab,
                {
                    feed.input(fields("kind" to "newTab"))
                    address.place("")
                    addressFocus.requestFocus()
                    keyboard?.show()
                },
                enabled = awake
            )
            ActionIcon(
                AppSymbol.SPEAKER,
                if (sound == null) R.string.browser_listen else R.string.browser_mute,
                { feed.toggleSound(context) },
                enabled = canListen || sound != null,
                open = sound != null,
                solid = sound != null
            )
            ActionIcon(AppSymbol.KEY, R.string.browser_sign_in_options, { signInHelp = true }, enabled = awake)
            if (browser.ownSignIns) {
                Row(
                    Modifier.clickable(role = Role.Button) { explaining = true }
                        .widthIn(max = 100.dp).heightIn(min = 48.dp).padding(horizontal = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    AppIcon(AppSymbol.SHARED, Modifier.size(11.dp), tint = colors.inkMuted, solid = true)
                    Text(
                        stringResource(R.string.shared),
                        style = KodosiType.footnote,
                        color = colors.inkMuted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
        }
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            if (!addressFocused) BrowserNavigation(feed, awake)
            Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                Box(Modifier.widthIn(max = 620.dp).fillMaxWidth()) {
                    val addressLabel = stringResource(R.string.browser_address)
                    BasicTextField(
                        address.state,
                        lineLimits = TextFieldLineLimits.SingleLine,
                        outputTransformation = if (!addressFocused && site != null) {
                            OutputTransformation { replace(0, length, site) }
                        } else {
                            null
                        },
                        enabled = awake,
                        textStyle = KodosiType.footnote.copy(color = colors.ink),
                        cursorBrush = SolidColor(colors.accent),
                        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).well(colors, CircleShape)
                            .border(
                                1.5.dp,
                                if (addressFocused) colors.accent.copy(alpha = 0.55f) else Color.Transparent,
                                CircleShape
                            )
                            .padding(horizontal = 10.dp, vertical = 9.dp)
                            .focusRequester(addressFocus)
                            .onFocusChanged { addressFocused = it.isFocused }
                            .semantics { contentDescription = addressLabel },
                        keyboardOptions = KeyboardOptions(
                            keyboardType = KeyboardType.Uri,
                            autoCorrectEnabled = false,
                            imeAction = ImeAction.Go
                        ),
                        onKeyboardAction = { open(address.state.text.toString()) },
                        decorator = { input ->
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(7.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                AppIcon(
                                    if (addressFocused) {
                                        AppSymbol.SEARCH
                                    } else if (currentAddress.startsWith("https://", true)) {
                                        AppSymbol.LOCK
                                    } else {
                                        AppSymbol.WEB
                                    },
                                    Modifier.size(11.dp),
                                    tint = colors.inkFaint
                                )
                                Box(Modifier.weight(1f)) {
                                    if (address.state.text.isEmpty()) {
                                        Text(
                                            addressLabel,
                                            style = KodosiType.footnote,
                                            color = colors.inkMuted,
                                            maxLines = 1
                                        )
                                    }
                                    input()
                                }
                            }
                        }
                    )
                    KodosiMenu(
                        expanded = addressFocused && suggestions.isNotEmpty(),
                        onDismissRequest = { focus.clearFocus() },
                        modifier = Modifier.heightIn(max = 320.dp),
                        properties = PopupProperties(focusable = false)
                    ) {
                        suggestions.forEach { page ->
                            KodosiMenuItem(text = {
                                Column {
                                    Text(page.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(
                                        page.address,
                                        style = KodosiType.caption,
                                        color = colors.inkMuted,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                }
                            }, onClick = { open(page.address) })
                        }
                    }
                }
            }
            if (addressFocused) {
                ActionIcon(AppSymbol.CLOSE, R.string.cancel, {
                    address.place(currentAddress)
                    focus.clearFocus()
                    keyboard?.hide()
                })
            } else {
                BrowserAdblockKey(
                    enabled = awake,
                    adblockEnabled = adblockEnabled,
                    adblockPaused = adblockPaused,
                    blocked = blockedCount,
                    address = currentAddress,
                    onChange = { allowBlocking, forSite ->
                        feed.input(fields("kind" to "adblock", "enabled" to allowBlocking, "site" to forSite))
                    }
                )
                KeyboardButton(view, enabled = shows == BrowserShows.LIVE && awake)
            }
        }
        window.objects("downloads").firstOrNull { !it.flag("done") }?.let {
            ProgressCaption(it.string("name").orEmpty())
        }
        Box(Modifier.weight(1f).fillMaxWidth().clipToBounds().background(DarkColors.terminal)) {
            key(feed) {
                AndroidView(
                    factory = { BrowserSurface(it, feed).also { created -> view = created } },
                    update = {
                        it.interactive = shows == BrowserShows.LIVE && awake
                        it.show(page, pictureSize, zoom)
                    },
                    modifier = Modifier.fillMaxSize()
                )
            }
            val lastPicture = still
            if (shows == BrowserShows.RESTING && !picture && lastPicture != null) {
                Image(
                    lastPicture.asImageBitmap(),
                    null,
                    Modifier.fillMaxSize().graphicsLayer {
                        val framing = zoom.value
                        val placement = framing.placement(
                            page.width.toFloat(),
                            page.height.toFloat(),
                            size.width,
                            size.height
                        )
                        val offset = placement?.translation(size.width, size.height) ?: Offset.Zero
                        scaleX = framing.scale
                        scaleY = framing.scale
                        translationX = offset.x
                        translationY = offset.y
                    },
                    contentScale = ContentScale.Fit,
                    colorFilter = remember { ColorFilter.colorMatrix(ColorMatrix(RESTING.array)) }
                )
            }
            BrowserPointers(window, browser, feed, zoom.value)
            KodosiTheme(dark = true) {
                if (shows == BrowserShows.RESTING && (picture || still == null)) {
                    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.5f)))
                }
                val fading = fade<Float>()
                AnimatedContent(
                    shows,
                    Modifier.fillMaxSize(),
                    transitionSpec = { (fadeIn(fading) togetherWith fadeOut(fading)).using(null) },
                    contentKey = {
                        it.takeUnless { shown -> shown == BrowserShows.LIVE || shown == BrowserShows.RESTING }
                    },
                    label = "browser state"
                ) { shown ->
                    when (shown) {
                        BrowserShows.OFFLINE -> VideoNote(
                            AppSymbol.OFFLINE,
                            stringResource(R.string.computer_offline, computer)
                        )

                        BrowserShows.CANT -> VideoNote(
                            AppSymbol.WARNING,
                            stringResource(R.string.browser_cant_show),
                            retry
                        )

                        BrowserShows.GETTING -> Column(
                            Modifier.fillMaxSize().padding(24.dp),
                            verticalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterVertically),
                            horizontalAlignment = Alignment.CenterHorizontally
                        ) {
                            ProgressCaption(stringResource(R.string.loading))
                            browser.getting?.let { getting ->
                                val locale = LocalConfiguration.current.locales[0]
                                val percent = remember(getting, locale) {
                                    NumberFormat.getPercentInstance(locale).format(getting / 100.0)
                                }
                                Text(percent, style = KodosiType.footnote, color = KodosiTheme.colors.inkMuted)
                            }
                        }

                        BrowserShows.OPENING -> FirstWait()

                        BrowserShows.LIVE, BrowserShows.RESTING -> Unit
                    }
                }
                if (soundHint && sound != null && shows == BrowserShows.LIVE) {
                    Text(
                        stringResource(R.string.browser_sound_hint),
                        modifier = Modifier.align(Alignment.TopCenter).padding(12.dp)
                            .raised(colors, RoundedCornerShape(16.dp), fill = colors.lifted)
                            .padding(horizontal = 16.dp, vertical = 9.dp),
                        style = KodosiType.footnote,
                        color = colors.ink
                    )
                }
                ReconnectingNotice(
                    shows == BrowserShows.RESTING,
                    Modifier.align(Alignment.TopCenter).padding(top = 10.dp),
                    patience = RECONNECTING_PATIENCE
                )
            }
        }
    }
    if (dialog != null) {
        KodosiDialog(
            onDismissRequest = { feed.input(fields("kind" to "dialog", "accept" to false)) },
            title = { Text(stringResource(R.string.browser_dialog)) },
            text = {
                Column {
                    Text(dialog.string("message").orEmpty())
                    if (dialog.string("kind") == "prompt") KodosiField(dialogText)
                }
            },
            confirmButton = {
                KodosiTextButton(onClick = {
                    feed.input(
                        fields(
                            "kind" to "dialog",
                            "accept" to true,
                            "text" to dialogText.text.toString()
                        )
                    )
                }) { Text(stringResource(R.string.ok)) }
            },
            dismissButton = {
                KodosiTextButton(onClick = {
                    feed.input(fields("kind" to "dialog", "accept" to false))
                }) { Text(stringResource(R.string.cancel)) }
            }
        )
    }
    if (signInHelp) {
        KodosiDialog(
            onDismissRequest = { signInHelp = false },
            title = { Text(stringResource(R.string.browser_sign_in_options)) },
            text = {
                val scopeText = if (browser.ownSignIns) {
                    R.string.browser_shared_explained
                } else {
                    R.string.browser_private_sign_ins
                }
                Text(stringResource(R.string.browser_passkey_help) + "\n\n" + stringResource(scopeText))
            },
            confirmButton = {
                KodosiTextButton(onClick = { signInHelp = false }) { Text(stringResource(R.string.ok)) }
            }
        )
    }
    if (explaining) {
        KodosiDialog(
            onDismissRequest = { explaining = false },
            title = { Text(stringResource(R.string.shared)) },
            text = { Text(stringResource(R.string.browser_shared_explained)) },
            confirmButton = {
                KodosiTextButton(onClick = { explaining = false }) { Text(stringResource(R.string.ok)) }
            }
        )
    }
    if (menu != null) {
        val choose = { choice: Int? ->
            feed.input(fields("kind" to "choose", "menu" to menu.number("id"), "choice" to choice))
        }
        val pointed = menu["context"] as? JsonObject
        KodosiDialog(
            onDismissRequest = { choose(null) },
            title = { Text(stringResource(R.string.browser_menu)) },
            text = {
                Column {
                    if (pointed == null) {
                        menu.objects("items").forEachIndexed { index, item ->
                            KodosiTextButton(onClick = { choose(index) }, enabled = item.flag("enabled")) {
                                Text(item.string("label").orEmpty())
                            }
                        }
                    } else {
                        val selection = pointed.string("selection").orEmpty()
                        val link = pointed.string("link")
                        KodosiTextButton(onClick = { choose(0) }, enabled = selection.isNotEmpty()) {
                            Text(stringResource(R.string.copy))
                        }
                        if (link != null) {
                            KodosiTextButton(onClick = { choose(1) }) { Text(stringResource(R.string.copy_link)) }
                        }
                        KodosiTextButton(onClick = {
                            choose(null)
                            val clip = context.getSystemService(ClipboardManager::class.java).primaryClip
                            val words = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)
                            if (!words.isNullOrEmpty()) feed.input(fields("kind" to "text", "text" to words.toString()))
                        }) { Text(stringResource(R.string.paste)) }
                        if (ask != null) {
                            KodosiTextButton(onClick = {
                                choose(null)
                                ask(selection.ifEmpty { link })
                            }) { Text(stringResource(R.string.ask_about_this)) }
                        }
                        if (notebook != null) {
                            KodosiTextButton(onClick = {
                                choose(null)
                                model.notes.add(selection)
                            }, enabled = selection.isNotEmpty()) {
                                AppIcon(AppSymbol.NOTES, Modifier.padding(end = 6.dp))
                                Text(stringResource(R.string.save_to_notes))
                            }
                        }
                    }
                }
            },
            confirmButton = {
                KodosiTextButton(onClick = { choose(null) }) { Text(stringResource(R.string.cancel)) }
            }
        )
    }
    if (chooser != null) {
        KodosiDialog(
            onDismissRequest = { feed.files.cancel(chooser, feed::input) },
            title = { Text(stringResource(R.string.choose_file)) },
            confirmButton = {
                KodosiTextButton(onClick = {
                    if (feed.files.begin(chooser)) {
                        val picker = if (chooser.flag("several")) multiple else single
                        try {
                            picker.launch(arrayOf("*/*"))
                        } catch (_: android.content.ActivityNotFoundException) {
                            picked(emptyList())
                        }
                    }
                }) { Text(stringResource(R.string.choose_file)) }
            },
            dismissButton = {
                KodosiTextButton(onClick = {
                    feed.files.cancel(chooser, feed::input)
                }) { Text(stringResource(R.string.cancel)) }
            }
        )
    }
}

@SuppressLint("ViewConstructor")
internal class BrowserSurface(context: Context, private val feed: BrowserFeed) :
    StreamInput(context, feed),
    SurfaceHolder.Callback {
    private val video = SurfaceView(context).also {
        addView(it, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        it.holder.addCallback(this)
    }
    private var page = IntSize.Zero
    private var pictureSize: IntSize? = null
    private var zoom: MutableState<VideoZoom>? = null

    fun show(page: IntSize, picture: IntSize?, zoom: MutableState<VideoZoom>) {
        this.page = page
        pictureSize = picture
        this.zoom = zoom
        place()
    }

    override fun placement() =
        zoom?.value?.placement(page.width.toFloat(), page.height.toFloat(), width.toFloat(), height.toFloat())

    private fun place() {
        val shown = page.takeIf { it.width > 0 && it.height > 0 } ?: pictureSize ?: return
        if (shown.width <= 0 || shown.height <= 0 || width <= 0 || height <= 0) return
        val fit = minOf(width.toFloat() / shown.width, height.toFloat() / shown.height)
        val w = (shown.width * fit).toInt()
        val h = (shown.height * fit).toInt()
        if (video.layoutParams.width != w || video.layoutParams.height != h) {
            video.layoutParams = LayoutParams(w, h, android.view.Gravity.CENTER)
        }
        val offset = placement()?.translation(width.toFloat(), height.toFloat()) ?: Offset.Zero
        video.scaleX = zoom?.value?.scale ?: 1f
        video.scaleY = video.scaleX
        video.translationX = offset.x
        video.translationY = offset.y
        val scaledWidth = w * video.scaleX
        val scaledHeight = h * video.scaleY
        placeDetail(
            (width - w) / 2 + (w - scaledWidth) / 2 + offset.x,
            (height - h) / 2 + (h - scaledHeight) / 2 + offset.y,
            scaledWidth,
            scaledHeight
        )
    }

    override fun move(from: Offset, to: Offset, factor: Float) {
        val zoom = zoom ?: return
        val before = placement() ?: return
        zoom.value = zoom.value.moved(before, width.toFloat(), height.toFloat(), from, to, factor, maximum = 4f)
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        place()
        super.onSizeChanged(w, h, oldw, oldh)
    }

    fun keepStill() {
        val surface = video.holder.surface
        if (!surface.isValid || !feed.shows(surface)) return
        val still = feed.beginStill(video.width, video.height) ?: return
        val requested = runCatching {
            PixelCopy.request(
                video,
                still,
                { copied -> feed.finishStill(still, copied == PixelCopy.SUCCESS) },
                Handler(Looper.getMainLooper())
            )
        }
        if (requested.isFailure) feed.finishStill(still, false)
    }

    override fun surfaceCreated(holder: SurfaceHolder) =
        feed.surface(holder.surface, width, height, resources.displayMetrics.density)
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit
    override fun surfaceDestroyed(holder: SurfaceHolder) {
        keepStill()
        feed.detach(holder.surface)
    }
}

@Composable
private fun BrowserNavigation(feed: BrowserFeed, enabled: Boolean) {
    BoxWithConstraints {
        fun navigate(kind: String) = feed.input(fields("kind" to kind))
        if (maxWidth >= 500.dp) {
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                ActionIcon(AppSymbol.BACK, R.string.browser_back, { navigate("back") }, enabled)
                ActionIcon(AppSymbol.FORWARD, R.string.browser_forward, { navigate("forward") }, enabled)
                ActionIcon(AppSymbol.REFRESH, R.string.browser_reload, { navigate("reload") }, enabled)
            }
        } else {
            var open by remember { mutableStateOf(false) }
            ActionIcon(AppSymbol.MENU, R.string.more, { open = true }, enabled, open)
            KodosiMenu(open, { open = false }) {
                for ((label, kind) in listOf(
                    R.string.browser_back to "back",
                    R.string.browser_forward to "forward",
                    R.string.browser_reload to "reload"
                )) {
                    KodosiMenuItem(text = { Text(stringResource(label)) }, onClick = {
                        open = false
                        navigate(kind)
                    })
                }
            }
        }
    }
}

private fun pageHost(address: String, includePort: Boolean = false): String? {
    val parsed = runCatching { address.toUri() }.getOrNull() ?: return null
    val scheme = parsed.scheme?.lowercase() ?: return null
    if (scheme != "http" && scheme != "https") return null
    val host = parsed.host?.trimEnd('.')?.lowercase()?.takeIf { it.isNotEmpty() } ?: return null
    return if (includePort && parsed.port >= 0) "$host:${parsed.port}" else host
}

@Composable
private fun BrowserAdblockKey(
    enabled: Boolean,
    adblockEnabled: Boolean,
    adblockPaused: Boolean,
    blocked: Int,
    address: String,
    onChange: (Boolean, Boolean) -> Unit
) {
    val colors = KodosiTheme.colors
    var open by remember { mutableStateOf(false) }
    val blocking = adblockEnabled && !adblockPaused
    val host = remember(address) { pageHost(address) }
    val badge = if (blocking && blocked > 0) (if (blocked > 99) "99+" else blocked.toString()) else null
    val status = when {
        !adblockEnabled -> stringResource(R.string.adblock_off)
        adblockPaused -> stringResource(R.string.adblock_paused)
        blocked > 0 -> pluralStringResource(R.plurals.adblock_blocked, blocked, blocked)
        else -> stringResource(R.string.adblock_none)
    }
    val label = stringResource(R.string.adblock)
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed && !colors.paper) 0.9f else 1f, snappy(), label = "adblock press")
    val faceWidth = when {
        badge == null -> 32.dp
        blocked > 99 -> 42.dp
        else -> 38.dp
    }
    val iconTint = when {
        !enabled -> colors.inkFaint.copy(alpha = 0.4f)
        adblockPaused -> colors.caution
        !adblockEnabled -> if (open) colors.inkMuted else colors.inkFaint
        open || pressed -> colors.accentStrong
        else -> colors.inkMuted
    }
    Box {
        Box(
            Modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)
                .clickable(interaction, indication = null, enabled = enabled, role = Role.Button) { open = !open }
                .semantics {
                    contentDescription = label
                    stateDescription = status
                },
            contentAlignment = Alignment.Center
        ) {
            val shape = RoundedCornerShape(9.dp)
            Box(
                Modifier.size(faceWidth, 32.dp)
                    .graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                    }
                    .then(if (open) Modifier.raised(colors, shape, fill = colors.lifted) else Modifier)
            ) {
                Box(
                    Modifier.fillMaxSize().graphicsLayer {
                        compositingStrategy = CompositingStrategy.Offscreen
                    }
                ) {
                    AppIcon(
                        if (blocking) AppSymbol.SHIELD else AppSymbol.SHIELD_OFF,
                        Modifier.align(Alignment.Center)
                            .offset(x = if (badge != null) (-3).dp else 0.dp)
                            .size(18.dp),
                        tint = iconTint,
                        solid = open
                    )
                    if (badge != null) {
                        Box(
                            Modifier.align(Alignment.BottomEnd)
                                .padding(end = 1.dp, bottom = 1.dp)
                                .drawWithContent {
                                    val gap = 1.5.dp.toPx()
                                    val radius = 3.5.dp.toPx() + gap
                                    drawRoundRect(
                                        Color.Black,
                                        topLeft = Offset(-gap, -gap),
                                        size = Size(size.width + gap * 2, size.height + gap * 2),
                                        cornerRadius = CornerRadius(radius, radius),
                                        blendMode = BlendMode.DstOut
                                    )
                                }
                        ) {
                            AdblockBadge(badge, open, colors, Modifier.alpha(0f))
                        }
                    }
                }
                if (badge != null) {
                    AdblockBadge(
                        badge,
                        open,
                        colors,
                        Modifier.align(Alignment.BottomEnd).padding(end = 1.dp, bottom = 1.dp)
                    )
                }
            }
        }
        KodosiMenu(expanded = open, onDismissRequest = { open = false }) {
            val siteMode = adblockEnabled && host != null
            val title = if (adblockEnabled && host != null) host else label
            val tileFill = when {
                !adblockEnabled -> colors.well
                adblockPaused -> if (colors.paper) colors.well else colors.caution.copy(alpha = 0.18f)
                else -> colors.readySoft
            }
            val tileInk = when {
                !adblockEnabled -> colors.inkFaint
                adblockPaused -> colors.caution
                else -> colors.ready
            }
            val toggleLabel = stringResource(
                if (siteMode) R.string.adblock_site else R.string.adblock_all
            )
            Column(
                Modifier.width(264.dp).padding(horizontal = 14.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Box(
                        Modifier.size(32.dp).clip(RoundedCornerShape(Radius.sm)).background(tileFill),
                        contentAlignment = Alignment.Center
                    ) {
                        AppIcon(
                            if (blocking) AppSymbol.SHIELD else AppSymbol.SHIELD_OFF,
                            Modifier.size(16.dp),
                            tint = tileInk,
                            solid = adblockEnabled
                        )
                    }
                    Column(Modifier.weight(1f)) {
                        Text(
                            title,
                            style = KodosiType.footnote.copy(fontWeight = FontWeight.SemiBold),
                            color = colors.ink,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        Text(
                            status,
                            style = KodosiType.caption,
                            color = if (adblockPaused) colors.caution else colors.inkMuted,
                            maxLines = 1
                        )
                    }
                }
                Row(
                    Modifier.fillMaxWidth()
                        .raised(colors, RoundedCornerShape(Radius.md), fill = colors.raised)
                        .padding(horizontal = 12.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        toggleLabel,
                        Modifier.weight(1f),
                        style = KodosiType.footnote.copy(fontWeight = FontWeight.Medium),
                        color = colors.ink,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    KodosiSwitch(
                        checked = if (siteMode) !adblockPaused else adblockEnabled,
                        onCheckedChange = { onChange(it, siteMode) },
                        label = toggleLabel
                    )
                }
                if (host != null) {
                    Box(Modifier.fillMaxWidth().height(0.5.dp).background(colors.hairline.copy(alpha = 0.6f)))
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        if (adblockEnabled) {
                            Text(
                                stringResource(R.string.adblock_turn_off),
                                Modifier.clickable(role = Role.Button) { onChange(false, false) }
                                    .padding(vertical = 4.dp),
                                style = KodosiType.caption.copy(fontWeight = FontWeight.Medium),
                                color = colors.inkMuted
                            )
                        }
                        Spacer(Modifier.weight(1f))
                        Text(
                            stringResource(R.string.adblock_reloads),
                            style = KodosiType.caption,
                            color = colors.inkFaint
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun AdblockBadge(text: String, open: Boolean, colors: KodosiColors, modifier: Modifier = Modifier) {
    val shape = RoundedCornerShape(3.5.dp)
    Box(
        modifier.defaultMinSize(minWidth = 13.dp, minHeight = 13.dp)
            .clip(shape)
            .background(if (open) colors.accent else colors.lifted)
            .then(if (open) Modifier else Modifier.border(0.5.dp, colors.hairline, shape))
            .padding(horizontal = 3.5.dp),
        contentAlignment = Alignment.Center
    ) {
        Text(
            text,
            style = KodosiType.caption.copy(fontSize = 9.sp, lineHeight = 11.sp, fontWeight = FontWeight.Bold),
            color = if (open) colors.onAccent else colors.ink,
            maxLines = 1
        )
    }
}
