import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import i18n from "../i18n";
import { useAppStore } from "../store";
import { LogsPage } from "./LogsPage";

const logs = vi.fn();

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => undefined),
}));

vi.mock("../api", () => ({
  api: {
    logs: (...args: unknown[]) => logs(...args),
    clearLogs: vi.fn(),
    exportLogs: vi.fn(),
  },
}));

const tunnelId = "11111111-1111-4111-8111-111111111111";

describe("LogsPage", () => {
  afterEach(() => {
    cleanup();
    logs.mockReset();
    useAppStore.setState({
      snapshot: null,
      view: "tunnels",
      logTunnelId: null,
      toasts: [],
    });
  });

  it("renders a non-empty Chinese log and can return to tunnels", async () => {
    await i18n.changeLanguage("zhCn");
    logs.mockResolvedValue([
      {
        timestamp: "2026-07-26T12:34:56Z",
        tunnelId,
        level: "info",
        category: "lifecycle",
        message: "remote_forward_confirmed",
        errorCode: null,
      },
    ]);
    useAppStore.setState({
      view: "logs",
      logTunnelId: tunnelId,
      snapshot: {
        config: {
          schemaVersion: 1,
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
          tunnels: [
            {
              id: tunnelId,
              name: "开发代理",
              sshHost: "server",
              localAddress: "127.0.0.1",
              localPort: 7897,
              remoteAddress: "127.0.0.1",
              remotePort: 7922,
              autoReconnect: true,
              autoConnect: false,
              notes: "",
              createdAt: "2026-07-26T12:00:00Z",
              updatedAt: "2026-07-26T12:00:00Z",
            },
          ],
        },
        hosts: [],
        runtimes: [],
        sshConfigPath: "C:\\Users\\IkeJay\\.ssh\\config",
        sshConfigExists: true,
        sshExecutable: "C:\\Windows\\System32\\OpenSSH\\ssh.exe",
      },
    });

    render(<LogsPage />);

    expect(await screen.findByText("remote_forward_confirmed")).toBeVisible();
    expect(screen.getAllByText("开发代理")).toHaveLength(2);
    fireEvent.click(screen.getByTitle("返回隧道"));
    await waitFor(() => expect(useAppStore.getState().view).toBe("tunnels"));
  });
});
