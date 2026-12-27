package com.kodosi.mobile

import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableIntState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.navigation3.runtime.NavBackStack
import androidx.navigation3.runtime.NavKey
import androidx.navigation3.runtime.rememberNavBackStack
import kotlinx.serialization.Serializable

/** One page of the app. */
internal sealed interface Page : NavKey {
    /** The first page of a place. */
    @Serializable
    data class Root(val place: Place) : Page

    /** A page of a session, which gets another ID when its computer restarts. */
    sealed interface OfSession : Page {
        val id: String
        val owner: String?
        val host: String?

        fun of(id: String): Page
    }

    @Serializable
    data class Session(override val id: String, override val owner: String?, override val host: String?) : OfSession {
        override fun of(id: String) = copy(id = id)
    }

    /** [item] is what it shows first. */
    @Serializable
    data class Canvas(
        override val id: String,
        override val owner: String?,
        override val host: String?,
        val item: String?
    ) : OfSession {
        override fun of(id: String) = copy(id = id)
    }

    @Serializable
    data class Computer(val id: String) : Page

    @Serializable
    data class Project(val id: String) : Page

    @Serializable
    data object Friends : Page

    @Serializable
    data class Friend(val id: String) : Page

    @Serializable
    data object Licenses : Page

    /** The notes on top of another place. */
    @Serializable
    data object Notes : Page
}

/** Where the person is. Each place keeps its own pages, so coming back shows what they left. */
@Stable
internal class Pages(
    private val stacks: List<NavBackStack<NavKey>>,
    private val chosen: MutableIntState,
    private val beforeDosi: MutableIntState,
    private val compact: Boolean,
    private val bar: BarLayout,
    private val dosiOn: Boolean
) {
    private fun List<Place>.shown() = if (dosiOn) this else this - Place.DOSI

    /** The places with a key of their own. */
    val keys: List<Place> = if (compact) {
        listOf(Place.SESSIONS) + bar.keyed.shown() + bar.last
    } else {
        listOf(Place.SESSIONS, Place.PROJECTS, Place.DOSI, Place.NOTES, Place.MACHINES, Place.SETTINGS).shown()
    }

    /** The places that the last key of the bar lists. */
    val rest: List<Place> = if (compact) bar.rest.shown() else emptyList()

    // Settings is always reachable, either directly or through More, outside the customizable slots.
    private fun available(index: Int): Place =
        Place.entries[index].takeIf { it == Place.SETTINGS || it in keys || it in rest } ?: Place.SESSIONS

    val place: Place get() = available(chosen.intValue)

    private val stack: NavBackStack<NavKey> get() = stacks[place.ordinal]

    val top: Page get() = stack.last() as Page

    val atRoot: Boolean get() = stack.size == 1

    /** Dosi needs a way out while the keyboard covers the bar, even when it has its own key. */
    private val parent: Place?
        get() = when {
            place !in keys -> bar.last
            compact && place == Place.DOSI -> available(beforeDosi.intValue)
            else -> null
        }

    val backFromRoot: (() -> Unit)? get() = parent?.let { { show(it) } }

    val shown: List<NavKey> get() = parent?.let { stacks[it.ordinal] + stack } ?: stack

    fun show(place: Place) {
        if (place == Place.DOSI && this.place != place) beforeDosi.intValue = this.place.ordinal
        chosen.intValue = place.ordinal
    }

    /** Shows the first page of [place]. */
    fun home(place: Place) {
        show(place)
        closeAbove(0)
    }

    fun open(page: Page) {
        stack.add(page)
    }

    /** Goes back to [page] when it is open already. */
    fun reopen(page: Page) {
        val at = stack.indexOf(page)
        if (at >= 0) closeAbove(at) else stack.add(page)
    }

    private fun closeAbove(index: Int) {
        while (stack.lastIndex > index) stack.removeAt(stack.lastIndex)
    }

    fun back() {
        if (atRoot) backFromRoot?.invoke() else stack.removeAt(stack.lastIndex)
    }

    /** An action can end after the person has gone on. It leaves its own page, not the one in view. */
    fun leave(page: Page) {
        (listOf(stack) + stacks).firstOrNull { page in it }?.remove(page)
    }

    fun replace(session: String, next: String) {
        for (index in stack.indices) {
            val page = stack[index] as? Page.OfSession ?: continue
            if (page.id == session) stack[index] = page.of(next)
        }
    }
}

@Composable
internal fun rememberPages(compact: Boolean, bar: BarLayout, dosiOn: Boolean): Pages {
    val stacks = Place.entries.map { rememberNavBackStack(Page.Root(it)) }
    val chosen = rememberSaveable { mutableIntStateOf(Place.SESSIONS.ordinal) }
    val beforeDosi = rememberSaveable { mutableIntStateOf(Place.SESSIONS.ordinal) }
    return remember(compact, bar, dosiOn) { Pages(stacks, chosen, beforeDosi, compact, bar, dosiOn) }
}
