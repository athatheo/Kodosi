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

// Opens the bytes of a picture off the GUI thread, or gives nothing when it cannot.
using PictureSource = std::function<std::unique_ptr<QIODevice>()>;

// The picture that a copy holds as the bytes of a picture or as an image, or no source when it
// holds none. Reads the copy on the GUI thread.
[[nodiscard]] PictureSource pictureIn(const QMimeData& mime);

// A new file for a picture that goes to an agent. The files go when the app quits.
[[nodiscard]] QString agentPictureFile();

// Writes the picture of `source` to `file` as the runtime's rule for every app has it go to an
// agent, from a chat message or a paste into a terminal, and gives its bytes, or nothing when this
// computer cannot read it. Runs off the GUI thread.
[[nodiscard]] std::optional<qint64> readyPicture(QIODevice& source, const QString& file);

void removePictureFiles(QStringList files);

[[nodiscard]] QByteArray pngBytes(const QImage& image);

[[nodiscard]] QString unreadablePicture();

[[nodiscard]] QString unreadableFile();

}
