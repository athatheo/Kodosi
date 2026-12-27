#include "terminal/GhosttyTerminalKernel.hpp"
#include "terminal/GhosttyCall.hpp"
#include "terminal/TerminalFrameReader.hpp"

#include <ghostty/vt.h>
#include <kodosi_vt.h>

#include <algorithm>
#include <chrono>
#include <iterator>
#include <optional>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

constexpr std::chrono::milliseconds renderHoldLimit { KODOSI_VT_HOLD_MILLIS };
constexpr std::ptrdiff_t maximumClipboardReads = 8;

using Failure = GhosttyTerminalKernel::Failure;

static_assert(static_cast<int>(TerminalKeyAction::Release) == GHOSTTY_KEY_ACTION_RELEASE);
static_assert(static_cast<int>(TerminalKeyAction::Press) == GHOSTTY_KEY_ACTION_PRESS);
static_assert(static_cast<int>(TerminalKeyAction::Repeat) == GHOSTTY_KEY_ACTION_REPEAT);
static_assert(static_cast<int>(TerminalMouseAction::Press) == GHOSTTY_MOUSE_ACTION_PRESS);
static_assert(static_cast<int>(TerminalMouseAction::Release) == GHOSTTY_MOUSE_ACTION_RELEASE);
static_assert(static_cast<int>(TerminalMouseAction::Motion) == GHOSTTY_MOUSE_ACTION_MOTION);
static_assert(static_cast<int>(TerminalMouseButton::Left) == GHOSTTY_MOUSE_BUTTON_LEFT);
static_assert(static_cast<int>(TerminalMouseButton::Right) == GHOSTTY_MOUSE_BUTTON_RIGHT);
static_assert(static_cast<int>(TerminalMouseButton::Middle) == GHOSTTY_MOUSE_BUTTON_MIDDLE);
static_assert(static_cast<int>(TerminalMouseButton::WheelUp) == GHOSTTY_MOUSE_BUTTON_FOUR);
static_assert(static_cast<int>(TerminalMouseButton::WheelDown) == GHOSTTY_MOUSE_BUTTON_FIVE);

/// The terminal went first, and took along what the gesture held in it.
void freeGesture(GhosttySelectionGesture gesture)
{
    ghostty_selection_gesture_free(gesture, nullptr);
}

using TerminalHandle = GhosttyHandle<GhosttyTerminal, ghostty_terminal_free>;
using RenderStateHandle = GhosttyHandle<GhosttyRenderState, ghostty_render_state_free>;
using KeyEncoderHandle = GhosttyHandle<GhosttyKeyEncoder, ghostty_key_encoder_free>;
using KeyEventHandle = GhosttyHandle<GhosttyKeyEvent, ghostty_key_event_free>;
using FormatterHandle = GhosttyHandle<GhosttyFormatter, ghostty_formatter_free>;
using MouseEncoderHandle = GhosttyHandle<GhosttyMouseEncoder, ghostty_mouse_encoder_free>;
using MouseEventHandle = GhosttyHandle<GhosttyMouseEvent, ghostty_mouse_event_free>;
using GestureHandle = GhosttyHandle<GhosttySelectionGesture, freeGesture>;
using GestureEventHandle = GhosttyHandle<GhosttySelectionGestureEvent, ghostty_selection_gesture_event_free>;

std::unexpected<Failure> needsCheckpoint()
{
    return refused(Failure::Code::MissingCheckpoint, u"The terminal waits for its checkpoint."_s);
}

GhosttyMods ghosttyModifiers(Qt::KeyboardModifiers modifiers)
{
    return static_cast<GhosttyMods>((modifiers.testFlag(Qt::ShiftModifier) ? GHOSTTY_MODS_SHIFT : 0)
        | (modifiers.testFlag(Qt::ControlModifier) ? GHOSTTY_MODS_CTRL : 0)
        | (modifiers.testFlag(Qt::AltModifier) ? GHOSTTY_MODS_ALT : 0)
        | (modifiers.testFlag(Qt::MetaModifier) ? GHOSTTY_MODS_SUPER : 0));
}

GhosttyResult applySettings(GhosttyTerminal terminal, const TerminalKernelSettings& settings)
{
    const KodosiVtSettings shared { .light = settings.look == TerminalLook::Light, .scrollback_lines = settings.scrollbackLines,
        .cursor = static_cast<GhosttyCursorStyle>(settings.cursorStyle), .cursor_blinks = settings.cursorBlink };
    return kodosi_vt_configure(terminal, &shared);
}

}

void appendClipboardOperation(TerminalClipboardOperations& operations, TerminalClipboardOperation operation)
{
    if (operation.write) {
        const auto previous = std::find_if(operations.rbegin(), operations.rend(),
            [&](const auto& queued) { return !queued.write || queued.selection == operation.selection; });
        if (previous != operations.rend() && previous->write)
            operations.erase(std::prev(previous.base()));
    } else if (std::ranges::count_if(operations, [](const auto& queued) { return !queued.write; }) >= maximumClipboardReads) {
        return;
    }
    operations.push_back(std::move(operation));
}

struct GhosttyTerminalKernel::Screen {
    /// First, so that it goes last. Everything below lets go of the terminal while it is still there.
    GestureHandle gesture;
    TerminalHandle terminal;
    RenderStateHandle renderState;
    KeyEncoderHandle keyEncoder;
    MouseEncoderHandle mouseEncoder;
    GestureEventHandle press;
    GestureEventHandle drag;
    GestureEventHandle release;
    bool pressing = false;
    TerminalImages images;
    TerminalClipboardOperations clipboard;
    std::uint64_t viewportRevision = 1;
    std::uint64_t displayRevision = 0;
    Frame shown;
    /// How long the program may hold its picture back, and the picture from before that until somebody takes it.
    std::optional<std::chrono::steady_clock::time_point> holdUntil;
    std::optional<FrameRead> held;
    /// What the terminal holds is not known any more. Only a new checkpoint helps.
    bool failed = false;

    GhosttyResult restore(const TerminalSink::Checkpoint& checkpoint, const TerminalKernelSettings& settings)
    {
        const auto size = static_cast<std::size_t>(checkpoint.snapshot.size());
        const auto* bytes = reinterpret_cast<const std::uint8_t*>(checkpoint.snapshot.constData());
        return inOrder([&] { return kodosi_vt_restore(bytes, size, checkpoint.console, std::out_ptr(terminal)); },
            [&] {
                return each(ghostty_terminal_set, terminal.get(),
                    { { GHOSTTY_TERMINAL_OPT_USERDATA, this },
                        { GHOSTTY_TERMINAL_OPT_CLIPBOARD_WRITE, reinterpret_cast<const void*>(&Screen::clipboardWritten) },
                        { GHOSTTY_TERMINAL_OPT_CLIPBOARD_READ, reinterpret_cast<const void*>(&Screen::clipboardAsked) },
                        { GHOSTTY_TERMINAL_OPT_WRITE_PTY, reinterpret_cast<const void*>(&Screen::answered) },
                        { GHOSTTY_TERMINAL_OPT_RENDER_HOLD, reinterpret_cast<const void*>(&Screen::renderHeld) } });
            },
            [&] { return applySettings(terminal.get(), settings); },
            [&] { return ghostty_render_state_new(nullptr, std::out_ptr(renderState)); },
            [&] { return ghostty_key_encoder_new(nullptr, std::out_ptr(keyEncoder)); },
            [&] { return ghostty_mouse_encoder_new(nullptr, std::out_ptr(mouseEncoder)); },
            [&] { return ghostty_selection_gesture_new(nullptr, std::out_ptr(gesture)); },
            [&] {
                return ghostty_selection_gesture_event_new(
                    nullptr, std::out_ptr(press), GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_PRESS);
            },
            [&] {
                return ghostty_selection_gesture_event_new(nullptr, std::out_ptr(drag), GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_DRAG);
            },
            [&] {
                return ghostty_selection_gesture_event_new(
                    nullptr, std::out_ptr(release), GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_RELEASE);
            });
    }

    static void clipboardWritten(GhosttyTerminal, void* userdata, const GhosttyClipboardWrite* write)
    {
        std::optional<QString> text;
        if (write->contents_len == 0)
            text = QString {};
        for (std::size_t index = 0; !text && index < write->contents_len; ++index) {
            const auto& [mime, data] = write->contents[index];
            if (kodosi_vt_is_text(mime))
                text = QString::fromUtf8(QByteArrayView(data.ptr, static_cast<qsizetype>(data.len)));
        }
        if (text) {
            appendClipboardOperation(static_cast<Screen*>(userdata)->clipboard,
                { .selection = write->location != GHOSTTY_CLIPBOARD_LOCATION_STANDARD, .write = std::move(text),
                    .answerPrefix = {}, .answerTerminator = {} });
        }
    }

    /// Only the person can say whether a program reads the clipboard. Ghostty writes an empty answer without a word from
    /// here, and `answered` keeps its frame for the real one.
    static void clipboardAsked(GhosttyTerminal, void*, const GhosttyClipboardRead*) { }

    static void answered(GhosttyTerminal, void* userdata, const std::uint8_t* data, std::size_t length)
    {
        const QByteArrayView answer(data, static_cast<qsizetype>(length));
        if (answer.size() < 8 || !answer.startsWith("\x1b]52;") || answer.at(6) != ';')
            return;
        const auto terminator = answer.sliced(7);
        if (terminator != "\x07" && terminator != "\x1b\\")
            return;
        appendClipboardOperation(static_cast<Screen*>(userdata)->clipboard,
            { .selection = answer.at(5) != 'c', .write = std::nullopt, .answerPrefix = answer.first(7).toByteArray(),
                .answerTerminator = terminator.toByteArray() });
    }

    static void renderHeld(GhosttyTerminal terminal, void* userdata, bool holds)
    {
        auto& screen = *static_cast<Screen*>(userdata);
        if (!holds)
            return screen.holdUntil.reset();
        // The program may produce no further output. The held frame must wake the view on its own.
        screen.holdUntil = std::chrono::steady_clock::now() + renderHoldLimit;
        screen.held = beginFrame(terminal, screen.renderState.get(), screen.images, screen.holdUntil);
    }

    std::unexpected<Failure> broken(QStringView operation, GhosttyResult result)
    {
        failed = true;
        return ghosttyFailed(operation, result);
    }

    Result show(FrameRead begun)
    {
        held.reset();
        auto frame = std::move(begun).and_then([this](auto next) { return readRows(renderState.get(), std::move(next), shown.get()); });
        if (!frame) {
            failed = true;
            return std::unexpected(std::move(frame.error()));
        }
        (*frame)->viewportRevision = viewportRevision;
        (*frame)->displayRevision = displayRevision;
        shown = std::move(*frame);
        return shown;
    }

    Result latest()
    {
        if (failed || (shown && shown->displayRevision == displayRevision))
            return shown;
        if (holdUntil && held)
            return show(std::move(*held));
        return show(beginFrame(terminal.get(), renderState.get(), images, holdUntil));
    }

    Result repaint()
    {
        ++displayRevision;
        held.reset();
        return latest();
    }

    GhosttyResult endExpiredHold()
    {
        if (!holdUntil || std::chrono::steady_clock::now() < *holdUntil)
            return GHOSTTY_SUCCESS;
        holdUntil.reset();
        const GhosttyTerminalModeConfig synchronizedOutput { .mode = GHOSTTY_MODE_SYNCHRONIZED_OUTPUT, .value = false };
        return ghostty_terminal_set(terminal.get(), GHOSTTY_TERMINAL_OPT_MODE, &synchronizedOutput);
    }

    /// The cell that a person points at. The frame that they look at can be gone already.
    std::expected<GhosttyGridRef, Failure> cellAt(std::uint64_t revision, std::uint16_t column, std::uint16_t row) const
    {
        GhosttyPoint point {};
        point.tag = GHOSTTY_POINT_TAG_VIEWPORT;
        point.value.coordinate = { column, row };
        GhosttyGridRef cell {};
        if (revision != viewportRevision || column >= shown->columns || row >= shown->rows
            || ghostty_terminal_grid_ref(terminal.get(), point, &cell) != GHOSTTY_SUCCESS)
            return refused(Failure::Code::StaleFrame, u"The terminal does not show that cell now."_s);
        return cell;
    }

    Result select(const GhosttySelection* selection)
    {
        const auto result = ghostty_terminal_set(terminal.get(), GHOSTTY_TERMINAL_OPT_SELECTION, selection);
        return result == GHOSTTY_SUCCESS ? repaint() : ghosttyFailed(u"selection", result);
    }

    Result applyGesture(GhosttySelectionGestureEvent event)
    {
        GhosttySelection selection {};
        const auto result = ghostty_selection_gesture_event(gesture.get(), terminal.get(), event, &selection);
        if (result != GHOSTTY_SUCCESS && result != GHOSTTY_NO_VALUE)
            return ghosttyFailed(u"selection gesture", result);
        return select(result == GHOSTTY_SUCCESS ? &selection : nullptr);
    }

    /// The person looks at other lines now.
    Result moved()
    {
        ++viewportRevision;
        return repaint();
    }
};

GhosttyTerminalKernel::GhosttyTerminalKernel(TerminalKernelSettings settings)
    : m_settings(settings)
{
}

GhosttyTerminalKernel::~GhosttyTerminalKernel() = default;

bool GhosttyTerminalKernel::ready() const
{
    return m_screen && !m_screen->failed;
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::installCheckpoint(const TerminalSink::Checkpoint& checkpoint)
{
    const std::scoped_lock lock(m_mutex);
    auto screen = std::make_unique<Screen>();
    if (const auto result = screen->restore(checkpoint, m_settings); result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"terminal checkpoint", result);
    if (m_screen) {
        screen->viewportRevision = m_screen->viewportRevision + 1;
        screen->displayRevision = m_screen->displayRevision;
    }
    auto frame = screen->repaint();
    if (frame && ((*frame)->rows != checkpoint.rows || (*frame)->columns != checkpoint.columns))
        return refused(Failure::Code::GhosttyRejected, u"The checkpoint of the terminal has another size than it says."_s);
    if (frame)
        m_screen = std::move(screen);
    return frame;
}

std::expected<bool, Failure> GhosttyTerminalKernel::writeData(QByteArrayView bytes)
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    ghostty_terminal_vt_write(m_screen->terminal.get(), reinterpret_cast<const std::uint8_t*>(bytes.data()),
        static_cast<std::size_t>(bytes.size()));
    bool stopped = false;
    const auto status = ghostty_terminal_get(m_screen->terminal.get(), GHOSTTY_TERMINAL_DATA_VT_PROCESSING_ERROR, &stopped);
    if (status != GHOSTTY_SUCCESS || stopped)
        return m_screen->broken(u"terminal write", status);
    if (const auto result = m_screen->endExpiredHold(); result != GHOSTTY_SUCCESS)
        return m_screen->broken(u"render hold release", result);
    if (m_screen->holdUntil && !m_screen->held)
        return false;
    ++m_screen->viewportRevision;
    ++m_screen->displayRevision;
    return true;
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::latestFrame()
{
    const std::scoped_lock lock(m_mutex);
    return m_screen ? m_screen->latest() : needsCheckpoint();
}

TerminalClipboardOperations GhosttyTerminalKernel::takeClipboardOperations()
{
    const std::scoped_lock lock(m_mutex);
    return m_screen ? std::exchange(m_screen->clipboard, {}) : TerminalClipboardOperations {};
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::applyResize(
    std::uint16_t rows, std::uint16_t columns, std::uint32_t cellWidth, std::uint32_t cellHeight)
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    const auto terminal = m_screen->terminal.get();
    ghostty_selection_gesture_reset(m_screen->gesture.get(), terminal);
    m_screen->pressing = false;
    if (const auto result = ghostty_terminal_resize(terminal, columns, rows, cellWidth, cellHeight); result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"terminal resize", result);
    return m_screen->moved();
}

std::expected<QByteArray, Failure> GhosttyTerminalKernel::encodeKey(TerminalKeyEvent key)
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    const auto encoder = m_screen->keyEncoder.get();
    const auto text = key.text.toUtf8();
    KeyEventHandle event;
    const auto result = inOrder([&] { return ghostty_key_encoder_set_from_terminal(encoder, m_screen->terminal.get()); },
        [&] { return ghostty_key_event_new(nullptr, std::out_ptr(event)); });
    if (result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"key event", result);
    ghostty_key_event_set_action(event.get(), static_cast<GhosttyKeyAction>(key.action));
    ghostty_key_event_set_key(event.get(), static_cast<GhosttyKey>(key.key.name));
    ghostty_key_event_set_mods(event.get(), ghosttyModifiers(key.modifiers));
    if (!text.isEmpty()) {
        ghostty_key_event_set_utf8(event.get(),
            { .ptr = reinterpret_cast<const std::uint8_t*>(text.constData()), .len = static_cast<std::size_t>(text.size()) });
    }
    if (key.key.character != 0)
        ghostty_key_event_set_unshifted_codepoint(event.get(), key.key.character);
    return bytesOf(u"key encoding", ghostty_key_encoder_encode, encoder, event.get());
}

std::expected<QByteArray, Failure> GhosttyTerminalKernel::encodePaste(QByteArray text)
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    if (text.isEmpty())
        return text;
    GhosttyTerminalModeConfig bracketed { .mode = GHOSTTY_MODE_BRACKETED_PASTE, .value = false };
    if (const auto result = ghostty_terminal_get(m_screen->terminal.get(), GHOSTTY_TERMINAL_DATA_MODE, &bracketed);
        result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"bracketed paste mode", result);
    return bytesOf(u"paste encoding", ghostty_paste_encode, text.data(), static_cast<std::size_t>(text.size()), bracketed.value);
}

std::expected<QByteArray, Failure> GhosttyTerminalKernel::encodeMouse(TerminalMouseEvent mouse)
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    auto size = GHOSTTY_INIT_SIZED(GhosttyMouseEncoderSize);
    size.screen_width = mouse.screenWidth;
    size.screen_height = mouse.screenHeight;
    size.cell_width = mouse.cellWidth;
    size.cell_height = mouse.cellHeight;
    const bool tracksLastCell = true;
    const auto encoder = m_screen->mouseEncoder.get();
    MouseEventHandle event;
    const auto result = inOrder([&] { return ghostty_mouse_encoder_set_from_terminal(encoder, m_screen->terminal.get()); },
        [&] {
            return each(ghostty_mouse_encoder_set, encoder,
                { { GHOSTTY_MOUSE_ENCODER_OPT_SIZE, &size },
                    { GHOSTTY_MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED, &mouse.anyButtonPressed },
                    { GHOSTTY_MOUSE_ENCODER_OPT_TRACK_LAST_CELL, &tracksLastCell } });
        },
        [&] { return ghostty_mouse_event_new(nullptr, std::out_ptr(event)); });
    if (result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"mouse event", result);
    ghostty_mouse_event_set_action(event.get(), static_cast<GhosttyMouseAction>(mouse.action));
    if (mouse.button != TerminalMouseButton::None)
        ghostty_mouse_event_set_button(event.get(), static_cast<GhosttyMouseButton>(mouse.button));
    ghostty_mouse_event_set_mods(event.get(), ghosttyModifiers(mouse.modifiers));
    ghostty_mouse_event_set_position(event.get(), { .x = mouse.x, .y = mouse.y });
    return bytesOf(u"mouse encoding", ghostty_mouse_encoder_encode, encoder, event.get());
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::scroll(TerminalScroll scroll)
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    GhosttyTerminalScrollViewport move {};
    switch (scroll.by) {
    case TerminalScroll::By::Rows:
        move.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA;
        move.value.delta = scroll.count;
        break;
    case TerminalScroll::By::Prompts:
        move.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA_PROMPT;
        move.value.delta_prompt = scroll.count;
        break;
    case TerminalScroll::By::ToTop:
        move.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_TOP;
        break;
    case TerminalScroll::By::ToBottom:
        move.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM;
        break;
    }
    const auto terminal = m_screen->terminal.get();
    GhosttyTerminalScrollbar before {};
    GhosttyTerminalScrollbar after {};
    auto result = ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &before);
    if (result == GHOSTTY_SUCCESS) {
        ghostty_terminal_scroll_viewport(terminal, move);
        result = ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &after);
    }
    if (result != GHOSTTY_SUCCESS)
        return m_screen->broken(u"terminal scrollbar", result);
    return after.offset == before.offset ? Result(m_screen->shown) : m_screen->moved();
}

std::expected<QString, Failure> GhosttyTerminalKernel::linkAt(
    std::uint64_t viewportRevision, std::uint16_t column, std::uint16_t row)
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    const auto cell = m_screen->cellAt(viewportRevision, column, row);
    if (!cell)
        return std::unexpected(cell.error());
    const auto uri = bytesOf(u"link", ghostty_grid_ref_hyperlink_uri, &*cell);
    if (!uri)
        return std::unexpected(uri.error());
    const auto link = QString::fromUtf8(*uri);
    if (link.toUtf8() != *uri)
        return refused(Failure::Code::GhosttyRejected, u"The address of the link is not valid UTF-8."_s);
    return link;
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::pressSelection(
    std::uint64_t viewportRevision, const TerminalSelectionPress& press)
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    const auto cell = m_screen->cellAt(viewportRevision, press.pointer.column, press.pointer.row);
    if (!cell)
        return std::unexpected(cell.error());
    const GhosttySurfacePosition position { press.pointer.x, press.pointer.y };
    const GhosttySelectionGestureBehaviors behaviors { GHOSTTY_SELECTION_GESTURE_BEHAVIOR_CELL,
        GHOSTTY_SELECTION_GESTURE_BEHAVIOR_WORD,
        press.output ? GHOSTTY_SELECTION_GESTURE_BEHAVIOR_OUTPUT : GHOSTTY_SELECTION_GESTURE_BEHAVIOR_LINE };
    const auto event = m_screen->press.get();
    const auto result = each(ghostty_selection_gesture_event_set, event,
        { { GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REF, &*cell }, { GHOSTTY_SELECTION_GESTURE_EVENT_OPT_POSITION, &position },
            { GHOSTTY_SELECTION_GESTURE_EVENT_OPT_TIME_NS, press.timeNs == 0 ? nullptr : &press.timeNs },
            { GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REPEAT_INTERVAL_NS, &press.repeatIntervalNs },
            { GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REPEAT_DISTANCE, &press.repeatDistance },
            { GHOSTTY_SELECTION_GESTURE_EVENT_OPT_BEHAVIORS, &behaviors } });
    if (result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"selection press", result);
    auto pressed = m_screen->applyGesture(event);
    m_screen->pressing = pressed.has_value();
    return pressed;
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::dragSelection(
    std::uint64_t viewportRevision, const TerminalSelectionDrag& drag)
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    const auto cell = m_screen->cellAt(viewportRevision, drag.pointer.column, drag.pointer.row);
    if (!cell)
        return std::unexpected(cell.error());
    if (!m_screen->pressing)
        return refused(Failure::Code::StaleFrame, u"The terminal changed since the selection began."_s);
    const GhosttySurfacePosition position { drag.pointer.x, drag.pointer.y };
    const GhosttySelectionGestureGeometry geometry { .columns = m_screen->shown->columns, .cell_width = drag.cellWidth,
        .padding_left = 0, .screen_height = drag.screenHeight };
    const auto event = m_screen->drag.get();
    const auto result = each(ghostty_selection_gesture_event_set, event,
        { { GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REF, &*cell }, { GHOSTTY_SELECTION_GESTURE_EVENT_OPT_POSITION, &position },
            { GHOSTTY_SELECTION_GESTURE_EVENT_OPT_GEOMETRY, &geometry },
            { GHOSTTY_SELECTION_GESTURE_EVENT_OPT_RECTANGLE, &drag.rectangle } });
    if (result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"selection drag", result);
    return m_screen->applyGesture(event);
}

void GhosttyTerminalKernel::releaseSelection()
{
    const std::scoped_lock lock(m_mutex);
    if (m_screen && std::exchange(m_screen->pressing, false)) {
        ghostty_selection_gesture_event(m_screen->gesture.get(), m_screen->terminal.get(), m_screen->release.get(), nullptr);
    }
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::clearSelection()
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    m_screen->pressing = false;
    return m_screen->select(nullptr);
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::refreshFrame()
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    const bool held = m_screen->holdUntil.has_value();
    if (const auto result = m_screen->endExpiredHold(); result != GHOSTTY_SUCCESS)
        return m_screen->broken(u"render hold release", result);
    if (m_screen->holdUntil)
        return m_screen->shown;
    if (held)
        ++m_screen->viewportRevision;
    return m_screen->repaint();
}

std::expected<QString, Failure> GhosttyTerminalKernel::selectedText()
{
    const std::scoped_lock lock(m_mutex);
    if (!ready())
        return needsCheckpoint();
    const auto terminal = m_screen->terminal.get();
    GhosttySelection selection {};
    const auto selected = ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_SELECTION, &selection);
    if (selected == GHOSTTY_NO_VALUE)
        return QString {};
    const bool unwraps = true;
    FormatterHandle formatter;
    const auto result = inOrder([&] { return selected; },
        [&] { return ghostty_formatter_terminal_new(nullptr, std::out_ptr(formatter), terminal); },
        [&] {
            return each(ghostty_formatter_set, formatter.get(),
                { { GHOSTTY_FORMATTER_OPT_UNWRAP, &unwraps }, { GHOSTTY_FORMATTER_OPT_SELECTION, &selection } });
        });
    if (result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"selected text", result);
    return bytesOf(u"selected text", ghostty_formatter_format_buf, formatter.get())
        .transform([](const QByteArray& text) { return QString::fromUtf8(text); });
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::configure(const TerminalKernelSettings& settings)
{
    const std::scoped_lock lock(m_mutex);
    const auto previous = std::exchange(m_settings, settings);
    if (!ready() || settings == previous)
        return m_screen ? m_screen->shown : Frame {};
    if (const auto result = applySettings(m_screen->terminal.get(), settings); result != GHOSTTY_SUCCESS)
        return m_screen->broken(u"terminal settings", result);
    return settings.scrollbackLines == previous.scrollbackLines ? m_screen->repaint() : m_screen->moved();
}

bool GhosttyTerminalKernel::compressHistory()
{
    const std::scoped_lock lock(m_mutex);
    auto progress = GHOSTTY_TERMINAL_COMPRESSION_RESULT_COMPLETE;
    return ready()
        && ghostty_terminal_compress(m_screen->terminal.get(), GHOSTTY_TERMINAL_COMPRESSION_MODE_INCREMENTAL, &progress)
        == GHOSTTY_SUCCESS
        && progress == GHOSTTY_TERMINAL_COMPRESSION_RESULT_PENDING;
}

}
