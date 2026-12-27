package com.kodosi.mobile.ui

import android.annotation.SuppressLint
import android.content.Context
import android.content.MutableContextWrapper
import android.content.res.AssetManager
import android.graphics.Bitmap
import android.graphics.Rect
import android.view.PixelCopy
import android.view.ViewGroup
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.core.view.drawToBitmap
import androidx.webkit.WebViewAssetLoader
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import com.kodosi.mobile.AppLanguage
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import java.io.ByteArrayInputStream
import java.io.IOException
import kotlin.coroutines.resume
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

internal fun interface ViewReply {
    fun send(json: String)
}

/** A web view that reads only what the app gives it. */
@SuppressLint("SetJavaScriptEnabled")
internal fun sealedWeb(context: Context): WebView = WebView(context).apply {
    // Without this a part of a page that is as high as the window has no height at all.
    layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
    settings.javaScriptEnabled = true
    settings.allowFileAccess = false
    settings.allowContentAccess = false
    settings.domStorageEnabled = false
    settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
    settings.setSupportMultipleWindows(false)
    // A page says how small its letters are. Android would draw none under 8 pixels.
    settings.minimumFontSize = 1
    settings.minimumLogicalFontSize = 1
}

/** Return the result of [script]. Stop waiting when the page's [lifetime] ends. */
internal suspend fun WebView.answer(script: String, lifetime: Job): JsonElement {
    val said = CompletableDeferred<JsonElement>(lifetime)
    evaluateJavascript(script) { answer ->
        said.complete(runCatching { RuntimeJson.parseToJsonElement(answer) }.getOrDefault(JsonNull))
    }
    try {
        return said.await()
    } finally {
        said.cancel()
    }
}

/** The words that [script] gives, if any. */
internal suspend fun WebView.words(script: String, lifetime: Job): String? =
    (answer(script, lifetime) as? JsonPrimitive)?.contentOrNull?.takeIf { it.isNotBlank() }

/** Waits until all that the page did so far is on the screen. A page that is out of sight does not draw. */
internal suspend fun WebView.settle() = withTimeoutOrNull(1.seconds) {
    suspendCancellableCoroutine { drawn ->
        val ready = object : WebView.VisualStateCallback() {
            override fun onComplete(requestId: Long) {
                viewTreeObserver.registerFrameCommitCallback { drawn.resume(Unit) }
                invalidate()
            }
        }
        postVisualStateCallback(0, ready)
    }
}

/** What the person sees of the page below its first [from] pixels. Nothing of the app may lie over it. */
internal suspend fun WebView.seen(from: Int = 0): Bitmap? {
    settle()
    val (left, top) = IntArray(2).also(::getLocationInWindow)
    val area = Rect(left, top + from, left + width, top + height)
    if (!isAttachedToWindow || area.isEmpty) return null
    val request = PixelCopy.Request.Builder.ofWindow(this).setSourceRect(area).build()
    return suspendCancellableCoroutine { taken ->
        PixelCopy.request(request, Runnable::run) { copy ->
            taken.resume(if (copy.status == PixelCopy.SUCCESS) copy.bitmap else null)
        }
    }
}

/** What the page shows under something else. What it paints on a canvas of its own can be missing. */
internal suspend fun WebView.covered(): Bitmap? {
    settle()
    return if (isLaidOut) drawToBitmap() else null
}

internal abstract class ViewHost(
    context: Context,
    protected val scope: CoroutineScope,
    private val name: String,
    bundle: String,
    sealed: Boolean = false,
    private val zoom: Int? = null
) {
    enum class Problem { OUTDATED, UNAVAILABLE }

    protected val context = MutableContextWrapper(context.applicationContext)
    protected var ready = false
        private set
    protected var closed = false
        private set
    private var stable: Job? = null
    private var crashes = 0
    var stopped by mutableStateOf(false)
        private set
    var problem by mutableStateOf<Problem?>(null)
        private set
    private var theme: JsonObject = fields()
    private val start = "$ORIGIN/assets/$bundle/index.html"
    private val policy = if (sealed) context.assets.policyOf(bundle) else null
    private val refused = sealed && policy == null
    private val headers =
        listOfNotNull("Cache-Control" to "no-store", policy?.let { "Content-Security-Policy" to it }).toMap()
    private val loader = WebViewAssetLoader.Builder()
        .addPathHandler("/assets/notes/fonts/") { file ->
            val font = when (file) {
                "Regular.otf" -> R.font.kodosi_nf_regular
                "Medium.otf" -> R.font.kodosi_nf_medium
                "SemiBold.otf" -> R.font.kodosi_nf_semibold
                "Bold.otf" -> R.font.kodosi_nf_bold
                "Heavy.otf" -> R.font.kodosi_nf_heavy
                else -> return@addPathHandler null
            }
            WebResourceResponse("font/otf", null, context.resources.openRawResource(font))
        }
        .addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(context))
        .build()
    var web by mutableStateOf(createWeb())
        private set

    init {
        web.loadUrl(start)
    }

    protected abstract fun options(): String

    protected abstract fun receive(message: JsonObject)

    protected open fun request(message: JsonObject, reply: ViewReply) = reply.send("null")

    protected open fun booted() {}

    protected open fun unloaded() {}

    protected open fun reloaded(crashed: Boolean) {}

    protected open fun follow(address: String) {}

    private fun createWeb(): WebView = sealedWeb(context).also { web ->
        web.setBackgroundColor(Color.Transparent.toArgb())
        zoom?.let { web.settings.textZoom = it }
        web.webChromeClient = object : WebChromeClient() {
            override fun onPermissionRequest(request: PermissionRequest) = request.deny()
        }
        if (!listen(web)) problem = Problem.OUTDATED
        web.webViewClient = Client()
    }

    /** Whether this is the page that shows now, and not one that ended or was replaced. */
    private fun shows(page: WebView) = !closed && !stopped && page === web

    /** Hears what the page tells and asks. An old web view cannot do that. */
    private fun listen(web: WebView): Boolean {
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) return false
        WebViewCompat.addWebMessageListener(web, "${name}Native", setOf(ORIGIN)) {
                source,
                message,
                origin,
                main,
                proxy
            ->
            if (!main || origin.toString() != ORIGIN || !shows(source)) return@addWebMessageListener
            val value =
                runCatching { RuntimeJson.parseToJsonElement(message.data.orEmpty()) as? JsonObject }.getOrNull()
                    ?: return@addWebMessageListener
            val id = value.number("request")
            if (id == null) {
                receive(value)
            } else {
                // The reply proxy belongs to the frame that made this request.
                request(value) { json -> if (shows(source)) proxy.postMessage("[$id,$json]") }
            }
        }
        return true
    }

    private inner class Client : WebViewClient() {
        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse {
            val response = loader.shouldInterceptRequest(request.url).takeUnless { refused } ?: denied()
            response.responseHeaders = headers
            return response
        }

        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            if (!shows(view)) return true
            if (request.url.toString() == start && !ready) return false
            if (request.isForMainFrame && request.hasGesture()) scope.launch { follow(request.url.toString()) }
            return true
        }

        override fun onPageFinished(view: WebView, url: String) {
            if (url == start && !closed && view === web && problem == null && !ready) boot(view)
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (view === web && request.isForMainFrame && !closed) problem = Problem.UNAVAILABLE
        }

        // A new page takes the place of one that crashed, unless that happens again and again.
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            if (!shows(view)) return true
            drop(view)
            crashes++
            stopped = crashes > 2
            if (!stopped) renew(crashed = true)
            return true
        }
    }

    /** Gives the page its options and the two ways to speak: to tell something, and to ask for an answer. */
    private fun boot(view: WebView) {
        val language = JsonPrimitive(AppLanguage.tag(context))
        view.evaluateJavascript(
            """
            (() => {
              try {
                if (window.${name}Host) return true;
                const pending = new Map();
                let request = 0;
                ${name}Native.onmessage = ({data}) => {
                  const [id, result] = JSON.parse(data);
                  const resolve = pending.get(id);
                  pending.delete(id);
                  resolve?.(result);
                };
                const ask = (type, data) => new Promise(resolve => {
                  pending.set(++request, resolve);
                  ${name}Native.postMessage(JSON.stringify({type, data, request}));
                });
                const tell = (type, data) => ${name}Native.postMessage(JSON.stringify({type, data}));
                window.${name}Host = window.${name}View.hosted(
                  {${options()}, theme: $theme, language: $language},
                  frame => tell("frame", frame)
                );
                return !!window.${name}Host;
              } catch (_) { return false; }
            })()
            """.trimIndent()
        ) { hosted ->
            if (ready || !shows(view)) return@evaluateJavascript
            if (hosted != "true") {
                problem = Problem.UNAVAILABLE
                return@evaluateJavascript
            }
            ready = true
            stable?.cancel()
            stable = scope.launch {
                delay(60_000L)
                crashes = 0
            }
            booted()
        }
    }

    private fun drop(page: WebView) {
        ready = false
        stable?.cancel()
        unloaded()
        (page.parent as? ViewGroup)?.removeView(page)
        page.destroy()
    }

    private fun renew(crashed: Boolean) {
        problem = null
        web = createWeb()
        web.loadUrl(start)
        reloaded(crashed)
    }

    protected fun call(member: String, result: ValueCallback<String>? = null) {
        if (ready && !closed) web.evaluateJavascript("${name}Host.$member", result)
    }

    fun bind(context: Context) {
        this.context.baseContext = context
    }

    open fun unbind() {
        context.baseContext = context.applicationContext
        (web.parent as? ViewGroup)?.removeView(web)
    }

    fun restyle(colors: KodosiColors, reducedMotion: Boolean = false) {
        fun Color.hex() = "#%06X".format(toArgb() and 0xffffff)
        val next = fields(
            "surface" to colors.surface.hex(), "surface-behind" to colors.well.hex(), "raised" to colors.raised.hex(),
            "lifted" to colors.lifted.hex(), "well" to colors.well.hex(), "ink" to colors.ink.hex(),
            "ink-soft" to colors.inkMuted.hex(), "ink-faint" to colors.inkFaint.hex(), "line" to colors.hairline.hex(),
            "accent" to colors.accentStrong.hex(), "scheme" to if (colors.isDark) "dark" else "light",
            "typeface" to if (KodosiType.family == KodosiType.kodosi) "app" else "system",
            "motion" to if (reducedMotion) "reduce" else "full", "paper" to if (colors.paper) "on" else "off"
        )
        if (next != theme) call("restyle($next)")
        theme = next
    }

    fun retry() {
        if (closed || (!stopped && problem == null)) return
        if (!stopped) drop(web)
        crashes = 0
        stopped = false
        renew(crashed = false)
    }

    open fun close() {
        if (closed) return
        closed = true
        stable?.cancel()
        unbind()
        if (!stopped) {
            web.stopLoading()
            web.destroy()
        }
    }

    private companion object {
        const val ORIGIN = "https://appassets.androidplatform.net"
    }
}

/** What a page that shows files of others may load, as its bundle says. Without that rule nothing is served. */
private fun AssetManager.policyOf(bundle: String): String? = try {
    open("$bundle/content-security-policy.txt").bufferedReader().use { it.readText().trim() }.ifEmpty { null }
} catch (_: IOException) {
    null
}

internal fun denied() =
    WebResourceResponse("text/plain", "UTF-8", 403, "Blocked", emptyMap(), ByteArrayInputStream(byteArrayOf()))
