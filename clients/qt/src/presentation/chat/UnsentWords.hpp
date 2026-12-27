#pragma once

#include <QJsonObject>
#include <QObject>
#include <QString>

namespace kodosi {
class CommandSink;

/// Send literal text as a message even when it begins with a slash.
struct MessageWords {
    QString text;
    bool literal = false;

    bool operator==(const MessageWords&) const = default;
    [[nodiscard]] static MessageWords from(const QJsonObject& value);
    [[nodiscard]] QJsonObject json() const;
};

/// What a person wrote in one place and has not sent. The engine keeps it there and has the rules for it.
class UnsentWords final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString text READ text WRITE setText NOTIFY changed FINAL)

public:
    explicit UnsentWords(CommandSink& runtime, QObject* parent = nullptr);

    [[nodiscard]] QString text() const { return m_words.text; }
    [[nodiscard]] const MessageWords& words() const { return m_words; }
    [[nodiscard]] bool blank() const { return m_words.text.trimmed().isEmpty(); }
    /// Where the engine keeps them, once what it kept there is here.
    [[nodiscard]] const QJsonObject& place() const { return m_place; }

    void setText(const QString& text);
    /// Adds words from elsewhere, such as a question about a picture.
    void append(const QString& text);
    /// Adds words that stand on a line of their own, such as a question about something on the canvas.
    void line(const QString& text);
    /// This left the box. What was written since then stays.
    void sent(const MessageWords& message);
    /// This did not arrive. It stands above what was written since then.
    void returned(const MessageWords& message);
    /// Shows what the engine keeps at a place, and keeps the words there from now on.
    void open(const QJsonObject& place);
    /// What was begun before any place was known stands behind the words that the engine kept for the first one.
    void move(const QJsonObject& place, const MessageWords& kept = {});
    /// The person is gone from this computer.
    void forget();

signals:
    void changed();

private:
    [[nodiscard]] MessageWords step(const QJsonObject& action) const;
    void put(const MessageWords& next);
    void show(const MessageWords& next);
    void save();

    CommandSink& m_runtime;
    MessageWords m_words;
    QJsonObject m_place;
};

}
