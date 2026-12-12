// Claude Code turns off backgrounding and live output for tools with tool.call or tool.run hooks.

const VERSION = 1
const QUICK_MS = 200
const FAILURES = 3
const HISTORY = 1000
const HISTORY_PART = 20
const ASKED = 64
const COMMAND_WORDS = 160
const DISPLAY_WORDS = 48 * 1024
const SHOWN_MS = 1500
const PICKERS = new Set(['rewind'])
// A UTF-16 unit can take 3 UTF-8 bytes, so this keeps a batch under the host's 8 MiB limit.
const MOST_BATCH = 2 * 1024 * 1024
const MOST_PICTURE = 4 * 1024 * 1024
const MOST_ROW_PICTURES = 6 * 1024 * 1024
const MOST_HISTORY_PICTURES = 32 * 1024 * 1024
const pending = []
const early = []
const drained = []
const moved = []
const asked = new Map()
const loaded = Date.now().toString(36)
let socket = ''
let sessionId = ''
let turn = ''
let stopping = false
let sending = false
let greeting = false
let failures = 0
let batch = 0
let asks = 0
let mode = ''
let bypass = false
let turns = 0
let picking = 0
let chosen = ''

function post($, path, body) {
  return $.http.fetch('http://kodosi' + path, {
    method: 'POST',
    socketPath: socket,
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ v: VERSION, terminal: sessionId, link: loaded, ...body }),
  })
}

function flush($) {
  if (sending) return
  if (pending.length === 0 || !socket) {
    for (const done of drained.splice(0)) done()
    return
  }
  sending = true
  batch += 1
  send($, batch, nextBatch())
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

function send($, number, events) {
  const sent = reply => {
    if (reply && reply.ok) failures = 0
    else failures += 1
    if (failures >= FAILURES || (reply && reply.status === 410)) {
      socket = ''
      pending.length = 0
    } else if (failures > 0) {
      send($, number, events)
      return
    }
    sending = false
    flush($)
  }
  post($, '/v1/events', { batch: number, events }).then(sent, () => sent(null))
}

function tell($, kind, fields) {
  if (!socket) return
  const event = { k: kind, t: Date.now(), ...fields }
  if (greeting) {
    early.push(event)
    return
  }
  pending.push(event)
  flush($)
}

function newMode($, to, from, fields) {
  if (typeof to !== 'string' || !to) return
  mode = to
  if (to === 'bypassPermissions' || from === 'bypassPermissions') bypass = true
  tell($, 'mode', { mode: to, from: typeof from === 'string' ? from : undefined, ...fields })
}

async function modesOff($) {
  try {
    const permissions = (await $.settings.read({ key: 'permissions' })) || {}
    return {
      autoOff: (await $.settings.read({ key: 'disableAutoMode' })) === 'disable' || permissions.disableAutoMode === 'disable',
      bypassOff: permissions.disableBypassPermissionsMode === 'disable',
    }
  } catch (error) {
    return {}
  }
}

async function prompts($) {
  try {
    return await $.session.turns()
  } catch (error) {
    return turns
  }
}

async function slashCommands($) {
  try {
    return (await $.command.list())
      .filter(command => !command.name.startsWith('_'))
      .map(command => ({
        name: command.name,
        description: String(command.description || '').slice(0, COMMAND_WORDS),
        origin: display(command.plugin || command.source, COMMAND_WORDS),
        hint: display(command.argumentHint, COMMAND_WORDS),
      }))
  } catch (error) {
    return []
  }
}

function reason(error) {
  const words = String(error && error.message ? error.message : error).replace(/^[\w-]+: \$\.[\w.]+: /, '')
  return words.charAt(0).toUpperCase() + words.slice(1)
}

function settled($) {
  if (!sending && pending.length === 0) return Promise.resolve()
  return new Promise(resolve => {
    drained.push(resolve)
    flush($)
  })
}

function brief(value, depth) {
  if (typeof value === 'string') return value.length > 8000 ? value.slice(0, 4000) + '\n…\n' + value.slice(-3600) : value
  if (value === null || typeof value !== 'object' || depth > 6) return value
  if (Array.isArray(value)) return value.slice(0, 100).map(each => brief(each, depth + 1))
  const out = {}
  for (const key of Object.keys(value)) out[key] = brief(value[key], depth + 1)
  return out
}

function display(value, limit) {
  if (typeof value !== 'string') return undefined
  if (value.length <= limit) return value
  const last = value.charCodeAt(limit - 1)
  return value.slice(0, last >= 0xd800 && last <= 0xdbff ? limit - 1 : limit)
}

function toolInput(name, input) {
  if (typeof name !== 'string' || !name.startsWith('mcp__')) return brief(input, 0)
  const out = {}
  for (const key of ['query', 'pattern', 'path', 'filename', 'owner', 'repo', 'name', 'title', 'url']) {
    const value = input?.[key]
    if (typeof value === 'string' && (key !== 'url' || value.length <= 2048)) out[key] = display(value, key === 'url' ? 2048 : 400)
  }
  return out
}

function source(hit) {
  if (!hit || typeof hit.url !== 'string' || hit.url.length > 2048) return []
  return [{ title: display(hit.title, COMMAND_WORDS), url: hit.url }]
}

function searchSources(result) {
  if (!Array.isArray(result?.results)) return undefined
  const sources = []
  for (const group of result.results.slice(0, 64)) {
    if (!Array.isArray(group?.content)) continue
    sources.push(...group.content.slice(0, 16 - sources.length).flatMap(source))
    if (sources.length === 16) break
  }
  return sources
}

function blocks(content, visible = false, left = { pictures: MOST_ROW_PICTURES }) {
  if (typeof content === 'string') return [{ type: 'text', text: brief(content, 0) }]
  if (!Array.isArray(content)) return []
  return content.slice(0, 100).map(block => {
    if (!block || typeof block !== 'object') return { type: 'unknown' }
    if ((block.type === 'text' || block.type === 'thinking') && Array.isArray(block.annotations?.audience) && !block.annotations.audience.includes('user')) return { type: 'unknown' }
    if (block.type === 'text') {
      const sources = visible && Array.isArray(block.citations) ? block.citations
        .slice(0, 64).filter(citation => citation?.type === 'web_search_result_location').flatMap(source).slice(0, 16) : undefined
      return { type: 'text', text: typeof block.text === 'string' ? brief(block.text, 0) : '', sources }
    }
    if (visible && block.type === 'thinking' && block.display !== 'omitted' && typeof block.signature === 'string' && block.signature && typeof block.thinking === 'string') {
      return { type: 'thinking', text: display(block.thinking, DISPLAY_WORDS) }
    }
    if (block.type === 'tool_use') return { type: 'tool_use', id: block.id, name: block.name, input: toolInput(block.name, block.input) }
    if (block.type === 'tool_result') {
      return { type: 'tool_result', tool_use_id: block.tool_use_id, is_error: block.is_error === true, content: blocks(block.content, false, left) }
    }
    if (block.type === 'image') return { type: 'image', picture: picture(block.source, left) }
    return { type: String(block.type) }
  })
}

function picture(source, left) {
  const data = source && source.type === 'base64' ? source.data : undefined
  if (typeof data !== 'string' || data.length > MOST_PICTURE || data.length > left.pictures) return undefined
  left.pictures -= data.length
  return data
}

function unpictured(response) {
  if (!response || response.type !== 'image' || !response.file) return response
  const { base64, ...file } = response.file
  return { ...response, file }
}

function resultPictures(result, left) {
  return (Array.isArray(result) ? result : [result])
    .filter(image => image && image.type === 'image')
    .slice(0, 8)
    .map(image => ({
      type: 'image',
      picture: picture(image.file ? { type: 'base64', data: image.file.base64 } : image.source, left),
    }))
}

function earlier(rows) {
  const out = []
  for (const row of Array.isArray(rows) ? rows : []) {
    if (!row || (!row.text && !(row.toolUses && row.toolUses.length))) continue
    const left = { pictures: MOST_ROW_PICTURES }
    out.push({
      role: row.role,
      text: brief(row.text, 0),
      uuid: row.uuid,
      toolUses: (row.toolUses || []).map(use => ({
        tool: use.tool,
        input: toolInput(use.tool, use.input),
        text: brief(use.text, 0),
        isError: use.isError === true,
        pictures: resultPictures(use.result, left),
        sources: use.tool === 'WebSearch' ? searchSources(use.result) : undefined,
      })),
    })
  }
  const left = { pictures: MOST_HISTORY_PICTURES }
  for (const row of out.slice().reverse()) {
    for (const use of row.toolUses) {
      for (const image of use.pictures) image.picture = picture({ type: 'base64', data: image.picture }, left)
    }
  }
  return out
}

async function hello($, rewound) {
  greeting = true
  const facts = { agent: 'claude', rewound: rewound || undefined }
  let rows = []
  let read = true
  try {
    facts.session = await $.session.id()
    facts.model = await $.session.model()
    facts.cwd = await $.session.cwd()
    facts.usage = await $.session.usage()
    Object.assign(facts, await modesOff($))
    facts.commands = await slashCommands($)
    facts.settings = await offersSettings($)
    turns = await prompts($)
    rows = earlier(await $.session.messages({ last: HISTORY }))
  } catch (error) {
    read = false
  }
  greeting = false
  if (read || !rewound) {
    if (picking) tell($, 'did', { n: picking })
    picking = 0
    facts.mode = mode || undefined
    facts.bypass = bypass
    tell($, 'hello', facts)
    const arriving = new Set(early.filter(event => event.k === 'row' && event.uuid).map(event => event.uuid))
    let part = []
    let size = 0
    for (const row of rows) {
      if (arriving.has(row.uuid)) continue
      const length = JSON.stringify(row).length
      if (part.length > 0 && (part.length >= HISTORY_PART || size + length > MOST_BATCH)) {
        tell($, 'history', { rows: part })
        part = []
        size = 0
      }
      part.push(row)
      size += length
    }
    if (part.length > 0) tell($, 'history', { rows: part })
  }
  pending.push(...early.splice(0))
  flush($)
}

// Claude rejects outstanding timers when it unloads the plugin.
async function pause($, ms) {
  try {
    await $.clock.sleep(ms)
    return true
  } catch {
    return false
  }
}

async function stop($) {
  if (!turn || stopping) return
  stopping = true
  try {
    await $.turn.abort({ turnId: turn })
  } catch (error) {
    stopping = false
    return
  }
  for (let waited = 0; waited < 20; waited += 1) {
    while (moved.length > 0) {
      const command = moved.shift()
      let ok = false
      try {
        const stopped = await $.tool.call({ tool: 'TaskStop', task_id: command.task })
        ok = !(stopped && stopped.deny)
      } catch (error) {
        ok = false
      }
      tell($, 'halted', { id: command.call, ok })
    }
    if (!(await pause($, 50))) break
  }
  stopping = false
  moved.length = 0
}

async function offersSettings($) {
  try {
    await $.config.list()
    return true
  } catch (error) {
    return false
  }
}

async function settings($) {
  let rows = []
  try {
    rows = await $.config.list()
  } catch (error) {
    rows = []
  }
  tell($, 'settings', { rows: Array.isArray(rows) ? rows : [] })
}

async function set($, command) {
  const key = String(command.key)
  try {
    const result = await $.config.set({ key, value: command.value })
    if (result && result.deny !== undefined) {
      tell($, 'set', { key, deny: String(result.deny) })
      return
    }
    tell($, 'set', { key, value: result && result.value !== undefined ? result.value : command.value })
  } catch (error) {
    tell($, 'set', { key, deny: reason(error) })
    return
  }
  settings($)
}

function run($, command) {
  if (command.do === 'stop') stop($)
  if (command.do === 'settings') settings($)
  if (command.do === 'set') set($, command)
  if (command.do !== 'prompt' && command.do !== 'change') return
  if (picking) tell($, 'did', { n: picking })
  picking = 0
  const text = String(command.text)
  const slash = !command.literal && /^\s*\/(\S+)\s*([\s\S]*)$/.exec(text)
  const model = slash && slash[1] === 'model' ? slash[2].trim().toLowerCase() : ''
  if (model) chosen = model
  const sent = slash ? $.command.run({ command: slash[1], args: slash[2] }) : $.prompt.submit({ text, asUser: true })
  let ended = false
  sent.then(
    result => {
      const drop = result && result.drop ? String(result.drop) : undefined
      if (slash && PICKERS.has(slash[1]) && !drop) {
        picking = command.n
        tell($, 'waits', { n: command.n, picker: true })
      } else tell($, 'did', { n: command.n, drop })
    },
    error => tell($, 'did', { n: command.n, error: reason(error) }),
  ).finally(() => {
    ended = true
    if (model && chosen === model) chosen = ''
  })
  if (slash) {
    pause($, SHOWN_MS).then(elapsed => {
      if (elapsed && !ended && !turn) tell($, 'waits', { n: command.n })
    })
  }
}

async function listen($) {
  let quick = 0
  while (socket && quick < FAILURES) {
    const began = Date.now()
    let commands = []
    try {
      const reply = await post($, '/v1/next', {})
      if (reply.ok && reply.text) commands = JSON.parse(reply.text).commands
    } catch (error) {
      commands = []
    }
    if (!Array.isArray(commands)) commands = []
    for (const command of commands) run($, command)
    if (commands.length === 0 && Date.now() - began < QUICK_MS) {
      quick += 1
      if (quick < FAILURES && !(await pause($, 100))) return
    } else {
      quick = 0
    }
  }
}

async function ask($, id, signal) {
  await settled($)
  let quick = 0
  while (socket && !signal.aborted && quick < FAILURES) {
    const began = Date.now()
    try {
      const reply = await post($, '/v1/ask', { ask: id })
      if (!reply.ok) return
      const answer = reply.text && JSON.parse(reply.text)
      if (answer) return answer.decision
    } catch (error) {
      return
    }
    quick = Date.now() - began < QUICK_MS ? quick + 1 : 0
  }
}

// PermissionRequest omits tool_use_id. Keep identical checks in arrival
// order within the agent that made them.
function takeCall(e) {
  const input = JSON.stringify(e.tool_input)
  for (const [id, check] of asked) {
    if (check.agent === e.agent_id && check.tool === e.tool_name && check.input === input) {
      asked.delete(id)
      return id
    }
  }
}

export function register(on) {
  on('session.start', async ($, e, next) => {
    const started = await next(e)
    const link = e.isInteractive ? (await $.env.get('KODOSI_AGENT_LINK')) || '' : ''
    const id = link ? (await $.env.get('KODOSI_SESSION_ID')) || '' : ''
    if (!id) return started
    sessionId = id
    socket = link
    failures = 0
    await hello($)
    await settled($)
    listen($)
    return started
  })

  on('session.end', async ($, e, next) => {
    asked.clear()
    tell($, 'end', { reason: e.reason })
    const ended = await next(e)
    if (socket && (e.reason === 'clear' || e.reason === 'resume')) hello($)
    return ended
  })

  on('session.stop', async ($, e, next) => {
    tell($, 'stop', {})
    return next(e)
  })

  on('session.measure', async ($, e, next) => {
    tell($, 'measure', { context: e.context, limits: e.rateLimits, cost: e.cost })
    return next(e)
  })

  on('session.append', async ($, e, next) => {
    const door = e.door
    const message = e.message || {}
    if (door === 'prompt' || door === 'command' || door === 'response' || door === 'tool-result') {
      tell($, 'row', {
        door,
        origin: e.origin,
        uuid: e.uuid,
        agent: e.agentId,
        content: blocks(message.content, door === 'response' && !e.agentId),
      })
    } else if (message.type === 'system' && message.name === 'away_summary' && !e.agentId) {
      tell($, 'recap', { uuid: e.uuid, content: blocks(message.content) })
    }
    return next(e)
  })

  on('turn.start', async ($, e, next) => {
    if (!e.agentId) {
      turn = e.turnId
      turns = await prompts($)
    }
    tell($, 'turn', { agent: e.agentId })
    return next(e)
  })

  on('prompt.change', async ($, e, next) => {
    const changed = await next(e)
    if (socket && !greeting && (await prompts($)) < turns) hello($, true)
    return changed
  })

  on('turn.step', async function* ($, e, next) {
    if (!socket || e.agentId) return yield* next(e)
    const stream = next(e)
    tell($, 'step', { model: e.model, effort: e.effort })
    let item
    try {
      item = await stream.next()
      while (!item.done) {
        const piece = item.value
        if (piece.kind === 'text') tell($, 'text', { block: piece.index, text: piece.text })
        else if (piece.kind === 'tool') tell($, 'tool', { id: piece.id, name: piece.name })
        else if (piece.kind === 'thinking') tell($, 'think', { block: piece.index, text: display(piece.text, DISPLAY_WORDS) })
        const input = yield piece
        item = await stream.next(input)
      }
      return item.value
    } finally {
      tell($, 'stepEnd', {})
      if (item && !item.done) await stream.return?.()
    }
  })

  on('turn.complete', async ($, e, next) => {
    if (!e.agentId && turn === e.turnId) turn = ''
    for (const [id, check] of asked) {
      if (check.agent === e.agentId) asked.delete(id)
    }
    tell($, 'turnEnd', { agent: e.agentId, ms: e.durationMs, reason: e.reason })
    return next(e)
  })

  on('tool.check', async ($, e, next) => {
    const decided = await next(e)
    if (socket && !next.signal.aborted && decided && decided.decision === 'ask' && e.tool_use_id) {
      if (asked.size >= ASKED) asked.delete(asked.keys().next().value)
      asked.set(e.tool_use_id, { agent: e.agentId, tool: e.tool, input: JSON.stringify(e.input) })
    }
    return decided
  })

  on('classic.PermissionRequest', async ($, e, next) => {
    if (!socket || next.signal.aborted) return next(e)
    asks += 1
    const id = loaded + '-' + asks
    tell($, 'ask', {
      ask: id,
      call: takeCall(e),
      tool: e.tool_name,
      input: toolInput(e.tool_name, e.tool_input),
      suggestions: e.permission_suggestions,
      mode: e.permission_mode,
      agent: e.agent_id,
    })
    // The host can hold a poll longer than Claude keeps an interrupted hook alive.
    const signal = next.signal
    let cancel
    const cancelled = new Promise(resolve => {
      cancel = () => resolve()
    })
    signal.addEventListener('abort', cancel, { once: true })
    try {
      const decision = await Promise.race([ask($, id, signal), cancelled])
      if (!signal.aborted && decision) return { decision }
    } finally {
      signal.removeEventListener('abort', cancel)
    }
    tell($, 'releaseAsk', { ask: id })
    return next(e)
  })

  // Telemetry alone reports decisions and mode changes, and its other fields identify the user.
  on('telemetry.log', { to: 'collector' }, async ($, e, next) => {
    if (e.event === 'tool_decision' && e.attributes) {
      asked.delete(e.attributes.tool_use_id)
      tell($, 'decided', {
        id: e.attributes.tool_use_id,
        decision: e.attributes.decision,
        mode: e.attributes.permission_mode,
      })
    } else if (e.event === 'permission_mode_changed' && e.attributes) {
      newMode($, e.attributes.to_mode, e.attributes.from_mode)
    }
    return next(e)
  })

  on('classic.PostToolUse', async ($, e, next) => {
    tell($, 'done', {
      id: e.tool_use_id,
      result: e.tool_name === 'WebSearch' || (typeof e.tool_name === 'string' && e.tool_name.startsWith('mcp__')) ? undefined : brief(unpictured(e.tool_response), 0),
      sources: e.tool_name === 'WebSearch' ? searchSources(e.tool_response) : undefined,
    })
    const record = e.tool_response
    if (stopping && record && record.backgroundedByTurnAbort && typeof record.backgroundTaskId === 'string') {
      moved.push({ call: e.tool_use_id, task: record.backgroundTaskId })
    }
    return next(e)
  })

  on('agent.spawn', async ($, e, next) => {
    const spawned = await next(e)
    tell($, 'agent', { call: e.tool_use_id, id: spawned ? spawned.agentId : undefined, description: e.description })
    return spawned
  })

  on('classic.UserPromptSubmit', async ($, e, next) => {
    newMode($, e.permission_mode)
    return next(e)
  })

  on('classic.Stop', async ($, e, next) => {
    newMode($, e.permission_mode, undefined, {
      background: (e.background_tasks || []).filter(task => task.type === 'shell' && task.status === 'running').length,
    })
    return next(e)
  })

  on('classic.PostModelSwitch', async ($, e, next) => {
    tell($, 'model', { model: e.to_model })
    return next(e)
  })

  on('classic.PreCompact', async ($, e, next) => {
    if (!e.agent_id) tell($, 'compact', { phase: 'start' })
    return next(e)
  })

  on('classic.PostCompact', async ($, e, next) => {
    if (!e.agent_id) tell($, 'compact', { phase: 'end' })
    return next(e)
  })

  on('classic.PreModelSwitch', async ($, e, next) => {
    const decided = await next(e)
    const requested = String(e.requested_model || 'default').toLowerCase()
    if (!chosen || e.source !== 'command' || requested !== chosen) return decided
    return decided && decided.permissionDecision ? decided : { ...decided, permissionDecision: 'allow' }
  })

  on('classic.StopFailure', async ($, e, next) => {
    tell($, 'failure', { error: brief(e.error, 0), details: brief(e.error_details, 0) })
    return next(e)
  })

  on('classic.CwdChanged', async ($, e, next) => {
    tell($, 'cwd', { cwd: e.new_cwd })
    return next(e)
  })
}
