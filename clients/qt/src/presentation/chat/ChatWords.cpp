#include "presentation/chat/ChatWords.hpp"

#include <QHash>
#include <QLocale>
#include <cmath>

using namespace Qt::StringLiterals;

namespace kodosi {

QString ChatWords::icon(const QString& kind)
{
    static const QHash<QString, QString> icons { { u"command"_s, u"prompt"_s },
        { u"read"_s, u"doc"_s }, { u"edit"_s, u"edit"_s },
        { u"write"_s, u"compose"_s }, { u"search"_s, u"search"_s },
        { u"web"_s, u"web"_s }, { u"agent"_s, u"agents"_s },
        { u"question"_s, u"ask"_s }, { u"plan"_s, u"tasks"_s } };
    return icons.value(kind, u"tools"_s);
}

QString ChatWords::mode(const QString& mode)
{
    if (mode == "ask"_L1)
        return tr("Ask");
    if (mode == "auto"_L1)
        return tr("Auto");
    if (mode == "unrestricted"_L1)
        return tr("Unrestricted");
    if (mode == "edits"_L1)
        return tr("Edits");
    if (mode == "plan"_L1)
        return tr("Plan");
    if (mode == "rules"_L1)
        return tr("Rules");
    return {};
}

QString ChatWords::modeIcon(const QString& mode)
{
    static const QHash<QString, QString> icons { { u"ask"_s, u"ask"_s },
        { u"auto"_s, u"wand"_s }, { u"unrestricted"_s, u"unrestricted"_s },
        { u"edits"_s, u"edit"_s }, { u"plan"_s, icon(u"plan"_s) },
        { u"rules"_s, u"lock"_s } };
    return icons.value(mode);
}

QString ChatWords::doing(const QString& kind)
{
    if (kind == "writing"_L1)
        return tr("writing");
    if (kind == "waiting"_L1)
        return tr("waiting");
    if (kind == "retrying"_L1)
        return tr("retrying");
    if (kind == "compacting"_L1)
        return tr("compacting");
    return tr("thinking");
}

QString ChatWords::approval(const QString& choice)
{
    if (choice == "go"_L1)
        return tr("Approve");
    if (choice == "ask"_L1)
        return tr("Approve and ask before each change");
    if (choice == "edits"_L1)
        return tr("Approve and allow edits");
    if (choice == "auto"_L1)
        return tr("Approve and use the safety check");
    if (choice == "alone"_L1)
        return tr("Approve without further prompts");
    if (choice == "helpers"_L1)
        return tr("Approve and let helpers work alone");
    if (choice == "leave"_L1)
        return tr("Leave plan mode");
    return {};
}

QString ChatWords::trail(int steps, int decisions)
{
    if (steps == 0 && decisions == 0)
        return tr("Thought");
    const auto decided = tr("%n decisions", "", decisions);
    if (steps == 0)
        return decided;
    const auto done = tr("%n steps", "", steps);
    return decisions > 0 ? tr("%1, %2").arg(done, decided) : done;
}

QString ChatWords::duration(qint64 ms)
{
    const auto seconds = ms / 1000 + (ms % 1000 >= 500 ? 1 : 0);
    QStringList parts;
    if (seconds >= 3600)
        parts.append(tr("%1h").arg(seconds / 3600));
    if (seconds % 3600 >= 60)
        parts.append(tr("%1m").arg(seconds / 60 % 60));
    if (seconds % 60 > 0 || seconds == 0)
        parts.append(tr("%1s").arg(seconds % 60));
    auto words = parts.takeFirst();
    for (const auto& part : parts)
        words = tr("%1 %2", "the parts of a duration").arg(words, part);
    return words;
}

QString ChatWords::tokens(qint64 used, qint64 window)
{
    const QLocale locale;
    return tr("%1 of %2 tokens").arg(locale.toString(used), locale.toString(window));
}

QString ChatWords::cost(double dollars)
{
    return QLocale().toCurrencyString(dollars, tr("$", "the sign of US dollars"), 2);
}

QString ChatWords::credits(double count)
{
    return QLocale().toString(std::round(count * 100) / 100, 'f', QLocale::FloatingPointShortest);
}

}
