import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { nextChoice, readChoice, resolveTheme, saveChoice, type ResolvedTheme, type ThemeChoice } from "./theme";

const query = () => (typeof window !== "undefined" && window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null);

/** Applies the theme to <html>, keeps it in step with the OS, and tells the native window. */
export function useTheme() {
  const [choice, setChoice] = useState<ThemeChoice>(() => readChoice(typeof localStorage === "undefined" ? undefined : localStorage));
  const [systemDark, setSystemDark] = useState<boolean>(() => !!query()?.matches);

  // Follow the OS while "system" is selected (and keep the value fresh for the others).
  useEffect(() => {
    const q = query();
    if (!q) return;
    const on = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    q.addEventListener("change", on);
    return () => q.removeEventListener("change", on);
  }, []);

  const resolved: ResolvedTheme = resolveTheme(choice, systemDark);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", choice);
    // The native title bar / window background follow the choice. Failing is harmless
    // (e.g. in a browser or an older build), so it is never surfaced to the user.
    invoke("set_window_theme", { theme: choice }).catch(() => {});
  }, [choice]);

  const cycle = useCallback(() => {
    setChoice((c) => {
      const n = nextChoice(c);
      saveChoice(typeof localStorage === "undefined" ? undefined : localStorage, n);
      return n;
    });
  }, []);

  return { choice, resolved, cycle };
}
