import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "./App";
import { BackendUnavailableError } from "./lib/api";
import { mockApi, organization } from "./test/fixtures";

describe("App shell", () => {
  it("loads organizations, selects the latest active period, and shows the dashboard", async () => {
    const api = mockApi();
    render(<App api={api} />);
    expect(await screen.findByRole("group", { name: "Revenue, year to date" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 1, name: "Dashboard" })).toBeInTheDocument();
    expect(screen.getByLabelText("Organization")).toHaveValue(String(organization.id));
    // Period 11 has posted entries; period 12 does not.
    expect(screen.getByLabelText("Period")).toHaveValue("11");
    expect(screen.getByText("Synthetic data")).toBeInTheDocument();
  });

  it("navigates to a planned module and labels it unavailable", async () => {
    const user = userEvent.setup();
    render(<App api={mockApi()} />);
    await screen.findByRole("group", { name: "Revenue, year to date" });
    await user.click(screen.getByRole("button", { name: /TreasuryForge/ }));
    expect(screen.getByRole("heading", { level: 1, name: "TreasuryForge" })).toBeInTheDocument();
    expect(screen.getByText("Planned — not yet available")).toBeInTheDocument();
    expect(screen.getByText(/This module has not been implemented/)).toBeInTheDocument();
  });

  it("persists theme and sidebar preferences through the API", async () => {
    const updateSetting = vi.fn().mockResolvedValue(undefined);
    const user = userEvent.setup();
    render(<App api={mockApi({ updateSetting })} />);
    await screen.findByRole("group", { name: "Revenue, year to date" });
    await user.click(screen.getByRole("button", { name: "Switch to dark theme" }));
    expect(updateSetting).toHaveBeenCalledWith("theme", "dark");
    expect(document.documentElement.dataset["theme"]).toBe("dark");
    await user.click(screen.getByRole("button", { name: "Collapse sidebar" }));
    expect(updateSetting).toHaveBeenCalledWith("sidebar_collapsed", "true");
  });

  it("restores the previous setting and says so when a save fails", async () => {
    const updateSetting = vi.fn().mockRejectedValue({ kind: "database", message: "database is locked" });
    const user = userEvent.setup();
    render(<App api={mockApi({ updateSetting })} />);
    await screen.findByRole("group", { name: "Revenue, year to date" });
    expect(document.documentElement.dataset["theme"]).toBe("light");

    await user.click(screen.getByRole("button", { name: "Switch to dark theme" }));
    expect(updateSetting).toHaveBeenCalledWith("theme", "dark");
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Setting not saved");
    expect(alert).toHaveTextContent("previous setting was restored");
    expect(alert).toHaveTextContent("database is locked");
    // The screen goes back to the saved theme, not the unsaved one.
    await waitFor(() => {
      expect(document.documentElement.dataset["theme"]).toBe("light");
    });
    expect(screen.getByRole("button", { name: "Switch to dark theme" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("keeps a sidebar change that saved and clears an earlier error on the next save", async () => {
    const updateSetting = vi
      .fn()
      .mockRejectedValueOnce({ kind: "database", message: "disk full" })
      .mockResolvedValue(undefined);
    const user = userEvent.setup();
    render(<App api={mockApi({ updateSetting })} />);
    await screen.findByRole("group", { name: "Revenue, year to date" });
    await user.click(screen.getByRole("button", { name: "Collapse sidebar" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("sidebar layout");
    // Reverted: the sidebar is expanded again, so the control still says "Collapse".
    await user.click(screen.getByRole("button", { name: "Collapse sidebar" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Expand sidebar" })).toBeInTheDocument();
  });

  it("shows why the database could not be opened at startup", async () => {
    const startupError = {
      kind: "startup",
      message:
        "FinanceCore could not open its database: the database upgrade failed and was rolled back; the database is unchanged at schema version 2. A verified backup taken before the upgrade is at C:\test\financecore.sqlite3.pre-v2-1.bak.",
    };
    const api = mockApi({ getSettings: vi.fn().mockRejectedValue(startupError) });
    render(<App api={api} />);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("FinanceCore could not start");
    expect(alert).toHaveTextContent("unchanged at schema version 2");
    expect(alert).toHaveTextContent("verified backup");
  });

  it("explains when the desktop backend is not running", async () => {
    const api = mockApi({ getSettings: vi.fn().mockRejectedValue(new BackendUnavailableError()) });
    render(<App api={api} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("Desktop backend not running");
  });
});
