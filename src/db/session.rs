//! Session manager (Plan 3-c): several DB tabs at once, active tab, stats cache.

use super::facade::DbHandle;

#[derive(Default)]
pub struct SessionManager {
    pub dbs: Vec<DbHandle>,
    pub active: usize,
    pub stats_cache: Vec<Option<String>>,
}

impl SessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open(&mut self, handle: DbHandle) -> usize {
        self.dbs.push(handle);
        self.stats_cache.push(None);
        self.active = self.dbs.len() - 1;
        self.active
    }

    /// Connect without stacking tabs (Round 32): if the same address is already open, the
    /// existing tab is activated. Returns: `(index, newly created)`. Previously every click on
    /// "Connect" created another tab for the same URL (in the report: four identical tabs).
    pub fn open_or_activate(&mut self, handle: DbHandle) -> (usize, bool) {
        if let Some(i) = self.dbs.iter().position(|d| same_tab(d, &handle)) {
            self.active = i;
            return (i, false);
        }
        (self.open(handle), true)
    }

    pub fn active_idx(&self) -> usize {
        self.active
    }

    pub fn active(&self) -> Option<&DbHandle> {
        self.dbs.get(self.active)
    }

    pub fn set_active(&mut self, idx: usize) {
        if idx < self.dbs.len() {
            self.active = idx;
        }
    }

    pub fn close(&mut self, idx: usize) {
        if idx < self.dbs.len() {
            self.dbs.remove(idx);
            self.stats_cache.remove(idx);
            if self.active >= self.dbs.len() {
                self.active = self.dbs.len().saturating_sub(1);
            }
        }
    }

    pub fn cache_stats(&mut self, idx: usize, stats: String) {
        if idx < self.stats_cache.len() {
            self.stats_cache[idx] = Some(stats);
        }
    }
}

/// Address comparison for tabs: host, scheme and port stay significant; only whitespace and
/// trailing slashes are dropped (`http://h:8091` == `http://h:8091/`).
fn same_address(a: &str, b: &str) -> bool {
    fn norm(s: &str) -> String {
        s.trim().trim_end_matches('/').to_ascii_lowercase()
    }
    norm(a) == norm(b)
}

/// A tab is one database on one address: the same Sidecar may hold several databases, and
/// each gets its own tab. Before, the address alone identified a tab — so a second database
/// on the same port could not be opened at all.
fn same_tab(a: &DbHandle, b: &DbHandle) -> bool {
    same_address(&a.base_url, &b.base_url) && a.db_key.trim_matches('/') == b.db_key.trim_matches('/')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::facade::Access;

    #[test]
    fn tabs_open_switch_close() {
        let mut sm = SessionManager::new();
        let a = sm.open(DbHandle::rw("a", "http://127.0.0.1:8091", "p/db1"));
        let b = sm.open(DbHandle::ro("b", "http://127.0.0.1:8091", "p/db1"));
        assert_eq!(sm.active, b);
        sm.set_active(a);
        assert_eq!(sm.active().unwrap().access, Access::Rw);
        sm.close(a);
        assert_eq!(sm.dbs.len(), 1);
        assert_eq!(sm.active, 0);
    }

    #[test]
    fn same_address_does_not_open_a_second_tab() {
        let mut sm = SessionManager::new();
        let (a, created) = sm.open_or_activate(DbHandle::rw("db", "http://127.0.0.1:8091", "p/db1"));
        assert_eq!((a, created), (0, true));
        // same address and same database, trailing slash and whitespace: activate the tab
        let (b, created) = sm.open_or_activate(DbHandle::rw("db", "  http://127.0.0.1:8091/ ", "p/db1"));
        assert_eq!((b, created), (0, false));
        assert_eq!(sm.dbs.len(), 1);
        assert_eq!(sm.stats_cache.len(), 1);
        // different address: its own tab
        let (c, neu2) = sm.open_or_activate(DbHandle::rw("db", "http://localhost:8091", "p/db1"));
        assert_eq!((c, neu2), (1, true));
        assert_eq!(sm.dbs.len(), 2);
        assert_eq!(sm.active, 1);
        // and switch back to the first one
        let (d, neu3) = sm.open_or_activate(DbHandle::rw("db", "http://127.0.0.1:8091", "p/db1"));
        assert_eq!((d, neu3), (0, false));
        assert_eq!(sm.active, 0);
        // same address, other database: a tab of its own (was impossible before)
        let (e, neu4) = sm.open_or_activate(DbHandle::rw("db", "http://127.0.0.1:8091", "p/db2"));
        assert_eq!((e, neu4), (2, true));
        assert_eq!(sm.dbs.len(), 3);
    }
}
