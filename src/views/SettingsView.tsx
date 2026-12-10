import type { AppInfoDto, ThemeSetting } from "../lib/types";
import type { Api } from "../lib/api";
import { AuditIntegrityPanel } from "../components/AuditIntegrity";
import { Badge, Panel } from "../components/ui";

const THEMES: { value: ThemeSetting; label: string }[] = [
  { value: "system", label: "Match system" },
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
];

export function SettingsView({
  api,
  theme,
  onThemeChange,
  appInfo,
  onLoadDemo,
  loadingDemo,
  demoMessage,
}: {
  api: Api;
  theme: ThemeSetting;
  onThemeChange: (theme: ThemeSetting) => void;
  appInfo: AppInfoDto | null;
  onLoadDemo: () => void;
  loadingDemo: boolean;
  demoMessage: string | null;
}) {
  return (
    <div className="stack settings">
      <Panel title="Appearance">
        <fieldset className="radio-group">
          <legend>Theme</legend>
          {THEMES.map((t) => (
            <label key={t.value}>
              <input
                type="radio"
                name="theme"
                value={t.value}
                checked={theme === t.value}
                onChange={() => {
                  onThemeChange(t.value);
                }}
              />
              {t.label}
            </label>
          ))}
        </fieldset>
      </Panel>

      <Panel title="Demonstration data">
        <p>
          Loads two invented nonprofit organizations, labeled “Synthetic Demo”, with a chart of accounts,
          departments, funds, vendors, a year of balanced journal entries, and an adopted budget.
          Organizations that are already present are left unchanged.
        </p>
        <button type="button" className="button" onClick={onLoadDemo} disabled={loadingDemo}>
          {loadingDemo ? "Loading…" : "Load synthetic demo organizations"}
        </button>
        {demoMessage ? (
          <p className="form-message" role="status">
            {demoMessage}
          </p>
        ) : null}
      </Panel>

      <AuditIntegrityPanel api={api} />

      <Panel title="Privacy and storage">
        <ul className="plain-list">
          <li>All data is stored in a local SQLite database on this computer.</li>
          <li>FinanceCore sends no telemetry or analytics and makes no network requests.</li>
          <li>No account, API key, or external AI service is used.</li>
          <li>
            The database file is <strong>not encrypted</strong> in this version. Protect it with
            operating-system account security and disk encryption.
          </li>
        </ul>
      </Panel>

      <Panel title="About">
        {appInfo ? (
          <dl className="stat-list">
            <div>
              <dt>Version</dt>
              <dd>{appInfo.version}</dd>
            </div>
            <div>
              <dt>Database schema</dt>
              <dd>
                v{appInfo.schemaVersion}{" "}
                {appInfo.schemaVersion === appInfo.latestSchemaVersion ? (
                  <Badge tone="positive">Current</Badge>
                ) : (
                  <Badge tone="warning">Upgrade pending</Badge>
                )}
              </dd>
            </div>
            <div>
              <dt>SQLite</dt>
              <dd>{appInfo.sqliteVersion}</dd>
            </div>
            <div>
              <dt>Database file</dt>
              <dd className="path">{appInfo.databasePath}</dd>
            </div>
          </dl>
        ) : (
          <p>Application information is unavailable.</p>
        )}
      </Panel>
    </div>
  );
}
