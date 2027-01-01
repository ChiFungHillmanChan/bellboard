// How a limit of a plan runs: how much of its time has passed, and whether the use is ahead of that. Nothing here
// touches the window, so all of it can be tried without one.

/** Before so much of a limit's time has passed, and with less used than this, its pace says nothing yet. */
const EARLY = 0.1, LITTLE = 5;

/** `limit`: how much is used in percent, how long the limit is in minutes, and when it starts again in seconds.
 *  `read`: when that was read, and `now`, both in milliseconds. Answers with how much of its time has passed by now
 *  (0 to 1), and with what follows if the use goes on as it did until it was read: `fullAt`, when it is reached before
 *  it starts again, or `lasts`. `reached`: it is. Nothing where the time of the limit is not known, and no pace where it
 *  is too early for one, or where the reading is too old for one: this is counted, never guessed. */
export function paceOf({ percent, minutes, resetsAt }, read, now = Date.now()) {
  const [end, length] = [resetsAt * 1000, minutes * 60_000];
  const start = end - length;
  if (!Number.isFinite(percent) || !(length > 0) || !Number.isFinite(start) || now >= end || read < start || read > end) return null;
  const gone = Math.min(1, Math.max(0, (now - start) / length));
  const unsaid = { gone, fullAt: null, lasts: false, reached: false };
  if (percent >= 100) return { ...unsaid, reached: true };
  if ((read - start) / length < EARLY || percent < LITTLE) return unsaid;
  // A reading carries a pace only while more of the time that has passed lies before it than after it: what was
  // used since then, nobody knows. And a time that has come already without the limit being reached is none.
  const fullAt = start + ((read - start) * 100) / percent;
  if (now - read >= read - start || fullAt <= now) return unsaid;
  return fullAt < end ? { ...unsaid, fullAt: Math.round(fullAt) } : { ...unsaid, lasts: true };
}
