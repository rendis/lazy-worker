import assert from "node:assert/strict";
import { test } from "node:test";
import { splitLinks } from "./links.ts";

test("extracts http, https, and www links while preserving full original text", () => {
  const input = "Check https://example.com/a, http://test.local/b and www.example.org/c.";
  const parts = splitLinks(input);
  assert.equal(parts.map(p => p.text).join(""), input);
  assert.deepEqual(
    parts.filter(p => p.url).map(p => [p.text, p.url]),
    [
      ["https://example.com/a", "https://example.com/a"],
      ["http://test.local/b", "http://test.local/b"],
      ["www.example.org/c", "https://www.example.org/c"],
    ],
  );
});

test("trims trailing punctuation and unmatched closing brackets, keeping balanced ones", () => {
  const balanced = "See https://en.wikipedia.org/wiki/Rust_(programming_language).";
  assert.deepEqual(
    splitLinks(balanced).filter(p => p.url).map(p => p.url),
    ["https://en.wikipedia.org/wiki/Rust_(programming_language)"],
  );

  const wrapped = "(visit https://example.com/page!)";
  assert.deepEqual(
    splitLinks(wrapped).filter(p => p.url).map(p => p.url),
    ["https://example.com/page"],
  );
  assert.equal(splitLinks(wrapped).map(p => p.text).join(""), wrapped);
});

test("rejects userinfo spoofing, backslash authorities, non-http schemes, and bare www.", () => {
  const samples = [
    "https://bank.example@evil.example/login",
    "https://evil.example\\@good.example",
    "javascript:alert(1)",
    "file:///etc/passwd",
    "www.",
  ];
  for (const sample of samples) {
    const parts = splitLinks(sample);
    assert.deepEqual(parts.filter(p => p.url), [], `expected no link in: ${sample}`);
    assert.equal(parts.map(p => p.text).join(""), sample);
  }
});
