package com.kodosi.mobile.launcher

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.lastName
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.Loading
import com.kodosi.mobile.ui.OneLine
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.RowArrow
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.compactIme
import com.kodosi.mobile.ui.rememberWork

/** The page of the sheet with the folders of the computer, once it has said them. */
@Composable
internal fun FolderStep(
    selected: String?,
    launcher: Launcher,
    recent: Boolean,
    loading: Loading<Unit>,
    browse: () -> Unit,
    chosen: (String) -> Unit
) {
    val state by launcher.state.collectAsStateWithLifecycle()
    val places = state.folders
    val failure = loading.failure
    when {
        places != null -> FolderChoices(places, recent, selected, browse, launcher::folders, chosen)

        failure != null -> ErrorNote(failure, Modifier.padding(20.dp)) {
            KodosiTextButton(stringResource(R.string.try_again), onClick = loading::again)
        }

        else -> ProgressCaption(stringResource(R.string.loading), Modifier.padding(20.dp))
    }
}

@Composable
private fun FolderChoices(
    places: FolderList,
    recent: Boolean,
    selected: String?,
    browse: () -> Unit,
    open: suspend (String) -> FolderList,
    choose: (String) -> Unit
) = key(recent) {
    var opened by remember { mutableStateOf<FolderList?>(null) }
    val listing = opened ?: places
    var previousChild by remember { mutableStateOf<String?>(null) }
    val work = rememberWork()
    val focus = LocalFocusManager.current
    fun navigate(path: String) {
        focus.clearFocus()
        work.start {
            val next = open(path)
            previousChild = if (listing.parent == next.path) lastName(listing.path) else null
            opened = next
        }
    }
    Column(Modifier.fillMaxSize().padding(horizontal = 20.dp)) {
        val short = compactIme()
        if (!recent && !short) Location(listing, !work.busy, ::navigate)
        work.failure?.let { ErrorNote(it) }
        key(listing.path) {
            if (recent) {
                val home = stringResource(R.string.home_folder)
                FolderSearch(
                    places.recent,
                    first = 0,
                    short,
                    matches = { folder, query ->
                        folder.contains(query, ignoreCase = true) ||
                            places.shown(folder).contains(query, ignoreCase = true) ||
                            (folder == places.home && home.contains(query, ignoreCase = true))
                    }
                ) { folder ->
                    FolderRow(!work.busy, { choose(folder) }) {
                        RecentFolder(places, folder, chosen = folder == selected)
                    }
                }
            } else {
                FolderSearch(
                    listing.folders,
                    first = previousChild?.let(listing.folders::indexOf)?.coerceAtLeast(0) ?: 0,
                    short,
                    matches = { folder, query -> folder.contains(query, ignoreCase = true) }
                ) { folder ->
                    FolderRow(!work.busy, { navigate(listing.child(folder)) }) {
                        ListLine(folder, leading = { FolderIcon() }) { RowArrow() }
                    }
                }
            }
        }
        if (short) return@Column
        if (recent) {
            FolderKey(browse, ButtonKind.SECONDARY, !work.busy, stringResource(R.string.browse_folders))
        } else {
            val name = stringResource(R.string.use_folder, listing.name(listing.path))
            FolderKey({ choose(listing.path) }, ButtonKind.PRIMARY, !work.busy, name) {
                if (work.busy) {
                    KodosiSpinner(Modifier.padding(end = 7.dp).size(16.dp))
                } else {
                    AppIcon(AppSymbol.CHECK, Modifier.padding(end = 7.dp), tint = KodosiTheme.colors.onAccent)
                }
            }
        }
    }
}

/** Folders with a search above them. With a [short] screen, which the keyboard leaves, the search stands beside them. */
@Composable
private fun ColumnScope.FolderSearch(
    folders: List<String>,
    first: Int,
    short: Boolean,
    matches: (folder: String, query: String) -> Boolean,
    row: @Composable (String) -> Unit
) {
    val search = rememberTextFieldState()
    val query = search.text.toString().trim()
    val found = if (query.isEmpty()) folders else folders.filter { matches(it, query) }
    val list = rememberLazyListState(initialFirstVisibleItemIndex = first)
    LaunchedEffect(query) {
        if (query.isNotEmpty()) list.scrollToItem(0)
    }
    val results: @Composable () -> Unit = {
        LazyColumn(Modifier.fillMaxSize(), state = list) {
            if (found.isEmpty()) {
                item { NoFolders(if (folders.isEmpty()) R.string.no_subfolders else R.string.nothing_matches) }
            }
            items(found, key = { it }) { row(it) }
        }
    }
    val searchable = folders.size > 7 || search.text.isNotEmpty()
    Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        if (!short || searchable) {
            Column(Modifier.weight(1f)) {
                if (searchable) {
                    KodosiField(
                        search,
                        modifier = Modifier.fillMaxWidth().padding(vertical = if (short) 0.dp else 8.dp),
                        placeholder = stringResource(R.string.find_folder),
                        lineLimits = TextFieldLineLimits.SingleLine,
                        leading = { AppIcon(AppSymbol.SEARCH, Modifier.size(18.dp)) }
                    )
                }
                if (!short) results()
            }
        }
        if (short) Box(Modifier.weight(1f)) { results() }
    }
}

@Composable
private fun FolderRow(enabled: Boolean, press: () -> Unit, line: @Composable () -> Unit) =
    ListButton(onClick = press, enabled = enabled, modifier = Modifier.heightIn(min = 48.dp)) { line() }

@Composable
private fun FolderIcon() = AppIcon(AppSymbol.FOLDER, Modifier.size(20.dp))

@Composable
private fun NoFolders(words: Int) = Text(
    stringResource(words),
    Modifier.padding(16.dp),
    style = KodosiType.footnote,
    color = KodosiTheme.colors.inkMuted
)

@Composable
private fun RecentFolder(places: FolderList, folder: String, chosen: Boolean) = ListLine(
    places.name(folder),
    subtitle = places.shown(folder),
    monoSubtitle = true,
    leading = { FolderIcon() }
) {
    if (chosen) AppIcon(AppSymbol.CHECK, tint = KodosiTheme.colors.accentStrong)
}

/** The key under the list, which ends the step or leads to all folders. */
@Composable
private fun FolderKey(
    press: () -> Unit,
    kind: ButtonKind,
    enabled: Boolean,
    words: String,
    mark: @Composable () -> Unit = {}
) = KodosiButton(
    onClick = press,
    kind = kind,
    enabled = enabled,
    size = ButtonSize.LARGE,
    modifier = Modifier.fillMaxWidth().padding(vertical = 12.dp)
) {
    mark()
    Text(words, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
}

@Composable
fun FolderList.name(folder: String): String =
    if (folder == home) stringResource(R.string.home_folder) else lastName(folder)

@Composable
private fun Location(listing: FolderList, enabled: Boolean, up: (String) -> Unit) {
    val colors = KodosiTheme.colors
    SpacedRow(12.dp, Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            OneLine(listing.name(listing.path), KodosiType.headline, colors.ink, cut = TextOverflow.MiddleEllipsis)
            OneLine(listing.shown(listing.path), KodosiType.mono, colors.inkMuted, cut = TextOverflow.MiddleEllipsis)
        }
        listing.parent?.let { parent ->
            KodosiButton(
                onClick = { up(parent) },
                enabled = enabled,
                kind = ButtonKind.SECONDARY,
                modifier = Modifier.widthIn(max = 146.dp)
            ) {
                AppIcon(AppSymbol.ARROW_UP, Modifier.padding(end = 6.dp), stringResource(R.string.parent_folder))
                Text(
                    if (listing.path == listing.home) parent else listing.name(parent),
                    maxLines = 1,
                    overflow = TextOverflow.MiddleEllipsis
                )
            }
        }
    }
}
