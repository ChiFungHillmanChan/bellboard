import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const css = readFileSync(new URL("../../web/styles.css", import.meta.url), "utf8");

test("no animation runs for ever", () => assert.equal(/\binfinite\b/.test(css), false));
test("keyframes change only opacity and transform", () => {
  const found = [...css.matchAll(/@keyframes\s+[\w-]+\s*\{((?:[^{}]|\{[^{}]*\})*)\}/g)];
  assert.ok(found.length, "there are keyframes to look at");
  for (const [, body] of found) for (const [, name] of body.matchAll(/([a-z-]+)\s*:/g)) assert.ok(["opacity", "transform"].includes(name), name);
});
