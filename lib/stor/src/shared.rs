//! THE REGISTER AMONG THE NODES: the asset register as records of the store
//! the estate's nodes hold together, where the estate keeps the asset
//! management's data there. It is the fleet's one shared register
//! (`fndn_kv_embedded::shared`): the service desk, the service catalogue and
//! the ICT assets open theirs the same way.

pub use fndn_kv_embedded::shared::SharedKv;
