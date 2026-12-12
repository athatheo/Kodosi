#pragma once

#include <array>
#include <atomic>
#include <chrono>
#include <cstdint>
#include <span>

namespace kodosi {
// One video worker writes stereo packets. The native audio callback can ask
// for any number of frames and must never wait on the worker or the UI.
class BrowserSound final {
public:
    explicit BrowserSound(std::uint32_t stream)
        : stream(stream)
    {
    }

    const std::uint32_t stream;
    using Clock = std::chrono::steady_clock;
    [[nodiscard]] bool push(std::span<const std::int16_t> samples, Clock::time_point now = Clock::now()) noexcept;
    void pull(std::span<std::int16_t> output, Clock::time_point now = Clock::now()) noexcept;
    [[nodiscard]] bool idle() noexcept;
    void mute() noexcept { m_muted = true; }

private:
    struct Packet {
        Clock::time_point at;
        std::array<std::int16_t, 480 * 2> stereo;
    };
    std::array<Packet, 8> m_packets;
    std::atomic<std::uint32_t> m_written { 0 };
    std::atomic<std::uint32_t> m_read { 0 };
    std::atomic<int> m_ticks { 0 };
    std::atomic<bool> m_muted { false };
    std::size_t m_offset = 0;
    bool m_priming = true;
};
}
