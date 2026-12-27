// The messages and commands of people, from the chat and from Claude's own prompt box, and what became of them.
import { optional } from '../chat.mjs'
import { isKnown, ran } from './facts.mjs'
import { claude, isOpen, pause, post, reason, tell } from './link.mjs'

const COMMAND = /^\s*\/(\S+)\s*([\s\S]*)$/
const SHOWN_MS = 1500
const ENTER_MS = 3000
const TYPED_MS = 3100
const UNKNOWN_MS = 1000
const MOST_WRITTEN = 64
// The person chooses in the terminal what comes of this one.
const CHOICES = new Set(['rewind'])

// What the chat put into Claude's own prompt box, until Claude takes it up.
const boxed = []
// What a person wrote, in the chat or in that box, until the conversation has it.
const written = []
let saying = Promise.resolve()
let choosing = 0
let chosen = ''
// Each conversation has another one.
let conversation = {}

// Another conversation is there, and it has nothing of that.
export function forget() {
  conversation = {}
  boxed.length = 0
  written.length = 0
  choosing = 0
}

// Messages and commands of the chat go in one after the other.
export function send($, { do: what, n, text }) {
  if (choosing) tell('did', { n: choosing })
  choosing = 0
  const sent = { n, text, kind: what === 'prompt' ? kindOf(text) : 'command', conversation }
  saying = saying.then(() => what === 'prompt' ? say($, sent) : runCommand($, sent))
}

// Whether the conversation that a message is for is still there.
function isFor(sent) {
  return sent.conversation === conversation
}

// Does the next thing for a message, unless another conversation is there by now.
function act(sent, does) {
  return isFor(sent) ? optional(does) : undefined
}

async function say($, sent) {
  if (await goesIn($, sent)) return
  const { n, text } = sent
  await act(sent, () => submit({ n, text }, () => $.prompt.submit({ text, asUser: true, wait: false })))
}

// What comes next waits until the command is done, or until it shows something in the terminal.
async function runCommand($, sent) {
  const { n, text } = sent
  const over = sent.ended = new Promise(resolve => { sent.over = resolve })
  if (!await goesIn($, sent)) {
    const [, command, args] = COMMAND.exec(text)
    act(sent, () => runs(sent, () => $.command.run({ command, args })))
  }
  while (isOpen() && isFor(sent) && !await within($, SHOWN_MS, over)) {
    if (claude.turn) return tell('did', { n })
    if (await covered($, sent)) return tell('waits', { n })
    if (!sent.works) tell('works', { n })
    sent.works = true
  }
}

// Whether something stands over Claude's prompt box. The box takes nothing then, not even no words.
async function covered($, sent) {
  const filled = await act(sent, () => $.prompt.fill({ text: '', mode: 'append' }))
  return filled?.refusal === 'dialog'
}

// Kodosi presses nothing between the keys of somebody who types in the terminal, or right after them. So the
// Enter gets a second try when they rest.
async function goesIn($, sent) {
  return await enter($, sent) || Boolean(sent.held && await act(sent, () => pause($, TYPED_MS)) && await enter($, sent))
}

// Claude names whoever submits a prompt as its author, and takes no command of a plugin after a stop. So what a person
// sends goes into Claude's own prompt box, commands too, and Kodosi's terminal gives the Enter. Then the box has their
// draft again.
async function enter($, sent) {
  const draft = await act(sent, () => $.prompt.read())
  if (!draft) return false
  const filled = await act(sent, () => $.prompt.fill({ text: sent.text, cursor: 0 }))
  if (!filled?.isFilled) return false
  const taken = new Promise(resolve => { sent.taken = resolve })
  boxed.push(sent)
  const pressed = await act(sent, () => post($, '/v1/enter', {}))
  sent.held = !pressed?.ok
  const went = !sent.held && await within($, ENTER_MS, taken)
  // A late Enter finds nothing, so the words cannot go in twice.
  if (!sent.left || draft.text) await act(sent, () => $.prompt.fill(draft))
  if (draft.text) sent.ended?.then(() => afterView($, sent, draft))
  if (!went) leave(boxed, sent)
  return went
}

// A view that a command opens takes the box away, and the draft with it.
async function afterView($, sent, draft) {
  const box = await act(sent, () => $.prompt.read())
  if (!sent.works && box?.text === '') await act(sent, () => $.prompt.fill(draft))
}

// While Claude works, it defers slash commands and text starting with /. Other text can pass them. Each
// kind stays in order. Discard earlier entries of the same kind when this text matches. Claude can skip
// unknown commands without a reply.
function takesUp(kind, text) {
  const same = boxed.filter(one => one.kind === kind)
  const at = Math.max(0, same.findIndex(one => one.text.trim() === text.trim()))
  for (const one of same.slice(0, at + 1)) leave(boxed, one)
  same[at]?.taken(true)
  return same[at]
}

// Gives Claude the words, and says what became of the message of the chat that they are.
async function submit(words, give) {
  if (written.push(words) > MOST_WRITTEN) written.shift()
  words.enters = true
  const became = await outcome(give)
  words.enters = false
  words.text = became.result?.text ?? words.text
  if (became.result?.drop || became.error) leave(written, words)
  did(words.n, became)
  if (became.error) throw became.error
  return became.result
}

// Runs a command, and says what became of it when it comes from the chat.
async function runs({ n, text, over }, run) {
  const [, name, args] = COMMAND.exec(text)
  const model = n && name === 'model' ? args.trim().toLowerCase() : ''
  if (model) chosen = model
  const became = await outcome(run)
  if (chosen === model) chosen = ''
  // Claude says when it begins to compact and when it has, but not that it gave up.
  if (name === 'compact') tell('compact', { phase: 'over' })
  if (n && CHOICES.has(name) && !became.result?.drop && !became.error) {
    choosing = n
    tell('waits', { n, choice: true })
  } else did(n, became)
  over?.(true)
  if (became.error) throw became.error
  return became.result
}

function did(n, { result, error }) {
  if (n) tell('did', { n, drop: result?.drop && String(result.drop), error: error && reason(error) })
}

// What a person wrote, for the row that has it. Claude wraps what it reads while it works into a sentence of its own.
export function wordsOf(content) {
  const text = typeof content === 'string' ? content : content?.find(block => block?.type === 'text')?.text ?? ''
  const words = written.find(({ enters, text: own }) => enters || text.trim() === own.trim() || text.includes('\n' + own.trim() + '\n'))
  leave(written, words)
  return words
}

function kindOf(text) {
  return text.trimStart().startsWith('/') ? 'path' : 'words'
}

// Whether something came true in time.
function within($, ms, what) {
  return Promise.race([what, pause($, ms).then(() => false)])
}

async function outcome(act) {
  try {
    return { result: await act() }
  } catch (error) {
    return { error }
  }
}

function leave(list, one) {
  const at = list.indexOf(one)
  if (at >= 0) list.splice(at, 1)
}

export function hearMessages(on) {
  // The Enter took what was in the box, so Claude has it, and nothing may bring it a second time. It can take it up
  // much later: after its turn, or after its hooks for the start. It says nothing of a command that it does not know.
  on('prompt.change', { origin: { kind: 'clear' } }, ($, e, next) => {
    const sent = boxed.at(-1)
    if (sent) {
      sent.left = true
      if (claude.turn || sent.kind !== 'command' || isKnown(COMMAND.exec(sent.text)?.[1])) sent.taken(true)
      else pause($, UNKNOWN_MS).then(() => sent.taken(false))
    }
    return next(e)
  })

  on('prompt.submit', ($, e, next) => {
    if (!isOpen() || e.origin.kind !== 'composer' || e.command) return next(e)
    return submit({ n: takesUp(kindOf(e.text), e.text)?.n, text: e.text }, () => next(e))
  })

  on('command.run', async ($, e, next) => {
    if (!isOpen() || e.origin.kind !== 'composer') return next(e)
    const said = `/${e.command} ${e.args}`.trim()
    const sent = takesUp('command', said)
    if (!sent) tell('row', { door: 'prompt', said })
    const result = await runs(sent ?? { text: said }, () => next(e))
    ran($, e.command)
    return result
  })

  // A person who chose a model in the chat has answered Claude's question about it already.
  on('classic.PreModelSwitch', async ($, e, next) => {
    const decided = await next(e)
    const requested = String(e.requested_model || 'default').toLowerCase()
    if (!chosen || e.source !== 'command' || requested !== chosen) return decided
    return decided?.permissionDecision ? decided : { ...decided, permissionDecision: 'allow' }
  })
}
