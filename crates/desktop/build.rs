//! On Windows, embeds the SofaDesk icon into sofadesk-desktop.exe so
//! Explorer, the Start menu and shortcuts show it. Does nothing elsewhere.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon/sofadesk.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icon/sofadesk.ico");
        res.compile().expect("could not embed the Windows icon");
    }
}
