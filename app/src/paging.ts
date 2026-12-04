import { t } from "./i18n";
/**
 * Show a long list a page at a time. Drawing thousands of groups at once made switching tabs
 * take 25 seconds with 5,000 groups, because every group is dozens of elements. The list is
 * still complete and still filterable: only what is DRAWN is limited.
 */
export const PAGE_SIZE = 100;

/** The slice to draw when the user has asked to see `shown` items. */
export function visibleSlice<T>(items: readonly T[], shown: number): T[] {
  return items.slice(0, Math.max(0, shown));
}

/** How many to show after pressing "Show more": one more page, never past the end. */
export function nextShown(shown: number, total: number, page = PAGE_SIZE): number {
  return Math.min(total, Math.max(0, shown) + page);
}

/** What to say under the list, or null when everything is already drawn. */
export function moreLabel(shown: number, total: number): string | null {
  if (shown >= total) return null;
  return t("Showing {shown} of {total}", { shown, total });
}

/**
 * When the list itself changes (a new scan, a filter), go back to the first page; a larger page
 * count from the previous list would draw everything again and bring the slowness back.
 */
export function resetShown(page = PAGE_SIZE): number {
  return page;
}

/**
 * Make sure row `index` is drawn: keep the current count if it already is, otherwise draw down to
 * it plus one more page so the rows around it show too. Used when quick search jumps to a project
 * that sits far down a long list.
 */
export function revealShown(shown: number, index: number, page = PAGE_SIZE): number {
  if (index < 0) return shown;
  return index < shown ? shown : index + page;
}
