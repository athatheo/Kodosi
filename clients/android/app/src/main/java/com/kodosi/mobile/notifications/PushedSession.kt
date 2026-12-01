package com.kodosi.mobile.notifications

import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.ProgramStatus
import kotlin.uuid.Uuid

data class PushedSession(val session: String, val agent: AgentKind, val status: ProgramStatus, val sound: Boolean) {
    companion object {
        fun list(text: String): List<PushedSession> = text.split(' ').mapNotNull(::entry).distinctBy { it.session }

        private fun entry(text: String): PushedSession? {
            val parts = text.split(':')
            if (parts.size != 5) return null
            val (session, agent, state, kind, sound) = parts
            if (Uuid.parseHexDashOrNull(session) == null) return null
            val status = ProgramStatus(
                when (state) {
                    "blocked" -> ProgramStatus.State.BLOCKED
                    "done" -> ProgramStatus.State.DONE
                    "error" -> ProgramStatus.State.ERROR
                    else -> return null
                },
                when (kind) {
                    "permission" -> ProgramStatus.Kind.PERMISSION
                    "question" -> ProgramStatus.Kind.QUESTION
                    "auth" -> ProgramStatus.Kind.AUTH
                    else -> null
                }
            )
            return PushedSession(session, AgentKind.of(agent), status, sound == "1")
        }
    }
}
