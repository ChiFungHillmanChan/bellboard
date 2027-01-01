// Small helpers. Text from sessions only ever goes in through textContent.
export const $ = (id) => document.getElementById(id);

export function el(tag, cls, ...children) {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  node.append(...children);
  return node;
}

export function put(node, text) {
  if (node.textContent !== text) node.textContent = text;
}

/** The same for a text that can be cut, or that is short already: in full under the pointer. */
export function putCut(node, text, full = text) {
  put(node, text);
  if (node.title !== full) node.title = full;
}

export function button(cls, onClick) {
  const node = el("button", cls);
  node.type = "button";
  node.addEventListener("click", (event) => { event.stopPropagation(); onClick(event); });
  return node;
}

/** How much of a limit is used: perhaps a name, a bar, and a number. */
export const createMeter = (...name) => el("span", "meter", ...name, el("i", "", el("b")), el("span"));
/** From where a limit is near, and from where it is as good as reached. */
export const levelOf = (percent) => (percent > 90 ? "full" : percent > 70 ? "high" : "fine");
/** `says`: the number in words, where nobody could know otherwise whether it is what is used or what is left. */
export function putMeter(node, percent, says = `${Math.round(percent)}%`) {
  node.dataset.level = levelOf(percent);
  node.querySelector("b").style.width = `${Math.min(100, percent)}%`;
  put(node.lastElementChild, says);
}

const asking = new Map(); // a dialog, and what gives its last question the answer

/** Gives the last question of a dialog its answer, if it has none yet: what the dialog says of it is gone with the next
 *  one. Answers false while that question is still open. There is no room for another then. */
export function settleLast(dialog) {
  if (dialog.open) return false;
  asking.get(dialog)?.(); // a promise takes only the first answer, so this can be said again
  return true;
}

const whenClosed = ({ currentTarget }) => settleLast(currentTarget);

/** Puts a question with a dialog whose last one is settled. `read`: what the answer is, from the value of the button that
 *  closed it, or "" when none did. The browser says only with a later frame that a dialog has closed. It can be open
 *  again by then, and that is no answer to the question that it has now. */
export function askWith(dialog, read) {
  dialog.returnValue = "";
  dialog.addEventListener("close", whenClosed); // always the same function, so there is only one, however often it asks
  dialog.showModal();
  return new Promise((done) => asking.set(dialog, () => done(read(dialog.returnValue))));
}

/** Asks before something that cannot be taken back. Answers null, or whether the box is ticked. `no`: other words for
 *  Cancel, where those could mean two things. */
export function confirmed({ title, text, yes, no = "", check, calm = false }) {
  const dialog = $("confirm");
  if (!settleLast(dialog)) return Promise.resolve(null);
  put($("confirm-h"), title);
  put($("confirm-text"), text);
  put($("confirm-yes"), yes);
  put($("confirm-no"), no);
  $("confirm-no").previousElementSibling.hidden = Boolean(no);
  $("confirm-yes").classList.toggle("danger", !calm);
  $("confirm-yes").classList.toggle("go", calm);
  $("confirm-check").hidden = !check;
  put($("confirm-check").lastElementChild, check ?? "");
  $("confirm-box").checked = true;
  return askWith(dialog, (value) => (value === "yes" ? { checked: Boolean(check) && $("confirm-box").checked } : null));
}
