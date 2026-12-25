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

export function button(cls, onClick) {
  const node = el("button", cls);
  node.type = "button";
  node.addEventListener("click", (event) => { event.stopPropagation(); onClick(event); });
  return node;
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
