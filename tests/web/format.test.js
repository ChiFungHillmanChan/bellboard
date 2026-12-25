import assert from "node:assert/strict";
import { test } from "node:test";
import { clock, duration, freshness, lampOf, shortPath, withoutFolder, matches, screenHas } from "../../web/format.js";

test("lampOf follows the same rule as the counts in core/src/monitor.rs", () => {
  const l = (status, pid = 1) => lampOf({ status, pid });
  assert.deepEqual(
    [l("busy"), l("shell"), l("waiting"), l("blocked"), l("blocked", null), l("idle"), l("open"), l("unknown")],
    ["working", "working", "waiting", "waiting", "stalled", "idle", "open", "unknown"],
  );
});
test("freshness: stale after three missed refreshes, never sooner than 5 s", () => {
  assert.deepEqual(freshness(10_000, 9_500, 1000), { stale: false, forMs: 500 });
  assert.equal(freshness(10_000, 5_000, 1000).stale, false);
  assert.deepEqual(freshness(10_001, 5_000, 1000), { stale: true, forMs: 5001 });
  assert.equal(freshness(20_000, 6_000, 5000).stale, false);
  assert.equal(freshness(22_000, 6_000, 5000).stale, true);
});
test("duration", () => {
  assert.deepEqual(duration(59_000), { unit: "s", a: 59 });
  assert.deepEqual(duration(60_000), { unit: "m", a: 1 });
  assert.deepEqual(duration(3_660_000), { unit: "h", a: 1, b: 1 });
  assert.deepEqual(duration(90_000_000), { unit: "d", a: 1 });
  assert.deepEqual(duration(-5), { unit: "s", a: 0 });
});
test("clock", () => assert.equal(clock(new Date(2026, 11, 25, 9, 5, 3).getTime()), "09:05:03"));
test("shortPath shows the home folder as ~, on both systems", () => {
  assert.equal(shortPath("/Users/me/shop", "/Users/me"), "~/shop");
  assert.equal(shortPath("/Users/me", "/Users/me"), "~");
  assert.equal(shortPath("/Users/meg/shop", "/Users/me"), "/Users/meg/shop");
  assert.equal(shortPath("C:\\Users\\me\\shop", "C:\\Users\\me"), "~\\shop");
  assert.equal(shortPath("/srv/x", ""), "/srv/x");
});
test("withoutFolder leaves paths relative to the session's own folder", () => {
  assert.equal(withoutFolder("Edit  /a/shop/src/cart.ts", "/a/shop"), "Edit  src/cart.ts");
  assert.equal(withoutFolder("Edit  C:\\a\\shop\\x.ts", "C:\\a\\shop"), "Edit  x.ts");
  assert.equal(withoutFolder("Bash  cd /a/shop-2/x", "/a/shop"), "Bash  cd /a/shop-2/x");
  assert.equal(withoutFolder("Read  /old/a/shop/x.ts", "/a/shop"), "Read  /old/a/shop/x.ts");
  assert.equal(withoutFolder('Bash  cp "/a/shop/x" /a/shop/y', "/a/shop"), 'Bash  cp "x" y');
  assert.equal(withoutFolder("Bash  ls /", "/"), "Bash  ls /");
  assert.equal(withoutFolder("Bash  ls", ""), "Bash  ls");
});

test("the filter: states, tool and every word of the search", () => {
  const s = { status: "busy", pid: 1, tool: "codex", name: "Fix login", cwd: "/w/shop", doing: { text: "Bash cargo test" } };
  const sees = (filter) => matches(s, { chosen: new Set(), tool: "", text: "", ...filter }, "Codex");
  assert.equal(sees({}), true);
  assert.equal(sees({ chosen: new Set(["working", "waiting"]) }), true);
  assert.equal(sees({ chosen: new Set(["idle"]) }), false);
  assert.equal(sees({ tool: "claude" }), false);
  assert.equal(sees({ text: " LOGIN  cargo " }), true);
  assert.equal(sees({ text: "login grok" }), false);
  assert.equal(matches({ ...s, status: "blocked", pid: null, doing: null }, { chosen: new Set(["stalled"]), tool: "", text: "shop" }, "Codex"), true);
});
test("a question is on the screen whatever the frame and line breaks", () => {
  assert.equal(screenHas("\u2502 Which col  \u2502\n\u2502 our do you want? \u2502", "Which colour do you want?"), true);
  assert.equal(screenHas("> 1. Red", "Which colour?"), false);
  assert.equal(screenHas("anything", "???"), false, "nothing to compare is not a match");
  assert.equal(screenHas("Bash command\n\n  ls -la\n", "ls -la"), true);
  assert.equal(screenHas("tools and calls", "ls"), false, "a short text is not a part of a word");
  assert.equal(screenHas("Do you want to make this edit to cart.ts?", "cart.ts"), true);
  assert.equal(screenHas("Do you want to make this edit to cartXts?", "cart.ts"), false);
});
