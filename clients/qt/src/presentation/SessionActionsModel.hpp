#pragma once

#include "app/DeepLinkRouter.hpp"
#include "presentation/TerminalTypeAhead.hpp"

#include <QDeadlineTimer>
#include <QJsonObject>
#include <QHash>
#include <QList>
#include <QObject>
#include <QSet>
#include <QStringList>
#include <QVariantMap>

#include <functional>
#include <optional>
#include <utility>

namespace kodosi {
class DesktopSettings;
class DesktopStateModel;
class SessionCatalogModel;
class Workspace;

class SessionActionsModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged FINAL)

public:
    SessionActionsModel(Workspace& workspace, SessionCatalogModel& sessions,
        DesktopStateModel& desktop, DesktopSettings& settings);

    bool busy() const;
    void setStartSize(std::function<QJsonObject()> startSize) { m_startSize = std::move(startSize); }

    Q_INVOKABLE void refresh();
    Q_INVOKABLE bool activate(const QString& sessionId);
    void openNotified(const QString& sessionId, const QString& activationToken);
    Q_INVOKABLE bool activateInProject(const QString& sessionId);
    Q_INVOKABLE bool minimize(const QString& sessionId);
    Q_INVOKABLE bool create(const QString& name, const QString& directory, const QString& command = {},
        const QString& prompt = {}, const QString& projectId = {}, const QVariantMap& agent = {},
        const QString& computer = {}, const QString& like = {});
    Q_INVOKABLE bool createInFolder(const QString& key);
    Q_INVOKABLE bool createQuick();
    Q_INVOKABLE bool createSameAgent();
    Q_INVOKABLE bool createOnBranch(const QString& directory, const QString& branch);
    Q_INVOKABLE void suggestBranch();
    Q_INVOKABLE bool resume(const QString& provider, const QString& nativeConversationId,
        const QString& workingDirectory);
    Q_INVOKABLE bool close(const QString& sessionId);
    Q_INVOKABLE bool hide(const QString& sessionId);
    Q_INVOKABLE bool rename(const QString& sessionId, const QString& name);
    // Lets the terminal's agent go on with the task that a restart cut off.
    Q_INVOKABLE bool continueTask(const QString& sessionId);
    // Shows what the terminal's branch folder changed on its canvas.
    Q_INVOKABLE bool showChanges(const QString& sessionId);
    Q_INVOKABLE bool changeAgent(const QString& sessionId, const QVariantMap& change);
    Q_INVOKABLE bool input(const QString& sessionId, const QString& text);
    Q_INVOKABLE bool pastePicture(const QString& sessionId, const QString& path);
    // Pastes the first files that a paste takes, by their paths on this computer.
    Q_INVOKABLE bool pasteFiles(const QString& sessionId, const QStringList& paths);
    Q_INVOKABLE bool takeCreated(const QString& sessionId);
    Q_INVOKABLE void giveTypedKeys(const QString& sessionId);
    Q_INVOKABLE void pickFace(const QString& sessionId, const QString& face);
    Q_INVOKABLE void arrange(const QStringList& sessionIds);
    Q_INVOKABLE void markUnread(const QString& sessionId, bool unread);
    Q_INVOKABLE bool share(const QString& sessionId, const QStringList& userIds,
        const QStringList& expectedUserIds = {});
    Q_INVOKABLE bool leave(const QString& sessionId);
    Q_INVOKABLE bool attachProject(const QString& sessionId, const QString& projectId);
    // The terminal shows in the project only once it is in, since the runtime may ask the owner
    // first.
    Q_INVOKABLE bool dropOnProject(const QString& sessionId, const QString& projectId);

signals:
    void busyChanged();
    void branchSuggested(QString branch);
    void activated(QString sessionId);

private:
    friend class Workspace;

    Workspace& m_workspace;
    SessionCatalogModel& m_sessions;
    DesktopStateModel& m_desktop;
    DesktopSettings& m_settings;
    std::optional<DeepLinkDestination> m_activeLink;
    struct NotifiedSession {
        QString sessionId;
        QDeadlineTimer until;
        bool listShown = false;
    };
    std::optional<NotifiedSession> m_notified;
    QList<DeepLinkDestination> m_links;
    QHash<QString, QString> m_projectCreations;
    QSet<QString> m_created;
    TerminalTypeAhead m_typeAhead;
    std::function<QJsonObject()> m_startSize;
    void completeCreation(const QString& sessionId, const QString& projectId, bool chat = false);
    void showInProject(const QString& sessionId, const QString& projectId);
    bool activateSession(const QString& sessionId, bool inProject);
    bool opening(const QString& sessionId) const;
    bool openRemote(const QString& sessionId, bool quiet = false);
    void release(const QString& sessionId);
    void dropRemote(const QString& sessionId);

    bool openQuick(const QString& like);
    bool createInternal(const QString& name, const QString& directory,
        const QString& provider, const QString& nativeConversationId, const QString& projectId = {},
        const QString& branch = {}, const QJsonObject& line = {});
    bool command(QString type, const QString& id, QJsonObject values = {}, bool ownerOnly = false,
        QString projectId = {});
    void route(const DeepLinkDestination& destination);
    void activatePendingLink();
    void showNotified();
    void reset(bool clearLinks);
};
}
