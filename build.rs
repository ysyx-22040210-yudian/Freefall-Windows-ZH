fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=packaging/freefall.rc");
        println!("cargo:rerun-if-changed=packaging/freefall.ico");
        let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
        let major = std::env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_else(|_| "0".to_string());
        let minor = std::env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_else(|_| "0".to_string());
        let patch = std::env::var("CARGO_PKG_VERSION_PATCH").unwrap_or_else(|_| "0".to_string());
        let macros = [
            format!("FREEFALL_VERSION_MAJOR={major}"),
            format!("FREEFALL_VERSION_MINOR={minor}"),
            format!("FREEFALL_VERSION_PATCH={patch}"),
            format!("FREEFALL_VERSION_STRING={version}"),
        ];
        embed_resource::compile_for(
            "packaging/freefall.rc",
            ["freefall"],
            embed_resource::ParamsMacrosAndIncludeDirs(&macros, ["packaging"]),
        )
        .manifest_required()
        .expect("embed Freefall's Windows icon and version metadata");
    }
}
