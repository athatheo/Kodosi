#pragma once
#include <QObject>
#include <QPointer>
#include <QString>
#include <QUrl>
#include <functional>
class QFileDialog;
class QWindow;
namespace kodosi {
class DesktopFileIntegration final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged FINAL)
    Q_PROPERTY(QString errorMessage READ errorMessage NOTIFY errorChanged FINAL)
public:
    using UrlOpener = std::function<bool(const QUrl&)>;
    explicit DesktopFileIntegration(QObject* parent = nullptr);
    DesktopFileIntegration(UrlOpener opener, QObject* parent = nullptr);
    ~DesktopFileIntegration() override;
    bool busy() const;
    QString errorMessage() const { return m_error; }
    Q_INVOKABLE bool requestDirectory(const QString& purpose, const QString& initialDirectory = {});
    Q_INVOKABLE void cancelDirectory(const QString& purpose);
    Q_INVOKABLE bool requestFiles(const QString& purpose);
    Q_INVOKABLE bool requestDosiFiles();
    Q_INVOKABLE bool requestPageFiles(const QString& sessionId, const QString& chooser, bool several);
    Q_INVOKABLE bool requestNoteFiles(bool markdown);
    Q_INVOKABLE bool openPath(const QString& path);
    Q_INVOKABLE bool isHere(const QString& path) const;
    Q_INVOKABLE void showInFolder(const QString& path);
    Q_INVOKABLE bool openWebUrl(const QString& url);
    Q_INVOKABLE void copyText(const QString& text);
    void saveCopy(const QString& name, const QByteArray& content);
    Q_INVOKABLE void saveEncodedCopy(const QString& name, const QString& base64);
    Q_INVOKABLE void clearError();
    void setTransientParent(QWindow* window);
    void setNotesWindow(QWindow* window);
    [[nodiscard]] static QString canonicalLocalPath(const QString& path, bool directoryOnly = false);
signals:
    void busyChanged();
    void errorChanged();
    void directoryPicked(QString purpose, QString path);
    void filesPicked(QString purpose, QList<QUrl> files);
    void dosiFilesPicked(QList<QUrl> files);
    void pageFilesPicked(QString sessionId, QString chooser, QList<QUrl> files);
    void noteFilesPicked(bool markdown, QList<QUrl> files);

private:
    using Selection = std::function<void(const QList<QUrl>&)>;
    QPointer<QFileDialog> m_dialog;
    QString m_directoryPurpose;
    QPointer<QWindow> m_window;
    QPointer<QWindow> m_notesWindow;
    UrlOpener m_opener;
    QString m_error;
    void fail(QString error);
    QFileDialog* beginDialog(const QString& title, const QString& directoryPurpose = {});
    void present(QFileDialog* dialog, QWindow* over, Selection done);
    bool pickFiles(const QString& title, bool several, Selection done, const QStringList& kinds = {}, QWindow* over = nullptr);
    void save(const QString& name, const QByteArray& content, QWindow* over);
};
}
