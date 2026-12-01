#pragma once

#include <QCache>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {

// Gives words as Qt rich text, with all their raw text HTML-escaped.
class ChatProse final : public QObject {
    Q_OBJECT

public:
    using QObject::QObject;

    // The blocks that the runtime reads from an agent's words, with their words as rich text. A
    // path in the words names a file from `folder`, the folder of the agent's terminal, and the
    // name of a file in `shown`, the paths of the files on the terminal's canvas, leads to it.
    Q_INVOKABLE [[nodiscard]] static QVariantList blocks(const QString& text, const QString& folder = {},
        const QStringList& shown = {});
    // The words of the blocks that the runtime reads from an agent's words, with the sign of each
    // item of a list: the lines of one rich text, for a few lines of small text, and the same words
    // plain, for a screen reader.
    struct Lines {
        QString rich;
        QString plain;
    };
    [[nodiscard]] static Lines lines(const QString& text, const QString& folder = {}, const QStringList& shown = {});
    // The runs that the runtime reads from a person's words, which can mention the `names` with `@`:
    // the words of each run (`text`), as rich text (`html`), and the place in `names` of the name that
    // it mentions (`mention`), or -1. Runs next to each other that mention nobody are one. Each text
    // is read once.
    Q_INVOKABLE [[nodiscard]] QVariantList said(const QString& text, const QStringList& names);
    // Follows a link in the words of a chat that belongs to no session, by the rule of every link:
    // opens it when the rule opens it at once, and otherwise gives `action` "ask" with the `url` and
    // the `shown` link, or "refuse" with the `shown` link and the `reason`. A file in words that
    // came from `otherComputer` is on that computer.
    Q_INVOKABLE [[nodiscard]] static QVariantMap follow(const QString& link, const QString& otherComputer);

private:
    // As in every app, the readings that `said` keeps cost at most this: a reading costs the length
    // of its text and names and `runCost` for each run, which also bounds the memory of hostile
    // words that read as many runs.
    QCache<QString, QVariantList> m_said { 1 << 21 };
    static constexpr qsizetype runCost = 64;
};

}
