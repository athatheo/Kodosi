#include "platform/linux/PackageUpdate.hpp"

#include <QFile>
#include <QFileInfo>

#include <sys/stat.h>

namespace kodosi {

PackageUpdate::PackageUpdate(const QString& executable, QObject* parent)
    : QObject(parent)
    , m_executable(executable)
{
    // Atomic replacement removes the watch on the old inode. Watch the
    // containing directory too, including the gap between remove and install.
    m_watch.addPath(QFileInfo(executable).absolutePath());
    m_settle.setSingleShot(true);
    m_settle.setInterval(1000);
    const auto changed = [this] { m_settle.start(); };
    connect(&m_watch, &QFileSystemWatcher::fileChanged, this, changed);
    connect(&m_watch, &QFileSystemWatcher::directoryChanged, this, changed);
    connect(&m_settle, &QTimer::timeout, this, &PackageUpdate::check);
    m_settle.start();
}

bool PackageUpdate::ready(const QString& executable)
{
    struct stat running {};
    struct stat installed {};
    return ::stat("/proc/self/exe", &running) == 0
        && ::stat(QFile::encodeName(executable).constData(), &installed) == 0
        && S_ISREG(installed.st_mode) && installed.st_size > 0
        && (installed.st_dev != running.st_dev || installed.st_ino != running.st_ino)
        && QFileInfo(executable).isExecutable();
}

void PackageUpdate::check()
{
    if (ready(m_executable)) {
        emit staged();
    } else if (QFileInfo::exists(m_executable) && !m_watch.files().contains(m_executable)) {
        m_watch.addPath(m_executable);
    }
}

}
