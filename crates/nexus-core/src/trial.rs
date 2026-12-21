//! Try one rule on its own, even while it is switched off, without moving anything.

use crate::protect::{plan_rules_protected, Protected};
use crate::rules::{list_watched_files, Rule, RulePlan, RuleSet};

/// What this ONE rule would move right now. The rule is treated as switched on for the trial only; the
/// saved rules are not changed, no folder is created and no file is touched.
pub fn try_rule(rule: &Rule, now: i64, prot: &Protected) -> RulePlan {
    let mut on = rule.clone();
    on.enabled = true;
    let set = RuleSet { rules: vec![on] };
    let files = list_watched_files(&set);
    plan_rules_protected(&set, &files, now, prot)
}
