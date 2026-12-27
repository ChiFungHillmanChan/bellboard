import assert from "node:assert/strict";
import test from "node:test";
import { keysOf, shortcut } from "../../web/keys.js";

const key = (key, mods = {}) => ({ key, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, ...mods });
const cmd = { metaKey: true };
const both = { ctrlKey: true, shiftKey: true };

test("mac", () => {
  assert.equal(shortcut(key("]", { metaKey: true, shiftKey: true }), true), "next");
  assert.equal(shortcut(key("3", { metaKey: true }), true), "nth:3");
  assert.equal(shortcut(key(",", { metaKey: true }), true), "settings");
  assert.equal(shortcut(key("c", { ctrlKey: true }), true), null); // the terminal's own
});

test("windows", () => {
  assert.equal(shortcut(key("T", { ctrlKey: true, shiftKey: true }), false), "new");
  assert.equal(shortcut(key(",", { ctrlKey: true }), false), "settings");
  assert.equal(shortcut(key("c", { ctrlKey: true }), false), null);
  assert.equal(shortcut(key("l", { ctrlKey: true }), false), null); // clears the screen in a shell
});

/** With Shift a key has the character that is above the other one, and its place stays the same. */
const PRESSED = [["next", "}", "BracketRight"], ["prev", "{", "BracketLeft"], ["wide", "Enter", "Enter"]];
const LETTERS = [["new", "t", "KeyT"], ["new", "n", "KeyN"], ["say", "l", "KeyL"]];

test("every shortcut, as the keyboard says it", () => {
  for (const [what, name, code] of PRESSED) {
    assert.equal(shortcut(key(name, { ...cmd, shiftKey: true, code }), true), what);
    assert.equal(shortcut(key(name, { ...both, code }), false), what);
  }
  for (const [what, name, code] of LETTERS) {
    assert.equal(shortcut(key(name, { ...cmd, code }), true), what);
    assert.equal(shortcut(key(name.toUpperCase(), { ...both, code }), false), what);
  }
  for (const [i, above] of [..."!@#$%^&*("].entries()) {
    assert.equal(shortcut(key(String(i + 1), { ...cmd, code: `Digit${i + 1}` }), true), `nth:${i + 1}`);
    assert.equal(shortcut(key(above, { ...both, code: `Digit${i + 1}` }), false), `nth:${i + 1}`);
  }
  assert.equal(shortcut(key("0", { ...cmd, code: "Digit0" }), true), null);
});

test("a key with one modifier more or less belongs to whatever has the focus", () => {
  const all = [...PRESSED, ...LETTERS, ["", "3", "Digit3"], ["", ",", "Comma"], ["", "k", "KeyK"], ["", "c", "KeyC"], ["", "v", "KeyV"], ["", "Tab", "Tab"], ["", "Escape", "Escape"]];
  const mods = ["metaKey", "ctrlKey", "shiftKey", "altKey"];
  const named = { true: [], false: [] };
  for (const mac of [true, false]) for (const [, name, code] of all) for (let bits = 0; bits < 16; bits++) {
    const held = mods.filter((_, i) => bits & (1 << i));
    if (shortcut(key(name, { code, ...Object.fromEntries(held.map((mod) => [mod, true])) }), mac)) named[mac].push([code, ...held].join("+"));
  }
  assert.deepEqual(named.true, ["BracketRight+metaKey+shiftKey", "BracketLeft+metaKey+shiftKey", "Enter+metaKey+shiftKey", "KeyT+metaKey", "KeyN+metaKey", "KeyL+metaKey", "Digit3+metaKey", "Comma+metaKey"]);
  assert.deepEqual(named.false, ["BracketRight+ctrlKey+shiftKey", "BracketLeft+ctrlKey+shiftKey", "Enter+ctrlKey+shiftKey", "KeyT+ctrlKey+shiftKey", "KeyN+ctrlKey+shiftKey", "KeyL+ctrlKey+shiftKey", "Digit3+ctrlKey+shiftKey", "Comma+ctrlKey"]);
});

test("a keyboard that writes something else finds them where they are", () => {
  for (const [name, code] of [["е", "KeyT"], ["т", "KeyN"]]) assert.equal(shortcut(key(name, { ...cmd, code }), true), "new", "Cyrillic");
  assert.equal(shortcut(key("Ü", { ...cmd, shiftKey: true, code: "BracketLeft" }), true), "prev", "German, which has no bracket there");
  assert.equal(shortcut(key("】", { ...cmd, shiftKey: true, code: "BracketRight" }), true), "next");
  // Many keyboards have another sign there, which is as plain as a letter.
  for (const [where, prev, next] of [["German", "Ü", "*"], ["Swedish", "Å", "^"], ["Italian", "È", "*"], ["Spanish", "^", "*"], ["Spanish, a dead key", "Dead", "+"], ["French", "Dead", "$"]]) {
    for (const [mods, mac] of [[{ ...cmd, shiftKey: true }, true], [both, false]]) {
      assert.equal(shortcut(key(prev, { ...mods, code: "BracketLeft" }), mac), "prev", where);
      assert.equal(shortcut(key(next, { ...mods, code: "BracketRight" }), mac), "next", where);
    }
  }
  assert.equal(shortcut(key("L", { ...both, code: "BracketRight" }), false), "say", "a letter that has a meaning keeps it there too");
  assert.equal(shortcut(key("+", { ...cmd, shiftKey: true, code: "Equal" }), true), null, "and the same sign means nothing elsewhere");
  assert.equal(shortcut(key("&", { ...cmd, code: "Digit1" }), true), "nth:1", "French, where a digit needs Shift");
  // The letter counts before the place: on a Dvorak keyboard "t" is where others have "k".
  assert.equal(shortcut(key("t", { ...cmd, code: "KeyK" }), true), "new");
  assert.equal(shortcut(key("y", { ...cmd, code: "KeyT" }), true), null);
});

test("the keys are written as they are pressed", () => {
  const written = (mac) => ["new", "wide", "next", "prev", "say", "nth:1", "nth:9", "settings"].flatMap((what) => keysOf(what, mac));
  assert.deepEqual(written(true), ["⌘T", "⌘N", "⇧⌘↩", "⇧⌘]", "⇧⌘[", "⌘L", "⌘1", "⌘9", "⌘,"]);
  assert.deepEqual(written(false), ["Ctrl+Shift+T", "Ctrl+Shift+N", "Ctrl+Shift+Enter", "Ctrl+Shift+]", "Ctrl+Shift+[", "Ctrl+Shift+L", "Ctrl+Shift+1", "Ctrl+Shift+9", "Ctrl+,"]);
});

/** The event of the keys that somebody reads, on a keyboard as in the United States. */
function pressed(written, mac) {
  const name = mac ? written.replace(/^[⇧⌘]+/, "") : written.split("+").at(-1);
  const held = { metaKey: written.includes("⌘"), ctrlKey: written.includes("Ctrl"), shiftKey: /⇧|Shift/.test(written) };
  const above = { "]": "}", "[": "{", ...Object.fromEntries([..."!@#$%^&*("].map((sign, i) => [i + 1, sign])) };
  const code = { "]": "BracketRight", "[": "BracketLeft", ",": "Comma", "↩": "Enter", Enter: "Enter" }[name] ?? (/\d/.test(name) ? `Digit${name}` : `Key${name}`);
  return key(code === "Enter" ? code : held.shiftKey ? above[name] ?? name : name.toLowerCase(), { ...held, code });
}

test("whoever presses the keys that are written gets what they stand for", () => {
  for (const mac of [true, false]) for (const what of ["new", "next", "prev", ...Array.from({ length: 9 }, (_, i) => `nth:${i + 1}`), "wide", "say", "settings"]) {
    const all = keysOf(what, mac);
    assert.ok(Array.isArray(all) && all.length, what);
    for (const written of all) assert.equal(shortcut(pressed(written, mac), mac), what, written);
  }
});

test("no shortcut while a character is chosen", () => {
  for (const mac of [true, false]) for (const how of [{ isComposing: true }, { keyCode: 229 }]) {
    const mods = mac ? cmd : both;
    assert.equal(shortcut(key("t", { ...mods, code: "KeyT" }), mac), "new");
    assert.equal(shortcut(key("t", { ...mods, code: "KeyT", ...how }), mac), null);
  }
});
