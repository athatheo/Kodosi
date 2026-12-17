package com.kodosi.mobile.share

import android.app.Person
import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import androidx.annotation.WorkerThread
import com.kodosi.mobile.MainActivity
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

internal val RuntimeSession.shareable: Boolean
    get() = !hidden && !dosi && !startingChat && canOpen && status != RuntimeSession.Status.OFFLINE

internal object ShareShortcuts {
    const val DOSI = "share-dosi"
    const val SESSION_PREFIX = "share-session-"
    private const val CATEGORY = "com.kodosi.mobile.category.SHARE_TARGET"
    private const val MAX_SESSIONS = 3

    private val oneAtATime = Dispatchers.IO.limitedParallelism(1)
    private var published: List<Pair<String, String>>? = null

    fun update(
        context: Context,
        scope: CoroutineScope,
        signedIn: Boolean,
        locked: Boolean,
        dosiAvailable: Boolean,
        sessions: List<RuntimeSession>
    ) {
        val wanted = buildList {
            if (signedIn && !locked) {
                if (dosiAvailable) {
                    add(DOSI to context.getString(R.string.dosi))
                }
                sessions
                    .filter { it.shareable && it.name.isNotBlank() }
                    .sortedWith(
                        compareByDescending<RuntimeSession> { it.isOwner }
                            .thenByDescending { it.needsUser }
                            .thenBy(String.CASE_INSENSITIVE_ORDER) { it.name }
                    )
                    .take(MAX_SESSIONS)
                    .forEach { session ->
                        val folder = session.folderName?.takeIf { it.isNotBlank() && it != session.name }
                        val label = if (folder == null) session.name else "$folder · ${session.name}"
                        add(SESSION_PREFIX + session.id to label)
                    }
            }
        }
        if (wanted == published) return
        published = wanted
        scope.launch(oneAtATime) { publish(context, wanted) }
    }

    @WorkerThread
    private fun publish(context: Context, wanted: List<Pair<String, String>>) {
        val manager = context.getSystemService(ShortcutManager::class.java) ?: return
        val keep = wanted.map { it.first }.toSet()
        val stale = manager.dynamicShortcuts
            .map { it.id }
            .filter { (it == DOSI || it.startsWith(SESSION_PREFIX)) && it !in keep }
        if (stale.isNotEmpty()) {
            manager.removeDynamicShortcuts(stale)
            manager.removeLongLivedShortcuts(stale)
        }
        wanted.forEachIndexed { index, (id, label) ->
            val icon = Icon.createWithResource(
                context,
                if (id == DOSI) R.mipmap.ic_shortcut_dosi else R.mipmap.ic_launcher
            )
            val person = Person.Builder().setName(label).setIcon(icon).build()
            val shortcut = ShortcutInfo.Builder(context, id)
                .setShortLabel(label)
                .setLongLabel(label)
                .setIcon(icon)
                .setPerson(person)
                .setLongLived(true)
                .setRank(index)
                .setCategories(setOf(CATEGORY))
                .setIntent(Intent(context, MainActivity::class.java).setAction(Intent.ACTION_MAIN))
                .build()
            manager.pushDynamicShortcut(shortcut)
        }
    }
}
