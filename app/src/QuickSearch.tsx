import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useShort } from "./InfoContext";
import { withLists } from "./checks";
import { cleanQuery, moveIndex, searchable, searchRows, type SearchResult } from "./everyday";
import { t, tb } from "./i18n";
import { humanBytes } from "./home";

const nameOf = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() ?? p;

export function QuickSearch({ open, onClose, onOpenProject }: {
  open: boolean; onClose: () => void; onOpenProject: (path: string) => void;
}) {
  const short = useShort();
  const [q, setQ] = useState("");
  const [res, setRes] = useState<SearchResult | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [idx, setIdx] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const seq = useRef(0);
  const box = useRef<HTMLDivElement>(null);
  const opener = useRef<Element | null>(null);

  useEffect(() => {
    if (open) {
      opener.current = document.activeElement; // where focus goes back to when this closes
      setQ(""); setRes(null); setErr(null); setIdx(0);
      setTimeout(() => input.current?.focus(), 0);
    } else if (opener.current instanceof HTMLElement && document.contains(opener.current)) {
      opener.current.focus();
      opener.current = null;
    }
  }, [open]);

  // Search as you type, but only the newest answer is kept (a slow reply must not overwrite a newer one).
  useEffect(() => {
    if (!open) return;
    if (!searchable(q)) { setRes(null); setErr(null); return; }
    const mine = ++seq.current;
    const timer = setTimeout(() => {
      invoke<SearchResult>("search", { query: cleanQuery(q) })
        .then((r) => { if (mine === seq.current) { setRes(withLists<SearchResult>(r, ["files", "projects"])); setErr(null); setIdx(0); } })
        .catch((e) => { if (mine === seq.current) { setRes(null); setErr(tb(String(e).replace(/^Error:\s*/, ""))); } });
    }, 120);
    return () => clearTimeout(timer);
  }, [q, open]);

  const rows = useMemo(() => (res ? searchRows(res, nameOf) : []), [res]);

  async function act(i: number) {
    const r = rows[i];
    if (!r) return;
    try {
      if (r.kind === "project") { onOpenProject(r.path); onClose(); }
      else { await invoke("reveal_known", { path: r.path }); onClose(); }
    } catch (e) { setErr(tb(String(e).replace(/^Error:\s*/, ""))); }
  }

  if (!open) return null;
  return (
    <div className="qs-backdrop" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="qs" ref={box} role="dialog" aria-modal="true" aria-label={t("Quick search")} onKeyDown={(e) => {
        // Keep Tab inside the dialog: the page behind it is not reachable while it is open.
        if (e.key !== "Tab") return;
        const items = box.current?.querySelectorAll<HTMLElement>("input, button, [tabindex]:not([tabindex='-1'])");
        if (!items || items.length === 0) return;
        const first = items[0], last = items[items.length - 1];
        if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
        else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
      }}>
        <input
          ref={input} className="qs-input" value={q} placeholder={t("Find a file or project from your last scan…")}
          aria-label={t("Search")} aria-controls="qs-list" aria-activedescendant={rows[idx] ? `qs-${idx}` : undefined}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") { e.preventDefault(); onClose(); }
            else if (e.key === "ArrowDown") { e.preventDefault(); setIdx((i) => moveIndex(i, 1, rows.length)); }
            else if (e.key === "ArrowUp") { e.preventDefault(); setIdx((i) => moveIndex(i, -1, rows.length)); }
            else if (e.key === "Enter") { e.preventDefault(); act(idx); }
          }}
        />
        <div className="qs-hint muted">{t("Enter: show in folder (a project opens its card) · Esc: close · searches names only")}</div>
        {err && <p className="warn" role="alert">{err}</p>}
        {searchable(q) && !err && res && rows.length === 0 && <p className="muted">{t("Nothing matches “{q}”.", { q: cleanQuery(q) })}</p>}
        <ul id="qs-list" role="listbox" className="qs-list">
          {rows.map((r, i) => (
            <li key={r.kind + r.path} id={`qs-${i}`} role="option" aria-selected={i === idx}
                className={i === idx ? "on" : ""} onMouseMove={() => setIdx(i)} onClick={() => act(i)}>
              <span className="tag">{r.kind === "project" ? t("project") : t("file")}</span>
              <span className="qs-name">{r.label}</span>
              <span className="mono muted qs-path" title={r.path}>{short(r.path)}</span>
              {r.kind === "file" && <span className="muted">{humanBytes(r.size)}</span>}
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
