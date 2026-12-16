package com.kodosi.mobile.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.SpeechAccount
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiSwitch
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.well
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
internal fun SpeechSettings(speech: SpeechAccount) {
    val state = speech.state
    val scope = rememberCoroutineScope()
    val colors = KodosiTheme.colors
    var editing by remember(state.revision) { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    var problem by remember(state.revision) { mutableStateOf<String?>(null) }
    var region by remember(state, editing) { mutableStateOf(state.region) }
    val voice = remember(state, editing) { TextFieldState(state.voice) }
    val key = remember(state, editing) { TextFieldState() }

    fun save(enabled: Boolean, remove: Boolean = false) {
        saving = true
        problem = null
        scope.launch {
            try {
                speech.save(
                    enabled,
                    key.text.toString(),
                    if (enabled) region else state.region,
                    if (enabled) voice.text.toString() else state.voice,
                    remove
                )
                editing = false
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                problem = error.localizedMessage
            } finally {
                saving = false
            }
        }
    }

    val title = stringResource(R.string.speech_soniox)
    ListGroup {
        ListLine(
            title,
            leading = { IconTile(AppSymbol.MIC, TileTint.teal) },
            subtitle = if (editing || state.enabled) stringResource(R.string.speech_disclosure) else null
        ) {
            if (!editing || state.enabled) {
                KodosiSwitch(state.enabled, { on ->
                    problem = null
                    editing = on
                    if (!on) save(false)
                }, title, enabled = !saving)
            }
        }
        if (editing) {
            val locale = LocalConfiguration.current.locales[0]
            val regions = remember(locale) {
                listOf("us", "eu", "jp", "in").map {
                    it to Locale.Builder().setRegion(it.uppercase(Locale.ROOT)).build().getDisplayCountry(locale)
                }
            }
            MenuPicker(
                stringResource(R.string.speech_region),
                regions.first { it.first == region }.second,
                regions,
                enabled = !saving
            ) { region = it }
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                val requiresKey = !state.configured || region != state.region
                val label = stringResource(if (requiresKey) R.string.speech_key else R.string.speech_replace_key)
                Text(label, style = KodosiType.footnote, color = colors.inkMuted)
                BasicSecureTextField(
                    state = key,
                    enabled = !saving,
                    textObfuscationMode = TextObfuscationMode.Hidden,
                    textStyle = KodosiType.body.copy(color = colors.ink),
                    cursorBrush = SolidColor(colors.accent),
                    modifier = Modifier.fillMaxWidth().well(colors).padding(14.dp).semantics {
                        contentDescription =
                            label
                    }
                )
                KodosiField(
                    voice,
                    label = stringResource(R.string.speech_voice),
                    enabled = !saving,
                    lineLimits = TextFieldLineLimits.SingleLine
                )
                KodosiButton(
                    stringResource(R.string.speech_enable),
                    { save(true) },
                    Modifier.fillMaxWidth(),
                    enabled = !saving && (key.text.isNotBlank() || !requiresKey)
                )
                KodosiButton(
                    stringResource(R.string.cancel),
                    {
                        editing = false
                        problem = null
                    },
                    Modifier.fillMaxWidth(),
                    kind = ButtonKind.SECONDARY,
                    enabled = !saving
                )
            }
        } else if (state.configured) {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (state.enabled) {
                    KodosiButton(
                        stringResource(R.string.speech_edit),
                        { editing = true },
                        Modifier.fillMaxWidth(),
                        kind = ButtonKind.SECONDARY,
                        enabled = !saving
                    )
                }
                KodosiButton(
                    stringResource(R.string.speech_remove),
                    { save(false, remove = true) },
                    Modifier.fillMaxWidth(),
                    kind = ButtonKind.SECONDARY,
                    enabled = !saving
                )
            }
        }
        problem?.let { Text(it, style = KodosiType.footnote, color = colors.ink, modifier = Modifier.padding(14.dp)) }
    }
}
