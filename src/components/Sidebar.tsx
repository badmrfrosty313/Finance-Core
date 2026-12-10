import { MODULES, type ModuleId } from "../lib/modules";
import { routeKey, type Route } from "../lib/navigation";
import { Icon, type IconName } from "./Icon";

const MODULE_ICONS: Record<ModuleId, IconName> = {
  ledgerbridge: "ledger",
  variancedesk: "variance",
  grantforge: "grant",
  auditforge: "audit",
  treasuryforge: "treasury",
  clinicalfinance: "clinical",
};

interface NavItem {
  route: Route;
  label: string;
  icon: IconName;
  planned?: boolean;
}

const WORKSPACE: NavItem[] = [
  { route: { kind: "dashboard" }, label: "Dashboard", icon: "dashboard" },
  { route: { kind: "imports" }, label: "Import Center", icon: "import" },
  { route: { kind: "audit" }, label: "Audit Activity", icon: "activity" },
];

const MODULE_ITEMS: NavItem[] = MODULES.map((m) => ({
  route: { kind: "module", id: m.id },
  label: m.name,
  icon: MODULE_ICONS[m.id],
  planned: m.status === "planned",
}));

export function Sidebar({
  collapsed,
  current,
  onNavigate,
  onToggle,
}: {
  collapsed: boolean;
  current: Route;
  onNavigate: (route: Route) => void;
  onToggle: () => void;
}) {
  const currentKey = routeKey(current);

  const renderItem = (item: NavItem) => {
    const key = routeKey(item.route);
    const active = key === currentKey;
    return (
      <li key={key}>
        <button
          type="button"
          className={`nav-item${active ? " active" : ""}`}
          aria-current={active ? "page" : undefined}
          aria-label={item.planned ? `${item.label} (planned)` : item.label}
          title={collapsed ? `${item.label}${item.planned ? " (planned)" : ""}` : undefined}
          onClick={() => {
            onNavigate(item.route);
          }}
        >
          <Icon name={item.icon} />
          <span className="nav-label">{item.label}</span>
          {item.planned ? <span className="nav-tag">Planned</span> : null}
        </button>
      </li>
    );
  };

  return (
    <nav className={`sidebar${collapsed ? " collapsed" : ""}`} aria-label="Primary">
      <div className="sidebar-brand">
        <span className="brand-mark" aria-hidden="true">
          FC
        </span>
        <span className="brand-name">FinanceCore</span>
      </div>
      <div className="sidebar-scroll">
        <p className="nav-section">Workspace</p>
        <ul className="nav-list">{WORKSPACE.map(renderItem)}</ul>
        <p className="nav-section">Modules</p>
        <ul className="nav-list">{MODULE_ITEMS.map(renderItem)}</ul>
        <p className="nav-section">System</p>
        <ul className="nav-list">
          {renderItem({ route: { kind: "settings" }, label: "Settings", icon: "settings" })}
        </ul>
      </div>
      <button
        type="button"
        className="sidebar-toggle"
        onClick={onToggle}
        aria-label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
        aria-expanded={!collapsed}
      >
        <Icon name={collapsed ? "expand" : "collapse"} />
        <span className="nav-label">Collapse</span>
      </button>
    </nav>
  );
}
