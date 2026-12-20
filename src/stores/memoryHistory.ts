/** Number of 1 Hz samples kept for the core memory sparkline. */
export const MEMORY_HISTORY_LENGTH = 60;

/** Empty memory history (all zeros) for initial state and session resets. */
export function emptyMemoryHistory(): number[] {
  return Array.from({ length: MEMORY_HISTORY_LENGTH }, () => 0);
}

/** Appends one sample, keeping the newest `MEMORY_HISTORY_LENGTH` values. */
export function appendMemorySample(history: number[], memoryBytes: number): number[] {
  return [...history.slice(-(MEMORY_HISTORY_LENGTH - 1)), memoryBytes];
}
