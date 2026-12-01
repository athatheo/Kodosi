package com.kodosi.mobile.runtime

import java.security.SecureRandom
import kotlin.uuid.Uuid
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.longOrNull

@OptIn(ExperimentalSerializationApi::class)
val RuntimeJson = Json {
    ignoreUnknownKeys = true
    // Its faults go to the logs, which must not carry what people write in chats and terminals.
    exceptionsWithDebugInfo = false
}

class InvalidEvent(message: String) : IllegalArgumentException(message)

class RuntimeEvent(val type: String, val accountUserId: String?, val accountEpoch: Long, val payload: JsonObject) {
    fun string(key: String): String? = (payload[key] as? JsonPrimitive)?.takeIf { it.isString }?.contentOrNull

    fun bool(key: String): Boolean? = (payload[key] as? JsonPrimitive)?.takeIf { !it.isString }?.booleanOrNull

    operator fun get(key: String): JsonElement? = payload[key]

    // Suppress user-facing errors for background refreshes, which the runtime retries on reconnect, and for a chat's
    // pictures, which show a placeholder where they did not come, also after their view stopped waiting.
    val failedQuietly: Boolean
        get() = type.endsWith(".error") && string("operation") in QUIET

    val refused: Boolean
        get() = type.endsWith(".error") && bool("refused") == true

    companion object {
        private val QUIET =
            setOf(
                "session.list",
                "auth.refresh",
                "friends.refresh",
                "devices.refresh",
                "project.list",
                "chat.picture"
            )
        fun parse(bytes: ByteArray): RuntimeEvent {
            val fields = RuntimeJson.parseToJsonElement(bytes.decodeToString()) as? JsonObject
                ?: throw InvalidEvent("an event is not an object")
            val type = (fields["type"] as? JsonPrimitive)?.takeIf { it.isString }?.content
            if (type.isNullOrEmpty() || !fields.containsKey("accountUserId")) {
                throw InvalidEvent("an event has no type or account")
            }
            val user = when (val value = fields["accountUserId"]) {
                is JsonNull -> null
                is JsonPrimitive -> value.takeIf { it.isString }?.content ?: throw InvalidEvent("invalid account")
                else -> throw InvalidEvent("invalid account")
            }
            val epoch = (fields["accountEpoch"] as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull
                ?: throw InvalidEvent("an event has no account epoch")
            return RuntimeEvent(type, user, epoch, fields)
        }
    }
}

object UuidV7 {
    private val random = SecureRandom()

    fun generate(): String {
        val now = System.currentTimeMillis()
        val bytes = ByteArray(16)
        random.nextBytes(bytes)
        for (index in 0 until 6) {
            bytes[index] = (now ushr (40 - 8 * index)).toByte()
        }
        bytes[6] = ((bytes[6].toInt() and 0x0F) or 0x70).toByte()
        bytes[8] = ((bytes[8].toInt() and 0x3F) or 0x80).toByte()
        return Uuid.fromByteArray(bytes).toHexDashString()
    }
}

interface Words {
    val unavailable: String
    val didNotWork: String
    val accountChanged: String
    val otherAccount: String
    val signInEnded: String
    val accountDeleted: String
    val outcomeUnknown: String

    fun rejected(code: Int): String
}
