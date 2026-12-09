import { describe, expect, it } from "vitest";
import { parseId } from "./ids";

describe("parseId", () => {
  it("accepts positive safe integers", () => {
    expect(parseId("1")).toBe(1);
    expect(parseId("9007199254740991")).toBe(9007199254740991);
  });

  it("rejects anything that could be rounded or misread", () => {
    for (const bad of [
      "",
      "0",
      "-1",
      "01",
      "1.0",
      "1e3",
      " 1",
      "9007199254740992",
      "12345678901234567",
      "NaN",
      "0x10",
    ]) {
      expect(parseId(bad), bad).toBeNull();
    }
  });
});
