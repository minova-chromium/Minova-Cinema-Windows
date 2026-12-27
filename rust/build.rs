fn main() {
    println!("cargo:rerun-if-changed=assets/minova-cinema.ico");
    winres::WindowsResource::new()
        .set_icon("assets/minova-cinema.ico")
        .set("ProductName", "Minova Cinema")
        .set("FileDescription", "Minova Cinema")
        .set("CompanyName", "Minova")
        .compile()
        .expect("Windows SDK resource compiler");
}
