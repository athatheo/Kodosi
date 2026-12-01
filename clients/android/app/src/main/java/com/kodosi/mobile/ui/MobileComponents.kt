package com.kodosi.mobile.ui

import androidx.annotation.StringRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.Refused
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** Draws [symbol] in its line form, or in its solid form when [solid] is set. */
@Composable
fun AppIcon(
    symbol: AppSymbol,
    modifier: Modifier = Modifier,
    description: String? = null,
    tint: Color = KodosiTheme.colors.inkMuted,
    solid: Boolean = false
) {
    Icon(
        painter = remember(symbol, solid) { OutlinePainter(outline(if (solid) symbol.solid else symbol.line)) },
        contentDescription = description,
        tint = tint,
        modifier = modifier.size(16.dp)
    )
}

private val outlines = ConcurrentHashMap<String, Path>()

private fun outline(data: String): Path = outlines.getOrPut(data) { PathParser().parsePathString(data).toPath() }

private class OutlinePainter(private val shape: Path) : Painter() {
    private var alpha = 1f
    private var filter: ColorFilter? = null

    override val intrinsicSize = Size(GRID, GRID)

    override fun applyAlpha(alpha: Float): Boolean {
        this.alpha = alpha
        return true
    }

    override fun applyColorFilter(colorFilter: ColorFilter?): Boolean {
        filter = colorFilter
        return true
    }

    override fun DrawScope.onDraw() = scale(size.width / GRID, size.height / GRID, Offset.Zero) {
        drawPath(shape, Color.Black, alpha, colorFilter = filter)
    }
}

private const val GRID = 24f

@Composable
fun ActionIcon(
    symbol: AppSymbol,
    @StringRes label: Int,
    onClick: () -> Unit,
    enabled: Boolean = true,
    open: Boolean = false,
    face: Dp = 32.dp
) {
    val colors = KodosiTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val hovered by interaction.collectIsHoveredAsState()
    val focused by interaction.collectIsFocusedAsState()
    val scale by animateFloatAsState(
        if (pressed) 0.9f else 1f,
        snappy(),
        label = "icon press"
    )
    Box(
        Modifier.size(maxOf(48.dp, face)).clickable(
            interaction,
            indication = null,
            enabled = enabled,
            role = Role.Button,
            onClick = onClick
        ),
        contentAlignment = Alignment.Center
    ) {
        val shape = RoundedCornerShape(face * 0.28f)
        Box(
            Modifier.size(face).graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
                .then(
                    if (open) {
                        Modifier.raised(colors, shape, fill = colors.lifted)
                    } else {
                        Modifier.background(
                            colors.ink.copy(
                                alpha = if (pressed) {
                                    0.13f
                                } else if (hovered || focused) {
                                    0.08f
                                } else {
                                    0f
                                }
                            ),
                            shape
                        )
                    }
                )
                .border(1.5.dp, if (focused) colors.accent.copy(alpha = 0.55f) else Color.Transparent, shape),
            contentAlignment = Alignment.Center
        ) {
            AppIcon(
                symbol,
                Modifier.size(if (face <= 24.dp) 11.dp else 14.dp),
                description = stringResource(label),
                tint = if (!enabled) {
                    colors.inkFaint
                } else if (open || hovered ||
                    pressed
                ) {
                    colors.ink
                } else {
                    colors.inkMuted
                }
            )
        }
    }
}

@Composable
fun PageHeader(
    title: String,
    back: (() -> Unit)? = null,
    titleContent: (@Composable () -> Unit)? = null,
    actions: @Composable () -> Unit = {}
) {
    val colors = KodosiTheme.colors
    if (back == null) {
        Row(
            Modifier.fillMaxWidth().statusBarsPadding().padding(start = 16.dp, end = 12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                title,
                style = KodosiType.large,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).padding(top = 24.dp, bottom = 14.dp).semantics { heading() }
            )
            actions()
        }
        return
    }
    Row(
        Modifier.fillMaxWidth().statusBarsPadding().defaultMinSize(minHeight = 56.dp).padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        ActionIcon(AppSymbol.BACK, R.string.back, back)
        Box(Modifier.weight(1f).padding(start = 12.dp)) {
            if (titleContent != null) {
                titleContent()
            } else {
                Text(
                    title,
                    style = KodosiType.headline,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.semantics { heading() }
                )
            }
        }
        actions()
    }
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        style = KodosiType.headline,
        color = KodosiTheme.colors.ink,
        modifier = modifier.padding(top = 22.dp, bottom = 10.dp).semantics { heading() }
    )
}

@Composable
fun EmptyState(
    title: String,
    detail: String? = null,
    symbol: AppSymbol = AppSymbol.PROJECTS,
    action: @Composable () -> Unit = {}
) {
    val colors = KodosiTheme.colors
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 48.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        AppIcon(symbol, modifier = Modifier.size(36.dp), tint = colors.accent)
        Text(title, style = KodosiType.headline, color = colors.ink, textAlign = TextAlign.Center)
        if (detail !=
            null
        ) {
            Text(detail, style = KodosiType.callout, color = colors.inkMuted, textAlign = TextAlign.Center)
        }
        action()
    }
}

@Composable
fun PersonAvatar(name: String, id: String = name, size: Dp = 28.dp, own: Boolean = false) {
    val colors = KodosiTheme.colors
    val color = if (own) colors.accent else personTint(id)
    val initials = remember(name) {
        name.split(" ").filter {
            it.isNotBlank()
        }.take(2).mapNotNull { it.firstOrNull() }.joinToString("").uppercase().ifEmpty { "·" }
    }
    Box(
        Modifier.size(size).background(
            if (colors.paper) {
                SolidColor(color)
            } else {
                Brush.linearGradient(
                    listOf(
                        lerp(color, Color.White, 0.18f),
                        color,
                        lerp(color, Color.Black, 0.16f)
                    )
                )
            },
            CircleShape
        ),
        contentAlignment = Alignment.Center
    ) {
        BasicText(
            initials,
            Modifier.layout { measurable, constraints ->
                val letters = measurable.measure(Constraints())
                val fit = minOf(1f, constraints.maxWidth * INITIALS_WIDTH / letters.width)
                layout(constraints.maxWidth, constraints.maxHeight) {
                    letters.placeWithLayer(
                        (constraints.maxWidth - letters.width) / 2,
                        (constraints.maxHeight - letters.height) / 2
                    ) {
                        scaleX = fit
                        scaleY = fit
                    }
                }
            },
            style = TextStyle(
                color = if (own) colors.onAccent else Color.White,
                fontFamily = KodosiLetters,
                fontSize = with(LocalDensity.current) { (size * (INITIAL_HEIGHT / KODOSI_CAP_HEIGHT)).toSp() }
            ),
            softWrap = false,
            maxLines = 1
        )
    }
}

// Kodosi NF has capitals only. Android draws a letter that it does not have in the system font.
private val KodosiLetters = FontFamily(Font(R.font.kodosi_nf_heavy))

// The height of a Kodosi NF capital, as a share of the font size.
private const val KODOSI_CAP_HEIGHT = 0.7f

// The height of an initial and the most width that the initials take, as shares of the circle.
private const val INITIAL_HEIGHT = 0.31f
private const val INITIALS_WIDTH = 0.7f

@Composable
fun ProjectMark(id: String, size: Dp = 38.dp) {
    val colors = KodosiTheme.colors
    val tint = projectTint(id)
    val seed = identityHash(id)
    val shape = RoundedCornerShape(size * 0.3f)
    Canvas(
        Modifier.size(
            size
        ).shadow(size * 0.1f, shape, ambientColor = colors.shadow, spotColor = colors.shadow).background(
            if (colors.paper) {
                SolidColor(tint)
            } else {
                Brush.linearGradient(
                    listOf(
                        lerp(tint, Color.White, 0.16f),
                        lerp(tint, Color.Black, 0.08f),
                        lerp(tint, Color.Black, 0.34f)
                    )
                )
            },
            shape
        )
    ) {
        val gap = this.size.width * 0.07f
        val inset = this.size.width * 0.2f
        val tile = (this.size.width - inset * 2 - gap) / 2
        for (y in 0..1) {
            for (x in 0..1) {
                val lit = ((seed shr (y * 2 + x + 3)) and 1uL) == 1uL || y * 2 + x == (seed % 4uL).toInt()
                drawRoundRect(
                    Color.White.copy(alpha = if (lit) 0.92f else 0.28f),
                    Offset(inset + x * (tile + gap), inset + y * (tile + gap)),
                    Size(tile, tile),
                    CornerRadius(tile * 0.28f)
                )
            }
        }
    }
}

@Composable
fun ConfirmDialog(
    title: String,
    message: String,
    action: String,
    dismiss: () -> Unit,
    confirm: () -> Unit,
    destructive: Boolean = false
) {
    KodosiDialog(
        onDismissRequest = dismiss,
        title = { Text(title) },
        text = { Text(message, Modifier.verticalScroll(rememberScrollState())) },
        confirmButton = {
            KodosiButton(action, onClick = confirm, kind = if (destructive) ButtonKind.DANGER else ButtonKind.PRIMARY)
        },
        dismissButton = { KodosiTextButton(onClick = dismiss) { Text(stringResource(R.string.cancel)) } }
    )
}

@Composable
fun TextEntryDialog(
    title: String,
    label: String,
    initial: String = "",
    action: String = stringResource(R.string.save),
    allowBlank: Boolean = false,
    extra: (@Composable () -> Unit)? = null,
    dismiss: () -> Unit,
    submit: suspend (String) -> Unit
) {
    val text = rememberTextFieldState(initial)
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    KodosiDialog(
        onDismissRequest = { if (!busy) dismiss() },
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                KodosiField(text, label = label, modifier = Modifier.fillMaxWidth(), enabled = !busy)
                extra?.invoke()
                error?.let { ErrorNote(it) }
                if (busy) ProgressCaption(stringResource(R.string.working))
            }
        },
        confirmButton = {
            KodosiButton(enabled = !busy && (allowBlank || text.text.isNotBlank()), onClick = {
                error = null
                busy = true
                scope.launch {
                    try {
                        submit(text.text.toString())
                        dismiss()
                    } catch (failure: CancellationException) {
                        throw failure
                    } catch (_: Refused) {
                    } catch (failure: Exception) {
                        error = failure.localizedMessage
                    } finally {
                        busy = false
                    }
                }
            }) { Text(action) }
        },
        dismissButton = {
            KodosiTextButton(onClick = dismiss, enabled = !busy) { Text(stringResource(R.string.cancel)) }
        }
    )
}

@Composable
fun SelectableWords(text: String, modifier: Modifier = Modifier, markdown: Boolean = false) {
    val content = rememberWords(text, markdown)
    SelectionContainer {
        Text(content, style = KodosiType.body, color = KodosiTheme.colors.ink, modifier = modifier)
    }
}

@Composable
fun rememberWords(text: String, markdown: Boolean): AnnotatedString {
    val links = LocalLinkOpener.current
    val colors = KodosiTheme.colors
    return remember(text, markdown, colors.accent, colors.ink, links) {
        buildAnnotatedString {
            val named = mutableListOf<IntRange>()
            for (run in if (markdown) InlineMarkdown.runs(text) else listOf(InlineMarkdown.Run(text))) {
                val start = length
                appendRun(run, colors, links)
                if (run.code || run.link != null) named += start until length
            }
            LinkPolicy.inText(toAnnotatedString().text).forEach { link ->
                if (named.none { it.first <= link.range.last && link.range.first <= it.last }) {
                    addLink(linkTo(link.address, colors, links), link.range.first, link.range.last + 1)
                }
            }
        }
    }
}

fun AnnotatedString.Builder.appendRun(run: InlineMarkdown.Run, colors: KodosiColors, links: LinkOpener) {
    val start = length
    append(run.text)
    if (run.strong || run.emphasis || run.code || run.struck) {
        addStyle(
            SpanStyle(
                fontWeight = if (run.strong) FontWeight.SemiBold else null,
                fontStyle = if (run.emphasis) FontStyle.Italic else null,
                fontFamily = if (run.code) FontFamily.Monospace else null,
                // Scale monospace down to match the optical size of body text.
                fontSize = if (run.code) 0.9.em else TextUnit.Unspecified,
                background = if (run.code) colors.ink.copy(alpha = 0.07f) else Color.Unspecified,
                textDecoration = if (run.struck) TextDecoration.LineThrough else null
            ),
            start,
            length
        )
    }
    run.link?.let { address -> addLink(linkTo(address, colors, links), start, length) }
}

private fun linkTo(address: String, colors: KodosiColors, links: LinkOpener) = LinkAnnotation.Clickable(
    address,
    TextLinkStyles(style = SpanStyle(color = colors.accent, textDecoration = TextDecoration.Underline))
) { links.open(address) }

@Composable
fun ListLine(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    leading: (@Composable () -> Unit)? = null,
    trailing: @Composable () -> Unit = {}
) {
    val colors = KodosiTheme.colors
    val stacked = LocalDensity.current.fontScale >= 1.5f
    val hasSubtitle = !subtitle.isNullOrBlank()
    Layout(
        modifier = modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp),
        content = {
            Box(contentAlignment = Alignment.Center) { leading?.invoke() }
            Text(title, style = KodosiType.body, color = colors.ink)
            if (hasSubtitle) Text(subtitle, style = KodosiType.footnote, color = colors.inkMuted)
            androidx.compose.foundation.layout.FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
                itemVerticalAlignment = Alignment.CenterVertically
            ) {
                trailing()
            }
        }
    ) { items, constraints ->
        // Menus measure rows with unbounded width; avoid arithmetic on Constraints.Infinity.
        val bounded = constraints.hasBoundedWidth
        val loose = constraints.copy(minWidth = 0, minHeight = 0, maxHeight = Constraints.Infinity)
        val mark = items[0].measure(loose)
        val markSpace = if (leading == null) 0 else maxOf(28.dp.roundToPx(), mark.width) + 12.dp.roundToPx()
        val bodyWidth = if (bounded) (constraints.maxWidth - markSpace).coerceAtLeast(0) else Constraints.Infinity
        val accessory = items.last().measure(loose.copy(maxWidth = bodyWidth))
        val space = if (accessory.width > 0) 12.dp.roundToPx() else 0
        val inline = !stacked && (
            !bounded || accessory.width + space <= bodyWidth * 2 / 5 ||
                items[1].maxIntrinsicWidth(Constraints.Infinity) + accessory.width + space <= bodyWidth
            )
        val wordsWidth = if (bounded && inline) (bodyWidth - accessory.width - space).coerceAtLeast(0) else bodyWidth
        val words = items[1].measure(loose.copy(maxWidth = wordsWidth))
        val detail = if (hasSubtitle) items[2].measure(loose.copy(maxWidth = wordsWidth)) else null
        val wordsHeight = words.height + (detail?.let { it.height + 2.dp.roundToPx() } ?: 0)
        val accessorySpace = if (!inline && accessory.height > 0) 10.dp.roundToPx() else 0
        val height = maxOf(
            36.dp.roundToPx(),
            mark.height,
            if (inline) maxOf(wordsHeight, accessory.height) else wordsHeight + accessorySpace + accessory.height
        )
        val body = maxOf(words.width, detail?.width ?: 0)
        val width = when {
            bounded -> constraints.maxWidth
            inline -> markSpace + body + space + accessory.width
            else -> markSpace + maxOf(body, accessory.width)
        }
        layout(width, constraints.constrainHeight(height)) {
            val top = if (inline) (height - wordsHeight) / 2 else 0
            mark.placeRelative(0, if (inline) (height - mark.height) / 2 else 0)
            words.placeRelative(markSpace, top)
            detail?.placeRelative(markSpace, top + words.height + 2.dp.roundToPx())
            accessory.placeRelative(
                if (inline) width - accessory.width else markSpace,
                if (inline) (height - accessory.height) / 2 else wordsHeight + accessorySpace
            )
        }
    }
}
