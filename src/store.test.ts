import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AuthRequest, AppSnapshot } from "./types";

const mocks = vi.hoisted(() => ({
  eventHandlers: new Map<string, (event: { payload: unknown }) => void>(),
  snapshot: vi.fn<() => Promise<AppSnapshot>>(),
  pendingSshAuth: vi.fn<() => Promise<AuthRequest[]>>(),
  respondSshAuth:
    vi.fn<
      (
        requestId: string,
        response: string,
        rememberForSession: boolean,
      ) => Promise<void>
    >(),
  cancelSshAuth: vi.fn<(requestId: string) => Promise<void>>(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(
    async (event: string, handler: (event: { payload: unknown }) => void) => {
      mocks.eventHandlers.set(event, handler);
      return () => mocks.eventHandlers.delete(event);
    },
  ),
}));

vi.mock("./api", () => ({
  api: {
    snapshot: mocks.snapshot,
    pendingSshAuth: mocks.pendingSshAuth,
    respondSshAuth: mocks.respondSshAuth,
    cancelSshAuth: mocks.cancelSshAuth,
  },
}));

import { cleanupStoreListeners, useAppStore } from "./store";

const snapshot: AppSnapshot = {
  config: {
    schemaVersion: 1,
    tunnels: [],
    settings: {
      language: "zhCn",
      theme: "system",
      closeToTray: true,
      silentStart: true,
      launchAtStartup: false,
      sshExecutable: null,
      maxLogFiles: 10,
      maxLogFileMb: 5,
    },
  },
  hosts: [],
  runtimes: [],
  sshConfigPath: "C:\\Users\\demo\\.ssh\\config",
  sshConfigExists: true,
  sshExecutable: "C:\\Windows\\System32\\OpenSSH\\ssh.exe",
};

const request: AuthRequest = {
  id: "11111111-1111-4111-8111-111111111111",
  tunnelId: "22222222-2222-4222-8222-222222222222",
  tunnelName: "demo",
  kind: "password",
  prompt: "demo@example.com's password:",
  sequence: 1,
  canRemember: true,
};

function emit(event: string, payload: unknown): void {
  mocks.eventHandlers.get(event)?.({ payload });
}

describe("SSH authentication queue", () => {
  beforeEach(() => {
    mocks.eventHandlers.clear();
    mocks.snapshot.mockResolvedValue(snapshot);
    mocks.pendingSshAuth.mockResolvedValue([]);
    mocks.respondSshAuth.mockResolvedValue();
    mocks.cancelSshAuth.mockResolvedValue();
    useAppStore.setState({
      snapshot: null,
      loading: true,
      authRequests: [],
      toasts: [],
    });
  });

  afterEach(() => {
    cleanupStoreListeners();
    vi.clearAllMocks();
  });

  it("deduplicates requested events against pending-request reconciliation", async () => {
    mocks.pendingSshAuth.mockImplementation(async () => {
      emit("ssh-auth://requested", request);
      return [request];
    });

    await useAppStore.getState().initialize();

    expect(useAppStore.getState().authRequests).toEqual([request]);
  });

  it("removes a request after ssh-auth://resolved", async () => {
    mocks.pendingSshAuth.mockResolvedValue([request]);
    await useAppStore.getState().initialize();

    emit("ssh-auth://resolved", request.id);

    expect(useAppStore.getState().authRequests).toEqual([]);
  });

  it("never stores a submitted secret in Zustand state", async () => {
    mocks.pendingSshAuth.mockResolvedValue([request]);
    await useAppStore.getState().initialize();

    await useAppStore
      .getState()
      .respondSshAuth(request.id, "never-store-this", true);

    expect(mocks.respondSshAuth).toHaveBeenCalledWith(
      request.id,
      "never-store-this",
      true,
    );
    expect(JSON.stringify(useAppStore.getState())).not.toContain(
      "never-store-this",
    );
  });
});
