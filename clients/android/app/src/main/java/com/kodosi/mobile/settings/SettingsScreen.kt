package com.kodosi.mobile.settings

import android.icu.text.ListFormatter
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.BarLayout
import com.kodosi.mobile.BuildConfig
import com.kodosi.mobile.Place
import com.kodosi.mobile.R
import com.kodosi.mobile.RestPlaces
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.account.AppLock
import com.kodosi.mobile.dosi.DosiSettings
import com.kodosi.mobile.notifications.FirebaseConfiguration
import com.kodosi.mobile.terminal.TerminalPreview
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.CountBadge
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.PersonAvatar
import com.kodosi.mobile.ui.PullToLoad
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.SwitchRow
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.WhileResumed
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.rememberLocalNetworkPermission
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

@Composable
internal fun SettingsScreen(
    model: AppModel,
    back: (() -> Unit)?,
    narrow: Boolean,
    rest: List<Place>,
    count: (Place) -> Int,
    open: (Place) -> Unit,
    friends: () -> Unit,
    licenses: () -> Unit,
    computer: (String) -> Unit
) {
    val account by model.account.state.collectAsStateWithLifecycle()
    val dosi = model.dosi.state.collectAsStateWithLifecycle()
    val dosiOn by remember { derivedStateOf { dosi.value.status.on } }
    var dosiSettings by remember { mutableStateOf(false) }
    val people by model.people.state.collectAsStateWithLifecycle()
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val launchers = account.computers.map { model.launcher(it.deviceId) }
    val launched = launchers.map { launcher ->
        key(launcher.computer) { launcher.state.collectAsStateWithLifecycle().value }
    }
    var signOut by remember { mutableStateOf(false) }
    var delete by remember { mutableStateOf(false) }
    val asks = remember(account.userId) { DeviceAsks() }
    val links = LocalLinkOpener.current
    val localNetwork = rememberLocalNetworkPermission(model.preferences)
    // Without an answer the page shows nothing of that computer's agents.
    WhileResumed(launchers) { coroutineScope { launchers.forEach { launch { it.look() } } } }
    val deletionPage = account.signIn.deletion?.address
    SideEffect(deletionPage) { if (deletionPage != null && model.account.opens(deletionPage)) links.open(deletionPage) }
    if (dosiSettings) DosiSettings(model) { dosiSettings = false }
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        PageHeader(stringResource(R.string.settings), back)
        PullToLoad(model.account::refreshDevices, Modifier.weight(1f).widthIn(max = 760.dp)) {
            LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(22.dp)
            ) {
                item { AccountCard(account.signIn.displayName) { signOut = true } }
                if (rest.isNotEmpty()) {
                    item { RestPlaces(rest, count, open) }
                }
                item {
                    ListGroup {
                        ListButton(friends) {
                            ListLine(stringResource(R.string.friends), leading = {
                                IconTile(AppSymbol.FRIENDS, TileTint.blue)
                            }) {
                                if (people.incoming.isNotEmpty()) {
                                    CountBadge(people.incoming.size)
                                }
                                RowArrow()
                            }
                        }
                    }
                }
                item { DeviceList(model, account, asks, computer) }
                item { RecoveryKeySettings(model, account, asks) }
                item { AppearanceSettings(model, preferences) }
                item { TerminalPreview(preferences.textSize) }
                item { SessionSettings(model, preferences) }
                if (launched.any { state -> state.agents.any { it.chat } }) {
                    item { AgentViews(model, launchers, launched) }
                }
                if (account.isReady) {
                    item { key(account.userId) { SpeechSettings(model.speech) } }
                }
                item {
                    ListGroup {
                        SwitchRow(
                            stringResource(R.string.use_dosi),
                            dosiOn,
                            model.dosi::use,
                            leading = { IconTile(AppSymbol.DOSI, TileTint.orange) },
                            subtitle = stringResource(R.string.dosi_about)
                        )
                        if (dosiOn) {
                            ListButton({ dosiSettings = true }) {
                                ListLine(stringResource(R.string.dosi_settings), leading = {
                                    IconTile(AppSymbol.SETTINGS, TileTint.graphite)
                                }) { RowArrow() }
                            }
                        }
                    }
                }
                item { LockSettings(model, preferences.lock) }
                item { DocumentSettings(model, preferences) }
                if (narrow) {
                    item {
                        ListGroup(title = stringResource(R.string.next_to_sessions)) {
                            BarKeys(BarLayout.of(preferences.barLayout), dosiOn) { next ->
                                model.preferences.update { it.copy(barLayout = next.saved) }
                            }
                        }
                    }
                }
                item { LanguageSettings() }
                if (FirebaseConfiguration.available) {
                    item { NotificationSettings(model, preferences) }
                }
                if (localNetwork != null) {
                    item { LocalNetworkSettings(model, localNetwork) }
                }
                item { AboutSettings(licenses) }
                item {
                    if (account.signIn.deletion != null) {
                        ListGroup {
                            ListLine(stringResource(R.string.confirm_account_deletion), leading = {
                                IconTile(AppSymbol.TRASH, TileTint.red)
                            }) {
                                KodosiTextButton(
                                    stringResource(R.string.cancel),
                                    onClick = model.account::cancelDeletion
                                )
                            }
                        }
                    } else {
                        KodosiTextButton(stringResource(R.string.delete_account), danger = true) { delete = true }
                    }
                }
            }
        }
    }
    if (signOut) {
        ConfirmDialog(
            stringResource(R.string.sign_out_title),
            stringResource(R.string.sign_out_message),
            stringResource(R.string.sign_out),
            { signOut = false },
            destructive = true,
            confirm = model.account::signOut
        )
    }
    if (delete) DeleteAccountDialog(model, account) { delete = false }
    DeviceQuestions(model, account, asks)
}

@Composable
private fun DeleteAccountDialog(model: AppModel, account: AccountState, close: () -> Unit) {
    val projects by model.projects.state.collectAsStateWithLifecycle()
    val owned = projects.projects.filter { it.ownerUserId == account.userId }.map { it.name }
    val closes = if (owned.isEmpty()) {
        null
    } else {
        stringResource(R.string.delete_account_projects, ListFormatter.getInstance().format(owned))
    }
    ConfirmDialog(
        stringResource(R.string.delete_account_title),
        listOfNotNull(
            stringResource(R.string.delete_account_message),
            closes,
            stringResource(R.string.delete_account_notes),
            stringResource(R.string.delete_account_sessions)
        ).joinToString("\n\n"),
        stringResource(R.string.delete_account),
        close,
        destructive = true,
        confirm = model.account::deleteAccount
    )
}

/** Who is signed in, and the way out. */
@Composable
private fun AccountCard(displayName: String?, signOut: () -> Unit) {
    val colors = KodosiTheme.colors
    val name = displayName ?: stringResource(R.string.you)
    FlowRow(
        Modifier.fillMaxWidth().raised(colors, RoundedCornerShape(18.dp)).padding(16.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalArrangement = Arrangement.spacedBy(14.dp),
        itemVerticalAlignment = Alignment.CenterVertically
    ) {
        SpacedRow(14.dp) {
            PersonAvatar(name, own = true, size = 52.dp)
            Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(name, style = KodosiType.title, color = colors.ink, maxLines = 2)
                SpacedRow(5.dp) {
                    AppIcon(AppSymbol.LOCK, Modifier.size(11.dp), solid = true)
                    Text(
                        stringResource(R.string.encrypted_end_to_end),
                        style = KodosiType.footnote,
                        color = colors.inkMuted
                    )
                }
            }
        }
        KodosiButton(stringResource(R.string.sign_out), signOut, kind = ButtonKind.SECONDARY, size = ButtonSize.SMALL)
    }
}

/** The lock of the app, where the device has a lock of its own. */
@Composable
private fun LockSettings(model: AppModel, locks: Boolean) {
    val activity = LocalActivity.current ?: return
    val scope = rememberCoroutineScope()
    var canLock by remember { mutableStateOf(AppLock.canLock(activity)) }
    LifecycleResumeEffect(Unit) {
        canLock = AppLock.canLock(activity)
        onPauseOrDispose {}
    }
    ListGroup(title = stringResource(R.string.privacy)) {
        SwitchRow(
            stringResource(R.string.app_lock),
            locks && canLock,
            { on -> scope.launch { model.lock.enable(activity, on) } },
            leading = { IconTile(AppSymbol.LOCK, TileTint.green) },
            subtitle = stringResource(if (canLock) R.string.app_lock_message else R.string.set_device_lock),
            enabled = canLock
        )
    }
}

/** The version, the licences and the pages of Kodosi on the web. */
@Composable
private fun AboutSettings(licenses: () -> Unit) {
    val links = LocalLinkOpener.current
    ListGroup(title = stringResource(R.string.about)) {
        ListLine(stringResource(R.string.version), leading = { IconTile(AppSymbol.ABOUT, TileTint.blue) }) {
            Text(BuildConfig.VERSION_NAME, style = KodosiType.body, color = KodosiTheme.colors.inkMuted)
        }
        ListButton(licenses) {
            ListLine(stringResource(R.string.licenses), leading = { IconTile(AppSymbol.FILE, TileTint.graphite) }) {
                RowArrow()
            }
        }
        listOf(
            Triple(R.string.privacy_policy, AppSymbol.SHIELD_LOCK, "https://kodosi.com/privacy"),
            Triple(R.string.terms_of_use, AppSymbol.TEXT, "https://kodosi.com/terms"),
            Triple(R.string.support, AppSymbol.SUPPORT, "https://kodosi.com/support")
        ).forEachIndexed { index, (label, symbol, address) ->
            ListButton({ links.open(address) }) {
                ListLine(stringResource(label), leading = {
                    IconTile(symbol, listOf(TileTint.teal, TileTint.purple, TileTint.orange)[index])
                }) {
                    RowArrow()
                }
            }
        }
    }
}
