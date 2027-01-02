//! A packaged Windows build gets the Fio icon (assets/icon.ico) in Fio.exe.
//! Best effort: without the Windows resource compiler the build goes on,
//! iconless, with a warning.
//!
//! On Windows the main thread has the stack it is linked with: 1 MB unless
//! asked for more, where macOS and Linux give 8. Drawing takes more than one.

const STACK: u32 = 16 << 20;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target = |key: &str| std::env::var(format!("CARGO_CFG_TARGET_{key}")).unwrap_or_default();
    if target("OS") == "windows" {
        match target("ENV").as_str() {
            "msvc" => println!("cargo:rustc-link-arg-bins=/STACK:{STACK}"),
            _ => println!("cargo:rustc-link-arg-bins=-Wl,--stack,{STACK}"),
        }
    }
    #[cfg(windows)]
    {
        let packaged = std::env::var_os("CARGO_FEATURE_PACKAGED").is_some();
        let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
        if packaged && windows {
            let icon = std::path::Path::new("../../assets/icon.ico");
            println!("cargo:rerun-if-changed={}", icon.display());
            let mut res = winresource::WindowsResource::new();
            res.set_icon(&icon.to_string_lossy());
            res.set("ProductName", "Fio");
            res.set("FileDescription", "Fio");
            if let Err(e) = res.compile() {
                println!("cargo:warning=Fio.exe icon not embedded: {e}");
            }
        }
    }
}
