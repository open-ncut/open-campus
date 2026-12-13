use crate::config::StorageConfig;
use campus_core::plc::PlcCreated;
use rusqlite::Connection;

pub(crate) fn create_plc_identity_at(
    conn: &Connection,
    storage: &StorageConfig,
    handle: &str,
    now: &str,
) -> Result<PlcCreated, String> {
    let kek = storage.derive_kek();
    campus_core::plc::create_plc_identity_at(conn, &storage.public_url, &kek, handle, now)
}
