// The keyboard shortcuts of the window. All of them work in a terminal too, so there are only as many as are
// needed: whatever is not named here belongs to the program in the terminal, or to the field that has the focus.

const WORD = { "]": "next", "}": "next", "[": "prev", "{": "prev", Enter: "wide", t: "new", l: "say", ",": "settings" };
/** Where these keys are, for a keyboard that writes something else with them: "е" or "】". */
const PLACE = { BracketRight: "]", BracketLeft: "[", KeyT: "t", KeyL: "l", Comma: "," };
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
  const key = /^[\x20-\x7e]$/.test(event.key) ? event.key.toLowerCase() : PLACE[event.code] ?? event.key;
  const what = digit ? `nth:${digit}` : Object.hasOwn(WORD, key) ? WORD[key] : null;
  const shift = mac ? SHIFTED.includes(what) : what !== "settings";
  return event.shiftKey === shift ? what : null;
}

/** How the keys of a shortcut are written, for who looks at the button that does the same. */
export const keysOf = (what, mac) => ({ new: mac ? "⌘T" : "Ctrl+Shift+T", wide: mac ? "⇧⌘↩" : "Ctrl+Shift+Enter" })[what];
