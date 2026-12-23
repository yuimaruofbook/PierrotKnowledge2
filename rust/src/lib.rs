//! PierrotKnowledge2's server and command line.
//!
//! Ported from a TypeScript server that ran on Bun and was removed in 0.12.0
//! (its last source is the tag `V0.11.0`). Comments that say "the TS" mean
//! that server, and explain why odd inputs are treated the way they are: its
//! message strings and JSON shapes were kept, and `test/*-answers.test.ts`
//! still compares them with recorded answers. See [`shared::js_compat`] for how JS string semantics are
//! reproduced.

pub mod shared;

/// The built page and icon, compiled in by `build.rs` (empty when not built).
pub mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

/// The release version (package.json's), compiled in by `build.rs`.
pub const VERSION: &str = env!("OKF_VERSION");
pub mod agent;
pub mod app_paths;
pub mod connections;
pub mod okf;
pub mod platform;
pub mod rpc;
pub mod rag;
pub mod state;
pub mod cli;
pub mod connect;
pub mod mcp;
pub mod native_binary;
pub mod ui_server;
pub mod uninstall;
pub mod update;
pub mod update_zip;
pub mod watch;
pub mod workspace;
