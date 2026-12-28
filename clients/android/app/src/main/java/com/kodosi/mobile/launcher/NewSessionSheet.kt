package com.kodosi.mobile.launcher

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.Fading
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiSheet
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.WhileResumed
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.rememberLoading
import com.kodosi.mobile.ui.rememberWakeGate
import com.kodosi.mobile.ui.rememberWork

data class NewSessionRequest(
    val computer: String? = null,
    val folder: String? = null,
    val project: String? = null,
    val chatOnly: Boolean = false
)

/** What a person has chosen for a new session so far. */
@Stable
internal class NewSession(request: NewSessionRequest) {
    val chatOnly = request.chatOnly
    var computer by mutableStateOf(request.computer)
    var project by mutableStateOf(request.project)

    /** The folder that was picked on each computer. */
    private var folders by mutableStateOf(
        if (request.computer != null &&
            request.folder != null
        ) {
            mapOf(request.computer to request.folder)
        } else {
            emptyMap()
        }
    )

    private var defaults by mutableStateOf(emptyMap<Pair<String, String>, String?>())

    fun folder(computer: String, places: FolderList?): String? {
        val project = project
        if (project != null && !ready(computer)) return null
        return folders[computer] ?: project?.let { defaults[computer to it] } ?: places?.recent?.firstOrNull()
    }

    fun ready(computer: String): Boolean {
        val project = project ?: return true
        return computer in folders || (computer to project) in defaults
    }

    suspend fun loadFolder(launcher: Launcher) {
        val project = project ?: return
        if (ready(launcher.computer)) return
        val path = launcher.projectFolder(project)
        defaults += (launcher.computer to project) to path
    }

    fun choose(folder: String, computer: String) {
        folders += computer to folder
    }
}

internal enum class FolderPage { RECENTS, BROWSE }

private sealed interface LaunchStep {
    data object Offline : LaunchStep

    data object NoComputer : LaunchStep

    data class Away(val computer: String) : LaunchStep

    data class Folders(val launcher: Launcher) : LaunchStep

    data class Programs(val launcher: Launcher) : LaunchStep
}

@Composable
fun NewSessionSheet(model: AppModel, request: NewSessionRequest, dismiss: () -> Unit, started: (String) -> Unit) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val draft = remember(request) { NewSession(request) }
    val last = model.preferences.launchComputer
    SideEffect(account.computers) {
        val online = account.computers.map { it.deviceId }
        if (draft.computer == null) draft.computer = last.takeIf { it in online } ?: online.firstOrNull()
    }
    val chosen = account.computers.firstOrNull { it.deviceId == draft.computer }
    val launcher = chosen?.let { model.launcher(it.deviceId) }
    val launched = launcher?.state?.collectAsStateWithLifecycle()?.value
    val agent = launched?.agent?.agent
    WhileResumed(launcher, account.online, agent) {
        if (account.online) launcher?.look(models = agent, plan = agent)
    }
    val places = rememberLoading(launcher, account.online) { if (account.online) launcher?.folders() }
    val work = rememberWork()
    val projectFolder = rememberLoading(launcher, draft.project, account.online) {
        if (account.online && launcher != null) draft.loadFolder(launcher)
    }
    val wakeGate = rememberWakeGate(model.preferences)
    val wake: (String) -> Unit = { wakeGate { model.account.wakeComputer(it) } }
    val recent = launched?.folders?.recent
    fun choose(computer: String) {
        draft.computer = computer
        model.preferences.launchComputer = computer
    }
    var opened by remember(launcher) { mutableStateOf<FolderPage?>(null) }
    val page = if (opened == FolderPage.RECENTS && recent?.isEmpty() == true) FolderPage.BROWSE else opened
    fun back() {
        opened = FolderPage.RECENTS.takeIf { page == FolderPage.BROWSE && !recent.isNullOrEmpty() }
    }
    val short = compactIme()
    val step = when {
        !account.online -> LaunchStep.Offline
        launcher != null -> if (page == null) LaunchStep.Programs(launcher) else LaunchStep.Folders(launcher)
        else -> draft.computer?.let(LaunchStep::Away) ?: LaunchStep.NoComputer
    }
    KodosiSheet(dismiss, work.busy) { close ->
        BackHandler(page != null, ::back)
        Column(Modifier.fillMaxWidth().imePadding().fillMaxHeight(0.94f)) {
            if (!short) SheetHead(page, chosen?.label, ::back, !work.busy, close)
            Fading(step, Modifier.weight(1f), key = { it::class }) { shown ->
                when (shown) {
                    LaunchStep.Offline -> EmptyState(
                        stringResource(R.string.offline),
                        stringResource(R.string.session_opens_when_connection_back),
                        AppSymbol.COMPUTER
                    ) {
                        KodosiButton(stringResource(R.string.try_again), onClick = model.account::retryConnection)
                    }

                    LaunchStep.NoComputer -> NoComputer(account.asleep, wake)

                    is LaunchStep.Away -> Box(Modifier.fillMaxSize().padding(20.dp)) {
                        ListGroup {
                            ComputerPicker(account, shown.computer, !work.busy, wake, ::choose)
                        }
                    }

                    is LaunchStep.Folders -> FolderStep(
                        draft.folder(shown.launcher.computer, launched?.folders),
                        shown.launcher,
                        page == FolderPage.RECENTS,
                        places,
                        browse = { opened = FolderPage.BROWSE }
                    ) {
                        draft.choose(it, shown.launcher.computer)
                        opened = null
                    }

                    is LaunchStep.Programs -> ProgramStep(
                        model,
                        draft,
                        shown.launcher,
                        work,
                        short,
                        projectFolder,
                        openFolders = { opened = FolderPage.RECENTS },
                        computer = {
                            ComputerPicker(account, shown.launcher.computer, !work.busy, wake, ::choose)
                        }
                    ) { id ->
                        dismiss()
                        started(id)
                    }
                }
            }
        }
    }
}

/** The title of the page, with the way back from a page of folders. */
@Composable
internal fun SheetHead(page: FolderPage?, computer: String?, back: () -> Unit, canCancel: Boolean, cancel: () -> Unit) =
    SpacedRow(10.dp, Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp)) {
        Fading(page, Modifier.weight(1f), Alignment.CenterStart, key = { it != null }) { shown ->
            val title = when (shown) {
                null -> stringResource(R.string.new_session)
                FolderPage.RECENTS -> stringResource(R.string.recent_folders)
                FolderPage.BROWSE -> computer ?: stringResource(R.string.folder)
            }
            SpacedRow(10.dp) {
                if (shown != null) ActionIcon(AppSymbol.BACK, R.string.back, back)
                OneLine(title, KodosiType.title, KodosiTheme.colors.ink, cut = TextOverflow.MiddleEllipsis)
            }
        }
        KodosiTextButton(stringResource(R.string.cancel), enabled = canCancel, onClick = cancel)
    }

/** No computer is online: the ones that can be woken. */
@Composable
private fun NoComputer(asleep: List<ComputerPower>, wake: (String) -> Unit) = EmptyState(
    stringResource(R.string.no_computer),
    stringResource(R.string.no_computer_message),
    AppSymbol.COMPUTER
) {
    asleep.forEach {
        KodosiButton(
            wakeName(it),
            onClick = { wake(it.deviceId) },
            kind = ButtonKind.SECONDARY,
            enabled = !it.waking
        )
    }
}
