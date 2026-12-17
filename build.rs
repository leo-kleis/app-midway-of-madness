// Deja el icono y los datos de la app dentro de los ejecutables de Windows (lo que muestra el
// Explorador en el archivo y en sus propiedades)
fn main() {
    println!("cargo:rerun-if-changed=assets/icon/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon/icon.ico");
        resource.set("ProductName", "Midway of Madness");
        resource.set("FileDescription", "Midway of Madness");
        resource.compile().expect("no se pudo incluir el icono en el ejecutable");
    }
}
