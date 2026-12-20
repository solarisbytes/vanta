import { useCallback, useMemo, useRef } from "react";

/** Tracks the newest async request so stale responses can be ignored. */
export function useLatestRequest() {
  const requestIdRef = useRef(0);

  const begin = useCallback(() => ++requestIdRef.current, []);
  const isLatest = useCallback((requestId: number) => requestId === requestIdRef.current, []);
  const invalidate = useCallback(() => {
    requestIdRef.current += 1;
  }, []);
  return useMemo(() => ({ begin, isLatest, invalidate }), [begin, isLatest, invalidate]);
}
