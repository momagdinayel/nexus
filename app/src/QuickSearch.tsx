import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useShort } from "./InfoContext";
import { cleanQuery, moveIndex, searchable, searchRows, type SearchResult } from "./v2";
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

  useEffect(() => { if (open) { setQ(""); setRes(null); setErr(null); setIdx(0); setTimeout(() => input.current?.focus(), 0); } }, [open]);

  // Search as you type, but only the newest answer is kept (a slow reply must not overwrite a newer one).
  useEffect(() => {
    if (!open) return;
    if (!searchable(q)) { setRes(null); setErr(null); return; }
    const mine = ++seq.current;
    const t = setTimeout(() => {
      invoke<SearchResult>("search", { query: cleanQuery(q) })
        .then((r) => { if (mine === seq.current) { setRes(r); setErr(null); setIdx(0); } })
        .catch((e) => { if (mine === seq.current) { setRes(null); setErr(String(e).replace(/^Error:\s*/, "")); } });
    }, 120);
    return () => clearTimeout(t);
  }, [q, open]);

  const rows = useMemo(() => (res ? searchRows(res, nameOf) : []), [res]);

  async function act(i: number) {
    const r = rows[i];
    if (!r) return;
    try {
      if (r.kind === "project") { onOpenProject(r.path); onClose(); }
      else { await invoke("reveal_known", { path: r.path }); onClose(); }
    } catch (e) { setErr(String(e).replace(/^Error:\s*/, "")); }
  }

  if (!open) return null;
  return (
    <div className="qs-backdrop" onMouseDown={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div className="qs" role="dialog" aria-modal="true" aria-label="Quick search">
        <input
          ref={input} className="qs-input" value={q} placeholder="Find a file or project from your last scan…"
          aria-label="Search" aria-controls="qs-list" aria-activedescendant={rows[idx] ? `qs-${idx}` : undefined}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape") { e.preventDefault(); onClose(); }
            else if (e.key === "ArrowDown") { e.preventDefault(); setIdx((i) => moveIndex(i, 1, rows.length)); }
            else if (e.key === "ArrowUp") { e.preventDefault(); setIdx((i) => moveIndex(i, -1, rows.length)); }
            else if (e.key === "Enter") { e.preventDefault(); act(idx); }
          }}
        />
        <div className="qs-hint muted">Enter: show in folder (a project opens its card) · Esc: close · searches names only</div>
        {err && <p className="warn" role="alert">{err}</p>}
        {searchable(q) && !err && res && rows.length === 0 && <p className="muted">Nothing matches “{cleanQuery(q)}”.</p>}
        <ul id="qs-list" role="listbox" className="qs-list">
          {rows.map((r, i) => (
            <li key={r.kind + r.path} id={`qs-${i}`} role="option" aria-selected={i === idx}
                className={i === idx ? "on" : ""} onMouseMove={() => setIdx(i)} onClick={() => act(i)}>
              <span className="tag">{r.kind === "project" ? "project" : "file"}</span>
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
