//! Generates typed CDP bindings from `protocol/protocol.json` into `$OUT_DIR/cdp.rs`.
//!
//! Set `SABLE_CDP_DOMAINS=all` to emit every domain, or a comma list
//! (`Page,DOM`) to emit those plus their transitive dependencies.

use std::{env, fs, path::PathBuf};

/// Domains Sable uses directly; their dependencies are pulled in automatically.
const DEFAULT_DOMAINS: &[&str] = &[
    "Accessibility",
    "Animation",
    "Browser",
    "DOM",
    "DOMDebugger",
    "DOMSnapshot",
    "Emulation",
    "Fetch",
    "IO",
    "Input",
    "Log",
    "Network",
    "Page",
    "Performance",
    "Runtime",
    "Storage",
    "Target",
];

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let proto_path = manifest.join("protocol/protocol.json");
    println!("cargo:rerun-if-changed=protocol/protocol.json");
    println!("cargo:rerun-if-env-changed=SABLE_CDP_DOMAINS");

    let json = fs::read_to_string(&proto_path).unwrap_or_else(|e| {
        panic!(
            "reading {}: {e} (run scripts/update-protocol.sh)",
            proto_path.display()
        )
    });

    let requested = env::var("SABLE_CDP_DOMAINS").ok();
    let list: Vec<String>;
    let selection = match requested.as_deref() {
        Some("all") => sable_cdp_gen::Selection::All,
        Some(s) if !s.trim().is_empty() => {
            list = s.split(',').map(|x| x.trim().to_string()).collect();
            let refs: Vec<&str> = list.iter().map(String::as_str).collect();
            // Leak is fine in a build script; keeps lifetimes simple.
            sable_cdp_gen::Selection::Closure(Box::leak(refs.into_boxed_slice()))
        }
        _ => sable_cdp_gen::Selection::Closure(DEFAULT_DOMAINS),
    };

    let code =
        sable_cdp_gen::generate(&json, selection).unwrap_or_else(|e| panic!("cdp codegen: {e}"));
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("cdp.rs");
    fs::write(&out, code).expect("write cdp.rs");
}
