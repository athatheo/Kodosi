#pragma once

#include <QRectF>
#include <QSGGeometryNode>

#include <memory>

class QRhi;
class QRhiResourceUpdateBatch;
class QRhiTexture;

namespace kodosi {
class VideoFrame;

class VideoPlanes {
public:
    virtual ~VideoPlanes() = default;
    virtual bool take(QRhi& rhi, QRhiResourceUpdateBatch& updates, std::shared_ptr<const VideoFrame> frame) = 0;
    [[nodiscard]] virtual QRhiTexture* luma() const = 0;
    [[nodiscard]] virtual QRhiTexture* chroma() const = 0;
};

std::unique_ptr<VideoPlanes> gpuPlanes(QRhi& rhi);

class VideoNode final : public QSGGeometryNode {
public:
    VideoNode();
    void show(std::shared_ptr<const VideoFrame> frame, const QRectF& rect, float rest);

private:
    QRectF m_rect;
};
}
