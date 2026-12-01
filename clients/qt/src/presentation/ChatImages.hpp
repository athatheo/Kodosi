#pragma once

#include <QQuickAsyncImageProvider>

#include <memory>

namespace kodosi {
class SessionChats;
class DecodedPictures;

// Serves the pictures of the chats as image://chat/<session>/<small|full>/<name>, read from the
// runtime's file at the size that a view asks for, off the GUI thread. With `?corner=<ratio>`, a
// picture fills that size with its middle and rounds its corners by the ratio of its shorter side,
// since Qt Quick clips no picture to a round shape.
class ChatImages final : public QQuickAsyncImageProvider {
public:
    explicit ChatImages(SessionChats& chats);
    ~ChatImages() override;

    QQuickImageResponse* requestImageResponse(const QString& id, const QSize& requestedSize) override;

private:
    SessionChats& m_chats;
    // Outlives the provider while a picture is still read for it.
    std::shared_ptr<DecodedPictures> m_decoded;
};

}
