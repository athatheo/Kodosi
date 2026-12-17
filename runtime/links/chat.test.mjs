import assert from 'node:assert/strict'
import test from 'node:test'
import { MOST_BATCH, brief, commandList, display, nextBatch } from './chat.mjs'

test('duplicate provider commands cannot displace a later plugin command or change its first definition', () => {
  const first = { name: 'plan', description: 'Plan' }
  const plugin = { name: 'docs:review' }
  const repeated = Array.from({ length: 300 }, () => ({ name: 'plan' }))
  assert.deepEqual(commandList([first, ...repeated, plugin]), [first, plugin])
})

test('a long reply keeps its middle and a tool preview cannot split an emoji at either cut', () => {
  const text = 'a'.repeat(3999) + '🙂' + 'a middle passage'.repeat(100) + '🌱' + 'z'.repeat(3599)
  assert.equal(display(text), text)
  assert.equal(brief(text), 'a'.repeat(3999) + '\n…\n' + 'z'.repeat(3599))
  assert.equal(display('ab🙂cd', 3), 'ab')
})

test('a stalled link drains both small events and large history rows in order', () => {
  const events = Array.from({ length: 5000 }, (_, block) => ({ k: 'text', block, text: 'a' }))
  events.push({ k: 'history', text: 'b'.repeat(MOST_BATCH) }, { k: 'turnEnd' })
  const pending = events.slice()
  const delivered = []
  while (pending.length) {
    const batch = nextBatch(pending)
    assert.ok(batch.length > 0 && batch.length <= 4096)
    if (batch.some(event => event.k === 'history')) assert.equal(batch.length, 1)
    delivered.push(...batch)
  }
  assert.deepEqual(delivered, events)
})
