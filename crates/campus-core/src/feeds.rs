/// Default Dora Campus Circle (哆啦校圈) school id: North China University of Technology (北方工业大学).
pub const DEFAULT_DLXY_SCHOOL_ID: u64 = 12;
/// Default Campus Cat (校园喵) school id: North China University of Technology (北方工业大学).
pub const DEFAULT_XYM_SCHOOL_ID: u64 = 3;

pub const FEED_DISCOVER: &str = "discover";
pub const FEED_ALL: &str = "all";
pub const FEED_LOCAL: &str = "local";
pub const FEED_HOT_24H: &str = "hot-24h";
pub const FEED_CAMPUS_WALL: &str = "campus-wall";
pub const FEED_XYM: &str = "xym";

/// System feed generator rkeys reserved exclusively by `open-campus-server`
/// (sync sources must never bind to these rkeys).
pub const RESERVED_SYSTEM_FEED_RKEYS: &[&str] =
    &[FEED_DISCOVER, FEED_ALL, FEED_LOCAL, FEED_HOT_24H];

/// Default sync source feed generator rkeys for NCUT (`campus-wall`, `xym`).
pub const BUILTIN_SYNC_FEED_RKEYS: &[&str] = &[FEED_CAMPUS_WALL, FEED_XYM];

/// Whether `rkey` is a reserved system feed (`discover`, `all`, `local`, `hot-24h`).
#[must_use]
pub fn is_reserved_system_feed_rkey(rkey: &str) -> bool {
    RESERVED_SYSTEM_FEED_RKEYS.contains(&rkey)
}

/// Whether `rkey` is any built-in feed generator key (system feeds + default sync feeds).
#[must_use]
pub fn is_builtin_feed_rkey(rkey: &str) -> bool {
    is_reserved_system_feed_rkey(rkey) || BUILTIN_SYNC_FEED_RKEYS.contains(&rkey)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_vs_builtin_feeds() {
        for key in ["discover", "all", "local", "hot-24h"] {
            assert!(is_reserved_system_feed_rkey(key));
            assert!(is_builtin_feed_rkey(key));
        }
        for key in ["campus-wall", "xym"] {
            assert!(!is_reserved_system_feed_rkey(key));
            assert!(is_builtin_feed_rkey(key));
        }
        assert!(!is_builtin_feed_rkey("xym-10"));
    }
}
