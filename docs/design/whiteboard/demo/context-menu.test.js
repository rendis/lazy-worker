import test from 'node:test'
import assert from 'node:assert/strict'
import { contextActions } from './context-menu.js'

const commands = (...items) => contextActions(items).flat()

test('blank space offers insertion only, with paste first', () => {
  assert.deepEqual(commands(), ['paste'])
})

test('each object type exposes its editing actions alongside common operations', () => {
  const primary = {
    pen: ['transcribe', 'style', 'position', 'convert'],
    pencil: ['transcribe', 'style', 'position', 'convert'],
    tape: ['reveal', 'style', 'position'],
    highlight: ['style', 'position'],
    arrow: ['style', 'position'],
    shape: ['label', 'style', 'position'],
    image: ['position'],
    emoji: ['position'],
    text: ['label', 'style', 'position'],
    note: ['label', 'style', 'position', 'convert'],
  }
  for (const [type, actions] of Object.entries(primary)) {
    const groups = contextActions([{ type }])
    assert.deepEqual(groups[0], actions, type)
    const all = groups.flat()
    for (const command of [
      'cut',
      'copy',
      'duplicate',
      'paste',
      'front',
      'backward',
      'back',
      'lock',
      'capture',
      'create',
      'delete',
    ])
      assert.ok(all.includes(command), type + ' requires ' + command)
    assert.equal(all.includes('apply'), !['image', 'emoji'].includes(type))
  }
  assert.ok(
    commands({
      type: 'shape',
      rawPoints: [
        [0, 0],
        [1, 1],
      ],
    }).includes('convert'),
  )
})

test('multi-selection avoids single-object commands and respects locks', () => {
  const shape = { type: 'shape' }
  const tape = { type: 'tape' }
  const group = commands(shape, tape)
  for (const id of ['reveal', 'label', 'convert', 'comment', 'link']) assert.ok(!group.includes(id))
  assert.ok(group.includes('style') && group.includes('position'))
  const locked = { ...shape, locked: true }
  assert.deepEqual(commands(locked), ['lock', 'copy', 'duplicate', 'paste', 'capture', 'create'])
  assert.deepEqual(commands(locked, tape), commands(locked))
  assert.ok(!commands({ type: 'image' }, { type: 'image' }).includes('style'))
})

test('handwriting accepts a mixed pen and pencil selection only', () => {
  const pen = { type: 'pen' },
    pencil = { type: 'pencil' }
  assert.ok(commands(pen, pencil).includes('transcribe'))
  assert.ok(!commands(pen, { type: 'text' }).includes('transcribe'))
  assert.ok(!commands({ ...pencil, locked: true }).includes('transcribe'))
})

test('groups can be created across types, then released without flattening objects', () => {
  const items = [{ type: 'pen' }, { type: 'text' }]
  assert.ok(commands(...items).includes('group'))
  const grouped = items.map((o) => ({ ...o, groupId: 'group-a' }))
  assert.ok(commands(...grouped).includes('ungroup'))
  assert.ok(!commands(...grouped).includes('group'))
  assert.ok(!commands({ ...grouped[0], locked: true }, grouped[1]).includes('ungroup'))
})
