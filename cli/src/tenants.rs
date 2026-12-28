//! THE ORGANISATIONS OF AN ESTATE KEPT APART (gap X9): with the setting
//! `asum.tenants.separate` on, every organisation of the estate (`aoex usrm
//! list organisations`) has a store of its own, `tenants/<organisation>/asum.redb`
//! beside the estate's — its assets, relationships, aliases, events and gaps.
//! Which store a command uses is decided by the account behind it: the rules
//! are the fleet's, [`usrl_lib::organisations`].
//!
//! The register belongs to the asset management too: its one switch
//! (`eamp.tenants.separate`) keeps the registers apart as well.
//!
//! TAKING IN ANOTHER STORE (`migrate --source`) reads a file by its path:
//! where organisations are kept apart, only a role across them may.

use usrl_lib::organisations::Organisations;

use crate::{accounts, msg};

/// This family's organisations: its two settings, its message catalogue.
pub static ORGANISATIONS: Organisations = Organisations::new(accounts::GATE, "AO_ASUM_TENANTS_SEPARATE", "AO_ASUM_TENANTS_ACROSS_ROLES", msg).with_the_suite();
