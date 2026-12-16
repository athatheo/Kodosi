package com.kodosi.mobile.canvas

import android.annotation.SuppressLint
import android.content.ClipboardManager
import android.content.Context
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.SurfaceTexture
import android.view.TextureView
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.IntSize

internal val RESTING = ColorMatrix().apply {
    setSaturation(0.55f)
    postConcat(ColorMatrix().apply { setScale(0.5f, 0.5f, 0.5f, 1f) })
}

@SuppressLint("ViewConstructor")
internal class ScreenSurface(context: Context, private val feed: ScreenFeed) :
    StreamInput(context, feed),
    TextureView.SurfaceTextureListener {
    private val video = TextureView(context).also {
        addView(it, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        it.surfaceTextureListener = this
        feed.keptTexture()?.let(it::setSurfaceTexture)
    }
    private val committed = Runnable { video.surfaceTexture?.let(feed::textureUpdated) }
    private var resting = false
    private var placement: Placement? = null
    private var region: FrameRegion? = null
    private var pictureSize: IntSize? = null

    fun place(placement: Placement?, region: FrameRegion?, pictureSize: IntSize?) {
        if (this.placement == placement && this.region == region && this.pictureSize == pictureSize) return
        this.placement = placement
        this.region = region
        this.pictureSize = pictureSize
        place()
    }

    private fun place() {
        if (width <= 0 || height <= 0) return
        val viewWidth = width.toFloat()
        val viewHeight = height.toFloat()
        val placement = placement
        val shown = if (placement != null) {
            placement.viewRect(
                region ?: FrameRegion(0f, 0f, placement.sourceWidth, placement.sourceHeight),
                viewWidth,
                viewHeight
            )
        } else {
            val picture = pictureSize ?: return
            val fit = minOf(viewWidth / picture.width, viewHeight / picture.height)
            FrameRegion(
                (viewWidth - picture.width * fit) / 2,
                (viewHeight - picture.height * fit) / 2,
                picture.width * fit,
                picture.height * fit
            )
        }
        video.setTransform(
            Matrix().apply {
                setScale(shown.width / viewWidth, shown.height / viewHeight)
                postTranslate(shown.x, shown.y)
            }
        )
        placeDetail(shown.x, shown.y, shown.width, shown.height)
    }

    fun rest(on: Boolean) {
        if (resting == on) return
        resting = on
        detailPaint.colorFilter = if (on) ColorMatrixColorFilter(RESTING) else null
        video.setLayerPaint(if (on) Paint(detailPaint) else null)
        invalidate()
    }

    override fun placement() = feed.placement(width.toFloat(), height.toFloat())

    override fun paste(): Boolean {
        if (feed.run != null) return false
        val clip = context.getSystemService(ClipboardManager::class.java).primaryClip
        val text = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString()
        if (!text.isNullOrEmpty() && text.encodeToByteArray().size <= MOST_PASTED) feed.clipboard(text)
        return true
    }

    override fun move(from: Offset, to: Offset, factor: Float) =
        feed.move(from, to, factor, width.toFloat(), height.toFloat())

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        place()
        super.onSizeChanged(w, h, oldw, oldh)
    }

    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) =
        feed.textureMade(texture, this.width, this.height, resources.displayMetrics.density)

    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) = Unit

    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
        removeCallbacks(committed)
        feed.textureLeft(texture)
        return false
    }

    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) {
        feed.textureUpdated(texture)
        // RenderThread may latch the new timestamp after this callback. A
        // static screen need not produce another frame to reveal it.
        postOnAnimation(committed)
    }

    private companion object {
        const val MOST_PASTED = 1024 * 1024
    }
}
