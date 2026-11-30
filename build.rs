use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    compile_ui();
    embed_windows_resources();
}

fn compile_ui() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config)
        .expect("failed to compile ui/app.slint");
}

fn embed_windows_resources() {
    let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("res");
    let manifest = resources.join("app.manifest");
    let icon = resources.join("rustdock.ico");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rerun-if-changed={}", icon.display());

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let script = out_dir.join("rustdock.rc");
    fs::write(&script, resource_script(&manifest, &icon)).expect("failed to write rustdock.rc");
    embed_resource::compile(&script, embed_resource::NONE)
        .manifest_required()
        .expect("failed to embed Windows resources");
}

fn resource_script(manifest: &Path, icon: &Path) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let numeric = [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
        "0",
    ]
    .join(",");
    let manifest = manifest.display().to_string().replace('\\', "\\\\");
    let icon = icon.display().to_string().replace('\\', "\\\\");
    format!(
        r#"1 24 "{manifest}"
1 ICON "{icon}"

1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEFLAGSMASK 0x3F
FILEFLAGS 0x0
FILEOS 0x40004
FILETYPE 0x1
FILESUBTYPE 0x0
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "FileDescription", "RustDock"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "rustdock"
            VALUE "OriginalFilename", "rustdock.exe"
            VALUE "ProductName", "RustDock"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
    )
}
