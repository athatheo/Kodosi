#pragma once

#include <QByteArray>
#include <QIODevice>
#include <QString>
#include <QStringList>

#include <functional>
#include <memory>
#include <optional>

class QImage;
class QMimeData;

namespace kodosi {

using PictureSource = std::function<std::unique_ptr<QIODevice>()>;

[[nodiscard]] PictureSource pictureIn(const QMimeData& mime);

[[nodiscard]] QString agentPictureFile();

[[nodiscard]] std::optional<qint64> readyPicture(QIODevice& source, const QString& file);

void removePictureFiles(QStringList files);

[[nodiscard]] QByteArray pngBytes(const QImage& image);

[[nodiscard]] QByteArray inkPicture(const QString& encoded);

[[nodiscard]] QString unreadablePicture();

[[nodiscard]] QString unreadableFile();

}
