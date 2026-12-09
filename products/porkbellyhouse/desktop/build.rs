use image::codecs::ico::{IcoEncoder, IcoFrame};
use resvg::{tiny_skia, usvg};
use std::{env, error::Error, fs, path::Path, process::Command};

fn embed_windows_icon(out: &Path, target: &str) -> Result<(), Box<dyn Error>> {
    let svg = include_bytes!("../ui/assets/brand.svg");
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default())?;
    let mut frames = Vec::new();
    for size in [16, 20, 24, 32, 40, 48, 64, 128, 256] {
        let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("valid icon size");
        let scale = size as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        frames.push(IcoFrame::with_encoded(
            pixmap.encode_png()?,
            size,
            size,
            image::ExtendedColorType::Rgba8,
        )?);
    }
    IcoEncoder::new(fs::File::create(out.join("brand.ico"))?).encode_images(&frames)?;
    fs::write(out.join("brand.rc"), "1 ICON \"brand.ico\"\n")?;
    let (mut compiler, object) = if target.ends_with("-msvc") {
        let mut rc =
            find_msvc_tools::find(target, "rc.exe").unwrap_or_else(|| Command::new("rc.exe"));
        rc.args(["/nologo", "/fo", "brand.res", "brand.rc"]);
        (rc, "brand.res")
    } else {
        let mut rc = Command::new(env::var_os("WINDRES").unwrap_or_else(|| "windres".into()));
        rc.args(["-i", "brand.rc", "-O", "coff", "-o", "brand.o"]);
        (rc, "brand.o")
    };
    if !compiler.current_dir(out).status()?.success() {
        return Err("Windows icon resource compilation failed".into());
    }
    println!(
        "cargo:rustc-link-arg-bin=porkbellyhouse={}",
        out.join(object).display()
    );
    println!("cargo:rustc-link-arg-bin=pbh-firmware-link={}", out.join(object).display());
    Ok(())
}

mod catalogs;
fn main() {
    let out = std::path::PathBuf::from(env::var_os("OUT_DIR").expect("cargo output directory"));
    let catalogs = catalogs::bundle(&out).expect("prepare workbench translation catalogs");
    let config = slint_build::CompilerConfiguration::new()
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_include_paths(vec![out.clone()])
        .with_bundled_translations(catalogs);
    slint_build::compile_with_config("../ui/workbench.slint", config)
        .expect("compile the workbench");
    let version_file = "../../../include/lh/version.hpp";
    println!("cargo:rerun-if-changed={version_file}");
    let header = fs::read_to_string(version_file).expect("read driver version");
    let version = header
        .lines()
        .find_map(|line| line.strip_prefix("#define LH_VERSION_BASE "))
        .expect("driver version")
        .trim_matches('"');
    println!("cargo:rustc-env=PBH_DRIVER_VERSION={version}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../ui/assets/brand.svg");
        println!("cargo:rerun-if-env-changed=WINDRES");
        let out = env::var_os("OUT_DIR").unwrap();
        embed_windows_icon(Path::new(&out), &env::var("TARGET").unwrap())
            .expect("embed the workbench icon");
    }
}
