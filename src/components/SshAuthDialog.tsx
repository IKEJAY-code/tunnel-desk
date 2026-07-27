import { useEffect, useState } from "react";
import { KeyRound, ShieldCheck, ShieldX } from "lucide-react";
import { useTranslation } from "react-i18next";
import { messageFromError, useAppStore } from "../store";
import type { AuthPromptKind } from "../types";
import { Button } from "./Button";
import { Dialog } from "./Dialog";

const inputLabels: Record<AuthPromptKind, string> = {
  password: "auth.password",
  passphrase: "auth.passphrase",
  verificationCode: "auth.verificationCode",
  hostConfirmation: "auth.unknown",
  unknown: "auth.unknown",
};

export function SshAuthDialog() {
  const { t } = useTranslation();
  const request = useAppStore((state) => state.authRequests[0] ?? null);
  const pendingCount = useAppStore((state) => state.authRequests.length);
  const respondSshAuth = useAppStore((state) => state.respondSshAuth);
  const cancelSshAuth = useAppStore((state) => state.cancelSshAuth);
  const pushToast = useAppStore((state) => state.pushToast);
  const [response, setResponse] = useState("");
  const [remember, setRemember] = useState(true);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setResponse("");
    setRemember(true);
    setBusy(false);
  }, [request?.id]);

  const cancel = async () => {
    if (!request || busy) return;
    setResponse("");
    setBusy(true);
    try {
      await cancelSshAuth(request.id);
    } catch (error) {
      setBusy(false);
      pushToast({
        kind: "error",
        title: t("errors.generic"),
        detail: messageFromError(error),
      });
    }
  };

  useEffect(() => {
    if (!request) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        void cancel();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  });

  const submit = async (value: string, rememberForSession: boolean) => {
    if (!request || busy) return;
    setResponse("");
    setBusy(true);
    try {
      await respondSshAuth(request.id, value, rememberForSession);
    } catch (error) {
      setBusy(false);
      pushToast({
        kind: "error",
        title: t("errors.generic"),
        detail: messageFromError(error),
      });
    }
  };

  const isConfirmation = request?.kind === "hostConfirmation";
  const isSecret =
    request?.kind === "password" || request?.kind === "passphrase";

  return (
    <Dialog
      open={Boolean(request)}
      title={t("auth.title")}
      onClose={() => void cancel()}
    >
      {request && (
        <div className="ssh-auth">
          <div className="ssh-auth-tunnel">
            <KeyRound size={15} />
            <div>
              <strong>{request.tunnelName}</strong>
              <small>{t("auth.waiting")}</small>
            </div>
            {pendingCount > 1 && (
              <span>{t("auth.pendingCount", { count: pendingCount - 1 })}</span>
            )}
          </div>

          <pre className="ssh-auth-prompt">{request.prompt}</pre>

          {isConfirmation ? (
            <div className="ssh-auth-confirm-actions">
              <Button
                variant="danger"
                disabled={busy}
                onClick={() => void submit("false", false)}
              >
                <ShieldX size={15} />
                {t("auth.rejectHost")}
              </Button>
              <Button
                variant="primary"
                loading={busy}
                onClick={() => void submit("true", false)}
              >
                <ShieldCheck size={15} />
                {t("auth.acceptHost")}
              </Button>
            </div>
          ) : (
            <form
              className="ssh-auth-form"
              onSubmit={(event) => {
                event.preventDefault();
                if (response.length > 0) {
                  void submit(response, request.canRemember && remember);
                }
              }}
            >
              <label className="field">
                <span>{t(inputLabels[request.kind])}</span>
                <input
                  autoFocus
                  autoComplete="off"
                  spellCheck={false}
                  type={isSecret ? "password" : "text"}
                  value={response}
                  onChange={(event) => setResponse(event.target.value)}
                  disabled={busy}
                />
              </label>

              {request.canRemember && (
                <label className="ssh-auth-remember">
                  <input
                    type="checkbox"
                    checked={remember}
                    onChange={(event) => setRemember(event.target.checked)}
                    disabled={busy}
                  />
                  <span>
                    <strong>{t("auth.rememberForSession")}</strong>
                    <small>{t("auth.memoryOnlyHint")}</small>
                  </span>
                </label>
              )}

              <footer className="dialog-actions">
                <Button
                  type="button"
                  disabled={busy}
                  onClick={() => void cancel()}
                >
                  {t("common.cancel")}
                </Button>
                <Button
                  type="submit"
                  variant="primary"
                  loading={busy}
                  disabled={response.length === 0}
                >
                  {t("auth.submit")}
                </Button>
              </footer>
            </form>
          )}
        </div>
      )}
    </Dialog>
  );
}
