package com.kodosi.mobile.people

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.strings
import com.kodosi.mobile.runtime.value
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.Serializable

@Serializable
data class Person(
    val userId: String,
    val handle: String,
    val displayName: String,
    val verified: Boolean = false,
    val identityState: Identity? = null,
    /** Only a new invite from them can show that their new identity is theirs. */
    val inviteNeeded: Boolean = false
) {
    @Serializable
    enum class Identity { FIXED, CHANGED }

    val name: String get() = displayName.ifBlank { handle }

    /** This device knew another identity of them before. */
    val identityChanged: Boolean get() = identityState == Identity.CHANGED
    val trusted: Boolean get() = verified && !identityChanged
}

data class Invite(val text: String, val code: List<String>)

data class PeopleState(
    val friends: List<Person> = emptyList(),
    val incoming: List<Person> = emptyList(),
    val outgoing: List<Person> = emptyList(),
    val blocked: List<Person> = emptyList(),
    val loaded: Boolean = false
)

class PeopleStore(private val commands: CommandSink) {
    val state: StateFlow<PeopleState>
        field = MutableStateFlow(PeopleState())

    fun reset() {
        state.value = PeopleState()
    }

    fun receive(event: RuntimeEvent) {
        if (event.type != "friends.snapshot") event.untaken()
        state.value = PeopleState(
            friends = event.value("friends"),
            incoming = event.value("incoming"),
            outgoing = event.value("outgoing"),
            blocked = event.value("blocked"),
            loaded = true
        )
    }

    suspend fun refresh() {
        commands.request("friends.refresh")
    }

    suspend fun invite(): Invite {
        val answer = commands.request("friends.invite")
        return Invite(answer.value("text"), answer.payload.strings("qr"))
    }

    suspend fun act(operation: String, username: String, invite: String? = null) {
        val fields = fields("username" to username.trim())
        commands.request(operation, if (invite == null) fields else fields + fields("invite" to invite.trim()))
    }
}
