package com.kodosi.mobile.sessions

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.compactIme
import kotlinx.coroutines.CancellationException

@Composable
internal fun FolderChoices(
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
    var request by remember { mutableStateOf<String?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    val fallback = stringResource(R.string.did_not_work)
    val focus = LocalFocusManager.current
    val colors = KodosiTheme.colors
    fun navigate(path: String) {
        if (request != null) return
        focus.clearFocus()
        request = path
    }

    LaunchedEffect(request) {
        val path = request ?: return@LaunchedEffect
        failure = null
        try {
            val next = open(path)
            previousChild = if (listing.parent == next.path) lastName(listing.path) else null
            opened = next
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            failure = error.localizedMessage ?: fallback
        } finally {
            if (request == path) request = null
        }
    }
    Column(Modifier.fillMaxSize().padding(horizontal = 20.dp)) {
        val short = compactIme()
        if (!recent && !short) Location(listing, request == null, ::navigate)
        failure?.let { ErrorNote(it) }
        key(listing.path) {
            val search = rememberTextFieldState()
            val items = if (recent) places.recent else listing.folders
            val query = search.text.toString().trim()
            val matches = if (query.isEmpty()) {
                items
            } else {
                val home = stringResource(R.string.home_folder)
                items.filter {
                    it.contains(query, ignoreCase = true) ||
                        (recent && places.shown(it).contains(query, ignoreCase = true)) ||
                        (recent && it == places.home && home.contains(query, ignoreCase = true))
                }
            }
            val first = previousChild?.let(items::indexOf)?.coerceAtLeast(0) ?: 0
            val list = rememberLazyListState(initialFirstVisibleItemIndex = first)
            LaunchedEffect(query) {
                if (query.isNotEmpty()) list.scrollToItem(0)
            }
            val results: @Composable () -> Unit = {
                LazyColumn(Modifier.fillMaxSize(), state = list) {
                    if (matches.isEmpty()) {
                        item {
                            Text(
                                stringResource(
                                    if (items.isEmpty()) R.string.no_subfolders else R.string.nothing_matches
                                ),
                                Modifier.padding(16.dp),
                                style = KodosiType.footnote,
                                color = colors.inkMuted
                            )
                        }
                    }
                    items(matches, key = { it }) { item ->
                        ListButton(
                            onClick = { if (recent) choose(item) else navigate(listing.child(item)) },
                            enabled = request == null,
                            modifier = Modifier.heightIn(min = 48.dp)
                        ) {
                            ListLine(
                                if (recent) places.name(item) else item,
                                subtitle = if (recent) places.shown(item) else null,
                                monoSubtitle = true,
                                leading = { AppIcon(AppSymbol.FOLDER, Modifier.size(20.dp)) }
                            ) {
                                if (!recent) {
                                    AppIcon(AppSymbol.FORWARD, Modifier.size(12.dp), tint = colors.inkFaint)
                                } else if (item == selected) {
                                    AppIcon(AppSymbol.CHECK, tint = colors.accentStrong)
                                }
                            }
                        }
                    }
                }
            }
            Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                val searchable = items.size > 7 || search.text.isNotEmpty()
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
        if (short) return@Column
        KodosiButton(
            onClick = { if (recent) browse() else choose(listing.path) },
            kind = if (recent) ButtonKind.SECONDARY else ButtonKind.PRIMARY,
            enabled = request == null,
            size = ButtonSize.LARGE,
            modifier = Modifier.fillMaxWidth().padding(vertical = 12.dp)
        ) {
            if (!recent) {
                if (request != null) {
                    KodosiSpinner(Modifier.padding(end = 7.dp).size(16.dp))
                } else {
                    AppIcon(AppSymbol.CHECK, Modifier.padding(end = 7.dp), tint = colors.onAccent)
                }
            }
            Text(
                if (recent) {
                    stringResource(R.string.browse_folders)
                } else {
                    stringResource(R.string.use_folder, listing.name(listing.path))
                },
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis
            )
        }
    }
}

@Composable
private fun FolderList.name(folder: String): String =
    if (folder == home) stringResource(R.string.home_folder) else lastName(folder)

@Composable
private fun Location(listing: FolderList, enabled: Boolean, up: (String) -> Unit) {
    val colors = KodosiTheme.colors
    Row(
        Modifier.fillMaxWidth().padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(
                listing.name(listing.path),
                style = KodosiType.headline,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis
            )
            Text(
                listing.shown(listing.path),
                style = KodosiType.mono,
                color = colors.inkMuted,
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis
            )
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
