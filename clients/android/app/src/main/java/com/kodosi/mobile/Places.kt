package com.kodosi.mobile

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.CountBadge
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.ListButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.PageHeader
import com.kodosi.mobile.ui.TileTint

/** A place of the app. Each has its own pages, and `kind` names its first page. */
internal enum class Place(val kind: String, @StringRes val title: Int, val symbol: AppSymbol, val tint: Color) {
    TERMINALS("terminals", R.string.terminals, AppSymbol.TERMINAL, TileTint.graphite),
    PROJECTS("projects", R.string.projects, AppSymbol.PROJECTS, TileTint.blue),
    DOSI("dosi", R.string.dosi, AppSymbol.DOSI, TileTint.orange),
    MACHINES("machines", R.string.my_machines, AppSymbol.DISPLAY, TileTint.teal),
    NOTES("notes", R.string.my_notes, AppSymbol.PENCIL, TileTint.orange),
    SETTINGS("settings", R.string.settings, AppSymbol.SETTINGS, TileTint.graphite),

    /** The page that lists the places with no key in the bar of a narrow window. */
    MORE("more", R.string.more, AppSymbol.MORE, TileTint.graphite);

    companion object {
        /** The places that can stand beside Terminals in the bar of a narrow window. The setting holds a `kind`. */
        val companions = listOf(DOSI, PROJECTS, NOTES, MACHINES)

        fun companion(kind: String): Place = companions.firstOrNull { it.kind == kind } ?: DOSI
    }
}

/** The page of the last key of a narrow bar: the places that the bar has no key for, and Settings after them. */
@Composable
internal fun MoreScreen(rest: List<Place>, count: (Place) -> Int, open: (Place) -> Unit) {
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        PageHeader(stringResource(R.string.more))
        LazyColumn(
            Modifier.weight(1f).widthIn(max = 760.dp).fillMaxWidth(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(22.dp)
        ) {
            item { ListGroup { rest.forEach { PlaceRow(it, count(it)) { open(it) } } } }
            item { ListGroup { PlaceRow(Place.SETTINGS, count(Place.SETTINGS)) { open(Place.SETTINGS) } } }
        }
    }
}

@Composable
private fun PlaceRow(place: Place, count: Int, open: () -> Unit) {
    ListButton(open) {
        ListLine(stringResource(place.title), leading = { IconTile(place.symbol, place.tint) }) {
            if (count > 0) CountBadge(count)
            AppIcon(AppSymbol.FORWARD, Modifier.size(10.dp), tint = KodosiTheme.colors.inkFaint)
        }
    }
}
