import { useMemo, useState } from "react";
import {
  AlertTriangle,
  ArrowDown,
  CheckCircle2,
  FlaskConical,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import { messageFromError, useAppStore } from "../store";
import type { TunnelConfig } from "../types";
import { isPublicListenAddress } from "../utils";
import { Button } from "./Button";
import { Toggle } from "./Toggle";

interface TunnelEditorProps {
  tunnel: TunnelConfig;
  onClose: () => void;
}

type WarningKind = "public" | "local" | null;

export function TunnelEditor({ tunnel, onClose }: TunnelEditorProps) {
  const { t } = useTranslation();
  const snapshot = useAppStore((state) => state.snapshot);
  const saveTunnel = useAppStore((state) => state.saveTunnel);
  const pushToast = useAppStore((state) => state.pushToast);
  const [draft, setDraft] = useState(tunnel);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [warning, setWarning] = useState<WarningKind>(null);
  const [acceptedPublicRisk, setAcceptedPublicRisk] = useState(false);
  const [acceptedLocalWarning, setAcceptedLocalWarning] = useState(false);
  const [testMessage, setTestMessage] = useState<{
    ok: boolean;
    text: string;
  } | null>(null);

  const isNew = !snapshot?.config.tunnels.some((item) => item.id === draft.id);
  const validationError = useMemo(() => {
    if (
      !draft.name.trim() ||
      !draft.sshHost ||
      !draft.localAddress.trim() ||
      !draft.remoteAddress.trim()
    ) {
      return t("form.required");
    }
    if (
      !Number.isInteger(draft.localPort) ||
      !Number.isInteger(draft.remotePort) ||
      draft.localPort < 1 ||
      draft.localPort > 65535 ||
      draft.remotePort < 1 ||
      draft.remotePort > 65535
    ) {
      return t("form.invalidPort");
    }
    const others =
      snapshot?.config.tunnels.filter((item) => item.id !== draft.id) ?? [];
    if (
      others.some(
        (item) =>
          item.name.trim().toLowerCase() === draft.name.trim().toLowerCase(),
      )
    ) {
      return t("form.duplicateName");
    }
    if (
      others.some(
        (item) =>
          item.sshHost === draft.sshHost &&
          item.remoteAddress === draft.remoteAddress &&
          item.remotePort === draft.remotePort,
      )
    ) {
      return t("form.duplicateEndpoint");
    }
    return null;
  }, [draft, snapshot?.config.tunnels, t]);

  const update = <K extends keyof TunnelConfig>(
    key: K,
    value: TunnelConfig[K],
  ) => {
    setDraft((current) => ({ ...current, [key]: value }));
    if (key === "remoteAddress") setAcceptedPublicRisk(false);
    if (key === "localAddress" || key === "localPort")
      setAcceptedLocalWarning(false);
    setWarning(null);
  };

  const testLocal = async () => {
    if (!draft.localAddress || !draft.localPort) return;
    setTesting(true);
    setTestMessage(null);
    try {
      const result = await api.testTcpEndpoint(
        draft.localAddress,
        draft.localPort,
      );
      setTestMessage({
        ok: result.reachable,
        text: result.reachable
          ? t("form.testPassed", { latency: result.latencyMs ?? 0 })
          : t("form.testFailed"),
      });
    } catch (error) {
      setTestMessage({ ok: false, text: messageFromError(error) });
    } finally {
      setTesting(false);
    }
  };

  const submit = async () => {
    if (validationError) return;
    if (isPublicListenAddress(draft.remoteAddress) && !acceptedPublicRisk) {
      setWarning("public");
      return;
    }
    if (!acceptedLocalWarning) {
      setSaving(true);
      try {
        const local = await api.testTcpEndpoint(
          draft.localAddress,
          draft.localPort,
        );
        if (!local.reachable) {
          setWarning("local");
          return;
        }
      } catch {
        setWarning("local");
        return;
      } finally {
        setSaving(false);
      }
    }
    setSaving(true);
    try {
      await saveTunnel(draft);
      pushToast({ kind: "success", title: t("tunnel.saved") });
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("errors.generic"),
        detail: messageFromError(error),
      });
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="drawer-backdrop" onMouseDown={onClose}>
      <aside
        className="editor-drawer"
        role="dialog"
        aria-modal="true"
        aria-label={t(isNew ? "tunnel.newTitle" : "tunnel.editTitle")}
        onMouseDown={(event) => event.stopPropagation()}
      >
        <header className="drawer-head">
          <div>
            <span className="eyebrow">
              {isNew ? t("tunnel.newTitle") : t("tunnel.editTitle")}
            </span>
            <h2>{draft.name || t("tunnel.newTitle")}</h2>
          </div>
          <button
            className="icon-button"
            onClick={onClose}
            aria-label={t("common.close")}
          >
            <X size={18} />
          </button>
        </header>

        <div className="drawer-body">
          <fieldset>
            <legend>{t("form.identity")}</legend>
            <label className="field field-full">
              <span>{t("form.name")}</span>
              <input
                value={draft.name}
                onChange={(event) => update("name", event.target.value)}
                placeholder={t("form.namePlaceholder")}
                autoFocus
              />
            </label>
            <label className="field field-full">
              <span>{t("form.host")}</span>
              <select
                value={draft.sshHost}
                onChange={(event) => update("sshHost", event.target.value)}
              >
                <option value="">{t("form.selectHost")}</option>
                {snapshot?.hosts.map((host) => (
                  <option value={host.alias} key={host.alias}>
                    {host.alias} · {host.user ? `${host.user}@` : ""}
                    {host.hostName}:{host.port}
                  </option>
                ))}
              </select>
            </label>
          </fieldset>

          <fieldset>
            <legend>{t("form.endpoints")}</legend>
            <div className="endpoint-form-row">
              <div className="endpoint-form-block">
                <small>{t("tunnel.local")}</small>
                <label className="field">
                  <span>{t("form.localAddress")}</span>
                  <input
                    value={draft.localAddress}
                    onChange={(event) =>
                      update("localAddress", event.target.value)
                    }
                  />
                </label>
                <label className="field port-field">
                  <span>{t("form.localPort")}</span>
                  <input
                    type="number"
                    min={1}
                    max={65535}
                    value={draft.localPort}
                    onChange={(event) =>
                      update("localPort", Number(event.target.value))
                    }
                  />
                </label>
              </div>
              <div className="form-arrow">
                <ArrowDown size={17} />
              </div>
              <div className="endpoint-form-block">
                <small>{t("tunnel.server")}</small>
                <label className="field">
                  <span>{t("form.remoteAddress")}</span>
                  <input
                    value={draft.remoteAddress}
                    onChange={(event) =>
                      update("remoteAddress", event.target.value)
                    }
                  />
                </label>
                <label className="field port-field">
                  <span>{t("form.remotePort")}</span>
                  <input
                    type="number"
                    min={1}
                    max={65535}
                    value={draft.remotePort}
                    onChange={(event) =>
                      update("remotePort", Number(event.target.value))
                    }
                  />
                </label>
              </div>
            </div>
            <div className="test-inline">
              <Button
                size="sm"
                onClick={() => void testLocal()}
                loading={testing}
                disabled={Boolean(validationError && !draft.localAddress)}
              >
                <FlaskConical size={14} />
                {testing ? t("form.testing") : t("form.testConfig")}
              </Button>
              {testMessage && (
                <span className={testMessage.ok ? "test-ok" : "test-fail"}>
                  {testMessage.ok && <CheckCircle2 size={14} />}
                  {testMessage.text}
                </span>
              )}
            </div>
          </fieldset>

          <fieldset>
            <legend>{t("form.behavior")}</legend>
            <div className="switch-row">
              <div>
                <strong>{t("form.autoReconnect")}</strong>
                <p>{t("form.autoReconnectHint")}</p>
              </div>
              <Toggle
                label={t("form.autoReconnect")}
                checked={draft.autoReconnect}
                onChange={(value) => update("autoReconnect", value)}
              />
            </div>
            <div className="switch-row">
              <div>
                <strong>{t("form.autoConnect")}</strong>
                <p>{t("form.autoConnectHint")}</p>
              </div>
              <Toggle
                label={t("form.autoConnect")}
                checked={draft.autoConnect}
                onChange={(value) => update("autoConnect", value)}
              />
            </div>
            <label className="field field-full notes-field">
              <span>{t("form.notes")}</span>
              <textarea
                value={draft.notes}
                onChange={(event) => update("notes", event.target.value)}
                placeholder={t("form.notesPlaceholder")}
                rows={3}
              />
            </label>
          </fieldset>

          {warning && (
            <div className={`form-warning warning-${warning}`}>
              <AlertTriangle size={18} />
              <div>
                <strong>
                  {t(
                    warning === "public"
                      ? "form.riskTitle"
                      : "form.localWarningTitle",
                  )}
                </strong>
                <p>
                  {warning === "public"
                    ? t("form.riskBody")
                    : t("form.localWarningBody", {
                        address: draft.localAddress,
                        port: draft.localPort,
                      })}
                </p>
                <button
                  onClick={() => {
                    if (warning === "public") setAcceptedPublicRisk(true);
                    else setAcceptedLocalWarning(true);
                    setWarning(null);
                  }}
                >
                  {t(
                    warning === "public"
                      ? "form.riskContinue"
                      : "form.saveAnyway",
                  )}
                </button>
              </div>
            </div>
          )}
        </div>

        <footer className="drawer-actions">
          <div className="validation-message">{validationError}</div>
          <Button onClick={onClose}>{t("common.cancel")}</Button>
          <Button
            variant="primary"
            onClick={() => void submit()}
            disabled={Boolean(validationError)}
            loading={saving}
          >
            {t("common.save")}
          </Button>
        </footer>
      </aside>
    </div>
  );
}
