// Embeds the icon (resource id 1, used by the window and the tray) and the version info into the exe.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("assets/icon.ico", "1");
        res.set("ProductName", "Headset Autoswitch");
        res.set("FileDescription", "Headset Autoswitch");
        res.compile().expect("resource compile (needs rc.exe from the Windows SDK)");
    }
}
