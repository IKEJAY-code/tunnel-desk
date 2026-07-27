import { invoke } from "@tauri-apps/api/core";
import type {
  AppSettings,
  AppSnapshot,
  AuthRequest,
  LogEntry,
  PortTestResult,
  RemotePortTestResult,
  SshHost,
  TunnelConfig,
  TunnelRuntime,
} from "./types";

export const api = {
  snapshot: () => invoke<AppSnapshot>("get_app_snapshot"),
  refreshHosts: () => invoke<SshHost[]>("refresh_ssh_hosts"),
  saveTunnel: (tunnel: TunnelConfig) =>
    invoke<TunnelConfig>("save_tunnel", { tunnel }),
  deleteTunnel: (tunnelId: string) =>
    invoke<void>("delete_tunnel", { tunnelId }),
  saveSettings: (settings: AppSettings) =>
    invoke<AppSettings>("save_settings", { settings }),
  startTunnel: (tunnelId: string) =>
    invoke<TunnelRuntime>("start_tunnel", { tunnelId }),
  stopTunnel: (tunnelId: string) =>
    invoke<TunnelRuntime>("stop_tunnel", { tunnelId }),
  restartTunnel: (tunnelId: string) =>
    invoke<TunnelRuntime>("restart_tunnel", { tunnelId }),
  startAll: () => invoke<TunnelRuntime[]>("start_all"),
  stopAll: () => invoke<void>("stop_all"),
  testLocalPort: (tunnelId: string) =>
    invoke<PortTestResult>("test_local_port", { tunnelId }),
  testTcpEndpoint: (address: string, port: number) =>
    invoke<PortTestResult>("test_tcp_endpoint", { address, port }),
  testRemotePort: (tunnelId: string) =>
    invoke<RemotePortTestResult>("test_remote_port", { tunnelId }),
  logs: (tunnelId: string, query?: string) =>
    invoke<LogEntry[]>("get_tunnel_logs", {
      tunnelId,
      query: query || null,
    }),
  clearLogs: (tunnelId: string) =>
    invoke<void>("clear_tunnel_logs", { tunnelId }),
  exportLogs: (tunnelId: string) =>
    invoke<string>("export_tunnel_logs", { tunnelId }),
  pendingSshAuth: () => invoke<AuthRequest[]>("get_pending_ssh_auth_requests"),
  respondSshAuth: (
    requestId: string,
    response: string,
    rememberForSession: boolean,
  ) =>
    invoke<void>("respond_ssh_auth", {
      requestId,
      response,
      rememberForSession,
    }),
  cancelSshAuth: (requestId: string) =>
    invoke<void>("cancel_ssh_auth", { requestId }),
  quit: (confirmed: boolean) => invoke<void>("quit_app", { confirmed }),
};
