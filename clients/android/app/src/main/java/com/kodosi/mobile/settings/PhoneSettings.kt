package com.kodosi.mobile.settings

import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import com.kodosi.mobile.AppFont
import com.kodosi.mobile.AppLanguage
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.Appearance
import com.kodosi.mobile.EpaperChoice
import com.kodosi.mobile.EpaperMaker
import com.kodosi.mobile.Preferences
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.RuntimePermission
import com.kodosi.mobile.ui.SegmentOption
import com.kodosi.mobile.ui.SegmentedPill
import com.kodosi.mobile.ui.SwitchRow
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.percentWords

@Composable
internal fun AppearanceSettings(model: AppModel, preferences: Preferences) {
    ListGroup {
        ListLine(stringResource(R.string.appearance), leading = {
            IconTile(AppSymbol.APPEARANCE, TileTint.graphite)
        }) {
            SegmentedPill(
                listOf(
                    SegmentOption(stringResource(R.string.automatic)),
                    SegmentOption(stringResource(R.string.light)),
                    SegmentOption(stringResource(R.string.dark))
                ),
                preferences.appearance.ordinal
            ) { index ->
                model.preferences.update { it.copy(savedAppearance = Appearance.entries[index]) }
            }
        }
        ListLine(stringResource(R.string.app_font), leading = {
            IconTile(AppSymbol.TEXT_FORMAT, TileTint.graphite)
        }) {
            SegmentedPill(
                listOf(
                    SegmentOption(stringResource(R.string.system_font)),
                    SegmentOption(stringResource(R.string.app_name))
                ),
                preferences.appFont.ordinal
            ) { index ->
                model.preferences.update { it.copy(appFont = AppFont.entries[index]) }
            }
        }
        ListLine(stringResource(R.string.app_text_size), leading = {
            IconTile(AppSymbol.TEXT_SIZE, TileTint.teal)
        }) {
            val increases = listOf(0, 20, 40)
            SegmentedPill(
                increases.map { increase ->
                    SegmentOption(
                        if (increase == 0) {
                            stringResource(R.string.system_font)
                        } else {
                            "+${percentWords(increase)}"
                        }
                    )
                },
                increases.indexOf(preferences.appTextIncrease).coerceAtLeast(0)
            ) { index ->
                model.preferences.update { it.copy(appTextIncrease = increases[index]) }
            }
        }
        ListLine(
            stringResource(R.string.epaper_display),
            subtitle = EpaperMaker.device?.takeIf { preferences.epaper == EpaperChoice.AUTOMATIC }?.let {
                stringResource(R.string.epaper_found, it.title)
            },
            leading = { IconTile(AppSymbol.DISPLAY, TileTint.graphite) }
        ) {
            SegmentedPill(
                listOf(
                    SegmentOption(stringResource(R.string.automatic)),
                    SegmentOption(stringResource(R.string.on)),
                    SegmentOption(stringResource(R.string.off))
                ),
                preferences.epaper.ordinal
            ) { index ->
                model.preferences.update { it.copy(epaper = EpaperChoice.entries[index]) }
            }
        }
    }
}

@Composable
internal fun SessionSettings(model: AppModel, preferences: Preferences) {
    ListGroup(title = stringResource(R.string.sessions)) {
        ListLine(stringResource(R.string.terminal_text_size), leading = {
            IconTile(AppSymbol.TEXT_SIZE, TileTint.teal)
        }) {
            SegmentedPill(
                listOf(
                    SegmentOption(stringResource(R.string.smaller)),
                    SegmentOption(stringResource(R.string.default_value)),
                    SegmentOption(stringResource(R.string.larger))
                ),
                when (preferences.textSize) {
                    -2 -> 0
                    2 -> 2
                    else -> 1
                }
            ) { index ->
                model.preferences.update { it.copy(textSize = listOf(-2, 0, 2)[index]) }
            }
        }
        ListLine(stringResource(R.string.title), leading = {
            IconTile(AppSymbol.TITLE, TileTint.blue)
        }) {
            SegmentedPill(
                listOf(
                    SegmentOption(stringResource(R.string.name)),
                    SegmentOption(stringResource(R.string.summary))
                ),
                if (preferences.summaryFirst) 1 else 0
            ) { index ->
                model.preferences.update { it.copy(summaryFirst = index == 1) }
            }
        }
        SwitchRow(
            stringResource(R.string.group_unreads),
            preferences.groupUnreads,
            { on -> model.preferences.update { it.copy(groupUnreads = on) } },
            leading = { IconTile(AppSymbol.LIST, TileTint.blue) }
        )
        SwitchRow(
            stringResource(R.string.keep_screen_on),
            preferences.keepScreenOn,
            { on -> model.preferences.update { it.copy(keepScreenOn = on) } },
            leading = { IconTile(AppSymbol.AWAKE, TileTint.amber) },
            subtitle = stringResource(R.string.while_session_open)
        )
    }
}

@Composable
internal fun DocumentSettings(model: AppModel, preferences: Preferences) {
    ListGroup(title = stringResource(R.string.documents)) {
        val viewers = listOf(
            Triple(CanvasItem.View.DOCX, R.string.document_viewer, AppSymbol.LIVE_DOC),
            Triple(CanvasItem.View.XLSX, R.string.sheet_viewer, AppSymbol.SHEET),
            Triple(CanvasItem.View.PPTX, R.string.presentation_viewer, AppSymbol.PRESENTATION),
            Triple(CanvasItem.View.PDF, R.string.pdf_viewer, AppSymbol.FILE),
            Triple(CanvasItem.View.TEXT, R.string.text_viewer, AppSymbol.ALIGN)
        )
        viewers.forEachIndexed { index, (kind, label, symbol) ->
            SwitchRow(
                stringResource(label),
                kind !in preferences.disabledViewers,
                { on ->
                    model.preferences.update {
                        it.copy(
                            disabledViewers = if (on) {
                                it.disabledViewers - kind
                            } else {
                                it.disabledViewers + kind
                            }
                        )
                    }
                },
                leading = {
                    IconTile(
                        symbol,
                        listOf(
                            TileTint.blue,
                            TileTint.green,
                            TileTint.orange,
                            TileTint.red,
                            TileTint.graphite
                        )[index]
                    )
                }
            )
        }
        SwitchRow(stringResource(R.string.document_pages), preferences.documentPages, { on ->
            model.preferences.update { it.copy(documentPages = on) }
        }, leading = { IconTile(AppSymbol.PAGES, TileTint.teal) })
        SwitchRow(stringResource(R.string.document_dark), preferences.documentDark, { on ->
            model.preferences.update { it.copy(documentDark = on) }
        }, leading = { IconTile(AppSymbol.MOON, TileTint.graphite) })
    }
}

@Composable
internal fun LanguageSettings() {
    val context = LocalContext.current
    val language = AppLanguage.selected(context)
    val languages = listOf(
        "" to stringResource(R.string.system_language), "en" to "English", "de" to "Deutsch",
        "el" to "Ελληνικά",
        "es" to "Español", "fr" to "Français", "it" to "Italiano", "ja" to "日本語", "ko" to "한국어",
        "zh-Hans" to "简体中文"
    )
    ListGroup(title = stringResource(R.string.language)) {
        MenuPicker(
            stringResource(R.string.language),
            languages.firstOrNull { it.first == language }?.second
                ?: stringResource(R.string.system_language),
            languages,
            leading = { IconTile(AppSymbol.LANGUAGE, TileTint.purple) }
        ) {
            AppLanguage.choose(context, it)
        }
    }
}

@Composable
internal fun LocalNetworkSettings(model: AppModel, permission: RuntimePermission) {
    val granted = permission.granted
    val canAsk = !granted && !permission.permanentlyDenied
    val subtitle = when {
        granted -> stringResource(R.string.on)
        canAsk -> stringResource(R.string.local_network_message)
        else -> stringResource(R.string.local_network_off_system)
    }
    ListGroup {
        ListLine(
            stringResource(R.string.local_network),
            subtitle = subtitle,
            leading = { IconTile(AppSymbol.COMPUTER, TileTint.teal) }
        ) {
            if (!granted) {
                KodosiTextButton(stringResource(if (canAsk) R.string.permission_allow else R.string.open_settings)) {
                    model.preferences.localNetworkAsked()
                    permission.request(opensSettings = true)
                }
            }
        }
    }
}
