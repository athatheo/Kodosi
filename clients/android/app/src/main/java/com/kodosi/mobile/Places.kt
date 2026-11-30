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

/**
 * A place of the app. Each has its own pages, and `kind` names its first page. `key` is its icon in the bar and the
 * rail, and `symbol` its icon in a list.
 */
internal enum class Place(
    val kind: String,
    @StringRes val title: Int,
    val key: AppSymbol,
    val symbol: AppSymbol,
    val tint: Color
) {
    SESSIONS("terminals", R.string.sessions, AppSymbol.PLACE_SESSIONS, AppSymbol.TERMINAL, TileTint.graphite),
    PROJECTS("projects", R.string.projects, AppSymbol.PLACE_PROJECTS, AppSymbol.PROJECTS, TileTint.blue),
    DOSI("dosi", R.string.dosi, AppSymbol.PLACE_DOSI, AppSymbol.DOSI, TileTint.orange),
    MACHINES("machines", R.string.my_machines, AppSymbol.PLACE_MACHINES, AppSymbol.COMPUTER, TileTint.teal),
    NOTES("notes", R.string.my_notes, AppSymbol.PLACE_NOTES, AppSymbol.NOTES, TileTint.orange),
    SETTINGS("settings", R.string.settings, AppSymbol.PLACE_SETTINGS, AppSymbol.SETTINGS, TileTint.graphite),

    /** The page that lists the places with no key in the bar of a narrow window, and Settings after them. */
    MORE("more", R.string.more, AppSymbol.PLACE_MORE, AppSymbol.MORE, TileTint.graphite)
}

/**
 * The keys of a narrow window's bar after Sessions: up to three places in the person's order, then More or
 * Settings. What has no key is on the page of that last key.
 */
internal data class BarLayout(
    /** A key with no place takes no room in the bar. */
    val slots: List<Place?> = listOf(Place.NOTES, Place.DOSI, Place.PROJECTS),
    /** Settings has the last key. Else More has it, and Settings is on the page of More. */
    val endsWithSettings: Boolean = false
) {
    val keyed: List<Place> get() = slots.filterNotNull()

    /** The places with no key, in the order of the page that lists them. */
    val rest: List<Place> get() = choices.filter { it !in slots }

    val last: Place get() = if (endsWithSettings) Place.SETTINGS else Place.MORE

    val saved: String get() = (slots.map { it?.kind.orEmpty() } + last.kind).joinToString(",")

    /** Gives a key to a place, or to none. A place that had another key changes keys with what this key held. */
    fun put(place: Place?, slot: Int): BarLayout = copy(
        slots = slots.mapIndexed { index, held ->
            when {
                index == slot -> place
                place != null && held == place -> slots[slot]
                else -> held
            }
        }
    )

    companion object {
        /** The places that can have one of the three keys. */
        val choices = listOf(Place.PROJECTS, Place.DOSI, Place.MACHINES, Place.NOTES)

        fun of(saved: String): BarLayout {
            val names = saved.split(",")
            if (names.size != 4 || names[3] !in setOf(Place.MORE.kind, Place.SETTINGS.kind)) return BarLayout()
            val slots = names.take(3).map { name -> choices.firstOrNull { it.kind == name } }
            val valid = names.take(3).zip(slots).all { (name, place) -> place != null || name.isEmpty() } &&
                slots.filterNotNull().let { it.size == it.toSet().size }
            return if (valid) BarLayout(slots, names[3] == Place.SETTINGS.kind) else BarLayout()
        }
    }
}

/** The page of More, the last key of a narrow bar: what the bar has no key for, and Settings after it. */
@Composable
internal fun MoreScreen(rest: List<Place>, count: (Place) -> Int, open: (Place) -> Unit) {
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        PageHeader(stringResource(R.string.more))
        LazyColumn(
            Modifier.weight(1f).widthIn(max = 760.dp).fillMaxWidth(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(22.dp)
        ) {
            if (rest.isNotEmpty()) item { RestPlaces(rest, count, open) }
            item { ListGroup { PlaceRow(Place.SETTINGS, count(Place.SETTINGS)) { open(Place.SETTINGS) } } }
        }
    }
}

/** The places with no key in a narrow bar, as the rows that open them on the page of the bar's last key. */
@Composable
internal fun RestPlaces(rest: List<Place>, count: (Place) -> Int, open: (Place) -> Unit) {
    ListGroup { rest.forEach { PlaceRow(it, count(it)) { open(it) } } }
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
