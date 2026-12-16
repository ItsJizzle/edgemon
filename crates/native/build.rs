//! On Windows, put the icon, version details and manifest into the program.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=edgemon.manifest");
        println!("cargo:rerun-if-changed=../../assets/EdgeMon.ico");
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("../../assets/EdgeMon.ico")
            .set_manifest_file("edgemon.manifest")
            .set("ProductName", "EdgeMon")
            .set("FileDescription", "EdgeMon")
            .set("LegalCopyright", "MIT licence");
        if let Err(error) = resource.compile() {
            panic!("could not build the program's icon and details: {error}");
        }
    }
}
