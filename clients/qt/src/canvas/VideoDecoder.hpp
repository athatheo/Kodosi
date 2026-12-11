#pragma once

#include <QByteArray>
#include <QByteArrayView>
#include <QLoggingCategory>
#include <QSize>
#include <QtGlobal>

#include <atomic>
#include <chrono>
#include <expected>
#include <memory>
#include <optional>

extern "C" {
struct AVBufferRef;
struct AVCodecContext;
struct AVFrame;
struct AVPacket;
}

Q_DECLARE_LOGGING_CATEGORY(kodosiVideo)

namespace kodosi {

enum class VideoCodec : quint8 { H264 = 0, Hevc = 1 };

class VideoFrame {
public:
    explicit VideoFrame(AVFrame* frame);
    ~VideoFrame();
    VideoFrame(const VideoFrame&) = delete;
    VideoFrame& operator=(const VideoFrame&) = delete;

    [[nodiscard]] const AVFrame* av() const { return m_frame; }
    [[nodiscard]] QSize size() const;
    [[nodiscard]] bool onGpu() const;

private:
    AVFrame* m_frame;
};

std::shared_ptr<const VideoFrame> inMemory(const std::shared_ptr<const VideoFrame>& frame);

struct VideoGpu {
    VideoGpu() = default;
    ~VideoGpu();
    VideoGpu(const VideoGpu&) = delete;
    VideoGpu& operator=(const VideoGpu&) = delete;

    [[nodiscard]] bool decodes(VideoCodec codec) const
    {
        return !failed.load() && (codec == VideoCodec::Hevc ? hevc : h264);
    }

    AVBufferRef* device = nullptr;
    bool h264 = false;
    bool hevc = false;
    std::atomic<bool> failed { false };
};

std::shared_ptr<VideoGpu> videoGpu(std::chrono::milliseconds wait = {});

class VideoDecoder {
public:
    static std::unique_ptr<VideoDecoder> open(VideoCodec codec, const std::shared_ptr<VideoGpu>& gpu);
    ~VideoDecoder();
    VideoDecoder(const VideoDecoder&) = delete;
    VideoDecoder& operator=(const VideoDecoder&) = delete;

    [[nodiscard]] VideoCodec codec() const { return m_codec; }
    [[nodiscard]] bool onGpu() const { return m_onGpu; }
    std::expected<std::shared_ptr<VideoFrame>, int> decode(QByteArrayView unit);

private:
    VideoDecoder(AVCodecContext* context, VideoCodec codec, bool onGpu);

    AVCodecContext* m_context;
    AVPacket* m_packet;
    VideoCodec m_codec;
    bool m_onGpu;
};

std::optional<QByteArray> videoGpuHint();
std::shared_ptr<VideoGpu> findVideoGpu(std::optional<QByteArray> hint);
int gpuPixelFormat();
}
