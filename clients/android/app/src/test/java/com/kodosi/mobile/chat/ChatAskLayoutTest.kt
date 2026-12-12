package com.kodosi.mobile.chat

import android.view.View.MeasureSpec
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "w360dp-h640dp-mdpi")
class ChatAskLayoutTest {
    @Test
    fun wrappedActionsLeaveTheCommandReadableEvenWithTheKeyboardOpen() {
        Robolectric.buildActivity(ComponentActivity::class.java).setup().use { controller ->
            val activity = controller.get()
            var details = 0
            activity.setContent {
                Box(Modifier.width(300.dp).height(116.dp)) {
                    ChatAskLayout(
                        header = { Box(Modifier.height(24.dp)) },
                        body = { Box(Modifier.height(148.dp).onGloballyPositioned { details = it.size.height }) },
                        keys = { Box(Modifier.height(78.dp)) }
                    )
                }
            }
            with(activity.window.decorView) {
                measure(
                    MeasureSpec.makeMeasureSpec(360, MeasureSpec.EXACTLY),
                    MeasureSpec.makeMeasureSpec(640, MeasureSpec.EXACTLY)
                )
                layout(0, 0, 360, 640)
            }
            assertEquals(72, details)
        }
    }
}
