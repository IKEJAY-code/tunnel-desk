import { AlertCircle, CheckCircle2, Info, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../store";

export function Toasts() {
  const { t } = useTranslation();
  const toasts = useAppStore((state) => state.toasts);
  const dismiss = useAppStore((state) => state.dismissToast);
  return (
    <div className="toast-stack" aria-live="polite">
      {toasts.map((toast) => (
        <article className={`toast toast-${toast.kind}`} key={toast.id}>
          <span className="toast-icon">
            {toast.kind === "success" ? (
              <CheckCircle2 size={17} />
            ) : toast.kind === "info" ? (
              <Info size={17} />
            ) : (
              <AlertCircle size={17} />
            )}
          </span>
          <div>
            <strong>{toast.title}</strong>
            {toast.detail && <p>{toast.detail}</p>}
          </div>
          <button
            onClick={() => dismiss(toast.id)}
            aria-label={t("common.close")}
          >
            <X size={14} />
          </button>
        </article>
      ))}
    </div>
  );
}
