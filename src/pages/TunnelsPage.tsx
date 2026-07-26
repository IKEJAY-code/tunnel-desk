import { Cable, Plus } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "../components/Button";
import { TunnelCard } from "../components/TunnelCard";
import { useAppStore } from "../store";
import { createTunnelDraft } from "../types";
import { idleRuntime } from "../utils";

export function TunnelsPage() {
  const { t } = useTranslation();
  const snapshot = useAppStore((state) => state.snapshot);
  const openEditor = useAppStore((state) => state.openEditor);
  if (!snapshot) return null;
  const tunnels = snapshot.config.tunnels;
  if (tunnels.length === 0) {
    return (
      <section className="empty-state">
        <div className="empty-icon">
          <Cable size={27} />
        </div>
        <h2>{t("tunnel.emptyTitle")}</h2>
        <p>{t("tunnel.emptyBody")}</p>
        <Button
          variant="primary"
          onClick={() =>
            openEditor(createTunnelDraft(snapshot.hosts[0]?.alias ?? ""))
          }
        >
          <Plus size={15} />
          {t("tunnel.createFirst")}
        </Button>
      </section>
    );
  }
  return (
    <section className="tunnel-grid">
      {tunnels.map((tunnel) => (
        <TunnelCard
          key={tunnel.id}
          tunnel={tunnel}
          runtime={
            snapshot.runtimes.find(
              (runtime) => runtime.tunnelId === tunnel.id,
            ) ?? idleRuntime(tunnel.id)
          }
        />
      ))}
    </section>
  );
}
