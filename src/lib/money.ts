import type { MoneyDto } from "./types";

// Formatting for decimal-string amounts. Values are manipulated as strings and
// never converted to binary floating point, so display matches the ledger exactly.

const SYMBOLS: Record<string, string> = { USD: "$", CAD: "$", AUD: "$", EUR: "€", GBP: "£", JPY: "¥" };

const DECIMAL_PATTERN = /^-?\d+(\.\d+)?$/;

function groupThousands(digits: string): string {
  return digits.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
}

export interface FormatOptions {
  /** Display whole units only, rounded half away from zero (display only; stored values are unchanged). */
  wholeUnits?: boolean;
  /** Accounting style: negatives in parentheses instead of a minus sign. */
  accounting?: boolean;
  /** Prefix positive values with "+" (for variances). */
  signed?: boolean;
  /** Omit the currency symbol. */
  bare?: boolean;
}

/** Round a non-negative decimal digit string to whole units, half away from zero. */
function roundWhole(whole: string, fraction: string): string {
  if (fraction === "" || (fraction[0] ?? "0") < "5") return whole;
  // Increment the whole-number digit string by one without numeric conversion.
  const digits = whole.split("");
  let i = digits.length - 1;
  while (i >= 0) {
    if (digits[i] === "9") {
      digits[i] = "0";
      i -= 1;
    } else {
      digits[i] = String(Number(digits[i]) + 1);
      return digits.join("");
    }
  }
  return "1" + digits.join("");
}

export function formatAmount(amount: string, currency: string, options: FormatOptions = {}): string {
  if (!DECIMAL_PATTERN.test(amount)) return "—";
  const negative = amount.startsWith("-");
  const unsigned = negative ? amount.slice(1) : amount;
  const [rawWhole = "0", fraction = ""] = unsigned.split(".");
  const whole = rawWhole.replace(/^0+(?=\d)/, "");
  let body: string;
  if (options.wholeUnits) {
    body = groupThousands(roundWhole(whole, fraction));
  } else {
    body = fraction ? `${groupThousands(whole)}.${fraction}` : groupThousands(whole);
  }
  const isZero = /^[0.,]*$/.test(body);
  const symbol = options.bare ? "" : (SYMBOLS[currency] ?? `${currency} `);
  const text = `${symbol}${body}`;
  if (negative && !isZero) {
    return options.accounting ? `(${text})` : `−${text}`;
  }
  if (options.signed && !isZero) return `+${text}`;
  return text;
}

export function formatMoney(money: MoneyDto, options: FormatOptions = {}): string {
  return formatAmount(money.amount, money.currency, options);
}

export function formatPercent(percent: string | null, signed = false): string {
  if (percent === null || !DECIMAL_PATTERN.test(percent)) return "n/a";
  if (percent.startsWith("-")) return `−${percent.slice(1)}%`;
  return signed && !/^[0.]*$/.test(percent) ? `+${percent}%` : `${percent}%`;
}

export function isNegative(money: MoneyDto): boolean {
  return money.amount.startsWith("-") && !/^-[0.]*$/.test(money.amount);
}

/**
 * Ratio of two amounts for visual sizing only (bar widths). Never used for
 * displayed figures. Converts via scaled BigInt so no float arithmetic touches
 * the source values.
 */
function toMinor(value: string): bigint {
  if (!DECIMAL_PATTERN.test(value)) return 0n;
  const negative = value.startsWith("-");
  const [w = "0", f = ""] = (negative ? value.slice(1) : value).split(".");
  const minor = BigInt(w + f.padEnd(4, "0").slice(0, 4));
  return negative ? -minor : minor;
}

/** Largest absolute amount in a list (exact comparison), for scaling bars. */
export function maxAbsMoney(values: MoneyDto[]): MoneyDto | null {
  let best: MoneyDto | null = null;
  let bestAbs = -1n;
  for (const value of values) {
    const minor = toMinor(value.amount);
    const abs = minor < 0n ? -minor : minor;
    if (abs > bestAbs) {
      best = value;
      bestAbs = abs;
    }
  }
  return best;
}

export function visualRatio(part: MoneyDto, whole: MoneyDto): number {
  const p = toMinor(part.amount);
  const t = toMinor(whole.amount);
  if (t === 0n) return 0;
  const abs = (v: bigint) => (v < 0n ? -v : v);
  const basisPoints = (abs(p) * 10000n) / abs(t);
  return Math.min(Number(basisPoints) / 10000, 1);
}
