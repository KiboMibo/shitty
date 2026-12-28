//! Builds the C archives through the repo's `./build` runner and links
//! them. On Linux `./build a` merges the triple into libshitty_vt.a; on
//! macOS the merge script's MRI `ar` is unavailable, so the three
//! archives are linked directly. Backend probes mirror build.py's
//! `libstd_backends` (lines 299-313): libstd picks its backends with
//! __has_include, so the consumer must ask for the same libraries.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    // crates/shitty-vt-sys -> crates -> linux -> apps -> repo root.
    let root = manifest
        .join("../../../..")
        .canonicalize()
        .expect("repo root not found");
    println!("cargo:rerun-if-env-changed=SHITTY_VT_LIB_DIR");
    println!(
        "cargo:rerun-if-changed={}",
        root.join("lib/embed/shitty_vt.h").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        root.join("lib/embed/shitty_vt.cpp").display()
    );

    let libdir = match env::var_os("SHITTY_VT_LIB_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => {
            // The runner executes on the HOST, even when cross-checking.
            let host = env::var("HOST").unwrap();
            let args: &[&str] = if host.contains("linux") {
                &["a"]
            } else if host.contains("darwin") || host.contains("apple") {
                &["libshitty_vt_core", "plt_headless", "libstd_pic"]
            } else {
                panic!("shitty-vt-sys: unsupported host {host}");
            };
            let out = Command::new("./build")
                .args(args)
                .current_dir(&root)
                .output()
                .expect("failed to run ./build");
            if !out.status.success() {
                panic!(
                    "./build {} failed ({}):\n{}",
                    args.join(" "),
                    out.status,
                    String::from_utf8_lossy(&out.stderr)
                );
            }
            root.join(".build")
        }
    };

    if libdir.join("libshitty_vt.a").exists() {
        println!("cargo:rustc-link-search=native={}", libdir.display());
        println!("cargo:rustc-link-lib=static=shitty_vt");
    } else {
        for (dir, lib) in [
            (libdir.clone(), "shitty_vt_core"),
            (libdir.join("ext/plt"), "plt_headless"),
            (libdir.join("ext/libstd"), "std_pic"),
        ] {
            println!("cargo:rustc-link-search=native={}", dir.display());
            println!("cargo:rustc-link-lib=static={lib}");
        }
    }

    let target = env::var("CARGO_CFG_TARGET_OS").unwrap();
    if target == "macos" {
        println!("cargo:rustc-link-lib=c++");
    } else if target == "linux" {
        for lib in ["stdc++", "pthread", "m", "dl"] {
            println!("cargo:rustc-link-lib={lib}");
        }
        // std/thr/wait_queue.cpp's 16-byte atomics may lower to libatomic.
        if env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "x86_64" {
            println!("cargo:rustc-link-lib=atomic");
        }
        if header_probe("liburing.h") {
            println!("cargo:rustc-link-lib=uring");
        }
        // hash.cpp prefers header-only rapidhash, falls back to xxhash.
        if !header_probe("rapidhash.h") && header_probe("xxhash.h") {
            println!("cargo:rustc-link-lib=xxhash");
        }
        // simdutf: optional_pkg disables non-Nix deps on darwin, so this
        // probe is Linux-only (build.py:206).
        let exists = Command::new("pkg-config")
            .args(["--exists", "simdutf"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if exists {
            let out = Command::new("pkg-config")
                .args(["--libs", "simdutf"])
                .output()
                .expect("pkg-config --libs simdutf failed");
            for flag in String::from_utf8_lossy(&out.stdout).split_whitespace() {
                if let Some(lib) = flag.strip_prefix("-l") {
                    println!("cargo:rustc-link-lib={lib}");
                } else if let Some(dir) = flag.strip_prefix("-L") {
                    println!("cargo:rustc-link-search=native={dir}");
                }
            }
        }
    }
}

fn header_probe(header: &str) -> bool {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let tag = header.replace(['.', '/'], "_");
    let src = out_dir.join(format!("probe_{tag}.c"));
    std::fs::write(&src, format!("#include <{header}>\nint main(void) {{ return 0; }}\n")).unwrap();
    cc::Build::new()
        .file(&src)
        .cargo_metadata(false)
        .try_compile(&format!("probe_{tag}"))
        .is_ok()
}
