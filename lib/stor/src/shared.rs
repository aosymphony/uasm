//! THE REGISTER AMONG THE NODES: the asset register as records of the store
//! the estate's nodes hold together (`fndn_prim::shared::kv`), where the
//! estate keeps the asset management's data there. It behaves as the register
//! file does: one process has it open at a time, and a change lands whole.

use async_trait::async_trait;
use bytes::Bytes;
use fndn_kv_stor_prs::{Capabilities, ColumnFamily, Direction, KvError, KvEvent, KvResult, KvStore, ReadTxn, ScanRange, WriteTxn};
use fndn_prim::shared::kv::{Change, Kv};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

type Staged = BTreeMap<(String, Vec<u8>), Option<Vec<u8>>>;

fn io(e: std::io::Error) -> KvError {
    KvError::Io(e.to_string())
}

/// The register at a path of the shared store.
pub struct SharedKv {
    kv: Arc<Kv>,
}

impl SharedKv {
    pub fn open(path: &Path) -> std::io::Result<Arc<SharedKv>> {
        let name = fndn_prim::shared::name_of(path).ok_or_else(|| std::io::Error::other(format!("{} is no register of the shared store", path.display())))?;
        Ok(Arc::new(SharedKv { kv: Arc::new(Kv::open(&name)?) }))
    }

    fn txn(&self) -> Txn {
        Txn { kv: self.kv.clone(), staged: Staged::new() }
    }
}

/// The rows of `cf` in `range`, with what is `staged` on top.
fn scan(kv: &Kv, staged: &Staged, cf: &ColumnFamily, range: &ScanRange) -> KvResult<Vec<(Bytes, Bytes)>> {
    let table = kv.table(&cf.name).map_err(io)?;
    // from where the range begins
    let from = range.prefix.as_ref().or(range.start.as_ref()).cloned().unwrap_or_default();
    let within = |k: &[u8]| match &range.prefix {
        Some(p) => k.starts_with(p),
        None => range.end.as_ref().is_none_or(|e| k < e.as_slice()),
    };
    let mut rows: BTreeMap<&[u8], &[u8]> = table.range(from.clone()..).take_while(|(k, _)| within(k)).map(|(k, v)| (k.as_slice(), v.as_slice())).collect();
    for ((_, k), v) in staged.range((cf.name.clone(), from)..).take_while(|((c, k), _)| *c == cf.name && within(k)) {
        match v {
            Some(v) => rows.insert(k, v),
            None => rows.remove(k.as_slice()),
        };
    }
    let row = |(k, v): (&[u8], &[u8])| (Bytes::copy_from_slice(k), Bytes::copy_from_slice(v));
    let most = if range.limit == 0 { usize::MAX } else { range.limit };
    Ok(match range.direction {
        Direction::Forward => rows.into_iter().take(most).map(row).collect(),
        Direction::Reverse => rows.into_iter().rev().take(most).map(row).collect(),
    })
}

fn get(kv: &Kv, staged: &Staged, cf: &ColumnFamily, key: &[u8]) -> KvResult<Option<Bytes>> {
    if let Some(v) = staged.get(&(cf.name.clone(), key.to_vec())) {
        return Ok(v.clone().map(Bytes::from));
    }
    Ok(kv.table(&cf.name).map_err(io)?.get(key).map(|v| Bytes::copy_from_slice(v)))
}

fn commit(kv: &Kv, staged: Staged) -> KvResult<()> {
    let changes: Vec<Change> = staged.into_iter().map(|((table, key), value)| Change { table, key, value }).collect();
    kv.commit(&changes).map_err(io)
}

struct Txn {
    kv: Arc<Kv>,
    staged: Staged,
}

#[async_trait]
impl ReadTxn for Txn {
    async fn get(&self, cf: &ColumnFamily, key: &[u8]) -> KvResult<Option<Bytes>> {
        get(&self.kv, &self.staged, cf, key)
    }
    async fn scan(&self, cf: &ColumnFamily, range: ScanRange) -> KvResult<Vec<(Bytes, Bytes)>> {
        scan(&self.kv, &self.staged, cf, &range)
    }
    async fn rollback(self: Box<Self>) -> KvResult<()> {
        Ok(())
    }
}

#[async_trait]
impl WriteTxn for Txn {
    async fn put(&mut self, cf: &ColumnFamily, key: &[u8], value: &[u8]) -> KvResult<()> {
        self.staged.insert((cf.name.clone(), key.to_vec()), Some(value.to_vec()));
        Ok(())
    }
    async fn delete(&mut self, cf: &ColumnFamily, key: &[u8]) -> KvResult<()> {
        self.staged.insert((cf.name.clone(), key.to_vec()), None);
        Ok(())
    }
    async fn delete_range(&mut self, cf: &ColumnFamily, start: &[u8], end: &[u8]) -> KvResult<()> {
        let range = ScanRange { start: Some(start.to_vec()), end: Some(end.to_vec()), ..ScanRange::all() };
        for (k, _) in scan(&self.kv, &self.staged, cf, &range)? {
            self.staged.insert((cf.name.clone(), k.to_vec()), None);
        }
        Ok(())
    }
    async fn compare_and_put(&mut self, cf: &ColumnFamily, key: &[u8], expected: Option<&[u8]>, new_value: &[u8]) -> KvResult<bool> {
        if get(&self.kv, &self.staged, cf, key)?.as_deref() != expected {
            return Ok(false);
        }
        self.put(cf, key, new_value).await?;
        Ok(true)
    }
    async fn commit(self: Box<Self>) -> KvResult<()> {
        commit(&self.kv, self.staged)
    }
}

#[async_trait]
impl KvStore for SharedKv {
    fn backend_name(&self) -> &str {
        "shared"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { transactions: true, delete_range: false, snapshots: false, watch: false, raft: true, distributed: true }
    }
    fn cf(&self, name: &str) -> KvResult<ColumnFamily> {
        Ok(ColumnFamily::new(name))
    }
    async fn list_cfs(&self) -> KvResult<Vec<String>> {
        self.kv.table_names().map_err(io)
    }
    async fn get(&self, cf: &ColumnFamily, key: &[u8]) -> KvResult<Option<Bytes>> {
        get(&self.kv, &Staged::new(), cf, key)
    }
    async fn put(&self, cf: &ColumnFamily, key: &[u8], value: &[u8]) -> KvResult<()> {
        commit(&self.kv, Staged::from([((cf.name.clone(), key.to_vec()), Some(value.to_vec()))]))
    }
    async fn delete(&self, cf: &ColumnFamily, key: &[u8]) -> KvResult<()> {
        commit(&self.kv, Staged::from([((cf.name.clone(), key.to_vec()), None)]))
    }
    async fn scan(&self, cf: &ColumnFamily, range: ScanRange) -> KvResult<Vec<(Bytes, Bytes)>> {
        scan(&self.kv, &Staged::new(), cf, &range)
    }
    async fn begin_ro(&self) -> KvResult<Box<dyn ReadTxn>> {
        Ok(Box::new(self.txn()))
    }
    async fn begin_rw(&self) -> KvResult<Box<dyn WriteTxn>> {
        Ok(Box::new(self.txn()))
    }
    async fn watch(&self, _cf: &ColumnFamily, _key_prefix: &[u8], _since_seq: Option<u64>) -> KvResult<tokio::sync::mpsc::Receiver<KvEvent>> {
        Err(KvError::Unsupported("watch on the shared register"))
    }
    async fn flush(&self) -> KvResult<()> {
        Ok(())
    }
    async fn close(self: Arc<Self>) -> KvResult<()> {
        Ok(())
    }
}
