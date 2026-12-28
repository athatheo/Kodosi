package com.kodosi.mobile

import android.Manifest
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteType
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation3.runtime.entryProvider
import androidx.navigation3.scene.Scene
import androidx.navigation3.ui.NavDisplay
import com.kodosi.mobile.canvas.CanvasScreen
import com.kodosi.mobile.dosi.DosiScreen
import com.kodosi.mobile.dosi.DosiTarget
import com.kodosi.mobile.dosi.canvas
import com.kodosi.mobile.dosi.matchProject
import com.kodosi.mobile.dosi.matchSession
import com.kodosi.mobile.launcher.NewSessionRequest
import com.kodosi.mobile.launcher.NewSessionSheet
import com.kodosi.mobile.machines.ComputerScreen
import com.kodosi.mobile.machines.MachinesScreen
import com.kodosi.mobile.notes.NotesScreen
import com.kodosi.mobile.notifications.FirebaseConfiguration
import com.kodosi.mobile.people.FriendScreen
import com.kodosi.mobile.people.PeopleScreen
import com.kodosi.mobile.people.rememberViewers
import com.kodosi.mobile.projects.ProjectScreen
import com.kodosi.mobile.projects.ProjectsScreen
import com.kodosi.mobile.sessions.SessionScreen
import com.kodosi.mobile.sessions.SessionsScreen
import com.kodosi.mobile.settings.LicensesScreen
import com.kodosi.mobile.settings.SettingsScreen
import com.kodosi.mobile.share.ShareSheet
import com.kodosi.mobile.sharing.SharingQuestion
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.NavigationItem
import com.kodosi.mobile.ui.PlacesFrame
import com.kodosi.mobile.ui.compactWindow
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.notificationSettingsIntent
import com.kodosi.mobile.ui.rememberLocalNetworkGate
import com.kodosi.mobile.ui.rememberRuntimePermission
import com.kodosi.mobile.ui.rememberWakeGate
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull

/** The app of a person who is signed in: its places, and what lies over them. */
@Composable
internal fun Home(model: AppModel) {
    val compact = compactWindow()
    val account by model.account.state.collectAsStateWithLifecycle()
    val projects by model.projects.state.collectAsStateWithLifecycle()
    val people by model.people.state.collectAsStateWithLifecycle()
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val dosi = model.dosi.state.collectAsStateWithLifecycle()
    val dosiOn by remember { derivedStateOf { dosi.value.status.on } }
    val pages = rememberPages(compact, remember(preferences.barLayout) { BarLayout.of(preferences.barLayout) }, dosiOn)
    var starting by remember { mutableStateOf<NewSessionRequest?>(null) }
    val localNetwork = rememberLocalNetworkGate(
        model.preferences,
        R.string.local_network_title,
        R.string.local_network_reason
    )

    fun openSession(id: String) {
        fun open() {
            val session = model.sessions.session(id)
            pages.reopen(Page.Session(id, session?.ownerUserId, session?.hostDeviceId))
        }
        val own = model.sessions.session(id)?.isOwner == true
        if (own) localNetwork { if (model.sessions.session(id) != null) open() } else open()
    }

    /** Shows a session, or Dosi without one, for something that came from outside. */
    fun visit(session: String?) {
        starting = null
        if (session == null && !dosiOn) return
        pages.home(if (session == null) Place.DOSI else Place.SESSIONS)
        if (session != null) openSession(session)
    }

    fun showFriends() {
        pages.show(Place.SETTINGS)
        if (pages.top == Page.Friends) return
        pages.home(Place.SETTINGS)
        pages.open(Page.Friends)
    }

    // The sessions and Dosi change with every word. Only what this page needs of them draws it again.
    val sessions = model.sessions.state.collectAsStateWithLifecycle()
    val waiting by remember { derivedStateOf { sessions.value.waiting } }
    val dosiBadge by remember { derivedStateOf { dosi.value.status.run { questions + if (news) 1 else 0 } } }
    val dosiCanvas by remember { derivedStateOf { dosi.value.canvas(account, model.dosiTalk.computer)?.id } }
    val top = pages.top
    val sessionInView = when (top) {
        is Page.OfSession -> top.id
        Page.Root(Place.DOSI) -> dosiCanvas
        else -> null
    }
    if (sessionInView != null) key(sessionInView) { SessionInView(model, sessionInView) }
    LaunchedEffect(top) {
        if (top !is Page.OfSession) return@LaunchedEffect
        val next = model.sessions.state.mapNotNull { it.replacementOf(top.id, top.owner, top.host) }.first()
        pages.replace(top.id, next.id)
    }
    AskForNotifications(model, afterSession = top is Page.OfSession, account.isReady)
    val target by model.sessionTarget.collectAsStateWithLifecycle()
    LaunchedEffect(target) {
        val wanted = target ?: return@LaunchedEffect
        val session = model.resolve(wanted)
        if (model.sessionTarget.compareAndSet(wanted, null) && session != null) visit(session.id)
    }
    LaunchedEffect(model.dosiTalk.wanted, dosiOn) {
        if (model.dosiTalk.wanted) visit(null)
    }
    val invite by model.friendInvite.collectAsStateWithLifecycle()
    SideEffect(invite != null) {
        if (invite != null) showFriends()
    }

    val count: (Place) -> Int = {
        when (it) {
            Place.SESSIONS -> waiting

            Place.PROJECTS -> projects.badge

            Place.DOSI -> dosiBadge

            Place.SETTINGS ->
                people.incoming.size + account.requests.size + if (account.otherReset != null) 1 else 0

            Place.MACHINES, Place.NOTES, Place.MORE -> 0
        }
    }
    val fullScreen = top is Page.OfSession || top == Page.Notes || (compact && top is Page.Project)
    PlacesFrame(
        items = pages.keys.map { place ->
            val listed = if (compact && place == pages.keys.last()) pages.rest + Place.SETTINGS else listOf(place)
            NavigationItem(stringResource(place.title), place.key, listed.distinct().sumOf(count))
        },
        selection = pages.keys.indexOf(pages.place),
        keyless = NavigationItem(stringResource(pages.place.title), pages.place.key, count(pages.place)),
        layout = when {
            fullScreen -> NavigationSuiteType.None
            compact -> NavigationSuiteType.NavigationBar
            else -> NavigationSuiteType.NavigationRail
        },
        page = top,
        edgeToEdge = top == Page.Notes,
        select = { pages.show(pages.keys[it]) }
    ) {
        PlacePages(model, pages, compact, count, ::openSession, ::visit, ::showFriends) { starting = it }
    }
    starting?.let { request ->
        NewSessionSheet(model, request, dismiss = { starting = null }, started = ::openSession)
    }
    model.shares.current?.takeIf { it.ready && it.account == account.userId }?.let { share ->
        ShareSheet(model, share, sessionInView, ::visit)
    }
    val approvals by model.sharing.waiting.collectAsStateWithLifecycle()
    approvals.firstOrNull()?.let { approval ->
        SharingQuestion(approval) { allow -> model.sharing.answer(approval, allow) }
    }
}

/** Keeps the session that is in view connected and watched, and lets go of it afterwards. */
@Composable
private fun SessionInView(model: AppModel, id: String) {
    val sessions by model.sessions.state.collectAsStateWithLifecycle()
    val dosi by model.dosi.state.collectAsStateWithLifecycle()
    val opens = (sessions.sessions + dosi.canvases).firstOrNull { it.id == id }?.canOpen == true
    LaunchedEffect(opens) {
        if (opens) model.sessions.open(id)
    }
    LifecycleResumeEffect(Unit) {
        model.sessions.watch(id, true)
        onPauseOrDispose { model.visits.stopWatching(id) }
    }
    DisposableEffect(Unit) {
        onDispose { model.sessions.disconnect(id) }
    }
}

/** Asks once whether sessions may notify, when the person comes back from the first one. */
@Composable
private fun AskForNotifications(model: AppModel, afterSession: Boolean, ready: Boolean) {
    val permission = rememberRuntimePermission(
        Manifest.permission.POST_NOTIFICATIONS,
        model.preferences,
        ::notificationSettingsIntent
    )
    var wasInSession by rememberSaveable { mutableStateOf(false) }
    SideEffect(afterSession, ready) {
        val asks = wasInSession && !afterSession && ready && FirebaseConfiguration.available && !permission.granted &&
            model.preferences.state.value.notifications && !model.preferences.notificationPermissionAsked
        wasInSession = afterSession
        if (asks) {
            model.preferences.notificationPermissionAsked()
            permission.request { model.updatePush(force = true) }
        }
    }
}

/** The pages of the place in view. */
@Composable
private fun PlacePages(
    model: AppModel,
    pages: Pages,
    compact: Boolean,
    count: (Place) -> Int,
    openSession: (String) -> Unit,
    visit: (String?) -> Unit,
    showFriends: () -> Unit,
    start: (NewSessionRequest) -> Unit
) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val links = LocalLinkOpener.current
    val foreground = LocalLifecycleOwner.current
    val wakeGate = rememberWakeGate(model.preferences)
    var addingFriend by rememberSaveable { mutableStateOf(false) }
    val openRest: (Place) -> Unit = { if (it == Place.NOTES) pages.open(Page.Notes) else pages.show(it) }
    val openComputer: (String) -> Unit = { pages.open(Page.Computer(it)) }
    fun openCanvas(id: String, item: String?) {
        val session = model.canvasSession(id)
        session?.let { model.canvas.open(it, item) }
        pages.open(Page.Canvas(id, session?.ownerUserId, session?.hostDeviceId, item))
    }

    fun open(target: DosiTarget) {
        when (target.kind) {
            DosiTarget.Kind.TERMINAL ->
                model.sessions.state.value.sessions.matchSession(target.value)?.let { openSession(it.id) }

            DosiTarget.Kind.PROJECT ->
                model.projects.state.value.projects.matchProject(target.value)?.let { pages.open(Page.Project(it.id)) }

            DosiTarget.Kind.TERMINALS -> pages.show(Place.SESSIONS)

            DosiTarget.Kind.PROJECTS -> pages.show(Place.PROJECTS)

            DosiTarget.Kind.URL -> links.open(target.value)

            else -> Unit
        }
    }

    val fading = fade<Float>()
    val sliding = fade<IntOffset>()
    val forward = if (LocalLayoutDirection.current == LayoutDirection.Rtl) -1 else 1
    val shift = with(LocalDensity.current) { PushShift.roundToPx() } * forward
    NavDisplay(
        backStack = pages.shown,
        onBack = pages::back,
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
            entry<Page.Root> { root ->
                when (root.place) {
                    Place.SESSIONS -> SessionsScreen(
                        model.sessions,
                        account.power,
                        { computer -> wakeGate { model.account.wakeComputer(computer) } },
                        account.online,
                        summaryFirst = preferences.summaryFirst,
                        groupUnreads = preferences.groupUnreads,
                        viewers = rememberViewers(model),
                        open = openSession,
                        computer = openComputer,
                        start = start
                    )

                    Place.PROJECTS -> ProjectsScreen(model, pages.backFromRoot) { pages.open(Page.Project(it)) }

                    Place.DOSI -> DosiScreen(
                        model,
                        pages.backFromRoot,
                        canvas = { canvas, item -> openCanvas(canvas.id, item) },
                        target = ::open
                    )

                    Place.MACHINES -> MachinesScreen(model, pages.backFromRoot, openSession, openComputer)

                    Place.NOTES -> NotesScreen(model, visit) { pages.show(Place.SESSIONS) }

                    Place.SETTINGS -> SettingsScreen(
                        model,
                        back = pages.backFromRoot.takeIf { pages.place == Place.SETTINGS },
                        narrow = compact,
                        rest = pages.rest.takeIf { pages.keys.last() == Place.SETTINGS }.orEmpty(),
                        count = count,
                        open = openRest,
                        friends = { pages.open(Page.Friends) },
                        licenses = { pages.open(Page.Licenses) },
                        computer = openComputer
                    )

                    Place.MORE -> MoreScreen(pages.rest, count, openRest)
                }
            }
            entry<Page.Session> { page ->
                SessionScreen(
                    model,
                    page.id,
                    foreground.takeIf { pages.top == page },
                    { pages.leave(page) },
                    addFriend = {
                        addingFriend = true
                        showFriends()
                    },
                    canvas = { openCanvas(page.id, it) },
                    terminal = openSession
                )
            }
            entry<Page.Canvas> { page ->
                val leave = { pages.leave(page) }
                CanvasScreen(model, page.id, leave, ask = leave, initialKey = page.item)
            }
            entry<Page.Project> { page ->
                ProjectScreen(model, page.id, { pages.leave(page) }, openSession) {
                    start(NewSessionRequest(project = it))
                }
            }
            entry<Page.Computer> { page -> ComputerScreen(model, page.id, { pages.leave(page) }, openSession) }
            entry<Page.Friends> { page ->
                PeopleScreen(
                    model,
                    { pages.leave(page) },
                    addFriend = addingFriend,
                    addFriendOpened = { addingFriend = false }
                ) { pages.open(Page.Friend(it)) }
            }
            entry<Page.Friend> { page -> FriendScreen(model, page.id, { pages.leave(page) }, openSession) }
            entry<Page.Licenses> { page -> LicensesScreen { pages.leave(page) } }
            entry<Page.Notes> { page -> NotesScreen(model, visit) { pages.leave(page) } }
        }
    )
}

private val PushShift = 32.dp

private fun Scene<*>.root(): Any? = (previousEntries.firstOrNull() ?: entries.firstOrNull())?.contentKey

private fun push(shift: Int, fading: FiniteAnimationSpec<Float>, sliding: FiniteAnimationSpec<IntOffset>) =
    (fadeIn(fading) + slideInHorizontally(sliding) { shift }) togetherWith
        (fadeOut(fading) + slideOutHorizontally(sliding) { -shift })
