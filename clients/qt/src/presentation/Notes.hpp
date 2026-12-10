#pragma once

#include "runtime/RuntimeBridge.hpp"

#include <QJsonObject>
#include <QList>
#include <QObject>
#include <QString>
#include <QUrl>

#include <optional>

namespace kodosi {

class Notes final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool open READ open NOTIFY notebookChanged FINAL)
    Q_PROPERTY(qulonglong notebook READ notebook NOTIFY notebookChanged FINAL)

public:
    explicit Notes(CommandDispatcher& commands, QObject* parent = nullptr);

    bool open() const { return m_notebook.has_value(); }
    qulonglong notebook() const { return m_notebook.value_or(0); }

    Q_INVOKABLE void send(qulonglong notebook, const QString& frame);
    Q_INVOKABLE void add(const QString& words);
    void read(bool markdown, const QList<QUrl>& files);
    void apply(const QJsonObject& event);
    void renew();
    void reset();

signals:
    void received(const QString& frame);
    void filesRead(bool markdown, const QString& files);
    void lost();
    void notebookChanged();

private:
    void turn(std::optional<qulonglong> notebook);

    CommandDispatcher& m_commands;
    std::optional<qulonglong> m_notebook;
};

}
