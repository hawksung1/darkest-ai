//! The one test-only place (besides the policy's own definition) that
//! switches the opt-in reversible tier (D-083) on. CI exempts exactly this
//! file for that call (security review A5/G10 of PR #86): every other test
//! gets its policy from here, so no other file can turn the tier on.

use super::KindPolicy;

/// A default policy with the reversible tier on or off.
pub(super) fn policy(on: bool) -> KindPolicy {
    KindPolicy::default().with_reversible_auto(on)
}
