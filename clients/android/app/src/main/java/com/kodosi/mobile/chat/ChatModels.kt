@file:OptIn(ExperimentalSerializationApi::class)

package com.kodosi.mobile.chat

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator

@Serializable
internal data class ChatFrame(val snapshot: ChatSnapshot? = null, val update: ChatUpdate? = null)

@Serializable
data class ChatSnapshot(
    val revision: Long,
    val state: ChatState,
    val now: ChatNow? = null,
    val facts: ChatFacts,
    val items: List<ChatItem>,
    val asks: List<ChatAsk> = emptyList(),
    val queued: List<ChatQueued> = emptyList(),
    val tasks: List<ChatTask> = emptyList(),
    val commands: List<ChatCommand> = emptyList(),
    val settings: List<ChatSetting> = emptyList(),
    val peers: List<ChatPeer> = emptyList()
)

@Serializable
data class ChatUpdate(val revision: Long, val changes: List<ChatChange>)

@Serializable
@JsonClassDiscriminator("change")
sealed interface ChatChange {
    @Serializable
    @SerialName("item")
    data class Item(val item: ChatItem) : ChatChange

    @Serializable
    @SerialName("text")
    data class Text(val id: String, val text: String) : ChatChange

    @Serializable
    @SerialName("remove")
    data class Remove(val id: String) : ChatChange

    @Serializable
    @SerialName("asks")
    data class Asks(val asks: List<ChatAsk>) : ChatChange

    @Serializable
    @SerialName("queued")
    data class Queued(val queued: List<ChatQueued>) : ChatChange

    @Serializable
    @SerialName("tasks")
    data class Tasks(val tasks: List<ChatTask>) : ChatChange

    /** The agent's slash commands, whole. */
    @Serializable
    @SerialName("commands")
    data class Commands(val commands: List<ChatCommand>) : ChatChange

    /** The agent's own settings, whole. */
    @Serializable
    @SerialName("settings")
    data class Settings(val settings: List<ChatSetting>) : ChatChange

    /** The agents that this terminal's agent can reach, whole. */
    @Serializable
    @SerialName("peers")
    data class Peers(val peers: List<ChatPeer>) : ChatChange

    @Serializable
    @SerialName("facts")
    data class Facts(val facts: ChatFacts) : ChatChange

    @Serializable
    @SerialName("state")
    data class State(val state: ChatState, val now: ChatNow? = null) : ChatChange

    @Serializable
    @SerialName("reset")
    data object Reset : ChatChange
}

@Serializable
enum class ChatState {
    // No agent is attached to this session's chat.
    @SerialName("away")
    AWAY,

    @SerialName("idle")
    IDLE,

    @SerialName("working")
    WORKING,

    @SerialName("asking")
    ASKING
}

@Serializable
@JsonClassDiscriminator("kind")
sealed interface ChatNow {
    @Serializable
    @SerialName("thinking")
    data object Thinking : ChatNow

    @Serializable
    @SerialName("writing")
    data object Writing : ChatNow

    @Serializable
    @SerialName("tool")
    data class Tool(val item: String) : ChatNow

    @Serializable
    @SerialName("compacting")
    data object Compacting : ChatNow
}

// at is a Unix epoch timestamp in milliseconds from the host computer's clock (0 if unknown).
@Serializable
data class ChatItem(val id: String, val at: Long, val body: ChatBody)

@Serializable
@JsonClassDiscriminator("kind")
sealed interface ChatBody {
    /**
     * [text] holds only the person's own words, [handoff] the agent whose work the message handed to
     * this one, and [pictures] and [files] the pictures and the other files that came with the words.
     * A null sender means the message was typed directly in the terminal.
     */
    @Serializable
    @SerialName("person")
    data class Person(
        val text: String,
        val by: ChatPerson? = null,
        val mentions: List<ChatMention> = emptyList(),
        val handoff: ChatMention? = null,
        val pictures: List<ChatPicture> = emptyList(),
        val files: List<ChatFile> = emptyList()
    ) : ChatBody

    @Serializable
    @SerialName("text")
    data class Text(val text: String, val live: Boolean = false) : ChatBody

    @Serializable
    @SerialName("tool")
    data class Tool(val tool: ChatTool) : ChatBody

    /**
     * Pictures that the agent made or showed for the people of the chat, apart from those that it only looked at, and
     * [text], what it said that they show, such as the prompt that it drew them from.
     */
    @Serializable
    @SerialName("pictures")
    data class Pictures(val pictures: List<ChatPicture>, val text: String = "") : ChatBody

    @Serializable
    @SerialName("turn")
    data class Turn(val end: TurnEnd, val ms: Long = 0) : ChatBody

    @Serializable
    @SerialName("note")
    data class Note(val note: ChatNote) : ChatBody
}

@Serializable
enum class TurnEnd {
    @SerialName("done")
    DONE,

    @SerialName("stopped")
    STOPPED,

    @SerialName("failed")
    FAILED,

    @SerialName("refused")
    REFUSED
}

@Serializable
@JsonClassDiscriminator("kind")
sealed interface ChatNote {
    @Serializable
    @SerialName("compacted")
    data object Compacted : ChatNote

    @Serializable
    @SerialName("signedOut")
    data object SignedOut : ChatNote

    /** The agent's summary of what happened while the person was away. */
    @Serializable
    @SerialName("recap")
    data class Recap(val text: String) : ChatNote

    @Serializable
    @SerialName("failed")
    data class Failed(val error: String, val text: String = "") : ChatNote
}

/** [pictures] are those that the call gave the agent, such as a screenshot that it looked at. */
@Serializable
data class ChatTool(
    val name: String,
    val kind: ChatToolKind,
    val state: ChatToolState,
    val target: String = "",
    val detail: ChatToolDetail? = null,
    val ms: Long? = null,
    val pictures: List<ChatPicture> = emptyList()
)

@Serializable
enum class ChatToolKind {
    @SerialName("command")
    COMMAND,

    @SerialName("read")
    READ,

    @SerialName("edit")
    EDIT,

    @SerialName("write")
    WRITE,

    @SerialName("search")
    SEARCH,

    @SerialName("web")
    WEB,

    @SerialName("agent")
    AGENT,

    @SerialName("skill")
    SKILL,

    @SerialName("question")
    QUESTION,

    @SerialName("plan")
    PLAN,

    @SerialName("other")
    OTHER
}

@Serializable
enum class ChatToolState {
    @SerialName("preparing")
    PREPARING,

    @SerialName("asking")
    ASKING,

    @SerialName("running")
    RUNNING,

    @SerialName("done")
    DONE,

    @SerialName("failed")
    FAILED,

    @SerialName("denied")
    DENIED,

    @SerialName("stopped")
    STOPPED;

    val isOpen: Boolean get() = this == PREPARING || this == ASKING || this == RUNNING
}

@Serializable
@JsonClassDiscriminator("kind")
sealed interface ChatToolDetail {
    @Serializable
    @SerialName("command")
    data class Command(val command: String, val output: String = "", val background: Boolean = false) :
        ChatToolDetail

    @Serializable
    @SerialName("change")
    data class Change(val path: String, val added: Int, val removed: Int, val lines: List<ChangeLine>) :
        ChatToolDetail

    @Serializable
    @SerialName("output")
    data class Output(val text: String) : ChatToolDetail

    @Serializable
    @SerialName("question")
    data class Question(val questions: List<ChatQuestion>, val answers: List<String> = emptyList()) :
        ChatToolDetail

    @Serializable
    @SerialName("plan")
    data class Plan(val text: String) : ChatToolDetail

    @Serializable
    @SerialName("agent")
    data class Agent(val name: String = "", val steps: Int = 0, val doing: ChatStep? = null, val said: String = "") :
        ChatToolDetail
}

@Serializable
data class ChatStep(val kind: ChatToolKind, val target: String = "")

@Serializable
data class ChangeLine(val sign: ChangeSign, val text: String)

@Serializable
enum class ChangeSign {
    @SerialName("same")
    SAME,

    @SerialName("added")
    ADDED,

    @SerialName("removed")
    REMOVED
}

// If refused is non-null, the message stays queued until removed or superseded by new input.
@Serializable
data class ChatQueued(
    val id: String,
    val text: String,
    val mentions: List<ChatMention> = emptyList(),
    val handoff: ChatMention? = null,
    val pictures: List<ChatPicture> = emptyList(),
    val files: List<ChatFile> = emptyList(),
    val by: ChatPerson? = null,
    val refused: String? = null,
    /**
     * The command needs the agent's terminal: the agent shows it there, where a person finishes it,
     * or only the terminal has it.
     */
    val terminal: Boolean = false,
    /** The agent has this message, so it can no longer be removed, and when it reads it. */
    val given: ChatGiven? = null
)

@Serializable
enum class ChatGiven {
    /** The turn that runs reads it before its next step. */
    @SerialName("step")
    STEP,

    /**
     * The agent keeps it for its next turn, which starts when the one that runs ends, or its terminal
     * shows the command.
     */
    @SerialName("turn")
    TURN
}

/**
 * A picture of the chat, which the session's computer keeps under a name from its content. [name] is empty for a
 * picture whose bytes the chat never got, and [width] and [height] are its upright size in pixels, 0 when unknown.
 */
@Serializable
data class ChatPicture(val name: String = "", val width: Int = 0, val height: Int = 0)

/** A file other than a picture that came with a person's message, by the name of its file on the terminal's computer. */
@Serializable
data class ChatFile(val name: String)

/** A slash command of the agent, as its own menu lists it. */
@Serializable
data class ChatCommand(
    val name: String,
    val description: String = "",
    /** The control of the chat that does what the command does, in place of the agent's own view in its terminal. */
    val opens: ChatControl? = null,
    /** The command shows its own view in the agent's terminal, where a person uses it. */
    val terminal: Boolean = false
)

@Serializable
enum class ChatControl {
    /** The agent's model, effort and fast mode. */
    @SerialName("model")
    MODEL,

    /** The limits of the agent's plan, its context and the cost of the conversation. */
    @SerialName("usage")
    USAGE,

    /** The agent's own settings. */
    @SerialName("settings")
    SETTINGS
}

/** A setting of the agent, as its own settings view lists it. */
@Serializable
data class ChatSetting(
    val key: String,
    val label: String,
    val description: String = "",
    val kind: ChatSettingKind,
    /** The value as words: `true` or `false` for a toggle, the digits of a number. */
    val value: String,
    /** The values that a choice takes. */
    val options: List<String> = emptyList(),
    /** Only the agent's own view or the policy of an organization changes the setting. */
    val locked: Boolean = false,
    /** Why the agent did not take the last change, in its words. */
    val refusal: String? = null
)

@Serializable
enum class ChatSettingKind {
    @SerialName("toggle")
    TOGGLE,

    @SerialName("choice")
    CHOICE,

    @SerialName("text")
    TEXT,

    @SerialName("number")
    NUMBER
}

@Serializable
data class ChatPerson(val id: String, val name: String)

/**
 * The agent of another terminal that this terminal's agent can reach. [place] is the agent's computer
 * when that is another one, else the name of its folder.
 */
@Serializable
data class ChatPeer(val terminal: String, val name: String, val agent: String, val place: String = "")

/** An agent of another terminal, as a message names it, by its terminal's name; [agent] is empty when unknown. */
@Serializable
data class ChatMention(val name: String, val agent: String = "")

@Serializable
data class ChatTask(val text: String, val state: TaskState)

@Serializable
enum class TaskState {
    @SerialName("pending")
    PENDING,

    @SerialName("working")
    WORKING,

    @SerialName("done")
    DONE
}

/**
 * [agent] is the agent's name in the same form as the terminal's program, [cost] the agent's estimate
 * of what the conversation has cost in US dollars, [credits] the AI credits that it used with an agent
 * that bills by them, and [background] the number of commands still running after their calls ended.
 */
@Serializable
data class ChatFacts(
    val agent: String? = null,
    val version: String? = null,
    val model: String? = null,
    val effort: String? = null,
    val mode: ChatMode? = null,
    val folder: String? = null,
    val context: ChatContext? = null,
    val limits: List<UsageLimit> = emptyList(),
    val cost: Double? = null,
    val credits: ChatCredits? = null,
    val background: Int = 0
)

/** [used] is the share of the window that the tokens fill, in percent. */
@Serializable
data class ChatContext(val tokens: Long, val window: Long, val used: Int, val level: UsageLevel)

/**
 * [limit] is the person's own limit for the conversation. The agent checks it after each model call,
 * so [used] can pass it. [share] is the part of the limit that the conversation used, in percent, at
 * most all of it.
 */
@Serializable
data class ChatCredits(
    val used: Double,
    val limit: Double? = null,
    val share: Int? = null,
    val level: UsageLevel = UsageLevel.NORMAL
)

@Serializable
data class UsageLimit(
    val hours: Int? = null,
    val scope: String? = null,
    val used: Int,
    val level: UsageLevel,
    val resetsAtMs: Long? = null
) {
    companion object {
        fun nearest(limits: List<UsageLimit>): UsageLimit? =
            limits.maxWithOrNull(compareBy<UsageLimit> { it.level }.thenBy { it.used })
    }
}

@Serializable
enum class UsageLevel {
    @SerialName("normal")
    NORMAL,

    @SerialName("near")
    NEAR,

    @SerialName("reached")
    REACHED
}

@Serializable
data class ChatQuestion(
    val question: String,
    val header: String = "",
    val options: List<ChatOption>,
    val multiple: Boolean = false
)

@Serializable
data class ChatOption(val label: String, val description: String = "")

@Serializable
data class ChatAsk(val id: String, val item: String? = null, val body: AskBody)

@Serializable
@JsonClassDiscriminator("kind")
sealed interface AskBody {
    @Serializable
    @SerialName("permission")
    data class Permission(val tool: ChatTool, val always: AskAlways? = null, val helper: String = "") : AskBody

    @Serializable
    @SerialName("question")
    data class Question(val questions: List<ChatQuestion>) : AskBody

    // choices is ordered with the agent's recommended option first.
    @Serializable
    @SerialName("plan")
    data class Plan(val text: String, val choices: List<PlanChoice>) : AskBody
}

@Serializable
enum class PlanChoice {
    @SerialName("go")
    GO,

    @SerialName("ask")
    ASK,

    @SerialName("edits")
    EDITS,

    @SerialName("auto")
    AUTO,

    @SerialName("alone")
    ALONE,

    @SerialName("helpers")
    HELPERS,

    @SerialName("leave")
    LEAVE
}

@Serializable
@JsonClassDiscriminator("kind")
sealed interface AskAlways {
    @Serializable
    @SerialName("rule")
    data class Rule(val tool: String, val text: String) : AskAlways

    @Serializable
    @SerialName("mode")
    data class Mode(val mode: ChatMode) : AskAlways

    @Serializable
    @SerialName("folder")
    data class Folder(val name: String) : AskAlways
}

@Serializable
enum class ChatMode {
    @SerialName("ask")
    ASK,

    @SerialName("edits")
    EDITS,

    @SerialName("plan")
    PLAN,

    @SerialName("auto")
    AUTO,

    @SerialName("rules")
    RULES,

    @SerialName("unrestricted")
    UNRESTRICTED
}
