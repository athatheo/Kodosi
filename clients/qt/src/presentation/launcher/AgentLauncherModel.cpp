#include "presentation/launcher/AgentLauncherModel.hpp"

#include <algorithm>
#include <utility>

#include <QJsonArray>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
QString field(const QVariant& entry, const QString& key)
{
    return entry.toMap().value(key).toString();
}

auto named(const QVariantList& entries, const QString& key, const QString& value)
{
    return std::ranges::find_if(entries, [&](const QVariant& entry) { return field(entry, key) == value; });
}

QVariant nullable(const QString& value)
{
    return value.isEmpty() ? QVariant::fromValue(nullptr) : QVariant(value);
}
}

AgentLauncherModel::AgentLauncherModel(CommandSink& commands, QObject* parent, QString computer)
    : QObject(parent)
    , m_commands(commands)
    , m_computer(std::move(computer))
{
    connect(this, &AgentLauncherModel::agentsChanged, this, &AgentLauncherModel::plansChanged);
    connect(this, &AgentLauncherModel::choiceChanged, this, &AgentLauncherModel::plansChanged);
    m_next.setSingleShot(true);
    connect(&m_next, &QTimer::timeout, this, &AgentLauncherModel::read);
}

AgentLauncherModel* AgentLauncherModel::of(const QString& computer)
{
    if (computer.isEmpty() || computer == m_computer)
        return this;
    auto*& known = m_computers[computer];
    if (!known)
        known = new AgentLauncherModel(m_commands, this, computer);
    return known;
}

QString AgentLauncherModel::ask(QLatin1StringView type, QJsonObject fields, CommandSink::Answered answered)
{
    if (!m_computer.isEmpty())
        fields.insert("computer"_L1, m_computer);
    return m_commands.ask(type, std::move(fields), this, std::move(answered));
}

void AgentLauncherModel::look(const QObject* page, const Look& look)
{
    m_looks.insert(page, look);
    m_seen = {};
    m_next.start(0);
}

void AgentLauncherModel::forget(const QObject* page)
{
    m_looks.remove(page);
}

void AgentLauncherModel::lookAgain()
{
    for (auto* other : std::as_const(m_computers))
        other->lookAgain();
    m_seen = {};
    m_next.start(0);
}

// The first answer comes at once, each later one with something new.
void AgentLauncherModel::read()
{
    m_commands.forget(this, "agents.read"_L1);
    if (m_looks.isEmpty())
        return;
    QJsonArray models;
    QJsonArray plans;
    bool usage = false;
    bool updates = false;
    for (const auto& look : std::as_const(m_looks)) {
        if (!look.models.isEmpty() && !models.contains(look.models))
            models.append(look.models);
        if (!look.plan.isEmpty() && !plans.contains(look.plan))
            plans.append(look.plan);
        usage = usage || look.usage;
        updates = updates || look.updates;
    }
    const QJsonObject wanted { { u"models"_s, models }, { u"plans"_s, plans }, { u"usage"_s, usage }, { u"updates"_s, updates } };
    ask("agents.read"_L1, { { u"look"_s, wanted }, { u"after"_s, m_seen } }, [this](const CommandSink::Answer& answer) {
        if (!answer) {
            m_seen = {};
            m_next.start(2000);
            return;
        }
        adopt(answer->value("agents"_L1).toObject());
        read();
    });
}

void AgentLauncherModel::adopt(const QJsonObject& shown)
{
    if (shown.isEmpty())
        return;
    m_seen = shown["revision"_L1];
    if (m_choosing == 0)
        adoptChoice(shown["choice"_L1].toObject());
    auto agents = shown["agents"_L1].toArray().toVariantList();
    for (auto& value : agents) {
        auto agent = value.toMap();
        // The models that no page shows now do not come along.
        if (agent.value(u"models"_s).isNull())
            agent.insert(u"models"_s, info(field(agent, u"agent"_s)).value(u"models"_s));
        value = agent;
    }
    const bool checking = shown["checksUpdates"_L1].toBool();
    if (agents == m_agents && checking == m_checkingUpdates)
        return;
    m_agents = std::move(agents);
    m_checkingUpdates = checking;
    emit agentsChanged();
}

QVariantMap AgentLauncherModel::info(const QString& agent) const
{
    const auto found = named(m_agents, u"agent"_s, agent);
    return found == m_agents.cend() ? QVariantMap() : found->toMap();
}

void AgentLauncherModel::askModels(const QString& agent)
{
    const auto known = info(agent);
    if (known.isEmpty() || !known.value(u"models"_s).isNull() || known.value(u"modelsPending"_s).toBool())
        return;
    const QJsonObject wanted { { u"models"_s, QJsonArray { agent } }, { u"asked"_s, true } };
    ask("agents.read"_L1, { { u"look"_s, wanted } }, [](const CommandSink::Answer&) {});
}

void AgentLauncherModel::checkUpdates()
{
    ask("agents.read"_L1, { { u"look"_s, QJsonObject { { u"updates"_s, true }, { u"asked"_s, true } } } }, [](const CommandSink::Answer&) {});
}

void AgentLauncherModel::setUp(const QString& agent, const QString& kind)
{
    ask(kind == "install"_L1 ? "agents.install"_L1 : "agents.update"_L1, { { u"agent"_s, agent } }, [this](const CommandSink::Answer& answer) {
        if (!answer)
            m_commands.report(answer.error());
    });
}

QVariantMap AgentLauncherModel::plans() const
{
    QVariantMap plans;
    for (const auto& info : m_agents)
        plans.insert(field(info, u"agent"_s), plan(info.toMap()));
    return plans;
}

// What starts next with an agent, as the person chose it, and what else they can choose. The engine drops what the
// agent does not offer any more.
QVariantMap AgentLauncherModel::plan(const QVariantMap& info) const
{
    const auto agent = field(info, u"agent"_s);
    const auto picks = m_choice.value(u"picks"_s).toList();
    const auto picked = named(picks, u"agent"_s, agent);
    const auto pick = picked == picks.end() ? QVariantMap() : picked->toMap();
    const auto accounts = info.value(u"accounts"_s).toList();
    const auto account = named(accounts, u"name"_s, field(pick, u"account"_s));
    const auto offer = info.value(u"models"_s).toMap();
    const auto models = offer.value(u"models"_s).toList();
    const auto modelId = field(pick, u"model"_s);
    const auto model = named(models, u"id"_s, modelId);
    const auto contexts = model == models.end() ? QVariantList() : model->toMap().value(u"contexts"_s).toList();
    const auto effortId = field(pick, u"effort"_s);
    const auto contextId = field(pick, u"context"_s);
    const auto permissions = pick.value(u"permissions"_s, info.value(u"defaultPermissions"_s));
    const auto output = pick.value(u"output"_s, info.value(u"defaultOutput"_s));
    const auto outputs = info.value(u"outputs"_s).toStringList();
    const bool fast = pick.value(u"fast"_s).toBool();
    const bool chat = info.value(u"chat"_s).toBool() && pick.value(u"chat"_s, true).toBool();
    QVariant start;
    if (info.value(u"installed"_s).toBool()) {
        QVariantMap starting { { u"agent"_s, agent }, { u"account"_s, nullable(field(pick, u"account"_s)) }, { u"model"_s, modelId },
            { u"effort"_s, effortId }, { u"context"_s, contextId }, { u"permissions"_s, permissions }, { u"fast"_s, fast } };
        if (info.value(u"chat"_s).toBool())
            starting.insert(u"chat"_s, chat);
        if (!outputs.isEmpty())
            starting.insert(u"output"_s, output);
        start = starting;
    }
    return { { u"account"_s, account == accounts.end() ? QVariant() : *account }, { u"modelId"_s, modelId },
        { u"model"_s, model == models.end() ? QVariant() : *model }, { u"efforts"_s, efforts(offer, modelId) },
        { u"effortId"_s, effortId }, { u"contexts"_s, contexts }, { u"contextId"_s, contextId },
        { u"permissions"_s, permissions }, { u"output"_s, output },
        { u"outputs"_s, chat && info.value(u"ownChat"_s).toBool() ? QStringList() : outputs }, { u"fast"_s, fast },
        { u"chat"_s, chat }, { u"start"_s, start } };
}

QStringList AgentLauncherModel::efforts(const QVariantMap& offer, const QString& modelId)
{
    const auto models = offer.value(u"models"_s).toList();
    const auto model = named(models, u"id"_s, modelId);
    return (model == models.end() ? offer : model->toMap()).value(u"efforts"_s).toStringList();
}

bool AgentLauncherModel::addingAccount() const
{
    return m_commands.asks(this, "agents.addAccount"_L1);
}

void AgentLauncherModel::addAccount(const QString& agent, const QString& name)
{
    if (addingAccount() || name.trimmed().isEmpty())
        return;
    m_accountError.clear();
    ask("agents.addAccount"_L1, { { u"agent"_s, agent }, { u"name"_s, name.trimmed() } }, [this](const CommandSink::Answer& answer) {
        if (answer)
            emit accountAdded();
        else
            m_accountError = answer.error().message;
        emit accountErrorChanged();
    });
    emit accountErrorChanged();
}

void AgentLauncherModel::chooseAgent(const QString& agent)
{
    m_choice.insert(u"agent"_s, nullable(agent));
    emit choiceChanged();
    change({ { u"type"_s, u"tab"_s }, { u"agent"_s, QJsonValue::fromVariant(nullable(agent)) } });
}

void AgentLauncherModel::choose(const QString& kind, const QString& agent, const QVariant& value)
{
    const auto known = info(agent);
    if (known.isEmpty())
        return;
    const auto shown = plan(known);
    QVariantMap pick { { u"agent"_s, agent }, { u"account"_s, nullable(field(shown.value(u"account"_s), u"name"_s)) },
        { u"model"_s, nullable(field(shown, u"modelId"_s)) }, { u"effort"_s, nullable(field(shown, u"effortId"_s)) },
        { u"context"_s, nullable(field(shown, u"contextId"_s)) }, { u"permissions"_s, shown.value(u"permissions"_s) },
        { u"output"_s, shown.value(u"output"_s) }, { u"fast"_s, shown.value(u"fast"_s) }, { u"chat"_s, shown.value(u"chat"_s) } };
    if (!pick.contains(kind))
        return;
    pick.insert(kind, value.typeId() == QMetaType::Bool ? value : nullable(value.toString()));
    auto picks = m_choice.value(u"picks"_s).toList();
    picks.removeIf([&agent](const QVariant& entry) { return field(entry, u"agent"_s) == agent; });
    picks.append(pick);
    m_choice.insert(u"picks"_s, picks);
    emit choiceChanged();
    pick.insert(u"type"_s, u"pick"_s);
    change(QJsonObject::fromVariantMap(pick));
}

void AgentLauncherModel::change(const QJsonObject& change)
{
    ++m_choosing;
    ask("agents.choose"_L1, { { u"change"_s, change } }, [this](const CommandSink::Answer& answer) {
        if (--m_choosing == 0 && answer)
            adoptChoice(answer->value("choice"_L1).toObject());
    });
}

void AgentLauncherModel::adoptChoice(const QJsonObject& choice)
{
    auto chosen = choice.toVariantMap();
    if (chosen == m_choice)
        return;
    m_choice = std::move(chosen);
    emit choiceChanged();
}

void AgentLauncherModel::loadProjectFolder(const QString& projectId)
{
    ask("folders.project"_L1, { { u"projectId"_s, projectId } }, [this, projectId](const CommandSink::Answer& answer) {
        if (!answer) {
            emit projectFolderReceived(projectId, {});
            return m_commands.report(answer.error());
        }
        emit projectFolderReceived(projectId, answer->value("path"_L1).toString());
    });
}

void AgentLauncherModel::listFolders(const QString& path, bool browse)
{
    if (!browse && (m_openingFolder || !m_listing.isEmpty()))
        return;
    m_commands.forget(this, "folders.list"_L1);
    if (browse) {
        m_openingFolder = true;
        m_folderError.clear();
        emit foldersChanged();
    }
    QJsonObject fields;
    if (!path.isEmpty())
        fields.insert("path"_L1, path);
    ask("folders.list"_L1, fields, [this, path, browse](const CommandSink::Answer& answer) {
        m_openingFolder = false;
        const auto folders = answer ? answer->value("folders"_L1).toObject().toVariantMap() : QVariantMap {};
        if (answer && !browse && m_folderError.isEmpty() && m_places == folders)
            return;
        m_folderError = answer ? QString {} : answer.error().message;
        if (answer && path.isEmpty())
            m_places = folders;
        if (answer && browse)
            m_listing = folders;
        emit foldersChanged();
    });
}

void AgentLauncherModel::closeFolders()
{
    if (std::exchange(m_openingFolder, false))
        m_commands.forget(this, "folders.list"_L1);
    m_listing.clear();
    m_folderError.clear();
    emit foldersChanged();
}

void AgentLauncherModel::reset()
{
    for (auto* other : std::exchange(m_computers, {}))
        other->deleteLater();
    m_places.clear();
    closeFolders();
}
}
