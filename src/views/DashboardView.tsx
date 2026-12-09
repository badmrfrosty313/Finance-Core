import { useEffect, useState } from "react";
import type { Api } from "../lib/api";
import { errorMessage } from "../lib/api";
import { formatMoney, formatPercent, isNegative, maxAbsMoney, visualRatio } from "../lib/money";
import type { DashboardDto, MoneyDto } from "../lib/types";
import { Badge, EmptyState, ErrorNotice, KpiTile, Panel, VarianceText } from "../components/ui";

function Amount({ value, strong = false }: { value: MoneyDto; strong?: boolean }) {
  const className = `numeric${isNegative(value) ? " negative-amount" : ""}${strong ? " strong" : ""}`;
  return <span className={className}>{formatMoney(value, { wholeUnits: true, accounting: true })}</span>;
}

function Bar({ value, max, tone }: { value: MoneyDto; max: MoneyDto | null; tone: "revenue" | "expense" }) {
  const ratio = max ? visualRatio(value, max) : 0;
  return (
    <span className="bar-track" aria-hidden="true">
      <span className={`bar bar-${tone}`} style={{ width: `${(ratio * 100).toFixed(1)}%` }} />
    </span>
  );
}

const RESTRICTION_LABEL = {
  without_donor_restrictions: "Without donor restrictions",
  with_donor_restrictions: "With donor restrictions",
} as const;

export function DashboardView({
  api,
  organizationId,
  periodId,
  hasOrganizations,
  onLoadDemo,
  loadingDemo,
}: {
  api: Api;
  organizationId: number | null;
  periodId: number | null;
  hasOrganizations: boolean;
  onLoadDemo: () => void;
  loadingDemo: boolean;
}) {
  // Results are keyed by the selection that produced them, so a stale result is
  // never shown for a different organization or period.
  const key = organizationId !== null && periodId !== null ? `${organizationId}:${periodId}` : null;
  const [result, setResult] = useState<{
    key: string;
    data: DashboardDto | null;
    error: string | null;
  } | null>(null);

  useEffect(() => {
    if (key === null || organizationId === null || periodId === null) return;
    let cancelled = false;
    api.getDashboard(organizationId, periodId).then(
      (dto) => {
        if (!cancelled) setResult({ key, data: dto, error: null });
      },
      (err: unknown) => {
        if (!cancelled) setResult({ key, data: null, error: errorMessage(err) });
      },
    );
    return () => {
      cancelled = true;
    };
  }, [api, key, organizationId, periodId]);

  const current = result && result.key === key ? result : null;
  const data = current?.data ?? null;
  const error = current?.error ?? null;

  if (!hasOrganizations) {
    return (
      <EmptyState
        title="No organizations yet"
        action={
          <button type="button" className="button button-primary" onClick={onLoadDemo} disabled={loadingDemo}>
            {loadingDemo ? "Loading…" : "Load synthetic demo organizations"}
          </button>
        }
      >
        <p>
          FinanceCore stores all data locally. To explore the application, load the clearly labeled synthetic
          demonstration organizations. They contain invented records only.
        </p>
      </EmptyState>
    );
  }
  if (error) return <ErrorNotice title="Dashboard could not be calculated" message={error} />;
  if (!data) return <p className="loading">Calculating…</p>;

  const { summary, trialBalance, activity } = data;
  const trendMax = maxAbsMoney(
    data.trend.flatMap((t) => [t.revenue, t.expenses, t.budgetRevenue, t.budgetExpenses]),
  );
  const revenueAccounts = data.accounts.filter((a) => a.accountType === "revenue");
  const expenseAccounts = data.accounts.filter((a) => a.accountType === "expense");

  return (
    <div className="dashboard">
      <div className="context-bar">
        <span>
          <strong>{data.ytdLabel}</strong> · {data.period.startDate} to {data.period.endDate}
        </span>
        <span className="context-meta">
          Calculated from {activity.postedEntriesYtd.toLocaleString("en-US")} posted entries (
          {activity.journalLinesYtd.toLocaleString("en-US")} lines) · Budget:{" "}
          {activity.budgetVersion ?? "none adopted"}
        </span>
      </div>

      <div className="kpi-row">
        <KpiTile
          label="Revenue, year to date"
          value={summary.revenueYtd.actual}
          variance={summary.revenueYtd}
        />
        <KpiTile
          label="Expenses, year to date"
          value={summary.expensesYtd.actual}
          variance={summary.expensesYtd}
        />
        <KpiTile
          label="Change in net assets, YTD"
          value={summary.changeInNetAssetsYtd.actual}
          variance={summary.changeInNetAssetsYtd}
        />
        <KpiTile
          label={`Cash balance at ${data.period.endDate}`}
          value={summary.cashBalance}
          caption={`Operating margin YTD ${formatPercent(summary.operatingMarginYtdPercent)}`}
        />
        <KpiTile
          label={`${data.period.name} net result`}
          value={summary.changeInNetAssetsPeriod}
          caption={`Revenue ${formatMoney(summary.revenuePeriod, { wholeUnits: true })} · Expenses ${formatMoney(
            summary.expensesPeriod,
            { wholeUnits: true },
          )}`}
        />
      </div>

      <div className="grid-2">
        <Panel
          title="Monthly revenue and expenses"
          subtitle={`FY${data.period.fiscalYear}, actual versus budget`}
        >
          <table className="data-table compact">
            <thead>
              <tr>
                <th scope="col">Period</th>
                <th scope="col" className="num">
                  Revenue
                </th>
                <th scope="col" className="num">
                  Budget
                </th>
                <th scope="col" className="num">
                  Expenses
                </th>
                <th scope="col" className="num">
                  Budget
                </th>
                <th scope="col" className="bar-col">
                  <span className="sr-only">Relative size</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {data.trend.map((t) => (
                <tr key={t.periodId} className={t.periodId === data.period.id ? "selected-row" : undefined}>
                  <th scope="row">{t.name}</th>
                  <td className="num">{t.hasActuals ? <Amount value={t.revenue} /> : "—"}</td>
                  <td className="num muted">
                    <Amount value={t.budgetRevenue} />
                  </td>
                  <td className="num">{t.hasActuals ? <Amount value={t.expenses} /> : "—"}</td>
                  <td className="num muted">
                    <Amount value={t.budgetExpenses} />
                  </td>
                  <td className="bar-col">
                    <Bar value={t.revenue} max={trendMax} tone="revenue" />
                    <Bar value={t.expenses} max={trendMax} tone="expense" />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="legend" aria-hidden="true">
            <span className="legend-swatch bar-revenue" /> Revenue{" "}
            <span className="legend-swatch bar-expense" /> Expenses
          </p>
        </Panel>

        <div className="stack">
          <Panel
            title="Ledger integrity"
            subtitle={`All posted entries through ${data.period.endDate}`}
            actions={
              trialBalance.balanced ? (
                <Badge tone="positive">Balanced</Badge>
              ) : (
                <Badge tone="negative">Out of balance</Badge>
              )
            }
          >
            <dl className="stat-list">
              <div>
                <dt>Total debits</dt>
                <dd>
                  <Amount value={trialBalance.totalDebits} />
                </dd>
              </div>
              <div>
                <dt>Total credits</dt>
                <dd>
                  <Amount value={trialBalance.totalCredits} />
                </dd>
              </div>
              <div>
                <dt>Difference</dt>
                <dd className="numeric">{formatMoney(trialBalance.difference)}</dd>
              </div>
              <div>
                <dt>Entries posted in {data.period.name}</dt>
                <dd className="numeric">{activity.postedEntriesPeriod.toLocaleString("en-US")}</dd>
              </div>
            </dl>
          </Panel>

          <Panel title="Fund activity" subtitle="Year to date, by fund">
            <table className="data-table compact">
              <thead>
                <tr>
                  <th scope="col">Fund</th>
                  <th scope="col" className="num">
                    Revenue
                  </th>
                  <th scope="col" className="num">
                    Expenses
                  </th>
                  <th scope="col" className="num">
                    Net
                  </th>
                </tr>
              </thead>
              <tbody>
                {data.funds.map((f) => (
                  <tr key={f.code ?? "unassigned"} className={f.code === null ? "row-unassigned" : undefined}>
                    <th scope="row">
                      <div>{f.name}</div>
                      <div className="cell-sub">
                        {f.restriction === null
                          ? "Activity with no fund assigned"
                          : RESTRICTION_LABEL[f.restriction]}
                      </div>
                    </th>
                    <td className="num">
                      <Amount value={f.revenue} />
                    </td>
                    <td className="num">
                      <Amount value={f.expenses} />
                    </td>
                    <td className="num">
                      <Amount value={f.net} strong />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Panel>
        </div>
      </div>

      <Panel
        title="Departments"
        subtitle="Year to date versus adopted budget. Positive variance is favorable."
      >
        <table className="data-table">
          <thead>
            <tr>
              <th scope="col">Department</th>
              <th scope="col" className="num">
                Revenue
              </th>
              <th scope="col" className="num">
                Budget
              </th>
              <th scope="col" className="num">
                Variance
              </th>
              <th scope="col" className="num">
                Expenses
              </th>
              <th scope="col" className="num">
                Budget
              </th>
              <th scope="col" className="num">
                Variance
              </th>
            </tr>
          </thead>
          <tbody>
            {data.departments.map((d) => (
              <tr key={d.code ?? "unassigned"} className={d.code === null ? "row-unassigned" : undefined}>
                <th scope="row">
                  {d.code === null ? (
                    <span title="Activity with no department assigned">{d.name}</span>
                  ) : (
                    <>
                      <span className="code">{d.code}</span> {d.name}
                    </>
                  )}
                </th>
                <td className="num">
                  <Amount value={d.revenue.actual} />
                </td>
                <td className="num muted">
                  <Amount value={d.revenue.budget} />
                </td>
                <td className="num">
                  <VarianceText variance={d.revenue} />
                </td>
                <td className="num">
                  <Amount value={d.expenses.actual} />
                </td>
                <td className="num muted">
                  <Amount value={d.expenses.budget} />
                </td>
                <td className="num">
                  <VarianceText variance={d.expenses} />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </Panel>

      <div className="grid-2 even">
        {(
          [
            ["Revenue by account", revenueAccounts],
            ["Expenses by account", expenseAccounts],
          ] as const
        ).map(([title, rows]) => (
          <Panel key={title} title={title} subtitle="Year to date versus adopted budget">
            <table className="data-table compact">
              <thead>
                <tr>
                  <th scope="col">Account</th>
                  <th scope="col" className="num">
                    Actual
                  </th>
                  <th scope="col" className="num">
                    Budget
                  </th>
                  <th scope="col" className="num">
                    Variance
                  </th>
                </tr>
              </thead>
              <tbody>
                {rows.map((a) => (
                  <tr key={a.code}>
                    <th scope="row">
                      <span className="code">{a.code}</span> {a.name}
                    </th>
                    <td className="num">
                      <Amount value={a.variance.actual} />
                    </td>
                    <td className="num muted">
                      <Amount value={a.variance.budget} />
                    </td>
                    <td className="num">
                      <VarianceText variance={a.variance} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Panel>
        ))}
      </div>
    </div>
  );
}
