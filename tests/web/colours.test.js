import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");

// A tool asks for its colours once, at its start, and the page may show it later.
test("the app names the same colours as the page's terminals have", () => {
  const [page, app] = [read("web/term.js"), read("core/src/queries.rs")];
  for (const [colour, query, number] of [["foreground", "Fore", 10], ["background", "Back", 11]]) {
    const parts = new RegExp(`const theme = \\{.*\\b${colour}: "#(\\w\\w)(\\w\\w)(\\w\\w)"`).exec(page)?.slice(1);
    const answer = new RegExp(`Query::${query} => b"\\\\x1b\\]${number};rgb:([\\w/]+)\\\\x1b`).exec(app)?.[1];
    assert.ok(parts && answer, `${colour} is in both files`);
    assert.equal(answer, parts.map((part) => part + part).join("/"), colour);
  }
});
