// Pure helpers: numbers in, plain data out. The words are in i18n.js.

/** The same rule as `count_states` in core/src/monitor.rs. */
export function lampOf({ status, pid }) {
  if (status === "busy" || status === "shell") return "working";
  if (status === "waiting") return "waiting";
  if (status === "blocked") return pid == null ? "stalled" : "waiting";
  return status === "idle" || status === "open" ? status : "unknown";
}

export function duration(ms) {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return { unit: "s", a: s };
  if (s < 3600) return { unit: "m", a: Math.floor(s / 60) };
  if (s < 86_400) return { unit: "h", a: Math.floor(s / 3600), b: Math.floor((s % 3600) / 60) };
  return { unit: "d", a: Math.floor(s / 86_400) };
}

/** Old data must never look new: three missed refreshes, and at least five seconds. */
export function freshness(now, beatAt, everyMs) {
  const forMs = now - beatAt;
  return { stale: forMs > Math.max(3 * everyMs, 5000), forMs };
}

export function clock(ms) {
  const d = new Date(ms);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
}

const inside = (path, folder) => folder !== "" && (path.startsWith(`${folder}/`) || path.startsWith(`${folder}\\`));

export function shortPath(path, home) {
  if (path === home && home !== "") return "~";
  return inside(path, home) ? `~${path.slice(home.length)}` : path;
}

/** "Edit /a/shop/src/x.ts" in a session that runs in /a/shop reads better as "Edit src/x.ts". */
export function withoutFolder(text, folder) {
  if (folder.length < 2) return text;
  // Only where a path starts: not in the middle of a longer one.
  return text.split(folder).reduce((done, rest) => (/[\s"'=:(]$/.test(done) && /^[\\/]/.test(rest) ? done + rest.slice(1) : done + folder + rest));
}

/** `chosen`: the states to show, none meaning all. */
export function matches(session, { chosen, tool, text }, toolName) {
  if (chosen.size && !chosen.has(lampOf(session))) return false;
  if (tool && session.tool !== tool) return false;
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  const all = [session.name, session.cwd, toolName, session.doing?.text ?? ""].join("\n").toLowerCase();
  return words.every((word) => all.includes(word));
}

const letters = (text) => text.replace(/[^\p{L}\p{N}]/gu, "");

/** Whether a terminal's screen shows this text, whatever its line breaks and frames. */
export function screenHas(screen, text) {
  const wanted = letters(text).slice(0, 60);
  if (wanted.length >= 12) return letters(screen).includes(wanted);
  // A short one, like "ls", is also a part of other words, so there it has to stand by itself.
  const exact = text.trim().replace(/[\\^$.*+?()[\]{}|]/g, "\\$&");
  return wanted.length > 0 && new RegExp(`(^|[^\\p{L}\\p{N}])${exact}($|[^\\p{L}\\p{N}])`, "mu").test(screen);
}
