#pragma once

#include <QDateTime>
#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QTimer>
#include <QUrl>
#include <QVariantMap>

#include <functional>
#include <optional>

#include "presentation/sessions/SessionCatalogModel.hpp"

class QJSValue;
Q_MOC_INCLUDE("QJSValue")
Q_MOC_INCLUDE("presentation/chat/UnsentWords.hpp")

namespace kodosi {
class CommandSink;
class Links;
class UnsentWords;

/// The canvas beside each session: what it shows, what is new on it, and the window that an agent works in.
class CanvasModel final : public QObject {
    Q_OBJECT
    /// What to draw for each session, as the runtime names it: current, new, shelf, opening and emptyFiles.
    Q_PROPERTY(QVariantMap views MEMBER m_views NOTIFY changed FINAL)
    Q_PROPERTY(QStringList codeDrafts READ codeDrafts NOTIFY codeDraftsChanged FINAL)
    Q_PROPERTY(QVariantMap desktopWindows READ desktopWindows NOTIFY desktopChanged FINAL)

public:
    CanvasModel(CommandSink& commands, SessionCatalogModel& sessions, Links& links,
        quint64 started = static_cast<quint64>(QDateTime::currentMSecsSinceEpoch()), QObject* parent = nullptr);

    void setCodeEnabled(bool enabled);
    /// Sessions with unsaved changes, even if Code is now hidden.
    [[nodiscard]] QStringList codeDrafts() const;
    /// Navigation and the latest draft survive closing the page, outside its renderer.
    Q_INVOKABLE void flushCodeDrafts();
    [[nodiscard]] bool hasLoadedDrafts() const;
    Q_INVOKABLE void restoreCode(const QString& sessionId, const QString& run, const QJSValue& done);
    Q_INVOKABLE [[nodiscard]] QVariantMap codeState(const QString& sessionId) const;
    Q_INVOKABLE void visitedCode(const QString& sessionId, const QString& run, const QVariantMap& route, double acceptedAt);
    Q_INVOKABLE bool keepCodeDraft(const QString& sessionId, const QString& run, const QVariantMap& draft);

    Q_INVOKABLE void pick(const QString& sessionId, const QString& key);
    [[nodiscard]] bool showsSomething(const QString& sessionId) const;
    /// Shows a kind. A browser or a screen that is not there yet is asked for first.
    Q_INVOKABLE void show(const QString& sessionId, const QString& section);
    Q_INVOKABLE void open(const QString& sessionId, const QString& section = {});
    Q_INVOKABLE void showShelf(const QString& sessionId, bool shown);
    /// The canvas comes on the screen or leaves it. What it shows there counts as seen.
    Q_INVOKABLE void watch(const QString& sessionId, bool shown);
    Q_INVOKABLE void reveal(const QString& sessionId, const QString& key);
    /// Takes what the host announced since the last time. `open` says the canvas is on screen and
    /// `opens` that the app opens it by itself. True asks the caller to show the canvas.
    [[nodiscard]] bool follow(const QString& sessionId, bool open, bool opens);
    void closeCanvas(const QString& sessionId);

    [[nodiscard]] bool hostsSession(const QString& sessionId) const;
    [[nodiscard]] bool holds(const QString& sessionId, const QString& key) const;
    /// Whether the person here chose this kind, for the view that takes it up.
    [[nodiscard]] bool takeChoice(const QString& sessionId, const QString& section);
    /// The person here opened a browser that was not there, and names its first page next.
    Q_INVOKABLE [[nodiscard]] bool opensBrowser(const QString& sessionId) const;
    Q_INVOKABLE void wake(const QString& sessionId);
    Q_INVOKABLE void wakeAsleep(const QString& sessionId);

    Q_INVOKABLE void remove(const QString& sessionId, const QString& key);
    Q_INVOKABLE void removeAll(const QString& sessionId);
    Q_INVOKABLE void trash(const QString& sessionId, const QString& key);
    bool attach(const QString& sessionId, const QUrl& file);
    Q_INVOKABLE void giveFiles(const QString& sessionId, const QString& chooser, const QList<QUrl>& files);

    /// The key of the file or the page on the canvas that a link leads to.
    Q_INVOKABLE [[nodiscard]] QString shownAt(const QString& sessionId, const QString& link) const;
    /// Follows a link in the chat or in the terminal of a session. A file that does not open here goes on the canvas.
    Q_INVOKABLE void follow(const QString& sessionId, const QString& link) { follow(sessionId, link, false); }
    /// Follows a link on a page of the canvas in the same way.
    Q_INVOKABLE void followPage(const QString& sessionId, const QUrl& link) { follow(sessionId, link.toString(QUrl::FullyEncoded), true); }
    /// The page that the browser on the canvas shows. A file has none.
    Q_INVOKABLE [[nodiscard]] QString address(const QString& sessionId, const QString& key) const;
    /// The start of a question about a thing on the canvas, as the runtime writes it for every app.
    Q_INVOKABLE [[nodiscard]] QString question(const QString& sessionId, const QString& key, const QString& words) const;
    /// The person sees what the canvas shows, with its marks closed. Says whether they open by themselves now.
    Q_INVOKABLE [[nodiscard]] bool look(const QString& sessionId, bool typing);
    /// The person put the marks on a thing away. `drawn` says that there are some, which the canvas may hear of later.
    Q_INVOKABLE void putAwayMarks(const QString& sessionId, const QString& key, bool drawn);
    /// What the person wrote about the marks on a thing and did not send.
    Q_INVOKABLE [[nodiscard]] UnsentWords* unsentWords(const QString& sessionId, const QString& key);
    /// Asks who works there about marks, as their page puts it: the agent in this run of the session, or Dosi. `done`
    /// gets whether the question arrived. If not, a note has said why.
    Q_INVOKABLE void mark(const QString& sessionId, const QString& run, const QString& key, const QVariantMap& question,
        const QJSValue& done);

    [[nodiscard]] const QVariantMap& desktopWindows() const { return m_desktopWindows; }
    /// An agent works in a window of this computer.
    [[nodiscard]] bool controlling() const { return !controlledSession().isEmpty(); }
    void stopControl();
    Q_INVOKABLE void desktopIntent(const QString& sessionId, const QVariantMap& intent);
    void reset();

signals:
    void changed();
    /// A file is on the canvas because the person followed a link to it.
    void fileShown(const QString& sessionId);
    void codeDraftsChanged();
    void desktopChanged();
    void videoChosen(const QString& sessionId, const QString& section);
    void filesGiven(const QString& sessionId, const QString& chooser, const QStringList& keys);

private:
    struct Canvas {
        /// The runtime's view of it, and what that view last saw.
        QJsonObject view;
        std::optional<QJsonObject> seen;
        /// The browser or the screen that the person chose, and whether it was not there yet.
        QString chosen;
        bool fresh = false;
        bool woken = false;
    };

    struct CodeState {
        enum class Recovery { Unknown, Waiting, Loaded };
        Recovery recovery = Recovery::Unknown;
        QStringList identity;
        QVariantMap page;
        bool dirty = false;

        [[nodiscard]] bool hasDraft() const { return recovery == Recovery::Waiting || page.contains(QStringLiteral("draft")); }
    };

    CommandSink& m_commands;
    SessionCatalogModel& m_sessions;
    Links& m_links;
    quint64 m_started = 0;
    bool m_codeEnabled = false;
    bool m_codeListed = false;
    QTimer m_codeTimer;
    QHash<QString, CodeState> m_code;
    QHash<QString, Canvas> m_canvases;
    QVariantMap m_views;
    /// The windows that sessions use, as the engine tells the owner of each.
    QVariantMap m_desktopWindows;
    /// How many views on the screen show the canvas of a session.
    QHash<QString, int> m_watched;

    void observe();
    CodeState* writableCode(const QString& sessionId, const QString& run);
    [[nodiscard]] QString controlledSession() const;
    QJsonObject step(const QString& sessionId, const QJsonObject& action);
    void request(const QString& sessionId, const QJsonObject& request);
    /// Asks for a browser or a screen that the canvas waits for.
    void expect(const QString& sessionId, const QJsonObject& request);
    bool attach(const QString& sessionId, const QUrl& file, bool toPage, std::function<void(const QString& key)> done);
    void follow(const QString& sessionId, const QString& link, bool onCanvas);
    /// Brings what the person gave or asked for to the front, not the browser or the screen that they chose before.
    void bring(const QString& sessionId, const QString& key);
};
}
