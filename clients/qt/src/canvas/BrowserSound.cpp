#include "canvas/BrowserSound.hpp"

#include <algorithm>

namespace kodosi {
bool BrowserSound::push(std::span<const std::int16_t> samples, Clock::time_point now) noexcept
{
    auto written = m_written.load(std::memory_order_relaxed);
    if (m_muted || samples.size() != m_packets.front().stereo.size()
        || written - m_read.load(std::memory_order_acquire) >= m_packets.size())
        return false;
    auto& packet = m_packets[written % m_packets.size()];
    packet.at = now;
    std::ranges::copy(samples, packet.stereo.begin());
    m_written.store(written + 1, std::memory_order_release);
    return m_ticks.exchange(2) == 0;
}

bool BrowserSound::idle() noexcept
{
    return m_ticks.fetch_sub(1) == 1;
}

void BrowserSound::discardBuffered() noexcept
{
    // Only after the sink is gone: its callback normally owns the read position.
    m_offset = 0;
    m_priming = true;
    m_read.store(m_written.load(std::memory_order_acquire), std::memory_order_release);
}

void BrowserSound::pull(std::span<std::int16_t> output, Clock::time_point now) noexcept
{
    auto read = m_read.load(std::memory_order_relaxed);
    const auto written = m_written.load(std::memory_order_acquire);
    while (!output.empty() && read != written && !m_muted) {
        const auto& packet = m_packets[read % m_packets.size()];
        const auto age = now - packet.at;
        if (m_priming && written - read == 1 && age < std::chrono::milliseconds(10))
            break;
        if (age <= std::chrono::milliseconds(60)) {
            m_priming = false;
            const auto samples = std::span(packet.stereo).subspan(m_offset);
            const auto take = std::min(samples.size(), output.size());
            std::ranges::copy(samples.first(take), output.begin());
            m_offset += take;
            output = output.subspan(take);
            if (take != samples.size())
                break;
        }
        m_offset = 0;
        ++read;
    }
    m_read.store(read, std::memory_order_release);
    if (!output.empty())
        m_priming = true;
    std::ranges::fill(output, 0);
}
}
