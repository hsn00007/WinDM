//! The per-system layer (Linux version, 2026-12-20). Windows' code stays in the files that use it, behind
//! `cfg(windows)`; Linux's counterparts are in `linux.rs` and are called from the same places.
#[cfg(target_os = "linux")]
pub mod linux;
