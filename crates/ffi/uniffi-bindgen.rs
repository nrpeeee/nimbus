//! Generates the Kotlin bindings for `nimbus-ffi` from the compiled library. From the workspace root:
//!
//! ```sh
//! cargo run -p nimbus-ffi --features cli --bin uniffi-bindgen -- generate \
//!     --library target/debug/libnimbus_ffi.so --language kotlin --no-format \
//!     --out-dir apps/android-tv/app/src/main/java
//! ```
//!
//! With `--library`, `crates/ffi/uniffi.toml` is found on its own. The `cli` feature keeps UniFFI's command-line
//! dependencies out of the Android library build (see `required-features` in `Cargo.toml`).

fn main() {
    uniffi::uniffi_bindgen_main()
}
