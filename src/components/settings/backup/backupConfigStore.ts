import { useSyncExternalStore } from "react";
import i18n from "@/i18n";
import { showErrorToast } from "@/lib/toast";
import { getBackupConfig, isTauriRuntime, listenBackupStatus } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { BackupConfig } from "@/types/vanta";

/**
 * Shared backup config snapshot. One fetch + one `backup-status-changed`
 * listener serves every consumer (backup drawer, automation section), so the
 * two surfaces stay in sync without duplicate IPC traffic.
 */
let snapshot: BackupConfig | null = null;
let started = false;
let generation = 0;
let snapshotRevision = 0;
let unlisten: (() => void) | null = null;
const listeners = new Set<() => void>();

function emit() {
  for (const listener of listeners) listener();
}

function start() {
  if (started || !isTauriRuntime()) return;
  started = true;
  const currentGeneration = ++generation;
  const revisionAtStart = snapshotRevision;

  void getBackupConfig()
    .then((loaded) => {
      if (currentGeneration !== generation || !loaded) return;
      // A pushed status update or a config write may have landed while the
      // initial read was in flight; never replace that newer snapshot.
      if (snapshotRevision !== revisionAtStart) return;
      commitSnapshot(loaded);
    })
    .catch((err) => {
      if (currentGeneration !== generation) return;
      showErrorToast(
        useAppStore.getState().pushToast,
        i18n.t("settings.backup.toast.readConfigFailed"),
        err
      );
    });

  void listenBackupStatus((next) => {
    if (currentGeneration !== generation) return;
    commitSnapshot(next);
  }).then((fn) => {
    if (currentGeneration !== generation || listeners.size === 0) {
      fn();
    } else {
      unlisten = fn;
    }
  });
}

function stopIfIdle() {
  if (listeners.size > 0) return;
  started = false;
  generation += 1;
  if (unlisten) {
    unlisten();
    unlisten = null;
  }
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  start();
  return () => {
    listeners.delete(listener);
    stopIfIdle();
  };
}

export function useBackupConfigSnapshot(): BackupConfig | null {
  return useSyncExternalStore(
    subscribe,
    () => snapshot,
    () => null
  );
}

function commitSnapshot(view: BackupConfig) {
  snapshot = view;
  snapshotRevision += 1;
  emit();
}

export function setBackupConfigSnapshot(view: BackupConfig) {
  commitSnapshot(view);
}

// BackupSection and AutomationSection each call useBackupConfig, so ordering
// cannot be tracked with a per-hook ref alone. Serialize every config mutation
// through this shared queue and guard reads with a write generation, otherwise
// a slower save from one surface can overwrite a newer server view.
let writeQueue: Promise<unknown> = Promise.resolve();
let writeGeneration = 0;
let pendingWrites = 0;

/** Run a config mutation after all previously queued mutations have settled. */
export function enqueueBackupConfigWrite<T>(task: () => Promise<T>): Promise<T> {
  const run = writeQueue.then(task, task);
  writeQueue = run.then(
    () => undefined,
    () => undefined
  );
  return run;
}

export function beginBackupConfigWrite() {
  pendingWrites += 1;
  writeGeneration += 1;
}

export function endBackupConfigWrite() {
  pendingWrites -= 1;
  writeGeneration += 1;
}

/**
 * Token for a config read: a read result may only be applied when no write
 * started or finished while it was in flight and none is still pending.
 */
export function beginBackupConfigRead(): number {
  return writeGeneration;
}

export function isBackupConfigReadCurrent(token: number): boolean {
  return token === writeGeneration && pendingWrites === 0;
}
