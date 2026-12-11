#pragma once

#include <QByteArray>
#include <QCache>
#include <QJsonArray>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {

class ProseReading {
public:
    qsizetype read(const QString& text, const QString& folder = {}, const QStringList& shown = {});
    [[nodiscard]] const QVariantList& blocks() const { return m_blocks; }

private:
    QString m_text;
    QString m_folder;
    QStringList m_shown;
    QByteArray m_unread;
    QVariantList m_blocks;
    qsizetype m_settled = 0;
    qsizetype m_drawn = 0;
};

class ChatProse final : public QObject {
    Q_OBJECT

public:
    using QObject::QObject;

    struct Lines {
        QString rich;
        QString plain;
    };
    [[nodiscard]] static Lines lines(const QString& text, const QString& folder = {}, const QStringList& shown = {});
    Q_INVOKABLE [[nodiscard]] QVariantList said(const QString& text, const QJsonArray& names);
    Q_INVOKABLE [[nodiscard]] static QVariantMap follow(const QString& link, const QString& otherComputer);

private:
    QCache<QByteArray, QVariantList> m_said { 1 << 21 };
    static constexpr qsizetype runCost = 64;
};

}
