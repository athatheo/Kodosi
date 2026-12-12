#pragma once

#include <QFileSystemWatcher>
#include <QObject>
#include <QString>
#include <QTimer>

namespace kodosi {

class PackageUpdate final : public QObject {
    Q_OBJECT

public:
    explicit PackageUpdate(const QString& executable, QObject* parent = nullptr);

    [[nodiscard]] static bool ready(const QString& executable);

signals:
    void availabilityChanged(bool available);

private:
    const QString m_executable;
    QFileSystemWatcher m_watch;
    QTimer m_settle;

    void check();
};

}
