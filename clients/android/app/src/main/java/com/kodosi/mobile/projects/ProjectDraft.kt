package com.kodosi.mobile.projects

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

internal class ProjectDraft(text: String, unconfirmed: String?) {
    val words = TextFieldState(text)
    var submitted by mutableStateOf(unconfirmed)
        private set
    var pending by mutableStateOf<ProjectMessage?>(null)
        private set
    var failure by mutableStateOf<String?>(null)
        private set
    val returned: String? get() = if (pending == null) submitted else null

    fun begin(message: ProjectMessage) {
        submitted = words.text.toString()
        words.clearText()
        pending = message
        failure = null
    }

    fun finish(request: String, error: String? = null) {
        if (pending?.id != request) return
        pending = null
        failure = error
        if (error == null) {
            submitted = null
        } else if (words.text.isEmpty()) {
            words.setTextAndPlaceCursorAtEnd(submitted.orEmpty())
            submitted = null
        }
    }

    fun resolve(restore: Boolean) {
        val original = returned ?: return
        if (restore) {
            words.setTextAndPlaceCursorAtEnd(if (words.text.isEmpty()) original else "$original\n${words.text}")
        }
        submitted = null
        failure = null
    }
}
