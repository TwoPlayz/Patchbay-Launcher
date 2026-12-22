//! Gives `Patchbay.exe` its icon and its entry in the file properties.

fn main() {
    println!("cargo::rerun-if-changed=../../assets/patchbay.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("../../assets/patchbay.ico")
        .set("ProductName", "Patchbay")
        .set(
            "FileDescription",
            "Patchbay, mods for STAGE TOUR (unofficial)",
        )
        .compile()
        .expect("the resource compiler comes with the Windows SDK, like the linker");
}
