type Listener = () => void;

const openIds: string[] = [];
const listeners = new Set<Listener>();
let version = 0;

function syncRootInert() {
  const root = document.getElementById("root");
  if (!root) return;
  if (openIds.length > 0) root.setAttribute("inert", "");
  else root.removeAttribute("inert");
}

function notify() {
  version += 1;
  syncRootInert();
  for (const listener of listeners) listener();
}

export function subscribeModalStack(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function modalStackVersion(): number {
  return version;
}

export function pushModal(id: string): void {
  const existing = openIds.indexOf(id);
  if (existing >= 0) openIds.splice(existing, 1);
  openIds.push(id);
  notify();
}

export function removeModal(id: string): void {
  const index = openIds.indexOf(id);
  if (index < 0) return;
  openIds.splice(index, 1);
  notify();
}

export function isTopModal(id: string): boolean {
  return openIds[openIds.length - 1] === id;
}

export function modalZIndex(id: string): number {
  const index = openIds.indexOf(id);
  return 50 + Math.max(0, index) * 2;
}
