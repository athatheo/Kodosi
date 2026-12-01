#include "presentation/ChatProse.hpp"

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

bool web(QStringView address)
{
    return address.startsWith(u"https://", Qt::CaseInsensitive);
}

bool punctuation(QChar character)
{
    return character.isPunct() || character.isSymbol();
}

class Inline {
public:
    explicit Inline(QStringView text)
        : m_text(text)
    {
    }

    QString html(qsizetype from, qsizetype to) const
    {
        QString out;
        qsizetype at = from;
        while (at < to) {
            const auto character = m_text[at];
            if (character == u'\\' && at + 1 < to && punctuation(m_text[at + 1])) {
                out += escaped(m_text.sliced(at + 1, 1));
                at += 2;
            } else if (character == u'`') {
                at = code(at, to, out);
            } else if (character == u'[' && link(at, to, out)) {
                continue;
            } else if (address(at, to, out)) {
                continue;
            } else if (emphasis(at, to, out)) {
                continue;
            } else {
                out += escaped(m_text.sliced(at, 1));
                ++at;
            }
        }
        return out;
    }

private:
    qsizetype code(qsizetype at, qsizetype to, QString& out) const
    {
        qsizetype run = 0;
        while (at + run < to && m_text[at + run] == u'`')
            ++run;
        const QString fence(run, u'`');
        auto close = m_text.indexOf(fence, at + run);
        while (close >= 0 && close + run < to && m_text[close + run] == u'`')
            close = m_text.indexOf(fence, close + run + 1);
        if (close < 0 || close + run > to) {
            out += fence;
            return at + run;
        }
        auto inner = m_text.sliced(at + run, close - at - run);
        if (inner.size() > 1 && inner.startsWith(u' ') && inner.endsWith(u' '))
            inner = inner.sliced(1, inner.size() - 2);
        out += QStringLiteral("<code>") + escaped(inner) + QStringLiteral("</code>");
        return close + run;
    }

    bool link(qsizetype& at, qsizetype to, QString& out) const
    {
        const auto middle = m_text.indexOf(u"](", at + 1);
        if (middle < 0 || middle >= to)
            return false;
        const auto close = m_text.indexOf(u')', middle + 2);
        if (close < 0 || close >= to)
            return false;
        const auto target = m_text.sliced(middle + 2, close - middle - 2).trimmed();
        if (!web(target) || target.contains(u' '))
            return false;
        out += QStringLiteral("<a href=\"") + escaped(target) + QStringLiteral("\">") + html(at + 1, middle)
            + QStringLiteral("</a>");
        at = close + 1;
        return true;
    }

    bool address(qsizetype& at, qsizetype to, QString& out) const
    {
        if (!web(m_text.sliced(at, to - at)) || (at > 0 && !m_text[at - 1].isSpace() && m_text[at - 1] != u'('))
            return false;
        auto end = at;
        while (end < to && !m_text[end].isSpace() && m_text[end] != u'<' && m_text[end] != u'>')
            ++end;
        while (end > at && QStringView(u".,;:!?'\")*_").contains(m_text[end - 1]))
            --end;
        const auto target = m_text.sliced(at, end - at);
        if (target.size() <= 8)
            return false;
        out += QStringLiteral("<a href=\"") + escaped(target) + QStringLiteral("\">") + escaped(target)
            + QStringLiteral("</a>");
        at = end;
        return true;
    }

    bool emphasis(qsizetype& at, qsizetype to, QString& out) const
    {
        struct Mark {
            QStringView marker;
            const char* tag;
        };
        static constexpr Mark marks[] { { u"**", "b" }, { u"__", "b" }, { u"~~", "s" }, { u"*", "i" }, { u"_", "i" } };
        for (const auto& mark : marks) {
            const auto size = mark.marker.size();
            if (!m_text.sliced(at, to - at).startsWith(mark.marker) || at + size >= to || m_text[at + size].isSpace())
                continue;
            const bool word = mark.marker.startsWith(u'_');
            if (word && at > 0 && m_text[at - 1].isLetterOrNumber())
                continue;
            auto close = m_text.indexOf(mark.marker, at + size + 1);
            while (close >= 0 && close < to) {
                const bool spaced = m_text[close - 1].isSpace();
                const bool inWord = word && close + size < to && m_text[close + size].isLetterOrNumber();
                const bool longer = size == 1 && close + 1 < to && m_text[close + 1] == mark.marker[0];
                if (!spaced && !inWord && !longer)
                    break;
                close = m_text.indexOf(mark.marker, close + (longer ? 2 : 1));
            }
            if (close < 0 || close + size > to)
                continue;
            const auto tag = QString::fromLatin1(mark.tag);
            out += u'<' + tag + u'>' + html(at + size, close) + QStringLiteral("</") + tag + u'>';
            at = close + size;
            return true;
        }
        return false;
    }

    QStringView m_text;
};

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

// The link opener takes a path in the home folder as it is, and any other path as a file URL.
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
}

QVariantList ChatProse::blocks(const QString& text, const QString& folder, const QStringList& shown)
{
    QVariantList blocks;
    const auto read = runtimeBlocks(text, folder, shown);
    for (const auto& block : read) {
        auto shown = shaped(block.toObject());
        shown.insert(QStringLiteral("key"), QString::number(blocks.size()));
        blocks.append(shown);
    }
    return blocks;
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

QString ChatProse::text(const QString& text)
{
    QStringList out;
    for (const auto line : QStringView(text).split(u'\n'))
        out.append(Inline(line).html(0, line.size()));
    return preWrapped(out.join(u'\n'));
}

}
