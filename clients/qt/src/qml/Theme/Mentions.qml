pragma Singleton

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

QtObject {
    readonly property string terminalLink: "kodosi-mention://terminal/"
    readonly property int mostChips: 256

    function targets(members: var, sessionIds: var): var {
        const list = []
        for (const member of members) {
            const name = member.displayName || member.handle
            if (name)
                list.push({ id: member.userId, name: name, detail: "@" + member.handle, kind: "person", program: "", handle: member.handle || "" })
        }
        for (const id of sessionIds) {
            const session = Models.Sessions.presentationForSession(id)
            if (session.name)
                list.push({ id: id, name: session.name, detail: session.hostLabel || "", kind: "terminal", program: session.program || "" })
        }
        return list
    }

    function peerTargets(peers: var): var {
        return peers.map(peer => ({ id: peer.terminal, name: peer.name, detail: peer.place, kind: "terminal", program: peer.agent }))
    }

    function mentionTargets(mentions: var, peers: var): var {
        return mentions.map(mention => ({ id: (peers.find(peer => peer.name === mention.name) || { terminal: "" }).terminal,
            name: mention.name, kind: "terminal", program: mention.agent }))
    }

    function wordCharacter(character: string): bool {
        return character.toLowerCase() !== character.toUpperCase() || /[0-9_]/.test(character)
    }

    function said(text: string, targets: var): var {
        const names = []
        const named = []
        for (const target of targets) {
            for (const word of [target.name, target.handle || ""]) {
                if (word) {
                    names.push(word)
                    named.push(target)
                }
            }
        }
        return Models.Markdown.said(text, names).map(part => ({ text: part.text, html: part.html,
            target: part.mention >= 0 ? named[part.mention] || null : null }))
    }

    function plain(parts: var): string {
        return parts.map(part => part.text).join("")
    }

    function mentions(parts: var, userId: string): bool {
        return parts.some(segment => segment.target && segment.target.kind === "person" && segment.target.id === userId)
    }

    function tint(target: var, selfId: string, look: Look): color {
        if (target.kind === "person")
            return target.id === selfId ? look.accentStrong : KodosiTheme.mix(Identity.personTint(target.id), look.ink, 0.25)
        const kind = Models.DesktopSettings.agentOf(target.program || "")
        return kind === "shell" ? look.accentStrong : KodosiTheme.mix(Identity.kindTint(kind), look.ink, 0.2)
    }

    function html(parts: var, selfId: string, look: Look): string {
        return "<span style=\"white-space:pre-wrap\">" + parts.map(segment => {
            if (!segment.target)
                return segment.html
            const style = "color:" + tint(segment.target, selfId, look) + ";font-weight:600;text-decoration:none"
            const word = Qt.escapeHtml(segment.text).replace(/ /g, "&nbsp;")
            return segment.target.kind === "terminal" && segment.target.id
                ? "<a style=\"" + style + "\" href=\"" + terminalLink + Qt.escapeHtml(segment.target.id) + "\">" + word + "</a>"
                : "<span style=\"" + style + "\">" + word + "</span>"
        }).join("") + "</span>"
    }

    function terminal(link: string): string {
        return link.startsWith(terminalLink) ? link.substring(terminalLink.length) : ""
    }

    function chips(parts: var, selfId: string, look: Look): var {
        const result = []
        let at = 0
        for (const segment of parts) {
            if (result.length === mostChips)
                break
            if (segment.target)
                result.push({ start: at, end: at + segment.text.length, color: tint(segment.target, selfId, look) })
            at += segment.text.length
        }
        return result
    }

    function query(text: string): string {
        const start = Math.max(0, text.length - 42)
        const window = start > 0 ? text.slice(start) : text
        const rel = window.lastIndexOf("@")
        if (rel < 0)
            return ""
        const at = start + rel
        if (at > 0 && wordCharacter(text[at - 1]))
            return ""
        const fragment = text.substring(at + 1)
        return fragment.length > 40 || fragment.indexOf("\n") >= 0 || fragment.split(" ").length > 3 ? "" : "@" + fragment
    }

    function queryAt(field: TextEdit): string {
        if (field.selectionStart !== field.selectionEnd)
            return ""
        const pos = field.cursorPosition
        const start = Math.max(0, pos - 42)
        const window = field.text.slice(start, pos)
        const rel = window.lastIndexOf("@")
        if (rel < 0)
            return ""
        const at = start + rel
        if (at > 0 && wordCharacter(field.text[at - 1]))
            return ""
        const fragment = window.substring(rel + 1)
        return fragment.length > 40 || fragment.indexOf("\n") >= 0 || fragment.split(" ").length > 3 ? "" : "@" + fragment
    }

    function insertAt(field: TextEdit, target: var): void {
        const at = field.cursorPosition
        const before = field.text.slice(0, at)
        const suffix = field.text.slice(at)
        const prefix = complete(start(before), target)
        field.text = (/^\s/.test(suffix) ? prefix.slice(0, -1) : prefix) + suffix
        field.cursorPosition = prefix.length
        field.forceActiveFocus()
    }

    function suggestions(query: string, targets: var, selfId: string): var {
        if (query.length === 0)
            return []
        const needle = query.substring(1).toLowerCase()
        const candidates = targets.filter(target => target.id !== selfId)
        const starting = candidates.filter(target => target.name.toLowerCase().startsWith(needle))
        return starting.concat(candidates.filter(target => !target.name.toLowerCase().startsWith(needle)
            && target.name.toLowerCase().includes(needle))).slice(0, 6)
    }

    function start(text: string): string {
        if (query(text).length > 0)
            return text
        return text + (text.length === 0 || text.endsWith(" ") || text.endsWith("\n") ? "@" : " @")
    }

    function complete(text: string, target: var): string {
        const at = text.lastIndexOf("@")
        return (at < 0 ? text : text.substring(0, at)) + "@" + target.name + " "
    }
}
