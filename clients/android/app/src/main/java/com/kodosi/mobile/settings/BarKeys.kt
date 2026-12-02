package com.kodosi.mobile.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.BarLayout
import com.kodosi.mobile.Place
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiTheme

/** The keys of a narrow window's bar, as a picture of the bar: each key after Sessions opens the choices for it. */
@Composable
internal fun BarKeys(layout: BarLayout, change: (BarLayout) -> Unit) {
    val colors = KodosiTheme.colors
    val sessions = stringResource(Place.SESSIONS.title)
    val none = stringResource(R.string.bar_no_place)
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        // Sessions always has the first key, so its picture is no control.
        Box(
            Modifier.weight(1f).defaultMinSize(minHeight = 48.dp).semantics { contentDescription = sessions },
            contentAlignment = Alignment.Center
        ) {
            AppIcon(Place.SESSIONS.key, Modifier.size(20.dp), tint = colors.inkFaint)
        }
        layout.slots.forEachIndexed { slot, place ->
            // Sessions has key 1.
            BarKey(
                stringResource(R.string.bar_key, slot + 2),
                place?.key ?: AppSymbol.EMPTY,
                place?.let {
                    stringResource(it.title)
                } ?: none,
                place != null
            ) { choose ->
                Choice(null, none, place == null) { choose { change(layout.put(null, slot)) } }
                BarLayout.choices.forEach { choice ->
                    Choice(choice.symbol, stringResource(choice.title), choice == place) {
                        choose { change(layout.put(choice, slot)) }
                    }
                }
            }
        }
        BarKey(
            stringResource(R.string.bar_last_key),
            layout.last.key,
            stringResource(layout.last.title),
            true
        ) { choose ->
            listOf(Place.MORE, Place.SETTINGS).forEach { last ->
                Choice(last.symbol, stringResource(last.title), last == layout.last) {
                    choose { change(layout.copy(endsWithSettings = last == Place.SETTINGS)) }
                }
            }
        }
    }
}

@Composable
private fun RowScope.BarKey(
    name: String,
    symbol: AppSymbol,
    value: String,
    filled: Boolean,
    choices: @Composable ColumnScope.(choose: (() -> Unit) -> Unit) -> Unit
) {
    var expanded by remember { mutableStateOf(false) }
    Box(Modifier.weight(1f)) {
        KodosiButton(
            { expanded = true },
            Modifier.fillMaxWidth().semantics {
                contentDescription = name
                stateDescription = value
            },
            kind = if (filled) ButtonKind.SECONDARY else ButtonKind.GHOST
        ) {
            AppIcon(
                symbol,
                Modifier.size(20.dp),
                tint = if (filled) KodosiTheme.colors.ink else KodosiTheme.colors.inkFaint
            )
        }
        KodosiMenu(expanded, { expanded = false }) {
            choices { change ->
                expanded = false
                change()
            }
        }
    }
}

@Composable
private fun Choice(symbol: AppSymbol?, title: String, chosen: Boolean, onClick: () -> Unit) {
    val colors = KodosiTheme.colors
    KodosiMenuItem(text = {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(18.dp), contentAlignment = Alignment.Center) {
                symbol?.let { AppIcon(it, Modifier.size(18.dp), tint = colors.inkMuted) }
            }
            Text(title, Modifier.weight(1f, fill = false))
            if (chosen) AppIcon(AppSymbol.CHECK, Modifier.size(14.dp), tint = colors.accentStrong)
        }
    }, onClick = onClick)
}
