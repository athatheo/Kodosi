#include "presentation/launcher/LaunchDraft.hpp"

using namespace Qt::StringLiterals;

namespace kodosi {

void LaunchDraft::selectComputer(const QString& computer)
{
    if (m_words.computer.isValid() && m_words.computer.toString() == computer)
        return;
    m_words.computer = computer;
    emit changed();
}

void LaunchDraft::setFolder(const QString& computer, const QString& path)
{
    m_words.folders.insert(computer, path);
    m_words.computer = computer;
    emit changed();
}

QString LaunchDraft::keptFolder(const QString& computer, const QString& projectId) const
{
    return m_words.automatic.value({ computer, projectId });
}

void LaunchDraft::keepFolder(const QString& computer, const QString& projectId, const QString& path)
{
    if (!path.isEmpty() && !m_words.folders.contains(computer))
        m_words.automatic.insert({ computer, projectId }, path);
    m_words.computer = computer;
    emit changed();
}

LaunchDraft::LaunchDraft(CommandSink& runtime)
    : m_prompt(runtime)
{
    connect(&m_prompt, &UnsentWords::changed, this, &LaunchDraft::changed);
}

LaunchDraft::Words LaunchDraft::words() const
{
    auto words = m_words;
    words.prompt = m_prompt.text();
    return words;
}

void LaunchDraft::open()
{
    m_prompt.open({ { u"in"_s, u"launcher"_s } });
}

void LaunchDraft::edit(bool command, const QString& text, const QString& computer, const QString& directory, const QString& projectId)
{
    if ((command ? m_words.command : m_prompt.text()) == text)
        return;
    if (command)
        m_words.command = text;
    else
        m_prompt.setText(text);
    // The default folder and the preferred computer can both change while the person is typing.
    keepFolder(computer, projectId, directory);
}

bool LaunchDraft::finish(const Words& sent, Input input)
{
    const bool changed = words() != sent;
    if (input == Input::Prompt)
        m_prompt.sent({ .text = sent.prompt });
    if (changed)
        return false;
    if (input == Input::Command)
        m_words.command.clear();
    if (m_words.command.isEmpty() && prompt().isEmpty())
        m_words = {};
    emit this->changed();
    return true;
}

void LaunchDraft::clear()
{
    m_words = {};
    m_prompt.forget();
    emit changed();
}

}
