#pragma once

#include "terminal/TerminalStyle.hpp"

#include <QColor>
#include <QImage>
#include <QRectF>
#include <QString>
#include <QVector>

#include <array>
#include <chrono>
#include <cstdint>
#include <memory>
#include <optional>
#include <vector>

namespace kodosi {

struct TerminalCell {
    QString grapheme;
    QColor foreground;
    QColor background;
    bool bold = false;
    bool italic = false;
    bool strikethrough = false;
    bool overline = false;
    bool selected = false;
    std::int32_t underline = 0;
    std::uint8_t width = 1;
    bool hyperlink = false;

    bool operator==(const TerminalCell&) const = default;
};

/// One immutable grid line shared by frames.
struct TerminalRow {
    /// The line keeps it when it moves.
    std::array<std::uint64_t, 2> id {};
    std::vector<TerminalCell> cells;
    /// The line goes on in the next row.
    bool wrapped = false;

    bool operator==(const TerminalRow&) const = default;
};

struct TerminalCursor {
    bool visible = false;
    bool blinking = false;
    bool wideTail = false;
    std::uint16_t column = 0;
    std::uint16_t row = 0;
    TerminalCursorStyle style = TerminalCursorStyle::Block;

    bool operator==(const TerminalCursor&) const = default;
};

struct TerminalImagePlacement {
    enum class Layer : std::uint8_t { BelowBackground, BelowText, AboveText };

    QImage pixels;
    QRect source;
    QRectF bounds;
    Layer layer = Layer::AboveText;

    bool operator==(const TerminalImagePlacement& other) const
    {
        return pixels.cacheKey() == other.pixels.cacheKey() && source == other.source
            && bounds == other.bounds && layer == other.layer;
    }
};

struct TerminalFrame {
    std::uint16_t columns = 0;
    std::uint16_t rows = 0;
    std::uint64_t viewportRevision = 0;
    std::uint64_t displayRevision = 0;
    QColor foreground;
    QColor background;
    QColor cursorColor;
    TerminalCursor cursor;
    /// From top to bottom. A row that looks as it did in the frame before is the very same one, wherever it was.
    std::vector<std::shared_ptr<const TerminalRow>> lines;
    QVector<TerminalImagePlacement> images;
    std::optional<std::chrono::steady_clock::time_point> refreshAt;
    bool mouseTracking = false;
    bool mouseShiftCapture = false;
    bool wheelPressesArrows = false;
    std::optional<Qt::CursorShape> programPointer;

    [[nodiscard]] const TerminalCell* cell(std::uint16_t column, std::uint16_t row) const noexcept
    {
        return column < columns && row < lines.size() ? &lines[row]->cells[column] : nullptr;
    }
    /// A program often writes without a change that a person can see.
    [[nodiscard]] bool looksLike(const TerminalFrame& other) const
    {
        return columns == other.columns && lines == other.lines && cursor == other.cursor && images == other.images
            && background == other.background && cursorColor == other.cursorColor;
    }
};

}
