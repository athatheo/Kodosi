#include "terminal/TerminalView.hpp"

#include <QAccessible>
#include <QQuickWindow>

#include <algorithm>
#include <cmath>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

/// Visits the characters that a screen reader reads, each with its place in the text, until the visitor has seen enough.
/// The rows stand one below the other, with a line break between them.
void eachCharacter(const TerminalFrame& frame, auto goesOn)
{
    int offset = 0;
    for (std::uint16_t row = 0; row < frame.rows; ++row, ++offset) {
        for (std::uint16_t column = 0; column < frame.columns; ++column) {
            const auto* cell = frame.cell(column, row);
            if (!cell || cell->width == 0)
                continue;
            const auto length = std::max(1, static_cast<int>(cell->grapheme.size()));
            if (!goesOn(*cell, QPoint(column, row), offset, length))
                return;
            offset += length;
        }
    }
}

}

QString TerminalView::accessibleText() const
{
    QString text;
    if (!m_frame)
        return text;
    text.reserve(qsizetype { m_frame->rows } * (m_frame->columns + 1));
    eachCharacter(*m_frame, [&](const TerminalCell& cell, QPoint, int offset, int) {
        if (text.size() < offset)
            text += u'\n';
        text += cell.grapheme.isEmpty() ? u" "_s : cell.grapheme;
        return true;
    });
    return text;
}

int TerminalView::accessibleCursorPosition() const
{
    int position = 0;
    if (!m_frame)
        return position;
    const auto& cursor = m_frame->cursor;
    eachCharacter(*m_frame, [&](const TerminalCell&, QPoint at, int offset, int) {
        position = offset;
        return at.y() < cursor.row || (at.y() == cursor.row && at.x() < cursor.column);
    });
    return position;
}

std::pair<int, int> TerminalView::accessibleSelection() const
{
    std::pair selection { -1, -1 };
    if (!m_frame)
        return selection;
    eachCharacter(*m_frame, [&](const TerminalCell& cell, QPoint, int offset, int length) {
        if (cell.selected)
            selection = { selection.first < 0 ? offset : selection.first, offset + length };
        return true;
    });
    return selection;
}

QRect TerminalView::accessibleCharacterRect(int wanted) const
{
    QRect place;
    if (!m_frame || !window() || wanted < 0)
        return place;
    eachCharacter(*m_frame, [&](const TerminalCell& cell, QPoint at, int offset, int length) {
        if (wanted >= offset + length)
            return true;
        if (wanted >= offset) {
            const auto rect = cellRect(at.x(), at.y(), cell.width);
            place = { window()->mapToGlobal(mapToScene(rect.topLeft()).toPoint()),
                QSize(std::max(1, static_cast<int>(std::ceil(rect.width()))), std::max(1, static_cast<int>(std::ceil(rect.height())))) };
        }
        return false;
    });
    return place;
}

int TerminalView::accessibleOffsetAt(const QPoint& globalPoint) const
{
    const auto wanted = window() ? cellAt(mapFromScene(window()->mapFromGlobal(globalPoint))) : std::nullopt;
    if (!wanted)
        return -1;
    int found = -1;
    eachCharacter(*m_frame, [&](const TerminalCell& cell, QPoint at, int offset, int) {
        found = offset;
        return at.y() < wanted->y() || at.x() + cell.width <= wanted->x();
    });
    return found;
}

void TerminalView::announce(const QString& before, bool readyChanged)
{
    if (const auto now = accessibleText(); now != before) {
        // Read only the changed part. Keep each character whole.
        const auto shared = std::min(before.size(), now.size());
        qsizetype prefix = 0;
        while (prefix < shared && before[prefix] == now[prefix])
            ++prefix;
        if (prefix > 0 && now[prefix - 1].isHighSurrogate())
            --prefix;
        qsizetype suffix = 0;
        while (suffix < shared - prefix && before[before.size() - suffix - 1] == now[now.size() - suffix - 1])
            ++suffix;
        if (suffix > 0 && now[now.size() - suffix].isLowSurrogate())
            --suffix;
        QAccessibleTextUpdateEvent update(this, static_cast<int>(prefix), before.sliced(prefix, before.size() - prefix - suffix),
            now.sliced(prefix, now.size() - prefix - suffix));
        QAccessible::updateAccessibility(&update);
    }
    if (readyChanged) {
        QAccessible::State changed;
        changed.disabled = true;
        QAccessibleStateChangeEvent state(this, changed);
        QAccessible::updateAccessibility(&state);
    }
    QAccessibleTextCursorEvent cursor(this, accessibleCursorPosition());
    QAccessible::updateAccessibility(&cursor);
    const auto [start, end] = accessibleSelection();
    QAccessibleTextSelectionEvent selection(this, start, end);
    QAccessible::updateAccessibility(&selection);
}

}
