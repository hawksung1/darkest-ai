//! The one test-only place in dd-act that switches the opt-in reversible
//! tier (D-083) on. CI exempts exactly this file for that call (security
//! review A5/G10 of PR #86): the plan corpus test takes its policy from
//! here.

/// The default policy with the reversible tier on.
pub(crate) fn policy_on() -> dd_ui::control::KindPolicy {
    dd_ui::control::KindPolicy::default().with_reversible_auto(true)
}
