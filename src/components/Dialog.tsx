import type { ReactNode } from "react";
import { X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "./Button";

interface DialogProps {
  open: boolean;
  title: string;
  body?: string;
  children?: ReactNode;
  confirmLabel?: string;
  confirmVariant?: "primary" | "danger";
  busy?: boolean;
  onConfirm?: () => void;
  onClose: () => void;
}

export function Dialog({
  open,
  title,
  body,
  children,
  confirmLabel,
  confirmVariant = "primary",
  busy,
  onConfirm,
  onClose,
}: DialogProps) {
  const { t } = useTranslation();
  if (!open) return null;
  return (
    <div className="modal-backdrop" role="presentation" onMouseDown={onClose}>
      <section
        className="dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="dialog-title"
        onMouseDown={(event) => event.stopPropagation()}
      >
        <button
          className="icon-button dialog-close"
          onClick={onClose}
          aria-label={t("common.close")}
        >
          <X size={17} />
        </button>
        <h2 id="dialog-title">{title}</h2>
        {body && <p>{body}</p>}
        {children}
        {(onConfirm || confirmLabel) && (
          <footer className="dialog-actions">
            <Button onClick={onClose}>{t("common.cancel")}</Button>
            <Button
              variant={confirmVariant}
              onClick={() => onConfirm?.()}
              loading={busy ?? false}
            >
              {confirmLabel ?? t("common.confirm")}
            </Button>
          </footer>
        )}
      </section>
    </div>
  );
}
