// The terminals inside this window. Each one shows a real program that runs in a real terminal
// on the Rust side; here are only its picture and its keys.
import { $, el } from "./dom.js";
import { menuOf, promptHas, screenHas } from "./format.js";
import { settingsOpen } from "./settings.js";

const { invoke, Channel } = window.__TAURI__.core;
const mac = navigator.userAgent.includes("Macintosh");
export const terminals = new Map(); // number -> { term, box, tool, folder, key, ended }
let shown = null;

// Always dark: every agent's colours are made for that.
const theme = { background: "#1c1c1e", foreground: "#f2f2f7", cursor: "#f2f2f7", selectionBackground: "#48607f" };
const font = 'ui-monospace, "SF Mono", Menlo, "Cascadia Mono", Consolas, monospace';

function create() {
  const box = el("div", "term");
  $("terms").append(box);
  const term = new window.Terminal({ theme, fontFamily: font, fontSize: 12.5, scrollback: 8000, cursorBlink: false, allowProposedApi: true });
  term.open(box);
  // Windows has one key for "copy" and "stop": it copies when something is selected.
  term.attachCustomKeyEventHandler((event) => {
    if (mac || !event.ctrlKey || event.altKey || event.type !== "keydown") return true;
    const key = event.key.toLowerCase();
    return !(key === "v" || (key === "c" && term.hasSelection()));
  });
  return { term, box, ended: false };
}

/** The size that fits, from the measured size of one character. */
function size({ term, box }) {
  const cell = term._core?._renderService?.dimensions?.css?.cell;
  if (!cell?.width || !cell?.height || !box.clientWidth || !box.clientHeight) return null;
  return { cols: Math.max(20, Math.floor((box.clientWidth - 22) / cell.width)), rows: Math.max(5, Math.floor((box.clientHeight - 16) / cell.height)) };
}

export function fit() {
  const entry = terminals.get(shown);
  const next = entry && size(entry);
  if (!next || (next.cols === entry.term.cols && next.rows === entry.term.rows)) return;
  entry.term.resize(next.cols, next.rows);
  if (!entry.ended) invoke("terminal_size", { id: shown, ...next });
}
new ResizeObserver(fit).observe($("terms"));

/** `what` is { new: { tool, folder } } or { continue: { key } }. Answers the terminal's number.
 *  It stays out of sight until `showTerminal`: the user may be typing in another one. */
export async function openHere(what, about) {
  const area = $("terms");
  const { hidden } = area;
  area.hidden = false; // only for a moment, to measure
  const entry = { ...create(), ...about };
  const { cols, rows } = size(entry) ?? { cols: 100, rows: 30 };
  entry.term.resize(cols, rows);
  entry.box.hidden = true;
  area.hidden = hidden;
  const output = new Channel();
  output.onmessage = (bytes) => entry.term.write(new Uint8Array(bytes));
  try {
    const id = await invoke("open_here", { what, cols, rows, output });
    terminals.set(id, entry);
    entry.term.onData((text) => { if (!entry.ended) invoke("terminal_type", { id, text }); });
    entry.term.onBinary((text) => { if (!entry.ended) invoke("terminal_type", { id, text }); });
    return id;
  } catch (error) {
    entry.term.dispose();
    entry.box.remove();
    throw error;
  }
}

export function showTerminal(id) {
  shown = id;
  $("terms").hidden = id === null;
  for (const [n, { box }] of terminals) box.hidden = n !== id;
  if (id !== null) requestAnimationFrame(() => {
    fit();
    // What is being typed in a search must not go to an agent, nor a key that is meant for Settings.
    if (shown === id && !settingsOpen() && !document.activeElement?.matches("input, select")) terminals.get(id)?.term.focus();
  });
}

export function ended(id) {
  const entry = terminals.get(id);
  if (!entry) return;
  entry.ended = true;
}

export function forget(id) {
  const entry = terminals.get(id);
  if (!entry) return;
  terminals.delete(id);
  entry.term.dispose();
  entry.box.remove();
}

/** Only what can be seen when it is scrolled down: an older question may be further up. */
function screen(id) {
  const buffer = terminals.get(id)?.term.buffer.active;
  const rows = [];
  for (let i = buffer?.baseY; i < buffer?.length; i++) rows.push(buffer.getLine(i)?.translateToString(true) ?? "");
  return rows;
}

/** Whether this text is on the terminal's screen now, so that a key answers what the user reads. */
export const onScreen = (id, text) => screenHas(screen(id).join("\n"), text);

export const menuOn = (id) => menuOf(screen(id));
export const typedAlone = (id, text) => promptHas(screen(id), text);
