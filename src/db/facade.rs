//! DB facade (Plan 3-b): two access modes — RwHandle (UI) and RoHandle (Assistant).
//! Ro enforces the GQL gate client-side before anything goes to the Sidecar.
//!
//! A handle names the database it works on (`db_key` = `projekt/db` below the Sidecar root).
//! Two handles on the same address but different keys are two databases — the Sidecar keeps
//! both open, and neither can silently switch the other's database.

use super::client;
use super::gql_gate::ensure_read_only;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    Rw,
    Ro,
}

#[derive(Clone, Debug)]
pub struct DbHandle {
    pub name: String,
    pub base_url: String,
    /// `projekt/db` (deeper allowed) — sent as `X-OG-Db` on every request.
    pub db_key: String,
    pub access: Access,
}

impl DbHandle {
    pub fn rw(name: impl Into<String>, base_url: impl Into<String>, db_key: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            base_url: base_url.into(),
            db_key: db_key.into(),
            access: Access::Rw,
        }
    }

    pub fn ro(name: impl Into<String>, base_url: impl Into<String>, db_key: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            base_url: base_url.into(),
            db_key: db_key.into(),
            access: Access::Ro,
        }
    }

    /// Execute GQL. Ro handles block mutations at the gate (CCT3/CCT6).
    pub async fn query(&self, gql: &str) -> Result<String, String> {
        if self.access == Access::Ro {
            ensure_read_only(gql)?;
        }
        client::post_query(&self.base_url, &self.db_key, gql).await
    }

    pub async fn stats(&self) -> Result<String, String> {
        client::get_stats(&self.base_url, &self.db_key).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ro_handle_rejects_mutation_before_transport() {
        let ro = DbHandle::ro("assistant", "http://127.0.0.1:9", "p/db"); // no server needed: the gate hits first
        let rt = || {
            // block_on alternative for the test: check the gate directly, transport unreachable
            ro.access == Access::Ro && ensure_read_only("MATCH (n) DELETE n").is_err()
        };
        assert!(rt());
        assert!(ensure_read_only("MATCH (n) RETURN n").is_ok());
    }

    #[test]
    fn rw_handle_has_no_gate() {
        let rw = DbHandle::rw("ui", "http://127.0.0.1:9", "p/db");
        assert_eq!(rw.access, Access::Rw);
    }
}
