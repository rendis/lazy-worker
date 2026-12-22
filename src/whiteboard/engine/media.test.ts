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
  const max = 32 * 1024 * 1024;
  await assert.rejects(readBoardFile(new Unreadable(0)), /whiteboardInvalidImport/);
  await assert.rejects(readBoardFile(new Unreadable(max + 1)), /whiteboardInvalidImport/);
  await assert.rejects(readBoardFile(new Unreadable(max)), /unexpected read/);
});
