pragma Singleton

import QtQml

QtObject {
    readonly property var historyProviders: [
        { value: "claude", label: "Claude" },
        { value: "codex", label: "Codex" },
        { value: "copilot", label: "Copilot" }
    ]

    function modelRows(modelSet: var, modelId: string, loading: bool, agentLabel: string): var {
        const rows = [{ id: "menu.default", kind: "choice", title: qsTr("Default"), current: modelId.length === 0 }]
        if (!modelSet)
            rows.push({ id: "menu.models", kind: "note", working: loading,
                title: loading ? qsTr("Asking %1 for its models").arg(agentLabel) : qsTr("%1 lists no models").arg(agentLabel) })
        for (const entry of modelSet ? modelSet.models : [])
            rows.push({ id: entry.id, kind: "choice", title: entry.label, current: entry.id === modelId,
                subtitle: entry.label.toLowerCase() === entry.id.toLowerCase() ? "" : entry.id })
        return rows
    }

    function permissionLabel(id: string): string {
        return id === "unrestricted" ? qsTr("Unrestricted") : id === "auto" ? qsTr("Auto") : id === "ask" ? qsTr("Ask") : ""
    }

    function permissionDetail(agent: string, id: string): string {
        if (id === "unrestricted")
            return qsTr("Runs every command as you without asking.")
        if (id !== "auto")
            return qsTr("Asks before it changes files or runs commands.")
        if (agent === "claude" || agent === "copilot" || agent === "codex")
            return qsTr("Goes ahead when it is safe and asks you otherwise. Uses extra tokens.")
        if (agent === "antigravity")
            return qsTr("Works on its own and asks before anything it cannot undo.")
        return qsTr("Goes ahead on its own, except what you blocked.")
    }

    function outputLabel(id: string): string {
        return id === "quiet" ? qsTr("Quiet") : id === "detailed" ? qsTr("Detailed") : id === "standard" ? qsTr("Standard") : ""
    }

    function outputDetail(id: string): string {
        return id === "quiet" ? qsTr("Shows less of its work.") : id === "detailed" ? qsTr("Shows every step in full.")
            : qsTr("Uses the agent's own setting.")
    }
}
