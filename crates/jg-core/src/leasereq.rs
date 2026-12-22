//! Lease requests in the ledger (asking a holder to release or share a path).
//!
//! Scaffold: filled in by the `lease-requests` task. Add `impl SqliteLedger`
//! blocks here and this feature's tables/columns in [`migrate`], so the
//! feature does not need to edit `lib.rs`. Ledger helpers (`write`,
//! `read`, `tx_emit`, the `Ctx` trait, row mappers) are `pub(crate)`
//! in the crate root.
use rusqlite::Connection;

/// Bring this feature's schema up to date. Called by `SqliteLedger::open`
/// inside the schema transaction, after the core schema and migration; must
/// be idempotent (`CREATE TABLE IF NOT EXISTS`, check columns before
/// `ALTER TABLE`). No-op for now.
pub(crate) fn migrate(_conn: &Connection) -> rusqlite::Result<()> {
    Ok(())
}
