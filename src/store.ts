import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { create } from "zustand";
import { api } from "./api";
import i18n from "./i18n";
import type {
  AppSettings,
  AppSnapshot,
  AuthRequest,
  CommandError,
  SshHost,
  TunnelConfig,
  TunnelRuntime,
  ViewName,
} from "./types";

export interface ToastMessage {
  id: string;
  kind: "success" | "error" | "info" | "warning";
  title: string;
  detail?: string;
}

interface StoreState {
  snapshot: AppSnapshot | null;
  view: ViewName;
  loading: boolean;
  busyIds: Set<string>;
  editor: TunnelConfig | null;
  logTunnelId: string | null;
  confirmDeleteId: string | null;
  confirmQuit: boolean;
  authRequests: AuthRequest[];
  toasts: ToastMessage[];
  initialize: () => Promise<void>;
  setView: (view: ViewName) => void;
  openEditor: (tunnel: TunnelConfig) => void;
  closeEditor: () => void;
  openLogs: (tunnelId: string) => void;
  setConfirmDelete: (tunnelId: string | null) => void;
  saveTunnel: (tunnel: TunnelConfig) => Promise<void>;
  deleteTunnel: (tunnelId: string) => Promise<void>;
  refreshHosts: () => Promise<void>;
  startTunnel: (tunnelId: string) => Promise<void>;
  stopTunnel: (tunnelId: string) => Promise<void>;
  restartTunnel: (tunnelId: string) => Promise<void>;
  startAll: () => Promise<void>;
  stopAll: () => Promise<void>;
  saveSettings: (settings: AppSettings) => Promise<void>;
  respondSshAuth: (
    requestId: string,
    response: string,
    rememberForSession: boolean,
  ) => Promise<void>;
  cancelSshAuth: (requestId: string) => Promise<void>;
  pushToast: (message: Omit<ToastMessage, "id">) => void;
  dismissToast: (id: string) => void;
  setConfirmQuit: (open: boolean) => void;
}

let listeners: UnlistenFn[] = [];
let initialization: Promise<void> | null = null;
const resolvedAuthRequestIds = new Set<string>();

function runtimeUpdate(
  snapshot: AppSnapshot,
  runtime: TunnelRuntime,
): AppSnapshot {
  const exists = snapshot.runtimes.some(
    (item) => item.tunnelId === runtime.tunnelId,
  );
  return {
    ...snapshot,
    runtimes: exists
      ? snapshot.runtimes.map((item) =>
          item.tunnelId === runtime.tunnelId ? runtime : item,
        )
      : [...snapshot.runtimes, runtime],
  };
}

function mergeAuthRequests(
  current: AuthRequest[],
  incoming: AuthRequest[],
): AuthRequest[] {
  const requests = new Map(
    current
      .filter((request) => !resolvedAuthRequestIds.has(request.id))
      .map((request) => [request.id, request]),
  );
  for (const request of incoming) {
    if (!resolvedAuthRequestIds.has(request.id)) {
      requests.set(request.id, request);
    }
  }
  return [...requests.values()].sort(
    (left, right) =>
      left.sequence - right.sequence || left.id.localeCompare(right.id),
  );
}

function messageFromError(error: unknown): string {
  let raw: string;
  let code: string | undefined;
  if (
    typeof error === "object" &&
    error !== null &&
    "message" in error &&
    typeof (error as CommandError).message === "string"
  ) {
    raw = (error as CommandError).message;
    code = (error as CommandError).code;
  } else {
    raw = String(error);
  }
  const detailCode =
    raw.match(
      /(?:validation error|configuration error|process error): ([a-z0-9_]+)/i,
    )?.[1] ?? code;
  const key = detailCode ? `errors.${detailCode}` : "";
  return key && i18n.exists(key) ? i18n.t(key) : raw;
}

export const useAppStore = create<StoreState>((set, get) => ({
  snapshot: null,
  view: "tunnels",
  loading: true,
  busyIds: new Set(),
  editor: null,
  logTunnelId: null,
  confirmDeleteId: null,
  confirmQuit: false,
  authRequests: [],
  toasts: [],

  initialize: async () => {
    if (initialization) return initialization;
    initialization = (async () => {
      try {
        const snapshot = await api.snapshot();
        listeners = await Promise.all([
          listen<TunnelRuntime>("tunnel://state", ({ payload }) => {
            set((state) => ({
              snapshot: state.snapshot
                ? runtimeUpdate(state.snapshot, payload)
                : state.snapshot,
            }));
          }),
          listen<SshHost[]>("ssh-config://changed", ({ payload }) => {
            set((state) => ({
              snapshot: state.snapshot
                ? { ...state.snapshot, hosts: payload, sshConfigExists: true }
                : state.snapshot,
            }));
          }),
          listen("app://confirm-quit", () => set({ confirmQuit: true })),
          listen<AuthRequest>("ssh-auth://requested", ({ payload }) => {
            set((state) => ({
              authRequests: mergeAuthRequests(state.authRequests, [payload]),
            }));
          }),
          listen<string>("ssh-auth://resolved", ({ payload }) => {
            resolvedAuthRequestIds.add(payload);
            set((state) => ({
              authRequests: state.authRequests.filter(
                (request) => request.id !== payload,
              ),
            }));
          }),
        ]);
        const pendingAuthRequests = await api.pendingSshAuth();
        set((state) => ({
          snapshot,
          loading: false,
          authRequests: mergeAuthRequests(
            state.authRequests,
            pendingAuthRequests,
          ),
        }));
      } catch (error) {
        set({ loading: false });
        get().pushToast({
          kind: "error",
          title: i18n.t("errors.generic"),
          detail: messageFromError(error),
        });
      }
    })();
    return initialization;
  },

  setView: (view) => set({ view }),
  openEditor: (editor) => set({ editor }),
  closeEditor: () => set({ editor: null }),
  openLogs: (logTunnelId) => set({ logTunnelId, view: "logs" }),
  setConfirmDelete: (confirmDeleteId) => set({ confirmDeleteId }),
  setConfirmQuit: (confirmQuit) => set({ confirmQuit }),

  saveTunnel: async (tunnel) => {
    const saved = await api.saveTunnel(tunnel);
    set((state) => {
      if (!state.snapshot) return { editor: null };
      const exists = state.snapshot.config.tunnels.some(
        (item) => item.id === saved.id,
      );
      return {
        editor: null,
        snapshot: {
          ...state.snapshot,
          config: {
            ...state.snapshot.config,
            tunnels: exists
              ? state.snapshot.config.tunnels.map((item) =>
                  item.id === saved.id ? saved : item,
                )
              : [...state.snapshot.config.tunnels, saved],
          },
        },
      };
    });
  },

  deleteTunnel: async (tunnelId) => {
    await api.deleteTunnel(tunnelId);
    set((state) => {
      if (!state.snapshot) return { confirmDeleteId: null };
      return {
        confirmDeleteId: null,
        snapshot: {
          ...state.snapshot,
          config: {
            ...state.snapshot.config,
            tunnels: state.snapshot.config.tunnels.filter(
              (item) => item.id !== tunnelId,
            ),
          },
          runtimes: state.snapshot.runtimes.filter(
            (item) => item.tunnelId !== tunnelId,
          ),
        },
      };
    });
  },

  refreshHosts: async () => {
    const hosts = await api.refreshHosts();
    set((state) => ({
      snapshot: state.snapshot ? { ...state.snapshot, hosts } : state.snapshot,
    }));
  },

  startTunnel: async (tunnelId) => {
    set((state) => ({
      busyIds: new Set(state.busyIds).add(tunnelId),
    }));
    try {
      const runtime = await api.startTunnel(tunnelId);
      set((state) => ({
        snapshot: state.snapshot
          ? runtimeUpdate(state.snapshot, runtime)
          : state.snapshot,
      }));
    } finally {
      set((state) => {
        const busyIds = new Set(state.busyIds);
        busyIds.delete(tunnelId);
        return { busyIds };
      });
    }
  },

  stopTunnel: async (tunnelId) => {
    set((state) => ({
      busyIds: new Set(state.busyIds).add(tunnelId),
    }));
    try {
      const runtime = await api.stopTunnel(tunnelId);
      set((state) => ({
        snapshot: state.snapshot
          ? runtimeUpdate(state.snapshot, runtime)
          : state.snapshot,
      }));
    } finally {
      set((state) => {
        const busyIds = new Set(state.busyIds);
        busyIds.delete(tunnelId);
        return { busyIds };
      });
    }
  },

  restartTunnel: async (tunnelId) => {
    set((state) => ({
      busyIds: new Set(state.busyIds).add(tunnelId),
    }));
    try {
      await api.restartTunnel(tunnelId);
    } finally {
      set((state) => {
        const busyIds = new Set(state.busyIds);
        busyIds.delete(tunnelId);
        return { busyIds };
      });
    }
  },

  startAll: async () => {
    const runtimes = await api.startAll();
    set((state) => {
      if (!state.snapshot) return {};
      return {
        snapshot: runtimes.reduce(runtimeUpdate, state.snapshot),
      };
    });
  },

  stopAll: async () => {
    await api.stopAll();
  },

  saveSettings: async (settings) => {
    const saved = await api.saveSettings(settings);
    set((state) => ({
      snapshot: state.snapshot
        ? {
            ...state.snapshot,
            config: { ...state.snapshot.config, settings: saved },
          }
        : state.snapshot,
    }));
  },

  respondSshAuth: async (requestId, response, rememberForSession) => {
    await api.respondSshAuth(requestId, response, rememberForSession);
  },

  cancelSshAuth: async (requestId) => {
    await api.cancelSshAuth(requestId);
  },

  pushToast: (message) => {
    const toast = { ...message, id: crypto.randomUUID() };
    set((state) => ({ toasts: [...state.toasts, toast] }));
    window.setTimeout(() => get().dismissToast(toast.id), 4500);
  },
  dismissToast: (id) =>
    set((state) => ({
      toasts: state.toasts.filter((toast) => toast.id !== id),
    })),
}));

export function cleanupStoreListeners(): void {
  for (const unlisten of listeners) unlisten();
  listeners = [];
  initialization = null;
  resolvedAuthRequestIds.clear();
}

export { messageFromError };
