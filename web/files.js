// What is attached to a message, in the window: a row of small cards above the message box, and a dialog that shows
// one of them larger. A picture is drawn on a canvas from the bytes that the app gives: the page loads no file, and a
// name is text like every other.
import { middleCut, pictureKind, sizeOf } from "./attach.js";
import { $, button, el, put } from "./dom.js";
import { sync } from "./sync.js";

const { invoke } = window.__TAURI__.core;
let words = () => ""; // the words of the page in the user's language
let takeOff = () => {}; // takes one of them off the row that is shown now
let looked = null; // what the dialog shows

const SHAPES = { folder: "M1.5 4.5v8h13v-7H8l-1.5-2h-5z", file: "M4 1.5h5.5l3 3v10H4zM9.5 1.5v3h3", off: "M4 4l8 8M12 4l-8 8" };
function sign(shape) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const path = document.createElementNS(svg.namespaceURI, "path");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  path.setAttribute("d", SHAPES[shape]);
  svg.append(path);
  return svg;
}

/** The picture at this path, or nothing where the app does not give it or the window cannot draw it. `width`: so
 *  wide, for a small one: a large photograph is then never whole in memory. */
const pictureOf = (one, width) => invoke("picture", { path: one.path })
  .then((bytes) => createImageBitmap(new Blob([bytes], { type: pictureKind(one.name) }), width ? { resizeWidth: width, resizeQuality: "medium" } : {}))
  .catch(() => null);

/** A canvas with the picture on it, which is given back then. `cover`: it fills a square, and loses its edges. */
function drawn(bitmap, width, height, cover) {
  const canvas = el("canvas");
  Object.assign(canvas, { width, height });
  const scale = (cover ? Math.max : Math.min)(width / bitmap.width, height / bitmap.height);
  const [w, h] = [bitmap.width * scale, bitmap.height * scale];
  canvas.getContext("2d").drawImage(bitmap, (width - w) / 2, (height - h) / 2, w, h);
  bitmap.close();
  return canvas;
}

/** The row above the message box. `busy`: these are on their way to the agent, and nothing can be done with them. */
export function drawFiles(files, t, busy, remove) {
  [words, takeOff] = [t, remove];
  const root = $("say-files");
  root.hidden = !files.length;
  root.classList.toggle("busy", busy);
  root.setAttribute("aria-label", t("files.label"));
  sync(root, files, (one) => one.path, (one) => {
    const mark = el("span", "thumb", sign(one.kind === "folder" ? "folder" : "file"));
    const open = button("file-open", () => look(one));
    const off = button("file-off", () => takeOff(one));
    open.append(mark, el("span", "", middleCut(one.name)));
    off.append(sign("off"));
    const card = el("div", "file", open, off);
    card.setAttribute("role", "listitem");
    card.dataset.kind = one.kind;
    // What the window cannot draw keeps the sign of a file.
    if (one.kind === "picture") pictureOf(one, 96).then((bitmap) => bitmap && mark.replaceChildren(drawn(bitmap, 56, 56, true)));
    return card;
  }, (card, one) => {
    const [open, off] = card.children;
    open.title = one.path;
    open.setAttribute("aria-label", t("files.open", one.name));
    off.title = t("files.remove", one.name);
    off.setAttribute("aria-label", off.title);
    open.disabled = off.disabled = busy;
  });
}

/** Shows one attached thing larger: a picture as it is, of a folder the names in it, and of every other file what
 *  is known without opening it. */
async function look(one) {
  const [dialog, body] = [$("look"), $("look-body")];
  if (dialog.open) return;
  looked = one;
  put($("look-h"), one.name);
  put($("look-about"), [words(`files.kind.${one.kind}`), one.size === null ? "" : sizeOf(one.size)].filter(Boolean).join(", "));
  put($("look-path"), one.path);
  body.replaceChildren();
  body.dataset.kind = one.kind;
  dialog.showModal();
  if (one.kind === "picture") {
    const bitmap = await pictureOf(one);
    if (looked !== one || !dialog.open) return bitmap?.close();
    if (!bitmap) return body.replaceChildren(el("p", "", words("files.noPicture")));
    // As large as it is, up to what a wide window shows. The stylesheet makes it fit.
    const fits = Math.min(1, 1600 / bitmap.width, 1200 / bitmap.height);
    body.replaceChildren(drawn(bitmap, Math.max(1, Math.round(bitmap.width * fits)), Math.max(1, Math.round(bitmap.height * fits)), false));
  } else if (one.kind === "folder") {
    const inside = await invoke("inside", { path: one.path }).catch(() => null);
    if (looked !== one || !dialog.open) return;
    if (!inside?.names.length) return body.replaceChildren(el("p", "", words(inside ? "files.emptyFolder" : "files.noNames")));
    const names = inside.names.map(({ name, folder }) => el("li", folder ? "folder" : "", sign(folder ? "folder" : "file"), el("span", "", name)));
    body.replaceChildren(el("ul", "", ...names), ...(inside.more ? [el("p", "", words("files.more", inside.more))] : []));
  }
}
