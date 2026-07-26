import {
  FileWarning,
  GitBranch,
  KeyRound,
  RefreshCw,
  Server,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "../components/Button";
import { messageFromError, useAppStore } from "../store";

export function HostsPage() {
  const { t } = useTranslation();
  const snapshot = useAppStore((state) => state.snapshot);
  const refreshHosts = useAppStore((state) => state.refreshHosts);
  const pushToast = useAppStore((state) => state.pushToast);
  if (!snapshot) return null;

  const refresh = async () => {
    try {
      await refreshHosts();
      pushToast({ kind: "success", title: t("hosts.refreshed") });
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("errors.generic"),
        detail: messageFromError(error),
      });
    }
  };

  return (
    <section className="content-page">
      <header className="page-heading">
        <div>
          <h2>{t("hosts.title")}</h2>
          <p>{t("hosts.subtitle", { path: snapshot.sshConfigPath })}</p>
        </div>
        <div className="page-heading-actions">
          <span className="count-chip">
            {t("hosts.count", { count: snapshot.hosts.length })}
          </span>
          <Button size="sm" onClick={() => void refresh()}>
            <RefreshCw size={14} />
            {t("common.refresh")}
          </Button>
        </div>
      </header>

      {!snapshot.sshConfigExists ? (
        <div className="inline-empty">
          <FileWarning size={22} />
          <div>
            <strong>{t("hosts.configMissing")}</strong>
            <p>{snapshot.sshConfigPath}</p>
          </div>
        </div>
      ) : snapshot.hosts.length === 0 ? (
        <div className="empty-state compact-empty">
          <div className="empty-icon">
            <Server size={25} />
          </div>
          <h2>{t("hosts.emptyTitle")}</h2>
          <p>{t("hosts.emptyBody")}</p>
        </div>
      ) : (
        <div className="host-table-wrap">
          <table className="host-table">
            <thead>
              <tr>
                <th>{t("hosts.alias")}</th>
                <th>{t("hosts.destination")}</th>
                <th>{t("hosts.auth")}</th>
                <th>{t("hosts.route")}</th>
                <th>{t("hosts.source")}</th>
              </tr>
            </thead>
            <tbody>
              {snapshot.hosts.map((host) => (
                <tr key={host.alias}>
                  <td>
                    <div className="host-alias">
                      <span>
                        <Server size={14} />
                      </span>
                      <strong>{host.alias}</strong>
                    </div>
                  </td>
                  <td>
                    <strong className="mono">
                      {host.hostName}:{host.port}
                    </strong>
                  </td>
                  <td>
                    <div className="table-stack">
                      <span>
                        <KeyRound size={13} />
                        {host.user ?? t("hosts.defaultUser")}
                      </span>
                      {host.identityFiles.length > 0 && (
                        <small title={host.identityFiles.join("\n")}>
                          {t("hosts.identityFiles", {
                            count: host.identityFiles.length,
                          })}
                        </small>
                      )}
                    </div>
                  </td>
                  <td>
                    <span className="route-chip">
                      <GitBranch size={13} />
                      {host.proxyJump ?? host.proxyCommand ?? t("hosts.direct")}
                    </span>
                  </td>
                  <td>
                    <span
                      className="source-path"
                      title={host.sourceFiles.join("\n")}
                    >
                      {host.sourceFiles.at(-1) ?? snapshot.sshConfigPath}
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}
