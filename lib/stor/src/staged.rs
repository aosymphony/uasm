//! A staging overlay over a [`KvStore`]: every write of one ingest call
//! lands here first, and [`StagedKv::commit`] applies the whole set in
//! ONE backend write transaction.
//!
//! The facet stores (the CMDB, the register, the graph) write through
//! the plain `KvStore` surface. Opening them over this overlay instead
//! of the backend makes an ingest all-or-nothing without touching
//! them: reads see the call's own staged writes (gets AND scans), the
//! backend sees nothing until the commit, and a failure anywhere in
//! the call simply drops the overlay. A transaction a facet store opens
//! INSIDE the call joins it: committed, its writes are the call's; they
//! reach the backend with the whole call or not at all.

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
    staged: Arc<Mutex<Staged>>,
    /// what a joined transaction compared with the BACKEND's value: compared
    /// again inside the one write transaction of the commit
    compared: Arc<Mutex<Staged>>,
}

impl StagedKv {
    pub fn new(base: Arc<dyn KvStore>) -> Self {
        Self { base, staged: Arc::default(), compared: Arc::default() }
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
        let mut compared = std::mem::take(&mut *self.compared.lock());
        if staged.is_empty() {
            return Ok(());
        }
        let mut txn = self.base.begin_rw().await?;
        for (at, value) in staged {
            let expected = compared.remove(&at);
            if let Err(e) = write(txn.as_mut(), &at, value, expected).await {
                let _ = txn.rollback().await;
                return Err(e);
            }
        }
        txn.commit().await
    }

    /// A transaction INSIDE the call: its writes join the call's when it is
    /// committed, and reach the backend with them or not at all.
    fn joined(&self) -> JoinedTxn {
        let under = StagedKv { base: self.base.clone(), staged: self.staged.clone(), compared: self.compared.clone() };
        JoinedTxn { under, own: Staged::new(), compared: Staged::new() }
    }
}

/// One staged write into the backend's transaction; `expected` = the value a
/// joined transaction compared, which must still be the backend's.
async fn write(txn: &mut dyn WriteTxn, (cf, key): &(String, Vec<u8>), value: Option<Vec<u8>>, expected: Option<Option<Vec<u8>>>) -> KvResult<()> {
    let cf = ColumnFamily::new(cf.clone());
    if let Some(expected) = expected {
        if !txn.compare_and_put(&cf, key, expected.as_deref(), value.as_deref().unwrap_or_default()).await? {
            return Err(KvError::TxnConflict);
        }
    }
    match value {
        Some(v) => txn.put(&cf, key, &v).await,
        None => txn.delete(&cf, key).await,
    }
}

/// A transaction joined to the call: nothing of it is in the call before its
/// commit, and nothing after its rollback.
struct JoinedTxn {
    under: StagedKv,
    own: Staged,
    /// what `compare_and_put` found in the call, not in this transaction
    compared: Staged,
}

#[async_trait]
impl ReadTxn for JoinedTxn {
    async fn get(&self, cf: &ColumnFamily, key: &[u8]) -> KvResult<Option<Bytes>> {
        match self.own.get(&(cf.name.clone(), key.to_vec())) {
            Some(v) => Ok(v.clone().map(Bytes::from)),
            None => self.under.get(cf, key).await,
        }
    }

    async fn scan(&self, cf: &ColumnFamily, range: ScanRange) -> KvResult<Vec<(Bytes, Bytes)>> {
        let rows = self.under.scan(cf, whole(&range)).await?;
        Ok(over(rows, &self.own, cf, &range))
    }

    async fn rollback(self: Box<Self>) -> KvResult<()> {
        Ok(())
    }
}

#[async_trait]
impl WriteTxn for JoinedTxn {
    async fn put(&mut self, cf: &ColumnFamily, key: &[u8], value: &[u8]) -> KvResult<()> {
        self.own.insert((cf.name.clone(), key.to_vec()), Some(value.to_vec()));
        Ok(())
    }

    async fn delete(&mut self, cf: &ColumnFamily, key: &[u8]) -> KvResult<()> {
        self.own.insert((cf.name.clone(), key.to_vec()), None);
        Ok(())
    }

    async fn delete_range(&mut self, cf: &ColumnFamily, start: &[u8], end: &[u8]) -> KvResult<()> {
        let range = ScanRange { start: Some(start.to_vec()), end: Some(end.to_vec()), ..ScanRange::all() };
        for (k, _) in self.scan(cf, range).await? {
            self.own.insert((cf.name.clone(), k.to_vec()), None);
        }
        Ok(())
    }

    async fn compare_and_put(&mut self, cf: &ColumnFamily, key: &[u8], expected: Option<&[u8]>, new_value: &[u8]) -> KvResult<bool> {
        if self.get(cf, key).await?.as_deref() != expected {
            return Ok(false);
        }
        let at = (cf.name.clone(), key.to_vec());
        if !self.own.contains_key(&at) {
            self.compared.insert(at.clone(), expected.map(<[u8]>::to_vec));
        }
        self.own.insert(at, Some(new_value.to_vec()));
        Ok(true)
    }

    async fn commit(self: Box<Self>) -> KvResult<()> {
        let mut stored = Staged::new();
        for at in self.compared.keys() {
            let v = self.under.base.get(&ColumnFamily::new(at.0.clone()), &at.1).await?;
            stored.insert(at.clone(), v.map(|v| v.to_vec()));
        }
        // compared and joined under one lock: all of it, or nothing
        let mut staged = self.under.staged.lock();
        if self.compared.iter().any(|(at, expected)| staged.get(at).unwrap_or(&stored[at]) != expected) {
            return Err(KvError::TxnConflict);
        }
        let mut outer = self.under.compared.lock();
        for (at, expected) in self.compared {
            // a value the call itself wrote is no matter of the backend
            if !staged.contains_key(&at) {
                outer.insert(at, expected);
            }
        }
        staged.extend(self.own);
        Ok(())
    }
}

/// `range` without its limit, forward: the limit is for the merged rows.
fn whole(range: &ScanRange) -> ScanRange {
    ScanRange { limit: 0, direction: Direction::Forward, ..range.clone() }
}

/// The rows of `cf` in `range`: `rows` from below, `staged` on top.
fn over(rows: Vec<(Bytes, Bytes)>, staged: &Staged, cf: &ColumnFamily, range: &ScanRange) -> Vec<(Bytes, Bytes)> {
    let mut merged: BTreeMap<Bytes, Bytes> = rows.into_iter().collect();
    // the staged keys are sorted: from the range's first key to its last,
    // not over everything the call has staged
    let first = range.prefix.clone().or_else(|| range.start.clone()).unwrap_or_default();
    for ((c, k), v) in staged.range((cf.name.clone(), first)..) {
        if c != &cf.name || !in_range(range, k) {
            break;
        }
        match v {
            Some(v) => merged.insert(Bytes::copy_from_slice(k), Bytes::copy_from_slice(v)),
            None => merged.remove(k.as_slice()),
        };
    }
    let mut out: Vec<(Bytes, Bytes)> = match range.direction {
        Direction::Forward => merged.into_iter().collect(),
        Direction::Reverse => merged.into_iter().rev().collect(),
    };
    if range.limit > 0 {
        out.truncate(range.limit);
    }
    out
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
        // a watcher hears of the call from the backend, at its commit
        Capabilities { watch: false, ..self.base.capabilities() }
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
        let rows = self.base.scan(cf, whole(&range)).await?;
        Ok(over(rows, &self.staged.lock(), cf, &range))
    }

    async fn begin_ro(&self) -> KvResult<Box<dyn ReadTxn>> {
        Ok(Box::new(self.joined()))
    }

    async fn begin_rw(&self) -> KvResult<Box<dyn WriteTxn>> {
        Ok(Box::new(self.joined()))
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

    fn run(f: impl std::future::Future<Output = ()>) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
    }

    // tests: ingest
    #[test]
    fn the_overlay_keeps_the_contract_of_every_store() {
        run(async {
            let s = Arc::new(StagedKv::new(Arc::new(MockKvStore::new())));
            fndn_kv_stor_prs::conformance::run_strict(s, "staged").await.unwrap();
        });
    }

    // tests: ingest
    #[test]
    fn a_transaction_inside_the_call_lands_with_the_call_or_not_at_all() {
        run(async {
            let base: Arc<dyn KvStore> = Arc::new(MockKvStore::new());
            let a = base.cf("a").unwrap();
            base.put(&a, b"k0", b"base").await.unwrap();
            for committed in [false, true] {
                let s = StagedKv::new(base.clone());
                s.put(&a, b"k1", b"call").await.unwrap();
                let mut t = s.begin_rw().await.unwrap();
                assert_eq!(t.get(&a, b"k1").await.unwrap().as_deref(), Some(&b"call"[..]), "it reads what the call wrote");
                t.put(&a, b"k2", b"inner").await.unwrap();
                t.delete(&a, b"k0").await.unwrap();
                assert_eq!(t.scan(&a, ScanRange::all()).await.unwrap().len(), 2, "k1 and k2");
                assert_eq!(s.len(), 1, "nothing of it is in the call before its commit");
                t.commit().await.unwrap();
                assert_eq!(s.len(), 3);
                assert_eq!(base.scan(&a, ScanRange::all()).await.unwrap().len(), 1, "the backend has nothing before the call's commit");
                if committed {
                    s.commit().await.unwrap();
                }
            }
            let rows = base.scan(&a, ScanRange::all()).await.unwrap();
            assert_eq!(rows.iter().map(|(k, _)| &k[..]).collect::<Vec<_>>(), [b"k1", b"k2"]);
        });
    }

    // tests: ingest
    #[test]
    fn what_a_transaction_compared_must_still_hold_when_the_call_lands() {
        run(async {
            let base: Arc<dyn KvStore> = Arc::new(MockKvStore::new());
            let a = base.cf("a").unwrap();
            let s = StagedKv::new(base.clone());
            s.put(&a, b"other", b"1").await.unwrap();
            let mut t = s.begin_rw().await.unwrap();
            assert!(t.compare_and_put(&a, b"id", None, b"mine").await.unwrap());
            t.commit().await.unwrap();
            base.put(&a, b"id", b"theirs").await.unwrap();
            assert!(matches!(s.commit().await, Err(KvError::TxnConflict)));
            let rows = base.scan(&a, ScanRange::all()).await.unwrap();
            assert_eq!(rows.iter().map(|(k, v)| (&k[..], &v[..])).collect::<Vec<_>>(), [(&b"id"[..], &b"theirs"[..])], "nothing of the call landed");
        });
    }
}
