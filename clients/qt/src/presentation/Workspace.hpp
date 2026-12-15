#pragma once

#include "app/DeepLinkRouter.hpp"
#include "presentation/AccountModel.hpp"
#include "presentation/DevicesModel.hpp"
#include "presentation/DosiModel.hpp"
#include "presentation/ProjectsModel.hpp"
#include "presentation/PeopleModel.hpp"
#include "presentation/SessionActionsModel.hpp"
#include "presentation/SharingModel.hpp"

#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QPointer>
#include <QStringList>
#include <QUrl>

#include <optional>
#include <tuple>

namespace kodosi {
class CanvasModel;
class CommandDispatcher;
class DesktopSettings;
class DesktopStateModel;
class SessionCatalogModel;

class Workspace final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString error READ error NOTIFY errorChanged FINAL)

public:
    Workspace(CommandDispatcher& commands, SessionCatalogModel& sessions,
        DesktopStateModel& desktop, DesktopSettings& settings, QObject* parent = nullptr);

    QString error() const { return m_error; }
    AccountModel& account() { return m_account; }
    PeopleModel& people() { return m_people; }
    DevicesModel& devices() { return m_devices; }
    ProjectsModel& projects() { return m_projects; }
    DosiModel& dosi() { return m_dosi; }
    SessionActionsModel& sessionActions() { return m_sessionActions; }
    SharingModel& sharing() { return m_sharing; }

    Q_INVOKABLE void clearError();
    void apply(const QJsonObject& event, std::uint64_t accountEpoch);
    void abandonPending(const QString& message);
    void reset();
    void route(const DeepLinkDestination& destination);
    void setError(QString error);
    void setTerminalLook(QString look);
    void attachCanvas(CanvasModel& canvas);
    Q_INVOKABLE void addFiles(const QString& sessionId, const QList<QUrl>& files);
    [[nodiscard]] QString frontSessionId() const;

signals:
    void errorChanged();
    void hostReady();
    void showRequested(const QString& sessionId);
    void accountDataCleared();

private:
    friend class AccountModel;
    friend class DevicesModel;
    friend class DosiModel;
    friend class ProjectsModel;
    friend class PeopleModel;
    friend class SessionActionsModel;
    friend class SharingModel;

    enum class PendingDomain { Session, Project };
    struct Pending {
        PendingDomain domain;
        QString operation;
        QString sessionId;
        QString projectId;
        QVariantMap draft;
        bool quiet = false;
    };

    CommandDispatcher& m_commands;
    SessionCatalogModel& m_sessions;
    DesktopStateModel& m_desktop;
    DesktopSettings& m_settings;
    QPointer<CanvasModel> m_canvas;
    QHash<QString, Pending> m_pending;
    std::optional<std::tuple<QStringList, bool, bool>> m_reportedVisible;
    QString m_terminalLook;
    QString m_reportedLook;
    QString m_viewedDosiCanvas;
    bool m_hostReady = false;
    bool m_restoreAsked = false;
    QString m_error;
    AccountModel m_account;
    PeopleModel m_people;
    DevicesModel m_devices;
    ProjectsModel m_projects;
    SessionActionsModel m_sessionActions;
    DosiModel m_dosi;
    SharingModel m_sharing;

    QString sendRequest(QString type, QJsonObject values = {});
    bool sendUntracked(QString type, QJsonObject values = {});
    QString sendTracked(PendingDomain domain, QString type, QJsonObject values = {},
        QString sessionId = {}, QString projectId = {}, bool quiet = false);
    bool hasPending(PendingDomain domain) const;
    void notifyBusy();
    void reportVisible();
    void reportLook();
    void openCanvas(const QString& sessionId, const QString& section);
    [[nodiscard]] bool canvasOpen(const QString& sessionId) const;
    void followCanvas();
    void viewDosiCanvas();
    void followDosiCanvas();
    void askRestore();
    void receiveResult(const QString& type, const QJsonObject& event);
    void clearAccountData(bool clearLinks, const QString& userId);
    static bool validName(const QString& name);
};
}
