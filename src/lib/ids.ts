/**
 * Record ids cross the IPC boundary as JSON numbers. They are exact only up to
 * Number.MAX_SAFE_INTEGER (2^53 - 1); the backend refuses ids at or above that
 * limit, and the frontend never guesses: anything that is not a plain positive
 * safe integer is rejected rather than rounded.
 */
export function parseId(value: string): number | null {
  if (!/^[1-9]\d{0,15}$/.test(value)) return null;
  const id = Number(value);
  return Number.isSafeInteger(id) ? id : null;
}
