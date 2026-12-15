//! A packaged Windows build gets the Fio icon (assets/icon.ico) in Fio.exe.
//! Best effort: without the Windows resource compiler the build goes on,
//! iconless, with a warning.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        let packaged = std::env::var_os("CARGO_FEATURE_PACKAGED").is_some();
        let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
        if packaged && windows {
            let icon = std::path::Path::new("../../../assets/icon.ico");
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
