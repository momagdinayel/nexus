import { useCallback, useEffect, useState } from "react";
import { SIZE_KEY, nextSize, sizeFromSaved, type TextSize } from "./tools";

const read = (): TextSize => {
  try { return sizeFromSaved(localStorage.getItem(SIZE_KEY)); } catch { return "normal"; }
};

/** The text size the user chose, applied to <html> as data-size. Remembered in this window's storage. */
export function useTextSize() {
  const [size, setSize] = useState<TextSize>(read);
  useEffect(() => { document.documentElement.setAttribute("data-size", size); }, [size]);
  const cycle = useCallback(() => {
    setSize((s) => {
      const n = nextSize(s);
      try { localStorage.setItem(SIZE_KEY, n); } catch { /* storage may be off */ }
      return n;
    });
  }, []);
  return { size, cycle };
}
