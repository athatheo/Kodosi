package com.kodosi.mobile

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.SharedTransitionLayout
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.add
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.adaptive.currentWindowAdaptiveInfoV2
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffoldLayout
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteType
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation3.runtime.NavKey
import androidx.navigation3.runtime.entryProvider
import androidx.navigation3.runtime.rememberNavBackStack
import androidx.navigation3.scene.Scene
import androidx.navigation3.ui.NavDisplay
import androidx.window.core.layout.WindowSizeClass
import com.kodosi.mobile.canvas.CanvasScreen
import com.kodosi.mobile.canvas.canvasPart
import com.kodosi.mobile.dosi.DosiScreen
import com.kodosi.mobile.machines.ComputerScreen
import com.kodosi.mobile.machines.MachinesScreen
import com.kodosi.mobile.notes.NotesDesk
import com.kodosi.mobile.notes.NotesScreen
import com.kodosi.mobile.onboarding.OnboardingScreen
import com.kodosi.mobile.people.FriendScreen
import com.kodosi.mobile.people.PeopleScreen
import com.kodosi.mobile.projects.ProjectScreen
import com.kodosi.mobile.projects.ProjectsScreen
import com.kodosi.mobile.sessions.NewSessionRequest
import com.kodosi.mobile.sessions.NewSessionSheet
import com.kodosi.mobile.sessions.SessionScreen
import com.kodosi.mobile.sessions.SessionsScreen
import com.kodosi.mobile.settings.LicensesScreen
import com.kodosi.mobile.settings.SettingsScreen
import com.kodosi.mobile.sharing.SharingQuestion
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiNotice
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LinkActions
import com.kodosi.mobile.ui.LocalEpaper
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.NavigationItem
import com.kodosi.mobile.ui.PlacesBar
import com.kodosi.mobile.ui.PlacesRail
import com.kodosi.mobile.ui.ShrunkBar
import com.kodosi.mobile.ui.Wordmark
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.groundBackdrop
import com.kodosi.mobile.ui.raised
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable

@Composable
fun App(model: AppModel, openSignIn: (String) -> Unit) {
    val colors = KodosiTheme.colors
    val phase by model.phase.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val notices = remember { SnackbarHostState() }
    LaunchedEffect(model) { model.notices.collect { notices.showSnackbar(it) } }
    val locked by model.lock.locked.collectAsStateWithLifecycle()
    val home = rememberSaveableStateHolder()
    var previousUser by rememberSaveable { mutableStateOf(account.userId) }
    SideEffect(account.userId, account.authResolved) {
        if (account.authResolved && previousUser != account.userId) {
            previousUser?.let(home::removeState)
            previousUser = account.userId
        }
    }
    LinkActions {
        Box(Modifier.fillMaxSize().groundBackdrop(colors)) {
            val stage = when (val current = phase) {
                AppModel.Phase.Launching -> Stage.Launch

                is AppModel.Phase.Failed -> Stage.Failure(current.message)

                AppModel.Phase.Ready -> when {
                    locked -> Stage.Locked

                    account.isReady -> Stage.Home(account.userId.orEmpty())

                    account.restoring != null -> Stage.Failure(
                        stringResource(
                            when (account.restoring) {
                                "offline" -> R.string.account_restore_offline
                                "unreadable" -> R.string.account_restore_unreadable
                                "updateRequired" -> R.string.account_restore_update_required
                                else -> R.string.account_restore_unavailable
                            }
                        ),
                        update = account.restoring == "updateRequired"
                    )

                    account.authResolved -> Stage.Onboarding

                    else -> Stage.Launch
                }
            }
            val fading = fade<Float>()
            AnimatedContent(
                stage,
                Modifier.fillMaxSize(),
                transitionSpec = {
                    val transform = if (initialState is Stage.Home && targetState == Stage.Locked) {
                        EnterTransition.None togetherWith ExitTransition.None
                    } else {
                        fadeIn(fading) togetherWith fadeOut(fading)
                    }
                    transform using null
                },
                contentKey = { it.key },
                label = "stage"
            ) { shown ->
                when (shown) {
                    Stage.Launch -> Launch()

                    is Stage.Failure -> Failure(shown.message, model::retry, update = shown.update)

                    Stage.Locked -> Locked(model)

                    // Hide user content immediately on lock so it cannot linger during transitions.
                    is Stage.Home -> if (!locked) home.SaveableStateProvider(shown.userId) { Home(model) }

                    Stage.Onboarding -> OnboardingScreen(model.account, openSignIn)
                }
            }
            SnackbarHost(notices, Modifier.align(Alignment.BottomCenter).navigationBarsPadding()) { KodosiNotice(it) }
        }
    }
}

// Use stable string keys so saved Compose state inside AnimatedContent survives Android process
// death (object identity hashes do not).
private sealed class Stage(val key: String) {
    data object Launch : Stage("launch")

    data class Failure(val message: String, val update: Boolean = false) : Stage("failure")

    data object Locked : Stage("locked")

    data class Home(val userId: String) : Stage("home")

    data object Onboarding : Stage("onboarding")
}

@Serializable
private data class Destination(val kind: String, val id: String = "", val part: String? = null) : NavKey

@Composable
private fun Home(model: AppModel) {
    val colors = KodosiTheme.colors
    val adaptive = currentWindowAdaptiveInfoV2()
    val compact = !adaptive.windowSizeClass.isWidthAtLeastBreakpoint(WindowSizeClass.WIDTH_DP_MEDIUM_LOWER_BOUND)
    var chosen by rememberSaveable { mutableIntStateOf(Place.SESSIONS.ordinal) }
    // A wide window has a key for each place and opens My notes from its Settings, so it shows neither as a place.
    val place = Place.entries[chosen].takeUnless { !compact && (it == Place.MORE || it == Place.NOTES) }
        ?: Place.SESSIONS
    val tab = place.ordinal
    fun show(next: Place) {
        chosen = next.ordinal
    }
    val stacks = Place.entries.map { rememberNavBackStack(Destination(it.kind)) }
    val stack = stacks[tab]
    val catalog by model.sessions.state.collectAsStateWithLifecycle()
    val visibleSessionId = (stack.lastOrNull() as? Destination)?.takeIf {
        it.kind == "session" || it.kind == "canvas"
    }?.id
    val visibleSession = catalog.sessions.firstOrNull { it.id == visibleSessionId }
    LaunchedEffect(visibleSessionId, visibleSession?.canOpen) {
        visibleSession?.takeIf { it.canOpen }?.let { model.sessions.open(it.id) }
    }
    LifecycleResumeEffect(visibleSessionId) {
        visibleSessionId?.let { model.sessions.watch(it, true) }
        onPauseOrDispose { visibleSessionId?.let { model.sessions.watch(it, false) } }
    }
    DisposableEffect(visibleSessionId) {
        onDispose { visibleSessionId?.let(model.sessions::disconnect) }
    }
    val links = LocalLinkOpener.current
    val projects by model.projects.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val people by model.people.state.collectAsStateWithLifecycle()
    val dosi by model.dosi.state.collectAsStateWithLifecycle()
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val target by model.sessionTarget.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val notificationPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        model.updatePush(force = true)
    }
    SideEffect(account.isReady) {
        if (account.isReady &&
            model.preferences.state.value.notifications && !model.preferences.notificationPermissionAsked &&
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            model.preferences.notificationPermissionAsked()
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
    var opening by rememberSaveable { mutableStateOf<String?>(null) }
    var openingTab by rememberSaveable { mutableIntStateOf(0) }
    fun showSession(id: String, at: Int) {
        val destination = Destination("session", id)
        val entries = stacks[at]
        val previous = entries.indexOf(destination)
        if (previous >= 0) {
            while (entries.lastIndex > previous) entries.removeAt(entries.lastIndex)
        } else {
            entries.add(destination)
        }
    }
    var askingNetwork by rememberSaveable { mutableStateOf(false) }
    fun showOpening() {
        opening?.let { id ->
            if (model.sessions.state.value.sessions.any { it.id == id }) {
                showSession(id, openingTab)
            }
        }
        opening = null
    }
    val network = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { showOpening() }
    fun openSession(id: String, at: Int) {
        // Only sessions hosted on the user's own computer connect directly over the LAN.
        val own = model.sessions.state.value.sessions.any { it.id == id && it.isOwner }
        if (opening != null) {
            opening = id
            openingTab = at
        } else if (own && Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN &&
            !model.preferences.localNetworkAsked &&
            context.checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) != PackageManager.PERMISSION_GRANTED
        ) {
            model.preferences.localNetworkAsked()
            opening = id
            openingTab = at
            askingNetwork = true
        } else {
            showSession(id, at)
        }
    }
    // Android names this permission "nearby devices", which says nothing of a person's own computer.
    if (askingNetwork) {
        ConfirmDialog(
            stringResource(R.string.local_network_title),
            stringResource(R.string.local_network_reason),
            stringResource(R.string.local_network_continue),
            {
                askingNetwork = false
                showOpening()
            },
            {
                askingNetwork = false
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN) {
                    network.launch(Manifest.permission.ACCESS_LOCAL_NETWORK)
                } else {
                    showOpening()
                }
            }
        )
    }
    var starting by remember { mutableStateOf<NewSessionRequest?>(null) }
    val waiting = catalog.sessions.count { !it.hidden && it.needsUser && (it.isOwner || it.canControl) }
    val count: (Place) -> Int = {
        when (it) {
            Place.SESSIONS -> waiting

            Place.PROJECTS -> projects.badge

            Place.DOSI -> dosi.badge

            Place.SETTINGS ->
                people.incoming.size + account.requests.size + if (account.reset?.thisDevice == false) 1 else 0

            Place.MACHINES, Place.NOTES, Place.MORE -> 0
        }
    }
    LaunchedEffect(target) {
        val requested = target ?: return@LaunchedEffect
        val shown = model.resolve(requested)
        starting = null
        show(Place.SESSIONS)
        val entries = stacks[Place.SESSIONS.ordinal]
        while (entries.size > 1) entries.removeAt(entries.lastIndex)
        shown?.let { openSession(it.id, Place.SESSIONS.ordinal) }
        if (model.sessionTarget.value == requested) model.sessionTarget.value = null
    }
    fun showFriends() {
        show(Place.SETTINGS)
        val settings = stacks[Place.SETTINGS.ordinal]
        if ((settings.lastOrNull() as? Destination)?.kind != "friends") {
            while (settings.size > 1) settings.removeAt(settings.lastIndex)
            settings.add(Destination("friends"))
        }
    }
    val invite by model.friendInvite.collectAsStateWithLifecycle()
    SideEffect(invite != null) {
        if (invite != null) showFriends()
    }
    var addingFriend by rememberSaveable { mutableStateOf(false) }
    var notesOnDesk by rememberSaveable { mutableStateOf(false) }
    // A narrow bar has room for five keys. The page of its last key lists the places with no key.
    val layout = remember(preferences.barLayout) { BarLayout.of(preferences.barLayout) }
    val keys = if (compact) {
        listOf(Place.SESSIONS) + layout.keyed + layout.last
    } else {
        listOf(Place.SESSIONS, Place.PROJECTS, Place.DOSI, Place.MACHINES, Place.SETTINGS)
    }
    val rest = if (compact) layout.rest else emptyList()
    // A place with no key shows on top of the page that lists it, so that Back returns there as from a pushed page,
    // with the gesture's preview.
    val toList = { show(layout.last) }.takeIf { place !in keys }
    val pages = if (toList != null) stacks[layout.last.ordinal] + stack else stack
    val back = {
        if (stack.size > 1) stack.removeAt(stack.lastIndex) else toList?.invoke()
        Unit
    }
    // A row of that page. My notes with no key fill the screen over it until Back lowers them.
    val openRest: (Place) -> Unit = {
        if (it == Place.NOTES) stack.add(Destination("notes")) else show(it)
    }
    val openHere: (String) -> Unit = { openSession(it, tab) }
    val fading = fade<Float>()
    val sliding = fade<IntOffset>()
    val forward = if (LocalLayoutDirection.current == LayoutDirection.Rtl) -1 else 1
    val shift = with(LocalDensity.current) { PushShift.roundToPx() } * forward
    val content: @Composable () -> Unit = {
        NavDisplay(
            backStack = pages,
            onBack = back,
            transitionSpec = {
                if (initialState.root() == targetState.root()) {
                    push(shift, fading, sliding)
                } else {
                    fadeIn(fading) togetherWith fadeOut(fading)
                }
            },
            popTransitionSpec = { push(-shift, fading, sliding) },
            predictivePopTransitionSpec = { _ -> push(-shift, fading, sliding) },
            entryProvider = entryProvider {
                entry<Destination> { destination ->
                    when (destination.kind) {
                        "sessions" -> SessionsScreen(
                            model.sessions,
                            account.computers.map {
                                it.deviceId
                            }.toSet(),
                            account.power,
                            model.account::wakeComputer,
                            account.online,
                            summaryFirst = preferences.summaryFirst,
                            open = openHere,
                            computer = { stack.add(Destination("computer", it)) },
                            start = {
                                starting = it
                            }
                        )

                        "more" -> MoreScreen(rest, count, openRest)

                        "machines" -> MachinesScreen(model, toList) { stack.add(Destination("computer", it)) }

                        "projects" -> ProjectsScreen(model, toList) { stack.add(Destination("project", it)) }

                        "project" -> ProjectScreen(model, destination.id, back, openHere) {
                            starting =
                                NewSessionRequest(project = it)
                        }

                        "friends" -> PeopleScreen(
                            model,
                            back,
                            addFriend = addingFriend,
                            addFriendOpened = { addingFriend = false }
                        ) { stack.add(Destination("friend", it)) }

                        "friend" -> FriendScreen(model, destination.id, back, openHere)

                        "dosi" -> DosiScreen(model, toList) { kind, value ->
                            when (kind) {
                                "terminal" -> model.sessions.state.value.sessions.firstOrNull {
                                    it.id == value || it.name == value
                                }?.let { openHere(it.id) }

                                "project" -> projects.projects.firstOrNull { it.id == value || it.name == value }?.let {
                                    stack.add(Destination("project", it.id))
                                }

                                "terminals" -> show(Place.SESSIONS)

                                "projects" -> show(Place.PROJECTS)

                                "url" -> links.open(value)
                            }
                        }

                        "settings" -> SettingsScreen(
                            model,
                            // Settings also shows under the place in view that it lists, and then has no Back.
                            back = toList.takeIf { place == Place.SETTINGS },
                            narrow = compact,
                            // Settings with the last key of a narrow bar list the places with no key.
                            rest = rest.takeIf { layout.endsWithSettings }.orEmpty(),
                            count = count,
                            open = openRest,
                            notes = { notesOnDesk = true },
                            friends = { stack.add(Destination("friends")) },
                            licenses = { stack.add(Destination("licenses")) },
                            computer = { stack.add(Destination("computer", it)) }
                        )

                        "computer" -> ComputerScreen(model, destination.id, back)

                        "licenses" -> LicensesScreen(back)

                        // My notes are a place of the bar, or a page over the place in view that Back lowers.
                        "notes" -> NotesScreen(model) {
                            if (stack.size > 1) stack.remove(destination) else show(Place.SESSIONS)
                        }

                        "session" -> SessionScreen(
                            model,
                            destination.id,
                            account.online,
                            back,
                            addFriend = {
                                addingFriend = true
                                showFriends()
                            },
                            canvas = { at ->
                                val current =
                                    model.sessions.state.value.sessions.firstOrNull { it.id == destination.id }
                                val selected = current?.canvas?.openKey(
                                    at,
                                    model.preferences.state.value.closedCanvasParts(destination.id, current.canvas)
                                ) ?: at ?: "browser"
                                model.preferences.canvasPart(destination.id, canvasPart(selected), true)
                                stack.add(Destination("canvas", destination.id, selected))
                            },
                            terminal = openHere
                        )

                        "canvas" -> CanvasScreen(model, destination.id, back, ask = back, initialKey = destination.part)
                    }
                }
            }
        )
    }
    val destination = (stack.lastOrNull() as? Destination)?.kind
    val fullScreen = destination in setOf("session", "canvas") || (destination == "notes" && stack.size > 1) ||
        (destination == "project" && compact)
    val layoutType = if (fullScreen) {
        NavigationSuiteType.None
    } else if (compact) {
        NavigationSuiteType.NavigationBar
    } else {
        NavigationSuiteType.NavigationRail
    }
    val items = keys.map {
        // The last key of a narrow bar counts for the places that its page lists.
        val listed = if (compact && it == layout.last) rest + Place.SETTINGS else listOf(it)
        NavigationItem(stringResource(it.title), it.key, listed.distinct().sumOf(count))
    }
    val selection = keys.indexOf(place).takeIf { it >= 0 } ?: keys.lastIndex
    val keyed = place in keys
    val inView = if (keyed) items[selection] else NavigationItem(stringResource(place.title), place.key, count(place))
    // While a page scrolls down, a narrow bar shrinks to the icon of the place in view. It opens again when the
    // page scrolls up, at the end of the page, at a touch, and with each new page. On e-paper it stays open, as each
    // change would redraw the page in a slow panel update.
    val epaper = LocalEpaper.current
    var shrunk by remember { mutableStateOf(false) }
    // At the end of a page the bar opens and stays open until the page scrolls up, so that the page's last row is
    // never under the round key, and the bar does not shrink and open again while the page stays at its end.
    var heldAtEnd by remember { mutableStateOf(false) }
    // How far the page has scrolled one way since it last turned.
    var run by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(place, stack.size, compact) {
        shrunk = false
        heldAtEnd = false
        run = 0f
    }
    val reach = with(LocalDensity.current) { ShrinkReach.toPx() }
    val shrinking = remember(reach) {
        object : NestedScrollConnection {
            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                if (source != NestedScrollSource.UserInput) return Offset.Zero
                if (available.y < 0f) {
                    run = 0f
                    heldAtEnd = true
                    shrunk = false
                    return Offset.Zero
                }
                if (consumed.y == 0f) return Offset.Zero
                if (consumed.y > 0f) heldAtEnd = false
                run = if (run * consumed.y < 0) consumed.y else run + consumed.y
                if (run < -reach && !heldAtEnd) {
                    shrunk = true
                } else if (run > reach) {
                    shrunk = false
                }
                return Offset.Zero
            }

            override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity {
                if (available.y < 0f) {
                    heldAtEnd = true
                    shrunk = false
                }
                return Velocity.Zero
            }
        }
    }
    val resizing = fade<IntSize>()
    // The keyboard rises over the bar, so a page keeps clear of the keyboard from the top of the bar: the system's bar
    // and the phone's bar on top of it, which is no height while it is shrunk.
    var barHeight by remember { mutableIntStateOf(0) }
    SharedTransitionLayout {
        Box(Modifier.fillMaxSize()) {
            NavigationSuiteScaffoldLayout(
                navigationSuiteType = layoutType,
                navigationSuite = {
                    if (!fullScreen) {
                        if (compact) {
                            // The room of the system's bar stays while the bar is shrunk.
                            Column(Modifier.navigationBarsPadding().onSizeChanged { barHeight = it.height }) {
                                AnimatedVisibility(
                                    !shrunk,
                                    enter = expandVertically(resizing) + fadeIn(fading),
                                    exit = shrinkVertically(resizing) + fadeOut(fading),
                                    label = "bar"
                                ) {
                                    PlacesBar(items, selection, keyed, this) { show(keys[it]) }
                                }
                            }
                        } else {
                            PlacesRail(items, selection) { show(keys[it]) }
                        }
                    }
                }
            ) {
                val pane = if (layoutType == NavigationSuiteType.NavigationRail) {
                    val shape = RoundedCornerShape(18.dp)
                    Modifier.statusBarsPadding().padding(top = 8.dp, end = 8.dp, bottom = 8.dp)
                        .raised(colors, shape, fill = colors.surface).clip(shape)
                } else {
                    Modifier.background(colors.surface)
                }
                Box(
                    Modifier.fillMaxSize().then(pane).then(
                        if (layoutType == NavigationSuiteType.NavigationBar) {
                            Modifier.consumeWindowInsets(
                                WindowInsets.navigationBars.only(WindowInsetsSides.Bottom)
                                    .add(WindowInsets(bottom = barHeight))
                            ).then(if (epaper) Modifier else Modifier.nestedScroll(shrinking))
                        } else if (fullScreen && destination == "notes") {
                            // My notes lays its paper under the navigation bar, and keeps its page clear of the bar and of
                            // the keyboard.
                            Modifier
                        } else {
                            Modifier.navigationBarsPadding().imePadding()
                        }
                    )
                ) { content() }
            }
            AnimatedVisibility(
                shrunk && layoutType == NavigationSuiteType.NavigationBar,
                Modifier.align(Alignment.BottomStart).navigationBarsPadding().padding(start = 16.dp, bottom = 8.dp),
                enter = fadeIn(fading),
                exit = fadeOut(fading),
                label = "shrunk bar"
            ) {
                ShrunkBar(inView, this) { shrunk = false }
            }
        }
    }
    if (notesOnDesk) NotesDesk(model) { notesOnDesk = false }
    starting?.let { request ->
        NewSessionSheet(model, request, dismiss = { starting = null }, started = openHere)
    }
    val approvals by model.sharing.waiting.collectAsStateWithLifecycle()
    approvals.firstOrNull()?.let { approval ->
        SharingQuestion(approval) { allow -> model.sharing.answer(approval, allow) }
    }
}

private val PushShift = 32.dp

// How far a page scrolls one way before the bar shrinks or opens.
private val ShrinkReach = 24.dp

// Each place has its own root entry, and a place with no key shows on top of the root of the page that lists it, so
// comparing roots tells a switch of places from a push.
private fun Scene<*>.root(): Any? = (previousEntries.firstOrNull() ?: entries.firstOrNull())?.contentKey

private fun push(shift: Int, fading: FiniteAnimationSpec<Float>, sliding: FiniteAnimationSpec<IntOffset>) =
    (fadeIn(fading) + slideInHorizontally(sliding) { shift }) togetherWith
        (fadeOut(fading) + slideOutHorizontally(sliding) { -shift })

@Composable
private fun Locked(model: AppModel) {
    val activity = LocalActivity.current ?: return
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    Column(
        Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(24.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        Wordmark(height = 30.dp)
        KodosiButton(stringResource(R.string.unlock), { scope.launch { model.lock.unlock(activity) } })
    }
}

@Composable
private fun Launch() {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Wordmark(height = 30.dp) }
}

@Composable
private fun Failure(message: String, retry: () -> Unit, update: Boolean = false) {
    val colors = KodosiTheme.colors
    val context = LocalContext.current
    val links = LocalLinkOpener.current
    Column(
        verticalArrangement = Arrangement.spacedBy(20.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
        modifier = Modifier.fillMaxSize().padding(32.dp)
    ) {
        Wordmark(height = 24.dp)
        Text(
            message,
            style = KodosiType.callout,
            color = colors.inkMuted,
            textAlign = TextAlign.Center,
            modifier = Modifier.widthIn(max = 440.dp)
        )
        if (update) {
            KodosiButton(stringResource(R.string.update), onClick = { links.open(updatePage(context)) })
            KodosiTextButton(onClick = retry) { Text(stringResource(R.string.try_again)) }
        } else {
            KodosiButton(stringResource(R.string.try_again), onClick = retry)
        }
    }
}

private fun updatePage(context: Context): String {
    val store = runCatching {
        context.packageManager.getInstallSourceInfo(context.packageName).installingPackageName
    }.getOrNull()
    return if (store == "com.android.vending") {
        "https://play.google.com/store/apps/details?id=${context.packageName}"
    } else {
        "https://updates.kodosi.com/download/android"
    }
}
