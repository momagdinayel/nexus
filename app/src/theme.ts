import { N_ } from "./i18n";
/**
 * Theme: the user's choice is "system" (follow the OS), "light" or "dark". It is stored in
 * localStorage and applied as `data-theme` on <html> (see the inline script in index.html,
 * which does the same thing before first paint so there is no flash of the wrong theme).
 *
 * Kept free of React and of the DOM so it can be unit-tested.
 */
export type ThemeChoice = "system" | "light" | "dark";
export type ResolvedTheme = "light" | "dark";

export const THEME_KEY = "nexus.theme";
export const THEME_CHOICES: ThemeChoice[] = ["system", "light", "dark"];

/** Anything that is not a known choice (missing, corrupted, an old version) means "system". */
export function parseChoice(raw: unknown): ThemeChoice {
  return raw === "light" || raw === "dark" || raw === "system" ? raw : "system";
}

export function resolveTheme(choice: ThemeChoice, systemPrefersDark: boolean): ResolvedTheme {
  if (choice === "light") return "light";
  if (choice === "dark") return "dark";
  return systemPrefersDark ? "dark" : "light";
}

/** The next choice when the user clicks the theme button: system -> light -> dark -> system. */
export function nextChoice(c: ThemeChoice): ThemeChoice {
  return THEME_CHOICES[(THEME_CHOICES.indexOf(c) + 1) % THEME_CHOICES.length];
}

export function choiceLabel(c: ThemeChoice): string {
  // The English text is the translation key; callers draw it through t().
  return c === "system" ? N_("Match system") : c === "light" ? N_("Light") : N_("Dark");
}

export function readChoice(storage: Pick<Storage, "getItem"> | undefined): ThemeChoice {
  try {
    return parseChoice(storage?.getItem(THEME_KEY));
  } catch {
    return "system"; // storage can throw (privacy modes, quota); never break the app over it
  }
}

export function saveChoice(storage: Pick<Storage, "setItem"> | undefined, c: ThemeChoice): void {
  try {
    storage?.setItem(THEME_KEY, c);
  } catch {
    /* the choice just will not persist */
  }
}
