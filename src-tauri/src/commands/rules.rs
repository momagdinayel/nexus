use crate::prelude::*;

#[derive(Serialize)]
pub(crate) struct RulesState {
    pub(crate) rules: Vec<Rule>,
    /// Set when rules.json exists but is broken; the UI shows it instead of "no rules".
    pub(crate) error: Option<String>,
}

#[tauri::command]
pub(crate) fn rules_get() -> RulesState {
    match load_rules(&rules_path()) {
        Ok(set) => RulesState { rules: set.rules, error: None },
        Err(e) => RulesState { rules: vec![], error: Some(e) },
    }
}

/// Replaces the whole rule list. Validation of what a rule may do happens at planning time.
#[tauri::command]
pub(crate) fn rules_save(rules: Vec<Rule>) -> Result<(), String> {
    save_rules(&rules_path(), &RuleSet { rules })
}

/// Adds the (disabled) starter rules. Never overwrites existing rules.
#[tauri::command]
pub(crate) fn rules_add_examples() -> Result<RulesState, String> {
    let mut set = load_rules(&rules_path())?;
    for r in example_rules().rules {
        if !set.rules.iter().any(|x| x.name == r.name) {
            set.rules.push(r);
        }
    }
    save_rules(&rules_path(), &set)?;
    Ok(RulesState { rules: set.rules, error: None })
}

/// Reads the saved rules and plans from a fresh scan of the watched folders. The UI never
/// supplies a plan or a file list, so it cannot ask for anything the rules do not allow.
pub(crate) fn plan_from_disk() -> Result<RulePlan, String> {
    let set = load_rules(&rules_path())?;
    let files = list_watched_files(&set);
    Ok(plan_rules_protected(&set, &files, now_unix(), &try_load_protected(&protected_path())?))
}

#[tauri::command]
pub(crate) async fn rules_preview() -> Result<RulePlan, String> {
    tauri::async_runtime::spawn_blocking(plan_from_disk).await.map_err(|e| e.to_string())?
}

/// Applies a FRESH plan (re-planned now, not the one the user previewed), so a stale
/// preview can never move files that changed since. Refuses while any rule has problems.
#[tauri::command]
pub(crate) async fn rules_apply() -> Result<ExecResult, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let plan = plan_from_disk()?;
        if !plan.rule_errors.is_empty() {
            return Err(format!("Fix the rule problems first: {}", plan.rule_errors.join("; ")));
        }
        if plan.moves.is_empty() {
            return Err("Nothing to move.".to_string());
        }
        execute_rule_plan(&plan, &archive_root())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn packs_list() -> Vec<PackInfo> {
    list_packs()
}

/// Add a pack's rules, switched OFF. Nothing moves until the user reviews the preview and
/// switches a rule on.
#[tauri::command]
pub(crate) fn packs_add(id: String) -> Result<RulesState, String> {
    let mut set = load_rules(&rules_path())?;
    add_pack(&mut set, &id).ok_or_else(|| "Unknown rule pack.".to_string())?;
    save_rules(&rules_path(), &set)?;
    Ok(RulesState { rules: set.rules, error: None })
}

/// The Downloads tidy-up: the installers, documents and big-files packs together (all off).
#[tauri::command]
pub(crate) fn downloads_tidyup_add() -> Result<RulesState, String> {
    let mut set = load_rules(&rules_path())?;
    for id in downloads_pack_ids() {
        add_pack(&mut set, id);
    }
    save_rules(&rules_path(), &set)?;
    Ok(RulesState { rules: set.rules, error: None })
}
