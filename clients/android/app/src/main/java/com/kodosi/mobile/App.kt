package com.kodosi.mobile

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.chat.prose.LocalChatProse
import com.kodosi.mobile.notes.NotesKey
import com.kodosi.mobile.notes.NotesScreen
import com.kodosi.mobile.onboarding.OnboardingScreen
import com.kodosi.mobile.people.Reports
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiNotice
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LinkActions
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.Wordmark
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.groundBackdrop
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

@Composable
fun App(model: AppModel, openSignIn: (String) -> Unit) {
    val colors = KodosiTheme.colors
    val phase by model.phase.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val notices = remember { SnackbarHostState() }
    LaunchedEffect(model) {
        model.notices.collectLatest { message ->
            notices.currentSnackbarData?.dismiss()
            notices.showSnackbar(message)
        }
    }
    val locked by model.lock.locked.collectAsStateWithLifecycle()
    val notebook by model.notes.notebook.collectAsStateWithLifecycle()
    var notesShown by rememberSaveable { mutableStateOf(false) }
    val target by model.sessionTarget.collectAsStateWithLifecycle()
    val share = model.shares.current
    LaunchedEffect(target, share) { if (target != null || share != null) notesShown = false }
    val openNotes = { notesShown = true }.takeIf { notebook != null }
    val home = rememberSaveableStateHolder()
    var previousUser by rememberSaveable { mutableStateOf(account.userId) }
    SideEffect(account.userId, account.settled) {
        if (account.settled && previousUser != account.userId) {
            previousUser?.let(home::removeState)
            previousUser = account.userId
        }
    }
    LinkActions {
        Box(Modifier.fillMaxSize().groundBackdrop(colors)) {
            val waitsFor = account.signIn.message
            val stage = when (val current = phase) {
                AppModel.Phase.Launching -> Stage.Launch

                is AppModel.Phase.Failed -> Stage.Failure(current.message)

                AppModel.Phase.Ready -> when {
                    locked -> Stage.Locked
                    account.isReady -> Stage.Home(account.userId.orEmpty())
                    account.settled -> Stage.Onboarding
                    waitsFor != null -> Stage.Failure(waitsFor, update = model.updateRequired, restores = true)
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

                    is Stage.Failure -> Failure(
                        shown.message,
                        retry = if (shown.restores) model.account::retryConnection else model::retry,
                        update = shown.update,
                        notes = openNotes
                    )

                    Stage.Locked -> Locked(model)

                    is Stage.Home -> if (!locked && account.isReady && account.userId == shown.userId) {
                        home.SaveableStateProvider(shown.userId) {
                            Reports(model) {
                                CompositionLocalProvider(LocalChatProse provides model.chats.prose) { Home(model) }
                            }
                        }
                    }

                    Stage.Onboarding -> OnboardingScreen(model.account, openSignIn, openNotes)
                }
            }
            if (notesShown && notebook != null && !locked && phase == AppModel.Phase.Ready) {
                BackHandler { notesShown = false }
                NotesScreen(model) { notesShown = false }
            }
            if (model.updateRequired && (stage is Stage.Home || stage == Stage.Onboarding)) {
                UpdateNotice(Modifier.align(Alignment.TopCenter).statusBarsPadding())
            }
            SnackbarHost(notices, Modifier.align(Alignment.BottomCenter).navigationBarsPadding()) { KodosiNotice(it) }
        }
    }
}

@Composable
private fun UpdateNotice(modifier: Modifier) {
    val context = LocalContext.current
    val links = LocalLinkOpener.current
    val message = stringResource(R.string.account_restore_update_required)
    val action = stringResource(R.string.update)
    val notice = remember { SnackbarHostState() }
    var dismissed by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(message, action) {
        if (dismissed) return@LaunchedEffect
        val result = notice.showSnackbar(message, action, withDismissAction = true)
        dismissed = true
        if (result == SnackbarResult.ActionPerformed) links.open(updatePage(context))
    }
    SnackbarHost(notice, modifier) { KodosiNotice(it) }
}

private sealed class Stage(val key: String) {
    data object Launch : Stage("launch")

    /** `restores` says that only the saved sign-in waits for something. */
    data class Failure(val message: String, val update: Boolean = false, val restores: Boolean = false) :
        Stage("failure")

    data object Locked : Stage("locked")

    data class Home(val userId: String) : Stage("home")

    data object Onboarding : Stage("onboarding")
}

@Composable
private fun Locked(model: AppModel) {
    val activity = LocalActivity.current ?: return
    val scope = rememberCoroutineScope()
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
private fun Failure(message: String, retry: () -> Unit, update: Boolean = false, notes: (() -> Unit)? = null) {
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
            KodosiTextButton(stringResource(R.string.try_again), onClick = retry)
        } else {
            KodosiButton(stringResource(R.string.try_again), onClick = retry)
        }
        notes?.let { NotesKey(it) }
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
