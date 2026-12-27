// The conversation from its start, as Copilot has it on record.
import { constants } from 'node:fs'
import { open, realpath } from 'node:fs/promises'
import path from 'node:path'

import { MOST_EVENT_PICTURES, MOST_HISTORY_PICTURES, MOST_PICTURE, batches, optional } from '../chat.mjs'
import { recorded } from './events.mjs'
import { readAll } from './facts.mjs'
import { copilot, tell, terminal } from './link.mjs'
import { fill, fit, isElsewhere } from './pictures.mjs'

const PART = 40

// Tells the whole conversation, and then what arrived meanwhile. A rewind before the end begins it anew.
export async function restore(facts) {
  const { events, arriving } = await record()
  const assets = new Map()
  for (const { type, data } of events) if (type === 'session.binary_asset') assets.set(data.assetId, data.data)
  const history = events.flatMap(event => recorded(event, assets))
  const journal = await pictureJournal(copilot.session, terminal, history, arriving)
  if (arriving !== copilot.early) return restore(facts)

  // New events keep entering `arriving`. Do not await between taking this snapshot and sending the history.
  const earlier = restoredHistory(history, arriving, journal)
  if (facts) tell('hello', facts)
  for (const event of earlier) fill(event, assets)
  for (const { items, more } of batches(earlier, PART)) tell('history', { events: items, more })
  copilot.early = null
  const known = new Map(history.map(event => [event.id, event.data.pictures]))
  for (const event of arriving) {
    fill(event, assets, known.get(event.id))
    tell('event', event)
  }
  readAll()
}

// Read the recorded events alongside the list of incoming events. Rewinding to the start leaves an empty
// record. Retry a failed read once.
async function record() {
  const arriving = copilot.early
  const read = () => optional(() => copilot.session.getEvents())
  const events = await read() ?? await read() ?? []
  return arriving === copilot.early ? { events, arriving } : record()
}

// A full allowance of newer pictures makes reading the journal unnecessary.
// The final pass runs synchronously, after all live arrivals are known.
export async function pictureJournal(session, terminal, events, arriving) {
  const live = new Set(arriving.map(event => event.id).filter(Boolean))
  let left = MOST_HISTORY_PICTURES
  for (let at = events.length - 1; at >= 0; at--) {
    const { id, data: { attachments, pictures } } = events[at]
    if ((left || live.has(id)) && attachments?.some(slot => isElsewhere(slot, terminal))) {
      return readJournal(session, terminal, events.slice(0, at + 1)).catch(() => null)
    }
    if (live.has(id) || !left) continue
    let used = 0
    for (const item of attachments ?? pictures ?? []) {
      const size = item.picture?.length ?? 0
      if (used + size <= Math.min(left, MOST_EVENT_PICTURES)) used += size
    }
    left -= used
  }
  return null
}

export function restoredHistory(events, arriving, journal) {
  const live = new Map(arriving.filter(event => event.id).map(event => [event.id, event]))
  let left = MOST_HISTORY_PICTURES
  for (let at = events.length - 1; at >= 0; at--) {
    const { id, data: { attachments, pictures } } = events[at]
    const incoming = live.get(id)
    const assets = journal?.get(id)
    if (incoming) {
      // The live event wins but can lack the bytes of a restored attachment.
      if (attachments && incoming.data.attachments) {
        for (const file of incoming.data.attachments) {
          if (file.type === 'file') file.picture ??= attachments.find(slot => slot.path === file.path)?.picture
        }
        fit(incoming.data.attachments, MOST_EVENT_PICTURES, assets)
      }
    } else if (attachments || pictures) {
      left = fit(attachments ?? pictures, left, assets)
    }
  }
  return events.filter(event => !live.has(event.id))
}

// Match only the SDK attachment, event and session that requested this file. Normalise
// the parent (e.g. /tmp on macOS). Do not follow a symlink at the session or journal.
async function readJournal({ sessionId, workspacePath }, terminal, events) {
  if (!workspacePath || !sessionId || path.basename(workspacePath) !== sessionId) return null
  const parent = await realpath(path.dirname(workspacePath))
  const journal = path.join(parent, sessionId, 'events.jsonl')
  if (await realpath(journal) !== journal) return null
  const matches = new Map()
  const wanted = new Map()
  for (const { id, type, data } of events) {
    if (type !== 'user.message' || !id) continue
    const files = data.attachments?.filter(slot => isElsewhere(slot, terminal))
    if (files?.length) wanted.set(id, files)
  }
  const file = await open(journal, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK)
  try {
    const stat = await file.stat()
    if (!stat.isFile() || !stat.size) return null
    const start = Math.max(0, stat.size - MOST_HISTORY_PICTURES)
    const assets = new Map()
    const awaiting = new Set()
    let partial = start > 0
    for await (const line of file.readLines({ start, end: stat.size - 1 })) {
      if (partial) { partial = false; continue }
      if (!line.includes('session.binary_asset') && !line.includes('user.message')) continue
      let record
      try { record = JSON.parse(line) } catch { continue }
      const data = record?.data
      if (record?.type === 'session.binary_asset' && typeof data?.assetId === 'string' &&
          typeof data.data === 'string' && data.data.length <= MOST_PICTURE) {
        assets.set(data.assetId, { data: data.data })
        awaiting.delete(data.assetId)
      }
      const slots = wanted.get(record?.id)
      if (slots && record.type === 'user.message' && Array.isArray(data?.attachments)) {
        const files = new Map()
        for (const slot of slots) {
          const saved = data.attachments.find(a => a?.path === slot.path && a.type === 'file')
          if (typeof saved?.assetId !== 'string') continue
          files.set(slot.path, saved.assetId)
          if (!assets.has(saved.assetId)) awaiting.add(saved.assetId)
        }
        matches.set(record.id, files)
        wanted.delete(record.id)
      }
      if (!wanted.size && !awaiting.size) break
    }
    // A user message and its asset can appear in either order in the journal.
    for (const files of matches.values()) {
      for (const [path, id] of files) files.set(path, assets.get(id))
    }
    return matches
  } finally {
    await file.close()
  }
}
