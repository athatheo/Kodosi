#pragma once

#include <QByteArray>
#include <QDateTime>
#include <QHash>
#include <QImage>
#include <QJsonObject>
#include <QList>
#include <QObject>
#include <QPoint>
#include <QSet>
#include <QSizeF>
#include <QStringList>
#include <QUrl>
#include <QVariantMap>

#include <memory>
#include <optional>
#include <utility>

namespace kodosi {
class CommandDispatcher;
class SessionCatalogModel;

class CanvasModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(int revision READ revision NOTIFY changed FINAL)
    Q_PROPERTY(QString controlledSession READ controlledSession NOTIFY desktopChanged FINAL)
    Q_PROPERTY(QVariantMap desktopWindows READ desktopWindows NOTIFY desktopChanged FINAL)
    Q_PROPERTY(bool browserKnown READ browserKnown NOTIFY browserChanged FINAL)
    Q_PROPERTY(QStringList browserSources READ browserSources NOTIFY browserChanged FINAL)
    Q_PROPERTY(int browserSites READ browserSites NOTIFY browserChanged FINAL)
    Q_PROPERTY(QString browserEngine READ browserEngine NOTIFY browserChanged FINAL)
    Q_PROPERTY(int browserGetting READ browserGetting NOTIFY browserChanged FINAL)
    Q_PROPERTY(QString browserWork READ browserWork NOTIFY browserChanged FINAL)
    Q_PROPERTY(QVariantMap browserDone READ browserDone NOTIFY browserChanged FINAL)
    Q_PROPERTY(QString browserProblem READ browserProblem NOTIFY browserChanged FINAL)
    Q_PROPERTY(QVariantMap screenSharing READ screenSharing NOTIFY screenSharingChanged FINAL)
    Q_PROPERTY(QString screenProblem READ screenProblem NOTIFY screenSharingChanged FINAL)
    Q_PROPERTY(bool browserFormPredictions READ browserFormPredictions NOTIFY browserChanged FINAL)
    Q_PROPERTY(bool browserCrossSiteCookies READ browserCrossSiteCookies NOTIFY browserChanged FINAL)
    Q_PROPERTY(bool browserAdblock READ browserAdblock NOTIFY browserChanged FINAL)
    Q_PROPERTY(QStringList browserExcludedHosts READ browserExcludedHosts NOTIFY browserChanged FINAL)

public:
    struct ViewerKey {
        QString code;
        QString named;
        int windows = 0;
    };
    struct News {
        bool shown = false;
        QString key;
    };

    CanvasModel(CommandDispatcher& commands, SessionCatalogModel& sessions,
        quint64 started = static_cast<quint64>(QDateTime::currentMSecsSinceEpoch()), QObject* parent = nullptr);

    [[nodiscard]] int revision() const { return m_revision; }
    [[nodiscard]] bool browserKnown() const { return m_browserKnown; }
    [[nodiscard]] QStringList browserSources() const { return m_browserSources; }
    [[nodiscard]] int browserSites() const { return m_browserSites; }
    [[nodiscard]] QString browserEngine() const { return m_browserEngine; }
    [[nodiscard]] int browserGetting() const { return m_browserGetting; }
    [[nodiscard]] QString browserWork() const { return m_browserWork; }
    [[nodiscard]] QVariantMap browserDone() const { return m_browserDone; }
    [[nodiscard]] QString browserProblem() const { return m_browserProblem; }
    [[nodiscard]] bool browserFormPredictions() const { return m_browserFormPredictions; }
    [[nodiscard]] bool browserCrossSiteCookies() const { return m_browserCrossSiteCookies; }
    [[nodiscard]] bool browserAdblock() const { return m_browserAdblock; }
    [[nodiscard]] QStringList browserExcludedHosts() const { return m_browserExcludedHosts; }
    Q_INVOKABLE void openBrowserSettings();
    Q_INVOKABLE void refreshBrowser();
    Q_INVOKABLE void getBrowser();
    Q_INVOKABLE void copySignIns(const QString& source, const QString& domain, bool allSites);
    Q_INVOKABLE void forgetSignIns();
    Q_INVOKABLE void removeBrowsingData();
    Q_INVOKABLE void setBrowserPrivacy(
        bool formPredictions, bool crossSiteCookies, bool adblock, const QStringList& excludedHosts);
    void applyBrowser(const QJsonObject& event);
    [[nodiscard]] QVariantMap screenSharing() const { return m_screenSharing; }
    [[nodiscard]] QString screenProblem() const { return m_screenProblem; }
    Q_INVOKABLE void refreshScreenSharing();
    Q_INVOKABLE void shareScreen(bool allowed);
    void applyScreen(const QJsonObject& event);
    Q_INVOKABLE [[nodiscard]] QString current(const QString& sessionId) const;
    Q_INVOKABLE void pick(const QString& sessionId, const QString& key);
    Q_INVOKABLE [[nodiscard]] QStringList sections(const QString& sessionId) const;
    Q_INVOKABLE [[nodiscard]] bool showsSomething(const QString& sessionId) const;
    Q_INVOKABLE [[nodiscard]] QStringList closedSections(const QString& sessionId) const;
    Q_INVOKABLE void close(const QString& sessionId, const QString& section);
    Q_INVOKABLE void show(const QString& sessionId, const QString& section);
    Q_INVOKABLE void open(const QString& sessionId, const QString& section = {});
    Q_INVOKABLE [[nodiscard]] bool showsShelf(const QString& sessionId) const;
    Q_INVOKABLE void showShelf(const QString& sessionId, bool shown);
    Q_INVOKABLE void openBrowser(const QString& sessionId);
    Q_INVOKABLE void openScreen(const QString& sessionId);
    [[nodiscard]] QVariantMap desktopWindows() const;
    Q_INVOKABLE void desktopIntent(const QString& sessionId, const QVariantMap& intent);
    [[nodiscard]] QString controlledSession() const;
    Q_INVOKABLE [[nodiscard]] bool opens(const QString& sessionId) const;
    [[nodiscard]] bool hostsSession(const QString& sessionId) const;
    [[nodiscard]] bool takeChoice(const QString& sessionId, const QString& section);
    [[nodiscard]] bool holds(const QString& sessionId, const QString& key) const;
    Q_INVOKABLE [[nodiscard]] QString shownAt(const QString& sessionId, const QString& link) const;
    Q_INVOKABLE [[nodiscard]] bool isNew(const QString& sessionId, const QString& key) const;
    Q_INVOKABLE [[nodiscard]] bool hasNews(const QString& sessionId) const;
    Q_INVOKABLE void saw(const QString& sessionId, const QString& key);
    QList<News> news(const QString& sessionId);
    Q_INVOKABLE void reveal(const QString& sessionId, const QString& key);
    Q_INVOKABLE void closeCanvas(const QString& sessionId);
    [[nodiscard]] bool isShut(const QString& sessionId) const;
    Q_INVOKABLE void remove(const QString& sessionId, const QString& key);
    Q_INVOKABLE void removeAll(const QString& sessionId);
    Q_INVOKABLE void trash(const QString& sessionId, const QString& key);
    Q_INVOKABLE [[nodiscard]] QString question(const QString& sessionId, const QString& key, const QString& words) const;
    Q_INVOKABLE void follow(const QString& sessionId, const QUrl& link);

    Q_INVOKABLE bool load(const QString& sessionId, const QString& key);
    Q_INVOKABLE [[nodiscard]] QString pageAddress(const QString& sessionId, const QString& key);
    Q_INVOKABLE [[nodiscard]] QString pictureAddress(const QString& sessionId, const QString& key);
    Q_INVOKABLE void saveCopy(const QString& sessionId, const QString& key);
    bool attach(const QString& sessionId, const QUrl& file);
    Q_INVOKABLE void giveFiles(const QString& sessionId, const QString& chooser, const QList<QUrl>& files);
    [[nodiscard]] std::optional<std::pair<QByteArray, QByteArray>> published(const QUrl& address) const;
    [[nodiscard]] std::optional<QByteArray> published(int number) const;
    [[nodiscard]] std::optional<QByteArray> stored(const QString& sessionId, const QString& key) const;

    Q_INVOKABLE void wake(const QString& sessionId);
    Q_INVOKABLE void wakeAsleep(const QString& sessionId);

    void apply(const QJsonObject& event);
    void abandonPending(const QString& message);
    void reset();

    [[nodiscard]] static std::optional<QPointF> browserPoint(
        QPointF point, QSizeF view, QSizeF browser, bool clamped = false);
    [[nodiscard]] static std::optional<QPointF> pointInView(QPointF point, QSizeF view, QSizeF browser);
    [[nodiscard]] static std::optional<ViewerKey> viewerKey(int key);
    [[nodiscard]] static QString about(const QString& place, const QString& words);

signals:
    void changed();
    void desktopChanged();
    void browserChanged();
    void screenSharingChanged();
    void videoChosen(const QString& sessionId, const QString& section);
    void loaded(const QString& sessionId, const QString& key);
    void failed(const QString& sessionId, const QString& key, const QString& message);
    void copyReady(const QString& name, const QByteArray& content);
    void filesGiven(const QString& sessionId, const QString& chooser, const QStringList& keys);
    void problem(const QString& message);
    void linkQuestionRequested(const QString& sessionId, const QUrl& link, const QString& target);
    void linkRefused(const QString& sessionId, const QString& target, const QString& reason);

private:
    struct Shown {
        QString key;
        quint64 changed = 0;
    };
    struct Mark {
        QString key;
        quint64 at = 0;
    };
    struct Reading {
        QString sessionId;
        QString key;
        quint64 revision = 0;
        QByteArray data;
        std::optional<quint64> total;
        int rounds = 0;
        bool copy = false;
    };
    struct Stored {
        quint64 revision = 0;
        QByteArray data;
    };
    struct Published {
        int number = 0;
        QString source;
        quint64 revision = 0;
        QByteArray type;
        QByteArray data;
    };
    struct Giving {
        QString chooser;
        QStringList keys;
        qsizetype waiting;
    };
    struct Desktop {
        QString incarnation;
        quint64 revision = 0;
        quint64 reading = 0;
        quint64 retried = 0;
        QVariantMap state;
    };
    enum class Asked { Read, Act, Wake, Remove, Attach, Give, Desktop, DesktopRead };
    struct Request {
        Asked asked;
        QString sessionId;
        QString key;
        qint64 sent = 0;
        std::shared_ptr<Giving> giving = {};
        qsizetype position = 0;
    };

    CommandDispatcher& m_commands;
    SessionCatalogModel& m_sessions;
    int m_revision = 0;
    QHash<QString, QHash<QString, quint64>> m_marks;
    QHash<QString, quint64> m_firstSeen;
    QHash<QString, quint64> m_sequences;
    QHash<QString, Desktop> m_desktops;
    QHash<QString, QString> m_picks;
    QHash<QString, QString> m_lastFiles;
    QHash<QString, QHash<QString, quint64>> m_closed;
    QHash<QString, quint64> m_opened;
    QHash<QString, quint64> m_noticed;
    QSet<QString> m_shut;
    quint64 m_started = 0;
    QHash<QString, QString> m_opening;
    QHash<QString, QString> m_chosen;
    QSet<QString> m_shelves;
    QSet<QString> m_woken;
    QHash<QString, Stored> m_stored;
    QStringList m_storedOrder;
    QHash<QString, Reading> m_readings;
    QHash<QString, Request> m_requests;
    bool m_browserKnown = false;
    QStringList m_browserSources;
    int m_browserSites = 0;
    QString m_browserEngine;
    int m_browserGetting = -1;
    bool m_browserFormPredictions = false;
    bool m_browserCrossSiteCookies = false;
    bool m_browserAdblock = true;
    QStringList m_browserExcludedHosts;
    std::optional<QString> m_browserChecked;
    QString m_browserStatusRequest;
    QString m_browserStepRequest;
    QString m_browserWork;
    QVariantMap m_browserDone;
    QString m_browserProblem;
    QList<Published> m_published;
    int m_publishedCount = 0;
    QVariantMap m_screenSharing;
    QString m_screenProblem;
    QHash<QString, QString> m_screenRequests;

    [[nodiscard]] QList<Shown> shown(const QString& sessionId) const;
    [[nodiscard]] std::optional<Mark> mark(const QString& sessionId, const QString& name) const;
    [[nodiscard]] QStringList present(const QString& sessionId) const;
    [[nodiscard]] quint64 changedOf(const QString& sessionId, const QString& section) const;
    [[nodiscard]] static QString sectionOf(const QString& key);
    [[nodiscard]] QVariantMap item(const QString& sessionId, const QString& key) const;
    [[nodiscard]] int publish(const QString& sessionId, const QString& key);
    void observe();
    void readDesktop(const QString& id, Desktop& desktop);
    void retryDesktop(const QString& id, Desktop& desktop, const QString& error);
    void display(const QString& sessionId, const QString& section);
    void choose(const QString& sessionId, const QString& section);
    void expect(const QString& sessionId, const QString& section);
    [[nodiscard]] bool showsScreen(const QString& sessionId) const;
    void settle(const QString& sessionId);
    void touch();
    bool attach(const QUrl& file, const Request& request);
    void gave(const Request& request, const QString& key);
    void askBrowserStatus();
    void askScreen(const QString& type, QJsonObject fields = {});
    void act(const QString& sessionId, const QVariantMap& action);
    void browserStep(const QString& key, const QString& type, QJsonObject fields = {});
    void read(const QString& sessionId, const QString& key, bool copy);
    void askPart(const QString& id);
    void receivePart(const Request& request, const QJsonObject& answer);
    void endReading(const QString& id, const QString& failure);
    void store(const QString& id, quint64 revision, QByteArray data);
    [[nodiscard]] QString ask(Asked asked, const QString& sessionId, QJsonObject request, const QString& key = {});
    [[nodiscard]] static QString storedId(const QString& sessionId, const QString& key);
};
}
