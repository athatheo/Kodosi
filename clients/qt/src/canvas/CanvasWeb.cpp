#include "canvas/CanvasWeb.hpp"
#include "presentation/canvas/CanvasFiles.hpp"

#include <QBuffer>
#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QHash>
#include <QMultiMap>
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

using namespace Qt::StringLiterals;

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
    // When empty the policy must come from the bundle.
    QByteArray policy;
};
const Bundle codeBundle { "kodosi-code"_ba, u"CodeViews"_s, {} };
const std::array bundles {
    Bundle { "kodosi-document"_ba, u"DocumentViews"_s, {} },
    Bundle { "kodosi-notes"_ba, u"NotesViews"_s,
        "default-src 'none'; script-src 'self'; worker-src 'self'; style-src 'self' 'unsafe-inline'; "
                          "img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; form-action 'none'; "
                          "base-uri 'none'"_ba },
};
const auto scheme = "kodosi-canvas"_ba;
const auto policy = QByteArrayLiteral(
    "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; "
    "font-src data:; media-src data: blob:; form-action 'none'; base-uri 'none'");

class PageHandler final : public QWebEngineUrlSchemeHandler {
public:
    PageHandler(CanvasFiles& files, QObject* parent)
        : QWebEngineUrlSchemeHandler(parent)
        , m_files(files)
    {
    }

    void requestStarted(QWebEngineUrlRequestJob* job) override
    {
        const auto page = job->requestMethod() == "GET"_ba ? m_files.published(job->requestUrl())
                                                                           : std::nullopt;
        if (!page) {
            job->fail(QWebEngineUrlRequestJob::UrlNotFound);
            return;
        }
        QMultiMap<QByteArray, QByteArray> headers { { "Cache-Control"_ba, "no-store"_ba } };
        if (page->first.startsWith("text/html"))
            headers.insert("Content-Security-Policy"_ba, policy);
        job->setAdditionalResponseHeaders(headers);
        auto* content = new QBuffer(job);
        content->setData(page->second);
        job->reply(page->first, content);
    }

private:
    CanvasFiles& m_files;
};

class ViewHandler final : public QWebEngineUrlSchemeHandler {
public:
    ViewHandler(const Bundle& bundle, QObject* parent)
        : QWebEngineUrlSchemeHandler(parent)
        , m_root(QCoreApplication::applicationDirPath() + u'/' + bundle.folder)
        , m_policy(bundle.policy.isEmpty() ? policyIn(m_root) : bundle.policy)
    {
    }

    void requestStarted(QWebEngineUrlRequestJob* job) override
    {
        const auto url = job->requestUrl();
        const auto path = QDir::cleanPath(m_root.filePath(url.path().mid(1)));
        // Without its rule no page is served.
        if (m_policy.isEmpty() || job->requestMethod() != "GET"_ba || !path.startsWith(m_root.path() + u'/')) {
            job->fail(QWebEngineUrlRequestJob::UrlNotFound);
            return;
        }
        const bool font = url.path() == "/fonts/"_L1 + url.fileName() && path.endsWith(".otf"_L1);
        if (url.scheme().toLatin1() == codeBundle.scheme) {
            const auto directory = m_root.canonicalPath();
            // App fonts live in Qt resources outside the directory of the bundle.
            if (url.authority() != "view"_L1 || directory.isEmpty()
                || (!font && !QFileInfo(path).canonicalFilePath().startsWith(directory + u'/'))) {
                job->fail(QWebEngineUrlRequestJob::UrlNotFound);
                return;
            }
        }
        auto* file = new QFile(font ? u":/kodosi/fonts/KodosiNF-"_s + url.fileName() : path, job);
        if (!file->open(QIODevice::ReadOnly)) {
            job->fail(QWebEngineUrlRequestJob::UrlNotFound);
            return;
        }
        job->setAdditionalResponseHeaders({ { "Content-Security-Policy"_ba, m_policy } });
        job->reply(typeOf(path), file);
    }

private:
    static QByteArray policyIn(const QDir& folder)
    {
        QFile file(folder.filePath(u"content-security-policy.txt"_s));
        return file.open(QIODevice::ReadOnly) ? file.readAll().trimmed() : QByteArray();
    }

    static QByteArray typeOf(const QString& path)
    {
        static const QHash<QString, QByteArray> types {
            { u"html"_s, "text/html; charset=utf-8"_ba },
            { u"js"_s, "text/javascript"_ba },
            { u"mjs"_s, "text/javascript"_ba },
            { u"css"_s, "text/css"_ba },
            { u"wasm"_s, "application/wasm"_ba },
            { u"json"_s, "application/json"_ba },
            { u"svg"_s, "image/svg+xml"_ba },
            { u"woff2"_s, "font/woff2"_ba },
            { u"otf"_s, "font/otf"_ba },
            { u"ttf"_s, "font/ttf"_ba },
        };
        return types.value(QFileInfo(path).suffix(), "application/octet-stream"_ba);
    }

    QDir m_root;
    QByteArray m_policy;
};

class RequestGuard final : public QWebEngineUrlRequestInterceptor {
public:
    RequestGuard(QObject* parent, bool code)
        : QWebEngineUrlRequestInterceptor(parent)
        , m_code(code)
    {
    }

    void interceptRequest(QWebEngineUrlRequestInfo& info) override
    {
        const auto place = info.requestUrl().scheme().toLatin1();
        if (m_code) {
            info.block(place != codeBundle.scheme && place != "data" && place != "about");
            return;
        }
        const bool bundled = std::ranges::find(bundles, place, &Bundle::scheme) != bundles.end();
        info.block(place != scheme && !bundled && place != "data" && place != "blob" && place != "about"
            && place != "chrome" && place != "chrome-extension" && place != "qrc");
    }

private:
    const bool m_code;
};

void guard(QQuickWebEngineProfile* profile, bool code = false)
{
    profile->setUrlRequestInterceptor(new RequestGuard(profile, code));
    QObject::connect(profile, &QQuickWebEngineProfile::downloadRequested, profile,
        [](QQuickWebEngineDownloadRequest* download) { download->cancel(); });
}
}

CanvasWeb::CanvasWeb(CanvasFiles& files, QObject* parent)
    : QObject(parent)
    , m_files(files)
    , m_available(sandboxed())
{
}

void CanvasWeb::registerScheme()
{
    QWebEngineUrlScheme page(scheme);
    page.setSyntax(QWebEngineUrlScheme::Syntax::Host);
    page.setFlags(QWebEngineUrlScheme::SecureScheme);
    QWebEngineUrlScheme::registerScheme(page);
    const auto registerView = [](const Bundle& bundle) {
        QWebEngineUrlScheme view(bundle.scheme);
        view.setSyntax(QWebEngineUrlScheme::Syntax::Host);
        view.setFlags(QWebEngineUrlScheme::SecureScheme | QWebEngineUrlScheme::CorsEnabled
            | QWebEngineUrlScheme::FetchApiAllowed);
        QWebEngineUrlScheme::registerScheme(view);
    };
    registerView(codeBundle);
    for (const auto& bundle : bundles)
        registerView(bundle);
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

bool CanvasWeb::prepareCode(QQuickWebEngineProfile* profile)
{
    if (!m_available || !profile || !profile->isOffTheRecord() || profile == QQuickWebEngineProfile::defaultProfile())
        return false;
    profile->installUrlSchemeHandler(codeBundle.scheme, new ViewHandler(codeBundle, profile));
    guard(profile, true);
    return true;
}

bool CanvasWeb::preparePage(QQuickWebEngineProfile* profile)
{
    if (!profile || !profile->isOffTheRecord() || profile == QQuickWebEngineProfile::defaultProfile())
        return false;
    profile->installUrlSchemeHandler(scheme, new PageHandler(m_files, profile));
    guard(profile);
    return true;
}
}
