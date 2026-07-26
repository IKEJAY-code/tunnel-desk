import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Activity,
  ArrowLeft,
  Clipboard,
  Download,
  Radio,
  Search,
  Trash2,
} from "lucide-react";
import { listen } from "@tauri-apps/api/event";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { createLogDateFormatter } from "../logFormatting";
import { messageFromError, useAppStore } from "../store";
import type { LogEntry } from "../types";
import { cx } from "../utils";

export function LogsPage() {
  const { t, i18n } = useTranslation();
  const snapshot = useAppStore((state) => state.snapshot);
  const initialTunnelId = useAppStore((state) => state.logTunnelId);
  const pushToast = useAppStore((state) => state.pushToast);
  const setView = useAppStore((state) => state.setView);
  const [selected, setSelected] = useState(initialTunnelId ?? "all");
  const [query, setQuery] = useState("");
  const [entries, setEntries] = useState<LogEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);

  const load = useCallback(async () => {
    if (!snapshot) return;
    setLoading(true);
    try {
      const ids =
        selected === "all"
          ? snapshot.config.tunnels.map((item) => item.id)
          : [selected];
      const batches = await Promise.all(
        ids.map((id) => api.logs(id, query || undefined)),
      );
      setEntries(
        batches
          .flat()
          .sort(
            (a, b) =>
              new Date(b.timestamp).getTime() - new Date(a.timestamp).getTime(),
          ),
      );
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("errors.generic"),
        detail: messageFromError(error),
      });
    } finally {
      setLoading(false);
    }
  }, [pushToast, query, selected, snapshot, t]);

  useEffect(() => {
    const timer = window.setTimeout(() => void load(), 180);
    return () => window.clearTimeout(timer);
  }, [load]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void listen<LogEntry>("tunnel://log", ({ payload }) => {
      if (disposed) return;
      const matchesTunnel = selected === "all" || payload.tunnelId === selected;
      const needle = query.trim().toLowerCase();
      const matchesQuery =
        !needle ||
        payload.message.toLowerCase().includes(needle) ||
        payload.category.toLowerCase().includes(needle) ||
        payload.errorCode?.toLowerCase().includes(needle);
      if (matchesTunnel && matchesQuery) {
        setEntries((current) => [payload, ...current].slice(0, 2000));
      }
    }).then((cleanup) => {
      unlisten = cleanup;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [query, selected]);

  const visibleText = useMemo(
    () =>
      entries
        .map(
          (entry) =>
            `${entry.timestamp} [${entry.level}] [${entry.category}] ${entry.message}`,
        )
        .join("\n"),
    [entries],
  );
  const dateFormatter = useMemo(
    () => createLogDateFormatter(i18n.language),
    [i18n.language],
  );

  const clear = async () => {
    if (selected === "all") return;
    try {
      await api.clearLogs(selected);
      setEntries([]);
      setConfirmClear(false);
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("errors.generic"),
        detail: messageFromError(error),
      });
    }
  };

  const exportLogs = async () => {
    if (selected === "all") return;
    try {
      const path = await api.exportLogs(selected);
      pushToast({
        kind: "success",
        title: t("logs.exported", { path }),
      });
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("errors.generic"),
        detail: messageFromError(error),
      });
    }
  };

  const copy = async () => {
    await navigator.clipboard.writeText(visibleText);
    pushToast({ kind: "success", title: t("common.copied") });
  };

  return (
    <section className="content-page logs-page">
      <header className="page-heading">
        <div className="page-heading-title">
          <Button
            className="page-back-button"
            size="icon"
            variant="ghost"
            title={t("logs.backToTunnels")}
            aria-label={t("logs.backToTunnels")}
            onClick={() => setView("tunnels")}
          >
            <ArrowLeft size={16} />
          </Button>
          <div>
            <h2>{t("logs.title")}</h2>
            <p>{t("logs.subtitle")}</p>
          </div>
        </div>
        <span className="live-chip">
          <Radio size={12} />
          {t("logs.live")}
        </span>
      </header>
      <div className="log-toolbar">
        <label className="compact-select">
          <span>{t("logs.selectTunnel")}</span>
          <select
            value={selected}
            onChange={(event) => setSelected(event.target.value)}
          >
            <option value="all">{t("logs.allTunnels")}</option>
            {snapshot?.config.tunnels.map((tunnel) => (
              <option value={tunnel.id} key={tunnel.id}>
                {tunnel.name}
              </option>
            ))}
          </select>
        </label>
        <label className="search-box">
          <Search size={15} />
          <input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t("logs.searchPlaceholder")}
          />
        </label>
        <Button
          size="sm"
          onClick={() => void copy()}
          disabled={entries.length === 0}
        >
          <Clipboard size={14} />
          {t("logs.copyAll")}
        </Button>
        <Button
          size="sm"
          onClick={() => void exportLogs()}
          disabled={selected === "all"}
        >
          <Download size={14} />
          {t("common.export")}
        </Button>
        <Button
          size="sm"
          variant="ghost"
          onClick={() => setConfirmClear(true)}
          disabled={selected === "all"}
        >
          <Trash2 size={14} />
          {t("common.clear")}
        </Button>
      </div>

      <div className={cx("log-console", loading && "is-loading")}>
        {entries.length === 0 ? (
          <div className="log-empty">
            <Activity size={24} />
            <span>{loading ? `${t("common.loading")}…` : t("logs.empty")}</span>
          </div>
        ) : (
          entries.map((entry, index) => {
            const tunnel = snapshot?.config.tunnels.find(
              (item) => item.id === entry.tunnelId,
            );
            return (
              <div className="log-row" key={`${entry.timestamp}-${index}`}>
                <time>{dateFormatter.format(new Date(entry.timestamp))}</time>
                <span className={`level level-${entry.level}`}>
                  {t(`logs.levels.${entry.level}`)}
                </span>
                <span className="log-tunnel">{tunnel?.name ?? "—"}</span>
                <span className="log-category">
                  {t(`logs.categories.${entry.category}`, {
                    defaultValue: entry.category,
                  })}
                </span>
                <code>{entry.message}</code>
              </div>
            );
          })
        )}
      </div>
      <Dialog
        open={confirmClear}
        title={t("logs.clearTitle")}
        body={t("logs.clearBody")}
        confirmLabel={t("common.clear")}
        confirmVariant="danger"
        onClose={() => setConfirmClear(false)}
        onConfirm={() => void clear()}
      />
    </section>
  );
}
