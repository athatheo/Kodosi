package com.kodosi.mobile.account

import java.net.URI
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** The sign-in of this phone, as the runtime says it. The app draws it and keeps none of it. */
@Serializable
data class SignIn(
    val step: Step = Step.RESTORING,
    /** How much of the sign-in is behind the person, of three parts. */
    val done: Int = 0,
    /** What went wrong, or what Kodosi waits for. */
    val message: String? = null,
    val displayName: String? = null,
    val reportServer: String? = null,
    val deviceId: String? = null,
    private val page: String? = null,
    val code: String? = null,
    val qr: List<String> = emptyList(),
    /** The new start that this phone waits for. */
    val reset: DeviceReset? = null,
    val deletion: Deletion? = null
) {
    @Serializable
    enum class Step {
        RESTORING,

        @SerialName("signedOut")
        SIGNED_OUT,

        OPENING,
        BROWSER,
        FINISHING,
        CHOOSING,
        ASKING,

        @SerialName("showingCode")
        SHOWING_CODE,

        JOINING,
        RECOVERING,

        @SerialName("startingFresh")
        STARTING_FRESH,

        WAITING,
        READY
    }

    @Serializable
    data class Deletion(private val page: String? = null) {
        /** Where the person confirms it. */
        val address: String? get() = page?.let(ExternalAuthUrl::parse)
    }

    /** The page that signs the person in. */
    val address: String? get() = page?.let(ExternalAuthUrl::parse)

    /** The person is on the way in and can go on with it. */
    val underWay: Boolean get() = step != Step.RESTORING && step != Step.SIGNED_OUT && step != Step.READY
}

/**
 * The engine checks the address of a sign-in page before it tells it. This is the app's own door to the system, which
 * opens other apps for other kinds of address: only https, or http on this phone, without a name and password.
 */
object ExternalAuthUrl {
    private val loopback = setOf("127.0.0.1", "localhost", "::1", "[::1]")

    fun parse(raw: String): String? {
        val uri = runCatching { URI(raw) }.getOrNull() ?: return null
        val scheme = uri.scheme?.lowercase()
        val host = uri.host
        val allowed = scheme == "https" || (scheme == "http" && host in loopback)
        return raw.takeIf { allowed && !host.isNullOrEmpty() && uri.userInfo == null }
    }
}
