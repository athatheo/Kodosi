package com.kodosi.mobile

import android.app.Application
import android.content.Intent
import android.net.Uri
import android.os.PowerManager
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.google.firebase.messaging.FirebaseMessaging
import com.kodosi.mobile.account.AccountStore
import com.kodosi.mobile.account.AppLock
import com.kodosi.mobile.account.SignInStage
import com.kodosi.mobile.canvas.CanvasStore
import com.kodosi.mobile.canvas.DocumentPages
import com.kodosi.mobile.canvas.StreamingWifi
import com.kodosi.mobile.canvas.VideoPipes
import com.kodosi.mobile.chat.MessageReader
import com.kodosi.mobile.chat.SpeechAccount
import com.kodosi.mobile.dosi.DosiStore
import com.kodosi.mobile.dosi.DosiTalk
import com.kodosi.mobile.dosi.DosiTalkService
import com.kodosi.mobile.dosi.DosiTalkStartActivity
import com.kodosi.mobile.dosi.computer
import com.kodosi.mobile.dosi.mayContinueTalk
import com.kodosi.mobile.dosi.talkComputer
import com.kodosi.mobile.notes.NotesPages
import com.kodosi.mobile.notifications.FirebaseConfiguration
import com.kodosi.mobile.notifications.MessagingService
import com.kodosi.mobile.notifications.PushRegistration
import com.kodosi.mobile.people.PeopleStore
import com.kodosi.mobile.projects.ProjectStore
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.NetworkWatch
import com.kodosi.mobile.runtime.Refused
import com.kodosi.mobile.runtime.RuntimeEnvironment
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeEventFaults
import com.kodosi.mobile.runtime.RuntimeEventInbox
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.RuntimeHandle
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.sessions.Launcher
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionNotifications
import com.kodosi.mobile.sessions.SessionStore
import com.kodosi.mobile.sessions.TerminalConnection
import com.kodosi.mobile.share.IncomingShare
import com.kodosi.mobile.share.ShareShortcuts
import com.kodosi.mobile.sharing.SharingApprovals
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.launch
import kotlinx.coroutines.tasks.await
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

private const val TALK_WISH_MILLIS = 20_000L
private const val KEPT_TERMINALS = 2

class AppModel(
    private val application: Application,
    val preferences: AppPreferences = AppPreferences(application),
    val notifications: SessionNotifications = SessionNotifications(application, preferences)
) {
    sealed interface Phase {
        data object Launching : Phase

        data object Ready : Phase

        data class Failed(val message: String) : Phase
    }

    private val scope = MainScope()
    val words = AndroidWords(application)
    val commands = CommandSink(words)
    internal val speech = SpeechAccount(commands, scope, ::notify)
    val account = AccountStore(commands, words) { AppLanguage.tag(application) }
    val sessions = SessionStore(commands)
    val push = PushRegistration(
        commands,
        scope,
        register = {
            val messaging = FirebaseMessaging.getInstance()
            val id = MessagingService.awaitRegistration { messaging.register().await() }
                ?: error(words.didNotWork)
            // Enabling auto-init waits for the installation ID, which Play services refuses on the main thread.
            withContext(Dispatchers.IO) {
                if (!messaging.isAutoInitEnabled) messaging.isAutoInitEnabled = true
            }
            id
        },
        unregister = {
            val messaging = FirebaseMessaging.getInstance()
            messaging.isAutoInitEnabled = false
            messaging.unregister().await()
        }
    )
    data class SessionTarget(val id: String, val account: String)
    val sessionTarget = MutableStateFlow<SessionTarget?>(null)
    val friendInvite = MutableStateFlow<String?>(null)
    val deviceJoin = MutableStateFlow<String?>(null)

    val talkWanted: StateFlow<Boolean>
        field = MutableStateFlow(false)
    private var talkWish: Job? = null

    fun wantTalk() {
        talkWish?.cancel()
        talkWanted.value = true
        talkWish = scope.launch {
            delay(TALK_WISH_MILLIS)
            talkWanted.value = false
        }
    }

    internal fun cancelTalkWish() {
        talkWish?.cancel()
        talkWish = null
        talkWanted.value = false
    }

    val projects = ProjectStore(commands, scope)
    val people = PeopleStore(commands)
    val sharing = SharingApprovals(commands)
    val dosi = DosiStore(commands, scope)
    internal var incomingShare by mutableStateOf<IncomingShare?>(null)
        private set

    internal fun receiveShare(intent: Intent, grantedByCaller: (Uri) -> Boolean): Int? {
        val current = account.state.value
        val owner = when {
            current.isReady -> current.userId
            !current.authResolved -> current.userId ?: preferences.lastAccount
            else -> null
        }
        if (owner == null) return R.string.share_sign_in
        if (incomingShare != null) return R.string.share_pending
        incomingShare = try {
            IncomingShare.read(application, intent, owner, grantedByCaller)
        } catch (_: IncomingShare.TextTooLong) {
            return R.string.share_text_too_long
        } catch (_: RuntimeException) {
            return R.string.share_unreadable
        }
        return null
    }

    internal fun consumeShare(share: IncomingShare) {
        if (incomingShare === share) {
            incomingShare = null
            share.released.complete(Unit)
        }
    }

    internal fun dismissShare(share: IncomingShare) = consumeShare(share)

    internal fun closeDosiDraft() {
        incomingShare?.let(::dismissShare)
        if (!dosi.draft.sending) dosi.clearDraft()
    }

    internal fun refreshShareShortcuts() {
        val current = account.state.value
        ShareShortcuts.update(
            context = application,
            scope = scope,
            signedIn = current.isReady,
            locked = preferences.state.value.lock,
            dosiAvailable = dosi.state.value.computer(current) != null,
            sessions = sessions.state.value.sessions
        )
    }
    internal val dosiTalk = DosiTalk(application, commands, scope, ::notify).also { it.changed = ::talkChanged }

    internal fun startDosiTalk(device: String) {
        if (!inFront || lock.locked.value || !dosiTalk.available || !dosiTalk.permitted) return
        val computer = dosi.state.value.talkComputer(account.state.value) ?: return
        if (computer.device != device) return
        val names = listOf("Dosi", "Kodosi") +
            sessions.state.value.sessions.filter { !it.hidden }.map { it.name } +
            projects.state.value.projects.map { it.name }
        dosiTalk.start(computer, names)
    }

    private fun checkDosiTalkAccess() {
        val computer = dosiTalk.computer ?: return
        if (!dosi.state.value.mayContinueTalk(account.state.value, computer)) dosiTalk.end()
    }

    val canvas = CanvasStore(commands, words, scope)
    val video = VideoPipes(
        commands,
        wifi = StreamingWifi(application),
        power = application.getSystemService(PowerManager::class.java)
    )
    private val launchers = mutableMapOf<String, Launcher>()

    private val terminals = HashSet<TerminalConnection>()
    private val keptTerminals = LinkedHashMap<String, TerminalConnection>()
    internal val documents = DocumentPages(application, canvas, scope, ::notify)
    internal val notes = NotesPages(application, commands, scope)
    val lock = AppLock(preferences)
    val phase: StateFlow<Phase>
        field = MutableStateFlow<Phase>(Phase.Launching)
    val notices: SharedFlow<String>
        field = MutableSharedFlow<String>(extraBufferCapacity = 8)
    private var runtime: RuntimeHandle? = null
    private var consuming: Job? = null
    private var stopping: Job? = null
    private var accountKnown = false
    private var accountEpoch = 0L
    private var inFront = false
    private var channelLanguage = AppLanguage.tag(application)
    private val network = NetworkWatch(application) { networkChanged() }

    init {
        scope.launch(Dispatchers.IO) { SentFiles.keep(application) }
        commands.onFailure = ::notify
        account.notify = ::notify
        canvas.unreadableChatFrame = RuntimeEventFaults()::unreadableChatFrame
        scope.launch {
            combine(deviceJoin, account.state) { code, state -> code?.let { it to state.stage } }
                .filterNotNull()
                .collect { (code, stage) ->
                    if (account.joinDevice(code) || stage == SignInStage.SignedIn) deviceJoin.value = null
                }
        }
    }

    fun start() {
        if (runtime != null || phase.value is Phase.Failed) return
        val handle = RuntimeHandle(video)
        runtime = handle
        val previous = stopping
        consuming = scope.launch {
            previous?.join()
            val outcome = withContext(Dispatchers.IO) {
                try {
                    RuntimeEnvironment.install(application)
                } catch (failure: Exception) {
                    return@withContext RuntimeHandle.Start.Failed(words.storage)
                }
                handle.start(application, AppLanguage.tag(application))
            }
            when (outcome) {
                RuntimeHandle.Start.Started -> {
                    commands.transport = handle::send
                    video.runtime = handle
                    dosiTalk.runtime = handle
                    consume(handle)
                }

                RuntimeHandle.Start.Incompatible -> fail(words.damaged)

                is RuntimeHandle.Start.Failed -> fail(outcome.message ?: words.couldNotStart)
            }
        }
    }

    fun retry() {
        stop()
        phase.value = Phase.Launching
        accountKnown = false
        accountEpoch = 0
        commands.setAccount(null, 0)
        resetStores(null)
        start()
    }

    fun present(inFront: Boolean) {
        notifications.foreground = inFront
        if (this.inFront == inFront) return
        this.inFront = inFront
        network.watch(awake)
        reportPresence()
        reportLifecycle()
    }

    internal val isInFront: Boolean get() = inFront

    private val awake: Boolean get() = inFront || dosiTalk.phase != DosiTalk.Phase.OFF

    private fun talkChanged() {
        network.watch(awake)
        reportLifecycle()
    }

    private fun reportPresence() {
        if (phase.value != Phase.Ready) return
        commands.perform("app.presence", fields("state" to if (inFront) "kodosi" else "away"))
    }

    private fun reportLifecycle() {
        if (phase.value != Phase.Ready) return
        commands.perform("app.lifecycle", fields("state" to if (awake) "foreground" else "background"))
    }

    private fun networkChanged() {
        if (phase.value != Phase.Ready) return
        commands.perform("app.network")
    }

    fun languageChanged() {
        val current = AppLanguage.tag(application)
        if (runtime != null) RuntimeHandle.setLanguage(current)
        if (current != channelLanguage) {
            channelLanguage = current
            notifications.ensureChannels()
            DosiTalkService.ensureChannel(application)
        }
        DosiTalkStartActivity.offer(application, dosiTalk.available)
    }

    fun refresh() {
        if (phase.value != Phase.Ready) return
        sessions.list()
        if (account.state.value.userId == null) return
        commands.perform("auth.refresh")
        commands.perform("devices.refresh")
        people.refresh()
        projects.refresh()
    }

    fun updatePush(force: Boolean = false, registered: String? = null): Long? {
        val current = account.state.value
        if (!current.authResolved) return null
        if (!preferences.state.value.notifications) notifications.dismiss()
        val user = current.userId.takeIf { current.isReady }
        notifications.account(user)
        if (!FirebaseConfiguration.available) return null
        return push.update(user, commands.accountEpoch, notifications.allowed, force, registered)
    }

    internal suspend fun synchronizePush(): Boolean = withContext(Dispatchers.Main) {
        if (phase.value is Phase.Failed) retry() else start()
        refresh()
        withTimeoutOrNull(45_000) {
            val restored = combine(phase, account.state) { phase, account ->
                when {
                    phase is Phase.Failed -> false
                    account.authResolved -> true
                    else -> null
                }
            }.filterNotNull().first()
            if (!restored) return@withTimeoutOrNull false
            updatePush(force = true)?.let { push.await(it) } ?: true
        } ?: false
    }

    fun connection(sessionId: String): TerminalConnection? {
        val handle = runtime ?: return null
        val connection = keptTerminals.remove(sessionId)
            ?: TerminalConnection(sessionId, handle, commands, sessions, scope, words)
        terminals += connection
        return connection
    }

    fun keep(connection: TerminalConnection) {
        if (connection !in terminals) {
            connection.close()
            return
        }
        connection.park()
        keptTerminals.remove(connection.sessionId)?.let(::release)
        keptTerminals[connection.sessionId] = connection
        releaseKeptTerminalsOfChangedSessions()
        while (keptTerminals.size > KEPT_TERMINALS) keptTerminals.remove(keptTerminals.keys.first())?.let(::release)
    }

    fun releaseKeptTerminals() {
        keptTerminals.values.forEach(::release)
        keptTerminals.clear()
    }

    private fun releaseKeptTerminalsOfChangedSessions() {
        keptTerminals.values.removeAll { connection ->
            val session = sessions.session(connection.sessionId)
            val gone = session == null || !connection.keepsScreenOf(session)
            if (gone) release(connection)
            gone
        }
    }

    private fun release(connection: TerminalConnection) {
        terminals -= connection
        connection.close()
    }

    fun launcher(computer: String): Launcher = launchers.getOrPut(computer) { Launcher(commands, computer) }

    suspend fun resolve(target: SessionTarget): RuntimeSession? {
        fun shown() = sessions.notificationTarget(target.id)
            ?.takeIf { account.state.value.isReady && account.state.value.userId == target.account }
        if (!account.state.value.isReady || account.state.value.userId != target.account) return null
        shown()?.let { return it }
        try {
            commands.request("session.list")
        } catch (_: RuntimeFailure) {
            return null
        }
        return shown()
    }

    private suspend fun consume(handle: RuntimeHandle) {
        val faults = RuntimeEventFaults()
        flow { while (true) emit(handle.events.next() ?: break) }
            .buffer(Channel.RENDEZVOUS)
            .flowOn(Dispatchers.Default)
            .collect { arrival ->
                when (arrival) {
                    is RuntimeEventInbox.Arrival.Event -> try {
                        receive(arrival.event)
                    } catch (failure: IllegalArgumentException) {
                        faults.unreadable(arrival.event.type, failure.message.orEmpty())
                    }

                    is RuntimeEventInbox.Arrival.Unreadable -> faults.unreadable(null, arrival.reason)

                    is RuntimeEventInbox.Arrival.Behind -> {
                        faults.behind(arrival.events, arrival.bytes)
                        catchUp()
                    }
                }
            }
    }

    private fun catchUp() {
        commands.abandonPending()
        speech.interruptStreams()
        canvas.renewPipes()
        video.renewPipes()
        notes.renewAfterLoss()
        sharing.reset()
        commands.send("app.resync")
    }

    private fun acceptAccount(event: RuntimeEvent): Boolean {
        val establishes = event.type in setOf("auth.ready", "auth.required", "system.ready")
        if (!accountKnown || event.accountEpoch > accountEpoch) {
            if (!establishes) return false
            val restoring = !accountKnown && event.type == "system.ready" && event.accountUserId == null
            accountKnown = true
            accountEpoch = event.accountEpoch
            if (event.type != "system.ready" || event.accountUserId != null) preferences.account(event.accountUserId)
            resetStores(event.accountUserId, restoring)
            commands.setAccount(event.accountUserId, event.accountEpoch)
        }
        return event.accountEpoch == accountEpoch && event.accountUserId == account.state.value.userId
    }

    private fun resetStores(userId: String?, restoring: Boolean = false) {
        speech.reset()
        DosiTalkStartActivity.offer(application, dosiTalk.available)
        if (!restoring) incomingShare?.takeIf { it.account != userId }?.let(::dismissShare)
        releaseKeptTerminals()
        terminals.clear()
        if (account.state.value.userId != null) cancelTalkWish()
        dosiTalk.end()
        account.reset(userId)
        sessions.reset()
        launchers.clear()
        notificationJob?.cancel()
        notificationJob = scope.launch(notificationIo) { notifications.reset() }
        projects.reset(userId)
        people.reset()
        sharing.reset()
        dosi.reset()
        MessageReader.stop()
        documents.reset()
        canvas.reset()
        video.reset()
    }

    fun receive(event: RuntimeEvent) {
        if (event.type.startsWith("notes.")) {
            notes.receive(event)
            return
        }
        if (!acceptAccount(event)) return
        val delivery = commands.receive(event)
        if (event.type.endsWith(".error")) {
            sessions.absorb(event)
            if (event.type == "document.error") canvas.receive(event)
            if (delivery != CommandSink.Delivery.APP) return
            if (event.failedQuietly || event.refused) return
            val message = event.string("message") ?: words.didNotWork
            if (event.type == "auth.error" && !account.state.value.authResolved) {
                fail(message)
            } else if (!account.absorb(event, message)) {
                notify(message)
            }
            return
        }
        when (event.type.substringBefore('.')) {
            "system" -> if (event.type == "system.ready") {
                speech.interruptStreams()
                phase.value = Phase.Ready
                reportPresence()
                reportLifecycle()
                sessions.reportVisible()
                refresh()
            }

            "auth" -> {
                account.receiveAuth(event)
                if (event.type == "auth.required") cancelTalkWish()
                checkDosiTalkAccess()
                if (incomingShare != null &&
                    (event.type == "auth.required" || (event.type == "auth.ready" && !account.state.value.isReady))
                ) {
                    incomingShare?.let(::dismissShare)
                    notify(application.getString(R.string.share_sign_in))
                }
                refreshShareShortcuts()
                updatePush(force = event.type == "auth.ready")
                if (event.type == "auth.ready" || event.type == "auth.required") sessions.list()
                if (event.type == "auth.ready") {
                    commands.perform("devices.refresh")
                    people.refresh()
                    projects.refresh()
                }
            }

            "devices" -> {
                account.receiveDevices(event)
                if (event.type == "devices.list") checkDosiTalkAccess()
                refreshShareShortcuts()
                updatePush()
            }

            "connection" -> account.receiveConnection(event)

            "power" -> account.receivePower(event)

            "sessions", "session" -> {
                if (event.type == "session.file" && event.string("state") == "failed") {
                    notify(event.string("message") ?: words.didNotWork)
                }
                sessions.receive(event)
                releaseKeptTerminalsOfChangedSessions()
                observeCanvases()
                refreshShareShortcuts()
                val observedSessions = sessions.state.value.sessions
                val observedUser = account.state.value.userId.takeIf { account.state.value.isReady }
                notificationJob?.cancel()
                notificationJob = scope.launch(notificationIo) {
                    notifications.observe(observedSessions, observedUser)
                }
            }

            "friends" -> people.receive(event)

            "sharing" -> sharing.receive(event)

            "project", "projects" -> projects.receive(event)

            "dosi" -> {
                dosi.receive(event)
                if (event.type == "dosi.canvases") observeCanvases()
                if (event.type == "dosi.snapshot") {
                    checkDosiTalkAccess()
                    refreshShareShortcuts()
                }
            }

            "talk" -> dosiTalk.receive(event)

            "speech" -> {
                speech.receive(event)
                if (event.type == "speech.state") DosiTalkStartActivity.offer(application, dosiTalk.available)
            }

            "document" -> {
                canvas.receive(event)
                video.receive(event)
            }
        }
    }

    private fun observeCanvases() {
        val shown = sessions.state.value.sessions + dosi.state.value.canvases
        canvas.observe(shown)
        video.keep(shown)
    }

    fun canvasSession(id: String): RuntimeSession? =
        sessions.session(id) ?: dosi.state.value.canvases.firstOrNull { it.id == id }

    private fun fail(message: String) {
        if (phase.value == Phase.Failed(message)) return
        incomingShare?.let(::dismissShare)
        stop()
        phase.value = Phase.Failed(message)
    }

    private val notificationIo = Dispatchers.IO.limitedParallelism(1)
    private var notificationJob: Job? = null

    private fun stop() {
        notificationJob?.cancel()
        notificationJob = null
        releaseKeptTerminals()
        terminals.clear()
        cancelTalkWish()
        dosiTalk.end()
        dosiTalk.runtime = null
        speech.reset()
        DosiTalkStartActivity.offer(application, dosiTalk.available)
        MessageReader.stop()
        documents.reset()
        canvas.reset()
        video.reset()
        notes.reset()
        commands.cancelPending()
        commands.transport = null
        video.runtime = null
        val handle = runtime ?: return
        runtime = null
        val consumer = consuming
        consuming = null
        consumer?.cancel()
        val previous = stopping
        stopping = scope.launch(Dispatchers.IO) {
            previous?.join()
            consumer?.join()
            handle.stop()
        }
    }

    fun notify(message: String) {
        if (message.isNotEmpty()) notices.tryEmit(message)
    }

    suspend fun runAction(work: suspend () -> Unit) {
        try {
            work()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Refused) {
        } catch (failure: Exception) {
            notify(failure.localizedMessage ?: words.didNotWork)
        }
    }
}
