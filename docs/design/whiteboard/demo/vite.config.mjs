import { execFile } from 'node:child_process'

// Demo only. The browser posts a single grayscale ink crop, never a document.
// Supply the PGM header here so no client-controlled paths or codecs reach OCR.
export default {
  plugins: [
    {
      name: 'local-ink-text',
      configureServer(server) {
        let busy = false
        server.middlewares.use('/__ink-text', async (req, res) => {
          const fail = (status) => {
            res.statusCode = status
            res.end()
          }
          const host = req.headers.host
          if (
            req.method !== 'POST' ||
            !/^127\.0\.0\.1:\d+$/.test(host) ||
            req.headers.origin !== 'http://' + host ||
            req.headers['content-type'] !== 'application/octet-stream'
          )
            return fail(403)
          if (busy) return fail(429)
          const w = Number(req.headers['x-ink-width']),
            h = Number(req.headers['x-ink-height'])
          if (
            ![w, h].every((n) => Number.isInteger(n) && n > 0 && n <= 2048) ||
            Number(req.headers['content-length']) !== w * h
          )
            return fail(400)
          const chunks = []
          try {
            for await (const chunk of req) chunks.push(chunk)
          } catch {
            return fail(400)
          }
          if (busy) return fail(429)
          busy = true
          const child = execFile(
            'tesseract',
            ['stdin', 'stdout', '-l', 'spa+eng', '--psm', '6'],
            { timeout: 8000, maxBuffer: 65536 },
            (error, text) => {
              busy = false
              if (error) return fail(503)
              res.setHeader('Content-Type', 'text/plain; charset=utf-8')
              res.setHeader('Cache-Control', 'no-store')
              res.end(text.trim())
            },
          )
          child.stdin.on('error', () => child.kill())
          child.stdin.end(Buffer.concat([Buffer.from('P5\n' + w + ' ' + h + '\n255\n'), ...chunks]))
        })
      },
    },
  ],
}
