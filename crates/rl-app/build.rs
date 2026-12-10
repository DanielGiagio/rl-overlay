fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");

    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set("ProductName", "Deenoh's RL Overlay");
        res.set(
            "FileDescription",
            "EAC-safe external Rocket League overlay and automatic replay saver",
        );
        res.set_icon("assets/icon.ico");
        if let Err(err) = res.compile() {
            println!("cargo:warning=Could not embed Windows exe metadata: {err}");
        }
    }
}
