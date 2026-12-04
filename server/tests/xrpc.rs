mod support;

mod xrpc_core {
    mod mvp;
    mod polls;
    mod records;
    mod threads;
    mod trusted_verifier;
}

mod xrpc_hardening {
    mod deep_audit;
    mod plc;
    mod security;
}

mod migration_and_sync_e2e {
    mod browsing;
    mod claims;
    mod ingestion;
    mod legacy_identity;
}
