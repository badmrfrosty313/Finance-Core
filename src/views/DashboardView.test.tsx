import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { DashboardView } from "./DashboardView";
import { dashboard, mockApi } from "../test/fixtures";

describe("DashboardView", () => {
  it("renders calculated figures returned by the backend", async () => {
    const getDashboard = vi.fn().mockResolvedValue(dashboard);
    const api = mockApi({ getDashboard });
    render(
      <DashboardView
        api={api}
        organizationId={1}
        periodId={11}
        hasOrganizations
        onLoadDemo={vi.fn()}
        loadingDemo={false}
      />,
    );
    const revenue = await screen.findByRole("group", { name: "Revenue, year to date" });
    expect(within(revenue).getByText("$82,000")).toBeInTheDocument();
    expect(within(revenue).getByText("Budget $80,000")).toBeInTheDocument();
    const expenses = screen.getByRole("group", { name: "Expenses, year to date" });
    // 79,500.50 rounds half away from zero for whole-dollar display.
    expect(within(expenses).getByText("$79,501")).toBeInTheDocument();
    expect(within(expenses).getByText("Unfavorable:", { exact: false })).toBeInTheDocument();
    expect(screen.getByText("Balanced")).toBeInTheDocument();
    expect(screen.getByText(/Calculated from 12 posted entries/)).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Departments" })).toHaveTextContent("Administration & Finance");
    expect(screen.getByText("($2,000)")).toBeInTheDocument();
    expect(getDashboard).toHaveBeenCalledWith(1, 11);
  });

  it("offers to load synthetic data when there are no organizations", async () => {
    const onLoadDemo = vi.fn();
    const user = userEvent.setup();
    render(
      <DashboardView
        api={mockApi()}
        organizationId={null}
        periodId={null}
        hasOrganizations={false}
        onLoadDemo={onLoadDemo}
        loadingDemo={false}
      />,
    );
    await user.click(screen.getByRole("button", { name: "Load synthetic demo organizations" }));
    expect(onLoadDemo).toHaveBeenCalledOnce();
  });

  it("shows backend errors instead of placeholder numbers", async () => {
    const api = mockApi({
      getDashboard: vi
        .fn()
        .mockRejectedValue({ kind: "validation", message: "multi-currency not supported" }),
    });
    render(
      <DashboardView
        api={api}
        organizationId={1}
        periodId={11}
        hasOrganizations
        onLoadDemo={vi.fn()}
        loadingDemo={false}
      />,
    );
    expect(await screen.findByRole("alert")).toHaveTextContent("multi-currency not supported");
    expect(screen.queryByRole("group", { name: "Revenue, year to date" })).not.toBeInTheDocument();
  });
});
