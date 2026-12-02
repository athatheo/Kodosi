package com.kodosi.mobile.ui

import android.annotation.SuppressLint
import android.view.View
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import com.kodosi.mobile.reachOnyx
import java.lang.reflect.Method
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Cleans the ghosts that an e-paper display's quick updates leave behind, or null when the app does not draw for
 * e-paper.
 */
val LocalScreenRefresh = staticCompositionLocalOf<(() -> Unit)?> { null }

/** Gives [content] a [LocalScreenRefresh] that redraws the whole screen. */
@Composable
fun ScreenRefresh(content: @Composable () -> Unit) {
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    var flash by remember { mutableStateOf<Color?>(null) }
    val refresh: () -> Unit = remember(view, scope) {
        {
            scope.launch {
                // Lets the menu that asked for it close first, so that no ghost of it stays.
                delay(SETTLE_MILLIS)
                if (!OnyxScreen.refresh(view.rootView)) {
                    flash = Color.Black
                    delay(FLASH_MILLIS)
                    flash = Color.White
                    delay(FLASH_MILLIS)
                    flash = null
                }
            }
        }
    }
    CompositionLocalProvider(LocalScreenRefresh provides refresh) {
        Box {
            content()
            flash?.let { Box(Modifier.fillMaxSize().background(it)) }
        }
    }
}

// BOOX firmware adds View.refreshScreen(left, top, right, bottom, mode) for its own apps, which KOReader and Readest
// call as well. Without it, a black and then a white screen drives every pixel through both ends, as Mihon does.
private object OnyxScreen {
    /** The full update of all 16 grays as KOReader and Readest ask for it, where the firmware does not name it. */
    private const val FULL_GRAYS = 34

    private val refreshScreen: Method? by lazy {
        if (!reachOnyx()) return@lazy null
        val place = Int::class.javaPrimitiveType
        runCatching { View::class.java.getMethod("refreshScreen", place, place, place, place, place) }.getOrNull()
    }

    private val fullGrays: Int by lazy { namedMode("UI_GC_MODE") ?: FULL_GRAYS }

    // BOOX's framework names the number of each update mode, which can differ between firmware, and its own SDK
    // reads them from there.
    @SuppressLint("PrivateApi")
    private fun namedMode(name: String): Int? =
        runCatching { Class.forName("android.onyx.ViewUpdateHelper").getField(name).getInt(null) }.getOrNull()

    fun refresh(view: View): Boolean {
        val method = refreshScreen ?: return false
        return runCatching { method.invoke(view, 0, 0, view.width, view.height, fullGrays) }.isSuccess
    }
}

private const val SETTLE_MILLIS = 150L
private const val FLASH_MILLIS = 100L
