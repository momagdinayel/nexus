import { useEffect, useState } from "react";
import { moreLabel, nextShown, PAGE_SIZE, resetShown, revealShown } from "./paging";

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
        <button onClick={() => setShown(nextShown(shown, total))}>Show {Math.min(PAGE_SIZE, total - shown).toLocaleString()} more</button>
        <button onClick={() => setShown(total)}>Show all</button>
      </span>
    </div>
  );
}
