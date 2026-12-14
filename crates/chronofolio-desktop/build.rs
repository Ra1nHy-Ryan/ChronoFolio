use resvg::{tiny_skia, usvg};
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=assets/leaf.svg");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let icon = out.join("chronofolio.ico");
    fs::write(&icon, application_icon()).expect("write icon");
    let version = env!("CARGO_PKG_VERSION");
    let parts = [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
        "0",
    ]
    .join(",");
    let rc = out.join("chronofolio.rc");
    let icon = icon.to_str().unwrap().replace('\\', "/");
    // GPUI for Windows looks up icon ID 1 in the executable's resources.
    fs::write(
        &rc,
        format!(
            r#"#pragma code_page(65001)
1 ICON "{icon}"
1 VERSIONINFO
 FILEVERSION {parts}
 PRODUCTVERSION {parts}
 FILEFLAGSMASK 0x3fL
 FILEFLAGS 0
 FILEOS 0x40004L
 FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "080404b0"
  BEGIN
   VALUE "ProductName", "ChronoFolio"
   VALUE "FileDescription", "ChronoFolio · 日有页"
   VALUE "OriginalFilename", "ChronoFolio.exe"
   VALUE "InternalName", "ChronoFolio"
   VALUE "ProductVersion", "{version}"
   VALUE "FileVersion", "{version}"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x804, 1200
 END
END
"#
        ),
    )
    .expect("write Windows resources");
    embed_resource::compile(rc, embed_resource::NONE)
        .manifest_required()
        .expect("compile Windows resources");
}

// Reuse the application's Lucide leaf at each native Windows icon scale.
fn application_icon() -> Vec<u8> {
    let leaf = include_str!("assets/leaf.svg").replace("currentColor", "#fbfff6");
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">
        <rect x="1" y="1" width="30" height="30" rx="7" fill="#326448"/>
        <g transform="translate(4 4)">{leaf}</g></svg>"##
    );
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let mut directory = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut images = Vec::new();
    for side in sizes {
        let mut surface = tiny_skia::Pixmap::new(side, side).unwrap();
        let scale = side as f32 / 32.;
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut surface.as_mut(),
        );
        let png = surface.encode_png().unwrap();
        let offset = 6 + 16 * sizes.len() + images.len();
        directory.extend([side as u8, side as u8, 0, 0, 1, 0, 32, 0]);
        directory.extend((png.len() as u32).to_le_bytes());
        directory.extend((offset as u32).to_le_bytes());
        images.extend(png);
    }
    directory.extend(images);
    directory
}
