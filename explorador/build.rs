//! Puts the icon and the version in the .exe (only when building on Windows).

fn main() {
    println!("cargo:rerun-if-changed=icono/icono.ico");
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("icono/icono.ico");
        r.set("ProductName", "SharkFiles");
        r.set("FileDescription", "SharkFiles");
        if let Err(e) = r.compile() {
            println!("cargo:warning=Sin icono: {e}");
        }
        // Windows' player is only loaded when something plays.
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:mfplat.dll");
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
}
