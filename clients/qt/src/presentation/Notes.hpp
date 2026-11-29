#pragma once

#include "runtime/RuntimeBridge.hpp"

#include <QJsonObject>
#include <QObject>
#include <QString>

namespace kodosi {

class Notes final : public QObject {
    Q_OBJECT

public:
    explicit Notes(CommandDispatcher& commands, QObject* parent = nullptr);

    Q_INVOKABLE void send(const QString& frame);
    void apply(const QJsonObject& event);
    void renew();

signals:
    void received(const QString& frame);
    // Frames of the notebook may be missing, so a page in sight has to open the notebook again.
    void lost();

private:
    CommandDispatcher& m_commands;
};

}
