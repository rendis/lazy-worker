import assert from "node:assert/strict";
import test from "node:test";
import { imageInsertSize, isAllowedMediaSrc, readBoardFile } from "./media";

test("image paste keeps the original aspect ratio for narrow captures and tiny images", () => {
  assert.deepEqual(imageInsertSize(600, 20), { w: 360, h: 12 });
  assert.deepEqual(imageInsertSize(20, 600), { w: 12, h: 360 });
  assert.deepEqual(imageInsertSize(16, 8), { w: 72, h: 36 });
  assert.deepEqual(imageInsertSize(240, 120), { w: 240, h: 120 });
});

test("gallery accepts local media but rejects network paths disguised as local paths", () => {
  for (const path of ["sticker:sun", "board-asset://localhost/icon", "asset://localhost/icon", "/icon", "./icon", "../icon"]) {
    assert.ok(isAllowedMediaSrc(path), path);
  }
  for (const path of ["https://example.invalid", "//example.invalid", "/\\example.invalid", "/\t/example.invalid"]) {
    assert.ok(!isAllowedMediaSrc(path), path);
  }
});

test("a capture of any display fits what Copy, Save and Share accept", async () => {
  const globals = globalThis as Record<string, unknown>;
  const before = { createImageBitmap: globals.createImageBitmap, document: globals.document, window: globals.window };
  globals.window = { matchMedia: () => ({ matches: true, addEventListener() {} }) };
  const { compositeDesktopAndMarks } = await import("./capture-composite");
  let pixels = { width: 0, height: 0 };
  globals.createImageBitmap = async () => ({ ...pixels, close() {} });
  globals.document = {
    createElement: () => ({
      width: 0,
      height: 0,
      getContext: () => new Proxy({}, { get: () => () => undefined }),
      toBlob(done: (blob: Blob) => void) {
        // A photograph takes about this many bytes for each pixel.
        done(new Blob([new Uint8Array(Math.round(this.width * this.height * 1.4))]));
      },
    }),
  };
  try {
    for (const [width, height] of [[1512, 982], [5120, 2880], [6016, 3384], [7680, 4320]]) {
      pixels = { width, height };
      const box = { x: 0, y: 0, w: width / 2, h: height / 2 };
      const png = await compositeDesktopAndMarks(new Uint8Array(1), new Uint8Array(1), box, box, null);
      const full = width * height * 1.4;
      assert.ok(png.length <= 18 * 1024 * 1024, `${width}×${height}: ${png.length}`);
      assert.ok(png.length >= Math.min(full, 18 * 1024 * 1024) * 0.85, `${width}×${height} lost more than it had to`);
    }
  } finally {
    Object.assign(globals, before);
  }
});

test("board import rejects empty and oversized files before reading bytes", async () => {
  const bytes = new TextEncoder().encode('{"version":1}');
  assert.deepEqual(await readBoardFile(new Blob([bytes])), bytes);
  class Unreadable extends Blob {
    constructor(size: number) {
      super();
      Object.defineProperty(this, "size", { value: size });
    }
    override async arrayBuffer(): Promise<ArrayBuffer> {
      throw new Error("unexpected read");
    }
  }
  const max = 128 * 1024 * 1024;
  await assert.rejects(readBoardFile(new Unreadable(0)), /whiteboardInvalidImport/);
  await assert.rejects(readBoardFile(new Unreadable(max + 1)), /whiteboardInvalidImport/);
  await assert.rejects(readBoardFile(new Unreadable(max)), /unexpected read/);
});
