package com.kodosi.mobile.people

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ConfirmDialog

/** Blocking and reporting a person from a page that shows people. Each asks first. */
class PersonSafety {
    private var blocking by mutableStateOf<Person?>(null)
    private var reporting by mutableStateOf<ReportTarget.PersonName?>(null)

    fun block(person: Person) {
        blocking = person
    }

    fun report(person: Person) {
        reporting = ReportTarget.PersonName(person)
    }

    /** The questions, for the end of the page. [blocked] comes once the person is blocked. */
    @Composable
    fun Questions(model: AppModel, blocked: () -> Unit = {}) {
        blocking?.let { BlockDialog(model, it, { blocking = null }, blocked) }
        reporting?.let { ReportDialog(model, it) { reporting = null } }
    }
}

@Composable
private fun BlockDialog(model: AppModel, person: Person, close: () -> Unit, blocked: () -> Unit) {
    ConfirmDialog(
        stringResource(R.string.block_person, person.name),
        stringResource(R.string.block_message),
        stringResource(R.string.block),
        close,
        destructive = true
    ) {
        model.act {
            model.people.act("friends.block", person.handle)
            blocked()
        }
    }
}
