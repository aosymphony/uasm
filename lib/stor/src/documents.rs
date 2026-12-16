//! The register's own documents: what is about assets and is no asset's —
//! a contract, a rule set, an end-of-life entry, a service map. One JSON
//! document per kind and id, the id as it was given.

use fndn_kv_stor_prs::ScanRange;
use ifas_entity::AssetResult;
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::{backend, UasmStore};

fn key(kind: &str, id: &str) -> Vec<u8> {
    let mut k = kind.as_bytes().to_vec();
    k.push(0);
    k.extend_from_slice(id.as_bytes());
    k
}

impl UasmStore {
    pub(crate) fn put_document<T: Serialize>(&self, kind: &str, id: &str, doc: &T) -> AssetResult<()> {
        let b = serde_json::to_vec(doc).map_err(backend)?;
        self.wait(self.kv.put(&self.documents, &key(kind, id), &b)).map_err(backend)
    }

    pub(crate) fn document<T: DeserializeOwned>(&self, kind: &str, id: &str) -> AssetResult<Option<T>> {
        match self.wait(self.kv.get(&self.documents, &key(kind, id))).map_err(backend)? {
            Some(b) => Ok(Some(serde_json::from_slice(&b).map_err(backend)?)),
            None => Ok(None),
        }
    }

    pub(crate) fn delete_document(&self, kind: &str, id: &str) -> AssetResult<()> {
        self.wait(self.kv.delete(&self.documents, &key(kind, id))).map_err(backend)
    }

    /// Every document of a kind, by id.
    pub(crate) fn documents_of<T: DeserializeOwned>(&self, kind: &str) -> AssetResult<Vec<T>> {
        let rows = self.wait(self.kv.scan(&self.documents, ScanRange::prefix(key(kind, "")))).map_err(backend)?;
        rows.iter().map(|(_, v)| serde_json::from_slice(v).map_err(backend)).collect()
    }
}
