//! A staging overlay over a [`KvStore`]: every write of one ingest call
//! lands here first, and [`StagedKv::commit`] applies the whole set in
//! ONE backend write transaction.
//!
//! The facet stores (the CMDB, the register, the graph) write through
//! the plain `KvStore` surface. Opening them over this overlay instead
//! of the backend makes an ingest all-or-nothing without touching
//! them: reads see the call's own staged writes (gets AND scans), the
//! backend sees nothing until the commit, and a failure anywhere in
//! the call simply drops the overlay.

use async_trait::async_trait;
use bytes::Bytes;
use fndn_kv_stor_prs::{
    Capabilities, ColumnFamily, Direction, KvError, KvEvent, KvResult, KvStore, ReadTxn,
    ScanRange, WriteTxn,
};
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The final staged state of one key: `Some` = put, `None` = delete.
type Staged = BTreeMap<(String, Vec<u8>), Option<Vec<u8>>>;

/// Writes buffered in memory over a backend that only reads.
pub struct StagedKv {
    base: Arc<dyn KvStore>,
    staged: Mutex<Staged>,
}

impl StagedKv {
    pub fn new(base: Arc<dyn KvStore>) -> Self {
        Self { base, staged: Mutex::new(BTreeMap::new()) }
    }

    /// How many keys the call would write (puts + deletes).
    pub fn len(&self) -> usize {
        self.staged.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.staged.lock().is_empty()
    }

    /// Apply every staged write to the backend in one write
    /// transaction — all of them land, or none does.
    pub async fn commit(&self) -> KvResult<()> {
        let staged = std::mem::take(&mut *self.staged.lock());
        if staged.is_empty() {
            return Ok(());
        }
        let mut txn = self.base.begin_rw().await?;
        for ((cf, key), value) in staged {
            let cf = ColumnFamily::new(cf);
            let r = match value {
                Some(v) => txn.put(&cf, &key, &v).await,
                None => txn.delete(&cf, &key).await,
            };
            if let Err(e) = r {
                let _ = txn.rollback().await;
                return Err(e);
            }
        }
        txn.commit().await
    }
}

fn in_range(range: &ScanRange, k: &[u8]) -> bool {
    if let Some(p) = &range.prefix {
        return k.starts_with(p);
    }
    if let Some(lo) = &range.start {
        if k < lo.as_slice() {
            return false;
        }
    }
    if let Some(hi) = &range.end {
        if k >= hi.as_slice() {
            return false;
        }
    }
    true
}

#[async_trait]
impl KvStore for StagedKv {
    fn backend_name(&self) -> &str {
        "staged"
    }

    fn capabilities(&self) -> Capabilities {
        self.base.capabilities()
    }

    fn cf(&self, name: &str) -> KvResult<ColumnFamily> {
        self.base.cf(name)
    }

    async fn list_cfs(&self) -> KvResult<Vec<String>> {
        self.base.list_cfs().await
    }

    async fn get(&self, cf: &ColumnFamily, key: &[u8]) -> KvResult<Option<Bytes>> {
        if let Some(v) = self.staged.lock().get(&(cf.name.clone(), key.to_vec())) {
            return Ok(v.clone().map(Bytes::from));
        }
        self.base.get(cf, key).await
    }

    async fn put(&self, cf: &ColumnFamily, key: &[u8], value: &[u8]) -> KvResult<()> {
        self.staged.lock().insert((cf.name.clone(), key.to_vec()), Some(value.to_vec()));
        Ok(())
    }

    async fn delete(&self, cf: &ColumnFamily, key: &[u8]) -> KvResult<()> {
        self.staged.lock().insert((cf.name.clone(), key.to_vec()), None);
        Ok(())
    }

    async fn scan(&self, cf: &ColumnFamily, range: ScanRange) -> KvResult<Vec<(Bytes, Bytes)>> {
        // The backend's rows in range (unlimited — the limit applies to
        // the merged view), then the staged writes on top.
        let mut unlimited = range.clone();
        unlimited.limit = 0;
        unlimited.direction = Direction::Forward;
        let mut merged: BTreeMap<Vec<u8>, Vec<u8>> = self
            .base
            .scan(cf, unlimited)
            .await?
            .into_iter()
            .map(|(k, v)| (k.to_vec(), v.to_vec()))
            .collect();
        // the staged keys are sorted: from the range's first key to its last,
        // not over everything the call has staged
        let first = range.prefix.clone().or_else(|| range.start.clone()).unwrap_or_default();
        let staged = self.staged.lock();
        for ((c, k), v) in staged.range((cf.name.clone(), first)..) {
            if c != &cf.name || !in_range(&range, k) {
                break;
            }
            match v {
                Some(v) => {
                    merged.insert(k.clone(), v.clone());
                }
                None => {
                    merged.remove(k);
                }
            }
        }
        let rows = merged.into_iter().map(|(k, v)| (Bytes::from(k), Bytes::from(v)));
        let mut out: Vec<(Bytes, Bytes)> = match range.direction {
            Direction::Forward => rows.collect(),
            Direction::Reverse => rows.rev().collect(),
        };
        if range.limit > 0 {
            out.truncate(range.limit);
        }
        Ok(out)
    }

    async fn begin_ro(&self) -> KvResult<Box<dyn ReadTxn>> {
        Err(KvError::Unsupported("nested transaction on a staged ingest"))
    }

    async fn begin_rw(&self) -> KvResult<Box<dyn WriteTxn>> {
        Err(KvError::Unsupported("nested transaction on a staged ingest"))
    }

    async fn watch(
        &self,
        _cf: &ColumnFamily,
        _key_prefix: &[u8],
        _since_seq: Option<u64>,
    ) -> KvResult<tokio::sync::mpsc::Receiver<KvEvent>> {
        Err(KvError::Unsupported("watch on a staged ingest"))
    }

    async fn flush(&self) -> KvResult<()> {
        Ok(())
    }

    async fn close(self: Arc<Self>) -> KvResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fndn_kv_stor_prs::mock::MockKvStore;

    // tests: ingest
    #[test]
    fn a_scan_sees_the_staged_rows_of_its_range_and_no_other() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let base: Arc<dyn KvStore> = Arc::new(MockKvStore::new());
            let (a, b) = (base.cf("a").unwrap(), base.cf("b").unwrap());
            base.put(&a, b"k1", b"base").await.unwrap();
            base.put(&a, b"k3", b"base").await.unwrap();
            let s = StagedKv::new(base);
            // before, in and after the range, and the same keys in the next family
            for k in ["a0", "k0", "k2", "k9", "z"] {
                s.put(&a, k.as_bytes(), b"staged").await.unwrap();
                s.put(&b, k.as_bytes(), b"other").await.unwrap();
            }
            s.delete(&a, b"k3").await.unwrap();
            let keys = |rows: Vec<(Bytes, Bytes)>| rows.iter().map(|(k, _)| String::from_utf8_lossy(k).into_owned()).collect::<Vec<_>>();
            assert_eq!(keys(s.scan(&a, ScanRange::prefix(b"k".to_vec())).await.unwrap()), ["k0", "k1", "k2", "k9"]);
            assert_eq!(keys(s.scan(&a, ScanRange::all()).await.unwrap()), ["a0", "k0", "k1", "k2", "k9", "z"]);
            assert_eq!(keys(s.scan(&b, ScanRange::prefix(b"k".to_vec())).await.unwrap()), ["k0", "k2", "k9"]);
            let mut r = ScanRange::all();
            r.start = Some(b"k1".to_vec());
            r.end = Some(b"k9".to_vec());
            assert_eq!(keys(s.scan(&a, r).await.unwrap()), ["k1", "k2"], "the end is not in the range");
        });
    }
}
