#pragma once

#include <QString>

#include <cstdint>
#include <optional>

namespace kodosi {

struct TerminalFrame;

[[nodiscard]] std::optional<QString> terminalTextLinkAt(
    const TerminalFrame& frame,
    std::uint16_t column,
    std::uint16_t row);

}
