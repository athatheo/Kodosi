package com.kodosi.mobile.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.computedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import kotlinx.coroutines.launch

@Stable
internal class EndFollowing(private val list: LazyListState, state: MutableState<Boolean>) : NestedScrollConnection {
    var on by state

    val behind: Boolean get() = !on && list.canScrollForward

    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
        if (source == NestedScrollSource.UserInput && available.y > 0f) on = false
        return Offset.Zero
    }
}

@Composable
internal fun rememberEndFollowing(list: LazyListState, end: Int): EndFollowing {
    val on = rememberSaveable(list) { mutableStateOf(true) }
    val following = remember(list) { EndFollowing(list, on) }
    val last by rememberUpdatedState(end)
    LaunchedEffect(list) {
        snapshotFlow { list.layoutInfo.totalItemsCount > 0 && !list.canScrollForward }
            .collect { atEnd -> if (atEnd) following.on = true }
    }
    LaunchedEffect(list) {
        snapshotFlow { following.on && list.canScrollForward && !list.isScrollInProgress }.collect {
            if (it) list.scrollToItem(last)
        }
    }
    return following
}

@Composable
internal fun LatestKey(following: EndFollowing, list: LazyListState, end: Int, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val scope = rememberCoroutineScope()
    val behind by remember(following) { computedStateOf { following.behind } }
    val sliding = snappy<IntOffset>()
    val fading = fade<Float>()
    AnimatedVisibility(
        behind,
        modifier.padding(horizontal = 8.dp),
        enter = fadeIn(fading) + slideInVertically(sliding) { it / 2 },
        exit = fadeOut(fading) + slideOutVertically(sliding) { it / 2 }
    ) {
        KodosiButton(
            onClick = {
                following.on = true
                scope.launch { list.animateScrollToItem(end) }
            },
            kind = ButtonKind.SECONDARY,
            size = ButtonSize.SMALL
        ) {
            AppIcon(AppSymbol.ARROW_DOWN, Modifier.size(11.dp), tint = colors.ink)
            Spacer(Modifier.width(6.dp))
            Text(stringResource(R.string.chat_latest))
        }
    }
}
