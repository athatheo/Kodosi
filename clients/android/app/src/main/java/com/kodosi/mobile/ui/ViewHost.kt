package com.kodosi.mobile.ui

import android.annotation.SuppressLint
import android.content.Context
import android.content.MutableContextWrapper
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
import androidx.webkit.WebViewAssetLoader
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import com.kodosi.mobile.AppLanguage
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import java.io.ByteArrayInputStream
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

internal fun interface ViewReply {
    fun send(json: String)
}

@SuppressLint("SetJavaScriptEnabled")
internal abstract class ViewHost(
    context: Context,
    protected val scope: CoroutineScope,
    private val name: String,
    bundle: String,
    policy: String? = null,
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

    private fun createWeb(): WebView = WebView(context).also { web ->
        web.layoutParams =
            ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        web.setBackgroundColor(Color.Transparent.toArgb())
        web.settings.apply {
            javaScriptEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            domStorageEnabled = false
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            setSupportMultipleWindows(false)
            zoom?.let { textZoom = it }
        }
        web.webChromeClient = object : WebChromeClient() {
            override fun onPermissionRequest(request: PermissionRequest) = request.deny()
        }
        if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
            val channel = "${name}Native"
            WebViewCompat.addWebMessageListener(web, channel, setOf(ORIGIN)) { source, message, origin, main, proxy ->
                if (!main || origin.toString() != ORIGIN || closed || stopped || source !== this@ViewHost.web) {
                    return@addWebMessageListener
                }
                val value =
                    runCatching { RuntimeJson.parseToJsonElement(message.data.orEmpty()) as? JsonObject }.getOrNull()
                        ?: return@addWebMessageListener
                val id = value.number("request")
                if (id == null) {
                    receive(value)
                } else {
                    // The reply proxy belongs to the frame that made this request.
                    request(value) { json ->
                        if (!closed && !stopped && source === this@ViewHost.web) {
                            proxy.postMessage("[$id,$json]")
                        }
                    }
                }
            }
        } else {
            problem = Problem.OUTDATED
        }
        web.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse {
                val response = loader.shouldInterceptRequest(request.url) ?: denied()
                response.responseHeaders = headers
                return response
            }

            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                if (closed || stopped || view !== this@ViewHost.web) return true
                if (request.url.toString() == start && !ready) return false
                if (request.isForMainFrame && request.hasGesture()) scope.launch { follow(request.url.toString()) }
                return true
            }

            override fun onPageFinished(view: WebView, url: String) {
                if (url != start || closed || view !== this@ViewHost.web || problem != null || ready) return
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
                    if (closed || ready || view !== this@ViewHost.web || stopped) return@evaluateJavascript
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

            override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                if (view === this@ViewHost.web && request.isForMainFrame && !closed) {
                    problem = Problem.UNAVAILABLE
                }
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                if (closed || stopped || view !== this@ViewHost.web) return true
                ready = false
                stable?.cancel()
                unloaded()
                (view.parent as? ViewGroup)?.removeView(view)
                view.destroy()
                crashes++
                stopped = crashes > 2
                if (!stopped) {
                    problem = null
                    this@ViewHost.web = createWeb()
                    this@ViewHost.web.loadUrl(start)
                    reloaded(crashed = true)
                }
                return true
            }
        }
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
        stable?.cancel()
        unloaded()
        ready = false
        if (!stopped) {
            (web.parent as? ViewGroup)?.removeView(web)
            web.destroy()
        }
        crashes = 0
        stopped = false
        problem = null
        web = createWeb()
        web.loadUrl(start)
        reloaded(crashed = false)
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

internal fun denied() =
    WebResourceResponse("text/plain", "UTF-8", 403, "Blocked", emptyMap(), ByteArrayInputStream(byteArrayOf()))
