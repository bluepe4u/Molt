fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(all(windows, feature = "desktop"))]
    {
        println!("cargo:rerun-if-changed=assets/icons/Molt.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/icons/Molt.ico")
            .set("ProductName", "Molt")
            .set("FileDescription", "Molt Desktop")
            .set("OriginalFilename", "molt.exe")
            .compile_for("molt")
            .expect("embed Molt desktop icon and version");
    }
}
