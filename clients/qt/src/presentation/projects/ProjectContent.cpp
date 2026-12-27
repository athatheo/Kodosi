#include "presentation/projects/ProjectsModel.hpp"
#include "presentation/account/AccountModel.hpp"
#include "presentation/WorkbenchModel.hpp"

#include <QDateTime>
#include <QJsonArray>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
const auto position = u"position"_s;

quint64 number(const QVariant& entry, const QString& field)
{
    return entry.toMap().value(field).toULongLong();
}
}

ProjectPage& ProjectsModel::pageOf(const QString& id)
{
    auto*& page = m_pages[id];
    if (!page) {
        page = new ProjectPage(m_commands, this);
        connect(page, &ProjectPage::sectionChanged, this, &ProjectsModel::placeChanged);
        connect(page, &ProjectPage::sessionChanged, this, &ProjectsModel::placeChanged);
        connect(page, &ProjectPage::readingChanged, this, &ProjectsModel::followReading);
    }
    return *page;
}

QVariantMap ProjectsModel::with(const QVariantMap& content, QVariantMap news)
{
    const auto purge = u"lastMessagePurgeSequence"_s;
    const auto previous = number(content, purge);
    const auto incoming = number(news, purge);
    if (previous != incoming)
        return incoming > previous ? news : content;

    QVariantMap messages;
    for (const auto& message : content.value(u"messages"_s).toList() + news.value(u"messages"_s).toList())
        messages.insert(idOf(message), message);
    for (const auto& message : news.take(u"replacements"_s).toList()) {
        if (messages.contains(idOf(message)))
            messages.insert(idOf(message), message);
    }
    auto ordered = messages.values();
    const auto cleared = number(news, u"clearedPosition"_s);
    ordered.removeIf([cleared](const QVariant& message) { return number(message, position) <= cleared; });
    std::ranges::sort(ordered, {}, [](const QVariant& message) { return number(message, position); });
    news.insert(u"messages"_s, ordered);
    if (content.isEmpty())
        return news;
    const auto hasOlder = u"hasOlder"_s;
    const auto trimmed = u"historyTrimmed"_s;
    news.insert(hasOlder, content.value(hasOlder).toBool() && news.value(hasOlder).toBool());
    news.insert(trimmed, content.value(trimmed).toBool() || news.value(trimmed).toBool());
    return news;
}

void ProjectsModel::retire(const QString& id)
{
    m_memberships.remove(id);
    // Keep unsent text and outstanding writes. Reads from this membership cannot follow a rejoin.
    m_commands.forget(this, [&id](const QString&, const QJsonObject& fields) {
        const auto kind = kindOf(fields);
        return fields["projectId"_L1] == id && (kind == "read"_L1 || kind == "issues"_L1);
    });
    if (m_selectedId == id)
        open({});
}

void ProjectsModel::act(const QVariantMap& action)
{
    if (m_selectedId.isEmpty())
        return;
    const auto kind = action.value(u"type"_s).toString();
    if (kind == "issues"_L1)
        return loadIssues(action.value(u"repositoryId"_s).toString());
    if (kind == "read"_L1)
        return read(number(action, u"before"_s));
    submit(action, [action](ProjectPage& page) {
        if (const auto note = action.value(u"note"_s); note.isValid())
            page.savedNote(action.value(u"taskId"_s).toString(), note.toString());
    });
}

void ProjectsModel::submitTask(const QVariantMap& action)
{
    if (m_selectedId.isEmpty())
        return;
    submit(action, [task = page()->task()](ProjectPage& page) { page.added(task); });
}

QString ProjectsModel::askAct(const QVariantMap& action, CommandSink::Answered answered)
{
    return ask("project.act"_L1, { { u"projectId"_s, m_selectedId }, { u"action"_s, QJsonObject::fromVariantMap(action) } },
        std::move(answered));
}

void ProjectsModel::submit(const QVariantMap& action, std::function<void(ProjectPage& page)> done)
{
    askAct(action, [this, id = m_selectedId, done = std::move(done)](const CommandSink::Answer& answer) {
        if (answer)
            done(pageOf(id));
        else
            m_commands.report(answer.error());
    });
}

// The message stays on the screen until the runtime says that it is posted, and what the person types meanwhile is the next one.
void ProjectsModel::post()
{
    if (m_selectedId.isEmpty() || page()->message()->blank() || page()->posting())
        return;
    const auto message = page()->message()->words();
    const auto text = message.text.trimmed();
    const auto id = askAct({ { u"type"_s, u"post"_s }, { u"text"_s, text }, { u"drafted"_s, true } },
        [this, message, projectId = m_selectedId](const CommandSink::Answer& answer) {
            auto& page = pageOf(projectId);
            if (answer)
                page.endPost();
            else
                page.returnPost(message, answer.error().message);
            if (projectId == m_selectedId)
                refreshMessages();
        });
    page()->message()->sent(message);
    if (id.isEmpty())
        return;
    page()->beginPost({ { u"id"_s, id }, { u"authorId"_s, m_account.userId() }, { u"authorName"_s, m_account.displayName() },
        { u"text"_s, text }, { u"createdAt"_s, QDateTime::currentDateTimeUtc().toString(Qt::ISODateWithMs) }, { u"pending"_s, true } });
    refreshMessages();
}

// What is here already stays as it is, and what changes later comes by itself. So only a page with nothing on it says why.
void ProjectsModel::read(quint64 before)
{
    if (before != 0)
        return readEarlier(before);
    page()->setFailure({});
    askAct({ { u"type"_s, u"read"_s } }, [this, id = m_selectedId](const CommandSink::Answer& answer) {
        if (!answer && m_memberships[id].content.isEmpty())
            pageOf(id).setFailure(answer.error().message);
    });
}

void ProjectsModel::readEarlier(quint64 before)
{
    auto& member = m_memberships[m_selectedId];
    if (member.readingBefore)
        return;
    member.readingBefore = before;
    askAct({ { u"type"_s, u"read"_s }, { u"before"_s, before } }, [this, id = m_selectedId](const CommandSink::Answer& answer) {
        m_memberships[id].readingBefore = 0;
        if (!answer)
            m_commands.report(answer.error());
    });
}

void ProjectsModel::followSession(const QString& replaced, const QString& id)
{
    for (auto* page : std::as_const(m_pages))
        page->followSession(replaced, id);
}

void ProjectsModel::refreshMessages()
{
    auto messages = content().value(u"messages"_s).toList();
    if (page()->posting())
        messages.append(page()->post());
    if (messages != m_messages) {
        m_messages = std::move(messages);
        emit messagesChanged();
    }
}

void ProjectsModel::take(const QVariantMap& news)
{
    const auto projectId = news.value(u"projectId"_s).toString();
    if (projectId.isEmpty() || (m_listed && !m_memberships.contains(projectId)))
        return;
    auto& membership = m_memberships[projectId];
    membership.content = with(membership.content, news);
    auto& page = pageOf(projectId);
    page.setFailure({});
    if (page.posting()) {
        const auto pending = idOf(page.post());
        const auto posted = std::ranges::any_of(news.value(u"messages"_s).toList(), [&](const QVariant& value) {
            const auto message = value.toMap();
            return idOf(message) == pending && message.value(u"agent"_s).toString().isEmpty()
                && message.value(u"authorId"_s).toString() == m_account.userId();
        });
        // The message is there, so its answer says nothing more.
        if (posted) {
            page.endPost();
            m_commands.forget(this, [&pending](const QString&, const QJsonObject& fields) { return fields["requestId"_L1] == pending; });
        }
    }
    if (projectId == m_selectedId) {
        emit contentChanged();
        refreshMessages();
    }
}

bool ProjectsModel::onScreen() const
{
    return m_workbench.page() == WorkbenchModel::Projects;
}

void ProjectsModel::followReading()
{
    const auto now = onScreen() && page()->showsLatest() ? m_selectedId : QString {};
    if (std::exchange(m_reading, now) != now)
        emit readingChanged();
}
}
