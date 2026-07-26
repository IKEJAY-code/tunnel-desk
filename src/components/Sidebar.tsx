import { Activity, Cable, ChevronLeft, Server, Settings } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "../store";
import type { ViewName } from "../types";
import { cx } from "../utils";

const navigation: Array<{
  id: ViewName;
  icon: typeof Cable;
  label: string;
}> = [
  { id: "tunnels", icon: Cable, label: "nav.tunnels" },
  { id: "hosts", icon: Server, label: "nav.hosts" },
  { id: "logs", icon: Activity, label: "nav.logs" },
  { id: "settings", icon: Settings, label: "nav.settings" },
];

export function Sidebar() {
  const { t } = useTranslation();
  const view = useAppStore((state) => state.view);
  const setView = useAppStore((state) => state.setView);
  return (
    <aside className="sidebar">
      <div className="brand">
        <div className="brand-mark" aria-hidden>
          <span />
          <ChevronLeft size={15} />
        </div>
        <div>
          <strong>{t("app.name")}</strong>
          <span>{t("app.tagline")}</span>
        </div>
      </div>
      <nav className="nav-list">
        {navigation.map((item) => {
          const Icon = item.icon;
          return (
            <button
              key={item.id}
              className={cx("nav-item", view === item.id && "nav-item-active")}
              onClick={() => setView(item.id)}
            >
              <Icon size={17} strokeWidth={1.8} />
              <span>{t(item.label)}</span>
              {view === item.id && <i />}
            </button>
          );
        })}
      </nav>
      <div className="sidebar-foot">
        <div className="privacy-dot" />
        <span>{t("settings.securityNote")}</span>
      </div>
    </aside>
  );
}
