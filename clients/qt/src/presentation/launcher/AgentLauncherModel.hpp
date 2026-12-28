#pragma once

#include "runtime/CommandSink.hpp"

#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QStringList>
#include <QTimer>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
/// The agents of one computer: which there are, how the next session starts, what they offer and used of their plans,
/// their installs, and the folders to start in. That computer keeps all of it. The app says what its pages show, and
/// draws the last answer.
class AgentLauncherModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString computer MEMBER m_computer CONSTANT FINAL)
    Q_PROPERTY(QVariantList agents MEMBER m_agents NOTIFY agentsChanged FINAL)
    Q_PROPERTY(bool checkingUpdates MEMBER m_checkingUpdates NOTIFY agentsChanged FINAL)
    Q_PROPERTY(QVariantMap choice MEMBER m_choice NOTIFY choiceChanged FINAL)
    Q_PROPERTY(QVariantMap plans READ plans NOTIFY plansChanged FINAL)
    Q_PROPERTY(QString accountError MEMBER m_accountError NOTIFY accountErrorChanged FINAL)
    Q_PROPERTY(bool addingAccount READ addingAccount NOTIFY accountErrorChanged FINAL)
    Q_PROPERTY(bool usageAvailable READ usageAvailable NOTIFY agentsChanged FINAL)
    Q_PROPERTY(QVariantList usageSections READ usageSections NOTIFY agentsChanged FINAL)
    Q_PROPERTY(QVariant usageNearest READ usageNearest NOTIFY agentsChanged FINAL)
    Q_PROPERTY(bool loadingUsage READ loadingUsage NOTIFY agentsChanged FINAL)
    Q_PROPERTY(QVariantMap places MEMBER m_places NOTIFY foldersChanged FINAL)
    Q_PROPERTY(QVariantMap listing MEMBER m_listing NOTIFY foldersChanged FINAL)
    Q_PROPERTY(bool openingFolder MEMBER m_openingFolder NOTIFY foldersChanged FINAL)
    Q_PROPERTY(QString folderError MEMBER m_folderError NOTIFY foldersChanged FINAL)

public:
    /// What a page shows beside which agents there are.
    struct Look {
        QString models;
        QString plan;
        bool usage = false;
        bool updates = false;
    };

    explicit AgentLauncherModel(CommandSink& commands, QObject* parent = nullptr, QString computer = {});

    Q_INVOKABLE kodosi::AgentLauncherModel* of(const QString& computer);
    [[nodiscard]] QVariantMap plans() const;
    [[nodiscard]] bool addingAccount() const;
    [[nodiscard]] bool usageAvailable() const;
    [[nodiscard]] QVariantList usageSections() const;
    [[nodiscard]] QVariant usageNearest() const;
    [[nodiscard]] bool loadingUsage() const;

    /// Keeps what this page shows up to date until it is forgotten.
    void look(const QObject* page, const Look& look);
    void forget(const QObject* page);
    /// Asks anew what the pages show, here and on the other computers, so that they read again what is old.
    void lookAgain();
    /// Asks an agent for its models that says them only on request, because it can open its own sign-in there.
    Q_INVOKABLE void askModels(const QString& agent);
    Q_INVOKABLE void checkUpdates();
    /// Installs or updates an agent.
    Q_INVOKABLE void setUp(const QString& agent, const QString& kind);
    Q_INVOKABLE [[nodiscard]] static QStringList efforts(const QVariantMap& offer, const QString& modelId);
    Q_INVOKABLE void addAccount(const QString& agent, const QString& name);
    Q_INVOKABLE void chooseAgent(const QString& agent);
    Q_INVOKABLE void choose(const QString& kind, const QString& agent, const QVariant& value);
    Q_INVOKABLE void loadProjectFolder(const QString& projectId);
    Q_INVOKABLE void listFolders(const QString& path = {}, bool browse = false);
    Q_INVOKABLE void closeFolders();

    Q_INVOKABLE [[nodiscard]] QVariant headline(const QVariantMap& usage, const QString& model) const;
    Q_INVOKABLE [[nodiscard]] QString resetIn(const QVariantMap& limit, double now) const;
    Q_INVOKABLE [[nodiscard]] QString timeToReset(const QVariantMap& limit, double now) const;
    Q_INVOKABLE [[nodiscard]] QString spokenWithReset(const QVariantMap& limit, double now) const;
    [[nodiscard]] static QVariant nearestLimit(const QVariantList& limits, const QString& model);

    void reset();

signals:
    void agentsChanged();
    void choiceChanged();
    void plansChanged();
    void accountErrorChanged();
    void foldersChanged();
    void projectFolderReceived(const QString& projectId, const QVariant& path);
    void accountAdded();

private:
    CommandSink& m_commands;
    QString m_computer;
    QHash<QString, AgentLauncherModel*> m_computers;

    QVariantList m_agents;
    bool m_checkingUpdates = false;
    QVariantMap m_choice;
    /// The choices that are on their way. What the person chose stands until the computer has them all.
    int m_choosing = 0;
    QString m_accountError;

    QHash<const QObject*, Look> m_looks;
    QTimer m_next;
    /// The revision of the last answer. The next question waits for another one.
    QJsonValue m_seen;

    QVariantMap m_places;
    QVariantMap m_listing;
    bool m_openingFolder = false;
    QString m_folderError;

    /// Asks the computer of this launcher.
    QString ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered);
    void read();
    void adopt(const QJsonObject& shown);
    void adoptChoice(const QJsonObject& choice);
    [[nodiscard]] QVariantMap info(const QString& agent) const;
    [[nodiscard]] QVariantMap plan(const QVariantMap& info) const;
    void change(const QJsonObject& change);
};
}
