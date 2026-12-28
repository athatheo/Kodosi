#include "presentation/sessions/SessionActionsModel.hpp"
#include "presentation/account/AccountModel.hpp"
#include "presentation/settings/DesktopSettings.hpp"
#include "presentation/account/DevicesModel.hpp"
#include "presentation/sessions/SessionCatalogModel.hpp"
#include "presentation/sessions/SessionOpener.hpp"
#include "presentation/sessions/StageModel.hpp"

#include <QFileInfo>
#include <QJsonArray>

#include <algorithm>

using namespace Qt::StringLiterals;

namespace kodosi {
SessionActionsModel::SessionActionsModel(CommandSink& commands, SessionCatalogModel& sessions, StageModel& stage,
    DesktopSettings& settings, AccountModel& account, DevicesModel& devices, SessionOpener& opener)
    : m_commands(commands)
    , m_sessions(sessions)
    , m_stage(stage)
    , m_settings(settings)
    , m_account(account)
    , m_devices(devices)
    , m_opener(opener)
    , m_draft(commands)
{
}

bool SessionActionsModel::starting() const
{
    return m_commands.asks(this, "session.create"_L1);
}

bool SessionActionsModel::sharing() const
{
    return m_commands.asks(this, "session.share"_L1) || m_commands.asks(this, "session.attachProject"_L1);
}

QString SessionActionsModel::ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered)
{
    const auto id = m_commands.ask(type, std::move(fields), this, [this, answered = std::move(answered)](const CommandSink::Answer& answer) {
        emit workChanged();
        if (answered)
            answered(answer);
        else if (!answer)
            m_commands.report(answer.error());
    });
    emit asked();
    emit workChanged();
    return id;
}

QString SessionActionsModel::start(QJsonObject fields, CommandSink::Answered answered, bool reports)
{
    for (const auto& key : fields.keys()) {
        if (fields[key].isString() && fields[key].toString().isEmpty())
            fields.remove(key);
    }
    const auto projectId = fields.value("projectId"_L1).toString();
    const auto directory = fields.value("workingDir"_L1).toString();
    const bool here = !fields.contains("computer"_L1);
    const bool branches = fields.contains("branch"_L1);
    if (branches && !m_settings.branchFolder().isEmpty())
        fields.insert("worktrees"_L1, m_settings.branchFolder());
    if (m_startSize && projectId.isEmpty() && here) {
        if (const auto size = m_startSize(); !size.isEmpty())
            fields.insert("size"_L1, size);
    }
    const auto request = ask("session.create"_L1, std::move(fields),
        [this, projectId, askedFrom = m_opener.place(), answered = std::move(answered), reports](const CommandSink::Answer& answer) {
            if (answered)
                answered(answer);
            if (answer) {
                if (const auto id = answer->value("sessionId"_L1).toString(); !id.isEmpty())
                    m_opener.showWhenListed(id, askedFrom, projectId);
            } else if (reports) {
                m_commands.report(answer.error());
            }
        });
    if (!request.isEmpty() && here && !branches)
        m_settings.setWorkingDirectory(directory);
    return request;
}

bool SessionActionsModel::create(const QString& directory, const QString& command, const QString& computer, const QString& name)
{
    return !start({ { u"name"_s, name.trimmed() }, { u"workingDir"_s, directory }, { u"command"_s, command.trimmed() },
                      { u"computer"_s, computer } }).isEmpty();
}

QString SessionActionsModel::launch(const QString& computer, const QString& directory, const QString& projectId,
    const QVariantMap& agent, const QString& install)
{
    const auto chosen = m_draft.computer();
    const bool reachable = computer.isEmpty() || std::ranges::any_of(m_devices.computers(), [&](const QVariant& entry) {
        return entry.toMap().value(u"deviceId"_s).toString() == computer;
    });
    if (starting() || !reachable || (chosen.isValid() && chosen.toString() != computer))
        return {};
    using Input = LaunchDraft::Input;
    const auto input = !install.isEmpty() ? Input::Install : agent.isEmpty() ? Input::Command : Input::Prompt;
    const auto kept = m_draft.keptFolder(computer, projectId);
    const auto folder = m_draft.folders().value(computer, kept.isEmpty() ? directory : kept).toString();
    m_draft.keepFolder(computer, projectId, folder);
    QJsonObject fields { { u"computer"_s, computer }, { u"workingDir"_s, folder }, { u"projectId"_s, projectId } };
    if (input == Input::Prompt) {
        fields.insert("prompt"_L1, m_draft.prompt().trimmed());
        fields.insert("agent"_L1, QJsonObject::fromVariantMap(agent));
    } else {
        fields.insert("command"_L1, input == Input::Install ? install : m_draft.command().trimmed());
    }
    return start(std::move(fields), [this, input, sent = m_draft.words()](const CommandSink::Answer& answer) {
        if (answer && m_draft.finish(sent, input))
            emit launched(answer->value("requestId"_L1).toString());
    });
}

bool SessionActionsModel::createInFolder(const QString& id)
{
    const auto text = [folder = m_sessions.folder(id)](const QString& field) { return folder.value(field).toString(); };
    const auto directory = text(u"directory"_s);
    return !directory.isEmpty()
        && !start({ { u"workingDir"_s, directory }, { u"computer"_s, text(u"device"_s) }, { u"like"_s, text(u"like"_s) } }).isEmpty();
}

bool SessionActionsModel::createSameAgent()
{
    const auto* selected = m_sessions.session(m_stage.selected());
    return openQuick(selected && selected->local() && !selected->program.isEmpty() ? selected->id : QString {});
}

// What the person types before the session is there goes to it, or nowhere.
bool SessionActionsModel::openQuick(const QString& like)
{
    const auto started = CommandSink::newId();
    if (m_startsQuick || !m_stage.roomFor(started))
        return false;
    const auto* selected = m_sessions.session(m_stage.selected());
    const auto folder = selected && selected->local() ? selected->workingDirectory : QString();
    m_opener.holdKeys(started);
    m_startsQuick = !start({ { u"like"_s, like },
                               { u"workingDir"_s, QFileInfo(folder).isDir() ? folder : m_settings.workingDirectory() } },
        [this, started](const CommandSink::Answer& answer) {
            m_startsQuick = false;
            m_opener.moveKeys(started, answer ? answer->value("sessionId"_L1).toString() : QString {});
        }).isEmpty();
    if (!m_startsQuick)
        m_opener.moveKeys(started, {});
    return m_startsQuick;
}

bool SessionActionsModel::createOnBranch(const QString& directory, const QString& branch)
{
    const auto name = branch.trimmed();
    return !directory.isEmpty() && !name.isEmpty()
        && !start({ { u"name"_s, name }, { u"workingDir"_s, directory }, { u"branch"_s, name } }).isEmpty();
}

void SessionActionsModel::suggestBranch()
{
    ask("session.suggestBranch"_L1, {}, [this](const CommandSink::Answer& answer) {
        if (answer)
            emit branchSuggested(answer->value("branch"_L1).toString());
    });
}

void SessionActionsModel::resume(const QString& provider, const QVariantMap& conversation)
{
    const auto text = [&conversation](const QString& field) { return conversation.value(field).toString(); };
    const auto name = conversation.value(u"titleNames"_s).toBool() ? text(u"title"_s).trimmed() : QString {};
    const QJsonObject saved { { u"provider"_s, provider }, { u"nativeConversationId"_s, text(u"nativeConversationId"_s) } };
    start(
        { { u"name"_s, name }, { u"workingDir"_s, text(u"workingDirectory"_s) }, { u"resume"_s, saved } },
        [this](const CommandSink::Answer& answer) { emit resumed(answer ? QString {} : answer.error().message); }, false);
}

bool SessionActionsModel::act(QLatin1StringView type, const QString& id, QJsonObject fields, CommandSink::Answered answered)
{
    const auto* session = m_sessions.session(id);
    if (!session || session->blocked()) {
        m_commands.report(tr("You cannot do this in the selected session."));
        return false;
    }
    fields.insert("sessionId"_L1, id);
    fields.insert("expectedRuntimeIncarnationId"_L1, session->incarnationId);
    return !ask(type, std::move(fields), std::move(answered)).isEmpty();
}

bool SessionActionsModel::owns(const QString& id)
{
    if (const auto* session = m_sessions.session(id); session && session->isOwner)
        return true;
    m_commands.report(tr("You cannot do this in the selected session."));
    return false;
}

bool SessionActionsModel::close(const QString& id)
{
    const bool closing = act("session.close"_L1, id, {}, [this, id](const CommandSink::Answer& answer) {
        if (answer)
            return;
        m_stage.cancelClosing(id);
        m_commands.report(answer.error());
    });
    if (closing)
        m_stage.noteClosing(id);
    return closing;
}

bool SessionActionsModel::rename(const QString& id, const QString& name)
{
    const auto* session = m_sessions.session(id);
    if (name.trimmed().isEmpty() || (session && session->name == name.trimmed()))
        return false;
    return act("session.rename"_L1, id, { { u"name"_s, name.trimmed() } });
}

bool SessionActionsModel::changeAgent(const QString& id, const QVariantMap& change)
{
    return !change.isEmpty() && act("session.agent"_L1, id, { { u"change"_s, QJsonObject::fromVariantMap(change) } });
}

bool SessionActionsModel::input(const QString& id, const QString& text)
{
    return !text.isEmpty() && act("session.input"_L1, id, { { u"text"_s, text } });
}

bool SessionActionsModel::paste(const QString& id, const QJsonObject& content)
{
    return act("session.paste"_L1, id, content, [this, id](const CommandSink::Answer& answer) {
        if (!answer)
            emit m_sessions.sendFailed(id, answer.error().message);
    });
}

bool SessionActionsModel::pastePicture(const QString& id, const QString& path)
{
    return !path.isEmpty() && paste(id, { { u"pictures"_s, QJsonArray { path } } });
}

bool SessionActionsModel::pasteFiles(const QString& id, const QStringList& paths)
{
    return !paths.isEmpty() && paste(id, { { u"files"_s, QJsonArray::fromStringList(paths) } });
}

// What the person types from now on waits for the view that comes.
void SessionActionsModel::pickFace(const QString& id, const QString& face)
{
    m_opener.holdKeys(id);
    m_commands.perform("session.face"_L1, { { u"sessionId"_s, id }, { u"face"_s, face } });
}

void SessionActionsModel::markUnread(const QString& id, bool unread)
{
    m_commands.perform("session.unread"_L1, { { u"sessionId"_s, id }, { u"unread"_s, unread } });
}

bool SessionActionsModel::share(const QString& id, const QStringList& users, const QStringList& expectedUsers)
{
    if (!m_account.signedIn()) {
        m_commands.report(tr("Sign in before you share a session."));
        return false;
    }
    return owns(id)
        && act("session.share"_L1, id,
            { { u"userIds"_s, QJsonArray::fromStringList(users) }, { u"expectedUserIds"_s, QJsonArray::fromStringList(expectedUsers) } });
}

bool SessionActionsModel::attach(const QString& id, const QString& projectId, CommandSink::Answered answered)
{
    if (!owns(id))
        return false;
    const auto nullable = [](const QString& project) { return project.isEmpty() ? QJsonValue() : QJsonValue(project); };
    const auto* session = m_sessions.session(id);
    return act("session.attachProject"_L1, id,
        { { u"projectId"_s, nullable(projectId) }, { u"expectedProjectId"_s, nullable(session->projectId) },
            { u"expectedUserIds"_s, QJsonArray::fromStringList(session->sharedWith) } },
        std::move(answered));
}

bool SessionActionsModel::attachProject(const QString& id, const QString& projectId)
{
    return attach(id, projectId);
}

bool SessionActionsModel::dropOnProject(const QString& id, const QString& projectId)
{
    const auto* session = m_sessions.session(id);
    if (projectId.isEmpty() || !session || !session->isOwner || session->projectId == projectId)
        return false;
    return attach(id, projectId, [this, id, projectId](const CommandSink::Answer& answer) {
        if (answer)
            m_opener.activateInProject(id, projectId);
        else
            m_commands.report(answer.error());
    });
}

void SessionActionsModel::reset()
{
    m_draft.clear();
}
}
