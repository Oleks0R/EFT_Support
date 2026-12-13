// Вбудовує значок програми в exe (видно на ярликах, у провіднику й на панелі задач).
// Малюнок той самий, що у вікні й треї: src/icon_art.rs.

include!("src/icon_art.rs");

fn main() {
    println!("cargo:rerun-if-changed=src/icon_art.rs");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("app.ico");
    std::fs::write(&out, icon_ico(&[16, 20, 24, 32, 40, 48, 64, 256])).unwrap();
    let mut res = winresource::WindowsResource::new();
    res.set_icon(out.to_str().unwrap());
    res.set("FileDescription", "EFT Helper");
    res.set("ProductName", "EFT Helper");
    if let Err(e) = res.compile() {
        // Без rc.exe (Windows SDK) збираємось далі, просто без значка в exe.
        println!("cargo:warning=icon not embedded: {e}");
    }
}
