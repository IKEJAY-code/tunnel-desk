export type TunnelState =
  | "idle"
  | "validating"
  | "connecting"
  | "awaitingAuthentication"
  | "connected"
  | "reconnecting"
  | "stopping"
  | "stopped"
  | "failed";

export type ThemeMode = "system" | "light" | "dark";
export type AppLanguage = "zhCn" | "en";
export type LogLevel = "debug" | "info" | "warning" | "error";

export type AuthPromptKind =
  | "password"
  | "passphrase"
  | "verificationCode"
  | "hostConfirmation"
  | "unknown";

export interface AuthRequest {
  id: string;
  tunnelId: string;
  tunnelName: string;
  kind: AuthPromptKind;
  prompt: string;
  sequence: number;
  canRemember: boolean;
}

export interface SshHost {
  alias: string;
  hostName: string;
  user: string | null;
  port: number;
  identityFiles: string[];
  proxyJump: string | null;
  proxyCommand: string | null;
  serverAliveInterval: number | null;
  serverAliveCountMax: number | null;
  sourceFiles: string[];
}

export interface TunnelConfig {
  id: string;
  name: string;
  sshHost: string;
  localAddress: string;
  localPort: number;
  remoteAddress: string;
  remotePort: number;
  autoReconnect: boolean;
  autoConnect: boolean;
  notes: string;
  createdAt: string;
  updatedAt: string;
}

export interface TunnelRuntime {
  tunnelId: string;
  state: TunnelState;
  pid: number | null;
  startedAt: string | null;
  connectedAt: string | null;
  stoppedAt: string | null;
  reconnectCount: number;
  nextRetryAt: string | null;
  lastErrorCode: string | null;
  lastErrorDetail: string | null;
  localServiceReachable: boolean | null;
}

export interface AppSettings {
  language: AppLanguage;
  theme: ThemeMode;
  closeToTray: boolean;
  silentStart: boolean;
  launchAtStartup: boolean;
  sshExecutable: string | null;
  maxLogFiles: number;
  maxLogFileMb: number;
}

export interface AppConfig {
  schemaVersion: number;
  tunnels: TunnelConfig[];
  settings: AppSettings;
}

export interface AppSnapshot {
  config: AppConfig;
  hosts: SshHost[];
  runtimes: TunnelRuntime[];
  sshConfigPath: string;
  sshConfigExists: boolean;
  sshExecutable: string | null;
}

export interface LogEntry {
  timestamp: string;
  tunnelId: string;
  level: LogLevel;
  category: string;
  message: string;
  errorCode: string | null;
}

export interface PortTestResult {
  reachable: boolean;
  address: string;
  port: number;
  latencyMs: number | null;
  detailCode: string;
}

export interface RemotePortTestResult {
  listening: boolean;
  port: number;
  tool: string | null;
  detailCode: string;
  detail: string;
}

export interface CommandError {
  code: string;
  message: string;
}

export type ViewName = "tunnels" | "hosts" | "logs" | "settings";

export function createTunnelDraft(host = ""): TunnelConfig {
  const now = new Date().toISOString();
  return {
    id: crypto.randomUUID(),
    name: "",
    sshHost: host,
    localAddress: "127.0.0.1",
    localPort: 7897,
    remoteAddress: "127.0.0.1",
    remotePort: 7922,
    autoReconnect: true,
    autoConnect: false,
    notes: "",
    createdAt: now,
    updatedAt: now,
  };
}
