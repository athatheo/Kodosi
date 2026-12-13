// Both plugins post JSON batches to the same chat link. Leave room for
// three UTF-8 bytes per UTF-16 code unit and for the request envelope.
export const MOST_BATCH = 2 * 1024 * 1024
const MOST_EVENTS = 4096
const DISPLAY_WORDS = 48 * 1024

// A missing provider capability must not cut off the rest of the transcript.
export async function optional(read) {
  try {
    return await read()
  } catch {
    return undefined
  }
}

export function nextBatch(pending) {
  if (pending.length === 1) return pending.splice(0)
  let size = 0
  let count = 0
  while (count < pending.length && count < MOST_EVENTS) {
    size += JSON.stringify(pending[count]).length
    if (count > 0 && size > MOST_BATCH) break
    count += 1
  }
  return pending.splice(0, count)
}

// A completed answer replaces the streamed text. Keep at least the text
// that fits in Chat's byte limit, including when resuming from history.
export function display(value, limit = DISPLAY_WORDS) {
  if (typeof value !== 'string') return undefined
  if (value.length <= limit) return value
  const last = value.charCodeAt(limit - 1)
  return value.slice(0, last >= 0xd800 && last <= 0xdbff ? limit - 1 : limit)
}

// Show the subject of an MCP call without sending arbitrary arguments to Chat.
export function mcpInput(input) {
  const out = {}
  for (const key of ['query', 'pattern', 'path', 'filename', 'owner', 'repo', 'name', 'title', 'url']) {
    const value = input?.[key]
    if (typeof value === 'string' && (key !== 'url' || value.length <= 2048)) out[key] = display(value, key === 'url' ? 2048 : 400)
  }
  return out
}

// Tool payloads use shorter previews. Splitting either end of a surrogate
// pair would make the entire batch unreadable by the host.
export function brief(value, depth = 0) {
  if (typeof value === 'string') {
    if (value.length <= 8000) return value
    const start = value.length - 3600
    const first = value.charCodeAt(start)
    return display(value, 4000) + '\n…\n' + value.slice(first >= 0xdc00 && first <= 0xdfff ? start + 1 : start)
  }
  if (value === null || typeof value !== 'object' || depth > 6) return value
  if (Array.isArray(value)) return value.slice(0, 100).map(each => brief(each, depth + 1))
  const out = {}
  for (const key of Object.keys(value)) out[key] = brief(value[key], depth + 1)
  return out
}
