#include "presentation/projects/ProjectsModel.hpp"
#include "presentation/account/AccountModel.hpp"
#include "presentation/AppWindows.hpp"
#include "presentation/WorkbenchModel.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"

#include <QClipboard>
#include <QGuiApplication>
#include <QJsonArray>
#include <QSet>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {

QString ProjectsModel::idOf(const QVariant& entry)
{
    return entry.toMap().value(u"id"_s).toString();
}

QString ProjectsModel::kindOf(const QJsonObject& fields)
{
    return fields["action"_L1]["type"_L1].toString();
}

ProjectsModel::ProjectsModel(
    CommandSink& commands, SessionCatalogModel& sessions, WorkbenchModel& workbench, AppWindows& windows, AccountModel& account)
    : m_commands(commands)
    , m_sessions(sessions)
    , m_workbench(workbench)
    , m_windows(windows)
    , m_account(account)
    , m_noPage(new ProjectPage(commands, this))
{
    commands.hear("projects.snapshot"_L1, this, [this](const QJsonObject& event) { applyCatalog(event); });
    commands.hear("projects.news"_L1, this, [this](const QJsonObject& event) { applyNews(event["news"_L1].toArray()); });
    commands.hear("project.snapshot"_L1, this, [this](const QJsonObject& event) { take(event["content"_L1].toObject().toVariantMap()); });
    commands.hear("project.earlier"_L1, this, [this](const QJsonObject& event) {
        const auto earlier = event["content"_L1].toObject().toVariantMap();
        const auto member = m_memberships.value(earlier.value(u"projectId"_s).toString());
        const auto first = member.content.value(u"messages"_s).toList().value(0).toMap();
        if (member.readingBefore && member.readingBefore == first.value(u"position"_s).toULongLong())
            take(earlier);
    });
    commands.hear("project.show"_L1, this, [this](const QJsonObject& event) {
        if (const auto id = event["projectId"_L1].toString(); !id.isEmpty()) {
            m_windows.answerShowRequest();
            show(id);
        }
    });
    connect(&sessions, &SessionCatalogModel::forgotten, this, &ProjectsModel::refreshSessions);
    connect(&sessions, &SessionCatalogModel::received, this, &ProjectsModel::refreshSessions);
    connect(&workbench, &WorkbenchModel::pageChanged, this, &ProjectsModel::followReading, Qt::QueuedConnection);
}

bool ProjectsModel::addingTask() const
{
    return waitsFor({ u"createTask"_s, u"importIssue"_s, u"taskFromMessage"_s });
}

bool ProjectsModel::changingTask() const
{
    return waitsFor({ u"updateTask"_s });
}

bool ProjectsModel::waitsFor(const QStringList& kinds) const
{
    return m_commands.asks(this, [&kinds](const QString&, const QJsonObject& fields) { return kinds.contains(kindOf(fields)); });
}

QString ProjectsModel::ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered)
{
    const auto id = m_commands.ask(type, std::move(fields), this, [this, answered = std::move(answered)](const CommandSink::Answer& answer) {
        emit workChanged();
        answered(answer);
    });
    emit asked();
    emit workChanged();
    return id;
}

QStringList ProjectsModel::unreadProjects() const
{
    QStringList unread;
    for (const auto& project : m_projects) {
        if (project.toMap().value(u"unread"_s).toBool())
            unread.append(idOf(project));
    }
    return unread;
}

void ProjectsModel::applyCatalog(const QJsonObject& event)
{
    m_projects = event["projects"_L1].toArray().toVariantList();
    m_invitations = event["invitations"_L1].toArray().toVariantList();
    m_listed = true;
    QSet<QString> present;
    for (const auto& project : std::as_const(m_projects)) {
        present.insert(idOf(project));
        m_memberships.tryEmplace(idOf(project));
    }
    for (const auto& id : m_memberships.keys()) {
        if (!present.contains(id))
            retire(id);
    }
    emit catalogChanged();
    if (m_selectedId.isEmpty())
        return;
    const auto selected = std::ranges::find(m_projects, m_selectedId, idOf);
    if (selected == m_projects.end())
        return open({});
    m_selected = selected->toMap();
    emit selectionChanged();
}

void ProjectsModel::applyNews(const QJsonArray& news)
{
    for (const auto& value : news) {
        const auto change = value.toObject().toVariantMap();
        const auto project = std::ranges::find(m_projects, idOf(change), idOf);
        if (project == m_projects.end())
            continue;
        auto entry = project->toMap();
        entry.insert(change);
        *project = entry;
        if (idOf(entry) == m_selectedId) {
            m_selected = entry;
            emit selectionChanged();
        }
    }
    emit catalogChanged();
}

void ProjectsModel::clearSelection()
{
    m_selected.clear();
    m_issuesByRepository.clear();
    emit issuesChanged();
    m_commands.forget(this, "repositories.list"_L1);
    m_repositoryChoices.clear();
    emit repositoryChoicesChanged();
}

void ProjectsModel::show(const QString& id)
{
    m_workbench.setPage(WorkbenchModel::Projects);
    open(id);
}

void ProjectsModel::open(const QString& id)
{
    const bool changed = m_selectedId != id;
    m_selectedId = id;
    if (!id.isEmpty())
        pageOf(id).message()->open({ { u"in"_s, u"project"_s }, { u"projectId"_s, id } });
    if (changed) {
        clearSelection();
        const auto project = std::ranges::find(m_projects, id, idOf);
        if (project != m_projects.end())
            m_selected = project->toMap();
        refreshMessages();
    }
    m_sessionIds.clear();
    refreshSessions();
    if (changed)
        emit contentChanged();
    emit selectionChanged();
    followReading();
    m_commands.forget(this, [&id](const QString&, const QJsonObject& fields) {
        return kindOf(fields) == "issues"_L1 && fields["projectId"_L1] != id;
    });
    if (id.isEmpty()) {
        if (m_workbench.page() == WorkbenchModel::Projects)
            m_workbench.setPage(WorkbenchModel::Sessions);
        return;
    }
    if (changed)
        act({ { u"type"_s, u"read"_s } });
}

void ProjectsModel::refreshSessions()
{
    QStringList ids;
    if (!m_selectedId.isEmpty()) {
        for (const auto& session : m_sessions.all()) {
            if (session.projectId == m_selectedId && !session.closing())
                ids.append(session.id);
        }
    }
    if (std::exchange(m_sessionIds, ids) != ids)
        emit selectionChanged();
}

void ProjectsModel::create(const QString& name, const QString& computer, const QString& folder)
{
    ask("project.create"_L1, { { u"name"_s, name.trimmed() } }, [this, computer, folder](const CommandSink::Answer& answer) {
        if (!answer)
            return m_commands.report(answer.error());
        // A project has the id of the request that made it.
        const auto id = answer->value("requestId"_L1).toString();
        if (folder.isEmpty()) {
            show(id);
            emit created(id);
            return;
        }
        finishCreation(id, computer, folder, computer);
    });
}

void ProjectsModel::finishCreation(const QString& id, const QString& computer, const QString& folder, const QString& previous)
{
    QJsonObject fields { { u"projectId"_s, id } };
    if (!previous.isEmpty())
        fields.insert("computer"_L1, previous);
    if (folder.isEmpty() || computer != previous)
        fields.insert("clear"_L1, true);
    else
        fields.insert("path"_L1, folder);
    ask("folders.project"_L1, std::move(fields), [this, computer, previous, folder, id](const CommandSink::Answer& saved) {
        if (!saved) {
            emit folderSaveFailed(id, previous);
            return m_commands.report(saved.error());
        }
        if (computer != previous && !folder.isEmpty())
            return finishCreation(id, computer, folder, computer);
        show(id);
        emit created(id);
    });
}

void ProjectsModel::change(QLatin1StringView type, QJsonObject fields, std::function<void(const QString& projectId)> done)
{
    if (m_selectedId.isEmpty())
        return;
    fields.insert("projectId"_L1, m_selectedId);
    ask(type, std::move(fields), [this, id = m_selectedId, done = std::move(done)](const CommandSink::Answer& answer) {
        if (!answer)
            m_commands.report(answer.error());
        else if (done)
            done(id);
    });
}

void ProjectsModel::rename(const QString& name)
{
    change("project.rename"_L1, { { u"name"_s, name.trimmed() } });
}

void ProjectsModel::remove()
{
    change("project.delete"_L1, {}, [this](const QString& id) { retire(id); });
}

void ProjectsModel::leave()
{
    change("project.leave"_L1, {}, [this](const QString& id) { retire(id); });
}

void ProjectsModel::invite(const QString& userId)
{
    change("project.invite"_L1, { { u"userId"_s, userId } }, [this, userId](const QString&) { emit invited(userId); });
}

void ProjectsModel::removeMember(const QString& userId)
{
    change("project.removeMember"_L1, { { u"userId"_s, userId } });
}

void ProjectsModel::acceptInvitation(const QString& id)
{
    const auto invitation = std::ranges::find(m_invitations, id, idOf);
    const auto projectId = invitation == m_invitations.end() ? QString {} : invitation->toMap().value(u"projectId"_s).toString();
    ask("project.invitation.accept"_L1, { { u"invitationId"_s, id } }, [this, projectId](const CommandSink::Answer& answer) {
        if (!answer)
            m_commands.report(answer.error());
        else if (!projectId.isEmpty())
            show(projectId);
    });
}

void ProjectsModel::declineInvitation(const QString& id)
{
    ask("project.invitation.reject"_L1, { { u"invitationId"_s, id } }, [this](const CommandSink::Answer& answer) {
        if (!answer)
            m_commands.report(answer.error());
    });
}

void ProjectsModel::markUnread(const QString& projectId, bool unread)
{
    m_commands.perform("project.unread"_L1, { { u"projectId"_s, projectId }, { u"unread"_s, unread } });
}

void ProjectsModel::copyAgentInstructions()
{
    QGuiApplication::clipboard()->setText(u"Read `kodosi skill`, then use `kodosi --json project --project %1 context`. "
                                          "You can read and post updates, create and pick up tasks, and share results for this work."_s
                                              .arg(m_selectedId));
}

void ProjectsModel::loadIssues(const QString& repository)
{
    if (repository.isEmpty() || m_issuesByRepository.value(repository).toMap().value(u"loading"_s).toBool())
        return;
    const auto show = [this, repository](const QVariantMap& list) {
        m_issuesByRepository.insert(repository, list);
        emit issuesChanged();
    };
    show({ { u"loading"_s, true } });
    askAct({ { u"type"_s, u"issues"_s }, { u"repositoryId"_s, repository } }, [show](const CommandSink::Answer& answer) {
        if (answer)
            show({ { u"entries"_s, answer->value("issues"_L1).toArray().toVariantList() } });
        else
            show({ { u"failure"_s, answer.error().message } });
    });
}

void ProjectsModel::listRepositories()
{
    if (m_selectedId.isEmpty())
        return;
    const auto show = [this](const QVariantMap& choices) {
        m_repositoryChoices = choices;
        emit repositoryChoicesChanged();
    };
    m_commands.forget(this, "repositories.list"_L1);
    show({ { u"loading"_s, true } });
    m_commands.ask("repositories.list"_L1, { { u"projectId"_s, m_selectedId } }, this, [show](const CommandSink::Answer& answer) {
        show(answer ? answer->value("repositories"_L1).toObject().toVariantMap()
                    : QVariantMap { { u"failure"_s, answer.error().message } });
    });
}

void ProjectsModel::reset()
{
    m_projects.clear();
    m_invitations.clear();
    m_listed = false;
    m_selectedId.clear();
    m_sessionIds.clear();
    m_memberships.clear();
    for (auto* page : std::exchange(m_pages, {}))
        page->deleteLater();
    clearSelection();
    refreshMessages();
    if (onScreen())
        m_workbench.setPage(WorkbenchModel::Sessions);
    emit contentChanged();
    emit catalogChanged();
    emit selectionChanged();
    followReading();
}
}
