#include "presentation/ChatProse.hpp"
#include "presentation/Link.hpp"

#include <kodosi_runtime.h>

#include <QByteArray>
#include <QDebug>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QStringList>
#include <QStringView>
#include <QUrl>
#include <QVariantMap>

#include <algorithm>
#include <optional>

namespace kodosi {
namespace {
QString escaped(QStringView text)
{
    QString out;
    out.reserve(text.size());
    for (const auto character : text) {
        if (character == u'&')
            out += QStringLiteral("&amp;");
        else if (character == u'<')
            out += QStringLiteral("&lt;");
        else if (character == u'>')
            out += QStringLiteral("&gt;");
        else if (character == u'"')
            out += QStringLiteral("&quot;");
        else
            out += character;
    }
    return out;
}

QString preWrapped(const QString& html)
{
    return QStringLiteral("<span style=\"white-space:pre-wrap\">") + html + QStringLiteral("</span>");
}

QJsonArray runtimeBlocks(const QString& text, const QString& folder, const QStringList& shown)
{
    const auto words = text.toUtf8();
    const auto place = folder.toUtf8();
    const auto files = shown.join(u'\n').toUtf8();
    QByteArray blocks(std::max<qsizetype>(4096, words.size() * 4), Qt::Uninitialized);
    const auto readInto = [&] {
        return kodosi_prose(
            reinterpret_cast<const uint8_t*>(words.constData()), static_cast<uintptr_t>(words.size()),
            reinterpret_cast<const uint8_t*>(place.constData()), static_cast<uintptr_t>(place.size()),
            reinterpret_cast<const uint8_t*>(files.constData()), static_cast<uintptr_t>(files.size()),
            reinterpret_cast<uint8_t*>(blocks.data()), static_cast<uintptr_t>(blocks.size()));
    };
    auto length = readInto();
    if (length > blocks.size()) {
        blocks.resize(static_cast<qsizetype>(length));
        length = readInto();
    }
    if (length < 0 || length > blocks.size()) {
        qWarning().noquote() << QStringLiteral("The words of an agent could not be read: error %1").arg(length);
        return {};
    }
    return QJsonDocument::fromJson(blocks.first(static_cast<qsizetype>(length))).array();
}

struct Written {
    QJsonArray blocks;
    qsizetype settled = 0;
    qsizetype from = 0;
    qsizetype drawn = 0;
};

std::optional<Written> runtimeWritten(const QByteArray& words, const QString& folder, const QStringList& shown, qsizetype drawn)
{
    const auto place = folder.toUtf8();
    const auto files = shown.join(u'\n').toUtf8();
    QByteArray read(std::max<qsizetype>(4096, words.size() * 4), Qt::Uninitialized);
    const auto readInto = [&] {
        return kodosi_prose_written(
            reinterpret_cast<const uint8_t*>(words.constData()), static_cast<uintptr_t>(words.size()),
            reinterpret_cast<const uint8_t*>(place.constData()), static_cast<uintptr_t>(place.size()),
            reinterpret_cast<const uint8_t*>(files.constData()), static_cast<uintptr_t>(files.size()),
            static_cast<uintptr_t>(drawn), reinterpret_cast<uint8_t*>(read.data()), static_cast<uintptr_t>(read.size()));
    };
    auto length = readInto();
    if (length > read.size()) {
        read.resize(static_cast<qsizetype>(length));
        length = readInto();
    }
    if (length < 0 || length > read.size()) {
        qWarning().noquote() << QStringLiteral("The words that an agent writes could not be read: error %1").arg(length);
        return std::nullopt;
    }
    const auto written = QJsonDocument::fromJson(read.first(static_cast<qsizetype>(length))).object();
    return Written { .blocks = written.value(QStringLiteral("blocks")).toArray(),
        .settled = static_cast<qsizetype>(written.value(QStringLiteral("settled")).toInteger()),
        .from = static_cast<qsizetype>(written.value(QStringLiteral("from")).toInteger()),
        .drawn = static_cast<qsizetype>(written.value(QStringLiteral("drawn")).toInteger()) };
}

QJsonArray runtimeRuns(const QString& text, const QStringList& names)
{
    const auto words = text.toUtf8();
    const auto named = QJsonDocument(QJsonArray::fromStringList(names)).toJson(QJsonDocument::Compact);
    QByteArray runs(std::max<qsizetype>(4096, words.size() * 4), Qt::Uninitialized);
    const auto readInto = [&] {
        return kodosi_prose_inline(
            reinterpret_cast<const uint8_t*>(words.constData()), static_cast<uintptr_t>(words.size()),
            reinterpret_cast<const uint8_t*>(named.constData()), static_cast<uintptr_t>(named.size()),
            reinterpret_cast<uint8_t*>(runs.data()), static_cast<uintptr_t>(runs.size()));
    };
    auto length = readInto();
    if (length > runs.size()) {
        runs.resize(static_cast<qsizetype>(length));
        length = readInto();
    }
    if (length < 0 || length > runs.size()) {
        qWarning().noquote() << QStringLiteral("The words of a person could not be read: error %1").arg(length);
        return { QJsonObject { { QStringLiteral("text"), text } } };
    }
    return QJsonDocument::fromJson(runs.first(static_cast<qsizetype>(length))).array();
}

QString fileAddress(const QString& path)
{
    if (path.startsWith(u"~/"))
        return path;
    return QUrl::fromLocalFile(path).toString(QUrl::FullyEncoded);
}

QString runsHtml(const QJsonArray& runs)
{
    const auto tagged = [](const QString& words, const QString& tag) {
        return u'<' + tag + u'>' + words + QStringLiteral("</") + tag + u'>';
    };
    QString out;
    for (const auto& value : runs) {
        const auto run = value.toObject();
        auto words = escaped(run.value(QStringLiteral("text")).toString());
        if (run.value(QStringLiteral("code")).toBool())
            words = tagged(words, QStringLiteral("code"));
        if (run.value(QStringLiteral("struck")).toBool())
            words = tagged(words, QStringLiteral("s"));
        if (run.value(QStringLiteral("emphasis")).toBool())
            words = tagged(words, QStringLiteral("i"));
        if (run.value(QStringLiteral("strong")).toBool())
            words = tagged(words, QStringLiteral("b"));
        const auto link = run.value(QStringLiteral("link")).toString();
        const auto file = run.value(QStringLiteral("file")).toString();
        const auto target = !link.isEmpty() ? link : file.isEmpty() ? QString {} : fileAddress(file);
        if (!target.isEmpty())
            words = QStringLiteral("<a href=\"") + escaped(target) + QStringLiteral("\">") + words + QStringLiteral("</a>");
        out += words;
    }
    return out;
}

QString richText(const QJsonArray& runs)
{
    return preWrapped(runsHtml(runs));
}

QVariantMap shaped(const QJsonObject& block)
{
    const auto kind = block.value(QStringLiteral("kind")).toString();
    QVariantList lists;
    const auto levels = block.value(QStringLiteral("lists")).toArray();
    for (const auto& list : levels)
        lists.append(list.toInt());
    QVariantMap shaped { { QStringLiteral("kind"), kind }, { QStringLiteral("lists"), lists },
        { QStringLiteral("quote"), block.value(QStringLiteral("quote")).toInt() },
        { QStringLiteral("mark"), block.value(QStringLiteral("mark")).toString() } };
    if (block.contains(QStringLiteral("number")))
        shaped.insert(QStringLiteral("number"), block.value(QStringLiteral("number")).toInteger());
    if (kind == QStringLiteral("code")) {
        shaped.insert(QStringLiteral("language"), block.value(QStringLiteral("language")).toString());
        shaped.insert(QStringLiteral("text"), block.value(QStringLiteral("text")).toString());
    } else if (kind == QStringLiteral("table")) {
        const auto cells = [](const QJsonArray& row) {
            QVariantList cells;
            for (const auto& cell : row)
                cells.append(richText(cell.toArray()));
            return cells;
        };
        QVariantList rows;
        const auto lines = block.value(QStringLiteral("rows")).toArray();
        for (const auto& row : lines)
            rows.append(QVariant(cells(row.toArray())));
        shaped.insert(QStringLiteral("sides"), block.value(QStringLiteral("sides")).toArray().toVariantList());
        shaped.insert(QStringLiteral("header"), cells(block.value(QStringLiteral("header")).toArray()));
        shaped.insert(QStringLiteral("rows"), rows);
    } else if (kind != QStringLiteral("rule")) {
        shaped.insert(QStringLiteral("level"), block.value(QStringLiteral("level")).toInt());
        shaped.insert(QStringLiteral("html"), richText(block.value(QStringLiteral("runs")).toArray()));
    }
    return shaped;
}

QVariantMap placed(const QJsonObject& block, const QVariantList& before)
{
    auto placed = shaped(block);
    int above = 0;
    int quoteBefore = 0;
    if (!before.isEmpty()) {
        const auto earlier = before.last().toMap();
        const auto lists = placed.value(QStringLiteral("lists")).toList();
        const auto earlierLists = earlier.value(QStringLiteral("lists")).toList();
        quoteBefore = earlier.value(QStringLiteral("quote")).toInt();
        if (placed.value(QStringLiteral("kind")).toString() == QStringLiteral("heading"))
            above = placed.value(QStringLiteral("level")).toInt() < 3 ? 18 : 14;
        else if (earlier.value(QStringLiteral("kind")).toString() == QStringLiteral("heading"))
            above = 6;
        else if (!lists.isEmpty() && !earlierLists.isEmpty() && (lists.first().toInt() > 0) == (earlierLists.first().toInt() > 0))
            above = 5;
        else
            above = 10;
    }
    placed.insert({ { QStringLiteral("key"), QString::number(before.size()) }, { QStringLiteral("above"), above },
        { QStringLiteral("quoteBefore"), quoteBefore } });
    return placed;
}
}

qsizetype ProseReading::read(const QString& text, const QString& folder, const QStringList& shown)
{
    auto from = m_settled;
    if (folder != m_folder || shown != m_shown || !text.startsWith(m_text)) {
        *this = {};
        m_folder = folder;
        m_shown = shown;
        from = 0;
    }
    if (text.size() == m_text.size())
        return m_blocks.size();
    m_unread += QStringView(text).sliced(m_text.size()).toUtf8();
    m_text = text;
    const auto written = runtimeWritten(m_unread, m_folder, m_shown, m_drawn);
    if (!written)
        return m_blocks.size();
    m_blocks.resize(m_settled);
    for (const auto& block : written->blocks)
        m_blocks.append(placed(block.toObject(), m_blocks));
    m_settled += written->settled;
    m_unread.remove(0, written->from);
    m_drawn = written->drawn;
    return from;
}

ChatProse::Lines ChatProse::lines(const QString& text, const QString& folder, const QStringList& shown)
{
    const auto plain = [](const QJsonArray& runs) {
        QString words;
        for (const auto& run : runs)
            words += run.toObject().value(QStringLiteral("text")).toString();
        return words;
    };
    const auto row = [](const QJsonArray& cells, const auto& words) {
        QStringList row;
        for (const auto& cell : cells)
            row.append(words(cell.toArray()));
        return row.join(QStringLiteral(", "));
    };
    QStringList rich;
    QStringList plainLines;
    for (const auto& value : runtimeBlocks(text, folder, shown)) {
        const auto block = value.toObject();
        const auto kind = block.value(QStringLiteral("kind")).toString();
        QString line;
        QString words;
        if (kind == QStringLiteral("code")) {
            words = block.value(QStringLiteral("text")).toString();
            line = QStringLiteral("<code>") + escaped(words) + QStringLiteral("</code>");
        } else if (kind == QStringLiteral("table")) {
            QStringList rows { row(block.value(QStringLiteral("header")).toArray(), runsHtml) };
            QStringList plainRows { row(block.value(QStringLiteral("header")).toArray(), plain) };
            for (const auto& cells : block.value(QStringLiteral("rows")).toArray()) {
                rows.append(row(cells.toArray(), runsHtml));
                plainRows.append(row(cells.toArray(), plain));
            }
            line = rows.join(u'\n');
            words = plainRows.join(u'\n');
        } else if (kind != QStringLiteral("rule")) {
            line = runsHtml(block.value(QStringLiteral("runs")).toArray());
            words = plain(block.value(QStringLiteral("runs")).toArray());
        }
        if (line.isEmpty())
            continue;
        const auto mark = block.value(QStringLiteral("mark")).toString();
        QString sign;
        if (mark == QStringLiteral("number"))
            sign = QString::number(block.value(QStringLiteral("number")).toInteger()) + QStringLiteral(". ");
        else if (mark == QStringLiteral("done"))
            sign = QStringLiteral("\u2713 ");
        else if (!mark.isEmpty())
            sign = QStringLiteral("\u2022 ");
        rich.append(sign + line);
        plainLines.append(sign + words);
    }
    if (rich.isEmpty())
        return {};
    return { .rich = preWrapped(rich.join(u'\n')), .plain = plainLines.join(u'\n') };
}

QVariantList ChatProse::said(const QString& text, const QStringList& names)
{
    const auto key = names.join(QChar(0)) + QChar(1) + text;
    if (const auto* kept = m_said.object(key))
        return *kept;
    QVariantList parts;
    QJsonArray words;
    QString plain;
    const auto close = [&] {
        if (words.isEmpty())
            return;
        parts.append(QVariantMap { { QStringLiteral("text"), plain }, { QStringLiteral("html"), runsHtml(words) },
            { QStringLiteral("mention"), -1 } });
        words = {};
        plain.clear();
    };
    const auto runs = runtimeRuns(text, names);
    for (const auto& value : runs) {
        const auto run = value.toObject();
        const auto written = run.value(QStringLiteral("text")).toString();
        if (!run.contains(QStringLiteral("mention"))) {
            words.append(run);
            plain += written;
            continue;
        }
        close();
        parts.append(QVariantMap { { QStringLiteral("text"), written }, { QStringLiteral("html"), escaped(written) },
            { QStringLiteral("mention"), run.value(QStringLiteral("mention")).toInt() } });
    }
    close();
    m_said.insert(key, new QVariantList(parts), key.size() + runCost * runs.size());
    return parts;
}

QVariantMap ChatProse::follow(const QString& link, const QString& otherComputer)
{
    const auto decision = followLink(link, otherComputer);
    switch (decision.action) {
    case LinkDecision::Action::Open:
        return { { QStringLiteral("action"), QStringLiteral("open") } };
    case LinkDecision::Action::Ask:
        return { { QStringLiteral("action"), QStringLiteral("ask") }, { QStringLiteral("url"), decision.url },
            { QStringLiteral("shown"), decision.shown } };
    case LinkDecision::Action::Refuse:
        break;
    }
    return { { QStringLiteral("action"), QStringLiteral("refuse") }, { QStringLiteral("shown"), decision.shown },
        { QStringLiteral("reason"), decision.reason } };
}

}
