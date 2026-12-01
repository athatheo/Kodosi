// Copilot CLI extension bridging session events, prompts, and approval dialogs
// to the local Kodosi host without injecting keystrokes. No-ops outside Kodosi.

import { joinSession } from '@microsoft/copilot-sdk/extension'
import fs from 'node:fs'
import http from 'node:http'

const VERSION = 1
// Long-poll requests normally block on the host for several seconds; three
// consecutive empty responses returning faster than QUICK_MS indicate a dead connection.
const QUICK_MS = 200
const FAILURES = 3
// The events of the session that a chat gets when it links: enough to fill the window of items
// that the chat keeps, also after a restart of Kodosi or of Copilot.
const HISTORY = 1000
const HISTORY_PART = 40
// Keep batches under the host's 8 MiB limit (each UTF-16 code unit in JS
// string length can expand to up to 3 UTF-8 bytes).
const MOST_BATCH = 2 * 1024 * 1024
// The base64 of one picture that goes to Kodosi, and of the pictures of one event together,
// which stays under the host's limit of a request; the history's pictures, newest first.
const MOST_PICTURE = 4 * 1024 * 1024
const MOST_EVENT_PICTURES = 6 * 1024 * 1024
const MOST_HISTORY_PICTURES = 32 * 1024 * 1024
const PICTURE_FILE = /\.(png|jpe?g|gif|webp)$/i
// A picture that Kodosi keeps itself, which the host needs no bytes of while it has the file.
const KEPT_PICTURE = /(^|[\\/])picture-[0-9a-f]{16}\.(png|jpg|gif|webp)$/
// The base64 of the bytes that Copilot kept lately as assets, which its later events name by id.
const MOST_RECENT_ASSETS = 32 * 1024 * 1024
const recent = new Map()
let recentSize = 0
// Allowlist of events and fields forwarded to Kodosi, skipping bulky unused
// payloads like system prompts, partial tool args, and encrypted reasoning.
const READ = {
  'user.message': ['content'],
  'assistant.message_start': ['messageId'],
  'assistant.message_delta': ['messageId', 'deltaContent'],
  'assistant.message': ['messageId', 'content'],
  'assistant.turn_start': [],
  'session.idle': [],
  'session.error': ['errorType', 'message'],
  abort: [],
  'tool.execution_start': ['toolCallId', 'toolName', 'arguments', 'toolTitle'],
  'tool.shell_output': ['toolCallId', 'text'],
  'tool.execution_complete': ['toolCallId', 'success', 'result'],
  'permission.completed': ['toolCallId', 'result'],
  'elicitation.requested': ['requestId', 'toolCallId'],
  'elicitation.completed': ['requestId', 'action', 'content'],
  'exit_plan_mode.completed': ['requestId', 'approved'],
  'subagent.started': ['toolCallId', 'agentName', 'agentDisplayName'],
  'subagent.completed': [],
  'subagent.failed': [],
  'session.usage_info': ['tokenLimit', 'currentTokens'],
  'session.model_change': ['newModel', 'reasoningEffort'],
  'session.mode_changed': ['newMode'],
  'session.permissions_changed': ['mode'],
}
const QUOTA = ['remainingPercentage', 'isUnlimitedEntitlement', 'usageAllowedWithExhaustedQuota', 'resetDateEpochMs']
// Copilot counts AI credits in billionths.
const NANO_PER_CREDIT = 1e9

// On Windows, Node's `http.request` connects to a named pipe (`KODOSI_AGENT_PIPE`)
// rather than the Unix socket path in `KODOSI_AGENT_LINK`.
let socket = process.env.KODOSI_AGENT_PIPE || process.env.KODOSI_AGENT_LINK || ''
const sessionId = process.env.KODOSI_SESSION_ID || ''
const loaded = Date.now().toString(36)
const pending = []
const drained = []
let sending = false
let failures = 0
let batch = 0
let asks = 0
let session = null
let reading = null
let readAgain = false
// Messages given to the running turn, by the number of their command, until the turn ends.
const steered = new Map()

function post(path, body) {
  return new Promise(resolve => {
    const data = JSON.stringify({ v: VERSION, terminal: sessionId, link: loaded, ...body })
    const request = http.request(
      { socketPath: socket, path, method: 'POST', headers: { 'content-type': 'application/json' } },
      response => {
        const parts = []
        response.on('data', part => parts.push(part))
        response.on('end', () => {
          const status = response.statusCode || 0
          resolve({ ok: status >= 200 && status < 300, status, text: Buffer.concat(parts).toString('utf8') })
        })
        response.on('error', () => resolve(null))
      },
    )
    request.on('error', () => resolve(null))
    request.end(data)
  })
}

// Turn completion can abort an in-flight HTTP request, so failed batches retry
// with the same sequence number; the host deduplicates by batch number.
function flush() {
  if (sending) return
  if (pending.length === 0 || !socket) {
    for (const done of drained.splice(0)) done()
    return
  }
  sending = true
  batch += 1
  send(batch, nextBatch())
}

function nextBatch() {
  let size = 0
  let count = 0
  while (count < pending.length) {
    size += JSON.stringify(pending[count]).length
    if (count > 0 && size > MOST_BATCH) break
    count += 1
  }
  return pending.splice(0, count)
}

function send(number, events) {
  post('/v1/events', { batch: number, events }).then(reply => {
    if (reply && reply.ok) failures = 0
    else failures += 1
    if (failures >= FAILURES || (reply && reply.status === 410)) {
      socket = ''
      pending.length = 0
    } else if (failures > 0) {
      send(number, events)
      return
    }
    sending = false
    flush()
  })
}

function tell(kind, fields) {
  if (!socket) return
  pending.push({ k: kind, t: Date.now(), ...fields })
  flush()
}

// Wait until all queued events are flushed so subsequent requests (like /v1/ask)
// refer to state the host has already received.
function settled() {
  if (!sending && pending.length === 0) return Promise.resolve()
  return new Promise(resolve => {
    drained.push(resolve)
    flush()
  })
}

// Bound tool inputs/outputs, which can be megabytes.
function brief(value, depth) {
  if (typeof value === 'string') return value.length > 8000 ? value.slice(0, 4000) + '\n…\n' + value.slice(-3600) : value
  if (value === null || typeof value !== 'object' || depth > 6) return value
  if (Array.isArray(value)) return value.slice(0, 100).map(each => brief(each, depth + 1))
  const out = {}
  for (const key of Object.keys(value)) out[key] = brief(value[key], depth + 1)
  return out
}

function shaped(event, assets) {
  const fields = event && READ[event.type]
  if (!fields) return null
  const data = {}
  for (const field of fields) {
    if (event.data && event.data[field] !== undefined) {
      data[field] = brief(field === 'result' ? withoutPictures(event.data[field]) : event.data[field], 0)
    }
  }
  // The kind and the file of each attachment, and its bytes when it is a picture.
  if (event.type === 'user.message' && Array.isArray(event.data && event.data.attachments)) {
    data.attachments = event.data.attachments.slice(0, 16).map(attached => {
      const { type, path, mimeType } = attached || {}
      const shown = { type: String(type), path: typeof path === 'string' ? path : undefined }
      if (type === 'file' && !(KEPT_PICTURE.test(path) && fs.existsSync(path))) {
        shown.picture = pictureFile(path) || bytesOf(attached, assets)
      }
      if (type === 'blob' && String(mimeType).startsWith('image/')) shown.picture = bytesOf(attached, assets)
      return shown
    })
    within(data.attachments, MOST_EVENT_PICTURES)
  }
  if (event.type === 'tool.execution_complete') {
    data.pictures = picturesOf(event.data && event.data.result, assets)
    within(data.pictures, MOST_EVENT_PICTURES)
  }
  return { type: event.type, data, id: event.id, agent: event.agentId, at: Date.parse(event.timestamp) || undefined }
}

function withoutPictures(result) {
  if (!result || typeof result !== 'object') return result
  const { contents, binaryResultsForLlm, ...rest } = result
  return rest
}

function pictureFile(path) {
  if (typeof path !== 'string' || !PICTURE_FILE.test(path)) return undefined
  try {
    if (Math.ceil(fs.statSync(path).size / 3) * 4 > MOST_PICTURE) return undefined
    return fs.readFileSync(path).toString('base64')
  } catch (error) {
    return undefined
  }
}

// The base64 of a picture that Copilot holds itself or names by the asset that keeps its bytes.
function bytesOf(blob, assets) {
  if (!blob || typeof blob !== 'object') return undefined
  const data = typeof blob.data === 'string' ? blob.data : assets.get(blob.assetId)
  return typeof data === 'string' && data.length <= MOST_PICTURE ? data : undefined
}

// The pictures of a tool's result. Those that none of the result gave the model, such as one that an
// MCP tool addresses to the user, are for the person, who sees them without opening the call.
function picturesOf(result, assets) {
  const images = list => (Array.isArray(list) ? list : []).filter(item => item && item.type === 'image')
  const contents = images(result && result.contents)
  const forModel = images(result && result.binaryResultsForLlm)
  const shown = contents.length > 0 && forModel.length === 0
  return (contents.length > 0 ? contents : forModel)
    .slice(0, 8)
    .map(image => ({ picture: bytesOf(image, assets), shown }))
}

// Leaves out the bytes of the pictures past `most` base64 characters together.
function within(items, most) {
  let left = most
  for (const item of items) {
    if (typeof item.picture !== 'string') continue
    if (item.picture.length > left) item.picture = undefined
    else left -= item.picture.length
  }
  return left
}

// Keeps the bytes of an asset that Copilot reports, for the events that name it next.
function remember(event) {
  const asset = event && event.type === 'session.binary_asset' ? event.data : null
  if (!asset || typeof asset.data !== 'string' || asset.data.length > MOST_PICTURE) return
  recent.set(asset.assetId, asset.data)
  recentSize += asset.data.length
  for (const [id, data] of recent) {
    if (recentSize <= MOST_RECENT_ASSETS) break
    recent.delete(id)
    recentSize -= data.length
  }
}

// `session.todos_changed` carries no payload, so fetch the todo list from
// Copilot's session DB and coalesce overlapping refreshes.
function readTasks() {
  if (reading) {
    readAgain = true
    return reading
  }
  reading = session.rpc.plan
    .readSqlTodosWithDependencies()
    .then(
      todos => {
        const rows = todos && Array.isArray(todos.rows) ? todos.rows : []
        tell('tasks', { rows: rows.slice(0, 64).map(row => ({ title: row.title, status: row.status })) })
      },
      () => {},
    )
    .then(() => {
      reading = null
      if (readAgain) {
        readAgain = false
        return readTasks()
      }
    })
  return reading
}

// Send `hello` and `history` first, then flush live events buffered in `early`
// that were not already included in history.
async function hello(early) {
  const facts = { agent: 'copilot', version: process.env.COPILOT_CLI_BINARY_VERSION, cwd: process.cwd() }
  try {
    const current = await session.rpc.model.getCurrent()
    facts.model = current && current.modelId
    facts.effort = current && current.reasoningEffort
    facts.contextTier = current && current.contextTier
  } catch (error) {
    facts.model = undefined
  }
  try {
    facts.mode = await session.rpc.mode.get()
  } catch (error) {
    facts.mode = undefined
  }
  try {
    const permissions = await session.rpc.permissions.getMode()
    facts.permissions = permissions && permissions.mode
  } catch (error) {
    facts.permissions = undefined
  }
  // Copilot reports `session.usage_info` only with a model request, so the link reads the
  // measure that /context shows.
  try {
    const measured = await session.rpc.metadata.contextInfo({ promptTokenLimit: 0, outputTokenLimit: 0, resolveOutputTokenLimit: false })
    const context = measured && measured.contextInfo
    if (context) facts.context = { currentTokens: context.totalTokens, tokenLimit: context.limit }
  } catch (error) {
    facts.context = undefined
  }
  let events = []
  try {
    events = (await session.getEvents()).filter(Boolean)
  } catch (error) {
    events = []
  }
  const assets = new Map()
  for (const event of events) {
    if (event.type === 'session.binary_asset' && event.data) assets.set(event.data.assetId, event.data.data)
  }
  // A finished message holds its whole text, so the history leaves out the pieces it came in.
  const earlier = events
    .filter(event => READ[event.type] && event.type !== 'assistant.message_delta')
    .slice(-HISTORY)
    .map(event => shaped(event, assets))
  let left = MOST_HISTORY_PICTURES
  for (let at = earlier.length - 1; at >= 0; at -= 1) {
    const { attachments, pictures } = earlier[at].data
    left = within([...(attachments || []), ...(pictures || [])], left)
  }
  tell('hello', facts)
  // Each part of the history stays within a batch, apart from one event that is larger alone.
  let part = []
  let size = 0
  for (const event of earlier) {
    const length = JSON.stringify(event).length
    if (part.length > 0 && (part.length >= HISTORY_PART || size + length > MOST_BATCH)) {
      tell('history', { events: part, more: true })
      part = []
      size = 0
    }
    part.push(event)
    size += length
  }
  if (part.length > 0) tell('history', { events: part, more: false })
  const known = new Set(events.map(event => event.id))
  for (const event of early.splice(0)) if (!known.has(event.id)) tell('event', event)
  await readTasks()
  await readQuota()
  await readCredits()
}

// `session.quota.get` gives the quota that the session last received, without a network request.
async function readQuota() {
  let quota = null
  try {
    const known = await session.rpc.quota.get()
    quota = known && known.snapshots && known.snapshots.premium_interactions
  } catch (error) {
    quota = null
  }
  if (!quota) return
  const read = {}
  for (const field of QUOTA) if (quota[field] !== undefined) read[field] = quota[field]
  tell('quota', { quota: read })
}

// The AI credits that the conversation used, which Copilot does not know for every provider, and
// the limit that the person set for it.
async function readCredits() {
  const credits = {}
  try {
    const metrics = await session.rpc.usage.getMetrics()
    const nano = metrics && metrics.totalNanoAiu
    if (metrics && metrics.aiCreditsStatus !== 'unavailable' && Number.isFinite(nano)) credits.used = nano / NANO_PER_CREDIT
  } catch (error) {
    return
  }
  try {
    const snapshot = await session.rpc.metadata.snapshot()
    const limit = snapshot && snapshot.sessionLimits && snapshot.sessionLimits.maxAiCredits
    if (Number.isFinite(limit)) credits.limit = limit
  } catch (error) {}
  tell('credits', credits)
}

// Kodosi's words for a change: `/model [<model>] [--effort=<effort>] [--context=<window>]`, or
// `/rename <name>`. A new model without an effort or a window takes its own.
async function change(command) {
  const text = String(command.text).trim()
  const [name, ...words] = text.split(/\s+/)
  try {
    if (name === '/rename') {
      await session.rpc.name.set({ name: text.slice(name.length).trim() })
    } else if (name === '/model') {
      const given = key => {
        const word = words.find(each => each.startsWith(`--${key}=`))
        return word && word.slice(key.length + 3)
      }
      const model = words.find(each => !each.startsWith('--'))
      const effort = given('effort')
      const context = given('context')
      if (!model && !context) {
        await session.rpc.model.setReasoningEffort({ reasoningEffort: effort })
      } else {
        const current = model ? null : await session.rpc.model.getCurrent()
        const result = await session.rpc.model.switchTo({
          modelId: model || (current && current.modelId),
          ...(effort ? { reasoningEffort: effort } : model && { reasoningEffort: null }),
          ...(context && { contextTier: context }),
        })
        if (result && result.status === 'confirmation_required') throw new Error(result.message || result.status)
      }
    }
    tell('did', { n: command.n })
  } catch (error) {
    tell('did', { n: command.n, error: String((error && error.message) || error) })
  }
}

async function run(command) {
  if (command.do === 'change') return change(command)
  if (command.do === 'stop') {
    // The abort clears the messages that Copilot has not read yet; Kodosi sends them after the stop.
    for (const n of Array.isArray(command.back) ? command.back : []) await takeBack(n)
    try {
      await session.abort()
    } catch (error) {
      tell('did', { stop: true, error: String(error) })
    }
    return
  }
  if (command.do !== 'prompt') return
  try {
    if (command.mode) await session.rpc.mode.set({ mode: String(command.mode) })
    // `immediate` gives the message to the turn that runs, as Enter does in Copilot's terminal.
    const pictures = Array.isArray(command.pictures) ? command.pictures.map(String) : []
    if (command.text || pictures.length > 0) {
      const prompt = String(command.text || '')
      const attachments = pictures.map(path => ({ type: 'file', path, displayName: path.split(/[\\/]/).pop() }))
      const messageId = await session.send({
        prompt,
        ...(attachments.length > 0 && { attachments }),
        ...(command.steer && { mode: 'immediate' }),
      })
      if (command.steer && messageId) steered.set(command.n, { messageId, expectedPrompt: prompt })
    }
    tell('did', { n: command.n })
  } catch (error) {
    tell('did', { n: command.n, error: String((error && error.message) || error) })
  }
}

async function takeBack(n) {
  const message = steered.get(n)
  steered.delete(n)
  if (!message) return
  let result = null
  try {
    result = await session.rpc.queue.withdrawMessage(message)
  } catch (error) {
    result = null
  }
  if (result && result.removed) tell('did', { n, back: true })
}

async function listen() {
  let quick = 0
  while (socket && quick < FAILURES) {
    const began = Date.now()
    let commands = []
    const reply = await post('/v1/next', {})
    try {
      if (reply && reply.ok && reply.text) commands = JSON.parse(reply.text).commands
    } catch (error) {
      commands = []
    }
    if (!Array.isArray(commands)) commands = []
    for (const command of commands) run(command)
    quick = commands.length === 0 && Date.now() - began < QUICK_MS ? quick + 1 : 0
  }
}

async function ask(body) {
  const reply = await post('/v1/ask', body)
  if (!reply || !reply.ok) return { closed: true }
  try {
    return reply.text ? JSON.parse(reply.text) : null
  } catch (error) {
    return { closed: true }
  }
}

// Copilot shows the same prompt in the terminal concurrently; either side can
// answer first. The host ends this wait once the question is gone, as when the
// terminal answered first.
async function wait(kind, request) {
  if (!socket) return null
  asks += 1
  const id = loaded + '-' + asks
  tell('ask', { ask: id, [kind]: brief(request, 0) })
  await settled()
  let answer = null
  let quick = 0
  while (socket && !answer && quick < FAILURES) {
    const began = Date.now()
    answer = await ask({ ask: id })
    quick = !answer && Date.now() - began < QUICK_MS ? quick + 1 : 0
  }
  return answer
}

async function decide(request) {
  const answer = await wait('request', request)
  return answer && answer.decision ? answer.decision : { kind: 'no-result' }
}

// Elicitation and plan-exit hooks have no "defer to terminal" result (unlike
// permissions' `no-result`), so returning a pending promise leaves the
// terminal in control. After the terminal's answer, Copilot takes no other.
const UNANSWERED = new Promise(() => {})

async function form(context) {
  const answer = await wait('form', { message: context.message, requestedSchema: context.requestedSchema })
  if (answer && answer.decision) return answer.decision
  return answer && answer.closed ? { action: 'cancel' } : UNANSWERED
}

// Approving autopilot in the terminal enables approve-all for the session;
// mirror that here when autopilot is chosen from Kodosi.
async function plan(request) {
  const answer = await wait('plan', request)
  const decision = answer && answer.decision
  if (decision && decision.approved && String(decision.selectedAction).startsWith('autopilot')) {
    try {
      await session.rpc.permissions.setApproveAll({ enabled: true, source: 'autopilot_confirmation' })
    } catch (error) {
      tell('did', { plan: decision.selectedAction, error: String(error) })
    }
  }
  if (decision) return decision
  return answer && answer.closed ? { approved: false } : UNANSWERED
}

if (socket && sessionId) {
  session = await joinSession({
    events: { streaming: true },
    permissions: { onRequest: decide },
    interaction: { onElicitationRequest: form, onExitPlanModeRequest: plan },
  })
  const early = []
  let started = false
  session.on(event => {
    if (event && event.type === 'session.todos_changed' && started) readTasks()
    if (event && event.type === 'session.session_limits_changed' && started) readCredits()
    if (event && event.type === 'session.idle') {
      steered.clear()
      if (started) {
        readQuota()
        readCredits()
      }
    }
    remember(event)
    const shown = shaped(event, recent)
    if (!shown) return
    if (started) tell('event', shown)
    else early.push(shown)
  })
  await hello(early)
  started = true
  for (const event of early.splice(0)) tell('event', event)
  listen()
}
