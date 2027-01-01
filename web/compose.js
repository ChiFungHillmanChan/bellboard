// The message box under a terminal. What is typed here is given to the app as it is. The app types it on
// the agent's own input line, and presses Enter only when it stands alone there (`say_to` in Rust).
// A file that is put into a terminal itself is typed there as where it is: see `typeInto`.
import { attachMore, pastedName, typedPaths, withAttached } from "./attach.js";
import { $, put, putCut } from "./dom.js";
import { drawFiles } from "./files.js";
import { isInApp, lampOf } from "./format.js";
import { canMove, current, isOpen, isPlain } from "./side.js";
import { paste, terminals } from "./term.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const box = $("say-text");
/** What belongs to each terminal, by its number: an agent gets its key a moment later, and can change
 *  it. `last`: the last message to it. `first`: the one it was opened with. `note`: why a message was not
 *  sent. `files`: what is attached to the next message, and `sending`: to the one that is on its way. */
const kept = new Map();
const of = (id) => {
  if (!kept.has(id)) kept.set(id, { draft: "", last: "", first: "", note: null, files: [], sending: [] });
  return kept.get(id);
};
const early = new Set(); // the terminals that have ended with their first message before the page has their number
let shown = null; // the terminal whose draft is in the box
let key = null; // the session that gets what is typed, while it can
let held = null; // the terminal whose box had the keys when it was closed
let onWay = 0; // how many messages the app has not answered yet
let again = () => {};

/** The height of the box comes from a copy of its text (see `.grow`): to measure it, the terminal above
 *  would have to move. While a message is on its way the box keeps its height. The app compares the screen
 *  of the terminal then, and with another size its tool would draw something else there. */
function changed() {
  if (!onWay) box.parentElement.dataset.text = box.value;
  $("say-send").disabled = !key || !(box.value.trim() || kept.get(shown)?.files.length);
}

function fill(text) {
  box.value = text;
  changed();
}

/** `session`: what runs in the terminal that is shown, or what is shown without one. `reason`: the words
 *  for a code. `drawCard`: draws the card of a full account, which lies on the note, and answers whether it is there.
 *  It waits while the note `warns` of a message that was not sent. */
export function drawCompose(session, name, t, reason, drawCard) {
  again = () => drawCompose(session, name, t, reason, drawCard);
  for (const id of kept.keys()) {
    if (terminals.has(id)) early.delete(id);
    else if (!early.has(id)) kept.delete(id);
  }
  const id = current.terminal;
  const lamp = session && lampOf(session);
  // Nobody gets it any more, and nobody but the page has it.
  const left = isOpen() && !current.sub && terminals.get(id)?.ended ? of(id).draft : "";
  $("unsent").hidden = !left;
  if ($("unsent-text").value !== left) $("unsent-text").value = left;
  // A shell is typed to in its terminal. The app types only on the input line of an agent that it has opened.
  $("say").hidden = !isOpen() || isPlain() || Boolean(current.sub || terminals.get(id)?.ended) || (id === null && !current.starting && !isInApp(session) && (!canMove(session) || session.past));
  if (shown !== id) {
    shown = id;
    fill(id === null ? "" : of(id).draft);
  }
  // It has its room from the start, so that a new terminal gets the size that it keeps.
  const closed = isPlain() ? reason("inShell") : id === null && !current.starting ? reason(isInApp(session) ? "inApp" : "notHere") : !session || id === null ? t("starting") : lamp === "waiting" ? reason("asking") : null;
  key = closed === null ? session.key : null;
  if (box.disabled !== Boolean(closed)) {
    if (closed) held = document.activeElement === box ? id : null;
    box.disabled = Boolean(closed);
    // The user goes on where the question came, but not if they have gone somewhere else.
    if (!closed && held === id && document.activeElement === document.body) box.focus();
  }
  const one = id === null ? null : of(id);
  // The row of a message that is on its way stays as it is: like the box, it keeps its height until the app has answered.
  drawFiles(one?.sending.length ? one.sending : one?.files ?? [], t, Boolean(one?.sending.length), (gone) => {
    one.files = one.files.filter((file) => file.path !== gone.path);
    box.focus();
    again();
  });
  // Someone has pressed Enter in the terminal since. After a question it goes on without that.
  if (one?.note?.lamp === "idle" && lamp === "working") one.note = null;
  if (one?.note) one.note.lamp = lamp;
  const note = one?.note;
  const says = closed ?? (!note ? t("say.hint") : note.first && note.code !== "unsent" ? t("say.first", reason(note.code)) : reason(note.code));
  const alert = closed === null ? Boolean(note) : lamp === "waiting" && id !== null;
  put($("say-note"), says);
  $("say").classList.toggle("alert", alert);
  // The card says itself that the agent asks something. That a message cannot be typed here has its place in the box.
  $("side-full-said").hidden = !alert || $("say").hidden;
  putCut($("side-full-said"), says);
  const covered = drawCard(closed === null && alert);
  box.setAttribute("aria-label", t("say.to", name));
  box.parentElement.dataset.drop = t("files.drop");
  box.placeholder = covered && id === null && !current.starting ? says : t("say.to", name);
  changed();
}

/** The app did not send it. What is not in the terminal now comes back to the box, with what was attached to it. */
function refused(id, code, text, first = false, files = []) {
  const one = of(id);
  one.note = { code, first };
  if (code !== "unsent" && text) one.draft = [text, one.draft].filter(Boolean).join("\n");
  if (code !== "unsent") one.files = attachMore(files, one.files);
  if (id === shown) fill(one.draft);
  again();
}

async function send() {
  const [id, text] = [shown, box.value];
  const files = kept.get(id)?.files ?? [];
  if (!key || !(text.trim() || files.length)) return;
  Object.assign(of(id), { draft: "", last: text, note: null, files: [], sending: files });
  onWay++;
  fill("");
  const sent = invoke("say", { key, text: withAttached(text, files) });
  again();
  await sent.catch((code) => refused(id, code, text, false, files));
  onWay--;
  if (kept.has(id)) of(id).sending = [];
  changed();
  again();
}

/** Attaches these to the next message for the agent in this terminal. `code`: why something else was not attached. */
function attach(id, files, code = null) {
  if (!kept.has(id) && !terminals.has(id)) return;
  const one = of(id);
  one.files = attachMore(one.files, files);
  // What says that something was not attached goes when the next thing is. A warning about a message stays.
  if (code) one.note = { code, first: false };
  else if (["tooLarge", "unkept", "noFile"].includes(one.note?.code)) one.note = null;
  again();
}

/** What was pasted and is no words, as files that are somewhere. A file that was copied in the Finder or the Explorer
 *  is where it is. What is nowhere yet, as a picture of the screen, is kept by the app first. `text`: the words on the
 *  clipboard, for the programs that copy words and a picture of them together: there the words were meant, and they
 *  are the answer. `code`: why something is not among the files. */
async function whereOf(blobs, text) {
  const copied = await invoke("copied").catch(() => []);
  if (copied.length) return { files: copied, code: null };
  if (text) return { text };
  const keeps = blobs.map(async (blob) => invoke("keep_pasted", new Uint8Array(await blob.arrayBuffer()), { headers: { name: pastedName(blob.name, blob.type) } }));
  const all = await Promise.allSettled(keeps);
  return { files: all.filter((one) => one.status === "fulfilled").map((one) => one.value), code: blobs.length ? all.find((one) => one.status === "rejected")?.reason ?? null : "noFile" };
}

/** What was pasted into the message box and is no words: it is attached to the next message. */
async function pasted(id, blobs, text) {
  const { files, code, text: words } = await whereOf(blobs, text);
  if (files) return attach(id, files, code);
  if (id !== shown || box.disabled) return;
  // As a paste does it, so that it can be taken back. Where the keys are somewhere else by now, without that.
  if (document.activeElement === box && document.execCommand("insertText", false, words)) return;
  box.setRangeText(words, box.selectionStart, box.selectionEnd, "end");
  box.dispatchEvent(new Event("input", { bubbles: true }));
}

/** Types where these files are on the line of what runs in a terminal, as the terminals of the system do it with a
 *  file that is put into them. Nobody presses Enter: what happens with them is for the user to say. */
const typeInto = (id, paths) => paste(id, typedPaths(paths, navigator.userAgent.includes("Windows")));
/** The plain terminal that is open and runs. It has no message box, so what is dropped on the window is for it. */
const plainOpen = () => (isOpen() && isPlain() && !current.sub && terminals.has(current.terminal) && !terminals.get(current.terminal).ended && !document.querySelector("dialog[open]") ? current.terminal : null);

/** A new agent was opened with a message that waits for it. */
export const began = (id, text) => { if (text) Object.assign(of(id), { first: text, last: text }); };
/** That message was not sent. The user may have sent another one since. `text`: the message, which this page does not
 *  know of an agent that the app has started by itself. */
export function firstUnsent(id, code, text) {
  if (!terminals.has(id)) early.add(id);
  refused(id, code, of(id).first || text, true);
}

$("say-send").addEventListener("click", () => { send(); box.focus(); });
box.addEventListener("input", () => {
  Object.assign(of(shown), { draft: box.value, note: null });
  again();
});
box.addEventListener("paste", (event) => {
  const data = event.clipboardData;
  const blobs = [...(data?.files ?? [])];
  if (!blobs.length && !data?.types.includes("Files")) return; // words, as ever
  event.preventDefault();
  pasted(shown, blobs, data.getData("text/plain"));
});
// A file that is dragged over the window is for the agent whose message box is open. The window tells where it is.
// Behind a dialog nothing is taken: the user is somewhere else then.
const takes = () => !$("say").hidden && shown !== null && !document.querySelector("dialog[open]");
listen("tauri://drag-enter", () => {
  $("say").classList.toggle("drop", takes());
  $("terms").classList.toggle("drop", plainOpen() !== null);
});
const dropEnds = () => { for (const place of [$("say"), $("terms")]) place.classList.remove("drop"); };
listen("tauri://drag-leave", dropEnds);
listen("tauri://drag-drop", async ({ payload }) => {
  dropEnds();
  const plain = plainOpen();
  if (plain !== null && payload?.paths?.length) {
    if (typeInto(plain, payload.paths)) terminals.get(plain).term.focus();
    return;
  }
  const id = shown;
  if (!takes() || !payload?.paths?.length) return;
  const files = await invoke("attached", { paths: payload.paths }).catch(() => []);
  attach(id, files, files.length ? null : "noFile");
  if (id === shown && !box.disabled) box.focus();
});
// A terminal pastes the words on the clipboard. Of a file those are only its name, and a picture has none: so before
// the terminal hears of it, where the file is gets typed instead. In the terminal of an agent the user types to the
// tool itself, so it goes there too, and not to the message box.
$("terms").addEventListener("paste", async (event) => {
  const data = event.clipboardData;
  const blobs = [...(data?.files ?? [])];
  const id = [...terminals].find(([, entry]) => entry.box.contains(event.target))?.[0];
  if (id === undefined || (!blobs.length && !data?.types.includes("Files"))) return; // words, as ever
  event.preventDefault();
  event.stopPropagation();
  const { files, code, text } = await whereOf(blobs, data.getData("text/plain"));
  if (text) return paste(id, text);
  typeInto(id, files.map((one) => one.path));
  // Why something was not typed stands under the terminal of an agent. A plain terminal has no place for that.
  if (code) attach(id, [], code);
}, true);
box.addEventListener("keydown", (event) => {
  // Keys that choose a character. For the Enter that ends it, WebKit says so only with this number.
  if (event.isComposing || event.keyCode === 229) return;
  if (event.key === "Enter" && !event.shiftKey && !event.altKey) {
    event.preventDefault();
    send();
  } else if (event.key === "ArrowUp" && !box.value && of(shown).last) {
    event.preventDefault();
    fill(of(shown).draft = of(shown).last);
    box.setSelectionRange(box.value.length, box.value.length);
  }
});
