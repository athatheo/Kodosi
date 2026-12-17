package com.kodosi.mobile.chat

import android.icu.text.CompactDecimalFormat
import android.icu.text.MeasureFormat
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.effortLabel
import com.kodosi.mobile.sessions.shortUsageWindow
import com.kodosi.mobile.sessions.usageWindow
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.bezel
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.snappy
import kotlin.math.ceil

internal object ChatCommandMatch {
    fun commands(commands: List<ChatCommand>, draft: CharSequence): List<ChatCommand> {
        if (draft.isEmpty() || draft[0] != '/' || draft.length > 64 || draft.any { it.isWhitespace() }) {
            return emptyList()
        }
        val typed = draft.substring(1).lowercase()
        val (starting, rest) = commands.partition { it.name.startsWith(typed, ignoreCase = true) }
        if (typed.isEmpty()) return starting
        val (exact, prefix) = starting.partition { it.name.equals(typed, ignoreCase = true) }
        val (named, described) = rest.partition { it.name.contains(typed, ignoreCase = true) }
        return exact + prefix + named + described.filter { it.description.contains(typed, ignoreCase = true) }
    }
}

private val CommandRow = 48.dp

@Composable
internal fun ChatCommandList(
    commands: List<ChatCommand>,
    choose: (ChatCommand) -> Unit,
    modifier: Modifier = Modifier
) {
    val colors = KodosiTheme.colors
    val label = stringResource(R.string.chat_commands)
    LazyColumn(
        modifier.fillMaxWidth().heightIn(max = CommandRow * 6.5f)
            .raised(colors, RoundedCornerShape(Radius.lg), fill = colors.raised)
            .semantics { contentDescription = label },
        contentPadding = PaddingValues(4.dp)
    ) {
        itemsIndexed(commands, key = { _, command -> command.name }) { _, command ->
            Column(
                Modifier.fillMaxWidth().heightIn(min = CommandRow).clip(RoundedCornerShape(Radius.sm))
                    .clickable(role = Role.Button) { choose(command) }.padding(horizontal = 10.dp),
                verticalArrangement = Arrangement.Center
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Text(
                        "/${command.name}" + command.hint?.let { " $it" }.orEmpty(),
                        modifier = Modifier.weight(1f, fill = false),
                        style = ChatType.mono,
                        color = colors.ink,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    if (command.terminal) NeedsTerminalView()
                }
                val detail = listOfNotNull(command.origin, command.description)
                    .filter(String::isNotBlank).joinToString("  ")
                if (detail.isNotEmpty()) {
                    Text(
                        detail,
                        style = KodosiType.caption,
                        color = colors.inkMuted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
        }
    }
}

@Composable
internal fun NeedsTerminalView(modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    Row(
        modifier.background(colors.accentSoft, CircleShape).padding(horizontal = 10.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        AppIcon(AppSymbol.TERMINAL, Modifier.size(11.dp), tint = colors.accentStrong)
        Spacer(Modifier.width(5.dp))
        Text(
            stringResource(R.string.chat_needs_terminal_view),
            style = KodosiType.caption,
            fontWeight = FontWeight.Medium,
            color = colors.accentStrong,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

internal enum class FactsForm {
    WHOLE,

    SHORT,

    TIGHT,

    LEAST
}

internal val FactWords = KodosiType.footnote.copy(fontWeight = FontWeight.Medium, fontFeatureSettings = "tnum")

@Composable
internal fun ChatModelKey(
    name: String,
    effort: String?,
    levels: List<String>,
    mode: ChatMode?,
    form: FactsForm,
    changes: Boolean,
    open: Boolean,
    setOpen: (Boolean) -> Unit,
    menu: (@Composable () -> Unit)?,
    modifier: Modifier = Modifier
) {
    if (!changes) {
        FactKey(null, open = false, modifier) { ModelFace(name, effort, levels, mode, form) }
        return
    }
    Box(modifier) {
        FactKey({ setOpen(true) }, open) {
            ModelFace(name, effort, levels, mode, form)
            KeyChevron(open)
        }
        if (menu != null) KodosiMenu(open, { setOpen(false) }) { menu() }
    }
}

@Composable
internal fun FactKey(
    onClick: (() -> Unit)?,
    open: Boolean,
    modifier: Modifier = Modifier,
    content: @Composable RowScope.() -> Unit
) {
    val colors = KodosiTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val lit = onClick != null && (pressed || open)
    val pressable = if (onClick == null) {
        Modifier
    } else {
        Modifier.clickable(interaction, indication = null, role = Role.Button, onClick = onClick)
    }
    val face = if (lit) {
        Modifier.bezel(
            colors,
            CircleShape,
            lerp(colors.lifted, colors.ink, if (colors.isDark) 0.05f else 0.03f),
            quiet = true
        )
    } else {
        Modifier
    }
    CompositionLocalProvider(LocalContentColor provides if (lit) colors.ink else colors.inkMuted) {
        Box(modifier.heightIn(min = 48.dp).then(pressable), contentAlignment = Alignment.Center) {
            Row(
                Modifier.heightIn(min = 30.dp).then(face).padding(horizontal = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                content = content
            )
        }
    }
}

@Composable
private fun RowScope.ModelFace(name: String, effort: String?, levels: List<String>, mode: ChatMode?, form: FactsForm) {
    Text(
        name,
        style = FactWords,
        maxLines = 1,
        overflow = TextOverflow.MiddleEllipsis,
        modifier = when (form) {
            FactsForm.TIGHT -> Modifier.widthIn(max = 96.dp)
            FactsForm.LEAST -> Modifier.weight(1f, fill = false)
            FactsForm.WHOLE, FactsForm.SHORT -> Modifier
        }
    )
    effort?.let {
        val words = effortLabel(it)
        val level = levels.indexOf(it)
        if (level >= 0 && levels.size > 1) {
            EffortBars(level, levels.size, Modifier.clearAndSetSemantics { contentDescription = words })
        } else if (form != FactsForm.LEAST) {
            Text(words, style = FactWords, maxLines = 1)
        }
    }
    mode?.let {
        ChatModeLabel(it, form == FactsForm.WHOLE, FactWords)
    }
}

@Composable
internal fun ChatModeLabel(mode: ChatMode, named: Boolean, style: TextStyle, modifier: Modifier = Modifier) {
    val words = ChatWords.mode(mode)
    Row(
        modifier.clearAndSetSemantics { contentDescription = words },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        AppIcon(ChatWords.modeSymbol(mode), Modifier.size(14.dp), tint = LocalContentColor.current)
        if (named) Text(words, style = style, maxLines = 1)
    }
}

@Composable
internal fun ChatUsageKey(facts: ChatFacts, form: FactsForm, open: Boolean, setOpen: (Boolean) -> Unit, menu: Boolean) {
    val words = stringResource(R.string.chat_usage)
    val nearest = UsageLimit.nearest(facts.limits)
    val single = (form == FactsForm.TIGHT || form == FactsForm.LEAST) && (facts.context != null || nearest != null)
    Box {
        FactKey({ setOpen(true) }, open, Modifier.semantics { contentDescription = words }) {
            if (single) {
                val rank: (UsageLevel) -> Int = {
                    when (it) {
                        UsageLevel.REACHED -> 2
                        UsageLevel.NEAR -> 1
                        UsageLevel.NORMAL -> 0
                    }
                }
                val ctx = facts.context
                val chosen = when {
                    ctx != null && nearest != null ->
                        if (rank(nearest.level) > rank(ctx.level) ||
                            (rank(nearest.level) == rank(ctx.level) && nearest.used > ctx.used)
                        ) {
                            nearest.used to nearest.level
                        } else {
                            ctx.used to ctx.level
                        }

                    ctx != null -> ctx.used to ctx.level

                    else -> nearest!!.used to nearest.level
                }
                UsageMark(chosen.first / 100f, chosen.second, null, words)
            } else {
                facts.context?.let { context ->
                    val percent = context.used
                    UsageMark(
                        percent / 100f,
                        context.level,
                        when (form) {
                            FactsForm.WHOLE -> stringResource(R.string.chat_context_percent, percent)
                            FactsForm.SHORT, FactsForm.TIGHT -> "$percent%"
                            FactsForm.LEAST -> null
                        },
                        stringResource(R.string.chat_context_used, percent)
                    )
                }
                nearest?.let { limit ->
                    UsageMark(
                        limit.used / 100f,
                        limit.level,
                        when (form) {
                            FactsForm.WHOLE -> stringResource(
                                R.string.chat_limit_percent,
                                shortUsageWindow(limit.minutes, limit.scope),
                                limit.used
                            )

                            FactsForm.SHORT, FactsForm.TIGHT -> "${limit.used}%"

                            FactsForm.LEAST -> null
                        },
                        stringResource(R.string.chat_usage_used, usageWindow(limit.minutes, limit.scope), limit.used)
                    )
                }
            }
            if (facts.context == null && facts.limits.isEmpty()) {
                val shown = facts.cost?.takeIf { it > 0 }?.let { ChatWords.cost(it) }
                    ?: facts.credits?.let { stringResource(R.string.chat_credits, ChatWords.credits(it.used)) }
                shown?.let { Text(it, style = FactWords, maxLines = 1) }
            }
        }
        if (menu) KodosiMenu(open, { setOpen(false) }) { ChatUsage(facts) }
    }
}

@Composable
private fun UsageMark(used: Float, level: UsageLevel, shown: String?, spoken: String) {
    Row(
        Modifier.clearAndSetSemantics { contentDescription = spoken },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        UsageRing(used, level, Modifier.size(14.dp), stroke = 2.dp)
        if (shown != null) {
            Text(
                shown,
                style = FactWords,
                color = if (level == UsageLevel.NORMAL) LocalContentColor.current else level.tint(),
                maxLines = 1
            )
        }
    }
}

@Composable
private fun KeyChevron(open: Boolean) {
    val colors = KodosiTheme.colors
    val turn by animateFloatAsState(if (open) 180f else 0f, snappy(), label = "chevron")
    AppIcon(
        AppSymbol.CHEVRON_DOWN,
        Modifier.size(11.dp).graphicsLayer { rotationZ = turn },
        tint = if (open) colors.accentStrong else colors.inkFaint
    )
}

@Composable
internal fun ChatUsage(facts: ChatFacts) {
    val colors = KodosiTheme.colors
    Column(
        Modifier.widthIn(min = 240.dp).padding(horizontal = 14.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        facts.context?.let { context ->
            val percent = context.used
            UsageLine(
                { UsageRing(percent / 100f, context.level, Modifier.size(20.dp), stroke = 2.5.dp) },
                stringResource(R.string.chat_context_used, percent),
                stringResource(
                    R.string.chat_tokens_of,
                    ChatWords.tokens(context.tokens),
                    ChatWords.tokens(context.window)
                )
            )
        }
        facts.limits.forEach { limit ->
            UsageLine(
                { UsageDial(limit, 22.dp) },
                stringResource(R.string.chat_usage_used, usageWindow(limit.minutes, limit.scope), limit.used),
                ChatWords.resetIn(limit)?.let { stringResource(R.string.chat_resets_in, it) }
            )
        }
        facts.credits?.let { credits ->
            val limit = credits.limit
            UsageLine(
                {
                    val share = credits.share
                    if (share != null) {
                        UsageRing(share / 100f, credits.level, Modifier.size(20.dp), stroke = 2.5.dp)
                    } else {
                        CircledSign { AppIcon(AppSymbol.COST, Modifier.size(12.dp), tint = colors.inkMuted) }
                    }
                },
                stringResource(R.string.chat_credits, ChatWords.credits(credits.used)),
                if (limit != null) {
                    stringResource(R.string.chat_credits_limit, ChatWords.credits(limit))
                } else {
                    stringResource(R.string.chat_this_conversation)
                }
            )
        }
        facts.cost?.takeIf { it > 0 }?.let { cost ->
            UsageLine(
                { CircledSign { Text("$", style = KodosiType.caption, color = colors.inkMuted) } },
                stringResource(R.string.chat_this_conversation),
                ChatWords.cost(cost)
            )
        }
    }
}

@Composable
private fun CircledSign(content: @Composable () -> Unit) {
    Box(
        Modifier.size(20.dp).border(1.5.dp, KodosiTheme.colors.inkMuted, CircleShape),
        contentAlignment = Alignment.Center
    ) { content() }
}

@Composable
private fun UsageLine(sign: @Composable () -> Unit, title: String, detail: String?) {
    val colors = KodosiTheme.colors
    Row(
        Modifier.semantics(mergeDescendants = true) {},
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Box(Modifier.size(22.dp), contentAlignment = Alignment.Center) { sign() }
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = KodosiType.footnote, color = colors.ink)
            detail?.let { Text(it, style = KodosiType.caption, color = colors.inkMuted) }
        }
    }
}

@Composable
internal fun ChatWords.resetIn(limit: UsageLimit): String? {
    val resets = limit.resetsAtMs ?: return null
    val locale = LocalConfiguration.current.locales[0]
    val left = (resets - System.currentTimeMillis()) / 1000.0
    if (left <= 0) return null
    return remember(resets / 60_000, locale) {
        val minutes = maxOf(1.0, ceil(left / 60)).toLong()
        val parts = when {
            minutes >= 24 * 60 -> {
                val hours = ceil(left / 3600).toLong()
                listOf(Measure(hours / 24, MeasureUnit.DAY), Measure(hours % 24, MeasureUnit.HOUR))
            }

            minutes >= 60 -> listOf(Measure(minutes / 60, MeasureUnit.HOUR), Measure(minutes % 60, MeasureUnit.MINUTE))

            else -> listOf(Measure(minutes, MeasureUnit.MINUTE))
        }.filter { it.number.toLong() > 0 }
        MeasureFormat.getInstance(locale, MeasureFormat.FormatWidth.WIDE).formatMeasures(*parts.toTypedArray())
    }
}

@Composable
internal fun ChatWords.tokens(count: Long): String {
    val locale = LocalConfiguration.current.locales[0]
    return remember(count, locale) {
        CompactDecimalFormat.getInstance(locale, CompactDecimalFormat.CompactStyle.SHORT).format(count)
    }
}
