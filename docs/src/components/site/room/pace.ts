/**
 * How many samples the room traces per frame (room.ts's sampling loop).
 *
 * One sample a frame ties the image to the display's refresh: its 48 samples
 * take about 0.8 s at 60 Hz, though a fast GPU traces one in 2 to 3 ms. So
 * the batch grows while frames come quickly and shrinks when they do not;
 * slow GPUs stay at one sample a frame.
 */

/** The most samples traced in one frame. */
export const MAX_BATCH = 4

/** A frame shorter than this (ms) leaves room for more samples. */
const FAST_MS = 20
/** A frame longer than this (ms) had too many. */
const SLOW_MS = 34

/**
 * The next frame's samples, from the last frame's `batch` and the time
 * between the last two frames; `frameMs` is null when an image starts.
 */
export function nextBatch(batch: number, frameMs: number | null): number {
  if (frameMs === null) return 1
  if (frameMs < FAST_MS) return Math.min(MAX_BATCH, batch * 2)
  if (frameMs > SLOW_MS) return Math.max(1, Math.floor(batch / 2))
  return batch
}
