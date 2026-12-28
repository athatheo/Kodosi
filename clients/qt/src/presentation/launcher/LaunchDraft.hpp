#pragma once

#include "presentation/chat/UnsentWords.hpp"

#include <QMap>
#include <QObject>
#include <QString>
#include <QVariantMap>

#include <utility>

namespace kodosi {

/// What the person writes in the launcher, until a session starts with it.
class LaunchDraft : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString prompt READ prompt NOTIFY changed FINAL)
    Q_PROPERTY(QString command READ command NOTIFY changed FINAL)
    /// The computer that the person chose, empty for this one. Before they choose, the preference counts.
    Q_PROPERTY(QVariant computer READ computer NOTIFY changed FINAL)
    /// The folder that they chose on each computer.
    Q_PROPERTY(QVariantMap folders READ folders NOTIFY changed FINAL)

public:
    explicit LaunchDraft(CommandSink& runtime);

    enum class Input { Command, Prompt, Install };
    struct Words {
        QVariant computer;
        QVariantMap folders;
        QMap<std::pair<QString, QString>, QString> automatic;
        QString prompt;
        QString command;

        bool operator==(const Words&) const = default;
    };

    [[nodiscard]] QString prompt() const { return m_prompt.text(); }
    [[nodiscard]] QString command() const { return m_words.command; }
    [[nodiscard]] QVariant computer() const { return m_words.computer; }
    [[nodiscard]] QVariantMap folders() const { return m_words.folders; }
    [[nodiscard]] Words words() const;
    /// Shows the prompt that the person wrote before, also when the app was closed since then.
    void open();

    Q_INVOKABLE void selectComputer(const QString& computer);
    Q_INVOKABLE void setFolder(const QString& computer, const QString& path);
    Q_INVOKABLE QString keptFolder(const QString& computer, const QString& projectId) const;
    void keepFolder(const QString& computer, const QString& projectId, const QString& path);
    Q_INVOKABLE void edit(bool command, const QString& text, const QString& computer, const QString& directory, const QString& projectId);
    /// A session started with these words. False when the person changed something meanwhile, and then the rest stays.
    bool finish(const Words& sent, Input input);
    void clear();

signals:
    void changed();

private:
    /// Everything but the prompt, which the engine keeps.
    Words m_words;
    UnsentWords m_prompt;
};

}
