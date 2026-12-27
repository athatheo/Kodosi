// The way from Copilot to Kodosi, and the conversation that Copilot shows now.
import http from 'node:http'

import { eventQueue } from '../chat.mjs'

let socket = process.env.KODOSI_AGENT_PIPE || process.env.KODOSI_AGENT_LINK || ''

export const terminal = process.env.KODOSI_SESSION_ID || ''
export const link = Date.now().toString(36)
export const delivery = eventQueue(() => { socket = '' })

// Buffer incoming events in `early` until the initial history is ready. That ends `shown`. A rewind starts
// another one.
export const copilot = { session: null, early: [], shown: undefined }

export function isOpen() {
  return Boolean(socket)
}

export function post(path, body) {
  return new Promise(resolve => {
    const data = JSON.stringify({ terminal, link, ...body })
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

export function tell(kind, fields) {
  if (socket) delivery.push({ k: kind, t: Date.now(), ...fields })
}
