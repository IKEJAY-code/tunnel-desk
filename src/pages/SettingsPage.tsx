import { useEffect, useState } from "react";
import {
  Check,
  FileKey2,
  HardDrive,
  Languages,
  MonitorCog,
  Moon,
  Save,
  ShieldCheck,
  Sun,
} from "lucide-react";
import {
  disable as disableAutostart,
  enable as enableAutostart,
  isEnabled as isAutostartEnabled,
} from "@tauri-apps/plugin-autostart";
import { useTranslation } from "react-i18next";
import { Button } from "../components/Button";
import { Toggle } from "../components/Toggle";
import { messageFromError, useAppStore } from "../store";
import type { AppLanguage, AppSettings, ThemeMode } from "../types";
import { cx } from "../utils";

export function SettingsPage() {
  const { t, i18n } = useTranslation();
  const snapshot = useAppStore((state) => state.snapshot);
  const saveSettings = useAppStore((state) => state.saveSettings);
  const pushToast = useAppStore((state) => state.pushToast);
  const [draft, setDraft] = useState<AppSettings | null>(
    snapshot?.config.settings ?? null,
  );
  const [autostart, setAutostart] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    void isAutostartEnabled()
      .then(setAutostart)
      .catch(() => undefined);
  }, []);
  useEffect(() => {
    if (snapshot) setDraft(snapshot.config.settings);
  }, [snapshot]);
  if (!snapshot || !draft) return null;

  const update = <K extends keyof AppSettings>(key: K, value: AppSettings[K]) =>
    setDraft((current) => (current ? { ...current, [key]: value } : current));

  const setLanguage = (language: AppLanguage) => {
    update("language", language);
    void i18n.changeLanguage(language);
  };

  const toggleAutostart = async (enabled: boolean) => {
    try {
      if (enabled) await enableAutostart();
      else await disableAutostart();
      setAutostart(enabled);
      update("launchAtStartup", enabled);
    } catch (error) {
      pushToast({
        kind: "error",
        title: t("errors.generic"),
        detail: messageFromError(error),
      });
    }
  };

  const save = async () => {
    setSaving(true);
    try {
      await saveSettings(draft);
      pushToast({ kind: "success", title: t("settings.saved") });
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

  const themes: Array<{ id: ThemeMode; icon: typeof Sun; label: string }> = [
    { id: "system", icon: MonitorCog, label: "settings.system" },
    { id: "light", icon: Sun, label: "settings.light" },
    { id: "dark", icon: Moon, label: "settings.dark" },
  ];

  return (
    <section className="content-page settings-page">
      <header className="page-heading">
        <div>
          <h2>{t("settings.title")}</h2>
          <p>{t("settings.subtitle")}</p>
        </div>
        <Button
          variant="primary"
          size="sm"
          loading={saving}
          onClick={() => void save()}
        >
          <Save size={14} />
          {t("common.save")}
        </Button>
      </header>

      <div className="settings-grid">
        <section className="settings-card">
          <header>
            <Languages size={17} />
            <h3>{t("settings.appearance")}</h3>
          </header>
          <div className="settings-control">
            <label>{t("settings.language")}</label>
            <div className="segmented">
              {(["zhCn", "en"] as AppLanguage[]).map((language) => (
                <button
                  key={language}
                  className={cx(
                    draft.language === language && "segment-active",
                  )}
                  onClick={() => setLanguage(language)}
                >
                  {draft.language === language && <Check size={13} />}
                  {t(
                    language === "zhCn"
                      ? "settings.chinese"
                      : "settings.english",
                  )}
                </button>
              ))}
            </div>
          </div>
          <div className="settings-control">
            <label>{t("settings.theme")}</label>
            <div className="theme-options">
              {themes.map(({ id, icon: Icon, label }) => (
                <button
                  key={id}
                  className={cx(
                    "theme-option",
                    draft.theme === id && "theme-option-active",
                  )}
                  onClick={() => update("theme", id)}
                >
                  <Icon size={16} />
                  <span>{t(label)}</span>
                  {draft.theme === id && <Check size={13} />}
                </button>
              ))}
            </div>
          </div>
        </section>

        <section className="settings-card">
          <header>
            <HardDrive size={17} />
            <h3>{t("settings.behavior")}</h3>
          </header>
          <div className="switch-row">
            <div>
              <strong>{t("settings.closeToTray")}</strong>
              <p>{t("settings.closeToTrayHint")}</p>
            </div>
            <Toggle
              label={t("settings.closeToTray")}
              checked={draft.closeToTray}
              onChange={(value) => update("closeToTray", value)}
            />
          </div>
          <div className="switch-row">
            <div>
              <strong>{t("settings.launchAtStartup")}</strong>
              <p>{t("settings.launchAtStartupHint")}</p>
            </div>
            <Toggle
              label={t("settings.launchAtStartup")}
              checked={autostart}
              onChange={(value) => void toggleAutostart(value)}
            />
          </div>
          <div className="switch-row">
            <div>
              <strong>{t("settings.silentStart")}</strong>
            </div>
            <Toggle
              label={t("settings.silentStart")}
              checked={draft.silentStart}
              onChange={(value) => update("silentStart", value)}
            />
          </div>
        </section>

        <section className="settings-card settings-wide">
          <header>
            <FileKey2 size={17} />
            <h3>{t("settings.ssh")}</h3>
          </header>
          <div className="ssh-detected">
            <span>
              <ShieldCheck size={15} />
              {t("settings.detectedSsh")}
            </span>
            <code>{snapshot.sshExecutable ?? t("errors.ssh_not_found")}</code>
          </div>
          <label className="field field-full">
            <span>{t("settings.customSsh")}</span>
            <input
              value={draft.sshExecutable ?? ""}
              onChange={(event) =>
                update("sshExecutable", event.target.value || null)
              }
              placeholder={t("settings.customSshPlaceholder")}
            />
          </label>
          <div className="security-note">
            <ShieldCheck size={17} />
            <p>{t("settings.securityNote")}</p>
          </div>
        </section>

        <section className="settings-card settings-wide">
          <header>
            <HardDrive size={17} />
            <h3>{t("settings.logging")}</h3>
          </header>
          <div className="logging-fields">
            <label className="field">
              <span>{t("settings.maxLogFileMb")}</span>
              <input
                type="number"
                min={1}
                max={100}
                value={draft.maxLogFileMb}
                onChange={(event) =>
                  update("maxLogFileMb", Number(event.target.value))
                }
              />
            </label>
            <label className="field">
              <span>{t("settings.maxLogFiles")}</span>
              <input
                type="number"
                min={1}
                max={100}
                value={draft.maxLogFiles}
                onChange={(event) =>
                  update("maxLogFiles", Number(event.target.value))
                }
              />
            </label>
          </div>
        </section>
      </div>
    </section>
  );
}
