#pragma once

#include <QObject>
#include <QString>
#include <QVariantList>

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
    // A person's Markdown, where only https:// addresses become links.
    Q_INVOKABLE [[nodiscard]] static QString text(const QString& text);
};

}
