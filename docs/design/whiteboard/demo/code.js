export const languages = ['JSON', 'Go', 'JavaScript', 'TypeScript', 'Python', 'Shell', 'Java']
const keywords = {
  Python:
    'and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield print range self',
  Shell:
    'if then elif else fi case esac for in do done while until function local export echo printf read set unset return exit cd test trap shift source cat grep sed awk curl',
  Java: 'abstract boolean break byte case catch char class continue default do double else enum extends final finally float for if implements import instanceof int interface long new package private protected public return short static super switch synchronized this throw throws try void while String System',
  Go: 'break default func interface select case defer go map struct chan else goto package switch const fallthrough if range type continue for import return var string int bool error',
  JavaScript:
    'async await break case catch class const continue default delete do else export extends finally for from function if import in instanceof let new of return static switch this throw try typeof var while yield',
  TypeScript:
    'as enum implements interface type readonly public private protected string boolean number unknown never void',
}
const palette = {
  operator: '#88e4e6',
  key: '#88d5ff',
  string: '#99ebba',
  number: '#ffbf85',
  literal: '#ffabcc',
  keyword: '#ceb0ff',
  comment: '#a6b6c3',
  plain: '#edf4fa',
}
export const codeBackground = '#182634'
export const lineHighlight = '#614b24'

// Tokenize text only. No interpretation, HTML injection or evaluation.
export function codeLines(text, language) {
  if (!language) return text.split('\n').map((value) => [{ value, color: palette.plain }])
  const json = language === 'JSON'
  const words = new Set(
    ((keywords[language] || '') + (language === 'TypeScript' ? ' ' + keywords.JavaScript : '')).split(' '),
  )
  const hash = language === 'Shell' || language === 'Python'
  const lines = [[]]
  const pattern = hash
    ? /#[^\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\b\d+(?:\.\d+)?|[\w$]+|\s+|./gu
    : json
      ? /"(?:\\.|[^"\\])*"|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?|\w+|\s+|./gu
      : /\/\/[^\n]*|\/\*[\s\S]*?(?:\*\/|$)|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`|\b\d+(?:\.\d+)?|[\w$]+|\s+|./gu
  for (const match of text.matchAll(pattern)) {
    const token = match[0]
    let kind = 'plain'
    if (/^["'`]/.test(token))
      kind = json && /^\s*:/.test(text.slice(match.index + token.length)) ? 'key' : 'string'
    else if (hash ? token.startsWith('#') : /^\/[/\*]/.test(token)) kind = 'comment'
    else if (/^-?\d/.test(token)) kind = 'number'
    else if (/^(true|false|null|nil|undefined|True|False|None)$/.test(token)) kind = 'literal'
    else if (!json && /^[=+*/<>!%-]$/.test(token)) kind = 'operator'
    else if (!json && words.has(token)) kind = 'keyword'
    token.split('\n').forEach((value, i) => {
      if (i) lines.push([])
      if (value) lines.at(-1).push({ value, color: palette[kind] })
    })
  }
  return lines
}

// Validation is separate from indentation so duplicate keys, escapes and long numbers survive.
export function formatJSON(text, marks = []) {
  JSON.parse(text)
  const tokens = text.match(/"(?:\\.|[^"\\])*"|[{}[\],:]|[^\s{}[\],:]+|\n/g)
  const selected = new Set(marks),
    highlighted = new Set()
  const out = []
  let depth = 0,
    sourceLine = 0,
    line = 0,
    previous = '',
    length = 0
  for (const token of tokens) {
    if (token === '\n') {
      sourceLine++
      continue
    }
    const closing = token === ']' || token === '}'
    if (closing) depth--
    const opening = previous === '[' || previous === '{'
    let prefix = ''
    if ((closing && !opening) || (opening && !closing) || previous === ',') {
      if (depth > 128) throw Error('depth')
      prefix = '\n' + '  '.repeat(depth)
      line++
    } else if (previous === ':') prefix = ' '
    if (selected.has(sourceLine)) highlighted.add(line)
    length += token.length + prefix.length
    if (length > 100000) throw Error('length')
    out.push(prefix, token)
    if (token === '{' || token === '[') depth++
    previous = token
  }
  return { text: out.join(''), marks: [...highlighted] }
}

export function toggleLines(text, marks, start, end) {
  const first = text.slice(0, start).split('\n').length - 1
  const last = first + text.slice(start, end).replace(/\n$/, '').split('\n').length - 1
  const next = new Set(marks)
  let remove = true
  for (let i = first; i <= last; i++) if (!next.has(i)) remove = false
  for (let i = first; i <= last; i++)
    if (remove) next.delete(i)
    else next.add(i)
  return [...next].sort((a, b) => a - b)
}

export function shiftMarks(before, after, marks) {
  if (!marks?.length) return []
  const a = before.split('\n'),
    b = after.split('\n')
  let head = 0,
    tail = 0
  while (head < Math.min(a.length, b.length) && a[head] === b[head]) head++
  while (tail < Math.min(a.length, b.length) - head && a.at(-1 - tail) === b.at(-1 - tail)) tail++
  return marks.flatMap((i) =>
    i < head ? [i] : i >= a.length - tail ? [i + b.length - a.length] : i < b.length - tail ? [i] : [],
  )
}

// Detection is deliberately conservative. Legacy language tags still identify code blocks.
export function detectLanguage(source = '') {
  const text = source.trim()
  if (!text) return ''
  try {
    JSON.parse(text)
    return 'JSON'
  } catch {}
  if (/^#![^\n]*\b(?:bash|zsh|sh|ksh|dash)\b/.test(text)) return 'Shell'
  if (
    /^#![^\n]*python|^\s*(?:(?:async\s+)?def\s+\w+\s*\(|class\s+\w+[^\n]*:|from\s+[\w.]+\s+import\b|import\s+[\w.]+\s*$|print\s*\(|(?:for|if|while)\s+.+:\s*$)/m.test(
      text,
    )
  )
    return 'Python'
  if (
    /^\s*(?:(?:public|private|protected|abstract|final|static)\s+)+(?:class|interface|enum|record|void|String|int|boolean)\b|\bSystem\.out\.print|\bimport\s+java\.|\bpackage\s+[\w.]+;/m.test(
      text,
    )
  )
    return 'Java'
  if (
    /^\s*(?:package\s+\w+|func\s+(?:\([^)]*\)\s*)?\w+\s*\(|import\s+(?:\(|")|type\s+\w+\s+(?:struct|interface)\b)/m.test(
      text,
    ) ||
    /\b\w+\s*:=|\bfmt\.Print/.test(text)
  )
    return 'Go'
  if (
    /^\s*(?:echo\s|printf\s|export\s+\w+=|(?:fi|done|esac)$|set -[a-z]+|(?:curl|grep|sed|awk|cat|ls|cd)\s)|\$\([\w/]+\s/m.test(
      text,
    )
  )
    return 'Shell'
  if (
    /\b(?:interface|enum|type)\s+\w+|:\s*(?:string|boolean|number|unknown|void)\b|\bas (?:const|string|number)\b/.test(
      text,
    )
  )
    return 'TypeScript'
  if (/\b(?:function|const|let|var|class|export|import)\s|=>|\bconsole\./.test(text)) return 'JavaScript'
  if (/^\{\s*(?:"|$)|^\[\s*(?:[\d"{\[]|$)/.test(text)) return 'JSON'
  return ''
}
export const codeLanguage = (object) => (object.language ? detectLanguage(object.text) : '')
