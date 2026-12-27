package com.kodosi.mobile.people

import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.clippedUtf8
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.Utf8Limit
import com.kodosi.mobile.ui.WorkDialog
import com.kodosi.mobile.ui.rememberWork
import kotlinx.serialization.json.JsonObject

private const val REPORT_NOTE_BYTES = 1000

/** The excerpt is local until the person adds it to the editable field. */
internal sealed class ReportTarget(val title: Int, val fields: JsonObject, val excerpt: String = "") {
    class PersonName(val person: Person) :
        ReportTarget(
            R.string.report_person,
            fields(
                "kind" to "person",
                "username" to person.handle
            )
        )
    class Message(project: String, item: String, text: String) :
        ReportTarget(
            R.string.report_post,
            fields("kind" to "projectMessage", "projectId" to project, "itemId" to item),
            text
        )
    class Reply(text: String) : ReportTarget(R.string.report_reply, fields("kind" to "agentReply"), text)
    class Dosi(text: String) : ReportTarget(R.string.report_dosi, fields("kind" to "dosiReply"), text)
    data object Image : ReportTarget(R.string.report_image, fields("kind" to "image"))
    data object Sketch : ReportTarget(R.string.report_sketch, fields("kind" to "sketch"))
}

internal val LocalReport = staticCompositionLocalOf<(ReportTarget) -> Unit> { {} }

/** The form outlives a recycled row, but never its sign-in. */
@Composable
internal fun Reports(model: AppModel, content: @Composable () -> Unit) {
    var draft by remember(model.commands.accountEpoch) { mutableStateOf<ReportTarget?>(null) }
    CompositionLocalProvider(LocalReport provides { draft = it }) { content() }
    draft?.let { ReportDialog(model, it) { draft = null } }
}

@Composable
internal fun ReportDialog(model: AppModel, target: ReportTarget, close: () -> Unit) {
    val received = stringResource(R.string.report_received)
    val epoch = model.commands.accountEpoch
    val account by model.account.state.collectAsStateWithLifecycle()
    val owner = account.signIn
    val note = remember(target, epoch) { TextFieldState() }
    val text = note.text.toString().trim()
    val id = remember(target, epoch, text) { UuidV7.generate() }
    val work = rememberWork()
    val optional = target is ReportTarget.PersonName || target is ReportTarget.Message
    WorkDialog(
        if (target is ReportTarget.PersonName) {
            stringResource(
                target.title,
                target.person.name
            )
        } else {
            stringResource(target.title)
        },
        stringResource(R.string.report_send),
        work,
        close,
        start = {
            work.start {
                if (epoch != model.commands.accountEpoch || !model.account.state.value.isReady) return@start
                model.commands.request(
                    "reports.submit",
                    fields(
                        "reportId" to id,
                        "target" to target.fields,
                        "note" to text
                    )
                )
                close()
                model.notify(received)
            }
        },
        ready = account.isReady && (optional || text.isNotEmpty())
    ) {
        Text(listOfNotNull(owner.displayName, owner.reportServer).joinToString(" → "))
        val disclosure = when (target) {
            is ReportTarget.PersonName -> R.string.report_message
            is ReportTarget.Message -> R.string.report_project_details
            else -> R.string.report_content_details
        }
        Text(stringResource(disclosure))
        if (target.excerpt.isNotBlank() && note.text.isEmpty()) {
            KodosiTextButton(stringResource(R.string.report_add_excerpt), enabled = !work.busy) {
                note.setTextAndPlaceCursorAtEnd(target.excerpt.clippedUtf8(REPORT_NOTE_BYTES))
            }
        }
        KodosiField(
            note,
            label = stringResource(if (optional) R.string.report_note else R.string.report_required_note),
            enabled = !work.busy,
            lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = 3, maxHeightInLines = 7),
            inputTransformation = Utf8Limit(REPORT_NOTE_BYTES)
        )
    }
}
