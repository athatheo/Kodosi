#pragma once

#include "runtime/RuntimeEventFaults.hpp"

#include <QAbstractListModel>
#include <QHash>
#include <QJsonObject>
#include <QStringList>
#include <QVariantMap>
#include <optional>

namespace kodosi {

class SessionCatalogModel final : public QAbstractListModel {
    Q_OBJECT
    Q_PROPERTY(int count READ rowCount NOTIFY countChanged FINAL)
    Q_PROPERTY(QVariantList folderGroups READ folderGroups NOTIFY folderGroupsChanged FINAL)
    Q_PROPERTY(QVariantList sessions READ sessions NOTIFY folderGroupsChanged FINAL)
    Q_PROPERTY(QVariantList listedSessions READ listedSessions NOTIFY folderGroupsChanged FINAL)
    Q_PROPERTY(QStringList attention READ attention NOTIFY attentionChanged FINAL)
    Q_PROPERTY(QStringList unseen READ unseen NOTIFY attentionChanged FINAL)
    Q_PROPERTY(QVariantMap sending READ sending NOTIFY sendingChanged FINAL)
    Q_PROPERTY(AuthorityState authorityState READ authorityState NOTIFY authorityStateChanged FINAL)
    Q_PROPERTY(QString authorityError READ authorityError NOTIFY authorityStateChanged FINAL)
public:
    enum AuthorityState { Loading, Loaded, Failed };
    Q_ENUM(AuthorityState)
    struct Session {
        QString id;
        QString incarnationId;
        QString name;
        QString program;
        int programAccount = -1;
        bool programOutside = false;
        QString programNote;
        QVariantMap programSettings;
        QVariantMap programLive;
        QVariantMap programPending;
        bool working = false;
        QString waiting;
        QString activity;
        QString programKind;
        QString programTitle;
        QString programMessage;
        int programProgress = -1;
        QString placeKind;
        QString placeName;
        bool root = false;
        bool repository = false;
        QStringList connectedUsers;
        QString kind;
        QString workingDirectory;
        QString ownerUserId;
        QString ownerName;
        QString hostDeviceId;
        QString hostName;
        QString projectId;
        QString projectName;
        QString status;
        QString connectionState;
        QString look;
        // Where the agent that reports to the terminal's chat works, while one does.
        QString face;
        // The face that this computer shows: the person's pick while it holds, else where the agent works.
        QString shownFace;
        // The helpers of the terminal's agent that work now.
        int helpers = 0;
        bool stalled = false;
        bool direct = false;
        bool showsScreen = false;
        // The agent stopped in the middle of a task when its computer's Kodosi stopped.
        bool stopped = false;
        // The lines that the terminal's branch folder added and removed, or -1 without changes.
        int added = -1;
        int removed = -1;
        QString message;
        QStringList sharedWith;
        QString restoredFrom;
        QVariantMap canvas;
        bool isOwner = false;
        bool attention = false;
        bool unread = false;
        bool hidden = false;
    };
    struct PresentationSession {
        QString id;
        QString kind;
        bool canAttach = false;
        bool canOpen = false;
        bool isRemoteConnectable = false;
        bool canControl = false;
        bool canType = false;
        bool away = false;
    };
    enum Role {
        SessionIdRole = Qt::UserRole + 1,
    };
    explicit SessionCatalogModel(QObject* parent = nullptr);
    [[nodiscard]] QVariantList folderGroups() const;
    [[nodiscard]] QVariantList sessions() const;
    [[nodiscard]] QVariantList listedSessions() const;
    [[nodiscard]] QStringList attention() const { return m_attention; }
    // The sessions whose state waits for the person or that they marked unread. Only attention
    // notifies.
    [[nodiscard]] QStringList unseen() const { return m_unseen; }
    // The file on its way to each session of another computer: its name, which a pasted picture
    // lacks, the part of it sent, and whether it arrived.
    [[nodiscard]] QVariantMap sending() const { return m_sending; }
    void receiveFile(const QJsonObject& event);
    [[nodiscard]] QStringList visible() const;
    Q_INVOKABLE void setVisible(const QString& id, bool visible);
    [[nodiscard]] bool waiting(const QString& id) const;
    [[nodiscard]] QString attentionText(const QString& id) const;
    // The last part of a folder path between separators, or the path if it has none, for
    // example `/`. Hosts report `/…` on Linux and macOS, and `C:\…` or `\\server\share\…` on Windows.
    Q_INVOKABLE [[nodiscard]] static QString folderName(const QString& path);
    [[nodiscard]] int rowCount(const QModelIndex& parent = {}) const override;
    [[nodiscard]] QVariant data(const QModelIndex&, int role) const override;
    [[nodiscard]] AuthorityState authorityState() const { return m_state; }
    [[nodiscard]] QString authorityError() const { return m_error; }
    [[nodiscard]] bool hasAuthoritativeSnapshot() const { return m_state == Loaded; }
    [[nodiscard]] bool containsSession(const QString& id) const;
    Q_INVOKABLE [[nodiscard]] QVariantMap presentationForSession(const QString& id) const;
    [[nodiscard]] std::optional<Session> session(const QString& id) const;
    [[nodiscard]] const QVector<Session>& all() const { return m_sessions; }
    [[nodiscard]] static QString computerOf(const Session& session);
    [[nodiscard]] std::optional<QString> ownRestart(const QString& id) const;
    [[nodiscard]] std::optional<PresentationSession> presentationSession(const QString& id) const;
    [[nodiscard]] std::optional<QString> incarnationForSession(const QString& id) const;
    void apply(const QJsonObject& event);
    // The person put these sessions, which share a list in the sidebar, in this order. The list
    // keeps it until the runtime answers the request, also through a list that the runtime sent
    // before it took the order.
    void arrange(const QStringList& ids, const QString& request);
    // The runtime answered this request of an order: its lists have the order from then on, or
    // keep theirs when it refused, and so does this list then.
    void answered(const QString& request, bool refused);
    // The answer is lost, as when the app fell behind the runtime.
    void forgetArrangement();
    void resetRuntimeAuthority();
    void beginRefresh();
    void fail(QString error);
signals:
    void folderGroupsChanged();
    void countChanged();
    void authorityStateChanged();
    void authoritativeSnapshotApplied();
    void attentionChanged();
    void visibleChanged();
    void sendingChanged();
    void sendFailed(const QString& sessionId, const QString& message);
    void sessionsHidden(const QStringList& sessionIds);

private:
    QVector<Session> m_sessions;
    QStringList m_arrangement;
    QStringList m_arrangedFrom;
    QString m_arrangementRequest;
    mutable std::optional<QVariantList> m_sessionsCache;
    mutable std::optional<QVariantList> m_listedCache;
    mutable std::optional<QVariantList> m_groupsCache;
    QStringList m_attention;
    QStringList m_unseen;
    QVariantMap m_sending;
    QHash<QString, int> m_views;
    AuthorityState m_state = Loading;
    QString m_error;
    RuntimeEventFaults m_faults;
    [[nodiscard]] static std::optional<Session> decode(const QJsonObject& object);
    [[nodiscard]] static std::optional<QVariantMap> decodeCanvas(const QJsonValue& value);
    [[nodiscard]] static std::optional<QVariantMap> decodeAgentSettings(const QJsonValue& value);
    [[nodiscard]] static std::optional<QVariantMap> decodeAgentLive(const QJsonValue& value);
    [[nodiscard]] static PresentationSession presentation(const Session& session);
    [[nodiscard]] static QString sign(const Session& session);
    [[nodiscard]] static QString signLabel(const Session& session);
    [[nodiscard]] static QString report(const Session& session);
    [[nodiscard]] static QString placeLabel(const Session& session);
    [[nodiscard]] QVariantMap fields(const Session& session) const;
    [[nodiscard]] bool samePresentation(const QVector<Session>& before, const QVector<Session>& after) const;
    void reorder(const QStringList& ids);
};

}
