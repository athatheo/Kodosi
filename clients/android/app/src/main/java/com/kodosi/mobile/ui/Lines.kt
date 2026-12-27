package com.kodosi.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import java.text.NumberFormat

/** Things beside each other, all in the middle of the row. */
@Composable
fun SpacedRow(gap: Dp, modifier: Modifier = Modifier, content: @Composable RowScope.() -> Unit) {
    Row(modifier, Arrangement.spacedBy(gap), Alignment.CenterVertically, content)
}

/** The first of these lines that has room as a whole, or none of them. */
@Composable
fun FirstThatFits(lines: List<@Composable () -> Unit>, modifier: Modifier = Modifier) {
    Layout(lines, modifier) { choices, constraints ->
        val free = constraints.copy(minWidth = 0, maxWidth = Constraints.Infinity)
        val line = choices.firstNotNullOfOrNull { (line) ->
            line.measure(free).takeIf { it.width <= constraints.maxWidth }
        }
        layout(line?.width ?: 0, line?.height ?: 0) { line?.placeRelative(0, 0) }
    }
}

/** Keep text on one line. Truncate it where [cut] specifies. */
@Composable
fun OneLine(
    text: String,
    style: TextStyle,
    color: Color,
    modifier: Modifier = Modifier,
    cut: TextOverflow = TextOverflow.Ellipsis
) {
    Text(text, modifier, color, style = style, overflow = cut, maxLines = 1)
}

@Composable
fun SelectableWords(text: String) {
    val links = LocalLinkOpener.current
    val colors = KodosiTheme.colors
    val content = remember(text, colors.accent, links) {
        buildAnnotatedString {
            append(text)
            LinkPolicy.inText(text).forEach { link ->
                addLink(linkTo(link.address, colors, links), link.range.first, link.range.last + 1)
            }
        }
    }
    SelectionContainer {
        Text(content, style = KodosiType.body, color = KodosiTheme.colors.ink)
    }
}

internal fun linkTo(address: String, colors: KodosiColors, links: LinkOpener) = LinkAnnotation.Clickable(
    address,
    TextLinkStyles(style = SpanStyle(color = colors.accent, textDecoration = TextDecoration.Underline))
) { links.open(address) }

@Composable
internal fun percentWords(percent: Int): String {
    val locale = LocalConfiguration.current.locales[0]
    return remember(percent, locale) { NumberFormat.getPercentInstance(locale).format(percent / 100.0) }
}
