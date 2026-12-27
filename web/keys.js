// The keyboard shortcuts of the window. All of them work in a terminal too, so there are only as many as are
// needed: whatever is not named here belongs to the program in the terminal, or to the field that has the focus.

const WORD = { "]": "next", "}": "next", "[": "prev", "{": "prev", Enter: "wide", t: "new", n: "new", l: "say", ",": "settings" };
/** Where these keys are, for a keyboard that writes something else with them: "е" or "】". */
const PLACE = { BracketRight: "]", BracketLeft: "[", KeyT: "t", KeyN: "n", KeyL: "l", Comma: "," };
/** A letter counts before its place: on a Dvorak keyboard "t" is somewhere else. The brackets have no key of
 *  their own on many keyboards, so for them the place counts whatever is written there, as long as that has no
 *  meaning itself. */
function charOf({ key, code }) {
  const plain = /^[\x20-\x7e]$/.test(key);
  const char = plain ? key.toLowerCase() : key;
  return Object.hasOwn(WORD, char) || (plain && !/^Bracket/.test(code)) ? char : PLACE[code] ?? char;
}
/** On a Mac these want Shift beside Cmd, and the others must not have it. On Windows all have Ctrl and Shift,
 *  only the one for the settings has no Shift: without it, a letter is a key of the terminal. */
const SHIFTED = ["next", "prev", "wide"];

/** What a key does in this window: "next", "prev", "nth:1" to "nth:9", "new", "wide", "settings" or "say". Or
 *  null, and then the key is not this window's. */
export function shortcut(event, mac) {
  // While a character is chosen, every key belongs to that. WebKit says so with a number after it has ended.
  if (event.isComposing || event.keyCode === 229 || event.altKey) return null;
  if (mac ? !event.metaKey || event.ctrlKey : !event.ctrlKey || event.metaKey) return null;
  // The digits by their place: with Shift they write something else, and in France without it.
  const digit = /^Digit([1-9])$/.exec(event.code)?.[1] ?? /^[1-9]$/.exec(event.key)?.[0];
  const key = charOf(event);
  const what = digit ? `nth:${digit}` : Object.hasOwn(WORD, key) ? WORD[key] : null;
  const shift = mac ? SHIFTED.includes(what) : what !== "settings";
  return event.shiftKey === shift ? what : null;
}

/** How the keys of a shortcut are written, for who points at what does the same: a list of all that do it, the first
 *  one first. */
export function keysOf(what, mac) {
  const keys = { new: ["T", "N"], next: ["]"], prev: ["["], wide: [mac ? "↩" : "Enter"], say: ["L"], settings: [","] }[what] ?? [what.split(":")[1]];
  const held = mac ? (SHIFTED.includes(what) ? "⇧⌘" : "⌘") : what === "settings" ? "Ctrl+" : "Ctrl+Shift+";
  return keys.map((key) => held + key);
}
