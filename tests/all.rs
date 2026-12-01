//! The crate's integration tests, one module per file, linked into one test binary
//! (`autotests = false` in Cargo.toml): one link and one binary on disk instead of
//! one per file (decision 0153). Run one file's tests with a filter on its module,
//! `cargo test -p <crate> --test all -- <file>::`.

mod common;
mod facade;
mod magit_diffs;
mod magit_fixes;
mod magit_jobs;
mod magit_menus;
mod magit_views;

/// The packages these tests run with: this one and those it needs (decision 0182).
pub(crate) fn packages() -> Vec<edom_api::package::NativePackage> {
    vec![edom_vc::package(), edom_magit::package()]
}
