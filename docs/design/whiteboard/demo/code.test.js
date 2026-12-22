import test from 'node:test'
import assert from 'node:assert/strict'
import { detectLanguage, codeLanguage, formatJSON, shiftMarks, toggleLines, codeLines, languages } from './code.js'
import { emojis } from './emoji.js'

test('formatting changes only JSON whitespace and remaps the highlighted source line', () => {
  const text = '{\n "x":900719925474099312,"x":1.00e-5,\n "word":"a, : [{}]  b","ok":[true,null,{}]\n}'
  const out = formatJSON(text, [1])
  assert.deepEqual(out.marks, [1, 2])
  assert.match(out.text, /900719925474099312/)
  assert.match(out.text, /1\.00e-5/)
  assert.deepEqual(JSON.parse(out.text), JSON.parse(text))
  assert.equal(formatJSON(out.text).text, out.text)
  assert.throws(() => formatJSON('{"oops":}'))
})
test('toggle selected lines and track changes before and within them', () => {
  const text = 'a\nb\nc'
  assert.deepEqual(toggleLines(text, [], 0, 4), [0, 1])
  assert.deepEqual(toggleLines(text, [0, 1], 0, 4), [])
  assert.deepEqual(shiftMarks(text, 'added\na\nb\nc', [1]), [2])
  assert.deepEqual(shiftMarks(text, 'a\nbb\nc', [1]), [1])
  assert.deepEqual(shiftMarks(text, 'a\nc', [1]), [])
})
test('syntax colors never rewrite source text', () => {
  for (const lang of languages) {
    const source =
      lang === 'JSON'
        ? ' {\n\t"key": true, "other": 1.2\n}'
        : lang === 'Go'
          ? 'func main() {\n\tprintln("😀") // test\n}\n'
          : 'const name = "Hola";\n\n  /* two\n lines */'
    const rows = codeLines(source, lang)
    assert.equal(rows.map((row) => row.map((t) => t.value).join('')).join('\n'), source)
    assert.ok(new Set(rows.flat().map((t) => t.color)).size >= 3)
  }
})
test('compound emoji paste respects grapheme boundaries and ignores other text', () => {
  assert.deepEqual(emojis('😀 👩🏽‍💻🇪🇸1️⃣'), ['😀', '👩🏽‍💻', '🇪🇸', '1️⃣'])
  for (const s of ['note 😀', 'file:///board.lwboard', '7', '']) assert.deepEqual(emojis(s), [])
})

test('representative languages are detected and colored without modifying source', () => {
  const samples = {
    JSON: '{ "lang": "Go", "debug": false }',
    Go: 'package main\nfunc main(){fmt.Println("hello")}',
    Python: 'def greet(name):\n    print("hello", name) # demo',
    Shell: '#!/bin/bash\nset -eu\necho "$HOME"',
    Java: 'public class Hello { public static void main(String[] args) { System.out.println("Hi"); } }',
    JavaScript: 'const greet = name => console.log("hello",name)',
    TypeScript: 'const n: number = 2',
  }
  for (const [language, text] of Object.entries(samples)) {
    assert.equal(detectLanguage(text), language)
    const lines = codeLines(text, language)
    assert.ok(new Set(lines.flat().map((t) => t.color)).size >= 3, language)
    assert.equal(lines.map((row) => row.map((t) => t.value).join('')).join('\n'), text)
  }
  assert.equal(codeLanguage({ language: 'Go', text: samples.JSON }), 'JSON')
  assert.equal(detectLanguage('x + y'), '')
})
