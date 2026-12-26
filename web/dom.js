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

/** The same for a text that can be cut: in full under the pointer. */
export function putCut(node, text) {
  put(node, text);
  if (node.title !== text) node.title = text;
}

export function button(cls, onClick) {
  const node = el("button", cls);
  node.type = "button";
  node.addEventListener("click", (event) => { event.stopPropagation(); onClick(event); });
  return node;
}

/** How much of a limit is used: perhaps a name, a bar, and a number. */
export const createMeter = (...name) => el("span", "meter", ...name, el("i", "", el("b")), el("span"));
export function putMeter(node, percent) {
  node.dataset.level = percent > 90 ? "full" : percent > 70 ? "high" : "fine";
  node.querySelector("b").style.width = `${Math.min(100, percent)}%`;
  put(node.lastElementChild, `${Math.round(percent)}%`);
}

/** Asks before something that cannot be taken back. Answers null, or whether the box is ticked. */
export function confirmed({ title, text, yes, check, calm = false }) {
  const dialog = $("confirm");
  if (dialog.open) return Promise.resolve(null);
  put($("confirm-h"), title);
  put($("confirm-text"), text);
  put($("confirm-yes"), yes);
  $("confirm-yes").classList.toggle("danger", !calm);
  $("confirm-yes").classList.toggle("go", calm);
  $("confirm-check").hidden = !check;
  put($("confirm-check").lastElementChild, check ?? "");
  $("confirm-box").checked = true;
  dialog.returnValue = "";
  dialog.showModal();
  return new Promise((done) => dialog.addEventListener("close", () => done(dialog.returnValue === "yes" ? { checked: Boolean(check) && $("confirm-box").checked } : null), { once: true }));
}
