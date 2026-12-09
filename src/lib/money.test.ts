import { describe, expect, it } from "vitest";
import { formatAmount, formatPercent, isNegative, maxAbsMoney, visualRatio } from "./money";
import { usd } from "../test/fixtures";

describe("formatAmount", () => {
  it("groups thousands and keeps exact cents", () => {
    expect(formatAmount("1234567.89", "USD")).toBe("$1,234,567.89");
    expect(formatAmount("0.05", "USD")).toBe("$0.05");
    expect(formatAmount("100", "JPY")).toBe("¥100");
  });

  it("formats negatives with a minus sign or accounting parentheses", () => {
    expect(formatAmount("-1234.50", "USD")).toBe("−$1,234.50");
    expect(formatAmount("-1234.50", "USD", { accounting: true })).toBe("($1,234.50)");
  });

  it("rounds whole units half away from zero without floats", () => {
    expect(formatAmount("1234.49", "USD", { wholeUnits: true })).toBe("$1,234");
    expect(formatAmount("1234.50", "USD", { wholeUnits: true })).toBe("$1,235");
    expect(formatAmount("-1234.50", "USD", { wholeUnits: true })).toBe("−$1,235");
    expect(formatAmount("999999.50", "USD", { wholeUnits: true })).toBe("$1,000,000");
    expect(formatAmount("-0.40", "USD", { wholeUnits: true })).toBe("$0");
  });

  it("handles values beyond float precision exactly", () => {
    expect(formatAmount("92233720368547758.07", "USD")).toBe("$92,233,720,368,547,758.07");
    expect(formatAmount("9007199254740993.01", "USD")).toBe("$9,007,199,254,740,993.01");
  });

  it("signs positive variances and leaves zero unsigned", () => {
    expect(formatAmount("25.00", "USD", { signed: true })).toBe("+$25.00");
    expect(formatAmount("0.00", "USD", { signed: true })).toBe("$0.00");
  });

  it("rejects malformed input instead of guessing", () => {
    expect(formatAmount("1e5", "USD")).toBe("—");
    expect(formatAmount("12,000", "USD")).toBe("—");
    expect(formatAmount("", "USD")).toBe("—");
  });

  it("uses the currency code when no symbol is known", () => {
    expect(formatAmount("10.00", "CHF")).toBe("CHF 10.00");
  });
});

describe("formatPercent", () => {
  it("formats signed and missing percentages", () => {
    expect(formatPercent("12.5")).toBe("12.5%");
    expect(formatPercent("12.5", true)).toBe("+12.5%");
    expect(formatPercent("-3.4", true)).toBe("−3.4%");
    expect(formatPercent(null)).toBe("n/a");
  });
});

describe("helpers", () => {
  it("detects negative amounts, ignoring negative zero", () => {
    expect(isNegative(usd("-0.01"))).toBe(true);
    expect(isNegative(usd("-0.00"))).toBe(false);
    expect(isNegative(usd("5.00"))).toBe(false);
  });

  it("finds the largest absolute value exactly", () => {
    expect(maxAbsMoney([usd("10.00"), usd("-20.00"), usd("15.00")])?.amount).toBe("-20.00");
    expect(maxAbsMoney([])).toBeNull();
  });

  it("computes bounded visual ratios", () => {
    expect(visualRatio(usd("50.00"), usd("200.00"))).toBe(0.25);
    expect(visualRatio(usd("300.00"), usd("200.00"))).toBe(1);
    expect(visualRatio(usd("5.00"), usd("0.00"))).toBe(0);
  });
});
