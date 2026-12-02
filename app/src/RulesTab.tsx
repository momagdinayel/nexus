import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useShort } from "./InfoContext";
import type { MonitorStatus, Rule, RulePlan, RulesState } from "./types";
import { asRulesState } from "./v3";

const human = (n: number) => {
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${n.toFixed(i ? 1 : 0)} ${u[i]}`;
};

const blank = (): Rule => ({
  name: "", enabled: true, watch: "~/Downloads", extensions: [], name_contains: [],
  older_than_days: null, min_size_mb: null, move_to: "",
});

/** A watcher status with every list present, whatever the backend sent. */
const sane = (m: unknown): MonitorStatus | null =>
  m && typeof m === "object"
    ? { pending: 0, pending_bytes: 0, checks: 0, ...(m as object), watching: Array.isArray((m as MonitorStatus).watching) ? (m as MonitorStatus).watching : [], problems: Array.isArray((m as MonitorStatus).problems) ? (m as MonitorStatus).problems : [] } as MonitorStatus
    : null;

const words = (s: string) => s.split(/[,\s]+/).map((x) => x.trim().replace(/^\./, "")).filter(Boolean);

function hasCondition(r: Rule) {
  return r.extensions.length > 0 || r.name_contains.length > 0 || r.older_than_days !== null || r.min_size_mb !== null;
}

export function RulesTab({ onChanged }: { onChanged: () => void }) {
  const short = useShort();
  const [state, setState] = useState<RulesState>({ rules: [], error: null });
  const [editing, setEditing] = useState<{ index: number | null; rule: Rule } | null>(null);
  const [plan, setPlan] = useState<RulePlan | null>(null);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);

  const [mon, setMon] = useState<MonitorStatus | null>(null);
  const [login, setLogin] = useState<boolean | null>(null);

  async function load() {
    try { setState(asRulesState<Rule>(await invoke("rules_get"))); }
    catch (e) { setErr(`Could not read your rules: ${String(e instanceof Error ? e.message : e).replace(/^Error:\s*/, "")}`); }
  }
  useEffect(() => {
    load();
    invoke("monitor_status").then((m) => setMon(sane(m))).catch(() => {});
    invoke("autostart_get").then((v) => setLogin(typeof v === "boolean" ? v : null)).catch(() => setLogin(null));
    // Live updates pushed by the background monitor.
    const un = listen<MonitorStatus>("nexus:monitor", (e) => setMon(sane(e.payload)));
    return () => { un.then((f) => f()); };
  }, []);

  async function persist(rules: Rule[]) {
    setErr(null);
    try { await invoke("rules_save", { rules }); await load(); setPlan(null); invoke("monitor_refresh").catch(() => {}); }
    catch (e) { setErr(String(e)); }
  }

  async function preview() {
    setBusy(true); setErr(null); setMsg(null);
    try { setPlan(await invoke<RulePlan>("rules_preview")); }
    catch (e) { setErr(String(e)); }
    finally { setBusy(false); }
  }

  async function apply() {
    setBusy(true); setErr(null);
    try {
      const r = await invoke<{ moved: number; failed: { path: string; reason: string }[] }>("rules_apply");
      setMsg(`Moved ${r.moved} file(s).${r.failed.length ? ` ${r.failed.length} failed.` : ""} You can undo this in History.`);
      setPlan(null); onChanged(); invoke("monitor_refresh").catch(() => {});
    } catch (e) { setErr(String(e)); }
    finally { setBusy(false); }
  }

  const draft = editing?.rule;
  const [extText, setExtText] = useState("");
  const [nameText, setNameText] = useState("");
  const open = (index: number | null, rule: Rule) => {
    setExtText(rule.extensions.join(", "));
    setNameText(rule.name_contains.join(", "));
    setEditing({ index, rule });
  };
  const draftProblems: string[] = [];
  if (draft) {
    if (!draft.name.trim()) draftProblems.push("Give the rule a name.");
    if (!hasCondition(draft)) draftProblems.push("Add at least one condition (file type, words in the name, age or size). A rule that matches every file is not allowed.");
    if (!draft.watch.trim() || !draft.move_to.trim()) draftProblems.push("Choose the folder to watch and where files go.");
    if (draft.watch.trim() && draft.watch.trim() === draft.move_to.trim()) draftProblems.push("The two folders must be different.");
  }
  const set = (patch: Partial<Rule>) => editing && setEditing({ ...editing, rule: { ...editing.rule, ...patch } });

  return (
    <div>
      <p className="muted">
        A rule moves matching files from one folder to another. It only looks at files directly in the watched folder (not inside project folders),
        never overwrites anything, and never deletes. You always preview first, and every run can be undone in History.
      </p>

      <div className="monitor" role="status">
        <span className={mon && mon.pending > 0 ? "dot on" : "dot"} />
        {mon === null ? "Checking…"
          : mon.problems.length ? `Watcher: ${mon.problems[0]}`
          : mon.watching.length === 0 ? "Watcher is idle: turn on a rule to start watching a folder."
          : mon.pending === 0 ? `Watching ${mon.watching.length} folder(s). Nothing to organize.`
          : `${mon.pending} file(s) waiting to be organized. Press Preview to review them.`}
        <label className="toggle login">
          <input type="checkbox" checked={!!login} disabled={login === null}
            onChange={async (e) => { try { { const v = await invoke("autostart_set", { enabled: e.target.checked }); setLogin(typeof v === "boolean" ? v : null); }; } catch (x) { setErr(String(x)); } }} />
          Start NEXUS at login (stays in the menu bar)
        </label>
      </div>
      <p className="muted">The watcher only tells you; it never moves a file by itself.</p>

      {state.error && <p className="error" role="alert">Your rules file has a problem and was not loaded: {state.error}</p>}
      {err && <p className="error" role="alert">{err}</p>}
      {msg && <p className="ok" role="status">{msg}</p>}

      <div className="row">
        <button onClick={() => open(null, blank())}>New rule…</button>
        {state.rules.length === 0 && !state.error && (
          <button onClick={async () => { setState(asRulesState<Rule>(await invoke("rules_add_examples"))); }}>Add example rules</button>
        )}
        <button className="primary" onClick={preview} disabled={busy || !state.rules.some((r) => r.enabled)}>
          {busy ? "Working…" : "Preview what would move"}
        </button>
      </div>
      {!state.rules.some((r) => r.enabled) && state.rules.length > 0 && <p className="muted">All rules are off. Turn one on to preview it.</p>}

      {state.rules.map((r, i) => (
        <div className="card" key={`${r.name}-${i}`}>
          <div className="card-h">
            <label className="toggle">
              <input type="checkbox" checked={r.enabled} onChange={(e) => persist(state.rules.map((x, j) => (j === i ? { ...x, enabled: e.target.checked } : x)))} />
              {r.name}
            </label>
            <button className="link" onClick={() => open(i, { ...r })}>Edit</button>
            <button className="link" onClick={() => persist(state.rules.filter((_, j) => j !== i))}>Remove</button>
          </div>
          <div className="mono path">{r.watch} → {r.move_to}</div>
          <div className="muted">
            {[
              r.extensions.length ? `types: ${r.extensions.join(", ")}` : "",
              r.name_contains.length ? `name has: ${r.name_contains.join(" + ")}` : "",
              r.older_than_days !== null ? `older than ${r.older_than_days} days` : "",
              r.min_size_mb !== null ? `at least ${r.min_size_mb} MB` : "",
            ].filter(Boolean).join(" · ")}
          </div>
        </div>
      ))}

      {plan && (
        <div className="card">
          <div className="card-h">Preview: {plan.moves.length} file(s), {human(plan.total_bytes)}. Nothing has moved yet.</div>
          {plan.rule_errors.map((e) => <div key={e} className="warn">{e}</div>)}
          {plan.moves.map((m) => (
            <div key={m.from} className="mono path" title={`${m.from} → ${m.to}`}>[{m.rule}] {short(m.from)} → {short(m.to)}</div>
          ))}
          {plan.skipped.map((s) => <div key={s.path} className="mono path warn" title={s.path}>Skipped {short(s.path)}: {s.reason}</div>)}
          {plan.moves.length === 0 && plan.rule_errors.length === 0 && <p className="muted">Nothing matches right now.</p>}
          <div className="row end">
            <button onClick={() => setPlan(null)}>Cancel</button>
            <button className="primary" onClick={apply} disabled={busy || plan.moves.length === 0 || plan.rule_errors.length > 0}>
              {busy ? "Moving…" : `Move ${plan.moves.length} file(s)`}
            </button>
          </div>
        </div>
      )}

      {editing && draft && (
        <div className="modal-bg" role="dialog" aria-modal="true" aria-label="Edit rule">
          <div className="modal">
            <h2>{editing.index === null ? "New rule" : "Edit rule"}</h2>
            <label className="field">Name<input value={draft.name} onChange={(e) => set({ name: e.target.value })} placeholder="Postman collections" /></label>
            <label className="field">Watch this folder<input value={draft.watch} onChange={(e) => set({ watch: e.target.value })} placeholder="~/Downloads" /></label>
            <label className="field">Move files to<input value={draft.move_to} onChange={(e) => set({ move_to: e.target.value })} placeholder="~/Work/ACA/Postman" /></label>
            <p className="muted">Conditions (all that you fill in must match):</p>
            <label className="field">File types<input value={extText} onChange={(e) => { setExtText(e.target.value); set({ extensions: words(e.target.value) }); }} placeholder="pdf, docx" /></label>
            <label className="field">Words in the name<input value={nameText} onChange={(e) => { setNameText(e.target.value); set({ name_contains: words(e.target.value) }); }} placeholder="postman, invoice" /></label>
            <label className="field">Older than (days)<input type="number" min={0} value={draft.older_than_days ?? ""} onChange={(e) => set({ older_than_days: e.target.value === "" ? null : Math.max(0, Number(e.target.value)) })} /></label>
            <label className="field">At least (MB)<input type="number" min={0} value={draft.min_size_mb ?? ""} onChange={(e) => set({ min_size_mb: e.target.value === "" ? null : Math.max(0, Number(e.target.value)) })} /></label>
            {draftProblems.map((p) => <p key={p} className="warn">{p}</p>)}
            <div className="row end">
              <button onClick={() => setEditing(null)}>Cancel</button>
              <button className="primary" disabled={draftProblems.length > 0}
                onClick={async () => {
                  const rules = [...state.rules];
                  if (editing.index === null) rules.push(draft); else rules[editing.index] = draft;
                  setEditing(null); await persist(rules);
                }}>Save</button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
