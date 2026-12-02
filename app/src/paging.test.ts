import { describe, expect, it } from "vitest";
import { moreLabel, nextShown, PAGE_SIZE, resetShown, revealShown, visibleSlice } from "./paging";

describe("paging", () => {
  const list = Array.from({ length: 250 }, (_, i) => i);

  it("draws only a page, in order, and never more than exist", () => {
    expect(visibleSlice(list, 100)).toHaveLength(100);
    expect(visibleSlice(list, 100)[0]).toBe(0);
    expect(visibleSlice(list, 100)[99]).toBe(99);
    expect(visibleSlice(list, 999)).toHaveLength(250);
    expect(visibleSlice([], 100)).toEqual([]);
    expect(visibleSlice(list, 0)).toEqual([]);
    expect(visibleSlice(list, -5)).toEqual([]);
  });

  it("show more adds one page and stops at the end", () => {
    expect(nextShown(100, 250)).toBe(200);
    expect(nextShown(200, 250)).toBe(250);
    expect(nextShown(250, 250)).toBe(250);
    expect(nextShown(0, 30)).toBe(30);
    expect(nextShown(-10, 250)).toBe(100);
  });

  it("says how much is drawn, and nothing when it is all drawn", () => {
    expect(moreLabel(100, 5000)).toBe("Showing 100 of 5,000");
    expect(moreLabel(250, 250)).toBeNull();
    expect(moreLabel(300, 250)).toBeNull();
    expect(moreLabel(0, 0)).toBeNull();
  });

  it("starts again from one page", () => {
    expect(resetShown()).toBe(PAGE_SIZE);
    expect(PAGE_SIZE).toBeGreaterThan(0);
    expect(PAGE_SIZE).toBeLessThanOrEqual(200);
  });

  it("a long list is never fully drawn by default", () => {
    expect(visibleSlice(Array.from({ length: 5000 }, (_, i) => i), resetShown())).toHaveLength(PAGE_SIZE);
  });

  it("reveals a row far down the list, and leaves the count alone when it is already drawn", () => {
    expect(revealShown(100, 5)).toBe(100);
    expect(revealShown(100, 99)).toBe(100);
    expect(revealShown(100, 100)).toBe(200);
    expect(revealShown(100, 2500)).toBe(2600);
    expect(revealShown(100, -1)).toBe(100);
    // the row is always inside what is drawn afterwards
    for (const i of [0, 99, 100, 101, 999, 12345]) expect(revealShown(100, i)).toBeGreaterThan(i);
  });
});
