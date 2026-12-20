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
let unlisten: (() => void) | null = null;
const listeners = new Set<() => void>();

function emit() {
  for (const listener of listeners) listener();
}

function start() {
  if (started || !isTauriRuntime()) return;
  started = true;
  const currentGeneration = ++generation;

  void getBackupConfig()
    .then((loaded) => {
      if (currentGeneration !== generation || !loaded) return;
      snapshot = loaded;
      emit();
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
    snapshot = next;
    emit();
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

export function setBackupConfigSnapshot(view: BackupConfig) {
  snapshot = view;
  emit();
}
