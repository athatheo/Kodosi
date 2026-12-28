#pragma once

#include "presentation/projects/ProjectPage.hpp"
#include "runtime/CommandSink.hpp"

#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

#include <functional>

namespace kodosi {
class AccountModel;
class AppWindows;
class SessionCatalogModel;
class WorkbenchModel;

/// The projects of the account, and the one that the window shows with its conversation, tasks and repositories.
class ProjectsModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool creating READ creating NOTIFY workChanged FINAL)
    Q_PROPERTY(bool inviting READ inviting NOTIFY workChanged FINAL)
    Q_PROPERTY(bool addingTask READ addingTask NOTIFY workChanged FINAL)
    Q_PROPERTY(bool changingTask READ changingTask NOTIFY workChanged FINAL)
    Q_PROPERTY(QVariantList projects READ projects NOTIFY catalogChanged FINAL)
    Q_PROPERTY(QVariantList invitations MEMBER m_invitations NOTIFY catalogChanged FINAL)
    Q_PROPERTY(QStringList unreadProjects READ unreadProjects NOTIFY catalogChanged FINAL)
    Q_PROPERTY(QString selectedProjectId READ selectedProjectId NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QVariantMap selectedProject MEMBER m_selected NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QVariantList members READ members NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QStringList sessionIds MEMBER m_sessionIds NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QVariantMap content READ content NOTIFY contentChanged FINAL)
    Q_PROPERTY(QVariantList messages READ messages NOTIFY messagesChanged FINAL)
    /// The page of the project that is open. Without one it is an empty page.
    Q_PROPERTY(kodosi::ProjectPage* page READ page NOTIFY selectionChanged FINAL)
    Q_PROPERTY(QVariantMap issuesByRepository MEMBER m_issuesByRepository NOTIFY issuesChanged FINAL)
    Q_PROPERTY(QVariantMap repositoryChoices READ repositoryChoices NOTIFY repositoryChoicesChanged FINAL)

public:
    ProjectsModel(CommandSink& commands, SessionCatalogModel& sessions, WorkbenchModel& workbench, AppWindows& windows,
        AccountModel& account);

    [[nodiscard]] bool creating() const
    {
        return m_commands.asks(this, QLatin1StringView("project.create")) || m_commands.asks(this, QLatin1StringView("folders.project"));
    }
    [[nodiscard]] bool inviting() const { return m_commands.asks(this, QLatin1StringView("project.invite")); }
    [[nodiscard]] bool addingTask() const;
    [[nodiscard]] bool changingTask() const;
    [[nodiscard]] QVariantList projects() const { return m_projects; }
    [[nodiscard]] QStringList unreadProjects() const;
    [[nodiscard]] QString selectedProjectId() const { return m_selectedId; }
    /// The project whose conversation shows down to its end.
    [[nodiscard]] QString readingId() const { return m_reading; }
    [[nodiscard]] QStringList sessionIds() const { return m_sessionIds; }
    [[nodiscard]] QVariantList members() const { return m_selected.value(QStringLiteral("members")).toList(); }
    [[nodiscard]] QVariantMap content() const { return m_memberships.value(m_selectedId).content; }
    [[nodiscard]] QVariantList messages() const { return m_messages; }
    [[nodiscard]] ProjectPage* page() const { return m_pages.value(m_selectedId, m_noPage); }
    [[nodiscard]] QVariantMap repositoryChoices() const { return m_repositoryChoices; }

    void followSession(const QString& replaced, const QString& id);

    Q_INVOKABLE void create(const QString& name, const QString& computer = {}, const QString& folder = {});
    Q_INVOKABLE void finishCreation(const QString& id, const QString& computer, const QString& folder, const QString& previous);
    Q_INVOKABLE void open(const QString& id);
    /// Opens a project and its page.
    Q_INVOKABLE void show(const QString& id);
    Q_INVOKABLE void rename(const QString& name);
    Q_INVOKABLE void remove();
    Q_INVOKABLE void leave();
    Q_INVOKABLE void invite(const QString& userId);
    Q_INVOKABLE void removeMember(const QString& userId);
    Q_INVOKABLE void acceptInvitation(const QString& id);
    Q_INVOKABLE void declineInvitation(const QString& id);
    Q_INVOKABLE void markUnread(const QString& projectId, bool unread);
    Q_INVOKABLE void copyAgentInstructions();

    /// Does something in the project that is open. The type names it, as the runtime does.
    Q_INVOKABLE void act(const QVariantMap& action);
    /// Posts the message that the person wrote.
    Q_INVOKABLE void post();
    /// Makes a task of the draft in the Tasks tab.
    Q_INVOKABLE void submitTask(const QVariantMap& action);
    Q_INVOKABLE void listRepositories();
    void reset();

signals:
    void readingChanged();
    void workChanged();
    void asked();
    void contentChanged();
    void messagesChanged();
    void issuesChanged();
    /// Another section or session shows on a page, or its canvas opened or closed.
    void placeChanged();
    void created(const QString& projectId);
    void folderSaveFailed(const QString& projectId, const QString& computer);
    void invited(const QString& userId);
    void catalogChanged();
    void selectionChanged();
    void repositoryChoicesChanged();

private:
    struct Membership {
        QVariantMap content;
        /// A history reset can move the first message while an earlier page is in flight.
        quint64 readingBefore = 0;
    };

    CommandSink& m_commands;
    SessionCatalogModel& m_sessions;
    WorkbenchModel& m_workbench;
    AppWindows& m_windows;
    AccountModel& m_account;
    QVariantList m_projects;
    QVariantList m_invitations;
    bool m_listed = false;
    QString m_selectedId;
    QVariantMap m_selected;
    QStringList m_sessionIds;
    QVariantList m_messages;
    QVariantMap m_issuesByRepository;
    QVariantMap m_repositoryChoices;
    QHash<QString, Membership> m_memberships;
    /// They outlive a membership, for the words in them.
    QHash<QString, ProjectPage*> m_pages;
    ProjectPage* m_noPage;
    QString m_reading;

    [[nodiscard]] static QString idOf(const QVariant& entry);
    /// What someone does in a project, for a command that says so.
    [[nodiscard]] static QString kindOf(const QJsonObject& fields);
    /// The content of a project with this news in it. The runtime tells the news in their order, so what comes last is right.
    [[nodiscard]] static QVariantMap with(const QVariantMap& content, QVariantMap news);
    /// Whether the person did something of these kinds that has no answer yet.
    [[nodiscard]] bool waitsFor(const QStringList& kinds) const;
    QString ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered);
    /// Changes the project that is open.
    void change(QLatin1StringView type, QJsonObject fields = {}, std::function<void(const QString& projectId)> done = {});
    QString askAct(const QVariantMap& action, CommandSink::Answered answered);
    void submit(const QVariantMap& action, std::function<void(ProjectPage& page)> done);
    void read(quint64 before);
    void readEarlier(quint64 before);
    void loadIssues(const QString& repository);
    void applyCatalog(const QJsonObject& event);
    void applyNews(const QJsonArray& news);
    void take(const QVariantMap& news);
    void retire(const QString& id);
    void clearSelection();
    void refreshSessions();
    void refreshMessages();
    ProjectPage& pageOf(const QString& id);
    [[nodiscard]] bool onScreen() const;
    void followReading();
};
}
