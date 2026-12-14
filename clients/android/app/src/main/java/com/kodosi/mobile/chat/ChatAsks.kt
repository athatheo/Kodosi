package com.kodosi.mobile.chat

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateBounds
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.LookaheadScope
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.StatusForm
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.snappy
import com.kodosi.mobile.ui.well

@Composable
internal fun ChatAskCard(chat: SessionChat, view: ChatView, ask: ChatAsk, agent: AgentKind, showTerminal: () -> Unit) {
    val colors = KodosiTheme.colors
    val body = ask.body
    Box(
        Modifier.fillMaxWidth()
            .raised(colors, RoundedCornerShape(Radius.lg), fill = colors.raised, elevation = Elevation.LIFTED)
            .padding(horizontal = 12.dp, vertical = 11.dp)
    ) {
        when (body) {
            AskBody.Terminal -> KodosiButton(stringResource(R.string.chat_answer_terminal), onClick = showTerminal)

            is AskBody.Permission -> {
                val tool = body.tool
                val whole = whole(tool)
                ChatAskLayout(
                    header = {
                        AskHeader(agent, ChatWords.symbol(tool.kind), cue = ask.id, helper = body.helper) {
                            Text(
                                tool.target.ifEmpty { tool.name },
                                style = ChatType.mono,
                                color = colors.ink,
                                maxLines = if (whole == null) 3 else 1,
                                overflow = if (whole == null) TextOverflow.Ellipsis else TextOverflow.MiddleEllipsis
                            )
                        }
                    },
                    body = { PermissionBody(tool, whole) },
                    keys = { PermissionKeys(chat, view, ask, body.always) }
                )
            }

            is AskBody.Plan -> ChatAskLayout(
                header = {
                    AskHeader(agent, ChatWords.symbol(ChatToolKind.PLAN), cue = ask.id) {
                        Text(stringResource(R.string.chat_mode_plan), style = KodosiType.subhead, color = colors.ink)
                    }
                },
                body = {
                    if (body.text.isNotEmpty()) {
                        Box(Modifier.verticalScroll(rememberScrollState())) {
                            SelectionContainer { ChatProse(body.text, live = false) }
                        }
                    }
                },
                keys = { PlanKeys(chat, view, ask, body.choices) }
            )

            is AskBody.Question -> Questions(chat, view, ask, body.questions, agent)
        }
    }
}

private val BodyMin = 72.dp
private val BodyMost = 320.dp

private fun whole(tool: ChatTool): String? =
    (tool.detail as? ChatToolDetail.Command)?.command?.takeIf { it != tool.target || it.length > 96 }

@Composable
private fun AskHeader(
    agent: AgentKind,
    symbol: AppSymbol?,
    cue: String,
    helper: String = "",
    title: @Composable () -> Unit
) {
    val colors = KodosiTheme.colors
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            AgentMark(agent, 20.dp)
            Spacer(Modifier.width(8.dp))
            symbol?.let {
                AppIcon(it, Modifier.size(12.dp), tint = colors.inkFaint)
                Spacer(Modifier.width(7.dp))
            }
            Box(Modifier.weight(1f)) { title() }
            Spacer(Modifier.width(8.dp))
            if (symbol != null) WavingHand(cue, 14.dp) else PoppingSign(StatusForm.QUESTION, 14.dp)
        }
        if (helper.isNotEmpty()) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                AppIcon(AppSymbol.AGENTS, Modifier.size(11.dp), tint = colors.inkFaint)
                Spacer(Modifier.width(6.dp))
                Text(helper, style = KodosiType.caption, color = colors.inkFaint, maxLines = 1)
            }
        }
    }
}

@Composable
private fun PermissionBody(tool: ChatTool, whole: String?) {
    val change = tool.detail as? ChatToolDetail.Change
    Column(Modifier.verticalScroll(rememberScrollState())) {
        if (whole != null) {
            CodeWell(Modifier.fillMaxWidth()) {
                SelectionContainer { Text(whole, style = ChatType.mono, color = KodosiTheme.colors.ink) }
            }
        } else if (change != null && change.lines.isNotEmpty()) {
            ChangeLines(change.lines)
        }
    }
}

@Composable
private fun PermissionKeys(chat: SessionChat, view: ChatView, ask: ChatAsk, always: AskAlways?) {
    val colors = KodosiTheme.colors
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        AnswerKey(
            chat,
            view,
            ask,
            ChatAnswer.Allow,
            ButtonKind.PRIMARY,
            AnnotatedString(stringResource(R.string.chat_allow))
        )
        AnswerKey(
            chat,
            view,
            ask,
            ChatAnswer.Deny(null),
            ButtonKind.SECONDARY,
            AnnotatedString(stringResource(R.string.chat_deny))
        )
        if (always == null) return@FlowRow
        val (offer, monospaced) = when (always) {
            is AskAlways.Rule -> always.text to true
            is AskAlways.Mode -> ChatWords.mode(always.mode) to false
        }
        val words = stringResource(if (always.session) R.string.chat_this_session else R.string.chat_always, offer)
        val label = remember(words, offer, monospaced, colors.inkMuted) {
            buildAnnotatedString {
                append(words)
                val start = words.indexOf(offer)
                if (monospaced && start >= 0) {
                    addStyle(
                        SpanStyle(fontFamily = ChatType.mono.fontFamily, color = colors.inkMuted),
                        start,
                        start + offer.length
                    )
                }
            }
        }
        AnswerKey(chat, view, ask, ChatAnswer.Always, ButtonKind.SECONDARY, label)
    }
}

@Composable
private fun PlanKeys(chat: SessionChat, view: ChatView, ask: ChatAsk, choices: List<PlanChoice>) {
    Keys(stacked = LocalConfiguration.current.smallestScreenWidthDp < 600) { modifier ->
        choices.forEachIndexed { index, choice ->
            AnswerKey(
                chat,
                view,
                ask,
                ChatAnswer.Plan(choice),
                if (index == 0) ButtonKind.PRIMARY else ButtonKind.SECONDARY,
                AnnotatedString(planLabel(choice)),
                modifier
            )
        }
        AnswerKey(
            chat,
            view,
            ask,
            ChatAnswer.Deny(null),
            ButtonKind.SECONDARY,
            AnnotatedString(stringResource(R.string.chat_keep_planning)),
            modifier
        )
    }
}

@Composable
private fun Keys(stacked: Boolean, content: @Composable (Modifier) -> Unit) {
    if (stacked) {
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            content(Modifier.fillMaxWidth())
        }
    } else {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            content(Modifier)
        }
    }
}

@Composable
private fun planLabel(choice: PlanChoice): String = stringResource(
    when (choice) {
        PlanChoice.GO -> R.string.approve
        PlanChoice.ASK -> R.string.chat_approve_ask
        PlanChoice.EDITS -> R.string.chat_approve_edits
        PlanChoice.AUTO -> R.string.chat_approve_auto
        PlanChoice.ALONE -> R.string.chat_approve_alone
        PlanChoice.HELPERS -> R.string.chat_approve_helpers
        PlanChoice.LEAVE -> R.string.chat_leave_plan
    }
)

@Composable
private fun AnswerKey(
    chat: SessionChat,
    view: ChatView,
    ask: ChatAsk,
    answer: ChatAnswer,
    kind: ButtonKind,
    label: AnnotatedString,
    modifier: Modifier = Modifier
) {
    val haptics = LocalHapticFeedback.current
    val given = view.answers[ask.id]
    KodosiButton(
        onClick = {
            if (chat.answer(ask, answer)) {
                haptics.performHapticFeedback(HapticFeedbackType.Confirm)
            }
        },
        modifier = modifier,
        kind = kind,
        enabled = view.canWrite && given == null,
        down = given == answer
    ) {
        Text(label, maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
    }
}

@Composable
private fun Questions(
    chat: SessionChat,
    view: ChatView,
    ask: ChatAsk,
    questions: List<ChatQuestion>,
    agent: AgentKind
) {
    val colors = KodosiTheme.colors
    val haptics = LocalHapticFeedback.current
    val draft = remember(chat, view.chat?.destination, ask) { chat.questions(ask) }
    val direct = draft.direct
    val markRequired = questions.any { it.optional }
    val sent = (view.answers[ask.id] as? ChatAnswer.Answers)?.answers
    val headers = questions.map { it.header }.filter { it.isNotEmpty() }.joinToString(" · ")
    val title = headers.ifEmpty { stringResource(R.string.sign_question) }
    // Keep Send in reach while the keyboard is up. The header scrolls
    // with the fields, leaving only one scroll area inside a form.
    Column(Modifier.heightIn(max = BodyMost + 80.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Column(
            Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            AskHeader(agent, symbol = null, cue = ask.id) {
                Text(
                    title,
                    style = KodosiType.subhead,
                    color = colors.ink,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
            }
            questions.forEachIndexed { index, question ->
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    val field = draft.fields[index]
                    val label = if (markRequired && !question.optional) "${question.question} *" else question.question
                    if (field != null) {
                        KodosiField(
                            state = field,
                            label = label,
                            enabled = sent == null,
                            lineLimits = TextFieldLineLimits.SingleLine
                        )
                    } else {
                        SelectionContainer {
                            Text(label, style = KodosiType.callout, color = colors.ink)
                        }
                    }
                    if (question.options.isNotEmpty()) {
                        val chosen = sent?.getOrNull(index) ?: draft.picked[index].orEmpty()
                        Options(question, chosen, view.canWrite && sent == null, direct) {
                            if (direct) {
                                if (chat.answer(ask, ChatAnswer.Answers(listOf(listOf(it.label))))) {
                                    haptics.performHapticFeedback(HapticFeedbackType.Confirm)
                                }
                            } else {
                                val now = draft.picked[index].orEmpty()
                                draft.picked[index] = when {
                                    question.optional && it.label in now -> now - it.label
                                    !question.multiple -> listOf(it.label)
                                    it.label in now -> now - it.label
                                    else -> now + it.label
                                }
                            }
                        }
                    }
                }
            }
        }
        if (!direct) {
            KodosiButton(
                onClick = {
                    if (chat.answer(ask, draft.answers())) {
                        haptics.performHapticFeedback(HapticFeedbackType.Confirm)
                    }
                },
                enabled = view.canWrite && sent == null && draft.complete,
                down = sent != null
            ) { Text(stringResource(R.string.send)) }
        }
    }
}

@Composable
private fun Options(
    question: ChatQuestion,
    chosen: List<String>,
    open: Boolean,
    direct: Boolean,
    choose: (ChatOption) -> Unit
) {
    val colors = KodosiTheme.colors
    val reduced = reducedMotion()
    val moving = snappy<Rect>()
    val thumbShape = RoundedCornerShape(7.dp)
    LookaheadScope {
        val scope = this
        val thumb = remember(colors) {
            movableContentOf<Modifier> { modifier -> Box(modifier.raised(colors, thumbShape, fill = colors.raised)) }
        }
        Column(
            Modifier.fillMaxWidth().well(colors, RoundedCornerShape(10.dp)).padding(3.dp)
                .then(if (question.multiple) Modifier else Modifier.selectableGroup()),
            verticalArrangement = Arrangement.spacedBy(2.dp)
        ) {
            question.options.forEach { option ->
                val on = option.label in chosen
                val interaction = remember { MutableInteractionSource() }
                val pressed by interaction.collectIsPressedAsState()
                val scale by animateFloatAsState(if (pressed) 0.97f else 1f, snappy(), label = "option press")
                Box(
                    Modifier.fillMaxWidth().graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                    }.then(
                        if (question.multiple) {
                            Modifier.toggleable(on, interaction, null, enabled = open, role = Role.Checkbox) {
                                choose(option)
                            }
                        } else {
                            Modifier.selectable(
                                on,
                                interaction,
                                null,
                                enabled = open,
                                role = if (direct) Role.Button else Role.RadioButton
                            ) { choose(option) }
                        }
                    )
                ) {
                    if (on && question.multiple) {
                        Box(Modifier.matchParentSize().raised(colors, thumbShape, fill = colors.raised))
                    } else if (on) {
                        thumb(
                            if (reduced) {
                                Modifier.matchParentSize()
                            } else {
                                Modifier.matchParentSize().animateBounds(scope, boundsTransform = { _, _ -> moving })
                            }
                        )
                    }
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 40.dp).padding(horizontal = 10.dp, vertical = 7.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
                            Text(
                                option.label,
                                style = KodosiType.subhead,
                                color = if (on) colors.ink else colors.inkMuted
                            )
                            if (option.description.isNotEmpty()) {
                                Text(
                                    option.description,
                                    style = KodosiType.footnote,
                                    color = colors.inkFaint,
                                    maxLines = 3,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                        }
                        if (question.multiple) {
                            Spacer(Modifier.width(10.dp))
                            CheckCircle(on)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun CheckCircle(on: Boolean) {
    val colors = KodosiTheme.colors
    val fading = fade<Float>()
    val popping = snappy<Float>()
    AnimatedContent(
        on,
        transitionSpec = {
            (fadeIn(fading) + scaleIn(popping, initialScale = 0.6f)) togetherWith
                (fadeOut(fading) + scaleOut(popping, targetScale = 0.6f))
        },
        label = "check"
    ) { checked ->
        if (checked) {
            AppIcon(AppSymbol.DONE, Modifier.size(20.dp), tint = colors.accent, solid = true)
        } else {
            AppIcon(AppSymbol.CIRCLE, Modifier.size(20.dp), tint = colors.inkFaint)
        }
    }
}

@Composable
internal fun ChatAskLayout(header: @Composable () -> Unit, body: @Composable () -> Unit, keys: @Composable () -> Unit) {
    BoxWithConstraints {
        val viewport = constraints
        // Normally only the details scroll. With a keyboard or wrapped
        // actions, let the whole card scroll so nothing disappears.
        Layout(
            contents = listOf(header, body, keys),
            modifier = Modifier.verticalScroll(rememberScrollState())
        ) { (headers, bodies, keyRows), loose ->
            val gap = 10.dp.roundToPx()
            val top = headers.map { it.measure(loose) }
            val bottom = keyRows.map { it.measure(loose) }
            val room = if (viewport.hasBoundedHeight) {
                val fixed = top.sumOf { it.height } + bottom.sumOf { it.height } + gap * 2
                (viewport.maxHeight - fixed).coerceAtLeast(BodyMin.roundToPx())
            } else {
                BodyMost.roundToPx()
            }
            val middle = bodies.map { it.measure(loose.copy(maxHeight = room)) }
            val parts = listOf(top, middle, bottom).filter { part -> part.any { it.height > 0 } }
            val height = parts.sumOf { part -> part.sumOf { it.height } } + gap * (parts.size - 1).coerceAtLeast(0)
            layout(loose.maxWidth, height) {
                var y = 0
                parts.forEach { part ->
                    part.forEach {
                        it.placeRelative(0, y)
                        y += it.height
                    }
                    y += gap
                }
            }
        }
    }
}
