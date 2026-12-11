#pragma once

#include <QQuickAsyncImageProvider>

#include <memory>

namespace kodosi {
class SessionChats;
class DecodedPictures;

class ChatImages final : public QQuickAsyncImageProvider {
public:
    explicit ChatImages(SessionChats& chats);
    ~ChatImages() override;

    void clear();
    QQuickImageResponse* requestImageResponse(const QString& id, const QSize& requestedSize) override;

private:
    SessionChats& m_chats;
    std::shared_ptr<DecodedPictures> m_decoded;
};

}
