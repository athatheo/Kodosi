package com.kodosi.mobile.chat

import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withLink
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.KodosiColors
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LinkOpener
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.tint

internal object ChatMentionMatch {
    private const val MOST_TYPED = 40
    private const val MOST_WORDS = 3
    private const val MOST_SHOWN = 6

    fun query(draft: CharSequence, caret: Int): String? {
        if (caret <= 0 || caret > draft.length) return null
        val start = maxOf(0, caret - MOST_TYPED - 2)
        var at = -1
        for (i in (caret - 1) downTo start) {
            val ch = draft[i]
            if (ch == '\n' || ch == '\r') return null
            if (ch == '@') {
                at = i
                break
            }
        }
        if (at < 0 || (at > 0 && draft[at - 1].inWord)) return null
        val typed = draft.substring(at + 1, caret)
        val fits = typed.codePointCount(0, typed.length) <= MOST_TYPED &&
            typed.count { it == ' ' } < MOST_WORDS
        return typed.takeIf { fits }
    }

    fun peers(peers: List<ChatPeer>, query: String): List<ChatPeer> {
        val typed = query.lowercase()
        val (starting, others) = peers.partition { it.name.lowercase().startsWith(typed) }
        return (starting + others.filter { typed in it.name.lowercase() }).take(MOST_SHOWN)
    }

    fun complete(draft: TextFieldState, peer: ChatPeer?) {
        draft.edit {
            if (!selection.collapsed) return@edit
            val caret = selection.end
            val typed = query(asCharSequence(), caret) ?: return@edit
            val start = caret - typed.length - 1
            val space = peer != null && (caret == length || !asCharSequence()[caret].isWhitespace())
            val insertion = peer?.let { "@${it.name}" + if (space) " " else "" }.orEmpty()
            replace(start, caret, insertion)
            selection = TextRange(start + insertion.length + if (peer != null && !space) 1 else 0)
        }
    }

    private val Char.inWord: Boolean get() = isLetterOrDigit() || this == '_'
}

internal class MentionSessions(val ids: Map<String, String>, val open: (String) -> Unit)

private val PeerRow = 48.dp

@Composable
internal fun ChatPeerList(
    peers: List<ChatPeer>,
    pick: (ChatPeer) -> Unit,
    modifier: Modifier = Modifier,
    handOff: ((ChatPeer) -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    LazyColumn(
        modifier.fillMaxWidth().heightIn(max = PeerRow * 5.5f)
            .raised(colors, RoundedCornerShape(Radius.lg), fill = colors.raised),
        contentPadding = PaddingValues(4.dp)
    ) {
        items(peers, key = { it.terminal }) { peer ->
            PeerLine(peer, { pick(peer) }, handOff?.let { hand -> { hand(peer) } })
        }
    }
}

@Composable
private fun PeerLine(peer: ChatPeer, pick: () -> Unit, handOff: (() -> Unit)?) {
    val colors = KodosiTheme.colors
    val mention = stringResource(R.string.chat_mention)
    val handOffWords = stringResource(R.string.chat_hand_off)
    var menu by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier.fillMaxWidth().heightIn(min = PeerRow).clip(RoundedCornerShape(Radius.sm))
                .combinedClickable(
                    onClickLabel = mention,
                    role = Role.Button,
                    onLongClick = if (handOff != null) ({ menu = true }) else null,
                    onClick = pick
                )
                .semantics {
                    if (handOff != null) {
                        customActions = listOf(
                            CustomAccessibilityAction(handOffWords) {
                                handOff()
                                true
                            }
                        )
                    }
                }
                .padding(horizontal = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            AgentMark(AgentKind.of(peer.agent), 24.dp)
            Text(
                peer.name,
                style = KodosiType.body,
                fontWeight = FontWeight.Medium,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            if (peer.place.isNotEmpty()) {
                Text(
                    peer.place,
                    style = PlaceWords,
                    color = colors.inkFaint,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false)
                )
            }
        }
        if (handOff != null) {
            KodosiMenu(menu, { menu = false }) {
                KodosiMenuItem(text = { Text(mention) }, onClick = {
                    menu = false
                    pick()
                })
                KodosiMenuItem(text = { Text(handOffWords) }, onClick = {
                    menu = false
                    handOff()
                })
            }
        }
    }
}

private val PlaceWords = KodosiType.caption.copy(fontWeight = FontWeight.Normal)

@Immutable
internal data class MentionTarget(val names: List<String>, val ink: Color, val session: String? = null)

internal fun List<MentionTarget>.named(): List<Pair<String, MentionTarget>> =
    flatMap { target -> target.names.map { it to target } }

@Composable
internal fun PersonWords(
    text: String,
    targets: List<MentionTarget>,
    fill: Color,
    modifier: Modifier = Modifier,
    open: (String) -> Unit = {}
) {
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    val opening by rememberUpdatedState(open)
    val named = remember(targets) { targets.named() }
    val runs = remember(text, named) { PersonRuns.of(text, named.map { it.first }) }
    val shown = remember(runs, named, fill, colors, links) {
        mentionChips(runs, named, fill, colors, links) { opening(it) }
    }
    var layout by remember { mutableStateOf<TextLayoutResult?>(null) }
    Text(
        shown.words,
        modifier.drawBehind { layout?.let { laidOut -> shown.chips.forEach { drawChip(laidOut, it) } } },
        style = KodosiType.body,
        color = colors.ink,
        onTextLayout = { layout = it }
    )
}

internal class Chip(val start: Int, val end: Int, val fill: Color)

private const val MOST_CHIPS = 256

internal class MentionChips(val words: AnnotatedString, val chips: List<Chip>)

internal fun mentionChips(
    runs: List<ProseRun>,
    named: List<Pair<String, MentionTarget>>,
    fill: Color,
    colors: KodosiColors,
    links: LinkOpener,
    open: (String) -> Unit
): MentionChips {
    val chips = mutableListOf<Chip>()
    val words = buildAnnotatedString {
        for (run in runs) {
            val target = run.mention?.let(named::getOrNull)?.second
            if (target == null) {
                appendRun(run, colors, links)
                continue
            }
            val start = length
            val style = SpanStyle(color = target.ink, fontWeight = FontWeight.SemiBold)
            val session = target.session
            if (session == null) {
                withStyle(style) { append(run.text) }
            } else {
                withLink(LinkAnnotation.Clickable(session, TextLinkStyles(style)) { open(session) }) {
                    append(run.text)
                }
            }
            if (chips.size < MOST_CHIPS) chips += Chip(start, length, lerp(fill, target.ink, 0.18f))
        }
    }
    return MentionChips(words, chips)
}

private fun DrawScope.drawChip(layout: TextLayoutResult, chip: Chip) {
    val reach = 3.dp.toPx()
    val inset = 1.dp.toPx()
    val radius = CornerRadius(5.dp.toPx())
    val first = layout.getLineForOffset(chip.start)
    val last = layout.getLineForOffset(chip.end - 1)
    for (line in first..last) {
        val left = if (line == first) layout.getBoundingBox(chip.start).left else layout.getLineLeft(line)
        val right = if (line == last) layout.getBoundingBox(chip.end - 1).right else layout.getLineRight(line)
        val top = layout.getLineTop(line) + inset
        val bottom = layout.getLineBottom(line) - inset
        drawRoundRect(chip.fill, Offset(left - reach, top), Size(right - left + 2 * reach, bottom - top), radius)
    }
}

@Composable
internal fun HandOffLine(handoff: ChatMention) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        AgentMark(AgentKind.of(handoff.agent), 18.dp)
        Spacer(Modifier.width(8.dp))
        Text(handOffWords(handoff.name), style = KodosiType.body, color = KodosiTheme.colors.ink)
    }
}

@Composable
internal fun handOffWords(name: String): AnnotatedString {
    val words = stringResource(R.string.chat_hand_off_from, NAME_SLOT)
    return remember(words, name) {
        val at = words.indexOf(NAME_SLOT)
        buildAnnotatedString {
            if (at < 0) {
                append(words)
            } else {
                append(words.substring(0, at))
                withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(name) }
                append(words.substring(at + NAME_SLOT.length))
            }
        }
    }
}

private const val NAME_SLOT = "￼"

@Composable
internal fun PersonSaid(person: ChatRow.Kind.Person, fill: Color, terminals: MentionSessions) {
    val colors = KodosiTheme.colors
    val targets = remember(person.mentions, terminals, colors) {
        person.mentions.map { mention ->
            val kind = AgentKind.of(mention.agent)
            val ink = if (kind.isAgent) lerp(kind.tint(), colors.ink, 0.2f) else colors.inkMuted
            MentionTarget(listOf(mention.name), ink, terminals.ids[mention.name])
        }
    }
    val handoff = person.handoff
    if (handoff == null && person.pictures.isEmpty() && person.files.isEmpty()) {
        PersonWords(person.text, targets, fill, open = terminals.open)
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (handoff != null) HandOffLine(handoff)
        if (person.pictures.isNotEmpty()) MessagePictures(person.pictures, fill)
        if (person.text.isNotEmpty()) PersonWords(person.text, targets, fill, open = terminals.open)
        if (person.files.isNotEmpty()) FileTiles(person.files, fill)
    }
}
