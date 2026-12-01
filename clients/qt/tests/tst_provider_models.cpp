#include "SessionFixture.hpp"
#include "presentation/AgentLauncherModel.hpp"
#include <QJsonDocument>
#include <QSignalSpy>
#include <QtTest/QTest>
#include <algorithm>

class ProviderCommands final : public kodosi::CommandDispatcher {
public:
    QList<QJsonObject> values;
    Result send(QByteArrayView bytes) override
    {
        values.append(QJsonDocument::fromJson(bytes.toByteArray()).object());
        return {};
    }
    QJsonObject reply(QJsonObject result) const
    {
        const auto command = values.last();
        return { { QStringLiteral("type"), QStringLiteral("provider.result") },
            { QStringLiteral("requestId"), command.value(QStringLiteral("requestId")) },
            { QStringLiteral("operation"), command.value(QStringLiteral("type")) },
            { QStringLiteral("result"), result } };
    }
};

class ProviderModelsTest final : public QObject {
    Q_OBJECT
private slots:
    void aPlanStartsTheShownAccountWithTheModelAndEffortTheAgentOffers()
    {
        ProviderCommands commands;
        kodosi::AgentLauncherModel launcher(commands);
        const QJsonObject claude { { QStringLiteral("agent"), QStringLiteral("claude") },
            { QStringLiteral("program"), QStringLiteral("claude") }, { QStringLiteral("installed"), true },
            { QStringLiteral("accounts"),
                QJsonArray { QJsonObject { { QStringLiteral("name"), QStringLiteral("default") },
                                 { QStringLiteral("command"), QStringLiteral("claude") },
                                 { QStringLiteral("identity"), QStringLiteral("ada@example.com") } },
                    QJsonObject { { QStringLiteral("name"), QStringLiteral("work") },
                        { QStringLiteral("command"), QStringLiteral("env CLAUDE_CONFIG_DIR=/home/ada/.claude-work claude") } } } },
            { QStringLiteral("install"), QStringLiteral("curl -fsSL https://claude.ai/install.sh | bash") },
            { QStringLiteral("addsAccounts"), true },
            { QStringLiteral("permissions"), QJsonArray { QStringLiteral("ask"), QStringLiteral("auto"), QStringLiteral("unrestricted") } },
            { QStringLiteral("outputs"), QJsonArray { QStringLiteral("quiet"), QStringLiteral("standard"), QStringLiteral("detailed") } },
            { QStringLiteral("defaultPermissions"), QStringLiteral("unrestricted") }, { QStringLiteral("defaultOutput"), QStringLiteral("quiet") },
            { QStringLiteral("fast"), true } };
        const QJsonObject codex { { QStringLiteral("agent"), QStringLiteral("codex") },
            { QStringLiteral("program"), QStringLiteral("codex") }, { QStringLiteral("installed"), false },
            { QStringLiteral("accounts"), QJsonArray {} }, { QStringLiteral("install"), QStringLiteral("npm install -g @openai/codex") },
            { QStringLiteral("addsAccounts"), true }, { QStringLiteral("defaultPermissions"), QStringLiteral("unrestricted") },
            { QStringLiteral("defaultOutput"), QStringLiteral("quiet") } };
        const QJsonObject choice { { QStringLiteral("agent"), QStringLiteral("claude") },
            { QStringLiteral("picks"),
                QJsonArray { QJsonObject { { QStringLiteral("agent"), QStringLiteral("claude") },
                    { QStringLiteral("account"), QStringLiteral("work") }, { QStringLiteral("model"), QStringLiteral("opus") },
                    { QStringLiteral("effort"), QStringLiteral("max") } } } } };
        launcher.refresh(true);
        launcher.apply(commands.reply({ { QStringLiteral("agents"), QJsonArray { claude, codex } }, { QStringLiteral("choice"), choice } }));
        const auto plan = [&](const QString& agent) { return launcher.plans().value(agent).toMap(); };
        const auto start = [&](const QString& agent) { return plan(agent).value(QStringLiteral("start")).toMap(); };
        const auto starts = [](const QString& account, const QString& model, const QString& effort) {
            return QVariantMap { { QStringLiteral("agent"), QStringLiteral("claude") }, { QStringLiteral("account"), account },
                { QStringLiteral("model"), model }, { QStringLiteral("effort"), effort }, { QStringLiteral("context"), QString() },
                { QStringLiteral("permissions"), QStringLiteral("unrestricted") }, { QStringLiteral("output"), QStringLiteral("quiet") },
                { QStringLiteral("fast"), false } };
        };
        QCOMPARE(start(QStringLiteral("claude")), starts(QStringLiteral("work"), QStringLiteral("opus"), QStringLiteral("max")));
        QVERIFY(start(QStringLiteral("codex")).isEmpty());

        launcher.loadModels(QStringLiteral("claude"));
        launcher.apply(commands.reply({ { QStringLiteral("models"),
                                            QJsonArray { QJsonObject { { QStringLiteral("id"), QStringLiteral("opus") },
                                                { QStringLiteral("label"), QStringLiteral("Opus") },
                                                { QStringLiteral("efforts"), QJsonArray { QStringLiteral("low"), QStringLiteral("high") } } } } },
            { QStringLiteral("efforts"),
                QJsonArray { QJsonObject { { QStringLiteral("id"), QStringLiteral("low") } }, QJsonObject { { QStringLiteral("id"), QStringLiteral("high") } },
                    QJsonObject { { QStringLiteral("id"), QStringLiteral("max") } } } },
            { QStringLiteral("choice"), choice } }));
        QCOMPARE(start(QStringLiteral("claude")), starts(QStringLiteral("work"), QStringLiteral("opus"), QString()));
        QCOMPARE(plan(QStringLiteral("claude")).value(QStringLiteral("model")).toMap().value(QStringLiteral("label")).toString(), QStringLiteral("Opus"));
        QCOMPARE(plan(QStringLiteral("claude")).value(QStringLiteral("efforts")).toList().size(), 2);

        QSignalSpy plans(&launcher, &kodosi::AgentLauncherModel::plansChanged);
        launcher.choose(QStringLiteral("effort"), QStringLiteral("claude"), QStringLiteral("high"));
        launcher.choose(QStringLiteral("account"), QStringLiteral("claude"), QStringLiteral("default"));
        QCOMPARE(plans.size(), 2);
        QCOMPARE(start(QStringLiteral("claude")), starts(QStringLiteral("default"), QStringLiteral("opus"), QStringLiteral("high")));
        QCOMPARE(commands.values.last().value(QStringLiteral("change")).toObject(),
            QJsonObject({ { QStringLiteral("type"), QStringLiteral("pick") }, { QStringLiteral("agent"), QStringLiteral("claude") },
                { QStringLiteral("account"), QStringLiteral("default") }, { QStringLiteral("model"), QStringLiteral("opus") },
                { QStringLiteral("effort"), QStringLiteral("high") }, { QStringLiteral("context"), QJsonValue() },
                { QStringLiteral("permissions"), QStringLiteral("unrestricted") },
                { QStringLiteral("output"), QStringLiteral("quiet") }, { QStringLiteral("fast"), false },
                { QStringLiteral("chat"), false } }));

        launcher.choose(QStringLiteral("permissions"), QStringLiteral("claude"), QStringLiteral("ask"));
        launcher.choose(QStringLiteral("output"), QStringLiteral("claude"), QStringLiteral("standard"));
        QCOMPARE(start(QStringLiteral("claude")).value(QStringLiteral("permissions")).toString(), QStringLiteral("ask"));
        QCOMPARE(start(QStringLiteral("claude")).value(QStringLiteral("output")).toString(), QStringLiteral("standard"));
        const auto change = commands.values.last().value(QStringLiteral("change")).toObject();
        QCOMPARE(change.value(QStringLiteral("permissions")).toString(), QStringLiteral("ask"));
        QCOMPARE(change.value(QStringLiteral("output")).toString(), QStringLiteral("standard"));

        launcher.choose(QStringLiteral("fast"), QStringLiteral("claude"), true);
        QVERIFY(start(QStringLiteral("claude")).value(QStringLiteral("fast")).toBool());
        QVERIFY(commands.values.last().value(QStringLiteral("change")).toObject().value(QStringLiteral("fast")).toBool());
    }

    void aStartOpensTheContextWindowThatItsModelLists()
    {
        ProviderCommands commands;
        kodosi::AgentLauncherModel launcher(commands);
        const QJsonObject copilot { { QStringLiteral("agent"), QStringLiteral("copilot") },
            { QStringLiteral("program"), QStringLiteral("copilot") }, { QStringLiteral("installed"), true },
            { QStringLiteral("accounts"),
                QJsonArray { QJsonObject { { QStringLiteral("name"), QStringLiteral("default") },
                    { QStringLiteral("command"), QStringLiteral("copilot") } } } } };
        const QJsonObject choice { { QStringLiteral("agent"), QStringLiteral("copilot") }, { QStringLiteral("viewChosen"), true },
            { QStringLiteral("picks"),
                QJsonArray { QJsonObject { { QStringLiteral("agent"), QStringLiteral("copilot") },
                    { QStringLiteral("model"), QStringLiteral("claude-opus-5.5") },
                    { QStringLiteral("context"), QStringLiteral("long_context") } } } } };
        const auto window = [](const QString& id, const QString& label, bool costsMore) {
            return QJsonObject { { QStringLiteral("id"), id }, { QStringLiteral("label"), label },
                { QStringLiteral("costsMore"), costsMore } };
        };
        launcher.refresh(true);
        launcher.apply(commands.reply({ { QStringLiteral("agents"), QJsonArray { copilot } }, { QStringLiteral("choice"), choice } }));
        launcher.loadModels(QStringLiteral("copilot"));
        launcher.apply(commands.reply({ { QStringLiteral("models"),
                                            QJsonArray { QJsonObject { { QStringLiteral("id"), QStringLiteral("claude-opus-5.5") },
                                                             { QStringLiteral("label"), QStringLiteral("Claude Opus 5.5") },
                                                             { QStringLiteral("efforts"), QJsonArray {} },
                                                             { QStringLiteral("contexts"),
                                                                 QJsonArray { window(QStringLiteral("default"), QStringLiteral("200K"), false),
                                                                     window(QStringLiteral("long_context"), QStringLiteral("1M"), true) } } },
                                                QJsonObject { { QStringLiteral("id"), QStringLiteral("gpt-6-sol") },
                                                    { QStringLiteral("label"), QStringLiteral("GPT-6 Sol") },
                                                    { QStringLiteral("efforts"), QJsonArray {} }, { QStringLiteral("contexts"), QJsonArray {} } } } },
            { QStringLiteral("efforts"), QJsonArray {} }, { QStringLiteral("choice"), choice } }));
        const auto plan = [&] { return launcher.plans().value(QStringLiteral("copilot")).toMap(); };
        const auto started = [&] {
            return QJsonObject::fromVariantMap(plan().value(QStringLiteral("start")).toMap()).value(QStringLiteral("context"));
        };
        const auto chosen = [&] { return commands.values.last().value(QStringLiteral("change")).toObject().value(QStringLiteral("context")); };
        QCOMPARE(plan().value(QStringLiteral("contexts")).toList().size(), 2);
        QCOMPARE(started(), QJsonValue(QStringLiteral("long_context")));

        launcher.choose(QStringLiteral("context"), QStringLiteral("copilot"), QString());
        QCOMPARE(started(), QJsonValue(QStringLiteral("")));
        QCOMPARE(chosen(), QJsonValue());

        launcher.choose(QStringLiteral("context"), QStringLiteral("copilot"), QStringLiteral("default"));
        QCOMPARE(started(), QJsonValue(QStringLiteral("default")));
        QCOMPARE(chosen(), QJsonValue(QStringLiteral("default")));

        launcher.choose(QStringLiteral("model"), QStringLiteral("copilot"), QStringLiteral("gpt-6-sol"));
        QVERIFY(plan().value(QStringLiteral("contexts")).toList().isEmpty());
        QCOMPARE(started(), QJsonValue(QStringLiteral("")));
    }

    void aModelThatListsNoEffortsTakesNoneWhileNoModelTakesEveryEffort()
    {
        ProviderCommands commands;
        kodosi::AgentLauncherModel launcher(commands);
        const QJsonObject copilot { { QStringLiteral("agent"), QStringLiteral("copilot") },
            { QStringLiteral("program"), QStringLiteral("copilot") }, { QStringLiteral("installed"), true },
            { QStringLiteral("accounts"),
                QJsonArray { QJsonObject { { QStringLiteral("name"), QStringLiteral("default") },
                    { QStringLiteral("command"), QStringLiteral("copilot") } } } } };
        const QJsonObject choice { { QStringLiteral("agent"), QStringLiteral("copilot") }, { QStringLiteral("viewChosen"), true },
            { QStringLiteral("picks"),
                QJsonArray { QJsonObject { { QStringLiteral("agent"), QStringLiteral("copilot") },
                    { QStringLiteral("model"), QStringLiteral("gpt-6-luna") }, { QStringLiteral("effort"), QStringLiteral("high") } } } } };
        launcher.refresh(true);
        launcher.apply(commands.reply({ { QStringLiteral("agents"), QJsonArray { copilot } }, { QStringLiteral("choice"), choice } }));
        launcher.loadModels(QStringLiteral("copilot"));
        launcher.apply(commands.reply({ { QStringLiteral("models"),
                                            QJsonArray { QJsonObject { { QStringLiteral("id"), QStringLiteral("gpt-6-luna") },
                                                { QStringLiteral("label"), QStringLiteral("GPT-6 Luna") }, { QStringLiteral("efforts"), QJsonArray {} },
                                                { QStringLiteral("contexts"), QJsonArray {} } } } },
            { QStringLiteral("efforts"),
                QJsonArray { QJsonObject { { QStringLiteral("id"), QStringLiteral("low") } },
                    QJsonObject { { QStringLiteral("id"), QStringLiteral("high") } } } },
            { QStringLiteral("choice"), choice } }));
        const auto plan = [&] { return launcher.plans().value(QStringLiteral("copilot")).toMap(); };
        QVERIFY(plan().value(QStringLiteral("efforts")).toList().isEmpty());
        QCOMPARE(plan().value(QStringLiteral("start")).toMap().value(QStringLiteral("effort")).toString(), QString());

        launcher.choose(QStringLiteral("model"), QStringLiteral("copilot"), QString());
        QCOMPARE(plan().value(QStringLiteral("efforts")).toList().size(), 2);
    }

    void theFirstStartAsksWhereTheAgentsWithAChatOpen()
    {
        ProviderCommands commands;
        const auto agent = [](const QString& name, bool chat) {
            return QJsonObject { { QStringLiteral("agent"), name }, { QStringLiteral("program"), name }, { QStringLiteral("installed"), true },
                { QStringLiteral("accounts"),
                    QJsonArray { QJsonObject { { QStringLiteral("name"), QStringLiteral("default") }, { QStringLiteral("command"), name } } } },
                { QStringLiteral("chat"), chat } };
        };
        const auto pick = [](const QString& name) {
            return QJsonObject { { QStringLiteral("agent"), name }, { QStringLiteral("chat"), false } };
        };
        const QJsonObject catalog { { QStringLiteral("agents"),
                                        QJsonArray { agent(QStringLiteral("claude"), true), agent(QStringLiteral("codex"), true),
                                            agent(QStringLiteral("antigravity"), false) } },
            { QStringLiteral("choice"),
                QJsonObject { { QStringLiteral("agent"), QStringLiteral("claude") }, { QStringLiteral("viewChosen"), false },
                    { QStringLiteral("picks"),
                        QJsonArray { pick(QStringLiteral("claude")), pick(QStringLiteral("codex")), pick(QStringLiteral("antigravity")) } } } } };
        const auto plan = [](const kodosi::AgentLauncherModel& from, const QString& name) {
            return from.plans().value(name).toMap();
        };
        const auto asks = [&](const kodosi::AgentLauncherModel& from, const QString& name) {
            return plan(from, name).value(QStringLiteral("asksView")).toBool();
        };
        kodosi::AgentLauncherModel launcher(commands);
        launcher.refresh(true);
        launcher.apply(commands.reply(catalog));
        QVERIFY(asks(launcher, QStringLiteral("claude")));
        QVERIFY(!asks(launcher, QStringLiteral("antigravity")));

        const auto sent = commands.values.size();
        QVERIFY(launcher.answerView(QStringLiteral("claude"), true, false).value(QStringLiteral("chat")).toBool());
        QCOMPARE(commands.values.size(), sent);
        QVERIFY(asks(launcher, QStringLiteral("claude")));
        QVERIFY(!plan(launcher, QStringLiteral("claude")).value(QStringLiteral("chat")).toBool());

        QVERIFY(launcher.answerView(QStringLiteral("claude"), true, true).value(QStringLiteral("chat")).toBool());
        QCOMPARE(commands.values.last().value(QStringLiteral("change")).toObject(),
            QJsonObject({ { QStringLiteral("type"), QStringLiteral("view") }, { QStringLiteral("chat"), true } }));
        QVERIFY(!asks(launcher, QStringLiteral("claude")) && !asks(launcher, QStringLiteral("codex")));
        QVERIFY(plan(launcher, QStringLiteral("codex")).value(QStringLiteral("chat")).toBool());
        const auto picks = launcher.choice().value(QStringLiteral("picks")).toList();
        const auto antigravity = std::ranges::find(picks, QStringLiteral("antigravity"),
            [](const QVariant& entry) { return entry.toMap().value(QStringLiteral("agent")).toString(); });
        QVERIFY(antigravity != picks.end() && !antigravity->toMap().value(QStringLiteral("chat")).toBool());

        kodosi::AgentLauncherModel other(commands);
        other.refresh(true);
        other.apply(commands.reply(catalog));
        other.choose(QStringLiteral("chat"), QStringLiteral("codex"), true);
        QVERIFY(!asks(other, QStringLiteral("claude")));
    }
};
QTEST_GUILESS_MAIN(ProviderModelsTest)
#include "tst_provider_models.moc"
