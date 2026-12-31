// What is attached to a message, as words: how the agent is told of it, and how the page names it. Nothing here
// touches the window, so all of it can be tried without one.

/** A path as it stands in a message: as it is, or in quotes where a space or a mark in it could end it. */
export const written = (path) => (/^[^\s"'`,()[\]]+$/.test(path) ? path : `"${path.replaceAll('"', '\\"')}"`);

/** A folder ends with its separator, so that it is read as one. */
const asFolder = (path) => (/[\\/]$/.test(path) ? path : path + (path.includes("\\") && !path.includes("/") ? "\\" : "/"));

/** The message as the agent gets it: the user's words, and after them where everything is that they attached. The
 *  tools of the agents turn a path that ends a pasted text into a picture of their own, and then nobody can tell what
 *  stands on the input line: so the list ends with a bracket, and no path is ever the last word. */
export function withAttached(text, attached) {
  if (!attached.length) return text;
  const words = text.trimEnd();
  const list = attached.map(({ path, kind }) => written(kind === "folder" ? asFolder(path) : path)).join(", ");
  return `${words}${words ? " " : ""}[attached: ${list}]`;
}

/** The paths as a shell takes them on its line: each as it is, or in single quotes where a letter of it means something
 *  to the shell, and a space after each, so that the next word can follow. PowerShell, which a plain terminal runs on
 *  Windows, doubles a quote inside quotes and makes a list of a comma. A path with a key in it, such as Enter or
 *  Escape, is left out: typed, it would do something. */
export function typedPaths(paths, windows) {
  const plain = windows ? /^[A-Za-z0-9_.:\\/-]+$/ : /^[A-Za-z0-9_@%+=:,./-]+$/;
  const quoted = (path) => `'${path.replaceAll("'", windows ? "''" : "'\\''")}'`;
  return paths.filter((path) => !/[\x00-\x1f\x7f-\x9f]/.test(path)).map((path) => `${plain.test(path) ? path : quoted(path)} `).join("");
}

/** Adds what is new to a list of attached things. The same path is there only once. */
export function attachMore(attached, more) {
  const paths = new Set(attached.map((one) => one.path));
  return [...attached, ...more.filter((one) => !paths.has(one.path) && paths.add(one.path))];
}

/** How large a file is, in the unit that fits: 812 B, 34 KB, 1.2 MB. */
export function sizeOf(bytes) {
  if (bytes < 1000) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let [size, unit] = [bytes / 1000, 0];
  while (size >= 999.5 && unit < units.length - 1) { size /= 1000; unit++; }
  return `${size < 9.95 ? size.toFixed(1) : Math.round(size)} ${units[unit]}`;
}

/** A name that is too long, with its middle left out: the end says what kind of file it is. */
export function middleCut(name, most = 24) {
  const letters = [...name];
  if (letters.length <= most) return name;
  const end = Math.min(10, Math.floor(most / 2) - 1);
  return `${letters.slice(0, most - end - 1).join("")}…${letters.slice(-end).join("")}`;
}

const KINDS = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp", bmp: "image/bmp", tif: "image/tiff", tiff: "image/tiff", heic: "image/heic", heif: "image/heif", avif: "image/avif" };
/** The end of a name, in small letters, or nothing: `png` of `Shot.PNG`. */
export const endOf = (name) => /\.([A-Za-z0-9]{1,8})$/.exec(name)?.[1].toLowerCase() ?? "";
/** What kind of picture a file with this name is, for the window to draw it. */
export const pictureKind = (name) => KINDS[endOf(name)] ?? "";

/** A name for something that was pasted, of letters that a request can carry. One without a name, as a picture of
 *  the screen has none, gets one from its kind. */
export function pastedName(name, kind) {
  const end = Object.keys(KINDS).find((end) => KINDS[end] === kind);
  const plain = (name || `pasted${end ? `.${end}` : ""}`).replace(/[^A-Za-z0-9._-]+/g, "-");
  return plain.slice(-80) || "pasted";
}
