fn main() {
    // The smart build on macOS: llama.cpp's Metal code calls
    // `__isPlatformVersionAtLeast` (from `@available`). It lives in clang's
    // runtime library, which Rust does not link by default. Link it here.
    let macos = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos");
    if macos && std::env::var_os("CARGO_FEATURE_SMART").is_some() {
        link_clang_runtime();
    }
    tauri_build::build()
}

fn link_clang_runtime() {
    let out = std::process::Command::new("xcrun").args(["clang", "--print-resource-dir"]).output();
    let Ok(out) = out else {
        println!("cargo:warning=xcrun not found: cannot link clang's runtime for the smart build");
        return;
    };
    let dir = std::path::PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()).join("lib").join("darwin");
    if dir.join("libclang_rt.osx.a").exists() {
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    } else {
        println!("cargo:warning=libclang_rt.osx.a not found in {}", dir.display());
    }
}
