import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "./api";
import { Dialog } from "./components/Dialog";
import { Header } from "./components/Header";
import { PageErrorBoundary } from "./components/PageErrorBoundary";
import { Sidebar } from "./components/Sidebar";
import { SshAuthDialog } from "./components/SshAuthDialog";
import { Toasts } from "./components/Toasts";
import { TunnelEditor } from "./components/TunnelEditor";
import { HostsPage } from "./pages/HostsPage";
import { LogsPage } from "./pages/LogsPage";
import { SettingsPage } from "./pages/SettingsPage";
import { TunnelsPage } from "./pages/TunnelsPage";
import { messageFromError, useAppStore } from "./store";

function App() {
  const { t, i18n } = useTranslation();
  const initialize = useAppStore((state) => state.initialize);
  const snapshot = useAppStore((state) => state.snapshot);
  const loading = useAppStore((state) => state.loading);
  const view = useAppStore((state) => state.view);
  const setView = useAppStore((state) => state.setView);
  const editor = useAppStore((state) => state.editor);
  const closeEditor = useAppStore((state) => state.closeEditor);
  const confirmDeleteId = useAppStore((state) => state.confirmDeleteId);
  const setConfirmDelete = useAppStore((state) => state.setConfirmDelete);
  const deleteTunnel = useAppStore((state) => state.deleteTunnel);
  const confirmQuit = useAppStore((state) => state.confirmQuit);
  const setConfirmQuit = useAppStore((state) => state.setConfirmQuit);
  const pushToast = useAppStore((state) => state.pushToast);
  const [destructiveBusy, setDestructiveBusy] = useState(false);

  useEffect(() => {
    void initialize();
  }, [initialize]);

  useEffect(() => {
    const settings = snapshot?.config.settings;
    if (!settings) return;
    void i18n.changeLanguage(settings.language);
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const applyTheme = () => {
      const dark =
        settings.theme === "dark" ||
        (settings.theme === "system" && media.matches);
      document.documentElement.dataset.theme = dark ? "dark" : "light";
      document.documentElement.lang =
        settings.language === "zhCn" ? "zh-CN" : "en";
    };
    applyTheme();
    media.addEventListener("change", applyTheme);
    return () => media.removeEventListener("change", applyTheme);
  }, [i18n, snapshot?.config.settings]);

  const confirmDelete = async () => {
    if (!confirmDeleteId) return;
    setDestructiveBusy(true);
    try {
      await deleteTunnel(confirmDeleteId);
      pushToast({ kind: "success", title: t("tunnel.deleted") });
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("errors.generic"),
        detail: messageFromError(error),
      });
    } finally {
      setDestructiveBusy(false);
    }
  };

  const quit = async () => {
    setDestructiveBusy(true);
    try {
      await api.quit(true);
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("errors.generic"),
        detail: messageFromError(error),
      });
      setDestructiveBusy(false);
    }
  };

  if (loading || !snapshot) {
    return (
      <main className="splash">
        <div className="splash-mark">
          <span />
        </div>
        <strong>{t("app.name")}</strong>
        <p>{t("common.loading")}…</p>
      </main>
    );
  }

  return (
    <div className="app-shell">
      <Sidebar />
      <main className="main-column">
        <Header />
        <div className="page-scroll">
          <PageErrorBoundary
            resetKey={view}
            title={t("errors.pageRenderFailed")}
            detail={t("errors.pageRenderDetail")}
            backLabel={t("common.backToTunnels")}
            retryLabel={t("common.retry")}
            onBack={() => setView("tunnels")}
          >
            {view === "tunnels" && <TunnelsPage />}
            {view === "hosts" && <HostsPage />}
            {view === "logs" && <LogsPage />}
            {view === "settings" && <SettingsPage />}
          </PageErrorBoundary>
        </div>
      </main>
      {editor && <TunnelEditor tunnel={editor} onClose={closeEditor} />}
      <SshAuthDialog />
      <Dialog
        open={Boolean(confirmDeleteId)}
        title={t("tunnel.deleteTitle")}
        body={t("tunnel.deleteBody")}
        confirmLabel={t("common.delete")}
        confirmVariant="danger"
        busy={destructiveBusy}
        onClose={() => setConfirmDelete(null)}
        onConfirm={() => void confirmDelete()}
      />
      <Dialog
        open={confirmQuit}
        title={t("quit.title")}
        body={t("quit.body")}
        confirmLabel={t("quit.confirm")}
        confirmVariant="danger"
        busy={destructiveBusy}
        onClose={() => setConfirmQuit(false)}
        onConfirm={() => void quit()}
      />
      <Toasts />
    </div>
  );
}

export default App;
