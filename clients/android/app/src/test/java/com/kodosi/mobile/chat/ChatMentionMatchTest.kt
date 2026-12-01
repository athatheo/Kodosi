package com.kodosi.mobile.chat

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.text.LinkAnnotation
import com.kodosi.mobile.ui.DarkColors
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ChatMentionMatchTest {
    private val peers =
        listOf("Timber Elk", "Slate Wren", "Amber Owl", "Iron Lark", "Jade Fox", "Moss Elk", "Elk Ridge")
            .map { ChatPeer(it.lowercase().replace(' ', '-'), it, "claude") }

    @Test
    fun onlyAnAtThatStartsAWordOnOneLineOfAtMostThreeWordsAsksForAPeer() {
        assertEquals("", ChatMentionMatch.query("Ask @"))
        assertEquals("Timber E", ChatMentionMatch.query("(@Timber E"))
        assertEquals("tim", ChatMentionMatch.query("ask @slate wren and @tim"))
        assertEquals("a b c", ChatMentionMatch.query("@a b c"))
        assertNull(ChatMentionMatch.query("mail ann@tim"))
        assertNull(ChatMentionMatch.query("snake_@tim"))
        assertNull(ChatMentionMatch.query("@Timber\nElk"))
        assertNull(ChatMentionMatch.query("@a b c d"))
        assertNull(ChatMentionMatch.query("@" + "e".repeat(41)))
        assertNull(ChatMentionMatch.query("no at"))
    }

    @Test
    fun namesThatStartWithTheWordsComeBeforeNamesThatHoldThemAndSixAtMost() {
        val named = ChatMentionMatch.peers(peers, "ELK").map { it.name }
        assertEquals(listOf("Elk Ridge", "Timber Elk", "Moss Elk"), named)
        assertEquals(peers.take(6), ChatMentionMatch.peers(peers, ""))
        assertEquals(emptyList<ChatPeer>(), ChatMentionMatch.peers(peers, "Timber Elk "))
    }

    @Test
    fun aPeerTakesThePlaceOfTheWordsAfterTheLastAtAndAHandOffTakesThemAway() {
        val draft = "Ask @Slate Wren and @tim"
        assertEquals("Ask @Slate Wren and @Timber Elk ", ChatMentionMatch.naming(draft, peers[0]))
        assertEquals("Ask @Slate Wren and ", ChatMentionMatch.unnamed(draft))
    }

    @Test
    fun aRunThatMentionsANameIsAChipOfItsWordsInTheInkOfItsTargetAndASessionsChipOpensIt() {
        val elk = MentionTarget(listOf("Timber Elk"), Color.Red, session = "elk")
        val leo = MentionTarget(listOf("Leo Park", "leo"), Color.Blue)
        val named = listOf(elk, leo).named()
        val runs = listOf(
            ProseRun("Ask "),
            ProseRun("@leo", mention = named.indexOfFirst { it.first == "leo" }),
            ProseRun(" and "),
            ProseRun("@timber elk", strong = true, mention = 0),
            ProseRun(" now")
        )
        var opened: String? = null

        val shown = mentionChips(runs, named, Color.White, DarkColors, { _, _ -> }) { opened = it }

        assertEquals("Ask @leo and @timber elk now", shown.words.text)
        assertEquals(listOf(4 until 8, 13 until 24), shown.chips.map { it.start until it.end })
        val fills = listOf(lerp(Color.White, Color.Blue, 0.18f), lerp(Color.White, Color.Red, 0.18f))
        assertEquals(fills, shown.chips.map { it.fill })
        val link = shown.words.getLinkAnnotations(0, shown.words.length).single()
        assertEquals(13 until 24, link.start until link.end)
        (link.item as LinkAnnotation.Clickable).let { it.linkInteractionListener?.onClick(it) }
        assertEquals("elk", opened)
    }
}
