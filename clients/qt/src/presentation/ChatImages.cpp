#include "presentation/ChatImages.hpp"
#include "presentation/SessionChat.hpp"

#include <QCache>
#include <QImage>
#include <QImageIOHandler>
#include <QImageReader>
#include <QMutex>
#include <QMutexLocker>
#include <QPainter>
#include <QPainterPath>
#include <QQuickImageResponse>
#include <QQuickTextureFactory>
#include <QThreadPool>
#include <QUrlQuery>

#include <algorithm>
#include <atomic>
#include <optional>
#include <utility>

namespace kodosi {

// The small copies that the chats showed last, as they showed them, so that a picture that scrolls
// back into view shows at once.
class DecodedPictures {
public:
    [[nodiscard]] std::optional<QImage> find(const QString& key)
    {
        const QMutexLocker locked(&m_mutex);
        if (const auto* image = m_images.object(key))
            return *image;
        return std::nullopt;
    }
    void keep(const QString& key, const QImage& image)
    {
        const QMutexLocker locked(&m_mutex);
        m_images.insert(key, new QImage(image), image.sizeInBytes());
    }

private:
    QMutex m_mutex;
    QCache<QString, QImage> m_images { qsizetype(32) << 20 };
};

namespace {

struct AskedPicture {
    QString sessionId;
    QString name;
    bool smallCopy = false;
    QSize size;
    std::optional<qreal> corner;

    [[nodiscard]] QString key() const
    {
        return QStringLiteral("%1/%2/%3x%4/%5")
            .arg(name, smallCopy ? QStringLiteral("small") : QStringLiteral("full"))
            .arg(size.width())
            .arg(size.height())
            .arg(corner ? QString::number(*corner) : QStringLiteral("fit"));
    }
};

std::optional<AskedPicture> askedPicture(const QString& id, const QSize& size)
{
    const auto query = id.indexOf(u'?');
    const auto parts = (query < 0 ? id : id.first(query)).split(u'/');
    if (parts.size() != 3 || parts.at(0).isEmpty() || parts.at(2).isEmpty()
        || (parts.at(1) != QStringLiteral("small") && parts.at(1) != QStringLiteral("full")))
        return std::nullopt;
    AskedPicture asked { .sessionId = parts.at(0), .name = parts.at(2), .smallCopy = parts.at(1) == QStringLiteral("small"),
        .size = size, .corner = std::nullopt };
    if (query >= 0) {
        bool number = false;
        const auto corner = QUrlQuery(id.sliced(query + 1)).queryItemValue(QStringLiteral("corner")).toDouble(&number);
        if (number && corner >= 0)
            asked.corner = std::min(corner, 0.5);
    }
    return asked;
}

// Clears the corners of `picture` outside a rounded rectangle of `radius`, in its own pixels, since
// a whole picture can be large.
void roundCorners(QImage& picture, qreal radius)
{
    picture.convertTo(QImage::Format_ARGB32_Premultiplied);
    const QRectF area(picture.rect());
    QPainterPath corners;
    corners.setFillRule(Qt::OddEvenFill);
    corners.addRect(area);
    corners.addRoundedRect(area, radius, radius);
    QPainter painter(&picture);
    painter.setRenderHint(QPainter::Antialiasing);
    painter.setCompositionMode(QPainter::CompositionMode_DestinationOut);
    painter.fillPath(corners, Qt::black);
}

// The picture of `file` for a frame of `size` pixels, read no larger than the frame needs and never
// larger than the picture is: all of it within the frame, or, with a corner, its middle filling the
// frame.
QImage readPicture(const QString& file, const QSize& size, std::optional<qreal> corner)
{
    QImageReader reader(file);
    reader.setAutoTransform(true);
    const auto stored = reader.size();
    // The reader scales the picture as its file keeps it, before it turns it upright.
    const bool turned = reader.transformation().testFlag(QImageIOHandler::TransformationRotate90);
    const auto upright = turned ? stored.transposed() : stored;
    const bool framed = !size.isEmpty();
    if (framed && !upright.isEmpty()) {
        const auto needed = upright.scaled(size, corner ? Qt::KeepAspectRatioByExpanding : Qt::KeepAspectRatio);
        if (!needed.isEmpty() && needed.width() < upright.width())
            reader.setScaledSize(turned ? needed.transposed() : needed);
    }
    auto picture = reader.read();
    if (picture.isNull() || !corner || !framed)
        return picture;
    const auto middle = size.scaled(picture.size(), Qt::KeepAspectRatio);
    if (middle.isEmpty())
        return picture;
    if (middle != picture.size())
        picture = picture.copy(QRect(QPoint((picture.width() - middle.width()) / 2, (picture.height() - middle.height()) / 2), middle));
    if (*corner > 0)
        roundCorners(picture, *corner * std::min(middle.width(), middle.height()));
    return picture;
}

class ChatImageResponse final : public QQuickImageResponse {
public:
    // The last act of the response, which the engine deletes after it, also once it cancelled it.
    void give(QImage picture)
    {
        m_picture = std::move(picture);
        emit finished();
    }
    // The engine cancels on its own thread when no view waits for the picture anymore, as when a
    // picture scrolls away or the viewer closes, so that the picture is neither asked for nor read.
    void cancel() override { m_cancelled = true; }
    [[nodiscard]] bool cancelled() const { return m_cancelled; }
    [[nodiscard]] QQuickTextureFactory* textureFactory() const override
    {
        return m_picture.isNull() ? nullptr : QQuickTextureFactory::textureFactoryForImage(m_picture);
    }
    [[nodiscard]] QString errorString() const override
    {
        return m_picture.isNull() ? QStringLiteral("The chat did not give this picture.") : QString {};
    }

private:
    QImage m_picture;
    std::atomic_bool m_cancelled { false };
};

}

ChatImages::ChatImages(SessionChats& chats)
    : m_chats(chats)
    , m_decoded(std::make_shared<DecodedPictures>())
{
}

ChatImages::~ChatImages() = default;

QQuickImageResponse* ChatImages::requestImageResponse(const QString& id, const QSize& requestedSize)
{
    auto* response = new ChatImageResponse;
    const auto asked = askedPicture(id, requestedSize);
    if (!asked) {
        response->give({});
        return response;
    }
    if (auto kept = m_decoded->find(asked->key())) {
        response->give(*std::move(kept));
        return response;
    }
    // The engine asks on its own thread, and the chats answer on the GUI thread.
    QMetaObject::invokeMethod(&m_chats, [chats = &m_chats, asked = *asked, response, decoded = m_decoded] {
        if (response->cancelled()) {
            response->give({});
            return;
        }
        chats->pictureFile(asked.sessionId, asked.name, asked.smallCopy, [asked, response, decoded](const QString& file) {
            if (file.isEmpty() || response->cancelled()) {
                response->give({});
                return;
            }
            QThreadPool::globalInstance()->start([asked, response, decoded, file] {
                if (response->cancelled()) {
                    response->give({});
                    return;
                }
                auto picture = readPicture(file, asked.size, asked.corner);
                if (!picture.isNull() && asked.smallCopy)
                    decoded->keep(asked.key(), picture);
                response->give(std::move(picture));
            });
        });
    }, Qt::QueuedConnection);
    return response;
}

}
