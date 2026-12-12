//! BootForge native bridge. `ops` is the pure-Rust request/response layer
//! (JSON in, JSON out) used by every front end; `jni_glue` exposes it to the
//! Android app. Authoritative image, write and verification logic stays in
//! Rust; Kotlin owns the Android lifecycle and USB permissions.

pub mod ops;

#[cfg(unix)]
pub mod jni_glue;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
