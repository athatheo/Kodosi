#include "presentation/AgentLauncherModel.hpp"

#include <algorithm>
#include <cmath>
#include <limits>
#include <optional>
#include <tuple>
#include <utility>

#include <QDateTime>
#include <QJsonArray>
#include <QJsonDocument>
#include <QPointer>
#include <QTimer>
#include <QUuid>

namespace kodosi {
namespace {
constexpr qint64 RefreshMilliseconds = 8000;

QString field(const QVariant& entry, const char* key)
{
    return entry.toMap().value(QLatin1StringView(key)).toString();
}

QVariantMap usageSources(const QVariantList& agents)
{
    QVariantMap sources;
    for (const auto& value : agents) {
        const auto info = value.toMap();
        if (!info.value(QStringLiteral("installed")).toBool() || !info.value(QStringLiteral("reportsUsage")).toBool())
            continue;
        const auto agent = info.value(QStringLiteral("agent")).toString();
        const auto accounts = info.value(QStringLiteral("accounts")).toList();
        for (const auto& account : accounts)
            sources.insert(agent + u'/' + field(account, "name"), account);
    }
    return sources;
}

QJsonValue nullable(const QString& value)
{
    return value.isEmpty() ? QJsonValue() : QJsonValue(value);
}

struct TimeLeft {
    int days;
    int hours;
    int minutes;
};

std::optional<TimeLeft> timeLeft(const QVariantMap& limit, double now)
{
    constexpr qint64 minute = 60000;
    constexpr qint64 hour = 60 * minute;
    const auto resets = limit.value(QStringLiteral("resetsAtMs"));
    const auto left = resets.isNull() ? 0 : static_cast<qint64>(std::ceil(resets.toDouble() - now));
    if (left <= 0)
        return std::nullopt;
    const auto minutes = static_cast<int>((left + minute - 1) / minute);
    if (minutes >= 24 * 60) {
        const auto hours = static_cast<int>((left + hour - 1) / hour);
        return TimeLeft { hours / 24, hours % 24, 0 };
    }
    return TimeLeft { 0, minutes / 60, minutes % 60 };
}
}

QVariantMap AgentLauncherModel::describedLimit(QVariantMap limit)
{
    const auto scope = limit.value(QStringLiteral("scope")).toString();
    const auto minutes = limit.value(QStringLiteral("minutes"));
    const bool monthly = minutes.isNull();
    const auto duration = minutes.toInt();
    const int count = duration / 60;
    const bool partial = duration % 60 != 0;
    const bool days = count > 24 && count % 24 == 0;
    const auto period = monthly ? tr("month")
        : partial ? tr("%1m").arg(duration)
        : count == 24 ? tr("day")
        : count == 168 ? tr("week")
        : count % 24 == 0 ? tr("%1d").arg(count / 24)
                          : tr("%1h").arg(count);
    const auto window = scope.isEmpty() ? period : (monthly ? scope : scope + QStringLiteral(" · ") + period);
    const auto name = partial ? (scope.isEmpty() ? QString() : scope + QStringLiteral(", ")) + tr("%n minutes", "", duration)
        : scope.isEmpty()
        ? (monthly ? tr("This month")
                : count == 168 ? tr("This week")
                : days         ? tr("Last %n days", "", count / 24)
                               : tr("Last %n hours", "", count))
        : (monthly ? tr("%1, this month").arg(scope)
                : count == 168 ? tr("%1, this week").arg(scope)
                : days         ? tr("%1, last %n days", "", count / 24).arg(scope)
                               : tr("%1, last %n hours", "", count).arg(scope));
    limit.insert(QStringLiteral("id"), QString::number(duration) + u':' + scope);
    limit.insert(QStringLiteral("period"), period);
    limit.insert(QStringLiteral("window"), window);
    limit.insert(QStringLiteral("spoken"), tr("%1: %2% used").arg(name, QString::number(limit.value(QStringLiteral("used")).toInt())));
    return limit;
}

QVariant AgentLauncherModel::nearestLimit(const QVariantList& limits, const QString& model)
{
    static const QStringList levels { QStringLiteral("normal"), QStringLiteral("near"), QStringLiteral("reached") };
    const auto nearness = [](const QVariant& limit) {
        const auto values = limit.toMap();
        return std::pair(levels.indexOf(values.value(QStringLiteral("level")).toString()), values.value(QStringLiteral("used")).toInt());
    };
    const auto now = QDateTime::currentMSecsSinceEpoch();
    QVariant nearest;
    for (const auto& limit : limits) {
        const auto values = limit.toMap();
        const auto reset = values.value(QStringLiteral("resetsAtMs"));
        if (reset.isValid() && !reset.isNull() && reset.toLongLong() <= now)
            continue;
        const auto counted = values.value(QStringLiteral("model")).toString();
        if (!model.isEmpty() && !counted.isEmpty() && counted != model)
            continue;
        if (!nearest.isValid() || nearness(limit) > nearness(nearest))
            nearest = limit;
    }
    return nearest;
}

AgentLauncherModel::AgentLauncherModel(CommandDispatcher& commands, QObject* parent, QString computer)
    : QObject(parent)
    , m_commands(commands)
    , m_computer(std::move(computer))
{
    for (const auto signal : { &AgentLauncherModel::agentsChanged, &AgentLauncherModel::modelsChanged,
             &AgentLauncherModel::choiceChanged })
        connect(this, signal, this, &AgentLauncherModel::plansChanged);
    connect(this, &AgentLauncherModel::agentsChanged, this, &AgentLauncherModel::usageChanged);
    connect(this, &AgentLauncherModel::agentsChanged, this, &AgentLauncherModel::updatesChanged);
    connect(this, &AgentLauncherModel::tasksChanged, this, &AgentLauncherModel::updatesChanged);
}

AgentLauncherModel* AgentLauncherModel::of(const QString& computer)
{
    if (computer.isEmpty() || computer == m_computer)
        return this;
    if (const auto known = m_computers.constFind(computer); known != m_computers.cend())
        return *known;
    auto* made = new AgentLauncherModel(m_commands, this, computer);
    m_computers.insert(computer, made);
    made->refresh(true);
    return made;
}

void AgentLauncherModel::listFolders(const QString& path, bool browse)
{
    QJsonObject values { { QStringLiteral("type"), QStringLiteral("folders.list") } };
    if (!path.isEmpty())
        values.insert(QStringLiteral("path"), path);
    const auto requestId = send(Request::Folders, path, values, browse);
    if (browse)
        m_browsing = requestId;
}

void AgentLauncherModel::closeFolders()
{
    m_browsing.clear();
    m_listing.clear();
    m_folderError.clear();
    emit foldersChanged();
}

QVariantMap AgentLauncherModel::plans() const
{
    QVariantMap plans;
    for (const auto& value : m_agents) {
        const auto info = value.toMap();
        plans.insert(info.value(QStringLiteral("agent")).toString(), plan(info));
    }
    return plans;
}

QVariantMap AgentLauncherModel::plan(const QVariantMap& info) const
{
    const auto agent = info.value(QStringLiteral("agent")).toString();
    const auto id = [](const QVariant& entry) { return field(entry, "id"); };
    const auto picks = m_choice.value(QStringLiteral("picks")).toList();
    const auto picked = std::ranges::find(picks, agent, [](const QVariant& entry) { return field(entry, "agent"); });
    const auto saved = picked == picks.end() ? QVariantMap() : picked->toMap();
    const auto accounts = info.value(QStringLiteral("accounts")).toList();
    const auto chosen = std::ranges::find(accounts, saved.value(QStringLiteral("account")).toString(),
        [](const QVariant& entry) { return field(entry, "name"); });
    const auto account = chosen == accounts.end() ? accounts.value(0) : *chosen;
    const bool listed = m_models.contains(agent);
    const auto offer = m_models.value(agent).toMap();
    auto modelId = saved.value(QStringLiteral("model")).toString();
    const auto models = offer.value(QStringLiteral("models")).toList();
    const auto model = std::ranges::find(models, modelId, id);
    if (listed && model == models.end())
        modelId.clear();
    const auto efforts = AgentLauncherModel::efforts(offer, modelId);
    auto effortId = saved.value(QStringLiteral("effort")).toString();
    if (listed && std::ranges::find(efforts, effortId, id) == efforts.end())
        effortId.clear();
    const auto contexts = model == models.end() ? QVariantList() : model->toMap().value(QStringLiteral("contexts")).toList();
    auto contextId = saved.value(QStringLiteral("context")).toString();
    if (listed && std::ranges::find(contexts, contextId, id) == contexts.end())
        contextId.clear();
    const auto offered = info.value(QStringLiteral("permissions")).toStringList();
    auto permissions = saved.value(QStringLiteral("permissions")).toString();
    if (!offered.contains(permissions))
        permissions = info.value(QStringLiteral("defaultPermissions")).toString();
    const auto outputs = info.value(QStringLiteral("outputs")).toStringList();
    auto output = saved.value(QStringLiteral("output")).toString();
    if (!outputs.contains(output))
        output = info.value(QStringLiteral("defaultOutput")).toString();
    const bool fast = info.value(QStringLiteral("fast")).toBool() && saved.value(QStringLiteral("fast")).toBool();
    const bool chat = info.value(QStringLiteral("chat")).toBool() && saved.value(QStringLiteral("chat")).toBool();
    const bool ownChat = chat && info.value(QStringLiteral("ownChat")).toBool();
    QVariant start;
    if (info.value(QStringLiteral("installed")).toBool() && account.isValid()) {
        QVariantMap starting { { QStringLiteral("agent"), agent }, { QStringLiteral("account"), field(account, "name") },
            { QStringLiteral("model"), modelId }, { QStringLiteral("effort"), effortId }, { QStringLiteral("context"), contextId },
            { QStringLiteral("permissions"), permissions }, { QStringLiteral("fast"), fast } };
        if (info.value(QStringLiteral("chat")).toBool())
            starting.insert(QStringLiteral("chat"), chat);
        if (!outputs.isEmpty())
            starting.insert(QStringLiteral("output"), output);
        start = starting;
    }
    return { { QStringLiteral("account"), account }, { QStringLiteral("modelId"), modelId },
        { QStringLiteral("model"), model == models.end() ? QVariant() : *model },
        { QStringLiteral("efforts"), efforts }, { QStringLiteral("effortId"), effortId },
        { QStringLiteral("contexts"), contexts }, { QStringLiteral("contextId"), contextId },
        { QStringLiteral("permissions"), permissions }, { QStringLiteral("output"), output },
        { QStringLiteral("outputs"), ownChat ? QStringList() : outputs },
        { QStringLiteral("fast"), fast }, { QStringLiteral("chat"), chat },
        { QStringLiteral("asksView"), start.isValid() && info.value(QStringLiteral("chat")).toBool()
                && !m_choice.value(QStringLiteral("viewChosen")).toBool() },
        { QStringLiteral("start"), start } };
}

QVariantList AgentLauncherModel::efforts(const QVariantMap& offer, const QString& modelId)
{
    const auto models = offer.value(QStringLiteral("models")).toList();
    const auto model = std::ranges::find(models, modelId, [](const QVariant& entry) { return field(entry, "id"); });
    const auto allowed = model == models.end() ? QStringList() : model->toMap().value(QStringLiteral("efforts")).toStringList();
    QVariantList efforts;
    for (const auto& entry : offer.value(QStringLiteral("efforts")).toList()) {
        if (model == models.end() || allowed.contains(field(entry, "id")))
            efforts.append(entry);
    }
    return efforts;
}

bool AgentLauncherModel::addingAccount() const
{
    return std::ranges::any_of(m_pending, [](const Pending& pending) { return pending.request == Request::Account; });
}

void AgentLauncherModel::refresh(bool force)
{
    const auto now = QDateTime::currentMSecsSinceEpoch();
    const bool asking = std::ranges::any_of(m_pending, [](const Pending& pending) { return pending.request == Request::Agents; });
    if (asking)
        m_refreshesAgain = m_refreshesAgain || force;
    if (asking || (!force && now - m_refreshedAt < RefreshMilliseconds))
        return;
    send(Request::Agents, {}, { { QStringLiteral("type"), QStringLiteral("provider.agents") } });
}

void AgentLauncherModel::loadModels(const QString& agent, bool ask)
{
    if (agent.isEmpty() || m_models.contains(agent))
        return;
    if (m_loading.contains(agent)) {
        if (ask) {
            for (auto& pending : m_pending) {
                if (pending.request == Request::Models && pending.agent == agent && pending.modelIntent == ModelIntent::Passive) {
                    pending.modelIntent = ModelIntent::AskAfterReply;
                    break;
                }
            }
        }
        return;
    }
    const auto installed = std::ranges::any_of(m_agents, [&](const QVariant& value) {
        const auto info = value.toMap();
        return info.value(QStringLiteral("agent")).toString() == agent && info.value(QStringLiteral("installed")).toBool();
    });
    if (!installed)
        return;
    if (!send(Request::Models, agent,
            { { QStringLiteral("type"), QStringLiteral("provider.agentModels") }, { QStringLiteral("agent"), agent },
                { QStringLiteral("ask"), ask } })
             .isEmpty()) {
        m_loading.append(agent);
        emit modelsChanged();
    }
}

QString AgentLauncherModel::accountTitle(const QString& name, const QString& program) const
{
    if (name == program)
        return tr("Default");
    auto base = name;
    for (const auto separator : { u'-', u'_' }) {
        if (base.size() > program.size() + 1 && base.startsWith(program + separator)) {
            base = base.mid(program.size() + 1);
            break;
        }
    }
    return base.left(1).toUpper() + base.mid(1);
}

bool AgentLauncherModel::usageAvailable() const
{
    return std::ranges::any_of(m_agents, [](const QVariant& value) {
        const auto info = value.toMap();
        return info.value(QStringLiteral("installed")).toBool() && info.value(QStringLiteral("reportsUsage")).toBool()
            && !info.value(QStringLiteral("accounts")).toList().isEmpty();
    });
}

QVariantList AgentLauncherModel::usageSections() const
{
    QVariantList sections;
    for (const auto& value : m_agents) {
        const auto info = value.toMap();
        if (!info.value(QStringLiteral("installed")).toBool() || !info.value(QStringLiteral("reportsUsage")).toBool())
            continue;
        const auto agent = info.value(QStringLiteral("agent")).toString();
        const auto program = info.value(QStringLiteral("program")).toString();
        QVariantList rows;
        QVariantList windows;
        QStringList seen;
        const auto accounts = info.value(QStringLiteral("accounts")).toList();
        const auto readable = std::ranges::any_of(accounts, [this, &agent](const QVariant& entry) {
            const auto account = entry.toMap();
            return !account.value(QStringLiteral("identity")).toString().isEmpty()
                || m_usage.contains(agent + u'/' + account.value(QStringLiteral("name")).toString());
        });
        for (qsizetype place = 0; place < accounts.size(); ++place) {
            const auto account = accounts.at(place).toMap();
            const auto name = account.value(QStringLiteral("name")).toString();
            const auto identity = account.value(QStringLiteral("identity")).toString();
            const auto usage = m_usage.value(agent + u'/' + name);
            if (readable ? (!usage.isValid() && (identity.isEmpty() || m_usageRead)) : place > 0)
                continue;
            for (const auto& limit : usage.toMap().value(QStringLiteral("limits")).toList()) {
                const auto id = limit.toMap().value(QStringLiteral("id")).toString();
                if (!seen.contains(id)) {
                    seen.append(id);
                    windows.append(limit);
                }
            }
            const auto title = accountTitle(name, program);
            const auto folder = account.value(QStringLiteral("folder")).toString();
            rows.append(QVariantMap { { QStringLiteral("name"), name }, { QStringLiteral("title"), title },
                { QStringLiteral("key"), folder.isEmpty() ? account.value(QStringLiteral("command")) : folder },
                { QStringLiteral("identity"), identity }, { QStringLiteral("usage"), usage },
                { QStringLiteral("place"), place } });
        }
        const auto order = [](const QVariant& limit) {
            const auto values = limit.toMap();
            const auto minutes = values.value(QStringLiteral("minutes"));
            return std::tuple(minutes.isNull() ? std::numeric_limits<int>::max() : minutes.toInt(), values.value(QStringLiteral("scope")).toString());
        };
        std::ranges::sort(windows, [&order](const QVariant& left, const QVariant& right) { return order(left) < order(right); });
        if (!rows.isEmpty())
            sections.append(QVariantMap { { QStringLiteral("agent"), agent }, { QStringLiteral("rows"), rows },
                { QStringLiteral("windows"), windows } });
    }
    return sections;
}

QVariant AgentLauncherModel::usageNearest() const
{
    QVariantList limits;
    for (const auto& section : usageSections()) {
        for (const auto& row : section.toMap().value(QStringLiteral("rows")).toList())
            limits.append(row.toMap().value(QStringLiteral("usage")).toMap().value(QStringLiteral("limits")).toList());
    }
    return nearestLimit(limits, {});
}

QVariant AgentLauncherModel::headline(const QVariantMap& usage, const QString& model) const
{
    return nearestLimit(usage.value(QStringLiteral("limits")).toList(), model);
}

QString AgentLauncherModel::resetIn(const QVariantMap& limit, double now) const
{
    const auto left = timeLeft(limit, now);
    if (!left)
        return {};
    if (left->days > 0)
        return left->hours == 0 ? tr("%1d", "time left").arg(left->days) : tr("%1d %2h").arg(left->days).arg(left->hours);
    if (left->hours > 0)
        return left->minutes == 0 ? tr("%1h", "time left").arg(left->hours) : tr("%1h %2m").arg(left->hours).arg(left->minutes);
    return tr("%1m").arg(left->minutes);
}

QString AgentLauncherModel::timeToReset(const QVariantMap& limit, double now) const
{
    const auto left = timeLeft(limit, now);
    if (!left)
        return {};
    QStringList parts;
    if (left->days > 0)
        parts.append(tr("%n days", "", left->days));
    if (left->hours > 0)
        parts.append(tr("%n hours", "", left->hours));
    if (left->minutes > 0)
        parts.append(tr("%n minutes", "", left->minutes));
    return parts.join(u' ');
}

QString AgentLauncherModel::spokenWithReset(const QVariantMap& limit, double now) const
{
    const auto spoken = limit.value(QStringLiteral("spoken")).toString();
    const auto left = timeToReset(limit, now);
    return left.isEmpty() ? spoken : tr("%1, resets in %2").arg(spoken, left);
}

void AgentLauncherModel::refreshUsage()
{
    if (!usageAvailable() || std::ranges::any_of(m_pending, [](const Pending& pending) { return pending.request == Request::Usage; }))
        return;
    send(Request::Usage, {}, { { QStringLiteral("type"), QStringLiteral("provider.usage") } });
    if (!m_usageRead)
        emit loadingUsageChanged();
}

bool AgentLauncherModel::loadingUsage() const
{
    return !m_usageRead && std::ranges::any_of(m_pending, [](const Pending& pending) { return pending.request == Request::Usage; });
}

bool AgentLauncherModel::checkingUpdates() const
{
    return std::ranges::any_of(m_pending, [](const Pending& pending) { return pending.request == Request::Updates; });
}

QVariantList AgentLauncherModel::updatableAgents() const
{
    QVariantList result;
    for (const auto& value : m_agents) {
        const auto info = value.toMap();
        if (!info.value(QStringLiteral("installed")).toBool())
            continue;
        const auto agent = info.value(QStringLiteral("agent")).toString();
        const auto task = m_tasks.value(agent).toMap();
        if (task.value(QStringLiteral("status")).toString() == QStringLiteral("running"))
            continue;
        const auto update = m_updates.value(agent).toMap();
        if (update.value(QStringLiteral("updateAvailable")).toBool() && update.value(QStringLiteral("canUpdate")).toBool())
            result.append(info);
    }
    return result;
}

void AgentLauncherModel::checkUpdates(bool force)
{
    if (checkingUpdates()) {
        m_checksUpdatesAgain = true;
        m_checksUpdatesForce = m_checksUpdatesForce || force;
        return;
    }
    if (!send(Request::Updates, {}, { { QStringLiteral("type"), QStringLiteral("provider.agentUpdates") }, { QStringLiteral("force"), force } },
            force)
             .isEmpty())
        emit updatesChanged();
}

void AgentLauncherModel::installAgent(const QString& agent)
{
    if (agent.isEmpty())
        return;
    m_localTaskErrors.remove(agent);
    rebuildTasks();
    if (send(Request::InstallAgent, agent,
            { { QStringLiteral("type"), QStringLiteral("provider.installAgent") }, { QStringLiteral("agent"), agent } })
            .isEmpty()) {
        m_localTaskErrors.insert(agent,
            QVariantMap { { QStringLiteral("agent"), agent }, { QStringLiteral("kind"), QStringLiteral("install") },
                { QStringLiteral("status"), QStringLiteral("failed") },
                { QStringLiteral("message"), tr("Kodosi could not reach this computer.") } });
        rebuildTasks();
    }
}

void AgentLauncherModel::updateAgent(const QString& agent)
{
    if (agent.isEmpty())
        return;
    m_localTaskErrors.remove(agent);
    rebuildTasks();
    if (send(Request::UpdateAgent, agent,
            { { QStringLiteral("type"), QStringLiteral("provider.updateAgent") }, { QStringLiteral("agent"), agent } })
            .isEmpty()) {
        m_localTaskErrors.insert(agent,
            QVariantMap { { QStringLiteral("agent"), agent }, { QStringLiteral("kind"), QStringLiteral("update") },
                { QStringLiteral("status"), QStringLiteral("failed") },
                { QStringLiteral("message"), tr("Kodosi could not reach this computer.") } });
        rebuildTasks();
    }
}

void AgentLauncherModel::updateAllAgents()
{
    for (const auto& entry : updatableAgents())
        updateAgent(entry.toMap().value(QStringLiteral("agent")).toString());
}

void AgentLauncherModel::watchTasks(bool active)
{
    if (m_watchingTasks == active)
        return;
    m_watchingTasks = active;
    if (active)
        pollTasks(true);
}

void AgentLauncherModel::resumeWatching()
{
    for (auto* other : std::as_const(m_computers))
        other->resumeWatching();
    if (m_watchingTasks) {
        pollTasks(true);
        checkUpdates(false);
    }
}

void AgentLauncherModel::pollTasks(bool initial)
{
    if (!m_watchingTasks)
        return;
    if (std::ranges::any_of(m_pending, [](const Pending& pending) { return pending.request == Request::Tasks; }))
        return;
    QJsonObject values { { QStringLiteral("type"), QStringLiteral("provider.agentTasks") } };
    if (!initial && m_tasksRevision >= 0)
        values.insert(QStringLiteral("after"), m_tasksRevision);
    if (send(Request::Tasks, {}, values).isEmpty())
        scheduleTaskPoll();
}

void AgentLauncherModel::scheduleTaskPoll()
{
    if (!m_watchingTasks)
        return;
    const QPointer<AgentLauncherModel> guard(this);
    QTimer::singleShot(2000, this, [guard] {
        if (guard && guard->m_watchingTasks)
            guard->pollTasks(true);
    });
}

bool AgentLauncherModel::adoptTasks(const QJsonObject& result, qint64 requestedAt)
{
    const auto rev = result.value(QStringLiteral("revision")).toInteger(-1);
    const auto entries = result.value(QStringLiteral("tasks")).toArray();
    // Only a request made at the current revision can discover a restarted
    // host. Drop delayed snapshots from before the latest change or restart.
    if (requestedAt != m_tasksRevision && (rev < m_tasksRevision || requestedAt > m_tasksRevision))
        return false;
    QStringList previouslyRunning;
    for (auto it = m_serverTasks.cbegin(); it != m_serverTasks.cend(); ++it) {
        if (it.value().toMap().value(QStringLiteral("status")).toString() == QStringLiteral("running"))
            previouslyRunning.append(it.key());
    }
    QVariantMap next;
    for (const auto& entry : entries) {
        const auto map = entry.toObject().toVariantMap();
        const auto agent = map.value(QStringLiteral("agent")).toString();
        if (!agent.isEmpty())
            next.insert(agent, map);
    }
    bool finished = false;
    for (const auto& agent : previouslyRunning) {
        if (next.value(agent).toMap().value(QStringLiteral("status")).toString() == QStringLiteral("done")) {
            finished = true;
            break;
        }
    }
    if (rev >= 0)
        m_tasksRevision = rev;
    if (next != m_serverTasks) {
        for (auto it = next.cbegin(); it != next.cend(); ++it) {
            if (m_serverTasks.value(it.key()) != it.value())
                m_localTaskErrors.remove(it.key());
        }
        m_serverTasks = std::move(next);
        rebuildTasks();
    }
    return finished;
}

void AgentLauncherModel::rebuildTasks()
{
    QVariantMap merged = m_serverTasks;
    for (auto it = m_localTaskErrors.cbegin(); it != m_localTaskErrors.cend(); ++it) {
        if (merged.value(it.key()).toMap().value(QStringLiteral("status")).toString() != QStringLiteral("running"))
            merged.insert(it.key(), it.value());
    }
    if (merged != m_tasks) {
        m_tasks = std::move(merged);
        emit tasksChanged();
    }
}

void AgentLauncherModel::addAccount(const QString& agent, const QString& name)
{
    if (addingAccount() || name.trimmed().isEmpty())
        return;
    m_accountError.clear();
    send(Request::Account, agent,
        { { QStringLiteral("type"), QStringLiteral("provider.addAccount") }, { QStringLiteral("agent"), agent },
            { QStringLiteral("name"), name.trimmed() } });
    emit accountErrorChanged();
}

void AgentLauncherModel::chooseAgent(const QString& agent)
{
    m_choice.insert(QStringLiteral("agent"), agent.isEmpty() ? QVariant() : QVariant(agent));
    emit choiceChanged();
    change({ { QStringLiteral("type"), QStringLiteral("tab") }, { QStringLiteral("agent"), nullable(agent) } });
}

void AgentLauncherModel::choose(const QString& kind, const QString& agent, const QVariant& value)
{
    static const QStringList kinds { QStringLiteral("account"), QStringLiteral("model"), QStringLiteral("effort"),
        QStringLiteral("context"), QStringLiteral("permissions"), QStringLiteral("output"), QStringLiteral("fast"),
        QStringLiteral("chat") };
    const auto info = std::ranges::find(m_agents, agent, [](const QVariant& entry) { return field(entry, "agent"); });
    if (info == m_agents.end() || !kinds.contains(kind))
        return;
    const auto shown = plan(info->toMap());
    QJsonObject pick { { QStringLiteral("agent"), agent },
        { QStringLiteral("account"), nullable(field(shown.value(QStringLiteral("account")), "name")) },
        { QStringLiteral("model"), nullable(shown.value(QStringLiteral("modelId")).toString()) },
        { QStringLiteral("effort"), nullable(shown.value(QStringLiteral("effortId")).toString()) },
        { QStringLiteral("context"), nullable(shown.value(QStringLiteral("contextId")).toString()) },
        { QStringLiteral("permissions"), shown.value(QStringLiteral("permissions")).toString() },
        { QStringLiteral("output"), shown.value(QStringLiteral("output")).toString() },
        { QStringLiteral("fast"), shown.value(QStringLiteral("fast")).toBool() },
        { QStringLiteral("chat"), shown.value(QStringLiteral("chat")).toBool() } };
    pick.insert(kind, kind == QStringLiteral("fast") || kind == QStringLiteral("chat") ? QJsonValue(value.toBool())
                                                                                     : nullable(value.toString()));
    auto picks = m_choice.value(QStringLiteral("picks")).toList();
    const auto saved = std::ranges::find(picks, agent, [](const QVariant& entry) { return field(entry, "agent"); });
    const bool savedChat = saved != picks.end() && saved->toMap().value(QStringLiteral("chat")).toBool();
    if (pick.value(QStringLiteral("chat")).toBool() != savedChat)
        m_choice.insert(QStringLiteral("viewChosen"), true);
    if (saved == picks.end())
        picks.append(pick.toVariantMap());
    else
        *saved = pick.toVariantMap();
    m_choice.insert(QStringLiteral("picks"), picks);
    emit choiceChanged();
    pick.insert(QStringLiteral("type"), QStringLiteral("pick"));
    change(pick);
}

QVariantMap AgentLauncherModel::answerView(const QString& agent, bool chat, bool always)
{
    const auto hasChat = [this](const QString& name) {
        return std::ranges::any_of(m_agents, [&name](const QVariant& entry) {
            const auto info = entry.toMap();
            return info.value(QStringLiteral("agent")).toString() == name && info.value(QStringLiteral("chat")).toBool();
        });
    };
    if (always) {
        auto picks = m_choice.value(QStringLiteral("picks")).toList();
        for (auto& value : picks) {
            auto pick = value.toMap();
            if (hasChat(pick.value(QStringLiteral("agent")).toString())) {
                pick.insert(QStringLiteral("chat"), chat);
                value = pick;
            }
        }
        m_choice.insert(QStringLiteral("picks"), picks);
        m_choice.insert(QStringLiteral("viewChosen"), true);
        emit choiceChanged();
        change({ { QStringLiteral("type"), QStringLiteral("view") }, { QStringLiteral("chat"), chat } });
    }
    const auto info = std::ranges::find(m_agents, agent, [](const QVariant& entry) { return field(entry, "agent"); });
    auto start = info == m_agents.end() ? QVariantMap() : plan(info->toMap()).value(QStringLiteral("start")).toMap();
    if (!start.isEmpty() && hasChat(agent))
        start.insert(QStringLiteral("chat"), chat);
    return start;
}

void AgentLauncherModel::apply(const QJsonObject& event)
{
    for (auto* other : std::as_const(m_computers))
        other->apply(event);
    const auto requestId = event.value(QStringLiteral("requestId")).toString();
    const auto found = m_pending.constFind(requestId);
    if (found == m_pending.constEnd())
        return;
    const auto pending = *found;
    m_pending.remove(requestId);
    const auto type = event.value(QStringLiteral("type")).toString();
    const bool failed = type.endsWith(QStringLiteral(".error"));
    const auto result = event.value(QStringLiteral("result")).toObject();
    switch (pending.request) {
    case Request::Folders:
        if (pending.browse && requestId != m_browsing)
            break;
        if (failed) {
            m_folderError = event.value(QStringLiteral("message")).toString();
        } else {
            const auto folders = event.value(QStringLiteral("folders")).toObject().toVariantMap();
            m_folderError.clear();
            if (pending.agent.isEmpty())
                m_places = folders;
            if (pending.browse)
                m_listing = folders;
        }
        emit foldersChanged();
        break;
    case Request::Agents:
        if (!failed) {
            m_refreshedAt = QDateTime::currentMSecsSinceEpoch();
            adopt(result.value(QStringLiteral("choice")).toObject(), pending.asOf);
            auto agents = result.value(QStringLiteral("agents")).toArray().toVariantList();
            if (agents != m_agents) {
                // An alias such as "default" can now point at another sign-in.
                const auto before = usageSources(m_agents);
                const auto after = usageSources(agents);
                const bool sourcesChanged = before != after;
                const bool wasLoading = loadingUsage();
                if (sourcesChanged) {
                    m_pending.removeIf([](auto entry) { return entry->request == Request::Usage; });
                    m_usage.removeIf([&](const auto& entry) {
                        return !after.contains(entry.key()) || after.value(entry.key()) != before.value(entry.key());
                    });
                    m_usageRead = false;
                }
                m_agents = std::move(agents);
                QStringList installed;
                for (const auto& value : std::as_const(m_agents)) {
                    const auto info = value.toMap();
                    if (info.value(QStringLiteral("installed")).toBool())
                        installed.append(info.value(QStringLiteral("agent")).toString());
                }
                for (const auto& agent : m_models.keys()) {
                    if (!installed.contains(agent))
                        m_models.remove(agent);
                }
                emit agentsChanged();
                emit modelsChanged();
                if (sourcesChanged) {
                    emit usageSourcesChanged();
                    if (wasLoading && !loadingUsage())
                        emit loadingUsageChanged();
                }
            }
        }
        if (std::exchange(m_refreshesAgain, false))
            refresh(true);
        break;
    case Request::Models:
        m_loading.removeAll(pending.agent);
        if (!failed) {
            if (result.value(QStringLiteral("listed")).toBool())
                m_models.insert(pending.agent,
                    QVariantMap { { QStringLiteral("models"), result.value(QStringLiteral("models")).toArray().toVariantList() },
                        { QStringLiteral("efforts"), result.value(QStringLiteral("efforts")).toArray().toVariantList() } });
            adopt(result.value(QStringLiteral("choice")).toObject(), pending.asOf);
        }
        if (pending.modelIntent == ModelIntent::AskAfterReply && !m_models.contains(pending.agent))
            loadModels(pending.agent, true);
        emit modelsChanged();
        break;
    case Request::Account:
        if (failed) {
            m_accountError = event.value(QStringLiteral("message")).toString();
        } else {
            for (auto& value : m_agents) {
                auto info = value.toMap();
                if (info.value(QStringLiteral("agent")).toString() != pending.agent)
                    continue;
                info.insert(QStringLiteral("accounts"),
                    info.value(QStringLiteral("accounts")).toList() << result.toVariantMap());
                value = info;
                emit agentsChanged();
            }
            const auto name = result.value(QStringLiteral("name")).toString();
            choose(QStringLiteral("account"), pending.agent, name);
            emit accountAdded(pending.agent, name);
            refresh(true);
        }
        emit accountErrorChanged();
        break;
    case Request::Choose:
        if (!failed)
            adopt(result, pending.asOf);
        break;
    case Request::Usage:
        if (!failed) {
            QVariantMap usage;
            for (const auto& value : result.value(QStringLiteral("accounts")).toArray()) {
                auto account = value.toObject().toVariantMap();
                QVariantList limits;
                for (const auto& limit : account.value(QStringLiteral("limits")).toList())
                    limits.append(describedLimit(limit.toMap()));
                account.insert(QStringLiteral("limits"), limits);
                usage.insert(account.value(QStringLiteral("agent")).toString() + u'/' + account.value(QStringLiteral("account")).toString(), account);
            }
            const bool loading = !m_usageRead;
            if (usage != m_usage || !m_usageRead) {
                m_usage = std::move(usage);
                m_usageRead = true;
                emit usageChanged();
            }
            if (loading)
                emit loadingUsageChanged();
        } else if (!m_usageRead) {
            emit loadingUsageChanged();
        }
        break;
    case Request::Updates:
        if (!failed) {
            QVariantMap updates;
            for (const auto& entry : result.value(QStringLiteral("agents")).toArray()) {
                const auto map = entry.toObject().toVariantMap();
                const auto agent = map.value(QStringLiteral("agent")).toString();
                if (!agent.isEmpty())
                    updates.insert(agent, map);
            }
            m_updates = std::move(updates);
            m_updatesChecked = true;
            if (pending.browse)
                refresh(true);
        }
        emit updatesChanged();
        if (std::exchange(m_checksUpdatesAgain, false)) {
            const bool againForce = std::exchange(m_checksUpdatesForce, false);
            checkUpdates(againForce);
        }
        break;
    case Request::InstallAgent:
    case Request::UpdateAgent:
        if (failed) {
            const auto kind = pending.request == Request::InstallAgent ? QStringLiteral("install") : QStringLiteral("update");
            m_localTaskErrors.insert(pending.agent,
                QVariantMap { { QStringLiteral("agent"), pending.agent }, { QStringLiteral("kind"), kind },
                    { QStringLiteral("status"), QStringLiteral("failed") },
                    { QStringLiteral("message"), event.value(QStringLiteral("message")).toString() } });
            rebuildTasks();
        } else if (adoptTasks(result, pending.taskRevision)) {
            refresh(true);
            checkUpdates(true);
        }
        break;
    case Request::Tasks:
        if (!failed) {
            if (adoptTasks(result, pending.taskRevision)) {
                refresh(true);
                checkUpdates(true);
            }
            if (m_watchingTasks)
                pollTasks(false);
        } else if (m_watchingTasks) {
            scheduleTaskPoll();
        }
        break;
    }
}

void AgentLauncherModel::abandonPending(const QString& message)
{
    for (auto* other : std::as_const(m_computers))
        other->abandonPending(message);
    for (const auto& [id, pending] : QHash(m_pending).asKeyValueRange())
        apply(lostAnswer(pending.operation, id, message));
}

void AgentLauncherModel::reset()
{
    for (auto* other : std::as_const(m_computers)) {
        other->reset();
        other->deleteLater();
    }
    m_computers.clear();
    const bool adding = addingAccount();
    const bool loading = loadingUsage();
    const bool hadUpdates = checkingUpdates() || m_updatesChecked || !m_updates.isEmpty();
    const bool hadTasks = !m_tasks.isEmpty() || !m_serverTasks.isEmpty() || !m_localTaskErrors.isEmpty();
    m_pending.clear();
    m_loading.clear();
    m_refreshesAgain = false;
    m_checksUpdatesAgain = false;
    m_checksUpdatesForce = false;
    m_updates.clear();
    m_updatesChecked = false;
    m_serverTasks.clear();
    m_localTaskErrors.clear();
    m_tasks.clear();
    m_tasksRevision = -1;
    emit modelsChanged();
    if (adding)
        emit accountErrorChanged();
    if (loading)
        emit loadingUsageChanged();
    if (hadUpdates)
        emit updatesChanged();
    if (hadTasks)
        emit tasksChanged();
}

QString AgentLauncherModel::send(Request request, const QString& agent, QJsonObject values, bool browse)
{
    const auto requestId = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    values.insert(QStringLiteral("requestId"), requestId);
    if (!m_computer.isEmpty())
        values.insert(QStringLiteral("computer"), m_computer);
    if (!m_commands.send(QJsonDocument(values).toJson(QJsonDocument::Compact))) {
        if (request == Request::Account) {
            m_accountError = tr("Kodosi could not ask for a new account.");
            emit accountErrorChanged();
        }
        return {};
    }
    const auto modelIntent = values.value(QStringLiteral("ask")).toBool() ? ModelIntent::Explicit : ModelIntent::Passive;
    m_pending.insert(requestId, { request, values.value(QStringLiteral("type")).toString(), agent, m_changes, m_tasksRevision, browse, modelIntent });
    return requestId;
}

void AgentLauncherModel::change(const QJsonObject& change)
{
    ++m_changes;
    send(Request::Choose, {}, { { QStringLiteral("type"), QStringLiteral("provider.choose") }, { QStringLiteral("change"), change } });
}

void AgentLauncherModel::adopt(const QJsonObject& choice, int asOf)
{
    auto chosen = choice.toVariantMap();
    if (asOf != m_changes || chosen == m_choice)
        return;
    m_choice = std::move(chosen);
    emit choiceChanged();
}
}
