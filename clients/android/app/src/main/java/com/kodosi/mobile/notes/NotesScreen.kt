package com.kodosi.mobile.notes

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.launcher.NewSessionRequest
import com.kodosi.mobile.launcher.NewSessionSheet
import com.kodosi.mobile.people.LocalReport
import com.kodosi.mobile.people.ReportTarget
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.shareText

/** Opens the notebook from a page that has no place for it. */
@Composable
fun NotesKey(open: () -> Unit) {
    KodosiTextButton(open) {
        AppIcon(AppSymbol.NOTES, tint = KodosiTheme.colors.inkMuted)
        Spacer(Modifier.width(6.dp))
        Text(stringResource(R.string.notes))
    }
}

/** The notebook of this device. [showChat] shows a session, or Dosi without one, for a person who is signed in. */
@Composable
fun NotesScreen(model: AppModel, showChat: ((session: String?) -> Unit)? = null, lower: () -> Unit) {
    val title = stringResource(R.string.notes)
    val colors = KodosiTheme.colors
    val notebook by model.notes.notebook.collectAsStateWithLifecycle()
    Box(Modifier.fillMaxSize().background(colors.surface).safeDrawingPadding().semantics { paneTitle = title }) {
        key(notebook) {
            remember { model.notes.open() }?.let { Notebook(model, it, showChat, lower) }
        }
    }
}

@Composable
private fun Notebook(model: AppModel, page: NotesPage, showChat: ((String?) -> Unit)?, lower: () -> Unit) {
    val context = LocalContext.current
    val links = LocalLinkOpener.current
    val dialogs = rememberNotesDialogs(model)
    val report = LocalReport.current
    var starting by remember { mutableStateOf(false) }
    SideEffect {
        page.actions = NotesActions(
            lower = lower,
            openChat = showChat?.let { show ->
                { session ->
                    val there =
                        if (session ==
                            null
                        ) {
                            model.dosi.state.value.status.on
                        } else {
                            model.sessions.session(session) != null
                        }
                    if (there) show(session)
                    there
                }
            },
            reportSketch = showChat?.let { { report(ReportTarget.Sketch) } },
            newSession = showChat?.let { { starting = true } },
            share = context::shareText,
            openUrl = links::open,
            dialogs = dialogs
        )
    }
    DisposableEffect(page) {
        page.bind(context)
        onDispose { page.leave() }
    }
    LifecycleStartEffect(page) {
        page.show()
        onStopOrDispose { page.hide() }
    }
    BackHandler(page.hasOverlay) { page.dismiss() }
    InkPageView(page)
    // The page finds the new session by itself.
    if (starting) NewSessionSheet(model, NewSessionRequest(chatOnly = true), dismiss = { starting = false }) {}
}

/** Shows a page with the pen that writes on it, or that it stopped. */
@Composable
internal fun InkPageView(page: InkPage) {
    if (page.stopped || page.problem != null) return PageStopped(page::retry)
    val colors = KodosiTheme.colors
    val still = reducedMotion()
    val displayDensity = LocalResources.current.displayMetrics.density
    val textScale = with(LocalDensity.current) { fontScale * (density / displayDensity) }
    key(page.web) {
        AndroidView(
            factory = { context -> if (page.stylus) InkLayer(context, page.web, page) else page.web },
            modifier = Modifier.fillMaxSize(),
            update = {
                page.paper = colors.paper
                page.textScale = textScale
                page.restyle(colors, still)
            }
        )
    }
}

@Composable
private fun PageStopped(retry: () -> Unit) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Column(
            Modifier.padding(24.dp)
                .raised(KodosiTheme.colors, RoundedCornerShape(Radius.sheet), elevation = Elevation.FLOATING)
                .padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp)
        ) {
            ErrorNote(stringResource(R.string.did_not_work))
            KodosiTextButton(stringResource(R.string.try_again), onClick = retry)
        }
    }
}
