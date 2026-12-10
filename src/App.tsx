import { useCallback, useEffect, useState } from "react";
import { BackendUnavailableError, errorMessage, tauriApi, type Api } from "./lib/api";
import { AuditChainNotice } from "./components/AuditIntegrity";
import { parseId } from "./lib/ids";
import { findModule } from "./lib/modules";
import type { Route } from "./lib/navigation";
import type { AppInfoDto, FiscalPeriodDto, OrganizationDto, Settings, ThemeSetting } from "./lib/types";
import { Sidebar } from "./components/Sidebar";
import { TopBar } from "./components/TopBar";
import { ErrorNotice } from "./components/ui";
import { DashboardView } from "./views/DashboardView";
import { ModuleView } from "./views/ModuleView";
import { ImportCenterView } from "./views/ImportCenterView";
import { AuditView } from "./views/AuditView";
import { SettingsView } from "./views/SettingsView";

const SETTING_LABELS: Record<keyof Settings, string> = {
  theme: "theme",
  sidebar_collapsed: "sidebar layout",
  selected_organization_id: "selected organization",
};

const DEFAULT_SETTINGS: Settings = {
  theme: "system",
  sidebar_collapsed: "false",
  selected_organization_id: "",
};

function systemPrefersDark(): boolean {
  return typeof window.matchMedia === "function" && window.matchMedia("(prefers-color-scheme: dark)").matches;
}

function resolveTheme(theme: ThemeSetting): "light" | "dark" {
  if (theme === "system") return systemPrefersDark() ? "dark" : "light";
  return theme;
}

/** Default period: the latest one with posted activity, else the last period. */
function defaultPeriod(periods: FiscalPeriodDto[]): number | null {
  const withActivity = periods.filter((p) => p.postedEntryCount > 0);
  return (withActivity.at(-1) ?? periods.at(-1))?.id ?? null;
}

function routeTitle(route: Route): string {
  switch (route.kind) {
    case "dashboard":
      return "Dashboard";
    case "imports":
      return "Import Center";
    case "audit":
      return "Audit Activity";
    case "settings":
      return "Settings";
    case "module":
      return findModule(route.id).name;
  }
}

export function App({ api = tauriApi }: { api?: Api }) {
  const [settings, setSettings] = useState<Settings>(DEFAULT_SETTINGS);
  const [organizations, setOrganizations] = useState<OrganizationDto[]>([]);
  const [organizationId, setOrganizationId] = useState<number | null>(null);
  // Periods and the selected period are stored with the organization they belong to.
  const [periodState, setPeriodState] = useState<{
    organizationId: number;
    periods: FiscalPeriodDto[];
    periodId: number | null;
  } | null>(null);
  const [appInfo, setAppInfo] = useState<AppInfoDto | null>(null);
  const [route, setRoute] = useState<Route>({ kind: "dashboard" });
  const [fatal, setFatal] = useState<{ title: string; message: string } | null>(null);
  const [ready, setReady] = useState(false);
  const [loadingDemo, setLoadingDemo] = useState(false);
  const [demoMessage, setDemoMessage] = useState<string | null>(null);
  const [settingError, setSettingError] = useState<string | null>(null);
  const [resolvedTheme, setResolvedTheme] = useState<"light" | "dark">(() => resolveTheme("system"));

  // Apply the theme to the document root.
  useEffect(() => {
    const apply = () => {
      setResolvedTheme(resolveTheme(settings.theme));
    };
    apply();
    if (settings.theme !== "system" || typeof window.matchMedia !== "function") return;
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    media.addEventListener("change", apply);
    return () => {
      media.removeEventListener("change", apply);
    };
  }, [settings.theme]);

  useEffect(() => {
    document.documentElement.dataset["theme"] = resolvedTheme;
  }, [resolvedTheme]);

  const refreshOrganizations = useCallback(
    async (preferredId: number | null) => {
      const orgs = await api.listOrganizations();
      setOrganizations(orgs);
      const chosen = orgs.find((o) => o.id === preferredId) ?? orgs[0] ?? null;
      setOrganizationId(chosen?.id ?? null);
    },
    [api],
  );

  // Initial load.
  useEffect(() => {
    // An object (not a local boolean) so type analysis sees the cleanup's mutation.
    const run = { cancelled: false };
    (async () => {
      const loaded = await api.getSettings();
      if (run.cancelled) return;
      setSettings({ ...DEFAULT_SETTINGS, ...loaded });
      await refreshOrganizations(parseId(loaded.selected_organization_id));
      setAppInfo(await api.appInfo());
    })()
      .catch((err: unknown) => {
        if (run.cancelled) return;
        setFatal({
          title:
            err instanceof BackendUnavailableError
              ? "Desktop backend not running"
              : "FinanceCore could not start",
          message: errorMessage(err),
        });
      })
      .finally(() => {
        if (!run.cancelled) setReady(true);
      });
    return () => {
      run.cancelled = true;
    };
  }, [api, refreshOrganizations]);

  // Periods follow the selected organization.
  useEffect(() => {
    if (organizationId === null) return;
    let cancelled = false;
    api.listFiscalPeriods(organizationId).then(
      (rows) => {
        if (cancelled) return;
        setPeriodState({ organizationId, periods: rows, periodId: defaultPeriod(rows) });
      },
      (err: unknown) => {
        if (!cancelled) setFatal({ title: "Fiscal periods unavailable", message: errorMessage(err) });
      },
    );
    return () => {
      cancelled = true;
    };
  }, [api, organizationId]);

  // Settings apply immediately. If saving fails, the previous value is put
  // back (unless something newer replaced it meanwhile) and the failure is
  // shown, so the screen never claims a preference that was not saved.
  const saveSetting = useCallback(
    (key: keyof Settings, value: string) => {
      const previous = settings[key];
      setSettingError(null);
      setSettings((prev) => ({ ...prev, [key]: value }));
      api.updateSetting(key, value).catch((err: unknown) => {
        setSettings((prev) => (prev[key] === value ? { ...prev, [key]: previous } : prev));
        setSettingError(
          `Your ${SETTING_LABELS[key]} change could not be saved, so the previous setting was restored. ${errorMessage(err)}`,
        );
      });
    },
    [api, settings],
  );

  const changeOrganization = (id: number) => {
    setOrganizationId(id);
    saveSetting("selected_organization_id", String(id));
  };

  const loadDemo = () => {
    setLoadingDemo(true);
    setDemoMessage(null);
    api
      .loadDemoData()
      .then(async (report) => {
        const parts = [];
        if (report.created.length > 0) parts.push(`Loaded: ${report.created.join(", ")}.`);
        if (report.alreadyPresent.length > 0)
          parts.push(`Already present: ${report.alreadyPresent.join(", ")}.`);
        setDemoMessage(parts.join(" "));
        await refreshOrganizations(organizationId);
      })
      .catch((err: unknown) => {
        setDemoMessage(`Demo data could not be loaded: ${errorMessage(err)}`);
      })
      .finally(() => {
        setLoadingDemo(false);
      });
  };

  const currentPeriods = periodState?.organizationId === organizationId ? periodState : null;
  const periods = currentPeriods?.periods ?? [];
  const periodId = currentPeriods?.periodId ?? null;
  const setPeriodId = (id: number) => {
    setPeriodState((prev) => (prev ? { ...prev, periodId: id } : prev));
  };

  const collapsed = settings.sidebar_collapsed === "true";

  if (fatal) {
    return (
      <main className="fatal">
        <ErrorNotice title={fatal.title} message={fatal.message} />
      </main>
    );
  }

  let content;
  switch (route.kind) {
    case "dashboard":
      content = (
        <DashboardView
          api={api}
          organizationId={organizationId}
          periodId={periodId}
          hasOrganizations={organizations.length > 0}
          onLoadDemo={loadDemo}
          loadingDemo={loadingDemo}
        />
      );
      break;
    case "imports":
      content = <ImportCenterView api={api} organizationId={organizationId} />;
      break;
    case "audit":
      content = <AuditView api={api} organizationId={organizationId} />;
      break;
    case "settings":
      content = (
        <SettingsView
          api={api}
          theme={settings.theme}
          onThemeChange={(theme) => {
            saveSetting("theme", theme);
          }}
          appInfo={appInfo}
          onLoadDemo={loadDemo}
          loadingDemo={loadingDemo}
          demoMessage={demoMessage}
        />
      );
      break;
    case "module":
      content = <ModuleView module={findModule(route.id)} />;
      break;
  }

  return (
    <div className="app-shell">
      <Sidebar
        collapsed={collapsed}
        current={route}
        onNavigate={setRoute}
        onToggle={() => {
          saveSetting("sidebar_collapsed", collapsed ? "false" : "true");
        }}
      />
      <div className="main-column">
        <TopBar
          title={routeTitle(route)}
          organizations={organizations}
          organizationId={organizationId}
          onOrganizationChange={changeOrganization}
          periods={periods}
          periodId={periodId}
          onPeriodChange={setPeriodId}
          resolvedTheme={resolvedTheme}
          onToggleTheme={() => {
            saveSetting("theme", resolvedTheme === "dark" ? "light" : "dark");
          }}
        />
        {appInfo?.auditChain.status === "broken" ? (
          <div className="setting-error">
            <AuditChainNotice report={appInfo.auditChain} />
          </div>
        ) : null}
        {settingError ? (
          <div className="notice notice-error setting-error" role="alert">
            <div>
              <strong>Setting not saved</strong>
              <p>{settingError}</p>
            </div>
            <button
              type="button"
              className="button"
              onClick={() => {
                setSettingError(null);
              }}
            >
              Dismiss
            </button>
          </div>
        ) : null}
        <main className="content" id="main-content">
          {ready ? content : <p className="loading">Opening local database…</p>}
        </main>
      </div>
    </div>
  );
}
