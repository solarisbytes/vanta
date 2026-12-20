import { useEffect, useRef, useState, type DependencyList } from "react";

export interface PolledResource<T> {
  data: T | null;

  error: string | null;
  updatedAt: number | null;
}

/**
 * Loads a resource immediately, then refreshes it on an interval. A new
 * dependency set resets the data; a failed refresh keeps the last good data.
 */
export function usePolledResource<T>(
  loader: () => Promise<T>,
  intervalMs: number,
  deps: DependencyList,
  { enabled = true }: { enabled?: boolean } = {}
): PolledResource<T> {
  const depsKey = JSON.stringify(deps);
  const [resource, setResource] = useState<PolledResource<T> & { key: string }>({
    key: depsKey,
    data: null,
    error: null,
    updatedAt: null,
  });
  const loaderRef = useRef(loader);
  useEffect(() => {
    loaderRef.current = loader;
  }, [loader]);

  useEffect(() => {
    if (!enabled) {
      setResource({ key: depsKey, data: null, error: null, updatedAt: null });
      return;
    }
    let disposed = false;
    let inFlight = false;
    setResource({ key: depsKey, data: null, error: null, updatedAt: null });

    const load = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        const data = await loaderRef.current();
        if (!disposed) {
          setResource({ key: depsKey, data, error: null, updatedAt: Date.now() });
        }
      } catch (error) {
        if (!disposed) {
          setResource((previous) => ({
            key: depsKey,
            data: previous.key === depsKey ? previous.data : null,
            error: String(error),
            updatedAt: previous.key === depsKey ? previous.updatedAt : null,
          }));
        }
      } finally {
        inFlight = false;
      }
    };

    void load();
    const timer = window.setInterval(() => void load(), intervalMs);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [enabled, intervalMs, depsKey]);

  if (!enabled || resource.key !== depsKey) {
    return { data: null, error: null, updatedAt: null };
  }
  return {
    data: resource.data,
    error: resource.error,
    updatedAt: resource.updatedAt,
  };
}
