#pragma once

#include "runtime/RuntimeBridge.hpp"

#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
class AgentLauncherModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString computer READ computer CONSTANT FINAL)
    Q_PROPERTY(QVariantList agents READ agents NOTIFY agentsChanged FINAL)
    Q_PROPERTY(QVariantMap models READ models NOTIFY modelsChanged FINAL)
    Q_PROPERTY(QStringList loadingModels READ loadingModels NOTIFY modelsChanged FINAL)
    Q_PROPERTY(QVariantMap choice READ choice NOTIFY choiceChanged FINAL)
    Q_PROPERTY(QVariantMap plans READ plans NOTIFY plansChanged FINAL)
    Q_PROPERTY(QString accountError READ accountError NOTIFY accountErrorChanged FINAL)
    Q_PROPERTY(bool addingAccount READ addingAccount NOTIFY accountErrorChanged FINAL)
    Q_PROPERTY(QVariantMap usage READ usage NOTIFY usageChanged FINAL)
    Q_PROPERTY(bool usageAvailable READ usageAvailable NOTIFY usageChanged FINAL)
    Q_PROPERTY(QVariantList usageSections READ usageSections NOTIFY usageChanged FINAL)
    Q_PROPERTY(QVariant usageNearest READ usageNearest NOTIFY usageChanged FINAL)
    Q_PROPERTY(bool loadingUsage READ loadingUsage NOTIFY loadingUsageChanged FINAL)
    Q_PROPERTY(QVariantMap places READ places NOTIFY foldersChanged FINAL)
    Q_PROPERTY(QVariantMap listing READ listing NOTIFY foldersChanged FINAL)
    Q_PROPERTY(bool openingFolder READ openingFolder NOTIFY foldersChanged FINAL)
    Q_PROPERTY(QString folderError READ folderError NOTIFY foldersChanged FINAL)
    Q_PROPERTY(QVariantMap updates READ updates NOTIFY updatesChanged FINAL)
    Q_PROPERTY(bool updatesChecked READ updatesChecked NOTIFY updatesChanged FINAL)
    Q_PROPERTY(bool checkingUpdates READ checkingUpdates NOTIFY updatesChanged FINAL)
    Q_PROPERTY(QVariantMap tasks READ tasks NOTIFY tasksChanged FINAL)
    Q_PROPERTY(QVariantList updatableAgents READ updatableAgents NOTIFY updatesChanged FINAL)

public:
    explicit AgentLauncherModel(CommandDispatcher& commands, QObject* parent = nullptr, QString computer = {});

    QString computer() const { return m_computer; }
    Q_INVOKABLE kodosi::AgentLauncherModel* of(const QString& computer);
    QVariantList agents() const { return m_agents; }
    QVariantMap models() const { return m_models; }
    QStringList loadingModels() const { return m_loading; }
    QVariantMap choice() const { return m_choice; }
    QVariantMap plans() const;
    QString accountError() const { return m_accountError; }
    bool addingAccount() const;
    QVariantMap usage() const { return m_usage; }
    bool usageAvailable() const;
    QVariantList usageSections() const;
    QVariant usageNearest() const;
    bool loadingUsage() const;
    QVariantMap places() const { return m_places; }
    QVariantMap listing() const { return m_listing; }
    bool openingFolder() const;
    QString folderError() const { return m_folderError; }
    QVariantMap updates() const { return m_updates; }
    bool updatesChecked() const { return m_updatesChecked; }
    bool checkingUpdates() const;
    QVariantMap tasks() const { return m_tasks; }
    QVariantList updatableAgents() const;

    Q_INVOKABLE void refresh(bool force = false);
    Q_INVOKABLE void loadModels(const QString& agent, bool ask = false);
    Q_INVOKABLE void refreshUsage();
    Q_INVOKABLE void checkUpdates(bool force = false);
    Q_INVOKABLE void installAgent(const QString& agent);
    Q_INVOKABLE void updateAgent(const QString& agent);
    Q_INVOKABLE void updateAllAgents();
    Q_INVOKABLE void watchTasks(bool active);
    Q_INVOKABLE QString accountTitle(const QString& name, const QString& program) const;
    Q_INVOKABLE [[nodiscard]] static QVariantList efforts(const QVariantMap& offer, const QString& modelId);
    Q_INVOKABLE QVariant headline(const QVariantMap& usage, const QString& model) const;
    Q_INVOKABLE QString resetIn(const QVariantMap& limit, double now) const;
    Q_INVOKABLE QString timeToReset(const QVariantMap& limit, double now) const;
    Q_INVOKABLE QString spokenWithReset(const QVariantMap& limit, double now) const;
    Q_INVOKABLE void addAccount(const QString& agent, const QString& name);
    Q_INVOKABLE void chooseAgent(const QString& agent);
    Q_INVOKABLE void choose(const QString& kind, const QString& agent, const QVariant& value);
    Q_INVOKABLE void listFolders(const QString& path = {}, bool browse = false);
    Q_INVOKABLE void closeFolders();

    [[nodiscard]] static QVariantMap describedLimit(QVariantMap limit);
    [[nodiscard]] static QVariant nearestLimit(const QVariantList& limits, const QString& model);

    void apply(const QJsonObject& event);
    void abandonPending(const QString& message);
    void reset();
    void resumeWatching();

signals:
    void agentsChanged();
    void modelsChanged();
    void choiceChanged();
    void plansChanged();
    void accountErrorChanged();
    void foldersChanged();
    void usageSourcesChanged();
    void usageChanged();
    void loadingUsageChanged();
    void updatesChanged();
    void tasksChanged();
    void accountAdded(QString agent, QString name);

private:
    enum class Request { Agents, Models, Account, Choose, Folders, Usage, Updates, InstallAgent, UpdateAgent, Tasks };
    enum class ModelIntent { Passive, Explicit, AskAfterReply };
    struct Pending {
        Request request;
        QString operation;
        QString agent;
        int asOf;
        qint64 taskRevision;
        bool browse = false;
        ModelIntent modelIntent = ModelIntent::Passive;
    };

    CommandDispatcher& m_commands;
    QString m_computer;
    QHash<QString, AgentLauncherModel*> m_computers;
    QHash<QString, Pending> m_pending;
    QVariantList m_agents;
    QVariantMap m_models;
    QStringList m_loading;
    QVariantMap m_choice;
    QString m_accountError;
    QVariantMap m_usage;
    bool m_usageRead = false;
    QVariantMap m_updates;
    bool m_updatesChecked = false;
    bool m_checksUpdatesAgain = false;
    bool m_checksUpdatesForce = false;
    QVariantMap m_serverTasks;
    QVariantMap m_localTaskErrors;
    QVariantMap m_tasks;
    qint64 m_tasksRevision = -1;
    bool m_watchingTasks = false;
    QVariantMap m_places;
    QVariantMap m_listing;
    QString m_folderError;
    qint64 m_refreshedAt = 0;
    int m_changes = 0;
    bool m_refreshesAgain = false;

    QVariantMap plan(const QVariantMap& info) const;
    QString send(Request request, const QString& agent, QJsonObject values, bool browse = false);
    void change(const QJsonObject& change);
    void adopt(const QJsonObject& choice, int asOf);
    bool adoptTasks(const QJsonObject& result, qint64 requestedAt);
    void rebuildTasks();
    void pollTasks(bool initial);
    void scheduleTaskPoll();
};
}
