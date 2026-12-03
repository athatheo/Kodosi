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

internal enum class Place(
    val kind: String,
    @StringRes val title: Int,
    val key: AppSymbol,
    val symbol: AppSymbol,
    val tint: Color
) {
    SESSIONS("sessions", R.string.sessions, AppSymbol.PLACE_SESSIONS, AppSymbol.SESSIONS, TileTint.graphite),
    PROJECTS("projects", R.string.projects, AppSymbol.PLACE_PROJECTS, AppSymbol.PROJECTS, TileTint.blue),
    DOSI("dosi", R.string.dosi, AppSymbol.PLACE_DOSI, AppSymbol.DOSI, TileTint.orange),
    MACHINES("machines", R.string.my_machines, AppSymbol.PLACE_MACHINES, AppSymbol.COMPUTER, TileTint.teal),
    NOTES("notes", R.string.my_notes, AppSymbol.PLACE_NOTES, AppSymbol.NOTES, TileTint.orange),
    SETTINGS("settings", R.string.settings, AppSymbol.PLACE_SETTINGS, AppSymbol.SETTINGS, TileTint.graphite),

    MORE("more", R.string.more, AppSymbol.PLACE_MORE, AppSymbol.MORE, TileTint.graphite)
}

internal data class BarLayout(
    val slots: List<Place?> = listOf(Place.NOTES, Place.DOSI, Place.PROJECTS),
    val endsWithSettings: Boolean = false
) {
    val keyed: List<Place> get() = slots.filterNotNull()

    val rest: List<Place> get() = choices.filter { it !in slots }

    val last: Place get() = if (endsWithSettings) Place.SETTINGS else Place.MORE

    val saved: String get() = (slots.map { it?.kind.orEmpty() } + last.kind).joinToString(",")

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
