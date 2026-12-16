package com.kodosi.mobile.canvas

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.text.InputType
import android.view.GestureDetector
import android.view.HapticFeedbackConstants
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import android.widget.OverScroller
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.runtime.Composable
import androidx.compose.ui.geometry.Offset
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import kotlin.math.hypot

internal abstract class StreamInput(context: Context, private val feed: VideoFeed) : FrameLayout(context) {
    protected val detailPaint = Paint(Paint.FILTER_BITMAP_FLAG)
    private val detailArea = RectF()
    private val redrawDetail = { postInvalidateOnAnimation() }

    protected fun placeDetail(x: Float, y: Float, width: Float, height: Float) {
        detailArea.set(x, y, x + width, y + height)
        invalidate()
    }

    override fun dispatchDraw(canvas: Canvas) {
        super.dispatchDraw(canvas)
        if (!detailArea.isEmpty) feed.detail?.draw(canvas, detailArea, detailPaint)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        feed.redrawDetail = redrawDetail
    }

    private var pressed: String? = null
    private var lastPoint = Offset.Zero
    private var touching = false
    private var editor: InputConnection? = null
    var interactive = false
        set(value) {
            if (field == value) return
            field = value
            if (value) resumeEditor() else suspendInput()
        }
    private var clickCount = 0
    private var clickButton = ""
    private var clickX = 0f
    private var clickY = 0f
    private var releasedAt = 0L
    private val doubleTapSlop = ViewConfiguration.get(context).scaledDoubleTapSlop
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    var trackpad = false
        set(value) {
            if (field == value) return
            interrupt()
            field = value
        }
    private val reconcile = Runnable { clearAim() }
    private var scrollSpan: Float? = null
    private var held = false
    private var dragging = false
    private var holdX = 0f
    private var holdY = 0f
    private var pairAt = -1L
    private var paired = false
    private var fingers: Fingers? = null
    private val fling = OverScroller(context)
    private var flungX = 0
    private var flungY = 0
    private var flingAtX = 0f
    private var flingAtY = 0f
    private var touchStoppedFling = false
    private val flingStep = Runnable { flingFrame() }
    private var accent = 0
    private val gestures = GestureDetector(
        context,
        object : GestureDetector.SimpleOnGestureListener() {
            override fun onDown(event: MotionEvent) = true
            override fun onSingleTapUp(event: MotionEvent): Boolean {
                if (touchStoppedFling) return true
                val at = aim() ?: Offset(event.x, event.y)
                countClick("left", at.x, at.y, event.downTime)
                if (mouse("press", at.x, at.y, "left", clickCount)) {
                    mouse("release", at.x, at.y, "left", clickCount)
                    releasedAt = event.eventTime
                }
                requestFocus()
                return true
            }
            override fun onLongPress(event: MotionEvent) {
                if (!touching) return
                held = true
                dragging = false
                holdX = event.x
                holdY = event.y
                clickButton = ""
                performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
            }
            override fun onScroll(first: MotionEvent?, event: MotionEvent, dx: Float, dy: Float): Boolean {
                if (trackpad) {
                    aim(Offset(-dx, -dy))?.let { mouse("move", it.x, it.y) }
                } else {
                    mouse("wheel", event.x, event.y, dx = dx, dy = dy)
                }
                return true
            }
            override fun onFling(first: MotionEvent?, event: MotionEvent, velocityX: Float, velocityY: Float): Boolean {
                if (trackpad) return true
                flingAtX = event.x
                flingAtY = event.y
                flungX = 0
                flungY = 0
                fling.fling(
                    0,
                    0,
                    -velocityX.toInt(),
                    -velocityY.toInt(),
                    Int.MIN_VALUE,
                    Int.MAX_VALUE,
                    Int.MIN_VALUE,
                    Int.MAX_VALUE
                )
                postOnAnimation(flingStep)
                return true
            }
        }
    ).apply {
        // GestureDetector also uses this listener for double taps, whose second tap then skips onSingleTapUp.
        setOnDoubleTapListener(null)
    }

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        defaultFocusHighlightEnabled = false
    }

    protected abstract fun placement(): Placement?

    protected abstract fun move(from: Offset, to: Offset, factor: Float)

    protected open fun paste(): Boolean = false

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        feed.resize(w, h, resources.displayMetrics.density)
    }

    private fun countClick(button: String, x: Float, y: Float, pressedAt: Long) {
        val again = button == clickButton && pressedAt - releasedAt <= ViewConfiguration.getDoubleTapTimeout() &&
            hypot(x - clickX, y - clickY) <= doubleTapSlop
        clickCount = if (again) clickCount + 1 else 1
        clickButton = button
        clickX = x
        clickY = y
    }

    protected fun mouse(
        action: String,
        x: Float,
        y: Float,
        button: String = "none",
        clicks: Int = 0,
        dx: Float = 0f,
        dy: Float = 0f,
        modifiers: Int = 0
    ): Boolean {
        if (!interactive) return false
        if (feed is ScreenFeed && feed.run != null && action == "move" && button == "none" && !feed.control.value) {
            return false
        }
        if (action == "press" && pressed != null) return false
        if (action == "release" && pressed != button) return false
        if (action == "move" && button != (pressed ?: "none")) return false
        val placement = placement()
        val w = width.toFloat()
        val h = height.toFloat()
        val point = placement?.sourcePoint(x, y, w, h, clamped = pressed != null)
        if (point == null) {
            if (action == "release") cancelPress()
            return false
        }
        if (action == "press") pressed = button
        if (action == "release") pressed = null
        if (pressed != null) lastPoint = point
        if (feed is ScreenFeed && feed.run != null && action != "wheel") {
            feed.aiming.value = point
            if (action == "press") feed.windowClicks.value++
        }
        val fit = placement.fit(w, h)
        feed.input(
            fields(
                "kind" to "mouse",
                "action" to action,
                "x" to point.x,
                "y" to point.y,
                "button" to button,
                "clicks" to clicks,
                "deltaX" to (dx / fit),
                "deltaY" to (dy / fit), "modifiers" to modifiers
            )
        )
        return true
    }

    private fun clearAim() {
        removeCallbacks(reconcile)
        (feed as? ScreenFeed)?.aiming?.value = null
    }

    private fun aim(delta: Offset = Offset.Zero): Offset? {
        if (!trackpad || feed !is ScreenFeed) return null
        val location = feed.trackpadPoint(delta, width.toFloat(), height.toFloat()) ?: return null
        if (delta != Offset.Zero) reconcileAim()
        return location
    }

    private fun reconcileAim() {
        removeCallbacks(reconcile)
        // A window can report no pointer. The next tap must land where the arrow stopped.
        if (!dragging && (feed as? ScreenFeed)?.run == null) postDelayed(reconcile, 180L)
    }

    private fun rightClick(x: Float, y: Float) {
        val at = aim() ?: Offset(x, y)
        if (mouse("press", at.x, at.y, "right", 1)) mouse("release", at.x, at.y, "right", 1)
    }

    private class Fingers(event: MotionEvent) {
        val first = Offset(event.getX(0), event.getY(0))
        val second = Offset(event.getX(1), event.getY(1))
        val center get() = (first + second) / 2f
        val span get() = (first - second).getDistance()

        fun moved(since: Fingers, slop: Int) =
            (first - since.first).getDistance() > slop || (second - since.second).getDistance() > slop
    }

    private fun touch(event: MotionEvent) {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                paired = false
                touchStoppedFling = !fling.isFinished
                stopFling()
            }

            MotionEvent.ACTION_POINTER_DOWN -> {
                if (!paired) {
                    val cancel = MotionEvent.obtain(event)
                    cancel.action = MotionEvent.ACTION_CANCEL
                    gestures.onTouchEvent(cancel)
                    cancel.recycle()
                }
                paired = true
                if (dragging) {
                    cancelPress()
                    clearAim()
                }
                fingers = if (event.pointerCount == 2) Fingers(event) else null
                scrollSpan = if (trackpad && feed is ScreenFeed) fingers?.span else null
                pairAt = if (event.pointerCount == 2 && !held) event.eventTime else -1L
                held = false
                dragging = false
            }

            MotionEvent.ACTION_POINTER_UP -> {
                val start = fingers
                val quick = pairAt >= 0 && event.eventTime - pairAt <= ViewConfiguration.getLongPressTimeout()
                if (start != null && quick && !Fingers(event).moved(start, touchSlop)) {
                    rightClick(start.center.x, start.center.y)
                }
                fingers = null
                pairAt = -1L
            }

            MotionEvent.ACTION_MOVE -> {
                if (paired) {
                    val last = fingers ?: return
                    val next = Fingers(event)
                    if (pairAt >= 0 && !next.moved(last, touchSlop)) return
                    pairAt = -1L
                    // Compare with the initial spacing so a gradual pinch can take over a scroll.
                    val span = scrollSpan
                    if (span != null && kotlin.math.abs(span - next.span) >= touchSlop) scrollSpan = null
                    val location = if (scrollSpan != null) aim() else null
                    if (location != null) {
                        val delta = last.center - next.center
                        mouse("wheel", location.x, location.y, dx = delta.x, dy = delta.y)
                    } else {
                        val factor = if (last.span > 0 && next.span > 0) next.span / last.span else 1f
                        move(last.center, next.center, factor)
                    }
                    fingers = next
                    return
                }
                if (held && !dragging && hypot(event.x - holdX, event.y - holdY) > touchSlop) {
                    val at = aim() ?: Offset(holdX, holdY)
                    dragging = mouse("press", at.x, at.y, "left", 1)
                    held = dragging
                }
                if (dragging) {
                    val at = aim(Offset(event.x - holdX, event.y - holdY)) ?: Offset(event.x, event.y)
                    mouse("move", at.x, at.y, "left")
                    holdX = event.x
                    holdY = event.y
                }
            }

            MotionEvent.ACTION_CANCEL -> interrupt()

            MotionEvent.ACTION_UP -> {
                val dragged = dragging
                dragging = false
                if (dragged && trackpad) {
                    // The last move is authoritative even if the host pointer is still catching up.
                    releaseLastPoint()
                    reconcileAim()
                } else if (dragged) {
                    mouse("release", event.x, event.y, "left", 1)
                } else if (held) {
                    rightClick(holdX, holdY)
                }
                held = false
                fingers = null
                pairAt = -1L
            }
        }
    }

    private fun cancelPress() {
        if (pressed == null) return
        if (feed is BrowserFeed) {
            pressed = null
            feed.input(fields("kind" to "cancelInput"))
        } else {
            releaseLastPoint()
        }
    }

    private fun releaseLastPoint() {
        val button = pressed ?: return
        pressed = null
        feed.input(
            fields(
                "kind" to "mouse",
                "action" to "release",
                "x" to lastPoint.x,
                "y" to lastPoint.y,
                "button" to button,
                "clicks" to 1
            )
        )
    }

    private fun interrupt() {
        cancelPress()
        touching = false
        held = false
        dragging = false
        clickButton = ""
        pairAt = -1L
        fingers = null
        accent = 0
        clearAim()
        stopFling()
    }

    private fun flingFrame() {
        if (!fling.computeScrollOffset()) return
        val dx = fling.currX - flungX
        val dy = fling.currY - flungY
        flungX = fling.currX
        flungY = fling.currY
        if (dx != 0 || dy != 0) mouse("wheel", flingAtX, flingAtY, dx = dx.toFloat(), dy = dy.toFloat())
        postOnAnimation(flingStep)
    }

    private fun stopFling() {
        fling.forceFinished(true)
        removeCallbacks(flingStep)
    }

    private fun suspendInput() {
        editor = null
        interrupt()
    }

    private fun resumeEditor() {
        if (interactive && editor == null && isFocused && hasWindowFocus()) {
            context.getSystemService(InputMethodManager::class.java).restartInput(this)
        }
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (hasWindowFocus) resumeEditor() else suspendInput()
    }

    override fun onDetachedFromWindow() {
        if (feed.redrawDetail === redrawDetail) feed.redrawDetail = null
        suspendInput()
        super.onDetachedFromWindow()
    }

    @android.annotation.SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (!interactive) return false
        if (event.getToolType(0) != MotionEvent.TOOL_TYPE_MOUSE) {
            if (event.actionMasked == MotionEvent.ACTION_DOWN) touching = true
            if (!touching) return true
            touch(event)
            val received = paired || gestures.onTouchEvent(event)
            if (event.actionMasked == MotionEvent.ACTION_UP) touching = false
            return received
        }
        val modifiers = modifiers(event.metaState)
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                requestFocus()
                val button = when {
                    event.buttonState and MotionEvent.BUTTON_SECONDARY != 0 -> "right"
                    event.buttonState and MotionEvent.BUTTON_TERTIARY != 0 -> "middle"
                    else -> "left"
                }
                countClick(button, event.x, event.y, event.eventTime)
                mouse("press", event.x, event.y, button, clickCount, modifiers = modifiers)
            }

            MotionEvent.ACTION_MOVE -> pressed?.let { mouse("move", event.x, event.y, it, modifiers = modifiers) }

            MotionEvent.ACTION_UP -> pressed?.let {
                releasedAt = event.eventTime
                mouse("release", event.x, event.y, it, clickCount, modifiers = modifiers)
            }

            MotionEvent.ACTION_CANCEL -> interrupt()
        }
        return true
    }
    override fun onHoverEvent(event: MotionEvent): Boolean {
        mouse("move", event.x, event.y, modifiers = modifiers(event.metaState))
        return true
    }
    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        if (event.action == MotionEvent.ACTION_SCROLL) {
            mouse(
                "wheel",
                event.x,
                event.y,
                dx = -event.getAxisValue(MotionEvent.AXIS_HSCROLL) * 40,
                dy =
                    -event.getAxisValue(MotionEvent.AXIS_VSCROLL) * 40,
                modifiers = modifiers(event.metaState)
            )
            return true
        }
        return super.onGenericMotionEvent(event)
    }

    fun showKeyboard() {
        requestFocus()
        context.getSystemService(InputMethodManager::class.java).showSoftInput(this, 0)
    }

    fun hideKeyboard() {
        context.getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(windowToken, 0)
    }

    private fun modifiers(state: Int): Int = (if (state and KeyEvent.META_ALT_MASK != 0) 1 else 0) or
        (if (state and KeyEvent.META_CTRL_MASK != 0) 2 else 0) or
        (if (state and KeyEvent.META_META_MASK != 0) 4 else 0) or
        (if (state and KeyEvent.META_SHIFT_MASK != 0) 8 else 0)
    override fun onCheckIsTextEditor() = true
    override fun onCreateInputConnection(out: EditorInfo): InputConnection {
        out.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
        out.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        return object : BaseInputConnection(this, false) {
            private var composing = ""

            // A queued keyboard callback may arrive after a new picture or editor.
            private fun current() = editor === this && interactive && isAttachedToWindow && isFocused

            override fun closeConnection() {
                if (editor === this) editor = null
                composing = ""
                super.closeConnection()
            }

            override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
                if (!current()) return false
                composing = ""
                feed.input(fields("kind" to "text", "text" to text.toString()))
                return true
            }
            override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
                if (!current()) return false
                composing = text.toString()
                return true
            }
            override fun finishComposingText(): Boolean =
                if (composing.isEmpty()) current() else commitText(composing, 1)
            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                if (!current()) return false
                repeat(beforeLength.coerceAtMost(1024)) { key("Backspace", "Backspace", 8) }
                repeat(afterLength.coerceAtMost(1024)) { key("Delete", "Delete", 46) }
                return true
            }

            override fun performContextMenuAction(id: Int): Boolean {
                if (!current()) return false
                if (id != android.R.id.paste && id != android.R.id.pasteAsPlainText) return false
                if (paste()) key("v", "KeyV", 86, CONTROL)
                return true
            }
            override fun sendKeyEvent(event: KeyEvent): Boolean = current() && this@StreamInput.dispatchKeyEvent(event)
        }.also { editor = it }
    }

    private fun key(value: String, code: String, number: Int, modifiers: Int = 0) {
        feed.input(
            fields(
                "kind" to "key",
                "action" to "down",
                "key" to value,
                "code" to code,
                "keyCode" to number,
                "modifiers" to modifiers
            )
        )
        feed.input(
            fields(
                "kind" to "key",
                "action" to "up",
                "key" to value,
                "code" to code,
                "keyCode" to number,
                "modifiers" to modifiers
            )
        )
    }
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (!interactive) return super.onKeyDown(keyCode, event)
        val named = when (keyCode) {
            KeyEvent.KEYCODE_ENTER -> Triple("Enter", "Enter", 13)
            KeyEvent.KEYCODE_DEL -> Triple("Backspace", "Backspace", 8)
            KeyEvent.KEYCODE_FORWARD_DEL -> Triple("Delete", "Delete", 46)
            KeyEvent.KEYCODE_TAB -> Triple("Tab", "Tab", 9)
            KeyEvent.KEYCODE_ESCAPE -> Triple("Escape", "Escape", 27)
            KeyEvent.KEYCODE_DPAD_LEFT -> Triple("ArrowLeft", "ArrowLeft", 37)
            KeyEvent.KEYCODE_DPAD_UP -> Triple("ArrowUp", "ArrowUp", 38)
            KeyEvent.KEYCODE_DPAD_RIGHT -> Triple("ArrowRight", "ArrowRight", 39)
            KeyEvent.KEYCODE_DPAD_DOWN -> Triple("ArrowDown", "ArrowDown", 40)
            else -> null
        }
        val modifiers = modifiers(event.metaState)
        if (keyCode == KeyEvent.KEYCODE_PASTE) {
            if (!paste()) return super.onKeyDown(keyCode, event)
            key("v", "KeyV", 86, CONTROL)
            return true
        }
        if (named != null) {
            key(named.first, named.second, named.third, modifiers)
            return true
        }
        val char = event.getUnicodeChar(
            event.metaState and (KeyEvent.META_CTRL_MASK or KeyEvent.META_ALT_MASK or KeyEvent.META_META_MASK).inv()
        )
        if (char == 0) return super.onKeyDown(keyCode, event)
        if (char and KeyCharacterMap.COMBINING_ACCENT != 0) {
            accent = char and KeyCharacterMap.COMBINING_ACCENT_MASK
            return true
        }
        val composed = KeyCharacterMap.getDeadChar(accent, char).takeIf { accent != 0 && it != 0 }
        accent = 0
        val text = String(Character.toChars(composed ?: char))
        if (modifiers and 7 == 0) {
            feed.input(fields("kind" to "text", "text" to text))
        } else {
            if (modifiers == CONTROL && text == "v") paste()
            key(text, "Key${text.uppercase()}", text.uppercase().first().code, modifiers)
        }
        return true
    }

    private companion object {
        const val CONTROL = 2
    }
}

@Composable
internal fun KeyboardButton(input: StreamInput?, enabled: Boolean) {
    if (WindowInsets.isImeVisible) {
        ActionIcon(AppSymbol.HIDE_KEYBOARD, R.string.hide_keyboard, { input?.hideKeyboard() })
    } else {
        ActionIcon(AppSymbol.KEYBOARD, R.string.keyboard, { input?.showKeyboard() }, enabled = enabled)
    }
}
