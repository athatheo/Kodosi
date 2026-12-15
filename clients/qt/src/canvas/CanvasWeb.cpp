#include "canvas/CanvasWeb.hpp"
#include "presentation/CanvasModel.hpp"

#include <QBuffer>
#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QHash>
#include <QQmlEngine>
#include <QtWebEngineCore/QWebEngineUrlRequestInfo>
#include <QtWebEngineCore/QWebEngineUrlRequestInterceptor>
#include <QtWebEngineCore/QWebEngineUrlRequestJob>
#include <QtWebEngineCore/QWebEngineUrlScheme>
#include <QtWebEngineCore/QWebEngineUrlSchemeHandler>
#include <QtWebEngineQuick/QQuickWebEngineDownloadRequest>

#include <algorithm>
#include <array>

#ifdef Q_OS_LINUX
#include <cerrno>
#include <cstring>
#include <fcntl.h>
#include <sched.h>
#include <string>
#include <sys/wait.h>
#include <unistd.h>
#endif

namespace kodosi {
namespace {
#ifdef Q_OS_LINUX
// Chromium aborts the process when its sandbox cannot start, so this mirrors its user-namespace probe.
bool sandboxed()
{
    if (geteuid() == 0)
        return false;
    const auto users = std::to_string(getuid()) + ' ' + std::to_string(getuid()) + " 1";
    const auto groups = std::to_string(getgid()) + ' ' + std::to_string(getgid()) + " 1";
    const pid_t child = fork();
    if (child < 0)
        return false;
    if (child == 0) {
        const auto put = [](const char* path, const char* text) {
            const auto size = static_cast<ssize_t>(std::strlen(text));
            const int file = open(path, O_WRONLY | O_CLOEXEC);
            const bool written = file >= 0 && write(file, text, static_cast<size_t>(size)) == size;
            if (file >= 0)
                close(file);
            return written;
        };
        const bool made = unshare(CLONE_NEWUSER) == 0 && put("/proc/self/setgroups", "deny")
            && put("/proc/self/uid_map", users.c_str()) && put("/proc/self/gid_map", groups.c_str())
            && unshare(CLONE_NEWUSER) == 0;
        _exit(made ? 0 : 1);
    }
    int status = 0;
    while (waitpid(child, &status, 0) < 0) {
        if (errno != EINTR)
            return false;
    }
    return WIFEXITED(status) && WEXITSTATUS(status) == 0;
}
#else
bool sandboxed()
{
    return true;
}
#endif

struct Bundle {
    QByteArray scheme;
    QString folder;
    QByteArray policy;
};
const std::array bundles {
    Bundle { QByteArrayLiteral("kodosi-document"), QStringLiteral("DocumentViews"),
        QByteArrayLiteral("default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; "
                          "style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; "
                          "connect-src 'self'; form-action 'none'; base-uri 'none'") },
    Bundle { QByteArrayLiteral("kodosi-notes"), QStringLiteral("NotesViews"),
        QByteArrayLiteral("default-src 'none'; script-src 'self'; worker-src 'self'; style-src 'self' 'unsafe-inline'; "
                          "img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; form-action 'none'; "
                          "base-uri 'none'") },
};
const auto scheme = QByteArrayLiteral("kodosi-canvas");
const auto policy = QByteArrayLiteral(
    "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; "
    "font-src data:; media-src data: blob:; form-action 'none'; base-uri 'none'");

class PageHandler final : public QWebEngineUrlSchemeHandler {
public:
    PageHandler(CanvasModel& canvas, QObject* parent)
        : QWebEngineUrlSchemeHandler(parent)
        , m_canvas(canvas)
    {
    }

    void requestStarted(QWebEngineUrlRequestJob* job) override
    {
        const auto page = job->requestMethod() == QByteArrayLiteral("GET") ? m_canvas.published(job->requestUrl())
                                                                           : std::nullopt;
        if (!page) {
            job->fail(QWebEngineUrlRequestJob::UrlNotFound);
            return;
        }
        QMultiMap<QByteArray, QByteArray> headers { { QByteArrayLiteral("Cache-Control"), QByteArrayLiteral("no-store") } };
        if (page->first.startsWith("text/html"))
            headers.insert(QByteArrayLiteral("Content-Security-Policy"), policy);
        job->setAdditionalResponseHeaders(headers);
        auto* content = new QBuffer(job);
        content->setData(page->second);
        job->reply(page->first, content);
    }

private:
    CanvasModel& m_canvas;
};

class ViewHandler final : public QWebEngineUrlSchemeHandler {
public:
    ViewHandler(const Bundle& bundle, QObject* parent)
        : QWebEngineUrlSchemeHandler(parent)
        , m_root(QCoreApplication::applicationDirPath() + u'/' + bundle.folder)
        , m_policy(bundle.policy)
    {
    }

    void requestStarted(QWebEngineUrlRequestJob* job) override
    {
        const auto url = job->requestUrl();
        const auto path = QDir::cleanPath(m_root.filePath(url.path().mid(1)));
        if (job->requestMethod() != QByteArrayLiteral("GET") || !path.startsWith(m_root.path() + u'/')) {
            job->fail(QWebEngineUrlRequestJob::UrlNotFound);
            return;
        }
        const bool font = url.path() == QStringLiteral("/fonts/") + url.fileName() && path.endsWith(QStringLiteral(".otf"));
        auto* file = new QFile(font ? QStringLiteral(":/kodosi/fonts/KodosiNF-") + url.fileName() : path, job);
        if (!file->open(QIODevice::ReadOnly)) {
            job->fail(QWebEngineUrlRequestJob::UrlNotFound);
            return;
        }
        job->setAdditionalResponseHeaders({ { QByteArrayLiteral("Content-Security-Policy"), m_policy } });
        job->reply(typeOf(path), file);
    }

private:
    static QByteArray typeOf(const QString& path)
    {
        static const QHash<QString, QByteArray> types {
            { QStringLiteral("html"), QByteArrayLiteral("text/html; charset=utf-8") },
            { QStringLiteral("js"), QByteArrayLiteral("text/javascript") },
            { QStringLiteral("mjs"), QByteArrayLiteral("text/javascript") },
            { QStringLiteral("css"), QByteArrayLiteral("text/css") },
            { QStringLiteral("wasm"), QByteArrayLiteral("application/wasm") },
            { QStringLiteral("json"), QByteArrayLiteral("application/json") },
            { QStringLiteral("svg"), QByteArrayLiteral("image/svg+xml") },
            { QStringLiteral("woff2"), QByteArrayLiteral("font/woff2") },
            { QStringLiteral("otf"), QByteArrayLiteral("font/otf") },
        };
        return types.value(QFileInfo(path).suffix(), QByteArrayLiteral("application/octet-stream"));
    }

    QDir m_root;
    QByteArray m_policy;
};

class RequestGuard final : public QWebEngineUrlRequestInterceptor {
public:
    using QWebEngineUrlRequestInterceptor::QWebEngineUrlRequestInterceptor;

    void interceptRequest(QWebEngineUrlRequestInfo& info) override
    {
        const auto place = info.requestUrl().scheme().toLatin1();
        const bool bundled = std::ranges::find(bundles, place, &Bundle::scheme) != bundles.end();
        info.block(place != scheme && !bundled && place != "data" && place != "blob" && place != "about"
            && place != "chrome" && place != "chrome-extension" && place != "qrc");
    }
};

void guard(QQuickWebEngineProfile* profile)
{
    profile->setUrlRequestInterceptor(new RequestGuard(profile));
    QObject::connect(profile, &QQuickWebEngineProfile::downloadRequested, profile,
        [](QQuickWebEngineDownloadRequest* download) { download->cancel(); });
}
}

CanvasWeb::CanvasWeb(CanvasModel& canvas, QObject* parent)
    : QObject(parent)
    , m_canvas(canvas)
    , m_available(sandboxed())
{
}

void CanvasWeb::registerScheme()
{
    QWebEngineUrlScheme page(scheme);
    page.setSyntax(QWebEngineUrlScheme::Syntax::Host);
    page.setFlags(QWebEngineUrlScheme::SecureScheme);
    QWebEngineUrlScheme::registerScheme(page);
    for (const auto& bundle : bundles) {
        QWebEngineUrlScheme view(bundle.scheme);
        view.setSyntax(QWebEngineUrlScheme::Syntax::Host);
        view.setFlags(QWebEngineUrlScheme::SecureScheme | QWebEngineUrlScheme::CorsEnabled
            | QWebEngineUrlScheme::FetchApiAllowed);
        QWebEngineUrlScheme::registerScheme(view);
    }
}

QQuickWebEngineProfile* CanvasWeb::viewProfile()
{
    if (m_viewProfile)
        return m_viewProfile;
    m_viewProfile = QQuickWebEngineProfile::defaultProfile();
    for (const auto& bundle : bundles)
        m_viewProfile->installUrlSchemeHandler(bundle.scheme, new ViewHandler(bundle, m_viewProfile));
    guard(m_viewProfile);
    return m_viewProfile;
}

QQuickWebEngineProfile* CanvasWeb::pageProfile(QObject* view)
{
    auto* profile = new QQuickWebEngineProfile(view);
    QQmlEngine::setObjectOwnership(profile, QQmlEngine::CppOwnership);
    profile->installUrlSchemeHandler(scheme, new PageHandler(m_canvas, profile));
    guard(profile);
    return profile;
}
}
