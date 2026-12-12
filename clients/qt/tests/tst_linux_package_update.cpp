#include "platform/linux/PackageUpdate.hpp"

#include <QCoreApplication>
#include <QFile>
#include <QTemporaryDir>
#include <QTest>

class LinuxPackageUpdateTest final : public QObject {
    Q_OBJECT

private slots:
    void onlyAnExecutableReplacementIsAnUpdate();
};

void LinuxPackageUpdateTest::onlyAnExecutableReplacementIsAnUpdate()
{
    using kodosi::PackageUpdate;
    QTemporaryDir directory;
    QVERIFY(directory.isValid());
    const auto application = QCoreApplication::applicationFilePath();
    const auto path = directory.filePath(QStringLiteral("kodosi"));
    QVERIFY(!PackageUpdate::ready(application));
    QVERIFY(!PackageUpdate::ready(directory.path()));
    QVERIFY(QFile::link(application, path));
    QVERIFY(!PackageUpdate::ready(path));
    QVERIFY(QFile::remove(path));
    QVERIFY(!PackageUpdate::ready(path));
    QFile staged(path);
    QVERIFY(staged.open(QIODevice::WriteOnly));
    QVERIFY(staged.setPermissions(QFile::ReadOwner | QFile::ExeOwner));
    QVERIFY(!PackageUpdate::ready(path));
    QCOMPARE(staged.write("#!/bin/sh\n"), 10);
    staged.close();
    QVERIFY(QFile::setPermissions(path, QFile::ReadOwner));
    QVERIFY(!PackageUpdate::ready(path));
    QVERIFY(QFile::setPermissions(path, QFile::ReadOwner | QFile::ExeOwner));
    QVERIFY(PackageUpdate::ready(path));
    // A package rollback can leave a perfectly executable file at this path.
    QVERIFY(QFile::remove(path));
    QVERIFY(QFile::link(application, path));
    QVERIFY(!PackageUpdate::ready(path));
}

QTEST_GUILESS_MAIN(LinuxPackageUpdateTest)
#include "tst_linux_package_update.moc"
