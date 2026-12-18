import { joinSession } from '@microsoft/copilot-sdk/extension'
import fs from 'node:fs'
import http from 'node:http'

import { MOST_BATCH, brief, commandList, display, mcpInput, nextBatch, optional } from './chat.mjs'

const VERSION = 1
const QUICK_MS = 200
const STOP_MS = 5000
const FAILURES = 3
const HISTORY = 1000
const HISTORY_PART = 40
const MOST_PICTURE = 4 * 1024 * 1024
const MOST_EVENT_PICTURES = 6 * 1024 * 1024
const MOST_HISTORY_PICTURES = 32 * 1024 * 1024
const READABLE_PICTURE = /\.(png|jpe?g|gif|webp)$/i
const KEPT_PICTURE = /(^|[\\/])picture-[0-9a-f]{16}\.(png|jpg|gif|webp)$/
const MOST_RECENT_ASSETS = 32 * 1024 * 1024
const MOST_MISSING = 400
const recent = new Map()
const missing = []
let recentSize = 0
const READ = {
  'user.message': ['content'],
  'assistant.message_start': ['messageId'],
  'assistant.message_delta': ['messageId', 'deltaContent'],
  'assistant.message': ['messageId', 'content'],
  'assistant.reasoning_delta': ['reasoningId', 'deltaContent'],
  'assistant.reasoning': ['reasoningId', 'content'],
  'assistant.turn_start': ['turnId'],
  'assistant.turn_end': ['turnId'],
  'assistant.idle': ['aborted'],
  'assistant.server_tool_progress': ['kind', 'outputIndex', 'status'],
  'assistant.service_tier_wait': ['turnId', 'discardedMessageIds', 'discardedReasoningIds'],
  'session.compaction_start': ['compactionAttemptId', 'trigger'],
  'session.compaction_complete': ['compactionAttemptId', 'trigger', 'success', 'error'],
  'session.idle': ['aborted'],
  'session.error': ['errorType', 'message'],
  abort: [],
  'tool.execution_start': ['toolCallId', 'toolName', 'arguments', 'toolTitle', 'mcpServerName', 'mcpToolName', 'mcpServerDisplayName'],
  'tool.shell_output': ['toolCallId', 'text'],
  'tool.execution_progress': ['toolCallId', 'progressMessage'],
  'tool.execution_complete': ['toolCallId', 'success'],
  'permission.completed': ['toolCallId', 'result'],
  'elicitation.requested': ['requestId', 'toolCallId'],
  'elicitation.completed': ['requestId', 'action', 'content'],
  'exit_plan_mode.completed': ['requestId', 'approved'],
  'subagent.started': ['toolCallId', 'agentName', 'agentDisplayName', 'executionMode'],
  'subagent.completed': ['toolCallId', 'cancelled'],
  'subagent.failed': ['toolCallId'],
  'session.usage_info': ['tokenLimit', 'currentTokens'],
  'session.context_cleared': [],
  'session.context_changed': ['cwd'],
  'session.model_change': ['newModel', 'reasoningEffort', 'contextTier'],
  'session.mode_changed': ['newMode'],
  'session.permissions_changed': ['mode'],
}
const QUOTA = ['remainingPercentage', 'isUnlimitedEntitlement', 'usageAllowedWithExhaustedQuota', 'resetDateEpochMs']
const NANO_PER_CREDIT = 1e9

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
const steered = new Map()
let idle = 0
let early = []
let restoring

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

function flush() {
  if (sending) return
  if (pending.length === 0 || !socket) {
    for (const done of drained.splice(0)) done()
    return
  }
  sending = true
  batch += 1
  send(batch, nextBatch(pending))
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

function settled() {
  if (!sending && pending.length === 0) return Promise.resolve()
  return new Promise(resolve => {
    drained.push(resolve)
    flush()
  })
}

function shaped(event, assets) {
  const fields = event && READ[event.type]
  if (!fields) return null
  const raw = event.data || {}
  const thinking = event.type === 'assistant.reasoning' || event.type === 'assistant.reasoning_delta'
  if (thinking && (event.agentId || typeof raw.reasoningId !== 'string' || raw.reasoningId.length > 400)) return null
  if (raw.fusion && !raw.fusion.commitId &&
      (thinking || event.type === 'assistant.message_start' || event.type === 'assistant.message_delta')) return null
  const message = event.type === 'user.message' || event.type === 'assistant.message'
  const data = {}
  for (const field of fields) {
    if (raw[field] === undefined) continue
    if (field === 'discardedMessageIds' || field === 'discardedReasoningIds') {
      if (Array.isArray(raw[field])) data[field] = raw[field].filter(id => typeof id === 'string' && id.length <= 400).slice(-400)
    } else if (event.type === 'user.message' && field === 'content') {
      data[field] = display(raw[field], 64 * 1024)
    } else if (thinking || field === 'deltaContent' || (message && field === 'content')) {
      data[field] = display(raw[field])
    } else if (field === 'result' && event.type === 'permission.completed') {
      data.result = { kind: typeof raw.result?.kind === 'string' ? raw.result.kind : undefined }
    } else if (field === 'arguments' && (raw.mcpServerName || raw.mcpToolName || raw.mcpServerDisplayName)) {
      data.arguments = mcpInput(raw.arguments)
    } else {
      data[field] = brief(raw[field])
    }
  }
  if (event.type === 'assistant.message' && !event.agentId && Array.isArray(raw.citations?.sources)) {
    data.sources = raw.citations.sources.slice(0, 64).filter(source => typeof source?.url === 'string' && source.url.length <= 2048)
      .slice(0, 16).map(({ url, title }) => ({ url, title: display(title, 400) }))
  }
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
    const protectedResult = raw.result?.sensitivityLabel?.isEncrypted === true
    const result = protectedResult ? undefined : raw.result
    if (!protectedResult && raw.success && Array.isArray(raw.fileEdits)) {
      const files = raw.fileEdits.filter(edit => (edit?.kind === 'create' || edit?.kind === 'edit') &&
        typeof edit.path === 'string' && (READABLE_PICTURE.test(edit.path) || /\.(svg|bmp)$/i.test(edit.path)))
      if (files.length) data.pictureFiles = files.slice(0, 8).map(file => display(file.path.split(/[\\/]/).pop(), 400))
    }
    const exitCode = raw.shellExecution?.exitCode
    if (Number.isSafeInteger(exitCode)) data.shellExecution = { exitCode }
    if (result) {
      data.result = {}
      for (const key of ['content', 'detailedContent']) {
        if (typeof result[key] === 'string') data.result[key] = brief(result[key])
      }
    }
    if (typeof raw.error?.message === 'string') data.error = { message: brief(raw.error.message) }
    data.pictures = picturesOf(result, assets)
    within(data.pictures, MOST_EVENT_PICTURES)
  }
  return { type: event.type, data, id: event.id, agent: event.agentId, at: Date.parse(event.timestamp) || undefined }
}

function pictureFile(path) {
  if (typeof path !== 'string' || !READABLE_PICTURE.test(path)) return undefined
  try {
    if (Math.ceil(fs.statSync(path).size / 3) * 4 > MOST_PICTURE) return undefined
    return fs.readFileSync(path).toString('base64')
  } catch (error) {
    return undefined
  }
}

function bytesOf(blob, assets) {
  if (!blob || typeof blob !== 'object') return undefined
  const data = typeof blob.data === 'string' && blob.data ? blob.data : assets.get(blob.assetId)
  return typeof data === 'string' && data.length > 0 && data.length <= MOST_PICTURE ? data : undefined
}

function picturesOf(result, assets) {
  const images = list => (Array.isArray(list) ? list : []).filter(item => item && item.type === 'image')
  const contents = images(result && result.contents)
  const forModel = images(result && result.binaryResultsForLlm)
  const shown = forModel.length === 0
  return (shown ? contents : forModel).slice(0, 8).map((image, index) => {
    const sources = !shown && contents.length === forModel.length ? [image, contents[index]] : [image]
    const refs = []
    for (const source of sources) {
      const picture = bytesOf(source, assets)
      if (picture) return { picture, shown }
      const { assetId, byteLength } = source
      if (typeof assetId === 'string' && assetId && assetId.length <= 128 && Number.isSafeInteger(byteLength) && byteLength > 0) {
        const size = Math.ceil(byteLength / 3) * 4
        if (size <= MOST_PICTURE) refs.push({ assetId, size })
      }
    }
    return refs.length ? { refs, shown } : { shown }
  })
}

function within(items, most) {
  let left = most
  for (const item of items) {
    if (item.refs) {
      // Only one version can fill the slot. Reserve the largest that still fits.
      item.refs = item.refs.filter(ref => ref.size <= left)
      if (item.refs.length) left -= Math.max(...item.refs.map(ref => ref.size))
      else delete item.refs
    } else if (item.picture?.length > left) delete item.picture
    else left -= item.picture?.length ?? 0
  }
  return left
}

// Resolve what arrived during restore before committing the remaining slots to the late queue.
function trackPictures(event, assets, replay) {
  const { pictures, toolCallId } = event.data
  if (!pictures) return
  pictures.forEach((item, index) => {
    if (!item.refs) return
    for (const { assetId, size } of item.refs) {
      const bytes = recent.get(assetId) ?? assets?.get(assetId)
      if (typeof bytes === 'string' && bytes.length && bytes.length <= size) {
        item.picture = bytes
        break
      }
    }
    item.picture ??= replay?.[index]?.picture
    if (item.picture) delete item.refs
  })
  if (replay) within(pictures, MOST_EVENT_PICTURES)
  pictures.forEach((item, index) => {
    const { refs } = item
    delete item.refs
    if (!refs || event.agent || typeof toolCallId !== 'string' || toolCallId.length > 400) return
    if (missing.length >= MOST_MISSING) missing.shift()
    missing.push({ refs, call: toolCallId, index })
  })
}

function remember(event) {
  const asset = event && event.type === 'session.binary_asset' ? event.data : null
  if (!asset || typeof asset.assetId !== 'string' || !asset.assetId || asset.assetId.length > 128 ||
      typeof asset.data !== 'string' || !asset.data.length || asset.data.length > MOST_PICTURE) return
  recentSize -= recent.get(asset.assetId)?.length ?? 0
  recent.set(asset.assetId, asset.data)
  recentSize += asset.data.length
  for (const [id, data] of recent) {
    if (recentSize <= MOST_RECENT_ASSETS && recent.size <= HISTORY) break
    recent.delete(id)
    recentSize -= data.length
  }
  const slots = []
  for (let i = missing.length - 1; i >= 0; i--) {
    const { refs, call, index } = missing[i]
    if (!refs.some(ref => ref.assetId === asset.assetId && asset.data.length <= ref.size)) continue
    missing.splice(i, 1)
    slots.push({ call, index })
  }
  if (slots.length) tell('picture', { picture: asset.data, slots })
}

function readings(kind, read) {
  let active = null
  let again = false
  return async () => {
    const transcript = restoring
    if (active === transcript) {
      again = true
      return
    }
    active = transcript
    do {
      again = false
      const fields = await optional(read)
      if (transcript !== restoring) return
      if (fields && !again) tell(kind, fields)
    } while (again)
    active = null
  }
}

const readTasks = readings('tasks', async () => {
  const todos = await session.rpc.plan.readSqlTodosWithDependencies()
  if (!todos) return
  const rows = Array.isArray(todos.rows) ? todos.rows : []
  return { rows: rows.slice(0, 64).map(row => ({ title: row.title, status: row.status })) }
})

const readCommands = readings('commands', async () => {
  const { commands } = await session.rpc.commands.list()
  return { commands: commandList(commands).map(({ name, description, input, kind }) => ({
    name, description: display(description, 400), hint: display(input?.hint, 400), origin: display(kind, 400),
  })) }
})

const readQuota = readings('quota', async () => {
  const known = await session.rpc.quota.get()
  const quota = known?.snapshots?.premium_interactions
  if (!quota) return
  const read = {}
  for (const field of QUOTA) if (quota[field] !== undefined) read[field] = quota[field]
  return { quota: read }
})

const readCredits = readings('credits', async () => {
  const [metrics, snapshot] = await Promise.all([
    optional(() => session.rpc.usage.getMetrics()),
    optional(() => session.rpc.metadata.snapshot()),
  ])
  if (!metrics) return
  const credits = {}
  if (metrics.aiCreditsStatus !== 'unavailable' && Number.isFinite(metrics.totalNanoAiu)) {
    credits.used = metrics.totalNanoAiu / NANO_PER_CREDIT
  }
  const limit = snapshot?.sessionLimits?.maxAiCredits
  if (Number.isFinite(limit)) credits.limit = limit
  return credits
})

async function hello() {
  const [current, mode, permissions, measured] = await Promise.all([
    optional(() => session.rpc.model.getCurrent()),
    optional(() => session.rpc.mode.get()),
    optional(() => session.rpc.permissions.getMode()),
    optional(() => session.rpc.metadata.contextInfo({ promptTokenLimit: 0, outputTokenLimit: 0, resolveOutputTokenLimit: false })),
  ])
  const context = measured?.contextInfo
  await restore({
    agent: 'copilot',
    session: session.sessionId,
    cwd: process.cwd(),
    model: current?.modelId,
    effort: current?.reasoningEffort,
    contextTier: current?.contextTier,
    mode,
    permissions: permissions?.mode,
    context: context && { currentTokens: context.totalTokens, tokenLimit: context.limit },
  })
}

async function restore(facts) {
  let events, arriving
  do {
    const retrying = arriving === early
    arriving = early
    try {
      events = (await session.getEvents()).filter(Boolean)
    } catch {
      // Retry a failed read once per snapshot. An empty journal is a valid
      // rewind. Never reconstruct it from the withdrawn conversation.
      events = retrying ? [] : null
    }
  } while (!events || arriving !== early)
  const live = new Set(arriving.map(event => event.id).filter(Boolean))
  const assets = new Map()
  const replay = new Map()
  for (const event of events) {
    if (event.type === 'session.binary_asset' && event.data) assets.set(event.data.assetId, event.data.data)
    if (event.type === 'tool.execution_complete' && live.has(event.id)) replay.set(event.id, event)
  }
  const earlier = events
    .filter(event => !live.has(event.id) && READ[event.type] && event.type !== 'assistant.message_delta' && event.type !== 'assistant.reasoning_delta')
    .slice(-HISTORY)
    .map(event => shaped(event, assets))
    .filter(Boolean)
  let left = MOST_HISTORY_PICTURES
  for (let at = earlier.length - 1; at >= 0; at -= 1) {
    const { attachments, pictures } = earlier[at].data
    left = within([...(attachments || []), ...(pictures || [])], left)
  }
  if (facts) tell('hello', facts)
  let part = []
  let size = 0
  for (const event of earlier) {
    trackPictures(event)
    const length = JSON.stringify(event).length
    if (part.length > 0 && (part.length >= HISTORY_PART || size + length > MOST_BATCH)) {
      tell('history', { events: part, more: true })
      part = []
      size = 0
    }
    part.push(event)
    size += length
  }
  tell('history', { events: part, more: false })
  early = null
  for (const event of arriving) {
    const earlier = replay.get(event.id)
    const resolved = earlier && earlier.data?.toolCallId === event.data.toolCallId && event.data.pictures?.some(item => item.refs)
      ? shaped(earlier, assets).data.pictures : undefined
    trackPictures(event, assets, resolved)
    tell('event', event)
  }
  readCommands()
  readTasks()
  readQuota()
  readCredits()
}

function reason(error) {
  return String(error?.message || error)
}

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
    tell('did', { n: command.n, error: reason(error) })
  }
}

async function run(command) {
  const loadedHistory = restoring
  if (command.do === 'change') return change(command)
  if (command.do === 'command') {
    try {
      const result = await session.rpc.commands.enqueue({ command: command.text })
      if (loadedHistory === restoring) tell('did', { n: command.n, terminal: !result.queued })
    } catch (error) {
      if (loadedHistory === restoring) tell('did', { n: command.n, error: reason(error) })
    }
    return
  }
  if (command.do === 'stop') {
    // Copilot's abort drops unread messages, so they are withdrawn first and resent after the stop.
    const before = idle
    let interrupted = false
    let timer
    const expired = new Error()
    const timeout = new Promise((_, reject) => { timer = setTimeout(() => reject(expired), STOP_MS) })
    try {
      for (const n of command.back) {
        if (await takeBack(n, timeout)) interrupted = true
      }
      if (!interrupted && idle === before) await Promise.race([session.abort(), timeout])
      if (loadedHistory === restoring) tell('did', { stop: true })
    } catch (error) {
      if (loadedHistory === restoring) tell('did', error === expired ? { stop: true, timedOut: true } : { stop: true, error: reason(error) })
    } finally {
      clearTimeout(timer)
    }
    return
  }
  if (command.do !== 'prompt') return
  try {
    if (command.mode) await session.rpc.mode.set({ mode: String(command.mode) })
    if (loadedHistory !== restoring) return
    const pictures = Array.isArray(command.pictures) ? command.pictures.map(String) : []
    if (command.text || pictures.length > 0) {
      const prompt = String(command.text || '')
      const attachments = pictures.map(path => ({ type: 'file', path, displayName: path.split(/[\\/]/).pop() }))
      const receipt = session.send({
        prompt,
        ...(attachments.length > 0 && { attachments }),
        ...(command.steer && { mode: 'immediate' }),
      })
      if (command.steer) steered.set(command.n, { receipt, expectedPrompt: prompt })
      await receipt
    }
    tell('did', { n: command.n })
  } catch (error) {
    steered.delete(command.n)
    tell('did', { n: command.n, error: reason(error) })
  }
}

async function takeBack(n, timeout) {
  const message = steered.get(n)
  if (!message) return false
  const messageId = await Promise.race([message.receipt.catch(() => null), timeout])
  if (!messageId || steered.get(n) !== message) return false
  message.withdrawal ??= session.rpc.queue.withdrawMessage({ messageId, expectedPrompt: message.expectedPrompt })
    .catch(error => {
      message.withdrawal = null
      throw error
    })
  const result = await Promise.race([message.withdrawal, timeout])
  steered.delete(n)
  if (result.removed) tell('did', { n, back: true })
  return result.interrupted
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
    if (!early) {
      for (const command of commands) run(command)
    }
    if (commands.length === 0 && Date.now() - began < QUICK_MS) {
      quick += 1
      if (quick < FAILURES) await new Promise(resolve => setTimeout(resolve, 100))
    } else {
      quick = 0
    }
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

async function wait(kind, request) {
  if (early) {
    const ready = restoring
    await ready
    if (ready !== restoring) return { closed: true }
  }
  if (!socket) return null
  asks += 1
  const id = loaded + '-' + asks
  tell('ask', { ask: id, [kind]: brief(request) })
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

const UNANSWERED = new Promise(() => {})

async function form(context) {
  const answer = await wait('form', { message: context.message, requestedSchema: context.requestedSchema })
  if (answer && answer.decision) return answer.decision
  return answer && answer.closed ? { action: 'cancel' } : UNANSWERED
}

async function plan(request) {
  const answer = await wait('plan', request)
  const decision = answer && answer.decision
  if (decision && decision.approved && String(decision.selectedAction).startsWith('autopilot')) {
    try {
      await session.rpc.permissions.setApproveAll({ enabled: true, source: 'autopilot_confirmation' })
    } catch (error) {
      tell('did', { plan: decision.selectedAction, error: reason(error) })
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
  session.on(event => {
    if (event?.type === 'session.snapshot_rewind') {
      const loading = early !== null
      early = []
      idle += 1
      steered.clear()
      recent.clear()
      missing.length = 0
      recentSize = 0
      if (!loading) {
        tell('rewind')
        restoring = restore()
      }
      return
    }
    if (event && event.type === 'session.todos_changed' && !early) readTasks()
    if (event && event.type === 'session.session_limits_changed' && !early) readCredits()
    if (!event?.agentId && (event?.type === 'assistant.idle' || event?.type === 'session.idle')) {
      idle += 1
      steered.clear()
      if (!early && event.type === 'session.idle') {
        readQuota()
        readCredits()
      }
    }
    remember(event)
    const shown = shaped(event, recent)
    if (!shown) return
    if (early) early.push(shown)
    else {
      trackPictures(shown)
      tell('event', shown)
    }
  })
  restoring = hello()
  await restoring
  await settled()
  listen()
}
