#pragma once

#include <QCache>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {

class ChatProse final : public QObject {
    Q_OBJECT

public:
    using QObject::QObject;

    Q_INVOKABLE [[nodiscard]] static QVariantList blocks(const QString& text, const QString& folder = {},
        const QStringList& shown = {});
    struct Lines {
        QString rich;
        QString plain;
    };
    [[nodiscard]] static Lines lines(const QString& text, const QString& folder = {}, const QStringList& shown = {});
    Q_INVOKABLE [[nodiscard]] QVariantList said(const QString& text, const QStringList& names);
    Q_INVOKABLE [[nodiscard]] static QVariantMap follow(const QString& link, const QString& otherComputer);

private:
    QCache<QString, QVariantList> m_said { 1 << 21 };
    static constexpr qsizetype runCost = 64;
};

}
