package com.kodosi.mobile.sessions

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
enum class AgentPermissions {
    @SerialName("ask")
    ASK,

    @SerialName("auto")
    AUTO,

    @SerialName("unrestricted")
    UNRESTRICTED
}

@Serializable
enum class AgentOutput {
    @SerialName("quiet")
    QUIET,

    @SerialName("standard")
    STANDARD,

    @SerialName("detailed")
    DETAILED
}

@Serializable
data class AgentSettings(
    val model: String? = null,
    val effort: String? = null,
    val context: String? = null,
    val permissions: AgentPermissions? = null,
    val output: AgentOutput? = null,
    val fast: Boolean? = null
) {
    /** These settings once [pending] applies. A new model starts with its own effort and context window. */
    fun applying(pending: AgentSettings): AgentSettings {
        val sameModel = pending.model == null
        return AgentSettings(
            model = pending.model ?: model,
            effort = pending.effort ?: effort.takeIf { sameModel },
            context = pending.context ?: context.takeIf { sameModel },
            permissions = pending.permissions ?: permissions,
            output = pending.output ?: output,
            fast = pending.fast ?: fast
        )
    }
}

@Serializable
data class AgentLive(
    val model: Boolean,
    val effort: Boolean,
    val context: Boolean,
    val fast: Boolean,
    val permissions: List<AgentPermissions>,
    val keeps: Boolean
)
