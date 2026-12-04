import { useEffect, useState } from "react";
import { t } from "./i18n";
import { moreLabel, nextShown, PAGE_SIZE, resetShown, revealShown, visibleSlice } from "./paging";

/**
 * How many rows of a long list to draw. Goes back to the first page whenever `resetKey` changes
 * (a new scan or a new filter), so a bigger page count from an old list never draws everything.
 * `reveal` makes sure one row index is drawn (used when quick search jumps to a project).
 */
export function useShown(resetKey: string, reveal: number | null = null): [number, (n: number) => void] {
  const [shown, setShown] = useState(resetShown());
  useEffect(() => { setShown(resetShown()); }, [resetKey]);
  useEffect(() => {
    if (reveal !== null) setShown((n) => revealShown(n, reveal));
  }, [reveal]);
  return [shown, setShown];
}

/** The "Showing 100 of 5,000" line with its buttons; nothing when every row is already drawn. */
export function MoreBar({ shown, total, setShown, note }: { shown: number; total: number; setShown: (n: number) => void; note?: string }) {
  const label = moreLabel(shown, total);
  if (!label) return null;
  return (
    <div className="more row between">
      <span className="muted">{label}.{note ? ` ${note}` : ""}</span>
      <span className="row">
        <button onClick={() => setShown(nextShown(shown, total))}>{t("Show {n} more", { n: Math.min(PAGE_SIZE, total - shown) })}</button>
        <button onClick={() => setShown(total)}>{t("Show all")}</button>
      </span>
    </div>
  );
}

/**
 * The rows of ONE card (for example the 150,000 copies of one tiny file), drawn a page at a time
 * so a single huge group cannot freeze the window. Small groups are drawn whole, with no extra
 * controls. `render` draws one row.
 */
export function PagedRows<T>({ items, render, resetKey }: { items: readonly T[]; render: (item: T) => React.ReactNode; resetKey: string }) {
  const [shown, setShown] = useShown(resetKey);
  const rows = visibleSlice(items, shown);
  return (
    <>
      {rows.map((it) => render(it))}
      <MoreBar shown={shown} total={items.length} setShown={setShown} />
    </>
  );
}
