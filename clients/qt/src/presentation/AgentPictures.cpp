#include "presentation/AgentPictures.hpp"

#include <QBuffer>
#include <QColorSpace>
#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QImage>
#include <QImageReader>
#include <QImageWriter>
#include <QMimeData>
#include <QTemporaryDir>
#include <QThreadPool>
#include <QUuid>

#include <kodosi_runtime.h>

#include <algorithm>
#include <cstdint>

namespace kodosi {
namespace {

// The picture without the words that its file kept beside it, such as where a photo was taken.
QImage bare(const QImage& picture)
{
    auto clean = QImage(picture.constBits(), picture.width(), picture.height(), picture.bytesPerLine(), picture.format()).copy();
    clean.setColorTable(picture.colorTable());
    clean.setColorSpace(picture.colorSpace());
    return clean;
}

// Whether every pixel covers what is behind it.
bool covers(const QImage& picture)
{
    const auto pixels = picture.convertToFormat(QImage::Format_ARGB32);
    for (int y = 0; y < pixels.height(); ++y) {
        const auto* row = reinterpret_cast<const QRgb*>(pixels.constScanLine(y));
        if (!std::all_of(row, row + pixels.width(), [](QRgb pixel) { return qAlpha(pixel) == 255; }))
            return false;
    }
    return true;
}

}

QByteArray pngBytes(const QImage& image)
{
    QByteArray bytes;
    QBuffer buffer(&bytes);
    buffer.open(QIODevice::WriteOnly);
    image.save(&buffer, "PNG");
    return bytes;
}

PictureSource pictureIn(const QMimeData& mime)
{
    QByteArray picture;
    for (const auto* type : { "image/png", "image/jpeg", "image/gif", "image/webp" }) {
        picture = mime.data(QString::fromLatin1(type));
        if (!picture.isEmpty())
            break;
    }
    const auto image = picture.isEmpty() && mime.hasImage() ? qvariant_cast<QImage>(mime.imageData()) : QImage();
    if (picture.isEmpty() && image.isNull())
        return {};
    return [picture, image]() -> std::unique_ptr<QIODevice> {
        auto source = std::make_unique<QBuffer>();
        source->setData(picture.isEmpty() ? pngBytes(image) : picture);
        source->open(QIODevice::ReadOnly);
        return source;
    };
}

QString agentPictureFile()
{
    static const QTemporaryDir folder(QDir::tempPath() + QStringLiteral("/kodosi-pictures-XXXXXX"));
    return folder.filePath(QStringLiteral("picture-") + QUuid::createUuidV7().toString(QUuid::WithoutBraces));
}

// The runtime's rule decides whether the picture goes as it is, or is encoded again upright,
// without the metadata of the original, with its longest side as long as the rule says: as a JPEG,
// or as a PNG when pixels of it let something through, and smaller until it fits the bytes that
// the runtime keeps for one picture.
std::optional<qint64> readyPicture(QIODevice& source, const QString& file)
{
    const auto head = source.peek(KODOSI_PICTURE_HEAD_BYTES);
    const auto length = source.size();
    QImageReader reader(&source);
    reader.setAutoTransform(true);
    const auto size = reader.size();
    // Without its plugin Qt reads no WebP, which goes to the agents as it is when the rule lets it.
    const auto side = kodosi_picture_side(reinterpret_cast<const std::uint8_t*>(head.constData()),
        static_cast<std::uintptr_t>(head.size()), size.isValid() ? static_cast<std::uint32_t>(size.width()) : 0,
        size.isValid() ? static_cast<std::uint32_t>(size.height()) : 0, static_cast<std::uint64_t>(length));
    QFile out(file);
    if (side == 0) {
        source.seek(0);
        const auto bytes = source.readAll();
        if (!out.open(QIODevice::WriteOnly) || out.write(bytes) != bytes.size())
            return std::nullopt;
        return bytes.size();
    }
    if (!size.isValid())
        return std::nullopt;
    const auto longest = static_cast<int>(side);
    reader.setScaledSize(size.scaled(longest, longest, Qt::KeepAspectRatio));
    auto picture = reader.read();
    if (picture.isNull())
        return std::nullopt;
    auto png = picture.hasAlphaChannel();
    while (true) {
        QByteArray encoded;
        QBuffer buffer(&encoded);
        buffer.open(QIODevice::WriteOnly);
        QImageWriter writer(&buffer, png ? "png" : "jpeg");
        if (!png)
            writer.setQuality(KODOSI_PICTURE_QUALITY);
        if (!writer.write(bare(picture)))
            return std::nullopt;
        if (encoded.size() <= KODOSI_PICTURE_MAX_BYTES || std::min(picture.width(), picture.height()) < 4) {
            if (!out.open(QIODevice::WriteOnly) || out.write(encoded) != encoded.size())
                return std::nullopt;
            return encoded.size();
        }
        if (png && covers(picture))
            png = false;
        else
            picture = picture.scaled(picture.width() * 3 / 4, picture.height() * 3 / 4, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
    }
}

void removePictureFiles(QStringList files)
{
    QThreadPool::globalInstance()->start([files = std::move(files)] {
        for (const auto& file : files)
            QFile::remove(file);
    });
}

QString unreadablePicture()
{
    return QCoreApplication::translate("kodosi::AgentPictures", "Kodosi cannot read this picture.");
}

QString unreadableFile()
{
    return QCoreApplication::translate("kodosi::AgentPictures", "Kodosi cannot read this file.");
}

}
