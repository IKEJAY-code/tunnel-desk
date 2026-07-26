import { useEffect, useState } from "react";
import {
  Activity,
  CircleStop,
  Copy,
  Ellipsis,
  FileClock,
  Pencil,
  Play,
  RefreshCcw,
  Server,
  ShieldCheck,
  Stethoscope,
  Trash2,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import { messageFromError, useAppStore } from "../store";
import type { TunnelConfig, TunnelRuntime } from "../types";
import {
  cx,
  errorTranslationKey,
  formatDuration,
  formatRetryCountdown,
  isActiveState,
} from "../utils";
import { Button } from "./Button";

interface TunnelCardProps {
  tunnel: TunnelConfig;
  runtime: TunnelRuntime;
}

export function TunnelCard({ tunnel, runtime }: TunnelCardProps) {
  const { t } = useTranslation();
  const [now, setNow] = useState(Date.now());
  const [menuOpen, setMenuOpen] = useState(false);
  const [testing, setTesting] = useState<"local" | "remote" | null>(null);
  const busy = useAppStore((state) => state.busyIds.has(tunnel.id));
  const start = useAppStore((state) => state.startTunnel);
  const stop = useAppStore((state) => state.stopTunnel);
  const restart = useAppStore((state) => state.restartTunnel);
  const openEditor = useAppStore((state) => state.openEditor);
  const openLogs = useAppStore((state) => state.openLogs);
  const setConfirmDelete = useAppStore((state) => state.setConfirmDelete);
  const snapshot = useAppStore((state) => state.snapshot);
  const saveTunnel = useAppStore((state) => state.saveTunnel);
  const pushToast = useAppStore((state) => state.pushToast);

  useEffect(() => {
    if (!["connected", "reconnecting"].includes(runtime.state)) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [runtime.state]);

  const invoke = async (operation: () => Promise<void>, success: string) => {
    try {
      await operation();
      pushToast({ kind: "info", title: success });
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("errors.generic"),
        detail: messageFromError(error),
      });
    }
  };

  const duplicate = async () => {
    const names = new Set(
      snapshot?.config.tunnels.map((item) => item.name.toLowerCase()),
    );
    const suffix = t("tunnel.duplicatedSuffix");
    let name = `${tunnel.name}${suffix}`;
    let index = 2;
    while (names.has(name.toLowerCase())) {
      name = `${tunnel.name}${suffix} ${index++}`;
    }
    await invoke(
      () =>
        saveTunnel({
          ...tunnel,
          id: crypto.randomUUID(),
          name,
          autoConnect: false,
          createdAt: new Date().toISOString(),
          updatedAt: new Date().toISOString(),
        }),
      t("tunnel.saved"),
    );
    setMenuOpen(false);
  };

  const testLocal = async () => {
    setTesting("local");
    try {
      const result = await api.testLocalPort(tunnel.id);
      pushToast({
        kind: result.reachable ? "success" : "warning",
        title: result.reachable
          ? t("tunnel.localReachable")
          : t("tunnel.localUnreachable"),
        detail: `${result.address}:${result.port}`,
      });
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("tunnel.testLocal"),
        detail: messageFromError(error),
      });
    } finally {
      setTesting(null);
      setMenuOpen(false);
    }
  };

  const testRemote = async () => {
    setTesting("remote");
    try {
      const result = await api.testRemotePort(tunnel.id);
      pushToast({
        kind: result.listening ? "success" : "warning",
        title: result.listening
          ? t("tunnel.remoteListening")
          : t("tunnel.remoteNotListening"),
        detail: result.tool
          ? `${result.tool} · ${tunnel.remoteAddress}:${result.port}`
          : t(`errors.${result.detailCode}`, {
              defaultValue: result.detailCode,
            }),
      });
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("tunnel.testRemote"),
        detail: messageFromError(error),
      });
    } finally {
      setTesting(null);
      setMenuOpen(false);
    }
  };

  const connected = runtime.state === "connected";
  const active = isActiveState(runtime.state);
  const actionDisabled = busy || runtime.state === "stopping";

  return (
    <article className={cx("tunnel-card", `state-${runtime.state}`)}>
      <div className="card-accent" />
      <header className="tunnel-card-head">
        <div className="tunnel-identity">
          <span className={cx("status-orb", `status-${runtime.state}`)}>
            <i />
          </span>
          <div>
            <h3>{tunnel.name}</h3>
            <p>
              <Server size={13} />
              {tunnel.sshHost}
            </p>
          </div>
        </div>
        <div className="card-head-right">
          <span className={cx("status-label", `label-${runtime.state}`)}>
            {t(`status.${runtime.state}`)}
          </span>
          <div className="more-wrap">
            <button
              className="icon-button"
              aria-label={t("common.more")}
              onClick={() => setMenuOpen((open) => !open)}
            >
              <Ellipsis size={18} />
            </button>
            {menuOpen && (
              <div className="context-menu">
                <button
                  onClick={() => {
                    openEditor(tunnel);
                    setMenuOpen(false);
                  }}
                >
                  <Pencil size={14} /> {t("common.edit")}
                </button>
                <button onClick={() => void duplicate()}>
                  <Copy size={14} /> {t("common.duplicate")}
                </button>
                <button onClick={() => openLogs(tunnel.id)}>
                  <FileClock size={14} /> {t("tunnel.showLogs")}
                </button>
                <span />
                <button
                  onClick={() => void testLocal()}
                  disabled={testing !== null}
                >
                  <Stethoscope size={14} /> {t("tunnel.testLocal")}
                </button>
                <button
                  onClick={() => void testRemote()}
                  disabled={!connected || testing !== null}
                >
                  <ShieldCheck size={14} /> {t("tunnel.testRemote")}
                </button>
                <span />
                <button
                  className="menu-danger"
                  onClick={() => {
                    setConfirmDelete(tunnel.id);
                    setMenuOpen(false);
                  }}
                  disabled={active}
                >
                  <Trash2 size={14} /> {t("common.delete")}
                </button>
              </div>
            )}
          </div>
        </div>
      </header>

      <div className="forward-map">
        <div className="endpoint">
          <small>{t("tunnel.local")}</small>
          <strong>
            {tunnel.localAddress}
            <b>:{tunnel.localPort}</b>
          </strong>
        </div>
        <div className="forward-line">
          <span />
          <Activity size={14} />
          <em>{t("tunnel.direction")}</em>
          <span />
        </div>
        <div className="endpoint endpoint-remote">
          <small>{t("tunnel.server")}</small>
          <strong>
            {tunnel.remoteAddress}
            <b>:{tunnel.remotePort}</b>
          </strong>
        </div>
      </div>

      <div className="runtime-strip">
        <div>
          <small>{t("tunnel.uptime")}</small>
          <strong>
            {connected
              ? formatDuration(runtime.connectedAt, now, t)
              : t("common.none")}
          </strong>
        </div>
        <div>
          <small>{t("tunnel.reconnects")}</small>
          <strong>{runtime.reconnectCount}</strong>
        </div>
        <div>
          <small>{t("tunnel.pid")}</small>
          <strong>{runtime.pid ?? "—"}</strong>
        </div>
      </div>

      {runtime.lastErrorCode && (
        <div
          className="last-error"
          title={runtime.lastErrorDetail ?? undefined}
        >
          <span />
          <div>
            <small>{t("tunnel.lastError")}</small>
            <strong>{t(errorTranslationKey(runtime.lastErrorCode))}</strong>
          </div>
        </div>
      )}

      {runtime.state === "reconnecting" &&
        runtime.lastErrorCode === "remote_port_in_use" && (
          <div className="remote-port-recovery">
            <RefreshCcw size={14} />
            <span>
              {t("tunnel.remotePortRecovery", {
                remaining: formatRetryCountdown(runtime.nextRetryAt, now, t),
              })}
            </span>
          </div>
        )}

      <footer className="tunnel-card-actions">
        {connected || active ? (
          <>
            <Button
              className="card-main-action disconnect-action"
              disabled={actionDisabled}
              loading={busy}
              onClick={() =>
                void invoke(() => stop(tunnel.id), t("toast.stoppedRequested"))
              }
            >
              <CircleStop size={16} />
              {t("tunnel.disconnect")}
            </Button>
            <Button
              size="icon"
              title={t("tunnel.reconnect")}
              disabled={
                (runtime.state !== "connected" &&
                  runtime.state !== "reconnecting") ||
                busy
              }
              onClick={() =>
                void invoke(
                  () => restart(tunnel.id),
                  t("toast.connectedRequested"),
                )
              }
            >
              <RefreshCcw size={15} />
            </Button>
          </>
        ) : (
          <Button
            variant="primary"
            className="card-main-action connect-action"
            loading={busy}
            onClick={() =>
              void invoke(() => start(tunnel.id), t("toast.connectedRequested"))
            }
          >
            <Play size={15} fill="currentColor" />
            {t("tunnel.connect")}
          </Button>
        )}
      </footer>
    </article>
  );
}
