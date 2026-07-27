import {
  AlertTriangle,
  CircleStop,
  KeyRound,
  Play,
  Plus,
  RefreshCw,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../store";
import { createTunnelDraft } from "../types";
import { Button } from "./Button";

export function Header() {
  const { t } = useTranslation();
  const snapshot = useAppStore((state) => state.snapshot);
  const startAll = useAppStore((state) => state.startAll);
  const stopAll = useAppStore((state) => state.stopAll);
  const openEditor = useAppStore((state) => state.openEditor);
  const refreshHosts = useAppStore((state) => state.refreshHosts);
  const pushToast = useAppStore((state) => state.pushToast);
  if (!snapshot) return null;

  const running = snapshot.runtimes.filter(
    (runtime) => runtime.state === "connected",
  ).length;
  const issues = snapshot.runtimes.filter(
    (runtime) => runtime.state === "failed",
  ).length;
  const awaitingAuthentication = snapshot.runtimes.filter(
    (runtime) => runtime.state === "awaitingAuthentication",
  ).length;

  const run = async (operation: () => Promise<void>, action: string) => {
    try {
      await operation();
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("toast.operationFailed", { action }),
        detail: String(error),
      });
    }
  };

  return (
    <header className="topbar">
      <div className="topbar-title">
        <h1>{t("header.title")}</h1>
        <p>{t("header.subtitle")}</p>
      </div>
      <div className="topbar-metrics">
        <div className="metric">
          <span className="metric-dot metric-dot-green" />
          <div>
            <b>{running}</b>
            <small>{t("header.running")}</small>
          </div>
        </div>
        <div className="metric">
          <AlertTriangle size={15} className={issues ? "text-warn" : ""} />
          <div>
            <b>{issues}</b>
            <small>{t("header.issues")}</small>
          </div>
        </div>
        {awaitingAuthentication > 0 && (
          <div className="metric metric-auth-waiting">
            <KeyRound size={15} />
            <div>
              <b>{awaitingAuthentication}</b>
              <small>{t("auth.waiting")}</small>
            </div>
          </div>
        )}
        <button
          className="config-health"
          onClick={() => void run(refreshHosts, t("common.refresh"))}
          title={snapshot.sshConfigPath}
        >
          <RefreshCw size={14} />
          <span>{t("header.config")}</span>
          <b>
            {snapshot.sshConfigExists
              ? t("header.configReady")
              : t("header.configMissing")}
          </b>
        </button>
      </div>
      <div className="topbar-actions">
        <Button
          size="sm"
          onClick={() => void run(startAll, t("header.connectAll"))}
        >
          <Play size={14} fill="currentColor" />
          {t("header.connectAll")}
        </Button>
        <Button
          size="sm"
          onClick={() => void run(stopAll, t("header.disconnectAll"))}
        >
          <CircleStop size={15} />
          {t("header.disconnectAll")}
        </Button>
        <Button
          variant="primary"
          size="sm"
          onClick={() =>
            openEditor(createTunnelDraft(snapshot.hosts[0]?.alias ?? ""))
          }
        >
          <Plus size={15} />
          {t("header.newTunnel")}
        </Button>
      </div>
    </header>
  );
}
