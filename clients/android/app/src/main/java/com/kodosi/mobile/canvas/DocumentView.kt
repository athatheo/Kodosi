package com.kodosi.mobile.canvas

import android.content.Context
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiColors
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.ViewHost
import java.util.Base64
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

@Composable
fun DocumentView(
    model: AppModel,
    session: String,
    item: CanvasItem,
    modifier: Modifier = Modifier,
    selection: (suspend () -> String?) -> Unit = {}
) {
    val context = LocalContext.current
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    val page = remember(session, item.key, item.view) {
        model.documents.acquire(context, session, item, links::open)
    }
    DisposableEffect(page) {
        selection { page.selected() }
        onDispose {
            model.documents.release(page)
            selection { null }
        }
    }
    LifecycleResumeEffect(page) {
        page.resume()
        onPauseOrDispose { page.pause() }
    }
    if (page.stopped || page.problem != null) {
        Column(Modifier.padding(24.dp)) {
            ErrorNote(
                stringResource(
                    when (page.problem) {
                        ViewHost.Problem.OUTDATED -> R.string.webview_update
                        ViewHost.Problem.UNAVAILABLE -> R.string.file_unavailable
                        null -> R.string.document_stopped
                    }
                )
            )
            KodosiTextButton(onClick = page::retry) { Text(stringResource(R.string.try_again)) }
        }
    } else {
        key(page.web) {
            AndroidView(
                factory = { page.web },
                modifier = modifier,
                update = {
                    page.look(colors, fields("pages" to preferences.documentPages, "dark" to preferences.documentDark))
                }
            )
        }
    }
}

internal class DocumentPages(
    private val context: Context,
    private val canvas: CanvasStore,
    private val scope: CoroutineScope,
    private val failure: (String) -> Unit
) {
    private data class Key(val session: String, val item: String, val kind: String)
    private data class Entry(val page: DocumentPage, var expiry: Job? = null, var visible: Boolean = true)
    private val pages = LinkedHashMap<Key, Entry>(4, 0.75f, true)

    fun acquire(context: Context, session: String, item: CanvasItem, openLink: (String) -> Unit): DocumentPage {
        val key = Key(session, item.key, item.view ?: "text")
        val entry = pages.getOrPut(key) {
            Entry(DocumentPage(this.context, scope, canvas.link(session, item.key), key.kind, failure))
        }
        entry.expiry?.cancel()
        entry.visible = true
        entry.page.bind(context, openLink)
        while (pages.size > 4) {
            val oldest = pages.entries.firstOrNull { !it.value.visible } ?: break
            oldest.value.expiry?.cancel()
            oldest.value.page.close()
            pages.remove(oldest.key)
        }
        return entry.page
    }

    fun release(page: DocumentPage) {
        val entry = pages.values.firstOrNull { it.page === page } ?: return
        entry.visible = false
        page.pause()
        page.unbind()
        entry.expiry = scope.launch {
            delay(5 * 60_000L)
            pages.entries.removeAll { it.value === entry }
            page.close()
        }
    }

    fun trim() {
        val iterator = pages.entries.iterator()
        while (iterator.hasNext()) {
            val entry = iterator.next().value
            if (!entry.visible) {
                entry.expiry?.cancel()
                entry.page.close()
                iterator.remove()
            }
        }
    }

    fun reset() {
        pages.values.forEach {
            it.expiry?.cancel()
            it.page.close()
        }
        pages.clear()
    }
}

internal class DocumentPage(
    context: Context,
    scope: CoroutineScope,
    private val link: DocumentLink,
    private val kind: String,
    private val failure: (String) -> Unit
) : ViewHost(context, scope, name = "document", bundle = "documents", policy = POLICY) {
    private var openLink: (String) -> Unit = {}
    private var live = false
    private var joining: Job? = null
    private var preferences: JsonObject = fields()

    init {
        link.onFrame = { frame -> call("deliver(${JsonPrimitive(Base64.getEncoder().encodeToString(frame))})") }
        link.onNews = { news ->
            when (news) {
                DocumentLink.News.Open -> if (live) call("attach()")
                is DocumentLink.News.Lost, DocumentLink.News.Closed -> call("detach()")
            }
        }
    }

    override fun options() = "kind: ${JsonPrimitive(kind)}, preferences: $preferences"

    override fun receive(message: JsonObject) {
        if (message.string("type") != "frame") return
        message.string("data")?.takeIf { it.length <= 90_000_000 }?.let {
            runCatching { Base64.getDecoder().decode(it) }.getOrNull()?.let(link::send)
        }
    }

    override fun booted() = join()

    override fun unloaded() {
        joining?.cancel()
        link.detach()
    }

    override fun reloaded(crashed: Boolean) {
        if (crashed) {
            failure(context.getString(R.string.document_reopened))
        } else if (!live) {
            web.onPause()
        }
    }

    override fun follow(address: String) = openLink(address)

    fun bind(context: Context, openLink: (String) -> Unit) {
        bind(context)
        this.openLink = openLink
    }

    override fun unbind() {
        super.unbind()
        openLink = {}
    }

    fun look(colors: KodosiColors, preferences: JsonObject) {
        restyle(colors)
        if (this.preferences != preferences) call("prefer($preferences)")
        this.preferences = preferences
    }

    fun resume() {
        if (closed) return
        live = true
        if (!stopped) web.onResume()
        join()
    }

    fun pause() {
        if (closed) return
        live = false
        joining?.cancel()
        link.detach()
        call("detach()")
        if (!stopped) web.onPause()
    }

    private fun join() {
        if (!live || !ready || closed) return
        joining?.cancel()
        joining = scope.launch {
            try {
                link.open()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
            }
        }
    }

    suspend fun selected(): String? = kotlinx.coroutines.suspendCancellableCoroutine { continuation ->
        if (!ready || closed) {
            continuation.resumeWith(Result.success(null))
        } else {
            web.evaluateJavascript("documentHost.selection()") { answer ->
                if (continuation.isActive) {
                    val value = runCatching {
                        com.kodosi.mobile.runtime.RuntimeJson.decodeFromString<String?>(answer)
                    }.getOrNull()
                    continuation.resumeWith(Result.success(value?.takeIf { it.isNotBlank() }))
                }
            }
        }
    }

    override fun close() {
        if (closed) return
        joining?.cancel()
        link.close()
        super.close()
    }

    private companion object {
        const val POLICY =
            "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; " +
                "style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; " +
                "connect-src 'self'; form-action 'none'; base-uri 'none'; frame-src 'none'"
    }
}
