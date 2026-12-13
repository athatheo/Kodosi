#include "platform/DesktopFileIntegration.hpp"
#include <QClipboard>
#include <QDesktopServices>
#include <QDir>
#include <QFileDialog>
#include <QFileInfo>
#include <QGuiApplication>
#include <QSaveFile>
#include <QStandardPaths>
#include <QWindow>
#ifdef Q_OS_WIN
#include <QProcess>
#else
#include <QDBusConnection>
#include <QDBusError>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDebug>
#endif

namespace kodosi {
DesktopFileIntegration::DesktopFileIntegration(QObject* parent)
    : DesktopFileIntegration([](const QUrl& url) { return QDesktopServices::openUrl(url); }, parent)
{
}
DesktopFileIntegration::DesktopFileIntegration(UrlOpener opener, QObject* parent)
    : QObject(parent)
    , m_opener(std::move(opener))
{
}
DesktopFileIntegration::~DesktopFileIntegration()
{
    if (m_dialog)
        delete m_dialog.data();
}
bool DesktopFileIntegration::busy() const
{
    return !m_dialog.isNull();
}
void DesktopFileIntegration::setTransientParent(QWindow* window)
{
    m_window = window;
}
void DesktopFileIntegration::setNotesWindow(QWindow* window)
{
    m_notesWindow = window;
}
QString DesktopFileIntegration::canonicalLocalPath(const QString& path, bool directoryOnly)
{
    if (path.isEmpty() || path.size() > 4096 || path.contains(QChar::Null) || !QDir::isAbsolutePath(path)
        || QUrl(path).scheme().size() > 1)
        return {};
    const QFileInfo info(path);
    if (!info.exists() || !info.isReadable() || (directoryOnly && !info.isDir())
        || (!info.isDir() && !info.isFile()))
        return {};
    const auto canonical = info.canonicalFilePath();
    if (canonical.isEmpty() || (info.isDir() && !info.isExecutable()))
        return {};
    return canonical;
}
QFileDialog* DesktopFileIntegration::beginDialog(const QString& title, const QString& directoryPurpose)
{
    if (m_dialog) {
        fail(directoryPurpose.isEmpty() ? tr("A file dialog is already open.") : tr("A folder picker is already open."));
        return nullptr;
    }
    auto* dialog = new QFileDialog;
    m_dialog = dialog;
    m_directoryPurpose = directoryPurpose;
    clearError();
    dialog->setWindowTitle(title);
    dialog->setAccessibleName(title);
    dialog->setSupportedSchemes({ QStringLiteral("file") });
    dialog->setWindowModality(Qt::ApplicationModal);
    return dialog;
}
void DesktopFileIntegration::present(QFileDialog* dialog, QWindow* over, Selection done)
{
    connect(dialog, &QDialog::finished, this, [this, dialog, done = std::move(done)](int result) {
        const auto urls = result == QDialog::Accepted ? dialog->selectedUrls() : QList<QUrl> {};
        dialog->deleteLater();
        m_dialog.clear();
        m_directoryPurpose.clear();
        emit busyChanged();
        done(urls);
    });
    dialog->setAttribute(Qt::WA_NativeWindow);
    if (dialog->windowHandle() && over)
        dialog->windowHandle()->setTransientParent(over);
    dialog->show();
    emit busyChanged();
}
bool DesktopFileIntegration::requestDirectory(const QString& purpose, const QString& initial)
{
    if (purpose.isEmpty() || purpose.size() > 128)
        return false;
    auto* dialog = beginDialog(tr("Choose a folder"), purpose);
    if (!dialog)
        return false;
    dialog->setFileMode(QFileDialog::Directory);
    dialog->setOption(QFileDialog::ShowDirsOnly, true);
    const auto path = canonicalLocalPath(initial, true);
    dialog->setDirectory(path.isEmpty() ? QDir::homePath() : path);
    present(dialog, m_window, [this, purpose](const QList<QUrl>& urls) {
        if (urls.isEmpty())
            return;
        const auto selected = urls.size() == 1 && urls.first().isLocalFile()
            ? canonicalLocalPath(urls.first().toLocalFile(), true)
            : QString {};
        if (selected.isEmpty())
            fail(tr("Choose a readable local folder."));
        else
            emit directoryPicked(purpose, selected);
    });
    return true;
}
bool DesktopFileIntegration::requestFiles(const QString& purpose)
{
    return pickFiles(tr("Add files to the canvas"), true, [this, purpose](const QList<QUrl>& files) {
        if (!files.isEmpty())
            emit filesPicked(purpose, files);
    });
}

bool DesktopFileIntegration::requestPageFiles(const QString& sessionId, const QString& chooser, const bool several)
{
    return pickFiles(tr("Choose files for this page"), several,
        [this, sessionId, chooser](const QList<QUrl>& files) { emit pageFilesPicked(sessionId, chooser, files); });
}

bool DesktopFileIntegration::requestDosiFiles()
{
    return pickFiles(QCoreApplication::translate("DosiComposer", "Attach files"), true,
        [this](const QList<QUrl>& files) { emit dosiFilesPicked(files); });
}

bool DesktopFileIntegration::requestNoteFiles(const bool markdown)
{
    return pickFiles(markdown ? tr("Import Markdown") : QCoreApplication::translate("DosiComposer", "Attach files"), true,
        [this, markdown](const QList<QUrl>& files) { emit noteFilesPicked(markdown, files); },
        markdown ? QStringList { QStringLiteral("text/markdown"), QStringLiteral("text/plain") } : QStringList {}, m_notesWindow);
}

bool DesktopFileIntegration::pickFiles(const QString& title, const bool several, Selection done,
    const QStringList& kinds, QWindow* over)
{
    auto* dialog = beginDialog(title);
    if (!dialog)
        return false;
    dialog->setFileMode(several ? QFileDialog::ExistingFiles : QFileDialog::ExistingFile);
    if (!kinds.isEmpty())
        dialog->setMimeTypeFilters(kinds);
    dialog->setDirectory(QDir::homePath());
    present(dialog, over ? over : m_window.data(), std::move(done));
    return true;
}
void DesktopFileIntegration::cancelDirectory(const QString& purpose)
{
    if (m_dialog && !purpose.isEmpty() && purpose == m_directoryPurpose)
        m_dialog->reject();
}
bool DesktopFileIntegration::openPath(const QString& path)
{
    const auto canonical = canonicalLocalPath(path);
    if (canonical.isEmpty()) {
        fail(tr("This local file or folder is missing, or Kodosi cannot open it."));
        return false;
    }
    if (!m_opener(QUrl::fromLocalFile(canonical))) {
        fail(tr("No application could open this file."));
        return false;
    }
    clearError();
    return true;
}
bool DesktopFileIntegration::isHere(const QString& path) const
{
    return !canonicalLocalPath(path).isEmpty();
}
void DesktopFileIntegration::showInFolder(const QString& path)
{
    const auto file = canonicalLocalPath(path);
    if (file.isEmpty()) {
        fail(tr("This local file or folder is missing, or Kodosi cannot open it."));
        return;
    }
    const auto folder = QFileInfo(file).absolutePath();
#ifdef Q_OS_WIN
    QProcess explorer;
    explorer.setProgram(QStringLiteral("explorer.exe"));
    // Explorer only selects the file if quotes wrap the path alone, not the /select, prefix.
    explorer.setNativeArguments(QStringLiteral("/select,\"%1\"").arg(QDir::toNativeSeparators(file)));
    if (explorer.startDetached())
        clearError();
    else
        openPath(folder);
#else
    const auto openFolder = [this, folder](const QString& reason) {
        qInfo().noquote() << "the file manager did not show the file, so its folder opens:" << reason;
        openPath(folder);
    };
    const auto bus = QDBusConnection::sessionBus();
    if (!bus.isConnected()) {
        openFolder(bus.lastError().message());
        return;
    }
    auto call = QDBusMessage::createMethodCall(QStringLiteral("org.freedesktop.FileManager1"),
        QStringLiteral("/org/freedesktop/FileManager1"), QStringLiteral("org.freedesktop.FileManager1"),
        QStringLiteral("ShowItems"));
    call << QStringList { QUrl::fromLocalFile(file).toString(QUrl::FullyEncoded) } << QString();
    auto* pending = new QDBusPendingCallWatcher(bus.asyncCall(call), this);
    connect(pending, &QDBusPendingCallWatcher::finished, this, [this, openFolder](QDBusPendingCallWatcher* answer) {
        answer->deleteLater();
        if (answer->isError())
            openFolder(answer->error().message());
        else
            clearError();
    });
#endif
}
void DesktopFileIntegration::saveCopy(const QString& name, const QByteArray& content)
{
    save(name, content, m_window);
}
void DesktopFileIntegration::saveEncodedCopy(const QString& name, const QString& base64)
{
    save(name, QByteArray::fromBase64(base64.toLatin1()), m_notesWindow ? m_notesWindow : m_window);
}
void DesktopFileIntegration::save(const QString& name, const QByteArray& content, QWindow* over)
{
    auto* dialog = beginDialog(tr("Save a copy"));
    if (!dialog)
        return;
    dialog->setAcceptMode(QFileDialog::AcceptSave);
    dialog->setFileMode(QFileDialog::AnyFile);
    dialog->setDirectory(QStandardPaths::writableLocation(QStandardPaths::DownloadLocation));
    dialog->selectFile(QFileInfo(name).fileName());
    present(dialog, over, [this, content](const QList<QUrl>& urls) {
        if (urls.size() != 1 || !urls.first().isLocalFile())
            return;
        QSaveFile file(urls.first().toLocalFile());
        if (!file.open(QIODevice::WriteOnly) || file.write(content) != content.size() || !file.commit())
            fail(tr("Kodosi could not save the copy."));
    });
}
void DesktopFileIntegration::copyText(const QString& text)
{
    QGuiApplication::clipboard()->setText(text);
}

bool DesktopFileIntegration::openWebUrl(const QString& value)
{
    const QUrl url(value, QUrl::StrictMode);
    const bool local = url.scheme() == QStringLiteral("http")
        && (url.host() == QStringLiteral("127.0.0.1") || url.host() == QStringLiteral("localhost")
            || url.host() == QStringLiteral("::1"));
    if (value.size() > 4096 || !url.isValid() || (url.scheme() != QStringLiteral("https") && !local)
        || url.host().isEmpty() || !url.userInfo().isEmpty()) {
        fail(tr("The sign-in address is invalid."));
        return false;
    }
    if (!m_opener(url)) {
        fail(tr("The browser could not open the sign-in address."));
        return false;
    }
    clearError();
    return true;
}
void DesktopFileIntegration::clearError()
{
    if (!m_error.isEmpty()) {
        m_error.clear();
        emit errorChanged();
    }
}
void DesktopFileIntegration::fail(QString error)
{
    m_error = std::move(error);
    emit errorChanged();
}
}
