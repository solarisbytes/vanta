import { useCallback, useRef, useState } from "react";

/**
 * Runs one async action at a time and exposes a `pending` flag for buttons.
 * The ref guard prevents double-submits before React re-renders.
 */
export function useAsyncAction() {
  const [pending, setPending] = useState(false);

  const inFlight = useRef(false);

  const run = useCallback(async (action: () => Promise<void>): Promise<void> => {
    if (inFlight.current) return;
    inFlight.current = true;
    setPending(true);
    try {
      await action();
    } finally {
      inFlight.current = false;
      setPending(false);
    }
  }, []);

  return { pending, run };
}

/** Like `useAsyncAction` but tracks which labeled operation is in flight. */
export function useAsyncTask<K extends string>() {
  const [busy, setBusy] = useState<K | null>(null);
  const inFlight = useRef<K | null>(null);

  const run = useCallback(async (key: K, action: () => Promise<void>): Promise<void> => {
    if (inFlight.current !== null) return;
    inFlight.current = key;
    setBusy(key);
    try {
      await action();
    } finally {
      inFlight.current = null;
      setBusy(null);
    }
  }, []);

  return { busy, pending: busy !== null, run };
}
