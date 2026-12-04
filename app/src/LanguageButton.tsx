import { LANG_NAMES, setLang, t, useLang, type Lang } from "./i18n";

/** Switches between the two languages. Each language is always named in ITSELF, so someone who
 *  cannot read the current one can still find their own. */
export function LanguageButton() {
  const lang = useLang();
  const other: Lang = lang === "en" ? "ar" : "en";
  return (
    <button
      className="ghost lang-btn"
      onClick={() => setLang(other)}
      lang={other}
      aria-label={t("Language: {now}. Switch to {next}.", { now: LANG_NAMES[lang], next: LANG_NAMES[other] })}
      title={t("Language: {now}. Switch to {next}.", { now: LANG_NAMES[lang], next: LANG_NAMES[other] })}
    >
      {LANG_NAMES[other]}
    </button>
  );
}
